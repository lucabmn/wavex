//! Device-local handover journal. The source's Outgoing -> Committed
//! transaction is the sole decision. A prepared receiver cannot dispatch,
//! even if a replicated registry row gets there before the decision message.
//! Losing the reply after commit can only cause a repeat of that decision.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tokio::sync::{RwLock, watch};

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub(crate) enum Phase {
    Outgoing, Cancelling, Committed, Away, Aborting, Aborted,
    Receiving, Prepared, Home, Discarded,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Code {
    Comparison, DetachedHead, GitOperation, Unmerged, Submodule, NoCommonCommit,
    TooLarge, UnsupportedFile, SourceChanged, NoSpace, CloneFailed, Other,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Reason {
    pub code: Code,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl Code {
    pub fn file(self, path: &str) -> Reason {
        Reason { code: self, path: Some(path.into()) }
    }

    pub fn reason(self) -> Reason {
        Reason { code: self, path: None }
    }
}

// Peer RPC failures cross the device link as strings. Only transmit the
// stable code and optional repository-relative path, never Git stderr.
impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&serde_json::to_string(self).map_err(|_| std::fmt::Error)?)
    }
}
impl std::error::Error for Reason {}

impl Reason {
    pub fn classify(err: &anyhow::Error) -> Self {
        if let Some(reason) = err.downcast_ref::<Self>() { return reason.clone(); }
        if let Ok(reason) = serde_json::from_str::<Self>(&err.to_string()) { return reason; }
        if err.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::StorageFull)
            || err.downcast_ref::<rusqlite::Error>().is_some_and(|e|
                e.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull))
            || Self::disk_full(&err.to_string())
        {
            return Code::NoSpace.reason();
        }
        match err.to_string().as_str() {
            "tooLarge" => Code::TooLarge,
            "source changed" | "chat changed" | "settings changed" | "HEAD changed" => Code::SourceChanged,
            _ => Code::Other,
        }.reason()
    }

    pub fn disk_full(message: &str) -> bool {
        let msg = message.to_ascii_lowercase();
        ["no space left", "disk full", "disk is full", "not enough space on the disk"]
            .iter().any(|s| msg.contains(s))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Progress {
    pub chat_id: String,
    pub to_device_id: String,
    pub state: String,
    pub sent: usize,
    pub total: usize,
    pub error: Option<String>,
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasons: Vec<Reason>,
    pub started_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Row {
    pub id: String,
    pub peer: String,
    pub phase: Phase,
    pub status: Progress,
    pub location: Option<Location>,
    pub stage: Option<String>,
    #[serde(default)]
    pub resume_turn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation: Option<Automation>,
    #[serde(default)]
    pub draft: Option<serde_json::Value>,
    #[serde(default)]
    pub unavailable_model: Option<String>,
    pub checksum: String,
    pub folder: Option<String>,
    pub origin: Option<String>,
    pub relative: String,
}

/// Prepared on disk with the checkout. Nothing in this record is executable
/// until the sender's decision arrives. Older peers omit both fields.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Automation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal: Option<crate::goals::Job>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pr_care: Option<crate::pr_care::Link>,
}

impl std::fmt::Debug for Automation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Automation").field("goal", &self.goal.is_some())
            .field("pr_care", &self.pr_care.is_some()).finish()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Location {
    pub cwd: String,
    pub checkout: String,
    pub branch: String,
    pub tree: String,
    pub from_name: String,
    pub to_name: String,
}

struct Inner {
    db: Option<Connection>,
    rows: HashMap<String, Row>,
    events: HashMap<String, watch::Sender<Option<Progress>>>,
    gates: HashMap<(String, bool), Weak<RwLock<()>>>,
}

pub(crate) struct Book {
    state: Mutex<Inner>,
    unreadable: HashSet<String>,
    pub drafts: watch::Sender<HashMap<String, serde_json::Value>>,
    pub receiver: tokio::sync::Mutex<()>,
    pub stop: tokio_util::sync::CancellationToken,
    pub recovery: std::sync::atomic::AtomicBool,
}

impl Book {
    pub fn open(dir: &Path) -> Self {
        let path = dir.join("chat-moves.sqlite3");
        match Self::load(&path) {
            Ok(book) => book,
            Err(error) => {
                tracing::warn!(%error, "move journal unavailable, moves disabled until restart");
                // Never rename a database another process may still be using.
                if let Some(sql) = error.downcast_ref::<rusqlite::Error>()
                    && matches!(sql.sqlite_error_code(), Some(rusqlite::ErrorCode::DatabaseCorrupt
                        | rusqlite::ErrorCode::NotADatabase))
                {
                    let backup = format!("chat-moves.sqlite3.damaged-{}", uuid::Uuid::new_v4());
                    for suffix in ["", "-journal", "-wal", "-shm"] {
                        let original = dir.join(format!("chat-moves.sqlite3{suffix}"));
                        if let Err(e) = std::fs::rename(original, dir.join(format!("{backup}{suffix}"))) {
                            if e.kind() != std::io::ErrorKind::NotFound {
                                tracing::warn!(error = %e, "could not set damaged move journal aside");
                            }
                            if suffix.is_empty() { break; }
                        }
                    }
                }
                Self::new(None, HashMap::new(), HashSet::new())
            }
        }
    }

    fn load(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch("PRAGMA synchronous=FULL;
            CREATE TABLE IF NOT EXISTS receipts(chat TEXT, id TEXT, peer TEXT, PRIMARY KEY(chat,id,peer));
            CREATE TABLE IF NOT EXISTS moves(chat TEXT PRIMARY KEY, body BLOB NOT NULL);")?;
        let mut rows = HashMap::new();
        let mut unreadable = HashSet::new();
        {
            let mut query = db.prepare("SELECT chat,body FROM moves")?;
            let mut cursor = query.query([])?;
            while let Some(row) = cursor.next()? {
                let key: String = row.get(0)?;
                let record = row.get_ref(1)?.as_bytes().ok()
                    .and_then(|bytes| serde_json::from_slice::<Row>(bytes).ok());
                if let Some(record) = record.filter(|r| r.status.chat_id == key) {
                    rows.insert(key, record);
                } else {
                    tracing::warn!(chat = %key, "unreadable move record, moves disabled for this chat");
                    unreadable.insert(key);
                }
            }
        }
        let book = Self::new(Some(db), rows, unreadable);
        // At boot there can be no still-running pre-decision sender.
        for mut row in book.pending() {
            if matches!(row.phase, Phase::Outgoing | Phase::Cancelling) {
                let previous = row.phase;
                row.phase = Phase::Aborting;
                row.status.state = "failed".into();
                row.status.error = Some("offline".into());
                row.status.reasons = vec![Code::Other.reason()];
                row.status.detail = Some(serde_json::json!({"reasons":row.status.reasons}).to_string());
                book.replace(row, previous)?;
            }
        }
        Ok(book)
    }

    fn new(db: Option<Connection>, rows: HashMap<String, Row>, unreadable: HashSet<String>) -> Self {
        let mut drafts = HashMap::new();
        for row in rows.values().filter(|r| matches!(r.phase, Phase::Home | Phase::Aborted)) {
            if let Some(draft) = &row.draft {
                drafts.insert(row.status.chat_id.clone(), serde_json::json!({"id":row.id,"draft":draft}));
            }
        }
        Self {
            unreadable,
            drafts: watch::channel(drafts).0,
            state: Mutex::new(Inner { db, rows, events: Default::default(), gates: Default::default() }),
            receiver: Default::default(), stop: Default::default(), recovery: Default::default(),
        }
    }

    pub fn available(&self, chat: &str) -> bool {
        !self.unreadable.contains(chat) && self.lock().db.is_some()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn gate(&self, chat: &str) -> Arc<RwLock<()>> {
        self.chat_lock(chat, false)
    }

    // Workers may themselves take the queue and dispatch locks. Drain
    // them first, before taking either of those locks in the move.
    pub fn background(&self, chat: &str) -> Arc<RwLock<()>> {
        self.chat_lock(chat, true)
    }

    fn chat_lock(&self, chat: &str, background: bool) -> Arc<RwLock<()>> {
        let mut inner = self.lock();
        let key = (chat.into(), background);
        if let Some(gate) = inner.gates.get(&key).and_then(Weak::upgrade) { return gate; }
        inner.gates.retain(|_, v| v.strong_count() > 0);
        let gate = Arc::new(RwLock::new(()));
        inner.gates.insert(key, Arc::downgrade(&gate));
        gate
    }

    pub fn row(&self, chat: &str) -> Option<Row> {
        self.lock().rows.get(chat).cloned()
    }

    pub fn pending(&self) -> Vec<Row> {
        self.lock().rows.values().filter(|r| matches!(r.phase, Phase::Outgoing | Phase::Cancelling | Phase::Committed | Phase::Aborting))
            .cloned().collect()
    }

    pub fn outgoing(&self, chat: &str) -> bool {
        self.lock().rows.get(chat).is_some_and(|r| matches!(r.phase, Phase::Outgoing | Phase::Cancelling))
    }

    pub fn blocked(&self, chat: &str) -> bool {
        self.lock().rows.get(chat).is_some_and(|r| matches!(r.phase,
            Phase::Committed | Phase::Away | Phase::Receiving | Phase::Prepared | Phase::Discarded))
    }

    pub fn watch(&self, chat: &str) -> watch::Receiver<Option<Progress>> {
        let mut inner = self.lock();
        let initial = inner.rows.get(chat).map(|r| r.status.clone());
        inner.events.retain(|_, tx| tx.receiver_count() > 0);
        inner.events.entry(chat.into()).or_insert_with(|| watch::channel(initial).0).subscribe()
    }

    pub fn emit(&self, row: &Row) {
        let inner = self.lock();
        let key = &row.status.chat_id;
        if inner.rows.get(key).is_some_and(|r| r.id == row.id && r.phase == row.phase)
            && let Some(tx) = inner.events.get(key)
        {
            tx.send_replace(Some(row.status.clone()));
        }
    }

    pub fn received(&self, chat: &str, id: &str, peer: &str) -> Result<bool> {
        Ok(self.lock().db.as_ref().context("move journal unavailable")?.query_row("SELECT EXISTS(SELECT 1 FROM receipts WHERE chat=?1 AND id=?2 AND peer=?3)",
            [chat, id, peer], |r| r.get(0))?)
    }

    // An abort can overtake a delayed begin on a replacement connection.
    // Keep this tombstone even after an unrelated move takes its place.
    pub fn reject(&self, chat: &str, id: &str, peer: &str) -> Result<()> {
        let id = uuid::Uuid::parse_str(id)?;
        self.lock().db.as_ref().context("move journal unavailable")?.execute("INSERT OR IGNORE INTO receipts VALUES (?1,?2,?3)",
            [chat, &format!("abort/{id}"), peer])?;
        Ok(())
    }

    fn put(inner: &mut Inner, row: Row) -> Result<()> {
        let key = row.status.chat_id.clone();
        let body = serde_json::to_vec(&row)?;
        let tx = inner.db.as_mut().context("move journal unavailable")?.transaction()?;
        tx.execute("INSERT OR REPLACE INTO moves(chat,body) VALUES(?1,?2)", rusqlite::params![key, body])?;
        if row.phase == Phase::Home {
            tx.execute("INSERT OR IGNORE INTO receipts VALUES (?1,?2,?3)", [&key, &row.id, &row.peer])?;
        }
        tx.commit()?;
        if let Some(tx) = inner.events.get(&key) { tx.send_replace(Some(row.status.clone())); }
        inner.rows.insert(key, row);
        Ok(())
    }

    pub fn begin(&self, row: Row) -> Result<()> {
        ensure!(self.available(&row.status.chat_id), "move journal unavailable");
        let mut inner = self.lock();
        if row.phase == Phase::Receiving {
            let stale: bool = inner.db.as_ref().context("move journal unavailable")?.query_row(
                "SELECT EXISTS(SELECT 1 FROM receipts WHERE chat=?1 AND (id=?2 OR id='abort/'||?2) AND peer=?3)",
                [&row.status.chat_id, &row.id, &row.peer], |r| r.get(0))?;
            ensure!(!stale, "conflict");
        }
        if let Some(old) = inner.rows.get(&row.status.chat_id) {
            ensure!(old.id != row.id && matches!((old.phase, row.phase),
                (Phase::Aborted | Phase::Home, Phase::Outgoing) |
                (Phase::Away | Phase::Discarded, Phase::Receiving)), "conflict");
        }
        let key = row.status.chat_id.clone();
        Self::put(&mut inner, row)?;
        self.drafts.send_if_modified(|map| map.remove(&key).is_some());
        Ok(())
    }

    pub fn replace(&self, row: Row, expected: Phase) -> Result<()> {
        let mut inner = self.lock();
        ensure!(inner.rows.get(&row.status.chat_id).is_some_and(|old|
            old.phase == expected && old.id == row.id && old.peer == row.peer), "conflict");
        let key = row.status.chat_id.clone();
        let draft = row.draft.as_ref().map(|d| serde_json::json!({"id":row.id,"draft":d}));
        let home = matches!(row.phase, Phase::Home | Phase::Aborted);
        Self::put(&mut inner, row)?;
        if home {
            self.drafts.send_modify(|map| {
                if let Some(d) = draft { map.insert(key, d); } else { map.remove(&key); }
            });
        }
        Ok(())
    }
}
