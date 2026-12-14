//! Only the holder constructs revisions. The two read/answer methods are
//! deliberately separate from legacy RPCs which ignore unknown parameters.

use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use wavex_doc::RegistryDoc;
use wavex_proto::{
    Agent, AgentChange, AgentPlace, AgentRequest, AgentRequestReach, IntegrationApp, OfferedReach,
    McpChange, McpTransport, allowed_after, patched_agent, summarize_agent_change_with,
};
use wavex_rpc::{RpcError, RpcReply, methods, parse_params};

use super::EngineRpc;
use crate::{EngineError, mcp_servers::ServerReview};

const CHANGED: &str = "This request or its target has changed. Open the request again to review it.";

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Agent,
    Mcp,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    kind: Kind,
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Answer {
    kind: Kind,
    id: String,
    approve: bool,
    expected_revision: String,
}

struct Review {
    row: Value,
    registry: Value,
    private: Value,
    can_approve: bool,
}

impl Review {
    fn verify(
        self, rpc: &EngineRpc, kind: &str, server: &ServerReview, answer: Option<&Answer>,
    ) -> Result<Value, String> {
        // A per-holder salt makes even an in-process restart invalidate
        // reviews and keeps private configuration changes opaque.
        let salt = rpc.agent_requests.as_ref().ok_or(CHANGED)?.review_salt();
        let context_hash = format!("{:x}", Sha256::digest(self.registry.to_string().as_bytes()));
        let body = json!([
            rpc.workspace.owner(), rpc.workspace.org_id(), rpc.workspace.device_id(), kind,
            self.row, context_hash, self.private, server.private, self.can_approve,
        ]);
        let revision = format!("{:x}", Sha256::new().chain_update(salt)
            .chain_update(Sha256::digest(body.to_string().as_bytes())).finalize());
        if let Some(answer) = answer {
            if answer.expected_revision != revision || (answer.approve && !self.can_approve) {
                return Err(CHANGED.into());
            }
            return Ok(Value::Null);
        }
        Ok(json!({
            "requests":[self.row], "revision":revision, "contextHash":context_hash,
            "canApprove":self.can_approve, "servers":server.snapshot.servers, "presets":server.snapshot.presets,
        }))
    }
}

// A revision binds what the person could actually review. A readable
// server row can still lack the command or endpoint the card needs.
fn complete_server(server: &ServerReview, change: Option<&McpChange>) -> bool {
    if !server.can_approve {
        return false;
    }
    let present = |value: &Option<String>| value.as_deref().is_some_and(|s| !s.trim().is_empty());
    if let Some(McpChange::Add { preset, name, url, command, args, .. }) = change {
        return match (preset, url, command) {
            (Some(id), None, None) => args.is_empty() && matches!(server.snapshot.presets.as_slice(),
                [p] if &p.id == id && !p.url.trim().is_empty()),
            (None, Some(_), None) => present(name) && present(url) && args.is_empty(),
            (None, None, Some(_)) => present(name) && present(command),
            _ => false,
        };
    }
    let [view] = server.snapshot.servers.as_slice() else { return false };
    !view.id.is_empty() && match view.transport {
        McpTransport::Stdio => present(&view.command) && view.url.is_none(),
        McpTransport::Http | McpTransport::Sse =>
            present(&view.url) && view.command.is_none() && view.args.is_empty(),
    }
}

fn context(doc: &RegistryDoc, target: Option<&Agent>, chat: Option<&str>) -> Value {
    wavex_proto::agent_requests::review_context(target, chat, |id| doc.agent(id), |id| doc.chat(id).ok().flatten())
}

fn words(error: impl std::fmt::Display) -> String {
    error.to_string()
}

