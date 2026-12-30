//! The Loro commit is the decision point. A durable intent describes the
//! file changes and the archive before any file in the checkout is touched.
mod files;
mod recording;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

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
    recording: recording::Recording,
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
            recording: recording::Recording::default(),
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

    pub fn blocks_move(&self, chat: &str) -> bool {
        self.editing(chat) || self.path(chat, "pending").try_exists().unwrap_or(true)
    }

    pub fn generation(&self, chat: &str) -> u64 {
        lock(&self.generations).get(chat).copied().unwrap_or_default()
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
    #[serde(default)]
    removed: Vec<String>,
    #[serde(default)]
    frontier: Vec<u8>,
    #[serde(default)]
    taken_back: Option<String>,
    #[serde(default)]
    at: i64,
}

pub(crate) fn handles(method: &str) -> bool {
    matches!(method, methods::PLAN_CHAT_REWIND | methods::REWIND_CHAT | methods::UNDO_CHAT_REWIND)
}

fn automatic_id(id: &str) -> bool {
    ["goal-", "delegated-", "pr-care-", "review-wake-"].iter().any(|prefix| id.starts_with(prefix))
}

fn move_marker(e: &Entry) -> bool {
    e.role == MessageRole::System && e.parts.iter().any(|part|
        matches!(part, MessagePart::Switch { id, .. } if id.starts_with("move:")))
}

