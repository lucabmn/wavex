//! The Loro commit is the decision point. A durable intent describes the
//! file changes and the archive before any file in the checkout is touched.
mod files;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use wavex_doc::{
    MessagePart, MessageRole, MessageStatus, SessionCommandEntry, SessionCommandPayload,
    SessionCommandStatus, SessionMessageEntry as Entry,
};
use wavex_proto::Chat;
use wavex_rpc::methods;

use crate::{ChatDocHandle, DocHost, SessionsEngine, WorkspaceHost};

type Result<T> = std::result::Result<T, String>;

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn save(path: &Path, data: &impl Serialize) -> Result<()> {
    crate::runner::write_private_atomic(path, &serde_json::to_vec(data).map_err(error)?).map_err(error)
}

// Keep the small transcript undo record even when its byte images expire.
// The two stores have separate budgets so a busy repository cannot evict
// every other chat's most recent undo.
fn trim_undos(dir: &Path) {
    let mut files = vec![];
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|s| s != "undo") {
            continue;
        }
        if let Ok(meta) = entry.metadata()
            && let Ok(time) = meta.modified()
            && meta.is_file()
        {
            files.push((time, meta.len(), path));
        }
    }
    files.sort_by_key(|(time, _, _)| std::cmp::Reverse(*time));
    let mut remaining = files::TOTAL as u64;
    for (time, len, path) in files {
        if len <= remaining && time.elapsed().unwrap_or_default().as_millis() <= files::AGE as u128 {
            remaining -= len;
        } else if let Ok(bytes) = fs::read(&path)
            && let Ok(mut intent) = serde_json::from_slice::<Intent>(&bytes)
            && !intent.changes.is_empty()
        {
            intent.changes.clear();
            let _ = save(&path, &intent);
        }
    }
}

pub(crate) struct Store {
    dir: PathBuf,
    ledger: Mutex<files::Ledger>,
    edits: tokio::sync::Mutex<()>,
    cutting: Mutex<HashSet<String>>,
    generations: Mutex<HashMap<String, u64>>,
}