impl EngineRpc {
    pub(super) async fn reviewed(&self, method: &str, params: Value) -> Result<RpcReply, RpcError> {
        // The same personal-device and verified owner checks as Cloud
        // management. Neither method is forwardable or on the agent list.
        self.cloud_person().map_err(|_| RpcError::Failed(
            "Only the owner can review requests on a personal device".into()
        ))?;
        let answer;
        let read;
        let (kind, id, decision) = if method == methods::REVIEW_REQUEST {
            read = parse_params::<Read>(params)?;
            (&read.kind, read.id.as_str(), None)
        } else {
            answer = parse_params::<Answer>(params)?;
            if answer.expected_revision.trim().is_empty() {
                return Err(RpcError::BadParams(CHANGED.into()));
            }
            (&answer.kind, answer.id.as_str(), Some(&answer))
        };
        let approve = decision.is_some_and(|a| a.approve);
        match kind {
            Kind::Mcp => {
                let servers = self.mcp_servers.as_ref().ok_or_else(|| RpcError::Failed(CHANGED.into()))?;
                let (_claim, row) = servers.claim(id).map_err(RpcError::Failed)?;
                let (reply, server_id) = self.workspace.request_transaction(|doc| {
                    servers.review_server(Some(&row.change), None, approve, |server| {
                        let chat = row.chat_id.as_deref();
                        let review = Review {
                            registry: context(doc, None, chat),
                            can_approve: complete_server(server, Some(&row.change))
                                && chat.is_none_or(|id| doc.chat(id).ok().flatten().is_some()),
                            row: json!(row),
                            private: Value::Null,
                        };
                        Ok((review.verify(self, "mcp", server, decision)?, server.id.clone()))
                    })
                }).map_err(RpcError::Failed)?;
                if decision.is_none() {
                    return RpcReply::value(&reply);
                }
                let done = servers.finish(id, approve.then(|| server_id.ok_or_else(|| CHANGED.to_owned())))
                    .map_err(RpcError::Failed)?;
                RpcReply::value(&done)
            }
            Kind::Agent => {
                let requests = self.agent_requests.as_ref().ok_or_else(|| RpcError::Failed(CHANGED.into()))?;
                let pending = requests.get(id).filter(|r| r.status == wavex_proto::AgentRequestStatus::Pending)
                    .ok_or_else(|| RpcError::Failed(CHANGED.into()))?;
                let app = self.review_app(&pending.change).await;
                let (_claim, row) = requests.claim(id).map_err(RpcError::Failed)?;
                if row != pending {
                    return Err(RpcError::Failed(CHANGED.into()));
                }
                let archive = match &row.change {
                    AgentChange::Archive { .. } if approve => self.check_agent(&row, app.as_ref(), decision, false)
                        .map_err(RpcError::Failed)?.1.filter(|a| a.place == AgentPlace::Cloud),
                    _ => None,
                };
                // Keep the existing Cloud lifecycle lock. Never hold a
                // registry, server store or request list lock over an await.
                let _cloud = if let Some(agent) = &archive {
                    let guard = self.workspace.lock_cloud_agents().await;
                    let check = || self.check_agent(&row, app.as_ref(), decision, false).map(drop);
                    check().map_err(RpcError::Failed)?;
                    let cloud = crate::cloud_agents::client(self.engine_info.workspace_scope, &self.workspace, self.auth.as_ref());
                    cloud.sleep_before_archive_checked(&agent.id, agent.run_device_id.as_deref(), || {
                        check().map_err(EngineError::Other)
                    }).await.map_err(|e| RpcError::Failed(words(e)))?;
                    Some(guard)
                } else {
                    None
                };
                let (reply, saved) = self.check_agent(&row, app.as_ref(), decision, approve).map_err(RpcError::Failed)?;
                if decision.is_none() {
                    return RpcReply::value(&reply);
                }
                let outcome = approve.then(|| {
                    if archive.is_some() {
                        self.workspace.persist_agents().map_err(words)?;
                    }
                    if let Some(agent) = saved {
                        return self.workspace.make_main_chat(agent).map(|a| a.id).map_err(words);
                    }
                    row.change.agent_id().map(str::to_owned).ok_or_else(|| CHANGED.to_owned())
                });
                let done = requests.finish(id, outcome).map_err(RpcError::Failed)?;
                self.agent_answer(done)
            }
        }
    }

    async fn review_app(&self, change: &AgentChange) -> Option<IntegrationApp> {
        let AgentChange::AllowIntegration { integration, .. } = change else { return None };
        let state = self.integrations.as_ref()?.state().await.ok()?;
        let mut apps = state.apps.into_iter().filter(|app| &app.id == integration);
        let app = apps.next()?;
        (state.available && apps.next().is_none() && !app.needs_consent).then_some(app)
    }