fn user(e: &Entry) -> bool {
    e.role == MessageRole::User
        && !automatic_id(&e.id)
        && !e
            .parts
            .iter()
            .any(|p| matches!(p, MessagePart::Text { text,.. } if crate::pr_care::automatic(text) || wavex_proto::delegation::wake_notice(text).is_some()))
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
    pub routines: Option<crate::routines::Routines>,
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

    async fn files(
        &self,
        chat: &str,
        suffix: &[Entry],
        stopped: bool,
        undo: Option<Intent>,
    ) -> Result<files::Plan> {
        // The archive and file history belong to the previous checkout.
        // Never mix its changes with captures made after arrival.
        if suffix.iter().any(move_marker) {
            return Ok(files::Plan { unavailable: true, ..Default::default() });
        }
        let ids = suffix.iter().filter(|e| e.role == MessageRole::User).map(|e| e.id.clone()).collect();
        self.docs.rewinds().plan(chat, ids, stopped, undo.map(|i| (i.at, i.changes))).await
    }

    fn archive(&self, mut row: Chat, archive: &str, entries: &[Entry], undo: bool) -> Result<()> {
        row.id = archive.into();
        row.archived = true;
        let label = if undo { "the edit taken back" } else { "before the edit" };
        row.title = Some(format!("{}, {label}", row.title.as_deref().unwrap_or("Chat")));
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
        let moves = self.workspace.moves();
        let moving = || moves.outgoing(chat) || moves.blocked(chat);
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
            if moving() || store.editing(chat) || self.sessions.revival_pending(chat) {
                blockers.push("moving");
            }
            let suffix = &entries[index.unwrap_or(entries.len())..];
            let running = self.sessions.turn_in_flight(chat);
            let plan = self.files(chat, suffix, !running && host, None).await?;
            return Ok(json!({
                "messages":suffix.len(),"turns":suffix.iter().filter(|e| e.role == MessageRole::User).count(),
                "running":running,"session":"text","files":plan.view(),"commits":plan.commits,
                "children":self.children(chat,suffix).0,"blockers":blockers
            }));
        }
        if moving() { return Err("This chat is moving or has moved to another device.".into()); }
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
        let _background = moves.background(chat).try_write_owned()
            .map_err(|_| "The chat is busy. Try editing again shortly.")?;
        if moving() || !self.docs.hosts(chat) { return Err("This chat is moving.".into()); }
        let handle = self.docs.open(chat).map_err(error)?;
        let _commands = handle.command_drain_lock.lock().await;
        let _queue = handle.drain_lock.lock().await;
        let pending = store.path(chat, "pending");
        if pending.exists() {
            self.recover_one(&pending)?;
        }
        let before = read(&handle)?;
        let mut previous = None;
        let token = id();
        let edited = format!("rewind-{token}");
        let mut command = None;
        let (archive, start, replacement) = if undo {
            let earlier = params["earlierChatId"].as_str().ok_or("Missing earlierChatId")?;
            let moved = "Undo is unavailable after a move. Open the archived chat on the previous device.";
            let boundary = before.iter().rposition(move_marker);
            let saved = fs::read(store.path(chat, "undo")).map_err(|_| {
                if boundary.is_some() { moved } else { "No edit to undo" }
            })?;
            let last: Intent = serde_json::from_slice(&saved).map_err(error)?;
            if boundary.is_some_and(|at| last.start <= at) { return Err(moved.into()); }
            if last.chat != chat {
                return Err("Wrong conversation".into());
            }
            check_undo(&last, &before, earlier, handle.doc().rewind_id())?;
            // Use the immutable prefix of the original Loro history, not
            // messages added by a person who reopened the archive.
            let entries = if last.frontier.is_empty() {
                read(self.docs.open(earlier).map_err(error)?.as_ref())?
            } else {
                let at = loro::Frontiers::decode(&last.frontier).map_err(error)?;
                let snapshot = handle.doc().doc().fork_at(&at).map_err(error)?;
                let frozen = wavex_doc::SessionDoc::from_doc(snapshot);
                let mut entries = frozen.read_entries_whole().map_err(error)?;
                if entries.len() != frozen.doc().get_list("messages").len() {
                    return Err("Incomplete earlier chat".into());
                }
                if let Some(suffix) = entries.get_mut(last.start..) {
                    settle(suffix);
                }
                entries
            };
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
        let frontier = handle.doc().doc().state_frontiers();
        let entries = read(&handle)?;
        if frontier != handle.doc().doc().state_frontiers()
            || !self.docs.hosts(chat)
            || entries.get(..start) != before.get(..start)
            || entries[start..]
                .iter()
                .filter(|e| user(e))
                .map(|e| &e.id)
                .ne(before[start..].iter().filter(|e| user(e)).map(|e| &e.id))
        {
            return Err("Another message arrived. Preview the edit again.".into());
        }
        let taken_back = (undo && entries[start..].iter().any(|e| e.role == MessageRole::Assistant)).then(id);
        let mut plan = self.files(chat, &entries[start..], true, previous).await?;
        if !undo && params["files"] == "keep" {
            plan.changes.clear();
        }
        let intent = Intent {
            token,
            chat: chat.into(),
            archive: archive.clone(),
            start,
            edited,
            undo,
            at: now(),
            removed: entries[start..]
                .iter()
                .filter(|e| e.role == MessageRole::User)
                .map(|e| e.id.clone())
                .collect(),
            taken_back: taken_back.clone(),
            frontier: frontier.encode(),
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
                    service.archive(row, &intent.archive, &entries, false)?;
                } else if let Some(taken) = &intent.taken_back {
                    service.archive(row, taken, &entries, true)?;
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
            // No rollback is possible after the Loro commit. The intent
            // survives any failure here and is retried on the next edit.
            if let Err(why) = service.complete(&doc, &intent) {
                tracing::warn!(%why,"Rewind committed with cleanup pending");
            }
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
        let mut reply = json!({"earlierChatId":archive,"restored":restored,"kept":plan.kept});
        if let Some(id) = taken_back {
            reply["takenBackChatId"] = json!(id);
        }
        Ok(reply)
    }

    fn apply(&self, intent: &Intent) -> Result<()> {
        let path = self.docs.rewinds().path(&intent.token, "writing");
        files::apply_recorded(&intent.changes, |count| save(&path, &count))
    }

    fn complete(&self, handle: &ChatDocHandle, intent: &Intent) -> Result<()> {
        let chat = &intent.chat;
        let store = self.docs.rewinds();
        *lock(&store.generations).entry(chat.clone()).or_default() += 1;
        // Invalidate queued continuations even when a disk write fails.
        let goal = self.sessions.goals().map_or(Ok(()), |g| g.rewind(chat, &intent.removed));
        let forgotten = self.sessions.forget_rewound_turn(chat, &intent.children, &intent.removed);
        let held = self.docs.hold_rewind_queue(handle, &intent.queued).map_err(error);
        self.docs.persist_fork(handle).map_err(error)?;
        if let Some(routines) = &self.routines {
            routines.rewind(chat, &intent.removed)?;
        }
        goal?;
        forgotten?;
        held?;
        self.workspace.set_chat_harness_session(chat, "", "", None);
        if !intent.undo {
            self.workspace.person_wrote(chat);
        }
        if intent.undo {
            if let Some(row) = self.workspace.chat(&intent.archive).map_err(error)?.filter(|c| c.archived)
                && !self.sessions.has_run(&row.id)
            {
                let old = self.docs.open(&row.id).map_err(error)?;
                if old.doc().rewind_id().as_deref() == Some(row.id.as_str())
                    && old.doc().read_queue().map_err(error)?.is_empty()
                    && read(&old)? == read(handle)?
                    && self.workspace.chat(&row.id).map_err(error)?.is_some_and(|c| c.archived)
                {
                    self.workspace.delete_chat(&row.id).map_err(error)?;
                }
            }
            self.workspace.persist_registry().map_err(error)?;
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
        let created = if intent.undo { intent.taken_back.as_ref() } else { Some(&intent.archive) };
        if let Some(archive) = created
            && self.workspace.chat(archive).map_err(error)?.is_some()
        {
            self.workspace.delete_chat(archive).map_err(error)?;
            self.workspace.persist_registry().map_err(error)?;
        }
        fs::remove_file(self.docs.rewinds().path(&intent.chat, "pending")).map_err(error)
    }

    fn recover_one(&self, path: &Path) -> Result<()> {
        let intent: Intent = serde_json::from_slice(&fs::read(path).map_err(error)?).map_err(error)?;
        if self.docs.rewinds().path(&intent.chat, "pending") != path {
            return Err("Invalid edit record".into());
        }
        let handle = self.docs.open(&intent.chat).map_err(error)?;
        if handle.doc().rewind_id().as_deref() == Some(&intent.token) {
            self.complete(&handle, &intent)
        } else {
            self.rollback(&intent)
        }
    }

    pub fn recover(&self) {
        let store = self.docs.rewinds();
        trim_undos(&store.dir);
        for entry in fs::read_dir(&store.dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|s| s != "pending") {
                continue;
            }
            if self.recover_one(&path).is_err() {
                tracing::warn!("Could not recover a pending message edit");
            }
        }
    }
}
