//! "Archive and continue": the person puts an agent's main chat away and
//! the agent carries on in a new one. Nothing turns over on its own; the
//! person asks for it, from any of their own devices, and the agent's home
//! device does it. An agent, a machine and a team's device never do.

use serde::Deserialize;
use serde_json::{Value, json};
use wavex_rpc::{RpcError, RpcReply, methods, parse_params};

use super::EngineRpc;

pub(super) const CHECK_IDLE: &str = "CheckAgentMainChatIdle";
const UNCERTAIN: &str = "Couldn't verify that the main chat is idle. Connect its machine and try again";

pub(super) fn handles(method: &str) -> bool {
    method == methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT
}

const ONLY_THE_PERSON: &str =
    "Only the person archives an agent's main chat and starts a new one, in Wavex on one of their own devices";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Params {
    agent_id: String,
}

/// The note the new main chat begins with: where the old one is, and that
/// nothing of it was copied here.
pub(crate) fn handover_note(agent: &str, old_id: &str, old_title: &str) -> String {
    format!(
        "This is {agent}'s new main chat. The one before it, \u{201c}{old_title}\u{201d} (`{old_id}`), was archived and \
         can still be read. Nothing of it was copied here: what {agent} keeps for the long run is in the memory of \
         its folder."
    )
}

impl EngineRpc {
    /// Why the main chat can't be archived now, in words: a question of the
    /// agent's waits for an answer, a turn runs, or messages wait to be sent.
    fn main_chat_busy(&self, chat: &str, agent: &str) -> Option<String> {
        let Ok(input) = self.doc_host.pending_input(chat) else { return Some(UNCERTAIN.into()) };
        if input.is_some() {
            return Some(format!(
                "{agent} is waiting for your answer in its main chat. Answer it or stop the turn, then archive the \
                 chat and start a new one"
            ));
        }
        if self.sessions.turn_in_flight(chat) || self.sessions.holds_background_work(chat) {
            return Some(format!(
                "{agent} is still working in its main chat. Wait until it is done or stop it, then archive the chat \
                 and start a new one"
            ));
        }
        let Ok(handle) = self.doc_host.open(chat) else { return Some(UNCERTAIN.into()) };
        let (Ok(queue), Ok(commands)) = (handle.doc().read_queue(), handle.doc().read_commands()) else {
            return Some(UNCERTAIN.into());
        };
        let queued = !queue.is_empty() || commands.iter().any(|c| c.status == wavex_doc::SessionCommandStatus::Pending);
        if queued {
            return Some(format!(
                "Messages are still waiting in {agent}'s main chat. Wait until they are answered or take them out of \
                 the queue, then archive the chat and start a new one"
            ));
        }
        None
    }

    /// Sends the call to the agent's home device, unless it already says
    /// where it goes.
    pub(super) fn routed_main_chat(&self, method: &str, mut params: Value) -> Value {
        if !handles(method) || !params.is_object() || params.get("targetDeviceId").is_some_and(|to| !to.is_null()) {
            return params;
        }
        if let Some(agent) = params["agentId"].as_str().and_then(|id| self.workspace.agent(id)) {
            params["targetDeviceId"] = json!(agent.home_device_id);
        }
        params
    }

