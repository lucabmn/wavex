//! Private Cloud operations terminate on the agent's home computer. Check
//! the original caller before any forwarding can replace its relay stamp.
use serde_json::{Value, json};
use wavex_proto::{Agent, AgentPlace, CloudAgentSessions, CloudState, valid_agent_id};
use wavex_rpc::{Caller, RpcError, RpcReply, methods, parse_params};

use super::{EngineRpc, MutateParams};
use crate::cloud_agents::{at_home, attach, personal_device, reconcile};

fn failed(error: impl std::fmt::Display) -> RpcError {
    RpcError::Failed(error.to_string())
}

fn own_client(owner: &str) -> bool {
    match wavex_rpc::caller() {
        Caller::Local => true,
        // A phone can have a signed-in user and no desktop device key.
        // A runner is stamped independently of that optional proof.
        Caller::Peer { runner: false, user: Some(user), device } => {
            user == owner && device.as_deref().is_none_or(|id| personal_device(id, ""))
        }
        _ => false,
    }
}

impl EngineRpc {
    pub(super) fn guard_agent_routing(&self, method: &str, params: &Value) -> Result<(), RpcError> {
        if matches!(method, methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT | methods::RESOLVE_AGENT_REQUEST) {
            let remote = params["targetDeviceId"].as_str().is_some_and(|id| id != self.workspace.device_id());
            if remote && !own_client(self.workspace.owner()) {
                return Err(failed("Only the person can manage an agent on another computer"));
            }
            if method == methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT
                && let Some(agent) = params["agentId"].as_str().and_then(|id| self.workspace.agent(id))
                && agent.place == AgentPlace::Cloud
            {
                self.cloud_person()?;
                if remote {
                    self.check_cloud_home(&agent.home_device_id)?;
                }
            }
        }
        Ok(())
    }

    fn check_cloud_home(&self, home: &str) -> Result<(), RpcError> {
        if self.workspace.read_devices().map_err(failed)?.iter()
            .any(|d| d.id == home && d.supports(wavex_proto::capabilities::CLOUD_AGENTS_V1))
        {
            return Ok(());
        }
        Err(failed("Update Wavex on the home computer to manage Cloud agents"))
    }

    pub(super) fn cloud_agent_child(&self, parent: &str) -> Result<Option<super::CloudHost>, RpcError> {
        let Some(chat) = self.workspace.chat(parent).map_err(failed)? else { return Ok(None) };
        if !wavex_proto::is_cloud_agent_device(&chat.device_id) {
            return Ok(None);
        }
        let agent = self.workspace.chat_owner(parent).flatten()
            .filter(|a| !a.archived && a.run_device() == chat.device_id)
            .ok_or_else(|| failed("This Cloud agent has no active machine"))?;
        Ok(Some(super::CloudHost {
            device_id: chat.device_id,
            cwd: Some(wavex_proto::agent_cwd(&agent.id)),
            row_written: false,
        }))
    }

    pub(super) fn cloud_person(&self) -> Result<(), RpcError> {
        if own_client(self.workspace.owner()) && self.workspace.team_device().is_none()
            && !wavex_proto::team::is_team_owner(self.workspace.owner())
            && personal_device(self.workspace.device_id(), &crate::runner::device_platform())
            && self.auth.as_ref().is_none_or(|auth| !auth.is_runner())
        {
            Ok(())
        } else {
            Err(failed("Only the owner can manage Cloud agents from a personal device"))
        }
    }

    pub(super) fn handles_cloud_agent(&self, method: &str, p: &Value) -> bool {
        match method {
            methods::LIST_CLOUD_AGENT_SESSIONS | methods::CLOUD_AGENT_ACTION => true,
            methods::MUTATE if matches!(p["op"].as_str(), Some("saveAgent" | "setAgentArchived" | "deleteAgent")) => {
                p["requireCloudAgent"] == true || (p["op"] == "saveAgent" && p["agent"]["place"] == "cloud")
                    || p["agentId"].as_str().and_then(|id| self.workspace.agent(id))
                        .is_some_and(|agent| agent.place == AgentPlace::Cloud)
            }
            _ => false,
        }
    }

