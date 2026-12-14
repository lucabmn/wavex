//! Requests to change agents over RPC: an agent asks, the person answers.

use serde::Deserialize;
use serde_json::{Value, json};
use wavex_proto::{AgentChange, AgentRequestReach, AgentRequestStatus, OfferedReach};
use wavex_rpc::{RpcError, RpcReply, methods, parse_params};

use super::{EngineRpc, watch_stream};
use crate::agent_requests::{Asker, answer_message, needs_reach, tells_asker};

#[cfg(test)]
mod revision_tests;
mod review;

pub(super) fn handles(method: &str) -> bool {
    matches!(
        method,
        methods::REQUEST_AGENT_CHANGE
            | methods::WATCH_AGENT_REQUESTS
            | methods::LIST_AGENT_REQUESTS
            | methods::RESOLVE_AGENT_REQUEST
            | methods::REVIEW_REQUEST
            | methods::RESOLVE_REVIEWED_REQUEST
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ask {
    change: AgentChange,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    chat_id: Option<String>,
}

#[derive(Deserialize)]
struct Answer {
    id: String,
    approve: bool,
}

impl EngineRpc {
    /// What this device has for an agent to be allowed, for a change that
    /// names an app or an MCP server; nothing is asked of the edge for any
    /// other.
    async fn reach(&self, change: &AgentChange) -> Result<AgentRequestReach, RpcError> {
        let mut reach = AgentRequestReach::default();
        if !needs_reach(change) {
            return Ok(reach);
        }
        if matches!(change, AgentChange::AllowIntegration { .. })
            && let Some(integrations) = self.integrations.as_ref()
        {
            let state = integrations.state().await.map_err(|error| {
                RpcError::Failed(format!("The integrations catalog can't be reached right now: {error}"))
            })?;
            reach.integrations =
                state.apps.into_iter().map(|app| OfferedReach::new(app.id, Some(app.name))).collect();
        }
        if matches!(change, AgentChange::AllowMcpServer { .. })
            && let Some(servers) = self.mcp_servers.as_ref()
        {
            reach.servers = servers
                .snapshot()
                .servers
                .into_iter()
                .map(|server| OfferedReach::new(server.id, Some(server.name)))
                .collect();
        }
        Ok(reach)
    }

    pub(super) async fn agent_requests(&self, method: &str, params: Value) -> Result<RpcReply, RpcError> {
        let Some(requests) = self.agent_requests.clone() else {
            return Err(RpcError::Failed("This device takes no requests to change agents".into()));
        };
        match method {
            methods::REVIEW_REQUEST | methods::RESOLVE_REVIEWED_REQUEST => self.reviewed(method, params).await,
            methods::WATCH_AGENT_REQUESTS => Ok(RpcReply::Stream(watch_stream(requests.watch()))),
            methods::LIST_AGENT_REQUESTS => RpcReply::value(&json!({ "requests": requests.list() })),
            methods::REQUEST_AGENT_CHANGE => {
                let p: Ask = parse_params(params)?;
                let chat_id = p.chat_id.filter(|chat| !chat.trim().is_empty());
                let agent_id = chat_id.as_deref().and_then(|chat| self.workspace.agent_of_chat(chat)).map(|agent| agent.id);
                let reach = self.reach(&p.change).await?;
                let request = requests
                    .ask(&self.workspace, p.change, p.reason, Asker { chat_id, agent_id }, &reach)
                    .map_err(RpcError::Failed)?;
                RpcReply::value(&json!({ "request": request }))
            }
            methods::RESOLVE_AGENT_REQUEST => {
                // Only the person says yes: from this device's window or
                // another of their own, never an agent and never a machine.
                if !wavex_rpc::caller().is_person() {
                    return Err(RpcError::Failed("Only the person answers a request to change agents".into()));
                }
                if params.get("expectedRevision").is_some() {
                    return Err(RpcError::BadParams("Use ResolveReviewedRequest for a reviewed answer".into()));
                }
                let p: Answer = parse_params(params)?;
                // What is there to allow is weighed as it is when the person
                // says yes, not as it was when the agent asked.
                let reach = match requests.get(&p.id) {
                    Some(asked) => {
                        if asked.change.agent_id().and_then(|id| self.workspace.agent(id))
                            .is_some_and(|agent| agent.place == wavex_proto::AgentPlace::Cloud)
                        {
                            self.cloud_person()?;
                        }
                        if p.approve { self.reach(&asked.change).await? } else { AgentRequestReach::default() }
                    }
                    _ => AgentRequestReach::default(),
                };
                let request = requests.resolve(&self.workspace, &p.id, p.approve, &reach, async |change| {
                    let id = change.agent_id().ok_or("Missing Cloud agent")?;
                    let op = if matches!(change, AgentChange::Archive { .. }) { "setAgentArchived" } else { "deleteAgent" };
                    self.cloud_agent_call(methods::MUTATE, json!({"op":op, "agentId":id, "archived":true}))
                        .await.map_err(|error| error.to_string())?;
                    Ok(id.to_owned())
                }).await.map_err(RpcError::Failed)?;
                self.agent_answer(request)
            }
            _ => Err(RpcError::UnknownMethod(method.to_owned())),
        }
    }

    fn agent_answer(&self, request: wavex_proto::AgentRequest) -> Result<RpcReply, RpcError> {
        if request.status != AgentRequestStatus::Pending
            && tells_asker(&request)
            && let Some(chat) = request.chat_id.as_deref()
            // A stale request can still be declined, but its answer
            // must never go to another agent.
            && self.workspace.chat_binding(chat).as_ref() == Some(&request.by_agent_id)
            && !self.workspace.chat_owner(chat).flatten()
                .is_some_and(|a| a.place == wavex_proto::AgentPlace::Cloud && a.archived)
            && let Err(error) = self.doc_host.queue_message_with_behavior(chat, &answer_message(&request), Vec::new(), true)
        {
            tracing::warn!(%error, request = %request.id, "agents: the asking chat wasn't told the answer");
        }
        RpcReply::value(&json!({ "request": request }))
    }
}
