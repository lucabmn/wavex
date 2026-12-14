//! Integrations over RPC: the person connects and answers, their chats list
//! and run tools.

use serde::Deserialize;
use serde_json::{Map, Value, json};
use wavex_proto::IntegrationRequestStatus;
use wavex_rpc::{Caller, RpcError, RpcReply, methods, parse_params};

use super::{EngineRpc, watch_stream};
use crate::integrations::{Asker, Outcome, allowed_for, answer_message};

pub(super) fn handles(method: &str) -> bool {
    matches!(
        method,
        methods::LIST_INTEGRATIONS
            | methods::CONNECT_INTEGRATION
            | methods::DISCONNECT_INTEGRATION
            | methods::INTEGRATION_TOOLS
            | methods::INTEGRATION_CALL
            | methods::WATCH_INTEGRATION_REQUESTS
            | methods::LIST_INTEGRATION_REQUESTS
            | methods::RESOLVE_INTEGRATION_REQUEST
    )
}

/// The requests are answered from any of the person's devices; everything
/// else each device asks the edge itself.
pub(super) fn forwardable(method: &str) -> bool {
    matches!(
        method,
        methods::WATCH_INTEGRATION_REQUESTS | methods::LIST_INTEGRATION_REQUESTS | methods::RESOLVE_INTEGRATION_REQUEST
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asking {
    #[serde(default)]
    chat_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OfApp {
    app: String,
    #[serde(default)]
    chat_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Call {
    app: String,
    tool: String,
    #[serde(default)]
    arguments: Option<Map<String, Value>>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    chat_id: Option<String>,
}

#[derive(Deserialize)]
struct Connection {
    id: String,
}

#[derive(Deserialize)]
struct Answer {
    id: String,
    approve: bool,
}

fn chat_of(chat_id: Option<String>) -> Option<String> {
    chat_id.filter(|chat| !chat.trim().is_empty())
}

fn person_only(what: &str) -> Result<(), RpcError> {
    if wavex_rpc::caller().is_person() { Ok(()) } else { Err(RpcError::Failed(format!("Only the person {what}"))) }
}

/// What a team's device answers anything that is a person's own to do with
/// their accounts.
const TEAM_HAS_NO_ACCOUNTS: &str = "A team's device has no accounts of its own: each member connects theirs in Wavex, and an agent reads them in that member's chat. Nothing is connected, changed or approved here";

/// What an agent in a sandbox or on a Cloud machine is told of connected
/// accounts, without the edge being asked.
pub(crate) const NO_ACCOUNTS_ON_A_MACHINE: &str = "Connected accounts don't work yet for an agent in a sandbox or on a Cloud machine: nothing of the person's accounts is read or changed from here. Tell the person what you would have looked up or done, and they can do it themselves, or ask you in a chat on one of their own computers";

/// Whether this device is a machine that reads nobody's accounts: a
/// sandbox, a Cloud machine, or one run as a runner. A team's own device is
/// none of these: it reads its members' accounts by their chats.
fn a_machine_without_accounts(device_id: &str, platform: &str, runner: bool) -> bool {
    !wavex_proto::is_enrolled_computer(device_id)
        && (runner || wavex_proto::is_sandbox_device(device_id) || wavex_proto::is_cloud_device(device_id, platform))
}

impl EngineRpc {
    /// Integrations on a team's device: a member's accounts, read in that
    /// member's own chat with one of the team's agents, over the edge's
    /// way for exactly that. The ways a person's own device uses are never
    /// asked from here.
    async fn member_integrations(
        &self,
        integrations: &crate::integrations::Integrations,
        method: &str,
        params: Value,
    ) -> Result<RpcReply, RpcError> {
        let thread_of = |chat_id: Option<String>| {
            chat_of(chat_id).and_then(|chat| self.workspace.hosted_member_thread(&chat)).ok_or_else(|| {
                RpcError::Failed(
                    "On a team's device integrations are a member's own, read in that member's chat with an agent: this call names no such chat".into(),
                )
            })
        };
        match method {
            methods::LIST_INTEGRATIONS => {
                let p: Asking = parse_params(params)?;
                let thread = thread_of(p.chat_id)?;
                let allowed = allowed_for(&self.workspace, Some(&thread.root_chat_id));
                let state = integrations.member_state(&thread).await.map_err(RpcError::Failed)?;
                let apps: Vec<Value> = state
                    .apps
                    .iter()
                    .map(|app| {
                        let mut shown = serde_json::to_value(app).unwrap_or_default();
                        shown["allowed"] = json!(allowed.has(&app.id));
                        // The member's connection is theirs: its id isn't told.
                        if let Some(connection) = shown.get_mut("connection").and_then(Value::as_object_mut) {
                            connection.remove("id");
                        }
                        shown
                    })
                    .collect();
                RpcReply::value(&json!({ "available": state.available, "apps": apps }))
            }
            methods::INTEGRATION_TOOLS => {
                let p: OfApp = parse_params(params)?;
                let thread = thread_of(p.chat_id)?;
                let tools = integrations.member_tools(&thread, &p.app).await.map_err(RpcError::Failed)?;
                RpcReply::value(&json!({ "tools": tools }))
            }
            methods::INTEGRATION_CALL => {
                let p: Call = parse_params(params)?;
                let thread = thread_of(p.chat_id)?;
                let answer = integrations
                    .member_call(&thread, &p.app, &p.tool, &p.arguments.unwrap_or_default())
                    .await
                    .map_err(RpcError::Failed)?;
                RpcReply::value(&answer)
            }
            _ => Err(RpcError::Failed(TEAM_HAS_NO_ACCOUNTS.into())),
        }
    }

    /// A machine asks about the person's integrations only for a chat it
    /// runs itself: what another chat may reach is that chat's own.
    fn machine_names_its_own_chat(&self, chat: Option<&str>) -> Result<(), RpcError> {
        let Caller::Peer { runner: true, device, .. } = wavex_rpc::caller() else {
            return Ok(());
        };
        let hosted = chat
            .and_then(|chat| self.workspace.chat(chat).ok().flatten())
            .is_some_and(|chat| device.as_deref() == Some(chat.device_id.as_str()));
        if hosted {
            return Ok(());
        }
        Err(RpcError::Failed(
            "A sandbox or Cloud machine asks about the person's integrations only for a chat it runs itself".into(),
        ))
    }

    pub(super) async fn integrations(&self, method: &str, params: Value) -> Result<RpcReply, RpcError> {
        let reaches_accounts = matches!(
            method,
            methods::LIST_INTEGRATIONS
                | methods::INTEGRATION_TOOLS
                | methods::INTEGRATION_CALL
                | methods::CONNECT_INTEGRATION
                | methods::DISCONNECT_INTEGRATION
        );
        if reaches_accounts
            && self.workspace.team_device().is_none()
            && a_machine_without_accounts(
                self.workspace.device_id(),
                &crate::runner::device_platform(),
                crate::runner::session_machine(),
            )
        {
            return Err(RpcError::Failed(NO_ACCOUNTS_ON_A_MACHINE.into()));
        }
        if matches!(method, methods::LIST_INTEGRATIONS | methods::INTEGRATION_TOOLS) && self.workspace.team_device().is_none() {
            self.machine_names_its_own_chat(params.get("chatId").and_then(Value::as_str).filter(|chat| !chat.trim().is_empty()))?;
        }
        let Some(integrations) = self.integrations.clone() else {
            return Err(RpcError::Failed("This device has no integrations".into()));
        };
        if self.workspace.team_device().is_some()
            && !matches!(method, methods::WATCH_INTEGRATION_REQUESTS | methods::LIST_INTEGRATION_REQUESTS)
        {
            return self.member_integrations(&integrations, method, params).await;
        }
        match method {
            methods::WATCH_INTEGRATION_REQUESTS => Ok(RpcReply::Stream(watch_stream(integrations.watch()))),
            methods::LIST_INTEGRATION_REQUESTS => RpcReply::value(&json!({ "requests": integrations.list() })),
            methods::LIST_INTEGRATIONS => {
                let p: Asking = parse_params(params)?;
                let allowed = allowed_for(&self.workspace, chat_of(p.chat_id).as_deref());
                let state = integrations.state().await.map_err(RpcError::Failed)?;
                let apps: Vec<Value> = state
                    .apps
                    .iter()
                    .map(|app| {
                        let mut shown = serde_json::to_value(app).unwrap_or_default();
                        shown["allowed"] = json!(allowed.has(&app.id));
                        shown
                    })
                    .collect();
                RpcReply::value(&json!({ "available": state.available, "apps": apps }))
            }
            methods::CONNECT_INTEGRATION => {
                person_only("connects an integration")?;
                let p: OfApp = parse_params(params)?;
                RpcReply::value(&integrations.connect(&p.app).await.map_err(RpcError::Failed)?)
            }
            methods::DISCONNECT_INTEGRATION => {
                person_only("disconnects an integration")?;
                let p: Connection = parse_params(params)?;
                integrations.disconnect(&p.id).await.map_err(RpcError::Failed)?;
                RpcReply::value(&json!({ "removed": true }))
            }
            methods::INTEGRATION_TOOLS => {
                let p: OfApp = parse_params(params)?;
                if !allowed_for(&self.workspace, chat_of(p.chat_id).as_deref()).has(&p.app) {
                    return Err(RpcError::Failed(format!(
                        "This agent isn't allowed `{}`: the person sets what an agent may reach in Wavex, under Agents",
                        p.app
                    )));
                }
                let tools = integrations.tools(&p.app).await.map_err(RpcError::Failed)?;
                RpcReply::value(&json!({ "tools": &*tools }))
            }
            methods::INTEGRATION_CALL => {
                // A machine acts for nobody here: the edge runs a tool as
                // whoever is signed in on this device.
                if matches!(wavex_rpc::caller(), Caller::Peer { runner: true, .. }) {
                    return Err(RpcError::Failed("A machine doesn't run the person's integrations".into()));
                }
                let p: Call = parse_params(params)?;
                let chat_id = chat_of(p.chat_id);
                let agent_id = chat_id.as_deref().and_then(|chat| self.workspace.agent_of_chat(chat)).map(|agent| agent.id);
                let outcome = integrations
                    .call(&self.workspace, Asker { chat_id, agent_id }, &p.app, &p.tool, p.arguments.unwrap_or_default(), p.reason)
                    .await
                    .map_err(RpcError::Failed)?;
                match outcome {
                    Outcome::Done(answer) => RpcReply::value(&answer),
                    Outcome::Asked(request) => RpcReply::value(&json!({ "request": request })),
                }
            }
            methods::RESOLVE_INTEGRATION_REQUEST => {
                person_only("answers a request to change something in their accounts")?;
                let p: Answer = parse_params(params)?;
                let (request, result) =
                    integrations.resolve(&self.workspace, &p.id, p.approve).await.map_err(RpcError::Failed)?;
                if request.status != IntegrationRequestStatus::Pending
                    && let Some(chat) = request.chat_id.as_deref()
                    && self.workspace.chat_binding(chat).as_ref() == Some(&request.by_agent_id)
                    && let Err(error) = self.doc_host.queue_message_with_behavior(
                        chat,
                        &answer_message(&request, result.as_ref()),
                        Vec::new(),
                        true,
                    )
                {
                    tracing::warn!(%error, request = %request.id, "integrations: the asking chat wasn't told the answer");
                }
                RpcReply::value(&json!({ "request": request }))
            }
            _ => Err(RpcError::UnknownMethod(method.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_reads_nobodys_accounts_and_a_teams_device_its_members() {
        assert!(a_machine_without_accounts("sbx-1", "linux", false));
        assert!(a_machine_without_accounts("cloud-1", "linux", false));
        assert!(a_machine_without_accounts("dev-1", "cloud", false));
        assert!(a_machine_without_accounts("dev-1", "linux", true));
        // A team's own device reads its members' accounts in their chats,
        // and a person's server or computer their own.
        assert!(!a_machine_without_accounts("tdev-1", "linux", true));
        assert!(!a_machine_without_accounts("srv-1", "linux", true));
        assert!(!a_machine_without_accounts("dev-1", "macos", false));
        assert!(NO_ACCOUNTS_ON_A_MACHINE.contains("sandbox") && NO_ACCOUNTS_ON_A_MACHINE.contains("Cloud machine"));
    }
}