    /// Only the home computer may request the execution device's verdict.
    /// The verdict names the checked chat, so an older or stale reply never
    /// authorizes replacing a different conversation.
    pub(super) async fn check_main_idle(&self, params: Value) -> Result<RpcReply, RpcError> {
        let uncertain = || RpcError::Failed(UNCERTAIN.into());
        let id = params["agentId"].as_str().ok_or_else(uncertain)?;
        let chat = params["chatId"].as_str().ok_or_else(uncertain)?;
        let agent = self.workspace.agent(id).ok_or_else(uncertain)?;
        if !matches!(wavex_rpc::caller(), wavex_rpc::Caller::Peer { runner: false, user: Some(user), device: Some(device) }
            if user == self.workspace.owner() && device == agent.home_device_id)
            || agent.archived || agent.main_chat_id.as_deref() != Some(chat)
            || agent.run_device() != self.workspace.device_id()
            || !self.workspace.chat(chat).ok().flatten().is_some_and(|c| {
                c.agent_id.as_deref() == Some(id) && c.device_id == agent.run_device()
            })
        {
            return Err(uncertain());
        }
        let _handle = self.doc_host.open(chat).map_err(|_| uncertain())?;
        if self.workspace.edge().is_some() {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                while !self.workspace.registry_synced()
                    || self.doc_host.chat_sync_state(chat) != wavex_proto::ChatSyncState::Synced
                {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }).await.map_err(|_| uncertain())?;
        }
        if self.workspace.agent(id).as_ref() != Some(&agent) {
            return Err(uncertain());
        }
        if let Some(busy) = self.main_chat_busy(chat, &agent.name) {
            return Err(RpcError::Failed(busy));
        }
        RpcReply::value(&json!({"idle":true,"chatId":chat,"deviceId":self.workspace.device_id()}))
    }

    pub(super) async fn main_chat(&self, method: &str, params: Value) -> Result<RpcReply, RpcError> {
        debug_assert!(handles(method));
        if !wavex_rpc::caller().is_person() {
            return Err(RpcError::Failed(ONLY_THE_PERSON.into()));
        }
        let p: Params = parse_params(params)?;
        let _guard = self.workspace.lock_cloud_agents().await;
        let failed = |error: crate::EngineError| RpcError::Failed(error.to_string());
        let agent = self
            .workspace
            .agent(&p.agent_id)
            .ok_or_else(|| RpcError::Failed(format!("No agent {} here", p.agent_id)))?;
        if agent.home_device_id != self.doc_host.device_id() {
            return Err(RpcError::Failed(format!(
                "{}'s main chat is archived and started anew on its home device, which this isn't",
                agent.name
            )));
        }
        // A chat still at work is not put away under it: nothing of it is
        // stopped or dropped for the person, who waits or stops it first.
        if let Some(main) = agent.main_chat_id.as_deref() {
            let uncertain = || RpcError::Failed(UNCERTAIN.into());
            let chat = self.workspace.chat(main).map_err(failed)?.ok_or_else(uncertain)?;
            if chat.agent_id.as_deref() != Some(agent.id.as_str()) || chat.device_id != agent.run_device() {
                return Err(uncertain());
            }
            if chat.device_id != self.workspace.device_id() {
                if self.workspace.edge_expected()
                    && self.doc_host.store().has_pending_chat_updates(main).ok() != Some(false)
                {
                    return Err(uncertain());
                }
                let check = json!({"agentId":agent.id,"chatId":main});
                let reply = self.forward(&chat.device_id, CHECK_IDLE, check).await.map_err(|error| match error {
                    RpcError::Failed(message) => RpcError::Failed(message),
                    _ => RpcError::Failed(format!("{UNCERTAIN}. {error}")),
                })?;
                if !matches!(reply, RpcReply::Value(ref v)
                    if v["idle"] == true && v["chatId"] == main && v["deviceId"] == chat.device_id)
                    || self.workspace.agent(&agent.id).as_ref() != Some(&agent)
                {
                    return Err(uncertain());
                }
            } else if let Some(busy) = self.main_chat_busy(main, &agent.name) {
                return Err(RpcError::Failed(busy));
            }
        }
        let (agent, old) = self.workspace.archive_and_continue_main_chat(&p.agent_id).map_err(failed)?;
        if agent.place == wavex_proto::AgentPlace::Cloud {
            self.workspace.persist_agents().map_err(failed)?;
        }
        let new = agent.main_chat_id.clone().unwrap_or_default();
        let old_title = old.title.clone().unwrap_or_else(|| agent.name.clone());
        let note = handover_note(&agent.name, &old.id, &old_title);
        // The chat is new and its own: the note is its first entry.
        match self.doc_host.open(&new) {
            Ok(handle) => {
                if let Err(error) = handle.note_handover(&old.id, &note) {
                    tracing::warn!(chat = %new, %error, "agents: the new main chat's handover note wasn't written");
                }
            }
            Err(error) => tracing::warn!(chat = %new, %error, "agents: the new main chat wasn't opened for its note"),
        }
        RpcReply::value(&json!({
            "agent": agent,
            "mainChatId": new,
            "previousChatId": old.id,
        }))
    }
}
