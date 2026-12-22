//! Device-local, profile-scoped activity. All persistence and RPC boundaries
//! here use UTC milliseconds. Calendar boundaries belong to the viewing host.
use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::watch;
use wavex_doc::{MessageRole, MessageStatus, SessionDoc, SessionMessageEntry};
use wavex_proto::{AgentAccountsSnapshot, AgentEvent, Chat, DoneStatus, HarnessId};

use crate::{doc_host::DocHost, now_ms, workspace_host::WorkspaceHost};

const RETENTION: i64 = 400 * 86_400_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Query {
    from: i64,
    to: i64,
    map_from: Option<i64>,
    map_to: Option<i64>,
    #[serde(default)]
    progressive: bool,
    /// Rows as arrays over one table of their words (`COMPACT_COLUMNS`), not
    /// as objects: a month of a busy ledger is tens of thousands of turns,
    /// and their field names and repeated chat titles were most of the reply
    /// and of the time to write it. Older callers leave it out.
    #[serde(default)]
    compact: bool,
}

/// A compact row's columns, in order. Each word is its place in `words`,
/// 0 for none; the times are UTC milliseconds; the counts are null when the
/// turn's tokens weren't counted.
pub(crate) const COMPACT_COLUMNS: [&str; 12] = [
    "chat", "agent", "harness", "model", "account", "label", "title", "agent_name",
    "start", "end", "input", "output",
];

pub(crate) struct Ledger {
    writer: Mutex<Connection>,
    accounts: watch::Receiver<Option<AgentAccountsSnapshot>>,
    backfill: Mutex<()>,
    pin: Box<dyn Fn(HarnessId, &str) -> Option<String> + Send + Sync>,
}

#[derive(Default)]
struct Counts(Option<(u64, u64)>);

impl Counts {
    fn observe(&mut self, harness: HarnessId, input: u64, output: u64) {
        // Pi message_end and Muse session/tokenUsage are per model call.
        // ACP can settle several distinct prompts before Done. Codex and
        // OpenCode consolidate steps in the adapter. Claude's result and
        // Cursor's usage frames represent the turn's latest totals.
        let (i, o) = self.0.get_or_insert((0, 0));
        if matches!(harness, HarnessId::ClaudeCode | HarnessId::Cursor) {
            (*i, *o) = (input, output);
        } else {
            *i = i.saturating_add(input);
            *o = o.saturating_add(output);
        }
    }
}

fn provider(harness: HarnessId, model: &str) -> Option<&str> {
    let separator = match harness {
        HarnessId::Opencode | HarnessId::Pi => '/',
        HarnessId::Hermes => ':',
        _ => return None,
    };
    model.split_once(separator).map(|p| p.0).filter(|p| !p.is_empty() && *p != "auto")
}

// Provider, account identifier, display label. Never capture credentials.
type Account = (Option<String>, String, Option<String>);

pub(crate) struct Turn<'a> {
    ledger: &'a Ledger,
    chat: String,
    agent: Option<String>,
    harness: HarnessId,
    model: String,
    started: i64,
    accounts: Vec<Account>,
    counts: Counts,
}

impl Turn<'_> {
    pub fn prepared(&mut self) {
        // A run.preparing hook can select a pin while the harness starts.
        if matches!(self.harness, HarnessId::ClaudeCode | HarnessId::Muse) {
            self.accounts = self.ledger.active_accounts(&self.chat, self.harness);
        }
    }

    pub fn observe(&mut self, event: &AgentEvent) {
        match event {
            AgentEvent::Usage { input_tokens, output_tokens } =>
                self.counts.observe(self.harness, *input_tokens, *output_tokens),
            AgentEvent::SessionStarted { model, .. } if !model.is_empty()
                && provider(self.harness, &self.model).is_none() => self.model.clone_from(model),
            _ => {}
        }
    }

    pub fn finish(self, status: DoneStatus) {
        let finished = now_ms().max(self.started);
        let provider = provider(self.harness, &self.model);
        let mut matches = self.accounts.iter().filter(|(p, _, _)| p.as_deref() == provider);
        let account = matches.next().filter(|_| matches.next().is_none());
        let outcome = match status {
            DoneStatus::Interrupted => "interrupted",
            DoneStatus::Errored => "errored",
            DoneStatus::Completed => "completed",
        };
        let row = Row {
            chat: &self.chat, agent: self.agent.as_deref(), harness: self.harness.as_str(),
            model: &self.model, provider, account: account.map(|a| a.1.as_str()),
            label: account.and_then(|a| a.2.as_deref()), started: self.started, finished,
            outcome, counts: self.counts.0,
        };
        if let Err(error) = self.ledger.record(&row) {
            tracing::warn!(%error, "could not record turn usage");
        }
    }
}

