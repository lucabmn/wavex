//! Device-to-device moves. Only user RPCs can start a move. The peer
//! protocol uses the caller identity stamped by the authenticated link.
mod tree;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde::{Deserialize, Serialize};
use serde_json::{Value,json};
use wavex_proto::{Chat, HarnessId, capabilities::CHAT_MOVE_V1};
use wavex_rpc::{Caller, RpcError, RpcReply, methods, parse_params};

use super::EngineRpc;
use crate::chat_moves::{Automation, Code, Location, Phase, Progress, Reason, Row};

pub(super) const PEER: &str = "ChatMovePeerV1";

pub(super) fn public(method: &str) -> bool {
    matches!(method, methods::PLAN_CHAT_MOVE | methods::MOVE_CHAT | methods::CANCEL_CHAT_MOVE | methods::WATCH_CHAT_MOVE)
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    chat_id: String,
    #[serde(default)]
    to_device_id: String,
    folder: Option<String>,
    take_changes: Option<bool>,
    #[serde(default)]
    confirm_turn_stop: bool,
    draft: Option<Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Folder {
    state: String,
    path: Option<String>,
    repo: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Agent {
    state: String,
    label: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MovePlan {
    chat_id: String,
    from_device_id: String,
    to_device_id: String,
    busy: bool,
    folder: Folder,
    changes: tree::Changes,
    agent: Agent,
    blockers: Vec<String>,
    reasons: Vec<Reason>,
    warnings: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Inspect {
    folder: Folder,
    tips: Vec<String>,
    agent: Agent,
}

fn allowed(chat: &Chat, owner: &str) -> bool {
    chat.device_id == owner && chat.agent_id.is_none() && chat.member_id.is_none()
        && !chat.archived && !wavex_proto::voice::is_agent_voice_chat(&chat.id)
        && !wavex_proto::voice::is_orchestrator_chat(&chat.id)
}

fn clone_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://github.com/") else { return false; };
    rest.split('/').count() == 2 && rest.split('/').all(|part| !part.is_empty()
        && !matches!(part, "." | "..")
        && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
}

fn failed(error: impl std::fmt::Display) -> RpcError {
    RpcError::Failed(error.to_string())
}

impl EngineRpc {
    pub(super) fn check_move_caller(&self, method: &str) -> Result<(), RpcError> {
        let own = match wavex_rpc::caller() {
            Caller::Local => method != PEER,
            Caller::Peer { runner: false, user: Some(user), device: Some(id) } =>
                user == self.workspace.owner() && !id.is_empty() && !wavex_proto::is_chat_machine(&id),
            _ => false,
        };
        if !own || self.workspace.team_device().is_some() || wavex_proto::is_chat_machine(self.workspace.device_id()) {
            return Err(failed("notYours"));
        }
        Ok(())
    }

    fn busy(&self, chat: &str) -> bool {
        self.sessions.turn_in_flight(chat) || self.sessions.holds_background_work(chat)
    }

    fn personal(&self, id: &str, from: &str) -> Result<Chat> {
        ensure!(!self.doc_host.rewinds().blocks_move(id), "message edit in progress");
        let chat = self.workspace.chat(id)?.filter(|c| allowed(c, from)).context("notYours")?;
        ensure!(chat.is_top_level(), "childChats");
        if from == self.workspace.device_id() {
            ensure!(!self.sessions.goals().is_some_and(|g| g.comparing(id)), Code::Comparison.reason());
            self.check_children(id, &self.workspace.read_chats()?, &self.workspace.read_sessions()?)?;
        }
        Ok(chat)
    }

    fn check_children(&self, parent: &str, chats: &[Chat], sessions: &[wavex_proto::Session]) -> Result<()> {
        let now = chrono::Utc::now();
        for child in chats.iter().filter(|c| c.parent_chat_id.as_deref() == Some(parent)) {
            let active = sessions.iter().any(|s| s.chat_id == child.id && s.device_id == child.device_id
                && (now - s.updated_at).num_milliseconds() <= wavex_proto::view::SESSION_STALE_MS
                && (wavex_proto::view::session_expires(s) || s.blocked_on_wait
                    || matches!(s.activity_status(), wavex_proto::SessionStatus::Working
                        | wavex_proto::SessionStatus::AwaitingInput)));
            ensure!(!active && !self.busy(&child.id), "childChats");
        }
        Ok(())
    }

    fn capable(&self, device: &str) -> Result<()> {
        let devices = self.workspace.read_devices()?;
        let row = devices.iter().find(|d| d.id == device && d.is_computer()).context("offline")?;
        ensure!(row.supports(CHAT_MOVE_V1), "oldWavex");
        Ok(())
    }

    async fn peer_call(&self, peer: &str, params: Value) -> Result<Value> {
        #[cfg(test)]
        if let Some(service) = &self.move_peer {
            let caller = Caller::Peer {
                device: Some(self.workspace.device_id().into()), user: Some(self.workspace.owner().into()), runner: false,
            };
            // Mirror the real device link's separate handler task. Polling both
            // complete EngineRpc futures on one Windows stack can exhaust it.
            let service = service.clone();
            let reply = tokio::spawn(async move {
                wavex_rpc::with_caller(caller, service.handle(PEER, params)).await
            }).await??;
            let RpcReply::Value(value) = reply else { bail!("offline") };
            return Ok(value);
        }
        let links = self.links.as_ref().context("offline")?;
        let wait = match params["step"].as_str() {
            Some("inspect") => 6,
            Some("begin" | "apply") => 300,
            _ => 30,
        };
        let result = tokio::time::timeout(Duration::from_secs(wait), async {
            links.client(peer).await?.call(PEER, params).await
        }).await;
        match result {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(RpcError::UnknownMethod(_))) => bail!("oldWavex"),
            Ok(Err(RpcError::Failed(reason))) => bail!("{reason}"),
            _ => { links.invalidate(peer); bail!("offline") }
        }
    }

    fn inspect(&self, chat: &Chat, origin: Option<String>, selected: Option<String>) -> Result<Inspect> {
        let harness = chat.config.as_ref().map(|c| c.harness).unwrap_or_else(|| self.doc_host.harness_for(&chat.id));
        let descriptor = self.registry.descriptors().into_iter().find(|d| d.id == harness);
        let mut agent = Agent {
            label: descriptor.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| harness.as_str().into()),
            state: "ready".into(),
        };
        if descriptor.as_ref().is_none_or(|d| !d.installed || (harness != HarnessId::Mock && d.enabled == Some(false))) {
            agent.state = "missing".into();
        } else if super::warm_signed_out(self.agent_accounts.watch_snapshots().borrow().as_ref(), harness,
            |key| std::env::var_os(key).is_some()) {
            agent.state = "signedOut".into();
        } else if let Some(model) = chat.config.as_ref().and_then(|c| c.model.as_deref())
            && let Ok(h) = self.registry.resolve(harness)
            && let Some(models) = crate::model_catalogs::known(self.repos.data_dir(), h.as_ref())
            && !models.iter().any(|m| m.id == model)
        {
            agent.state = "modelMissing".into();
        }
        let mut folder = Folder { state: "none".into(), path: None, repo: origin.clone() };
        let mut tips = vec![];
        let explicit = selected.is_some();
        let mut paths = selected.into_iter().collect::<Vec<_>>();
        if !explicit {
            paths.extend(chat.cwd.iter().cloned());
            paths.extend(self.workspace.read_spaces()?.into_iter()
                .filter(|s| s.device_id == self.workspace.device_id()).map(|s| s.path));
            paths.extend(self.repos.load_paths());
        }
        paths.sort();
        paths.dedup();
        paths.sort_by_key(|path| Some(path) != chat.cwd.as_ref());
        for path in paths.into_iter().take(64) {
            let dir = Path::new(&path);
            if path.starts_with("\\\\") || path.starts_with("//")
                || !dir.is_absolute() || !dir.is_dir() { continue; }
            let same = chat.cwd.as_deref() == Some(&path);
            if !explicit && !same && origin.is_none() { continue; }
            if origin.is_some() && tree::remote(dir) != origin { continue; }
            if let Ok(found) = tree::tips(dir) {
                tips = found;
                folder.path = Some(path);
                folder.state = if same { "same" } else { "found" }.into();
                break;
            }
        }
        if !explicit && folder.path.is_none() && origin.as_deref().is_some_and(clone_url) {
            folder.state = "clone".into();
        }
        Ok(Inspect { agent, folder, tips })
    }

    async fn plan_move(&self, p: &Request) -> MovePlan {
        let mut plan = MovePlan {
            chat_id: p.chat_id.clone(), from_device_id: self.workspace.device_id().into(),
            to_device_id: p.to_device_id.clone(), busy: self.busy(&p.chat_id)
                || self.sessions.goals().is_some_and(|g| g.move_busy(&p.chat_id)),
            folder: Folder { state: "none".into(), ..Default::default() }, changes: Default::default(),
            agent: Agent { state: "missing".into(), label: String::new() },
            blockers: vec![], reasons: vec![], warnings: vec!["freshSession".into()],
        };
        if plan.busy { plan.warnings.push("turnStops".into()); }
        if let Err(e) = self.fill_plan(p, &mut plan).await {
            let code = match e.to_string().as_str() {
                "notYours" => "notYours", "childChats" => "childChats", "oldWavex" => "oldWavex",
                "offline" => "offline", "noFolder" => "noFolder", _ => "conflict",
            };
            if code == "conflict" { plan.reasons.push(Reason::classify(&e)); }
            plan.blockers.push(code.into());
        }
        plan
    }

    async fn fill_plan(&self, p: &Request, plan: &mut MovePlan) -> Result<()> {
        ensure!(self.workspace.moves().available(&p.chat_id), "move journal unavailable");
        ensure!(plan.from_device_id != p.to_device_id && self.workspace.is_host(&p.chat_id), "notYours");
        let chat = self.personal(&p.chat_id, &plan.from_device_id)?;
        self.capable(&p.to_device_id)?;
        self.capable(&plan.from_device_id)?;
        let cwd = PathBuf::from(chat.cwd.context("noFolder")?);
        ensure!(cwd.is_dir(), "noFolder");
        let engine = self.clone();
        let chat_id = p.chat_id.clone();
        let (mut scan, origin) = tokio::task::spawn_blocking(move || {
            let mut scan = tree::scan(&cwd, false)?;
            let queue = engine.doc_host.move_queue(&chat_id)?;
            engine.move_attachments(queue, &mut vec![], &mut scan.changes.skipped, false)?;
            let origin = tree::remote(&scan.root);
            Ok::<_,anyhow::Error>((scan, origin))
        }).await??;
        let target: Inspect = serde_json::from_value(self.peer_call(&p.to_device_id, json!({
            "step":"inspect", "chat":p.chat_id, "origin":origin, "folder":p.folder,
        })).await?)?;
        plan.folder = target.folder;
        plan.agent = target.agent;
        match plan.agent.state.as_str() {
            "missing" => plan.blockers.push("agentMissing".into()),
            "signedOut" => plan.blockers.push("agentSignedOut".into()),
            "modelMissing" => plan.warnings.push("modelChanges".into()),
            _ => {}
        }
        if plan.folder.state == "none" { plan.blockers.push("noFolder".into()); }
        let cloning = plan.folder.state == "clone";
        let (changes, valid) = tokio::task::spawn_blocking(move || {
            let valid = tree::preview_base(&mut scan, &target.tips, cloning);
            (scan.changes, valid)
        }).await?;
        plan.changes = changes;
        if !plan.changes.skipped.is_empty() || p.take_changes == Some(false) && plan.changes.files > 0 {
            plan.warnings.push("changesLeft".into());
        }
        valid?;
        Ok(())
    }

    pub(super) async fn chat_move(&self, method: &str, params: Value) -> Result<RpcReply, RpcError> {
        if method == PEER {
            let Caller::Peer { device: Some(peer), .. } = wavex_rpc::caller() else { return Err(failed("notYours")); };
            return self.receive_move(peer, params).await.map(RpcReply::Value).map_err(|err| {
                let reason = Reason::classify(&err);
                if reason.code == Code::Other { failed(err) } else { failed(reason) }
            });
        }
        if method == "WatchMovedDrafts" && wavex_rpc::caller().is_local() {
            return Ok(RpcReply::Stream(super::watch_stream(self.workspace.moves().drafts.subscribe())));
        }
        if method == "AcceptMovedDraft" && wavex_rpc::caller().is_local() {
            let id = params["chatId"].as_str().ok_or_else(|| failed("chatId"))?;
            let book = self.workspace.moves();
            if let Some(mut row) = book.row(id).filter(|r| matches!(r.phase, Phase::Home | Phase::Aborted) && params["id"] == r.id) {
                row.draft = None;
                let previous = row.phase;
                book.replace(row, previous).map_err(failed)?;
            }
            return Ok(RpcReply::Value(Value::Null));
        }
        let p: Request = parse_params(params)?;
        let book = self.workspace.moves();
        match method {
            methods::PLAN_CHAT_MOVE => RpcReply::value(&self.plan_move(&p).await),
            methods::WATCH_CHAT_MOVE => Ok(RpcReply::Stream(super::watch_stream(book.watch(&p.chat_id)))),
            methods::CANCEL_CHAT_MOVE => {
                let mut row = book.row(&p.chat_id).ok_or_else(|| failed("conflict"))?;
                row.phase = Phase::Cancelling;
                row.status.state = "cancelled".into();
                book.replace(row.clone(), Phase::Outgoing).map_err(failed)?;
                RpcReply::value(&row.status)
            }
            methods::MOVE_CHAT => {
                let plan = self.plan_move(&p).await;
                if let Some(code) = plan.blockers.first() { return Err(failed(code)); }
                if plan.busy && !p.confirm_turn_stop { return Err(failed("turnStops")); }
                let previous = book.row(&p.chat_id);
                let row = Row {
                    automation: None,
                    id: uuid::Uuid::new_v4().to_string(), peer: p.to_device_id.clone(), phase: Phase::Outgoing,
                    status: Progress {
                        chat_id: p.chat_id.clone(), to_device_id: p.to_device_id.clone(), state: "preparing".into(),
                        sent: 0, total: 0, error: None, detail: None, reasons: vec![], started_at: crate::now_ms(),
                    },
                    location: previous.as_ref().and_then(|r| r.location.clone()),
                    unavailable_model: previous.as_ref().and_then(|r| r.unavailable_model.clone()),
                    resume_turn: false, draft: previous.and_then(|r| r.draft), stage: None, checksum: String::new(), folder: plan.folder.path, origin: plan.folder.repo, relative: String::new(),
                };
                // Publish Outgoing under the same lock used to admit an edit.
                let _guard = book.background(&p.chat_id).try_read_owned().map_err(|_| failed("conflict"))?;
                if self.doc_host.rewinds().blocks_move(&p.chat_id) { return Err(failed("conflict")); }
                book.begin(row.clone()).map_err(failed)?;
                let status = row.status.clone();
                let engine = self.clone();
                tokio::spawn(async move { engine.send_move(p, row).await; });
                RpcReply::value(&status)
            }
            _ => Err(RpcError::UnknownMethod(method.into())),
        }
    }

    fn sending(&self, row: &Row) -> Result<()> {
        ensure!(self.workspace.moves().row(&row.status.chat_id).is_some_and(|r|
            r.id == row.id && r.phase == Phase::Outgoing), "cancelled");
        Ok(())
    }

    async fn send_move(&self, p: Request, mut row: Row) {
        let book = self.workspace.moves();
        let result = tokio::select! {
            _ = book.stop.cancelled() => return,
            result = self.prepare_move(&p, &mut row) => result,
        };
        let Some(mut pending) = book.row(&p.chat_id) else { return; };
        if pending.id != row.id { return; }
        if pending.phase != Phase::Committed {
            let previous = pending.phase;
            pending.phase = Phase::Aborting;
            if previous == Phase::Cancelling {
                pending.status.state = "cancelled".into();
            } else {
                let error = result.err().unwrap_or_else(|| anyhow::anyhow!("conflict"));
                let reason = error.to_string();
                let code = match reason.as_str() {
                    "offline" | "oldWavex" | "turnStops" | "notYours" | "childChats" | "noFolder"
                        | "agentMissing" | "agentSignedOut" | "targetDirty" => reason.as_str(),
                    _ => "conflict",
                };
                pending.status.state = "failed".into();
                pending.status.error = Some(code.into());
                pending.status.reasons = vec![Reason::classify(&error)];
                pending.status.detail = Some(json!({"reasons":pending.status.reasons}).to_string());
            }
            if book.replace(pending.clone(), previous).is_err() {
                // A cancel can win between reading a failed Outgoing row and
                // recording its abort. It still needs durable cleanup.
                let Some(cancelled) = book.row(&p.chat_id)
                    .filter(|r| r.id == row.id && r.phase == Phase::Cancelling) else { return; };
                pending = cancelled;
                pending.phase = Phase::Aborting;
                if book.replace(pending.clone(), Phase::Cancelling).is_err() { return; }
            }
            self.doc_host.kick_drains();
        }
        self.deliver(pending).await;
    }

    async fn prepare_move(&self, p: &Request, row: &mut Row) -> Result<()> {
        let book = self.workspace.moves();
        let id = &p.chat_id;
        self.sessions.wait_for_recovery(id).await;
        let handle = self.doc_host.open_local(id)?;
        ensure!(p.confirm_turn_stop || !self.sessions.goals().is_some_and(|g| g.move_busy(id)), "turnStops");
        // Finish any admitted check or PR wake before freezing the queue.
        let _background = book.background(id).write_owned().await;
        let _commands = handle.command_drain_lock.lock().await;
        let _queue = handle.drain_lock.lock().await;
        let _admission = book.gate(id).write_owned().await;
        self.sending(row)?;
        self.personal(id, self.workspace.device_id())?;
        let resume_turn = self.busy(id);
        if resume_turn {
            ensure!(p.confirm_turn_stop, "turnStops");
            self.sessions.stop_turn(id).await?;
        }
        self.voice.retire_chat(id);
        self.sessions.terminate(id).await?;
        ensure!(!self.sessions.has_run(id) && !self.busy(id), "turnStops");
        let chat = self.personal(id, self.workspace.device_id())?;
        let cwd = PathBuf::from(chat.cwd.as_deref().context("noFolder")?);
        let take = p.take_changes.unwrap_or(true);
        let inspection: Inspect = serde_json::from_value(self.peer_call(&row.peer, json!({
            "step":"inspect", "chat":id, "folder": row.folder, "origin": row.origin,
        })).await?)?;
        ensure!(inspection.folder.path == row.folder && inspection.folder.state != "none", "noFolder");
        ensure!(inspection.agent.state != "missing", "agentMissing");
        ensure!(inspection.agent.state != "signedOut", "agentSignedOut");
        let proof = handle.doc().doc().oplog_vv();
        let snapshot = self.move_snapshot(&handle, p.draft.clone().or_else(|| row.draft.clone()))?;
        // Negotiate against the immutable clone, not a possibly stale
        // preview or the source's idea of the remote tracking branch.
        self.sending(row)?;
        let tips: Vec<String> = serde_json::from_value(self.peer_call(&row.peer, json!({
            "step":"begin", "chat":id, "id":row.id, "folder":row.folder, "origin":row.origin,
            "resumeTurn":resume_turn, "config":chat.config,
        })).await?)?;
        self.sending(row)?;
        let source = cwd.clone();
        let (bytes, expected, relative, skipped) = tokio::task::spawn_blocking(move || {
            let mut scan = tree::scan(&source, take)?;
            let base = tree::base(&mut scan, &tips)?;
            let expected = scan.tree.hash()?;
            let relative = scan.relative.clone();
            let skipped = scan.changes.skipped.clone();
            let bytes = tree::pack(scan, base.as_deref(), &snapshot)?;
            Ok::<_,anyhow::Error>((bytes, expected, relative, skipped))
        }).await??;
        self.sending(row)?;
        row.status.total = bytes.len();
        row.status.state = "sending".into();
        row.checksum = tree::digest(&bytes);
        row.relative = relative;
        book.replace(row.clone(), Phase::Outgoing)?;
        self.peer_call(&row.peer, json!({
            "step":"manifest", "chat":id, "id":row.id, "total":bytes.len(),
            "checksum":row.checksum, "relative":row.relative,
        })).await?;
        for chunk in bytes.chunks(crate::uploads::READ_CHUNK_BYTES as usize) {
            self.sending(row)?;
            self.peer_call(&row.peer, json!({
                "step":"chunk", "chat":id, "id":row.id, "at":row.status.sent, "data": B64.encode(chunk),
            })).await?;
            row.status.sent += chunk.len();
            book.emit(row);
        }
        row.status.state = "applying".into();
        book.replace(row.clone(), Phase::Outgoing)?;
        let target: Location = serde_json::from_value(self.peer_call(&row.peer,
            json!({"step":"apply", "chat":id, "id":row.id})).await?)?;
        ensure!(target.tree == expected, "targetDirty");
        self.sending(row)?;
        // An editor on the old computer can save while the transfer is in flight.
        let current = tokio::task::spawn_blocking(move || tree::scan(&cwd, take)).await??;
        ensure!(current.tree.hash()? == expected && current.changes.skipped == skipped, "source changed");
        ensure!(handle.doc().doc().oplog_vv() == proof, "chat changed");
        ensure!(self.personal(id, self.workspace.device_id())? == chat, "chat changed");
        ensure!(!self.sessions.has_run(id), "turnStops");
        row.location = Some(target);
        row.phase = Phase::Committed;
        row.draft = None;
        self.workspace.request_transaction(|doc| {
            ensure!(doc.chat(id)?.as_ref() == Some(&chat), "chat changed");
            // A finished child keeps its original host and parent link.
            // Exclude admission of a new child turn across the decision.
            let chats = doc.read_chats()?;
            let _children = chats.iter().filter(|c| c.parent_chat_id.as_ref() == Some(id))
                .map(|child| book.gate(&child.id).try_write_owned().map_err(|_| anyhow::anyhow!("childChats")))
                .collect::<Result<Vec<_>>>()?;
            self.check_children(id, &chats, &doc.read_sessions()?)?;
            book.replace(row.clone(), Phase::Outgoing)
        })?;
        self.doc_host.rewinds().discard_recording(id);
        self.install_automation(id, Automation::default(), "")
    }

    fn install_automation(&self, chat: &str, state: Automation, cwd: &str) -> Result<()> {
        // Local credentials and wake timers never cross the device boundary.
        self.sessions.forget_moved_limit(chat).map_err(anyhow::Error::msg)?;
        if let Some(goals) = self.sessions.goals() {
            goals.install_move(chat, state.goal).map_err(anyhow::Error::msg)?;
        }
        if let Some(care) = self.sessions.care() {
            care.install_move(chat, state.pr_care, cwd).map_err(anyhow::Error::msg)?;
        }
        Ok(())
    }

    fn publish_move(&self, row: &Row, from: &str) -> Result<()> {
        let location = row.location.as_ref().context("missing checkout")?;
        let chat = &row.status.chat_id;
        ensure!(self.workspace.request_transaction(|doc| doc.move_chat(chat, from, &row.status.to_device_id,
            &location.cwd, &location.branch, &location.checkout))?, "conflict");
        self.workspace.persist_move()?;
        self.sessions.forget_moved_session(chat);
        Ok(())
    }

    async fn deliver_once(&self, row: &Row) -> Result<()> {
        let commit = row.phase == Phase::Committed;
        if commit {
            // Also covers restart immediately after the durable decision.
            self.doc_host.rewinds().discard_recording(&row.status.chat_id);
            self.install_automation(&row.status.chat_id, Automation::default(), "")?;
            // The receiver may already have moved the chat on. Never publish
            // over a third host, but still require the original commit receipt.
            let here = self.workspace.device_id();
            if self.workspace.chat(&row.status.chat_id)?
                .is_some_and(|c| c.device_id != here && c.device_id != row.peer)
            {
                self.sessions.forget_moved_session(&row.status.chat_id);
            } else {
                self.publish_move(row, here)?;
            }
        }
        let step = if commit { "commit" } else { "abort" };
        self.peer_call(&row.peer, json!({"step":step,"chat":row.status.chat_id,"id":row.id})).await?;
        let mut done = row.clone();
        if commit {
            done.status.state = "done".into();
            done.phase = Phase::Away;
        } else {
            done.phase = Phase::Aborted;
        }
        self.workspace.moves().replace(done, row.phase)
    }

    async fn deliver(&self, row: Row) {
        let mut delay = 1;
        loop {
            let stop = &self.workspace.moves().stop;
            tokio::select! {
                _ = stop.cancelled() => break,
                result = self.deliver_once(&row) => if result.is_ok() { break; },
            }
            if !self.workspace.moves().row(&row.status.chat_id)
                .is_some_and(|r| r.id == row.id && r.phase == row.phase) { break; }
            tokio::select! {
                _ = stop.cancelled() => break,
                _ = tokio::time::sleep(Duration::from_secs(delay)) => {}
            }
            delay = (delay * 2).min(60);
        }
    }

    pub(super) fn recover_moves(&self) {
        let book = self.workspace.moves();
        if book.recovery.swap(true, Ordering::AcqRel) { return; }
        for row in book.pending() {
            if !matches!(row.phase, Phase::Committed | Phase::Aborting) { continue; }
            let engine = self.clone();
            tokio::spawn(async move { engine.deliver(row).await });
        }
    }

    fn stage(&self, row: &Row) -> Result<PathBuf> {
        let local = uuid::Uuid::parse_str(row.stage.as_deref().context("missing stage")?)?;
        Ok(self.repos.data_dir().join("chat-worktrees").join(local.to_string()))
    }

    async fn receive_move(&self, peer: String, p: Value) -> Result<Value> {
        let chat = p["chat"].as_str().context("chat")?;
        let step = p["step"].as_str().context("step")?;
        let book = self.workspace.moves();
        ensure!(book.available(chat), "move journal unavailable");
        if matches!(step, "inspect" | "begin") {
            self.capable(&peer)?;
            self.capable(self.workspace.device_id())?;
            let current = self.personal(chat, &peer)?;
            ensure!(!self.sessions.has_run(chat), "targetDirty");
            let origin: Option<String> = serde_json::from_value(p["origin"].clone())?;
            let folder: Option<String> = serde_json::from_value(p["folder"].clone())?;
            let engine = self.clone();
            if step == "begin" {
                ensure!(p["config"] == serde_json::to_value(&current.config)?, "settings changed");
            }
            let model = current.config.as_ref().and_then(|c| c.model.clone());
            let checked = tokio::task::spawn_blocking(move || engine.inspect(&current, origin, folder)).await??;
            if step == "inspect" { return Ok(serde_json::to_value(checked)?); }
            ensure!(checked.folder.state != "none", "noFolder");
            ensure!(checked.agent.state != "missing" && checked.agent.state != "signedOut", "agentMissing");
            let id = uuid::Uuid::parse_str(p["id"].as_str().context("id")?)?.to_string();
            let _guard = book.receiver.lock().await;
            let _background = book.background(chat).try_write_owned().map_err(|_| anyhow::anyhow!("conflict"))?;
            let _gate = book.gate(chat).write_owned().await;
            self.personal(chat, &peer)?;
            ensure!(!self.sessions.has_run(chat), "targetDirty");
            let row = Row {
                id, peer, phase: Phase::Receiving, automation: None,
                status: Progress { chat_id: chat.into(), to_device_id: self.workspace.device_id().into(),
                    state: "preparing".into(), sent: 0, total: 0, error: None, detail: None, reasons: vec![], started_at: crate::now_ms() },
                unavailable_model: model.filter(|_| checked.agent.state == "modelMissing"),
                resume_turn: p["resumeTurn"].as_bool().unwrap_or(false),
                draft: None, location: None, checksum: String::new(),
                origin: checked.folder.repo, folder: checked.folder.path,
                relative: String::new(),
                stage: Some(uuid::Uuid::new_v4().to_string()),
            };
            let dir = self.stage(&row)?;
            book.begin(row.clone())?;
            std::fs::create_dir_all(dir.parent().unwrap())?;
            std::fs::create_dir(&dir)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
            }
            std::fs::File::create_new(dir.join("incoming"))?;
            drop(_gate);
            let source = if let Some(local) = &row.folder {
                ensure!(Path::new(local).is_absolute() && Path::new(local).is_dir(), "noFolder");
                local
            } else {
                let origin = row.origin.as_ref().filter(|o| clone_url(o)).context("noFolder")?;
                if let Some(broker) = &self.credentials { let _ = broker.ensure_git_credentials().await; }
                origin
            };
            self.repos.clone_at(source, &dir.join("base.git"), true).await.map_err(|e| {
                (if Reason::disk_full(&e.to_string()) { Code::NoSpace } else { Code::CloneFailed }).reason()
            })?;
            let tips = tokio::task::spawn_blocking(move || tree::tips(&dir.join("base.git"))).await??;
            return Ok(serde_json::to_value(tips)?);
        }

        let _guard = book.receiver.lock().await;
        let id = p["id"].as_str().context("id")?;
        let Some(mut row) = book.row(chat).filter(|r| r.peer == peer && r.id == id) else {
            if step == "abort" {
                book.reject(chat, id, &peer)?;
                return Ok(Value::Null);
            }
            if step == "commit" && book.received(chat, id, &peer)? {
                return Ok(Value::Null);
            }
            bail!("conflict");
        };
        let dir = self.stage(&row)?;
        match step {
            "manifest" if row.phase == Phase::Receiving && row.status.total == 0 => {
                let total = usize::try_from(p["total"].as_u64().context("total")?)?;
                ensure!((1..=tree::MAX).contains(&total), "tooLarge");
                row.status.total = total;
                row.status.state = "sending".into();
                row.relative = p["relative"].as_str().context("relative")?.into();
                row.checksum = p["checksum"].as_str().context("checksum")?.into();
                book.replace(row, Phase::Receiving)?;
            }
            "chunk" if row.phase == Phase::Receiving && row.status.total != 0 => {
                use std::io::Write;
                let data = p["data"].as_str().context("data")?;
                ensure!(data.len() <= 60_000, "tooLarge");
                let bytes = B64.decode(data)?;
                let mut file = std::fs::OpenOptions::new().append(true).open(dir.join("incoming"))?;
                let at = file.metadata()?.len();
                ensure!(Some(at) == p["at"].as_u64() && at + bytes.len() as u64 <= row.status.total as u64, "offset");
                file.write_all(&bytes)?;
                row.status.sent = at as usize + bytes.len();
                book.emit(&row);
            }
            "apply" if row.phase == Phase::Receiving => {
                self.personal(chat, &peer)?;
                let (location, draft, automation) = self.apply_move(&row, &dir).await?;
                row.automation = Some(automation);
                row.draft = draft;
                row.phase = Phase::Prepared;
                row.status.state = "applying".into();
                row.status.sent = row.status.total;
                row.location = Some(location.clone());
                book.replace(row, Phase::Receiving)?;
                return Ok(serde_json::to_value(location)?);
            }
            "commit" if row.phase == Phase::Prepared => {
                self.publish_move(&row, &peer)?;
                // Only the recipient writes this entry, after the decision.
                // A retry can find the snapshot saved before the Home receipt.
                let handle = self.doc_host.open_local(chat)?;
                let location = row.location.as_ref().context("missing checkout")?;
                let key = format!("move:{}:{}", row.status.to_device_id, row.id);
                if !handle.doc().read_entries_shared()?.iter().any(|entry| entry.id == key) {
                    handle.doc().push_message(&wavex_doc::SessionMessageEntry {
                        id: key.clone(),
                        role: wavex_doc::MessageRole::System,
                        parts: vec![wavex_doc::MessagePart::Switch {
                            id: key,
                            from: location.from_name.clone(),
                            to: location.to_name.clone(),
                            from_harness: None,
                            to_harness: None,
                        }],
                        created_at: crate::now_ms(),
                        device_id: row.status.to_device_id.clone(),
                        status: Some(wavex_doc::MessageStatus::Complete),
                        continuation_of: None,
                        duration_ms: None,
                    })?;
                }
                // A stopped turn has no pending prompt of its own. The
                // deterministic id survives a crash before Home is durable.
                if row.resume_turn {
                    let key = format!("move-{}", row.id);
                    if handle.doc().read_queue()?.is_empty()
                        && !handle.doc().read_entries()?.iter().any(|entry| entry.id == key)
                        && !handle.doc().read_commands()?.iter().any(|c| c.status == wavex_doc::SessionCommandStatus::Pending)
                    {
                        let mut resume = wavex_doc::QueuedMessage::new(key,
                            "Continue the interrupted turn on this computer. Check the transferred work before resuming.",
                            &peer);
                        resume.issued_at = crate::now_ms();
                        handle.doc().push_queued(&resume)?;
                    }
                }
                self.doc_host.persist_fork(&handle)?;
                ensure!(self.doc_host.checkpoint_store(), "chat checkpoint failed");
                handle.publish_messages();
                self.install_automation(chat, row.automation.take().unwrap_or_default(), &location.cwd)?;
                if let Some(prep) = self.doc_host.preparation() {
                    prep.moved(chat, &row.id, row.folder.as_deref(), &dir.join("work"))?;
                }
                row.phase = Phase::Home;
                row.status.state = "done".into();
                book.replace(row, Phase::Prepared)?;
                let _ = self.doc_host.open(chat);
                self.doc_host.kick_drains();
            }
            "abort" if matches!(row.phase, Phase::Receiving | Phase::Prepared) => {
                // Only an unpublished, receiver-generated staging directory.
                if dir.try_exists()? {
                    ensure!(!dir.symlink_metadata()?.is_symlink(), "invalid staging folder");
                    std::fs::remove_dir_all(&dir)?;
                }
                let previous = row.phase;
                row.draft = None;
                row.automation = None;
                row.phase = Phase::Discarded;
                row.status.state = "cancelled".into();
                book.replace(row, previous)?;
            }
            "commit" if row.phase == Phase::Home => {}
            "abort" if row.phase == Phase::Discarded => {}
            _ => bail!("conflict"),
        }
        Ok(Value::Null)
    }

    async fn apply_move(&self, row: &Row, dir: &Path) -> Result<(Location, Option<Value>, Automation)> {
        let path = dir.join("incoming");
        let bytes = tokio::fs::read(&path).await?;
        ensure!(bytes.len() == row.status.total && tree::digest(&bytes) == row.checksum, "checksum");
        drop(bytes);
        let (stage, origin, relative) = (dir.to_owned(), row.origin.clone(), row.relative.clone());
        let (cwd, branch, snapshot) = tokio::task::spawn_blocking(move ||
            tree::unpack(&stage, origin.as_deref(), &relative)).await??;
        let checkout = self.repos.checkout_identity(&cwd).await?.id;
        let verify = cwd.clone();
        let tree = tokio::task::spawn_blocking(move || tree::scan(&verify, true)?.tree.hash()).await??;
        let (draft, automation) = self.install_snapshot(&row.status.chat_id, &snapshot)?;
        ensure!(self.doc_host.checkpoint_store(), "chat checkpoint failed");
        tokio::fs::remove_file(path).await?;
        let devices = self.workspace.read_devices()?;
        let name = |id: &str| devices.iter().find(|d| d.id == id)
            .map(|d| d.name.clone()).context("device missing");
        Ok((Location {
            cwd: cwd.to_str().context("path")?.into(), branch, checkout, tree,
            from_name: name(&row.peer)?, to_name: name(&row.status.to_device_id)?,
        }, draft, automation))
    }
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    #[serde(default)]
    automation: Automation,
    doc: String,
    draft: Option<Value>,
    held: Vec<String>,
    files: std::collections::BTreeMap<String, String>,
}

impl EngineRpc {
    fn move_snapshot(&self, handle: &crate::doc_host::ChatDocHandle, draft: Option<Value>) -> Result<Vec<u8>> {
        let doc = handle.doc().export_snapshot()?;
        ensure!(doc.len() <= tree::MAX/2, "tooLarge");
        let mut held = handle.move_held();
        let files = self.move_attachments(handle.doc().read_queue()?, &mut held, &mut vec![], true)?;
        let chat = handle.chat_id();
        let automation = Automation {
            goal: self.sessions.goals().map(|g| g.export_move(chat)).transpose()
                .map_err(anyhow::Error::msg)?.flatten(),
            pr_care: self.sessions.care().and_then(|c| c.export_move(chat)),
        };
        Ok(serde_json::to_vec(&Snapshot { automation, draft, doc: B64.encode(doc), held, files })?)
    }

    fn move_attachments(&self, queue: Vec<wavex_doc::QueuedMessage>, held: &mut Vec<String>,
                        skipped: &mut Vec<tree::Skipped>, pack: bool)
        -> Result<std::collections::BTreeMap<String, String>>
    {
        let mut size = 0;
        let mut files = std::collections::BTreeMap::new();
        let mut attachments = std::collections::BTreeMap::<String, Vec<String>>::new();
        for row in queue {
            for path in row.attachments.into_iter()
                .chain(crate::uploads::pending_refs_in(&row.text))
                .chain(crate::uploads::attachment_lines_in(&row.text))
            {
                attachments.entry(path).or_default().push(row.id.clone());
            }
        }
        for (path, rows) in attachments {
            let mut offset = 0;
            let mut data = vec![];
            loop {
                let chunk = self.uploads.read_chunk(&path, offset, &[])?;
                let bytes = B64.decode(chunk.data)?;
                size += bytes.len();
                ensure!(size <= tree::MAX/2, "tooLarge");
                data.extend(bytes);
                if chunk.done {
                    let (_, name) = chunk.name.split_once('-').context("invalid upload")?;
                    if tree::secret(name) || tree::sensitive(&data) {
                        // Do not fetch a skipped attachment through a pending
                        // reference or dispatch an incomplete queued prompt.
                        held.extend(rows);
                        skipped.push(tree::Skipped { path: name.into(), why: "secret".into() });
                    } else if pack {
                        files.insert(chunk.name, B64.encode(data));
                    }
                    break;
                }
                offset = chunk.next_offset;
            }
        }
        Ok(files)
    }

    fn install_snapshot(&self, chat: &str, bytes: &[u8]) -> Result<(Option<Value>, Automation)> {
        let snapshot: Snapshot = serde_json::from_slice(bytes)?;
        if let Some(job) = &snapshot.automation.goal {
            ensure!(self.sessions.goals().is_some(), "goal service unavailable");
            job.verify_move().map_err(anyhow::Error::msg)?;
        }
        ensure!(snapshot.automation.pr_care.is_none() || self.sessions.care().is_some(), "PR care unavailable");
        for (name, encoded) in snapshot.files {
            let (id, file) = name.split_once('-').context("invalid upload")?;
            let path = self.uploads.pending_target(id, file);
            ensure!(path.file_name().and_then(|n| n.to_str()) == Some(&name), "invalid upload");
            let data = B64.decode(encoded)?;
            if path.try_exists()? {
                ensure!(std::fs::read(path)? == data, "attachment conflict");
            } else {
                self.uploads.commit_fetched(id, file, &data)?;
            }
        }
        let handle = self.doc_host.open_local(chat)?;
        handle.doc().import(&B64.decode(snapshot.doc)?)?;
        self.doc_host.install_move_held(chat, &handle, snapshot.held)?;
        self.doc_host.persist_fork(&handle)?;
        handle.publish_messages();
        Ok((snapshot.draft, snapshot.automation))
    }
}