    /// The catalog read and any Cloud preparation precede this section.
    /// No snapshot taken outside the registry lock selects the write.
    fn check_agent(
        &self, row: &AgentRequest, app: Option<&IntegrationApp>, answer: Option<&Answer>, apply: bool,
    ) -> Result<(Value, Option<Agent>), String> {
        self.cloud_person().map_err(words)?;
        self.workspace.keeps_agents().map_err(words)?;
        self.workspace.request_transaction(|doc| {
            let mut check = |server: &ServerReview| {
                let change = &row.change;
                let here = self.workspace.device_id();
                let target = change.agent_id().and_then(|id| doc.agent(id));
                let chat = row.chat_id.as_deref();
                let asking = chat.map_or(Some(None), |id| crate::WorkspaceHost::chat_binding_in(doc, id));
                let mut can_approve = asking.as_ref() == Some(&row.by_agent_id)
                    && row.by_agent_id.as_deref().is_none_or(|id| doc.agent(id).is_some());
                if let Some(agent) = &target {
                    can_approve &= agent.place != AgentPlace::Unknown
                        && agent.main_chat_id.as_deref().is_none_or(|id| {
                            doc.chat(id).ok().flatten().is_some_and(|c| c.agent_id.as_ref() == Some(&agent.id))
                        });
                    if agent.place == AgentPlace::Cloud {
                        can_approve &= match change {
                            AgentChange::Delete { .. } => false,
                            AgentChange::Archive { .. } => agent.home_device_id == here && agent.run_device_id.is_some(),
                            _ => true,
                        };
                    }
                }
                let mut reach = AgentRequestReach::default();
                if let Some(app) = app {
                    reach.integrations.push(OfferedReach::new(&app.id, Some(app.name.clone())));
                }
                if let AgentChange::AllowMcpServer { .. } = change {
                    can_approve &= complete_server(server, None);
                    reach.servers = server.snapshot.servers.iter()
                        .map(|s| OfferedReach::new(&s.id, Some(s.name.clone()))).collect();
                }
                let home = if matches!(change, AgentChange::Create { .. }) {
                    wavex_proto::home_for_new_agent(&doc.read_devices().map_err(words)?, here, Utc::now())
                } else {
                    Some(here.to_owned())
                };
                let mut shown = row.clone();
                match summarize_agent_change_with(change, target.as_slice(), &reach, here, Utc::now()) {
                    Ok(summary) => {
                        shown.lines = summary.lines;
                        shown.agent_name = summary.agent_name;
                    }
                    Err(_) => can_approve = false,
                }
                let review = Review {
                    row: json!(shown), registry: context(doc, target.as_ref(), chat),
                    private: json!([row, home, app]), can_approve: can_approve && home.is_some(),
                };
                let reply = review.verify(self, "agent", server, answer)?;
                let saved = if apply {
                    apply_agent(doc, target.as_ref(), change, home.as_deref().ok_or(CHANGED)?)?
                } else {
                    target
                };
                Ok((reply, saved))
            };
            if let AgentChange::AllowMcpServer { server_id, .. } = &row.change
                && let Some(servers) = &self.mcp_servers
            {
                return servers.review_server(None, Some(server_id), false, check);
            }
            check(&ServerReview::default())
        })
    }
}

/// Only the fields admitted by summarize_agent_change_with reach this
/// point. A create needs the same main-chat setup as WorkspaceHost::save_agent.
fn apply_agent(
    doc: &mut RegistryDoc, target: Option<&Agent>, change: &AgentChange, home: &str,
) -> Result<Option<Agent>, String> {
    if let AgentChange::Create { patch } = change {
        let agent = patched_agent(None, &crate::new_id(), &Value::Object(patch.clone()), home, Utc::now()).map_err(words)?;
        return doc.save_agent(agent).map(Some).map_err(words);
    }
    let agent = target.ok_or(CHANGED)?;
    match change {
        AgentChange::Delete { .. } => {
            if !doc.delete_agent(&agent.id) { return Err(CHANGED.into()); }
        }
        AgentChange::Archive { .. } => {
            if !doc.set_agent_archived(&agent.id, true) { return Err(CHANGED.into()); }
            if let Some(main) = &agent.main_chat_id {
                doc.set_chat_archived(main, true).map_err(words)?;
            }
        }
        _ => {
            let patch = match change {
                AgentChange::Update { patch, .. } => Value::Object(patch.clone()),
                _ => {
                    let (field, list) = allowed_after(agent, change).ok_or(CHANGED)?;
                    json!({ field: list })
                }
            };
            let next = patched_agent(Some(agent), &agent.id, &patch, home, Utc::now()).map_err(words)?;
            let saved = doc.save_agent(next).map_err(words)?;
            if let Some(main) = &agent.main_chat_id && saved.name != agent.name {
                doc.rename_chat(main, &saved.name).map_err(words)?;
            }
        }
    }
    Ok(None)
}