struct Row<'a> {
    chat: &'a str,
    agent: Option<&'a str>,
    harness: &'a str,
    model: &'a str,
    provider: Option<&'a str>,
    account: Option<&'a str>,
    label: Option<&'a str>,
    started: i64,
    finished: i64,
    outcome: &'a str,
    counts: Option<(u64, u64)>,
}

impl Row<'_> {
    fn insert(&self, db: &Connection, key: Option<&str>) -> rusqlite::Result<()> {
        db.prepare_cached("INSERT INTO turns
            (chat,agent,harness,model,provider,account,label,started_at,finished_at,outcome,
             input_tokens,output_tokens,entry)
            VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(chat,entry) DO NOTHING")?
            .execute(params![self.chat, self.agent, self.harness, self.model, self.provider,
                self.account, self.label, self.started, self.finished, self.outcome,
                self.counts.map(|c| c.0.min(i64::MAX as u64)),
                self.counts.map(|c| c.1.min(i64::MAX as u64)), key])?;
        Ok(())
    }
}

impl Ledger {
    pub fn open(root: &Path, accounts: watch::Receiver<Option<AgentAccountsSnapshot>>) -> rusqlite::Result<Self> {
        let db = Connection::open(root.join("usage.sqlite3"))?;
        db.execute_batch("PRAGMA journal_mode=WAL;
            PRAGMA synchronous=NORMAL;
            CREATE TABLE IF NOT EXISTS meta (
                id INTEGER PRIMARY KEY, since INTEGER, cutoff INTEGER, imported INTEGER DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS turns (
                chat TEXT NOT NULL, agent TEXT, harness TEXT NOT NULL, model TEXT,
                provider TEXT, account TEXT, label TEXT, started_at INTEGER NOT NULL,
                finished_at INTEGER NOT NULL, outcome TEXT, input_tokens INTEGER,
                output_tokens INTEGER, entry TEXT, UNIQUE(chat,entry)
            );
            CREATE INDEX IF NOT EXISTS usage_time ON turns(finished_at);")?;
        let now = now_ms();
        db.execute("INSERT OR IGNORE INTO meta(id,cutoff) VALUES(1,?)", [now])?;
        db.execute("DELETE FROM turns WHERE finished_at < ?", [now - RETENTION])?;
        Ok(Self { writer: Mutex::new(db), accounts, backfill: Mutex::new(()), pin: Box::new(|_, _| None) })
    }

    pub fn with_pins(mut self, pin: impl Fn(HarnessId, &str) -> Option<String> + Send + Sync + 'static) -> Self {
        self.pin = Box::new(pin);
        self
    }

    fn active_accounts(&self, chat: &str, harness: HarnessId) -> Vec<Account> {
        let pinned = (self.pin)(harness, chat);
        self.accounts.borrow().iter().flat_map(|s| &s.accounts)
            .filter(|a| a.harness == harness && pinned.as_ref().map_or(a.active, |id| id == &a.id))
            .map(|a| (a.provider.clone(), a.id.clone(), a.email.clone().or_else(|| a.display_name.clone())))
            .collect()
    }

    pub fn begin(&self, chat: &str, agent: Option<String>, harness: HarnessId, model: String) -> Turn<'_> {
        let accounts = self.active_accounts(chat, harness);
        Turn { ledger: self, chat: chat.into(), agent, harness, model,
            started: now_ms(), accounts, counts: Counts::default() }
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.writer.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn record(&self, row: &Row<'_>) -> rusqlite::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        row.insert(&tx, None)?;
        if row.counts.is_some() {
            tx.execute("UPDATE meta SET since=coalesce(since,?) WHERE id=1", [row.finished])?;
        }
        tx.execute("DELETE FROM turns WHERE finished_at < ?", [now_ms() - RETENTION])?;
        tx.commit()
    }

    fn import(&self, chat: &Chat, device: &str, cutoff: i64, entries: Vec<SessionMessageEntry>) -> rusqlite::Result<()> {
        let config = chat.config.as_ref();
        let harness = config.map(|c| c.harness.as_str()).or(chat.harness_session_harness.as_deref()).unwrap_or("");
        let model = config.and_then(|c| c.model.as_deref()).unwrap_or("");
        let oldest = now_ms() - RETENTION;
        let entries = wavex_doc::join_continuation_entries(entries);
        let mut db = self.db();
        let tx = db.transaction()?;
        for entry in entries {
            if entry.role != MessageRole::Assistant || entry.status == Some(MessageStatus::Streaming)
                || entry.created_at >= cutoff || entry.device_id != device {
                continue;
            }
            let finished = entry.created_at.saturating_add(entry.duration_ms.unwrap_or(0).max(0));
            if finished < oldest || finished > cutoff { continue; }
            Row {
                chat: &chat.id, agent: chat.agent_id.as_deref(), harness, model,
                provider: config.and_then(|c| provider(c.harness, model)),
                account: None, label: None, started: entry.created_at, finished,
                outcome: if entry.status == Some(MessageStatus::Aborted) { "interrupted" } else { "unknown" },
                counts: None,
            }.insert(&tx, Some(&entry.id))?;
        }
        tx.commit()
    }

    // Read snapshots without starting sync, creating missing docs or retaining
    // every transcript in the live cache. Only hold the writer per imported chat.
    fn backfill(&self, chats: &[Chat], docs: &DocHost, background: bool) -> rusqlite::Result<()> {
        let _guard = if background {
            match self.backfill.try_lock() {
                Ok(guard) => guard,
                Err(std::sync::TryLockError::WouldBlock) => return Ok(()),
                Err(std::sync::TryLockError::Poisoned(err)) => err.into_inner(),
            }
        } else {
            self.backfill.lock().unwrap_or_else(|e| e.into_inner())
        };
        let (done, cutoff): (bool, i64) = self.db().query_row(
            "SELECT imported,cutoff FROM meta WHERE id=1", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        if done { return Ok(()); }
        for chat in chats {
            let entries = (|| -> Result<_, Box<dyn std::error::Error>> {
                let Some(bytes) = docs.store().load_snapshot(&chat.id)? else { return Ok(Vec::new()) };
                let raw = loro::LoroDoc::new();
                raw.import(&bytes)?;
                Ok(SessionDoc::from_doc(raw).read_entries()?)
            })();
            // A corrupt transcript is isolated. A database write failure must
            // remain retryable and must never commit a false completion marker.
            match entries {
                Ok(entries) if !entries.is_empty() => self.import(chat, docs.device_id(), cutoff, entries)?,
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, chat = %chat.id, "could not import usage"),
            }
        }
        self.db().execute("UPDATE meta SET imported=1 WHERE id=1", [])?;
        Ok(())
    }

    // The turns of the range and of the map's day, in the order they started.
    const SELECT: &str = "SELECT chat,agent,harness,model,provider,account,label,
            started_at,finished_at,outcome,input_tokens,output_tokens FROM turns
            WHERE (finished_at >= ? AND started_at < ?) OR (finished_at >= ? AND started_at < ?)
            ORDER BY started_at,rowid";

    // The turns as compact rows (`COMPACT_COLUMNS`), each word written once.
    fn compact_rows(&self, q: &Query, title: impl Fn(&str) -> Option<String>, agent_name: impl Fn(&str) -> Option<String>)
        -> rusqlite::Result<Value> {
        let db = self.db();
        db.execute("DELETE FROM turns WHERE finished_at < ?", [now_ms() - RETENTION])?;
        let since: Option<i64> = db.query_row("SELECT since FROM meta WHERE id=1", [], |r| r.get(0))?;
        let mut words: Vec<Value> = vec![Value::Null];
        let mut places = std::collections::HashMap::<String, usize>::new();
        let mut word = |s: Option<&str>| -> usize {
            let Some(s) = s else { return 0 };
            if let Some(at) = places.get(s) {
                return *at;
            }
            words.push(Value::from(s));
            places.insert(s.to_owned(), words.len() - 1);
            words.len() - 1
        };
        // A chat's title and an agent's name, looked up once each.
        let mut titles = std::collections::HashMap::<String, usize>::new();
        let mut names = std::collections::HashMap::<String, usize>::new();
        let mut stmt = db.prepare_cached(Self::SELECT)?;
        let mut found = stmt.query(params![q.from, q.to, q.map_from, q.map_to])?;
        let mut rows = Vec::new();
        while let Some(r) = found.next()? {
            let text = |i: usize| r.get_ref(i).and_then(|v| Ok(v.as_str_or_null()?));
            let chat = text(0)?.unwrap_or_default();
            let agent = text(1)?;
            let title_at = match titles.get(chat) {
                Some(at) => *at,
                None => {
                    let at = word(title(chat).as_deref());
                    titles.insert(chat.to_owned(), at);
                    at
                }
            };
            let name_at = match agent {
                None => 0,
                Some(id) => match names.get(id) {
                    Some(at) => *at,
                    None => {
                        let at = word(agent_name(id).as_deref());
                        names.insert(id.to_owned(), at);
                        at
                    }
                },
            };
            rows.push(json!([
                word(Some(chat)), word(agent), word(text(2)?), word(text(3)?), word(text(5)?), word(text(6)?),
                title_at, name_at, r.get::<_, i64>(7)?, r.get::<_, i64>(8)?,
                r.get::<_, Option<i64>>(10)?, r.get::<_, Option<i64>>(11)?,
            ]));
        }
        Ok(json!({"tracked_since": since, "columns": COMPACT_COLUMNS, "words": words, "rows": rows}))
    }

    fn rows(&self, q: Query) -> rusqlite::Result<Value> {
        let db = self.db();
        db.execute("DELETE FROM turns WHERE finished_at < ?", [now_ms() - RETENTION])?;
        let since: Option<i64> = db.query_row("SELECT since FROM meta WHERE id=1", [], |r| r.get(0))?;
        let mut stmt = db.prepare(Self::SELECT)?;
        let rows = stmt.query_map(params![q.from, q.to, q.map_from, q.map_to], |r| {
            let string = |i: usize| r.get::<_, Option<String>>(i);
            let number = |i: usize| r.get::<_, Option<i64>>(i);
            Ok(json!({
                "chat": string(0)?, "agent": string(1)?, "harness": string(2)?, "model": string(3)?,
                "provider": string(4)?, "account": string(5)?, "label": string(6)?,
                "start": number(7)?, "end": number(8)?, "outcome": string(9)?,
                "input": number(10)?, "output": number(11)?,
            }))
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!({"tracked_since": since, "rows": rows}))
    }

    pub fn report(self: &std::sync::Arc<Self>, query: Query, workspace: &WorkspaceHost, docs: &DocHost) -> Result<Value, String> {
        let chats = workspace.read_chats().map_err(|e| e.to_string())?;
        // Older callers expect a complete report. The desktop can show recorded
        // turns immediately and refresh while the one-time snapshot scan runs.
        let importing = query.progressive && !self.db()
            .query_row("SELECT imported FROM meta WHERE id=1", [], |row| row.get::<_, bool>(0))
            .map_err(|e| e.to_string())?;
        if !query.progressive {
            self.backfill(&chats, docs, false).map_err(|e| e.to_string())?;
        }
        let titles: std::collections::HashMap<_, _> = chats.iter().map(|c| (&*c.id, &c.title)).collect();
        let agents: std::collections::HashMap<_, _> = workspace.read_agents().into_iter()
            .map(|a| (a.id, a.name)).collect();
        let mut data = if query.compact {
            self.compact_rows(&query, |id| titles.get(id).and_then(|t| (*t).clone()),
                |id| agents.get(id).cloned()).map_err(|e| e.to_string())?
        } else {
            let mut data = self.rows(query).map_err(|e| e.to_string())?;
            for row in data["rows"].as_array_mut().unwrap() {
                row["title"] = json!(row["chat"].as_str().and_then(|id| titles.get(id)));
                row["agent_name"] = json!(row["agent"].as_str().and_then(|id| agents.get(id)));
            }
            data
        };
        if importing {
            data["importing"] = json!(true);
            if self.backfill.try_lock().is_ok() {
                let ledger = self.clone();
                let docs = docs.clone();
                tokio::task::spawn_blocking(move || {
                    if let Err(error) = ledger.backfill(&chats, &docs, true) {
                        tracing::warn!(%error, "could not finish importing usage");
                    }
                });
            }
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_per_call_deltas_accumulate() {
        for h in [HarnessId::Muse, HarnessId::Pi, HarnessId::Hermes] {
            let mut c = Counts::default();
            c.observe(h, 32900, 129);
            c.observe(h, 33144, 123);
            assert_eq!(c.0, Some((66044, 252)));
        }
    }

    #[test]
    fn usage_snapshots_replace() {
        for h in [HarnessId::ClaudeCode, HarnessId::Cursor] {
            let mut c = Counts::default();
            c.observe(h, 10, 4);
            c.observe(h, 19, 7);
            assert_eq!(c.0, Some((19, 7)));
        }
    }

    fn all() -> Query {
        Query { from: 0, to: now_ms()+1, map_from: None, map_to: None, progressive: false, compact: false }
    }

    #[test]
    fn usage_records_active_provider_at_start_and_persists_missing_counts() {
        let dir = tempfile::tempdir().unwrap();
        let snapshot = serde_json::from_value(json!({"accounts":[
            {"id":"a","provider":"one","harness":"pi","active":true},
            {"id":"b","provider":"two","harness":"pi","active":true,"email":"b@example.com"}
        ],"warnings":[]})).unwrap();
        let (sender, rx) = watch::channel(Some(snapshot));
        let ledger = Ledger::open(dir.path(), rx.clone()).unwrap();
        let mut turn = ledger.begin("c", Some("agent".into()), HarnessId::Pi, "two/model".into());
        sender.send_replace(None);
        turn.observe(&AgentEvent::Usage { input_tokens: 9, output_tokens: 2 });
        turn.finish(DoneStatus::Completed);
        ledger.begin("d", None, HarnessId::Codex, "".into()).finish(DoneStatus::Interrupted);
        drop(ledger);
        let reopened = Ledger::open(dir.path(), rx).unwrap();
        let data = reopened.rows(all()).unwrap();
        assert_eq!(data["rows"][0]["account"], "b");
        assert_eq!(data["rows"][0]["label"], "b@example.com");
        assert_eq!(data["rows"][0]["input"], 9);
        assert_eq!(data["tracked_since"], data["rows"][0]["end"]);
        assert!(data["rows"][1]["input"].is_null());
        assert_eq!(data["rows"][1]["outcome"], "interrupted");
    }

    #[test]
    fn usage_prefers_chat_pin_over_harness_default() {
        let dir = tempfile::tempdir().unwrap();
        let snapshot = serde_json::from_value(json!({"accounts":[
            {"id":"a","harness":"muse","active":true},
            {"id":"b","harness":"muse","active":false}
        ],"warnings":[]})).unwrap();
        let ledger = Ledger::open(dir.path(), watch::channel(Some(snapshot)).1).unwrap()
            .with_pins(|_, _| Some("b".into()));
        ledger.begin("c", None, HarnessId::Muse, String::new()).finish(DoneStatus::Completed);
        assert_eq!(ledger.rows(all()).unwrap()["rows"][0]["account"], "b");
    }

    /// What a report costs here: on a profile's copy (`USAGE_PROFILE`, a
    /// folder with copies of `docs.sqlite3` and `usage.sqlite3`; never the
    /// profile itself), then on a ledger of `USAGE_TURNS` turns a month.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "a measurement: USAGE_PROFILE=<a copy of a profile's folder>"]
    async fn usage_report_cost() {
        use std::time::Instant;
        let dir = std::path::PathBuf::from(std::env::var("USAGE_PROFILE").expect("USAGE_PROFILE"));
        let store = std::sync::Arc::new(wavex_sync::DocsStore::open(&dir).unwrap());
        let docs = DocHost::new(store.clone(), crate::doc_host::DocHostConfig {
            device_id: "bench".into(), default_harness: HarnessId::Mock, edge: None });
        let t = Instant::now();
        let workspace = WorkspaceHost::open(store, crate::workspace_host::WorkspaceHostConfig {
            device_id: "bench".into(), device_name: "bench".into(), platform: "windows".into(),
            org_id: "org".into(), user_id: "user".into(), edge: None, local_only: true }).unwrap();
        println!("workspace opened in {:?}", t.elapsed());
        for _ in 0..2 {
            let t = Instant::now();
            let n = workspace.read_chats().unwrap().len();
            println!("read_chats: {n} chats in {:?}", t.elapsed());
        }
        let day = 86_400_000;
        let measure = |name: &str, ledger: &std::sync::Arc<Ledger>| {
            let now = now_ms();
            for (range, days) in [("day", 1), ("week", 7), ("month", 30)] {
                for compact in [false, true] {
                    let q = Query { from: now - 2 * days * day, to: now, map_from: Some(now - day), map_to: Some(now),
                        progressive: true, compact };
                    let t = Instant::now();
                    let v = ledger.report(q, &workspace, &docs).unwrap();
                    let made = t.elapsed();
                    let t = Instant::now();
                    let bytes = serde_json::to_vec(&v).unwrap();
                    let wire = t.elapsed();
                    let t = Instant::now();
                    let _: Value = serde_json::from_slice(&bytes).unwrap();
                    let read = t.elapsed();
                    println!("{name} {range}{}: {} rows, report {made:?}, json {wire:?} ({} KB), read {read:?}",
                        if compact { " compact" } else { "" }, v["rows"].as_array().unwrap().len(), bytes.len() / 1024);
                }
            }
        };
        let real = std::sync::Arc::new(Ledger::open(&dir, watch::channel(None).1).unwrap());
        measure("profile", &real);
        let turns: i64 = std::env::var("USAGE_TURNS").ok().and_then(|v| v.parse().ok()).unwrap_or(20_000);
        let big = tempfile::tempdir().unwrap();
        let ledger = std::sync::Arc::new(Ledger::open(big.path(), watch::channel(None).1).unwrap());
        {
            let mut db = ledger.db();
            let tx = db.transaction().unwrap();
            let now = now_ms();
            for i in 0..turns * 2 {
                let start = now - 60 * day + i * (60 * day / (turns * 2));
                Row { chat: &format!("chat-{}", i % 400), agent: Some(&format!("agent-{}", i % 24)),
                    harness: "codex", model: "m", provider: None, account: Some("a"), label: None,
                    started: start, finished: start + 60_000, outcome: "completed", counts: Some((1000, 100)) }
                    .insert(&tx, Some(&i.to_string())).unwrap();
            }
            tx.execute("UPDATE meta SET imported=1", []).unwrap();
            tx.commit().unwrap();
        }
        measure(&format!("{turns} turns a month"), &ledger);
    }

    #[test]
    fn usage_compact_rows_carry_what_the_rows_do() {
        let dir = tempfile::tempdir().unwrap();
        let snapshot = serde_json::from_value(json!({"accounts":[
            {"id":"a","provider":"one","harness":"pi","active":true,"email":"a@example.com"}
        ],"warnings":[]})).unwrap();
        let ledger = Ledger::open(dir.path(), watch::channel(Some(snapshot)).1).unwrap();
        let mut turn = ledger.begin("c", Some("agent".into()), HarnessId::Pi, "one/model".into());
        turn.observe(&AgentEvent::Usage { input_tokens: 9, output_tokens: 2 });
        turn.finish(DoneStatus::Completed);
        ledger.begin("c", None, HarnessId::Codex, "".into()).finish(DoneStatus::Interrupted);
        ledger.begin("d", None, HarnessId::Codex, "".into()).finish(DoneStatus::Completed);
        let rows = ledger.rows(all()).unwrap();
        let compact = ledger.compact_rows(&all(), |id| (id == "c").then(|| "Fix it".to_owned()),
            |id| (id == "agent").then(|| "Ada".to_owned())).unwrap();
        assert_eq!(compact["tracked_since"], rows["tracked_since"]);
        assert_eq!(compact["columns"], json!(COMPACT_COLUMNS));
        let words = compact["words"].as_array().unwrap();
        assert!(words[0].is_null());
        // Each word once: "c", "agent", "pi", "one/model", "a", "a@example.com", "Fix it", "Ada", "codex", "", "d".
        assert_eq!(words.len(), 12);
        let word = |row: &Value, at: usize| words[row[at].as_u64().unwrap() as usize].clone();
        let made = compact["rows"].as_array().unwrap();
        assert_eq!(made.len(), 3);
        for (full, row) in rows["rows"].as_array().unwrap().iter().zip(made) {
            for (at, key) in ["chat", "agent", "harness", "model", "account", "label"].iter().enumerate() {
                assert_eq!(word(row, at), full[*key], "{key}");
            }
            assert_eq!(row[8], full["start"]);
            assert_eq!(row[9], full["end"]);
            assert_eq!(row[10], full["input"]);
            assert_eq!(row[11], full["output"]);
        }
        assert_eq!(word(&made[0], 6), "Fix it");
        assert_eq!(word(&made[0], 7), "Ada");
        assert!(word(&made[1], 7).is_null());
        assert!(word(&made[2], 6).is_null());
    }

    #[test]
    fn usage_import_is_device_local_idempotent_and_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(dir.path(), watch::channel(None).1).unwrap();
        let chat = serde_json::from_value(json!({"id":"c","deviceId":"here","archived":false,
            "createdAt":"2026-01-01T00:00:00Z", "agentId":"ada"})).unwrap();
        let now = now_ms();
        let entry = SessionMessageEntry { id: "m".into(), role: MessageRole::Assistant,
            parts: vec![], created_at: now-2000, device_id:"here".into(),
            status: Some(MessageStatus::Complete), continuation_of: None, duration_ms: Some(750) };
        for _ in 0..2 {
            ledger.import(&chat, "here", now, vec![entry.clone(),
                SessionMessageEntry { id:"other".into(), device_id:"there".into(), ..entry.clone() },
                SessionMessageEntry { id:"live".into(), created_at:now, ..entry.clone() },
            ]).unwrap();
        }
        let data = ledger.rows(all()).unwrap();
        assert!(data["tracked_since"].is_null());
        assert_eq!(data["rows"].as_array().unwrap().len(), 1);
        assert_eq!(data["rows"][0]["end"], now-1250);
        assert_eq!(data["rows"][0]["agent"], "ada");
        assert!(data["rows"][0]["output"].is_null());
        let mut q = Query { from: now-1000, ..all() };
        assert_eq!(ledger.rows(Query { from: now-1000, ..all() }).unwrap()["rows"], json!([]));
        q.map_from = Some(now-1800);
        q.map_to = Some(now-1500);
        assert_eq!(ledger.rows(q).unwrap()["rows"], data["rows"]);
        ledger.db().execute("UPDATE turns SET finished_at=?", [now-RETENTION-1]).unwrap();
        assert_eq!(ledger.rows(all()).unwrap()["rows"], json!([]));
    }
}