    pub(super) async fn cloud_agent_call(&self, method: &str, params: Value) -> Result<RpcReply, RpcError> {
        self.cloud_person()?;
        let here = self.workspace.device_id();
        let list = method == methods::LIST_CLOUD_AGENT_SESSIONS;
        let id = params["agentId"].as_str().unwrap_or_default();
        if !list && !valid_agent_id(id) {
            return Err(RpcError::BadParams("Invalid Cloud agent id".into()));
        }
        let current = (!list).then(|| self.workspace.agent(id)).flatten();
        let target = match params.get("targetDeviceId") {
            None | Some(Value::Null) => None,
            Some(Value::String(id)) => Some(id.as_str()),
            _ => return Err(RpcError::BadParams("Invalid home computer".into())),
        };
        let home = current.as_ref().map(|a| a.home_device_id.as_str())
            .or_else(|| (method == methods::MUTATE).then(|| params["agent"]["homeDeviceId"].as_str()).flatten())
            .or(target).unwrap_or(here);
        if !personal_device(home, "") || target.is_some_and(|to| to != home)
            || current.as_ref().is_some_and(|a| a.place != AgentPlace::Cloud)
        {
            return Err(failed("Choose the Cloud agent's own home computer"));
        }
        if home != here {
            if method == methods::MUTATE {
                self.check_cloud_home(home)?;
            }
            let home = home.to_owned();
            let mut params = params;
            params["targetDeviceId"] = json!(home);
            if method == methods::MUTATE && current.is_some() {
                params["requireCloudAgent"] = json!(true);
            }
            return self.forward(&home, method, params).await;
        }

        let _guard = self.workspace.lock_cloud_agents().await;
        let cloud = crate::cloud_agents::client(self.engine_info.workspace_scope, &self.workspace, self.auth.as_ref());
        if list {
            let result = async {
                cloud.check_agent_offer().await?;
                cloud.agent_sessions().await
            }.await;
            return match result {
                Ok(sessions) => {
                    reconcile(&self.workspace, &sessions);
                    RpcReply::value(&CloudAgentSessions { sessions, available: true, unavailable: None })
                }
                Err(error) => RpcReply::value(&CloudAgentSessions {
                    unavailable: Some(error.to_string()), ..Default::default()
                }),
            };
        }

        let agent = self.workspace.agent(id);
        if agent.as_ref().is_some_and(|a| !at_home(&self.workspace, a)) || self.workspace.agent_deleted(id)
            || (agent.is_none() && (current.is_some() || params["requireCloudAgent"] == true))
        {
            return Err(failed("The Cloud agent has moved or was deleted"));
        }
        if method == methods::MUTATE {
            match parse_params::<MutateParams>(params)? {
                MutateParams::SaveAgent { agent_id, agent: patch } => {
                    let explicit = patch["place"] == "cloud" && patch["homeDeviceId"] == here;
                    // Replaying a save after a lost response must not authorize
                    // another reservation. Only setup can resume a pending row.
                    let book = explicit && agent.is_none();
                    if book {
                        cloud.check_agent_offer().await.map_err(failed)?;
                        // The registry can receive a concurrent save or
                        // deletion while the home computer checks the offer.
                        if self.workspace.agent(&agent_id).is_some() || self.workspace.agent_deleted(&agent_id) {
                            return Err(failed("The Cloud agent has moved or was deleted"));
                        }
                    } else if agent.is_none() && self.workspace.edge().is_some() {
                        return Err(failed("Choose a home computer for this Cloud agent"));
                    }
                    // Older clients could save a placeholder without choosing
                    // a home. Such a row never authorizes a paid reservation.
                    let mut saved = self.workspace.save_agent(&agent_id, &patch).map_err(failed)?;
                    if book {
                        self.workspace.persist_agents().map_err(failed)?;
                        let session = cloud.agent_action(&agent_id, "create", None).await.map_err(failed)?;
                        saved = attach(&self.workspace, &session).map_err(failed)?;
                    }
                    return RpcReply::value(&json!({"ok":true,"agent":saved}));
                }
                change => {
                    self.cloud_lifecycle(agent.as_ref().ok_or_else(|| failed("No such Cloud agent"))?, change).await?;
                    return RpcReply::value(&json!({"ok":true}));
                }
            }
        }

        let agent = agent.ok_or_else(|| failed("No such Cloud agent on this computer"))?;
        let action = match params["action"].as_str() {
            Some(action @ ("wake" | "sleep" | "retry" | "fresh" | "setup")) => action,
            _ => return Err(RpcError::BadParams("Choose wake, sleep, retry, fresh or setup".into())),
        };
        if agent.archived && action != "sleep" {
            return Err(failed("Restore the archived agent before starting its machine"));
        }
        let changed = || failed("The Cloud machine changed. Refresh this agent");
        let device = agent.run_device_id.as_deref();
        let expected = params.get("expectedDeviceId");
        if (action == "setup") != device.is_none()
            || (action == "fresh" && expected.is_none())
            || expected.is_some_and(|value| !value.is_string() || value.as_str() != device)
        {
            return Err(changed());
        }
        cloud.check_agent_offer().await.map_err(failed)?;
        // The confirmation is for one specific state. The Edge checks again
        // at the write, including the UUID for a retry or a fresh machine.
        if matches!(action, "setup" | "retry" | "fresh") {
            let existing = cloud.agent_sessions().await.map_err(failed)?.into_iter().find(|s| s.agent_id == id);
            match (action, existing) {
                ("setup", Some(session)) => {
                    // A lost create reply authorizes only adoption, even if
                    // the disk expired. Do not wake it or restart deliveries.
                    attach(&self.workspace, &session).map_err(failed)?;
                    return RpcReply::value(&session);
                }
                ("setup", None) => self.workspace.persist_agents().map_err(failed)?,
                (_, Some(session)) if Some(session.device_id.as_str()) == device
                    && matches!((action, session.state), ("retry", CloudState::Error) | ("fresh", CloudState::DataExpired)) => {}
                _ => return Err(changed()),
            }
        }
        // Registry changes can arrive while awaiting the offer or list.
        if !self.workspace.agent(id).is_some_and(|latest| {
            at_home(&self.workspace, &latest) && latest.run_device_id == agent.run_device_id
                && latest.archived == agent.archived
        }) {
            return Err(changed());
        }
        let operation = if action == "setup" { "create" } else { action };
        let session = cloud.agent_action(id, operation, device).await.map_err(failed)?;
        attach(&self.workspace, &session).map_err(failed)?;
        if action != "sleep" && !matches!(session.state, CloudState::Error | CloudState::DataExpired) {
            for chat in self.workspace.read_chats().map_err(failed)? {
                if chat.device_id == session.device_id && !chat.archived
                    && chat.agent_id.as_deref() == Some(agent.id.as_str())
                    && let Err(error) = self.doc_host.restart_waiting_clocks(&chat.id)
                {
                    tracing::warn!(chat = %chat.id, %error, "Cloud agent delivery still waiting");
                }
            }
        }
        RpcReply::value(&session)
    }

    async fn cloud_lifecycle(&self, agent: &Agent, change: MutateParams) -> Result<(), RpcError> {
        let cloud = crate::cloud_agents::client(self.engine_info.workspace_scope, &self.workspace, self.auth.as_ref());
        match &change {
            MutateParams::DeleteAgent { .. } => {
                cloud.delete_agent_session(&agent.id, agent.run_device_id.as_deref()).await.map_err(failed)?;
            }
            MutateParams::SetAgentArchived { archived: true, .. } => {
                cloud.sleep_before_archive(&agent.id, agent.run_device_id.as_deref()).await.map_err(failed)?;
            }
            MutateParams::SetAgentArchived { archived: false, .. } => {}
            _ => return Err(failed("Invalid Cloud agent change")),
        }
        self.mutate(change)?;
        self.workspace.persist_agents().map_err(failed)
    }
}