struct Editing<'a>(&'a Store, String);
impl Drop for Editing<'_> {
    fn drop(&mut self) {
        lock(&self.0.cutting).remove(&self.1);
    }
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            ledger: Mutex::default(),
            edits: tokio::sync::Mutex::new(()),
            cutting: Mutex::default(),
            generations: Mutex::default(),
        }
    }

    fn path(&self, chat: &str, ext: &str) -> PathBuf {
        self.dir.join(format!("{:x}.{ext}", Sha256::digest(chat.as_bytes())))
    }

    pub fn editing(&self, chat: &str) -> bool {
        lock(&self.cutting).contains(chat)
    }

    pub fn generation(&self, chat: &str) -> u64 {
        lock(&self.generations).get(chat).copied().unwrap_or_default()
    }

    pub async fn start(self: &Arc<Self>, chat: &str, cwd: &str, message: &str) {
        let (store, chat, path, message) =
            (self.clone(), chat.to_owned(), PathBuf::from(cwd), message.to_owned());
        let started = std::time::Instant::now();
        let capture = tokio::task::spawn_blocking(move || {
            let mut ledger = lock(&store.ledger);
            if started.elapsed() < Duration::from_millis(500) {
                ledger.start(&store.dir.join("turns"), &chat, &path, message, started);
            }
        });
        // A slow or unreachable repository loses snapshot coverage, never
        // the prompt. A late capture cannot be used as a pre-turn image.
        let _ = tokio::time::timeout(Duration::from_millis(600), capture).await;
    }

    pub fn finish(self: &Arc<Self>, chat: &str) {
        let (store, chat, at) = (self.clone(), chat.to_owned(), now());
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn_blocking(move || {
                lock(&store.ledger).finish_until(&store.dir.join("turns"), &chat, at);
            });
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Intent {
    token: String,
    chat: String,
    archive: String,
    start: usize,
    edited: String,
    undo: bool,
    changes: Vec<files::Change>,
    children: Vec<String>,
    queued: Vec<String>,
}

pub(crate) fn handles(method: &str) -> bool {
    matches!(method, methods::PLAN_CHAT_REWIND | methods::REWIND_CHAT | methods::UNDO_CHAT_REWIND)
}

fn user(e: &Entry) -> bool {
    e.role == MessageRole::User
        && !e.id.starts_with("delegated-")
        && !e.id.starts_with("pr-care-")
        && !e
            .parts
            .iter()
            .any(|p| matches!(p, MessagePart::Text { text,.. } if crate::pr_care::automatic(text)))
}

fn target(entries: &[Entry], message: &str) -> Option<usize> {
    entries.iter().position(|e| e.id == message && user(e))
}

fn settle(entries: &mut [Entry]) {
    for e in entries {
        if e.status == Some(MessageStatus::Streaming) {
            e.status = Some(MessageStatus::Complete);
        }
        for part in &mut e.parts {
            match part {
                MessagePart::Input { resolved, answers, .. } if !*resolved => {
                    *resolved = true;
                    *answers = Some(vec![]);
                }
                MessagePart::Tool { subagent_status: Some(state), .. }
                    if *state == wavex_doc::SubagentStatus::Running =>
                {
                    *state = wavex_doc::SubagentStatus::Failed
                }
                _ => {}
            }
        }
    }
}

fn read(handle: &ChatDocHandle) -> Result<Vec<Entry>> {
    let entries = handle.doc().read_entries_whole().map_err(error)?;
    if entries.len() != handle.doc().doc().get_list("messages").len() {
        return Err("Cannot safely read every message".into());
    }
    Ok(entries)
}

fn check_undo(intent: &Intent, entries: &[Entry], earlier: &str, token: Option<String>) -> Result<()> {
    if intent.archive != earlier
        || intent.undo
        || token.as_deref() != Some(&intent.token)
        || entries.get(intent.start).is_none_or(|e| e.id != intent.edited)
        || entries[intent.start + 1..].iter().any(user)
    {
        return Err("The conversation has moved on. Open the archived chat instead.".into());
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) struct Service {
    pub docs: DocHost,
    pub sessions: SessionsEngine,
    pub workspace: WorkspaceHost,
}

impl Service {
    fn chat(&self, id: &str) -> Result<Chat> {
        if self.workspace.team_device().is_some() || self.docs.is_guest_chat(id) {
            return Err("Only the chat owner can edit a sent message".into());
        }
        self.workspace
            .chat(id)
            .map_err(error)?
            .filter(|c| c.member_id.is_none())
            .ok_or("Chat not found".into())
    }

    fn children(&self, chat: &str, suffix: &[Entry]) -> (usize, Vec<String>) {
        let since = suffix.first().map_or(i64::MAX, |m| m.created_at);
        let mut chats: HashSet<_> = self
            .workspace
            .read_chats()
            .unwrap_or_default()
            .into_iter()
            .filter(|c| c.parent_chat_id.as_deref() == Some(chat) && c.created_at.timestamp_millis() >= since)
            .map(|c| c.id)
            .collect();
        let mut tasks = vec![];
        for task in self.sessions.delegations().of_parent(chat) {
            if task.created_at.timestamp_millis() >= since
                || suffix.iter().any(|e| e.id == task.parent_turn_id)
            {
                chats.insert(task.child_chat_id);
                tasks.push(task.task_id);
            }
        }
        (chats.len(), tasks)
    }

    async fn files(&self, chat: &str, suffix: &[Entry], stopped: bool) -> Result<files::Plan> {
        let ids: Vec<_> =
            suffix.iter().filter(|e| e.role == MessageRole::User).map(|e| e.id.clone()).collect();
        let store = self.docs.rewinds().clone();
        let chat = chat.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut ledger = lock(&store.ledger);
            let dir = store.dir.join("turns");
            if stopped {
                ledger.finish(&dir, &chat);
            }
            ledger.plan(&dir, &chat, &ids.iter().map(String::as_str).collect::<Vec<_>>())
        })
        .await
        .map_err(error)
    }

    fn archive(&self, mut row: Chat, archive: &str, entries: &[Entry]) -> Result<()> {
        row.id = archive.into();
        row.archived = true;
        row.title = Some(format!("{}, before the edit", row.title.as_deref().unwrap_or("Chat")));
        row.created_at = chrono::Utc::now();
        row.parent_chat_id = None;
        row.child_kind = None;
        row.agent_id = None;
        row.task = None;
        row.sleep = None;
        row.harness_session_id = None;
        row.harness_session_cwd = None;
        row.harness_session_harness = None;
        row.room_gen = Some(2);
        let target = self.docs.open(archive).map_err(error)?;
        let mut history = entries.to_vec();
        settle(&mut history);
        target.doc().rewind(&[], 0, &history, None, archive).map_err(error)?;
        self.docs.persist_fork(&target).map_err(error)?;
        self.workspace.import_chat_row(&row).map_err(error)?;
        self.workspace.persist_registry().map_err(error)
    }

    fn replacement(
        &self,
        handle: &ChatDocHandle,
        old: &Entry,
        chat: &str,
        params: &Value,
        message: &str,
    ) -> Result<(Entry, SessionCommandEntry)> {
        let text = params["text"].as_str().ok_or("Missing text")?;
        let attachments: Vec<String> = if params["attachments"].is_null() {
            handle
                .doc()
                .read_commands_whole()
                .map_err(error)?
                .into_iter()
                .rev()
                .find_map(|c| match c.payload {
                    SessionCommandPayload::Run { request, message_id } if message_id == old.id => {
                        Some(request.attachments)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| crate::doc_host::previous_attachments(old))
        } else {
            serde_json::from_value(params["attachments"].clone()).map_err(error)?
        };
        if text.trim().is_empty() && attachments.is_empty() {
            return Err("Empty message".into());
        }
        let prompt = crate::doc_host::queued_message_prompt(text, &attachments);
        let mut request =
            self.docs.request_from_chat_row(chat, &prompt).ok_or("Missing chat configuration")?;
        request.attachments = attachments;
        request.resume = None;
        request.worktree = None;
        let entry = Entry {
            id: message.into(),
            role: MessageRole::User,
            created_at: now(),
            device_id: self.docs.device_id().into(),
            status: Some(MessageStatus::Complete),
            duration_ms: None,
            continuation_of: None,
            parts: vec![MessagePart::Text { id: "t0".into(), text: prompt }],
        };
        let command = SessionCommandEntry {
            id: id(),
            payload: SessionCommandPayload::Run { request, message_id: message.into() },
            issued_by: entry.device_id.clone(),
            issued_at: entry.created_at,
            based_on: None,
            expires_at: Some(i64::MAX),
            status: SessionCommandStatus::Pending,
            resolution: None,
        };
        Ok((entry, command))
    }

    pub async fn handle(&self, method: &str, params: Value) -> Result<Value> {
        let chat = params["chatId"].as_str().ok_or("Missing chatId")?;
        let message = params["messageId"].as_str().unwrap_or("");
        let row = self.chat(chat)?;
        let host = self.docs.hosts(chat) && row.device_id == self.docs.device_id();
        let store = self.docs.rewinds();
        if method == methods::PLAN_CHAT_REWIND {
            let mut blockers = vec![];
            let entries = if host {
                read(self.docs.open(chat).map_err(error)?.as_ref())?
            } else {
                blockers.push("notHost");
                vec![]
            };
            let index = target(&entries, message);
            if host && index.is_none() {
                blockers.push("notUserMessage");
            }
            if store.editing(chat) || self.sessions.revival_pending(chat) {
                blockers.push("moving");
            }
            let suffix = &entries[index.unwrap_or(entries.len())..];
            let running = self.sessions.turn_in_flight(chat);
            let plan = self.files(chat, suffix, !running && host).await?;
            return Ok(json!({
                "messages":suffix.len(),"turns":suffix.iter().filter(|e| e.role == MessageRole::User).count(),
                "running":running,"session":"text","files":plan.view(),"commits":plan.commits,
                "children":self.children(chat,suffix).0,"blockers":blockers
            }));
        }
        if !host {
            return Err("Not the chat host".into());
        }
        if self.sessions.care().is_some_and(|care| care.reviewing(chat)) {
            return Err("A review cannot be rewound".into());
        }
        let undo = method == methods::UNDO_CHAT_REWIND;
        if !undo && !matches!(params["files"].as_str(), Some("restore" | "keep")) {
            return Err("Choose whether to restore files".into());
        }
        let _edits = store.edits.lock().await;
        self.sessions.wait_for_recovery(chat).await;
        let handle = self.docs.open(chat).map_err(error)?;
        let _commands = handle.command_drain_lock.lock().await;
        let _queue = handle.drain_lock.lock().await;
        let pending = store.path(chat, "pending");
        if pending.exists() {
            return Err("An earlier edit needs recovery".into());
        }
        let before = read(&handle)?;
        let mut previous = None;
        let token = id();
        let edited = format!("rewind-{token}");
        let mut command = None;
        let (archive, start, replacement) = if undo {
            let earlier = params["earlierChatId"].as_str().ok_or("Missing earlierChatId")?;
            let saved = fs::read(store.path(chat, "undo")).map_err(|_| "No edit to undo")?;
            let last: Intent = serde_json::from_slice(&saved).map_err(error)?;
            if last.chat != chat {
                return Err("Wrong conversation".into());
            }
            check_undo(&last, &before, earlier, handle.doc().rewind_id())?;
            let old = self.docs.open(earlier).map_err(error)?;
            let entries = read(&old)?;
            if entries.len() <= last.start || before[..last.start] != entries[..last.start] {
                return Err("The archive has changed".into());
            }
            let start = last.start;
            previous = Some(last);
            (earlier.to_owned(), start, entries[start..].to_vec())
        } else {
            let start = target(&before, message).ok_or("Select a sent user message")?;
            let (entry, send) = self.replacement(&handle, &before[start], chat, &params, &edited)?;
            command = Some(send);
            (id(), start, vec![entry])
        };
        lock(&store.cutting).insert(chat.into());
        let _editing = Editing(store, chat.to_owned());
        self.sessions.terminate(chat).await.map_err(error)?;
        if self.sessions.has_run(chat)
            || self.sessions.turn_in_flight(chat)
            || self.sessions.revival_pending(chat)
        {
            return Err("The previous turn has not stopped yet".into());
        }
        let entries = read(&handle)?;
        if !self.docs.hosts(chat)
            || entries.get(..start) != before.get(..start)
            || entries[start..]
                .iter()
                .filter(|e| user(e))
                .map(|e| &e.id)
                .ne(before[start..].iter().filter(|e| user(e)).map(|e| &e.id))
        {
            return Err("Another message arrived. Preview the edit again.".into());
        }
        let mut plan = self.files(chat, &entries[start..], true).await?;
        if let Some(last) = previous {
            plan.changes.clear();
            plan.kept.clear();
            for mut c in last.changes {
                c.reverse();
                if c.current() {
                    plan.changes.push(c);
                } else {
                    plan.kept.push(c.kept());
                }
            }
        } else if params["files"] == "keep" {
            plan.changes.clear();
        }
        let intent = Intent {
            token,
            chat: chat.into(),
            archive: archive.clone(),
            start,
            edited,
            undo,
            changes: plan.changes,
            children: self.children(chat, &entries[start..]).1,
            queued: handle.doc().read_queue().map_err(error)?.into_iter().map(|q| q.id).collect(),
        };
        let service = self.clone();
        let doc = handle.clone();
        let restored = intent.changes.len();
        // Keep the command and queue locks until the durable decision. File
        // validation can involve Git and must not block an async worker.
        tokio::task::spawn_blocking(move || -> Result<()> {
            save(&pending, &intent)?;
            let attempt = (|| -> Result<()> {
                if !undo {
                    service.archive(row, &intent.archive, &entries)?;
                }
                service.apply(&intent)?;
                if !service.docs.hosts(&intent.chat) {
                    return Err("The chat moved".into());
                }
                doc.doc()
                    .rewind(&entries, start, &replacement, command.as_ref(), &intent.token)
                    .map_err(error)
            })();
            if let Err(why) = attempt {
                service.rollback(&intent)?;
                return Err(why);
            }
            service.complete(&doc, &intent)?;
            doc.publish_messages();
            Ok(())
        })
        .await
        .map_err(error)??;
        let docs = self.docs.clone();
        let run = handle.clone();
        self.docs.spawn_worker(async move {
            docs.drain_commands(&run).await;
        });
        Ok(json!({"earlierChatId":archive,"restored":restored,"kept":plan.kept}))
    }

    fn apply(&self, intent: &Intent) -> Result<()> {
        let path = self.docs.rewinds().path(&intent.token, "writing");
        files::apply_recorded(&intent.changes, |count| save(&path, &count))
    }

    fn complete(&self, handle: &ChatDocHandle, intent: &Intent) -> Result<()> {
        let chat = &intent.chat;
        let store = self.docs.rewinds();
        self.docs.persist_fork(handle).map_err(error)?;
        self.docs.hold_rewind_queue(handle, &intent.queued).map_err(error)?;
        *lock(&store.generations).entry(chat.clone()).or_default() += 1;
        self.sessions.forget_rewound_turn(chat, &intent.children)?;
        self.workspace.set_chat_harness_session(chat, "", "", None);
        if !intent.undo {
            self.workspace.person_wrote(chat);
        }
        if intent.undo {
            let _ = fs::remove_file(store.path(chat, "undo"));
        } else {
            save(&store.path(chat, "undo"), intent)?;
            trim_undos(&store.dir);
        }
        fs::remove_file(store.path(chat, "pending")).map_err(error)?;
        let _ = fs::remove_file(store.path(&intent.token, "writing"));
        Ok(())
    }

    fn rollback(&self, intent: &Intent) -> Result<()> {
        let path = self.docs.rewinds().path(&intent.token, "writing");
        match fs::read(&path) {
            Ok(raw) => {
                let n: usize = serde_json::from_slice(&raw).map_err(error)?;
                files::rollback(intent.changes.get(..n).ok_or("Invalid restore step")?)?;
                fs::remove_file(path).map_err(error)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(error(e)),
        }
        if !intent.undo && self.workspace.chat(&intent.archive).map_err(error)?.is_some() {
            self.workspace.delete_chat(&intent.archive).map_err(error)?;
            self.workspace.persist_registry().map_err(error)?;
        }
        fs::remove_file(self.docs.rewinds().path(&intent.chat, "pending")).map_err(error)
    }

    pub fn recover(&self) {
        let store = self.docs.rewinds();
        trim_undos(&store.dir);
        for entry in fs::read_dir(&store.dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|s| s != "pending") {
                continue;
            }
            let recover = || -> Result<()> {
                let intent: Intent =
                    serde_json::from_slice(&fs::read(&path).map_err(error)?).map_err(error)?;
                if store.path(&intent.chat, "pending") != path {
                    return Err("Invalid edit record".into());
                }
                let handle = self.docs.open(&intent.chat).map_err(error)?;
                if handle.doc().rewind_id().as_deref() == Some(&intent.token) {
                    self.complete(&handle, &intent)
                } else {
                    self.rollback(&intent)
                }
            };
            if recover().is_err() {
                tracing::warn!("Could not recover a pending message edit");
            }
        }
    }
}
