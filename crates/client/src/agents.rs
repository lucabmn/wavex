//! What a phone does about the persistent agents: it writes to one in its
//! main chat, says how readily a computer takes new agents, and asks the
//! person's devices what waits for their yes. The views these change are
//! the workspace's (`workspace::agents`).

use serde_json::json;
use sha2::{Digest, Sha256};
use wavex_proto::{
    AgentRequest, AgentRequestStatus, AgentRequestsState, DevicePlacement, IntegrationRequest,
    IntegrationRequestStatus, IntegrationRequestsState, McpServersSnapshot, capabilities,
};
use wavex_rpc::methods;

use crate::client::Client;
use crate::error::{ClientError, Result};
use crate::session::{SendOutcome, SendRequest};
use crate::workspace::takes_placement;

/// Where a request stands once the person has answered it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestStatus {
    /// Still waiting: the device took the answer for another request.
    Pending,
    Approved,
    Declined,
    /// The person said yes, and it couldn't be done; `error` says why.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestOutcome {
    pub status: RequestStatus,
    pub error: Option<String>,
}

/// One presentation of a specific pending request. Foreign callers get a
/// read-only card and cannot manufacture or replace the comparison data.
pub struct RequestReview {
    owner: std::sync::Weak<crate::client::ClientInner>,
    spent: std::sync::atomic::AtomicBool,
    kind: &'static str,
    revision: Option<String>,
    row: serde_json::Value,
    context: serde_json::Value,
    can_approve: bool,
    item: crate::NeedsYouItem,
}

impl RequestReview {
    pub fn can_approve(&self) -> bool {
        self.can_approve
    }

    pub fn item(&self) -> &crate::NeedsYouItem {
        &self.item
    }
}

fn unverifiable() -> ClientError {
    ClientError::InvalidArgument("This request is unavailable or has changed. Open it again to review it.".into())
}

impl Client {
    fn check_holder(&self, device: &str) -> Result<()> {
        if self.inner.cancel.is_cancelled() {
            return Err(ClientError::Closed);
        }
        if !self.inner.is_foreground() || !self.inner.network_online() || !self.device_on(device)
            || device == self.device_id()
            || !self.device_row(device).is_some_and(|d| d.supports(capabilities::AGENT_REQUESTS_V1))
        {
            return Err(ClientError::HostUnavailable(device.to_owned()));
        }
        Ok(())
    }

    /// A targeted read. Never consult or populate the last-known request
    /// cache, even when the host is offline or returns an unreadable row.
    pub async fn review_request(&self, kind: &str, device: &str, id: &str) -> Result<RequestReview> {
        let (kind, method) = match kind {
            "agent" => ("agent", methods::LIST_AGENT_REQUESTS),
            "mcp" => ("mcp", methods::LIST_MCP_SERVERS),
            _ => return Err(unverifiable()),
        };
        if id.is_empty() || id.len() + kind.len() + 1 > 256 || device.is_empty() || device.len() > 128
            || !device.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
            || !id.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-.:@/".contains(&c))
        {
            return Err(unverifiable());
        }
        self.check_holder(device)?;
        let versioned = self.device_row(device).is_some_and(|d| d.supports(capabilities::REQUEST_REVIEW_V1));
        let mut reply = if versioned {
            self.inner.host_rpc(device, methods::REVIEW_REQUEST, json!({"kind":kind,"id":id})).await?
        } else {
            self.inner.host_rpc(device, method, json!({})).await?
        };
        // Never retry on the legacy route after an unreadable or failed
        // review. Both reads must agree even if the device row changed.
        let revision = if versioned {
            Some(reply["revision"].as_str().filter(|s| !s.trim().is_empty() && s.len() <= 256)
                .ok_or_else(unverifiable)?.to_owned())
        } else {
            None
        };
        let allowed = if versioned { reply["canApprove"].as_bool().ok_or_else(unverifiable)? } else { true };
        let digest = reply["contextHash"].clone();
        let rows = reply.get_mut("requests").ok_or_else(unverifiable)?.take();
        let mut matching = rows.as_array().ok_or_else(unverifiable)?.iter().filter(|row| row["id"] == id);
        let row = matching.next().ok_or_else(unverifiable)?;
        // AgentRequest defaults a missing status to Pending for compatibility.
        // Never make that inference here, or skip a duplicate malformed row.
        if matching.next().is_some() || row["status"] != "pending" {
            return Err(unverifiable());
        }
        let mut held = crate::workspace::DeviceRequests::default();
        let mut snapshot = None;
        if kind == "agent" {
            let agent: AgentRequest = serde_json::from_value(row.clone()).map_err(|_| unverifiable())?;
            if matches!(agent.change, wavex_proto::AgentChange::AllowMcpServer { .. }) {
                if !versioned {
                    reply = self.inner.host_rpc(device, methods::LIST_MCP_SERVERS, json!({})).await?;
                }
                snapshot = Some(reply);
            }
            held.agent.push(agent);
        } else {
            held.mcp.push(serde_json::from_value(row.clone()).map_err(|_| unverifiable())?);
            snapshot = Some(reply);
        }
        let snapshot = snapshot.map(|mut reply| {
            reply.as_object_mut().ok_or_else(unverifiable)?.remove("requests");
            serde_json::from_value::<McpServersSnapshot>(reply).map_err(|_| unverifiable())
        }).transpose()?;
        self.check_holder(device)?;
        let (state, _) = self.inner.workspace.state();
        let roster = self.inner.workspace.roster();
        let target_id = held.agent.first().and_then(|r| r.change.agent_id());
        let chat_id = held.agent.first().and_then(|r| r.chat_id.as_deref())
            .or_else(|| held.mcp.first().and_then(|r| r.chat_id.as_deref()));
        let consistent = if versioned && (target_id.is_some() || chat_id.is_some()) {
            let agent = |id: &str| roster.agents.iter().find(|a| a.id == id);
            let local = wavex_proto::agent_requests::review_context(
                target_id.and_then(agent), chat_id, |id| agent(id).cloned(),
                |id| state.chats.iter().find(|c| c.id == id).cloned(),
            );
            digest == format!("{:x}", Sha256::digest(local.to_string().as_bytes()))
        } else {
            true
        };
        // Before revisions only create and switching off a fixed server id
        // can use the old approval route. Declining still works for all.
        let legacy_safe = held.agent.first().is_some_and(|r| matches!(r.change, wavex_proto::AgentChange::Create { .. }))
            || held.mcp.first().is_some_and(|r| matches!(&r.change,
                wavex_proto::McpChange::SetEnabled { server, enabled: false }
                    if snapshot.as_ref().is_some_and(|s| s.servers.iter().any(|entry| entry.id == *server))));
        let (item, context, can_approve) =
            crate::workspace::review_item(&state, &roster, device, held, snapshot.as_ref())
                .ok_or_else(unverifiable)?;
        Ok(RequestReview {
            owner: std::sync::Arc::downgrade(&self.inner),
            spent: false.into(),
            kind,
            revision,
            row: row.clone(),
            context: json!([context, digest, consistent, allowed]),
            can_approve: can_approve && consistent && allowed && (versioned || legacy_safe),
            item,
        })
    }

    /// Consume even a failed attempt. A retry requires displaying a new
    /// review. The host still owns the final pending -> answered transition.
    pub async fn confirm_request(&self, review: &RequestReview, approve: bool) -> Result<RequestOutcome> {
        if !review.owner.ptr_eq(&std::sync::Arc::downgrade(&self.inner))
            || review.spent.swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            return Err(unverifiable());
        }
        let request = review.item.request.as_ref().ok_or_else(unverifiable)?;
        let (device, id) = (&request.device_id, &request.id);
        let fresh = self.review_request(review.kind, device, id).await?;
        if fresh.revision != review.revision
            || fresh.row != review.row
            || fresh.item != review.item
            || fresh.context != review.context
            || (approve && !(review.can_approve && fresh.can_approve))
        {
            return Err(unverifiable());
        }
        self.check_holder(device)?;
        let mut outcome = match review.kind {
            "agent" => self.resolve_agent_request(device, id, approve, review.revision.as_deref()).await?,
            "mcp" => self.resolve_mcp_request(device, id, approve, review.revision.as_deref()).await
                .map_err(|e| ClientError::HostError(e.to_string()))?,
            _ => return Err(unverifiable()),
        };
        outcome.error = outcome.error.as_deref().map(crate::workspace::readable);
        Ok(outcome)
    }

    /// Writes to the agent in its main chat, as a send from that chat does.
    pub fn message_agent(&self, agent_id: &str, request: SendRequest) -> Result<SendOutcome> {
        let roster = self.inner.workspace.roster();
        let agent = roster
            .agents
            .iter()
            .find(|agent| agent.id == agent_id)
            .ok_or_else(|| ClientError::NotFound(agent_id.to_owned()))?;
        if agent.archived {
            return Err(ClientError::InvalidArgument(format!("{} is archived", agent.name)));
        }
        // Its home device makes the main chat; until that has synced there
        // is nowhere to write.
        let chat_id = agent
            .main_chat_id
            .as_deref()
            .ok_or_else(|| ClientError::NotFound(format!("{} has no main chat yet", agent.name)))?;
        self.open_session(chat_id)?.send(request)
    }

    /// Says how readily a computer is given a new agent nobody placed. The
    /// person's word on the device's row, as `setDevicePlacement` writes it
    /// on a computer.
    pub fn set_device_placement(&self, device_id: &str, placement: DevicePlacement) -> Result<()> {
        let (state, _) = self.inner.workspace.state();
        let device = state
            .devices
            .iter()
            .find(|device| device.id == device_id)
            .ok_or_else(|| ClientError::NotFound(device_id.to_owned()))?;
        // Where agents go is said of a computer: a phone, a Cloud machine
        // and a sandbox take none by placement.
        if !takes_placement(device) {
            return Err(ClientError::InvalidArgument("not_a_computer".into()));
        }
        if self
            .inner
            .registry_write(|doc| doc.set_device_placement(device_id, placement))?
        {
            Ok(())
        } else {
            Err(ClientError::NotFound(device_id.to_owned()))
        }
    }

    /// Puts away what a chat's agent said it needs the person for, without
    /// writing to the chat.
    pub fn dismiss_needs(&self, chat_id: &str) -> Result<()> {
        if self
            .inner
            .registry_write(|doc| doc.set_chat_needs(chat_id, None))?
        {
            Ok(())
        } else {
            Err(ClientError::NotFound(chat_id.to_owned()))
        }
    }

    /// Whether what the person's computers hold for them to answer is
    /// followed as it changes: on while the app shows it, off when it stops.
    /// On, every computer that is reachable and says it holds requests
    /// streams them into `needs_you`; one that is away keeps what it last
    /// said and is followed again when it is back. Nothing is followed in
    /// the background, whatever was asked for. The demo's requests change
    /// only by the person's own answers, so there it is a no-op.
    pub fn set_requests_live(&self, live: bool) {
        self.inner.set_requests_live(live);
    }

    /// Asks every device that is on what it holds for the person to answer
    /// (requests to change agents, tools that would change another service)
    /// and keeps it for the workspace's `needs_you`. A device that can't be
    /// asked now keeps what it last said. The one read behind
    /// [`Client::set_requests_live`]: for a pull to refresh, and for when
    /// nothing is followed.
    pub async fn refresh_requests(&self) -> Result<()> {
        let (state, _) = self.inner.workspace.state();
        let presence = self.inner.workspace.presence();
        let targets: Vec<(String, bool, bool)> = state
            .devices
            .iter()
            // Only what is on now: a Cloud machine that sleeps isn't woken
            // to be asked.
            .filter(|device| {
                device.id != self.device_id()
                    && crate::workspace::device_online(&device.id, &presence, self.device_id(), crate::now_ms())
            })
            .map(|device| {
                (
                    device.id.clone(),
                    device.supports(capabilities::AGENT_REQUESTS_V1),
                    device.supports(capabilities::INTEGRATIONS_V1),
                )
            })
            .filter(|(_, agents, integrations)| *agents || *integrations)
            .collect();
        let asked = targets.into_iter().map(|(device, agents, integrations)| async move {
            let agent = if agents {
                self.held(&device, methods::LIST_AGENT_REQUESTS, |held: &mut AgentRequestsState| &mut held.requests)
                    .await
                    .map(|held| held.requests)
            } else {
                Some(Vec::new())
            };
            let integration = if integrations {
                self.held(&device, methods::LIST_INTEGRATION_REQUESTS, |held: &mut IntegrationRequestsState| {
                    &mut held.requests
                })
                .await
                    .map(|held| held.requests)
            } else {
                Some(Vec::new())
            };
            // What an agent asked to change about the device's MCP servers
            // waits beside its requests to change agents.
            let mcp = if agents {
                self.held(&device, methods::LIST_MCP_SERVERS, |held: &mut McpServersSnapshot| &mut held.requests)
                    .await
                    .map(|held| held.requests)
            } else {
                Some(Vec::new())
            };
            (device, agent, integration, mcp)
        });
        let heard = futures::future::join_all(asked).await;
        for (device, agent, integration, mcp) in heard {
            self.inner.workspace.put_requests(&device, agent, integration);
            self.inner.workspace.put_mcp_requests(&device, mcp);
        }
        self.inner
            .workspace
            .retain_requests(|device| state.devices.iter().any(|known| known.id == device));
        self.inner.recompute_workspace();
        Ok(())
    }

    /// What `device_id` holds, or `None` when it couldn't be asked. A device
    /// that doesn't know the method holds nothing.
    async fn held<T: serde::de::DeserializeOwned + Default, R: serde::de::DeserializeOwned>(
        &self,
        device_id: &str,
        method: &str,
        requests: impl FnOnce(&mut T) -> &mut Vec<R>,
    ) -> Option<T> {
        match self.inner.host_rpc(device_id, method, json!({})).await {
            Ok(reply) => held_requests(reply, requests),
            Err(ClientError::Unsupported(_)) => Some(T::default()),
            Err(err) => {
                tracing::debug!(device = %device_id, %method, error = %err, "requests not heard");
                None
            }
        }
    }

    /// The person's yes or no to a request to change agents, sent to the
    /// device that holds it.
    pub async fn answer_agent_request(&self, device_id: &str, request_id: &str, approve: bool) -> Result<RequestOutcome> {
        self.resolve_agent_request(device_id, request_id, approve, None).await
    }

    async fn resolve_agent_request(
        &self, device_id: &str, request_id: &str, approve: bool, revision: Option<&str>,
    ) -> Result<RequestOutcome> {
        let (method, params) = match revision {
            Some(expected) => (methods::RESOLVE_REVIEWED_REQUEST,
                json!({"kind":"agent","id":request_id,"approve":approve,"expectedRevision":expected})),
            None => (methods::RESOLVE_AGENT_REQUEST, json!({"id":request_id,"approve":approve})),
        };
        let reply = self.inner.host_rpc(device_id, method, params).await?;
        let request: AgentRequest = serde_json::from_value(reply["request"].clone())
            .map_err(|err| ClientError::HostError(format!("{method}: {err}")))?;
        if request.id != request_id {
            return Err(unverifiable());
        }
        let outcome = RequestOutcome {
            status: match request.status {
                AgentRequestStatus::Pending => RequestStatus::Pending,
                AgentRequestStatus::Approved => RequestStatus::Approved,
                AgentRequestStatus::Declined => RequestStatus::Declined,
                AgentRequestStatus::Failed => RequestStatus::Failed,
            },
            error: request.error.clone(),
        };
        self.inner.workspace.answered_agent_request(device_id, request);
        self.inner.recompute_workspace();
        Ok(outcome)
    }

    /// The person's yes or no to a tool that would change something in
    /// another service, sent to the device that holds the request.
    pub async fn answer_integration_request(
        &self,
        device_id: &str,
        request_id: &str,
        approve: bool,
    ) -> Result<RequestOutcome> {
        let reply = self
            .inner
            .host_rpc(
                device_id,
                methods::RESOLVE_INTEGRATION_REQUEST,
                json!({ "id": request_id, "approve": approve }),
            )
            .await?;
        let request: IntegrationRequest = serde_json::from_value(reply["request"].clone())
            .map_err(|err| ClientError::HostError(format!("{}: {err}", methods::RESOLVE_INTEGRATION_REQUEST)))?;
        if request.id != request_id {
            return Err(unverifiable());
        }
        let outcome = RequestOutcome {
            status: match request.status {
                IntegrationRequestStatus::Pending => RequestStatus::Pending,
                IntegrationRequestStatus::Approved => RequestStatus::Approved,
                IntegrationRequestStatus::Declined => RequestStatus::Declined,
                IntegrationRequestStatus::Failed => RequestStatus::Failed,
            },
            error: request.error.clone(),
        };
        self.inner.workspace.answered_integration_request(device_id, request);
        self.inner.recompute_workspace();
        Ok(outcome)
    }
}

/// What a device holds, with its list of requests read one by one: an
/// entry this build can't read, such as a kind of request a newer Wavex
/// knows, is left out and the ones it reads stay. `None` when the rest of
/// the state can't be read.
pub(crate) fn held_requests<T: serde::de::DeserializeOwned, R: serde::de::DeserializeOwned>(
    mut reply: serde_json::Value,
    requests: impl FnOnce(&mut T) -> &mut Vec<R>,
) -> Option<T> {
    let listed = reply.as_object_mut().and_then(|state| state.remove("requests"));
    let mut state: T = serde_json::from_value(reply).ok()?;
    let entries = match listed {
        Some(serde_json::Value::Array(entries)) => entries,
        _ => Vec::new(),
    };
    *requests(&mut state) = entries
        .into_iter()
        .filter_map(|entry| match serde_json::from_value(entry) {
            Ok(request) => Some(request),
            Err(err) => {
                tracing::debug!(error = %err, "a request this build can't read is left out");
                None
            }
        })
        .collect();
    Some(state)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::events::NullListener;
    use crate::workspace::{AgentChangeKind, AgentStatus, DeviceKind, McpChangeKind, NeedsYouKind};
    use crate::{AgentPlace, ClientConfig, Credentials, DemoFixture, DemoOptions, StreamSpeed, TaskLane};

    fn demo_of(fixture: DemoFixture) -> (Client, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let mut config = ClientConfig::new("https://edge.invalid", dir.path());
        config.device_id = "ios-test".into();
        config.device_name = "Test iPhone".into();
        let options = DemoOptions { stream_speed: StreamSpeed::Fast, fixture, ..Default::default() };
        let client = Client::new(config, Credentials::Demo(options), Arc::new(NullListener)).unwrap();
        (client, dir)
    }

    fn demo() -> (Client, tempfile::TempDir) {
        demo_of(DemoFixture::Standard)
    }

    fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
        let start = Instant::now();
        while !f() {
            assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn needs(client: &Client) -> Vec<String> {
        client.workspace().needs_you.items.iter().map(|item| item.id.clone()).collect()
    }

    /// Makes `id` as its home device would, with `chat` as its main chat.
    fn make_agent(client: &Client, id: &str, home: &str, chat: Option<&str>) {
        let mut agent =
            wavex_proto::patched_agent(None, id, &json!({ "name": id }), home, chrono::Utc::now()).unwrap();
        agent.main_chat_id = chat.map(str::to_owned);
        client.inner.workspace.mutate(|doc| {
            doc.save_agent(agent).unwrap();
            if let Some(chat) = chat {
                doc.set_chat_agent(chat, Some(id)).unwrap();
            }
        });
        client.inner.recompute_workspace();
    }

    #[test]
    fn a_workspace_without_agents_has_its_devices_and_nothing_else_to_show() {
        let (client, _dir) = demo_of(DemoFixture::NoProjects);
        let ws = client.workspace();
        assert!(ws.agents.agents.is_empty() && ws.agents.groups.is_empty());
        assert!(ws.needs_you.items.is_empty());
        assert!(!ws.device_tree.computers.is_empty() && !ws.device_tree.all_manual);
        assert!(ws.device_tree.computers.iter().all(|c| c.sandboxes.is_empty()));
        assert!(ws.device_tree.phones.iter().any(|phone| phone.is_self));
        assert!(matches!(client.message_agent("nobody", SendRequest::text("hi")), Err(ClientError::NotFound(_))));
        // Nothing is held, and asking says so.
        crate::runtime::shared().block_on(client.refresh_requests()).unwrap();
        assert!(client.workspace().needs_you.items.is_empty());

        let (client, _dir) = demo_of(DemoFixture::IosOnly);
        let ws = client.workspace();
        assert!(ws.agents.agents.is_empty() && ws.needs_you.items.is_empty());
        assert!(ws.device_tree.computers.is_empty() && ws.device_tree.phones.len() == 1);
    }

    #[test]
    fn the_demo_has_a_chief_and_agents_in_groups_on_every_kind_of_machine() {
        let (client, _dir) = demo();
        let ws = client.workspace();
        let agents = &ws.agents;
        let names: Vec<&str> = agents.agents.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Juno", "Scout", "Quill", "Otto", "Penny"], "the chief, then oldest first");
        assert_eq!(agents.chief_id.as_deref(), Some("juno"));
        assert!(agents.archived.is_empty());
        let groups: Vec<(&str, Vec<&str>)> = agents
            .groups
            .iter()
            .map(|g| (g.name.as_str(), g.agent_ids.iter().map(String::as_str).collect()))
            .collect();
        assert_eq!(groups, [("Product", vec!["scout", "quill"]), ("Operations", vec!["otto"])]);
        assert!(agents.agents.iter().all(|a| a.emoji.is_some() && a.role.is_some() && a.main_chat_id.is_some()));
        let status = |id: &str| agents.agent(id).unwrap().status;
        assert_eq!(
            [status("juno"), status("scout"), status("quill"), status("otto"), status("penny")],
            [AgentStatus::Idle, AgentStatus::Working, AgentStatus::NeedsYou, AgentStatus::Failed, AgentStatus::Offline]
        );
        let penny = agents.agent("penny").unwrap();
        assert!(penny.offline && penny.group_id.is_none() && penny.home_device_name.as_deref() == Some("Mac Studio"));
        let quill = agents.agent("quill").unwrap();
        assert_eq!((quill.place, quill.run_device_id.as_str(), quill.home_device_id.as_str()), (AgentPlace::Sandbox, "sbx-quill", "dev-mac"));
        assert!(!quill.offline);

        // A task in every lane, each saying who handed it over.
        let mut tasks: Vec<(&str, TaskLane, Option<&str>)> = agents
            .agents
            .iter()
            .flat_map(|a| &a.tasks)
            .map(|t| (t.chat_id.as_str(), t.lane, t.assigned_by_agent_name.as_deref()))
            .collect();
        tasks.sort_by_key(|task| task.0);
        assert_eq!(
            tasks,
            [
                ("chat-task-certs", TaskLane::Blocked, Some("Juno")),
                ("chat-task-changelog", TaskLane::Todo, None),
                ("chat-task-email", TaskLane::Waiting, Some("Juno")),
                ("chat-task-faq", TaskLane::Done, Some("Scout")),
                ("chat-task-pricing", TaskLane::Doing, Some("Juno")),
                ("chat-task-support", TaskLane::Done, Some("Juno")),
            ]
        );
        assert_eq!(agents.agent("scout").unwrap().open_tasks, 1);
        assert_eq!(agents.agent("otto").unwrap().open_tasks, 2);

        let tree = &ws.device_tree;
        let computers: Vec<(&str, DeviceKind, DevicePlacement, bool)> = tree
            .computers
            .iter()
            .map(|c| (c.device.name.as_str(), c.device.kind, c.device.placement, c.device.online))
            .collect();
        assert_eq!(
            computers,
            [
                ("build-box", DeviceKind::Server, DevicePlacement::Preferred, true),
                ("hetzner-01", DeviceKind::Computer, DevicePlacement::Rare, true),
                ("Mac Studio", DeviceKind::Computer, DevicePlacement::Manual, false),
                ("MacBook Pro", DeviceKind::Computer, DevicePlacement::Normal, true),
            ]
        );
        assert!(!tree.all_manual && tree.stray_sandboxes.is_empty() && tree.cloud.is_empty());
        assert!(wavex_proto::is_server_device(&tree.computers[0].device.id));
        assert_eq!(tree.computers[0].device.agent_ids, ["otto"]);
        assert_eq!(tree.computers[2].device.agent_ids, ["penny"]);
        let mac = &tree.computers[3];
        assert_eq!(mac.device.agent_ids, ["juno", "scout"], "Quill is listed on its own machine");
        assert_eq!(mac.sandboxes.len(), 1);
        let sandbox = &mac.sandboxes[0];
        assert_eq!((sandbox.kind, sandbox.parent_device_id.as_deref(), sandbox.online), (DeviceKind::Sandbox, Some("dev-mac"), true));
        assert_eq!(sandbox.agent_ids, ["quill"]);
        // The machine's own row names its computer, as the edge writes it.
        let parents = client.inner.workspace.mutate(|doc| doc.device_parents());
        assert_eq!(parents.get("sbx-quill").map(String::as_str), Some("dev-mac"));
    }

    #[test]
    fn the_demo_lists_what_needs_the_person_and_takes_their_answers() {
        let (client, _dir) = demo();
        let listed = [
            "integration:srv-4f7k2m:req-mail",
            "agent-request:dev-mac:req-ledger",
            "mcp:dev-mac:req-sentry",
            "chat:chat-task-email",
            "chat:chat-task-certs",
            "chat:chat-task-support",
        ];
        assert_eq!(needs(&client), listed, "there before anything is asked for");
        let ws = client.workspace();
        assert_eq!(ws.needs_you.urgent_count, 5, "what merely finished doesn't count");
        let kinds: Vec<NeedsYouKind> = ws.needs_you.items.iter().map(|item| item.kind).collect();
        assert_eq!(
            kinds,
            [
                NeedsYouKind::IntegrationRequest,
                NeedsYouKind::AgentRequest,
                NeedsYouKind::McpRequest,
                NeedsYouKind::Asks,
                NeedsYouKind::Failed,
                NeedsYouKind::Done
            ]
        );
        let mail = ws.needs_you.items[0].request.as_ref().unwrap();
        assert_eq!((mail.device_name.as_deref(), mail.app_name.as_deref(), mail.tool.as_deref()), (Some("build-box"), Some("Outlook"), Some("send_email")));
        assert_eq!(ws.needs_you.items[0].agent_name.as_deref(), Some("Otto"));
        assert!(mail.lines.iter().any(|line| line.field == "to" && line.value == "ops@example.com"));
        let ledger = &ws.needs_you.items[1];
        assert_eq!((ledger.title.as_str(), ledger.agent_name.as_deref()), ("Ledger", Some("Juno")));
        let asked = ledger.request.as_ref().unwrap();
        assert_eq!((asked.change, asked.device_id.as_str()), (Some(AgentChangeKind::Create), "dev-mac"));
        assert_eq!(asked.lines.iter().map(|line| line.field.as_str()).collect::<Vec<_>>(), ["name", "role", "instructions"]);
        // What Scout asked of the MacBook's MCP servers, with what it would add.
        let sentry = &ws.needs_you.items[2];
        assert_eq!((sentry.title.as_str(), sentry.agent_name.as_deref()), ("Add Sentry", Some("Scout")));
        let change = sentry.request.as_ref().unwrap();
        assert_eq!((change.mcp_change, change.device_id.as_str()), (Some(McpChangeKind::Add), "dev-mac"));
        assert!(change.lines.iter().any(|line| line.field == "command" && line.value == "npx"));
        // All of it, for the person to read before a program starts on the MacBook.
        let detail = change.mcp_detail.as_ref().unwrap();
        assert_eq!(detail.kind, Some(crate::workspace::McpServerKind::Local));
        assert_eq!(detail.command_line.as_deref(), Some("npx -y @sentry/mcp-server@latest --host=sentry.io"));
        assert_eq!((detail.account_label.as_deref(), detail.chat_id.as_deref()), (Some("Support"), Some("chat-scout")));
        assert!(detail.reason.as_deref().is_some_and(|reason| reason.starts_with("To read the crash reports")));
        assert!(ws.needs_you.items[3].note.as_deref().is_some_and(|note| note.starts_with("Pick a subject line")));

        // Asking the computers says the same.
        let run = |f: std::pin::Pin<Box<dyn std::future::Future<Output = Result<RequestOutcome>> + '_>>| {
            crate::runtime::shared().block_on(f)
        };
        crate::runtime::shared().block_on(client.refresh_requests()).unwrap();
        assert_eq!(needs(&client), listed);

        // A yes makes the agent, with a main chat to write to it in.
        let yes = run(Box::pin(client.answer_agent_request("dev-mac", "req-ledger", true))).unwrap();
        assert_eq!(yes, RequestOutcome { status: RequestStatus::Approved, error: None });
        assert_eq!(needs(&client), [listed[0], listed[2], listed[3], listed[4], listed[5]]);
        let ws = client.workspace();
        let made = ws.agents.agents.iter().find(|a| a.name == "Ledger").expect("the agent that was asked for");
        assert_eq!((made.role.as_deref(), made.home_device_id.as_str(), made.group_id.as_deref()), (Some("Bookkeeping"), "dev-mac", None));
        let main = made.main_chat_id.clone().expect("its main chat");
        assert_eq!(ws.session(&main).map(|row| row.title.as_str()), Some("Ledger"));
        assert!(matches!(
            run(Box::pin(client.answer_agent_request("dev-mac", "req-ledger", false))),
            Err(ClientError::HostError(_))
        ), "answered once");

        // A no leaves everything as it was, and the request is gone too.
        let no = run(Box::pin(client.answer_integration_request("srv-4f7k2m", "req-mail", false))).unwrap();
        assert_eq!(no.status, RequestStatus::Declined);
        assert_eq!(needs(&client), [listed[2], listed[3], listed[4], listed[5]]);
        assert!(run(Box::pin(client.answer_integration_request("srv-4f7k2m", "req-mail", true))).is_err());
        assert!(run(Box::pin(client.answer_integration_request("dev-mac", "req-mail", true))).is_err(), "held elsewhere");
        // What was answered stays answered when the computers are asked.
        crate::runtime::shared().block_on(client.refresh_requests()).unwrap();
        assert_eq!(needs(&client), [listed[2], listed[3], listed[4], listed[5]]);
        // A no to the MCP server it asked for, and it is gone as well.
        let no = crate::runtime::shared().block_on(client.answer_mcp_request("dev-mac", "req-sentry", false)).unwrap();
        assert_eq!(no.status, RequestStatus::Declined);
        crate::runtime::shared().block_on(client.refresh_requests()).unwrap();
        assert_eq!(needs(&client), [listed[3], listed[4], listed[5]]);

        // A demo reply can finish immediately and add its own Done item.
        // Check the request-only inbox before starting that conversation.
        client.message_agent(&made.id, SendRequest::text("Start with March")).unwrap();
        assert!(client.session(&main).is_some());

        // The other way round, on a demo of its own.
        let (client, _dir) = demo();
        let no = run(Box::pin(client.answer_agent_request("dev-mac", "req-ledger", false))).unwrap();
        assert_eq!(no.status, RequestStatus::Declined);
        assert!(client.workspace().agents.agents.iter().all(|a| a.name != "Ledger"));
        let yes = run(Box::pin(client.answer_integration_request("srv-4f7k2m", "req-mail", true))).unwrap();
        assert_eq!(yes.status, RequestStatus::Approved);
        assert_eq!(needs(&client), [listed[2], listed[3], listed[4], listed[5]]);
    }

    #[test]
    fn a_computers_placement_is_set_from_the_phone_and_no_other_devices() {
        let (client, _dir) = demo();
        let tree = client.workspace().device_tree.clone();
        let computers: Vec<String> = tree.computers.iter().map(|c| c.device.id.clone()).collect();
        for id in &computers {
            client.set_device_placement(id, DevicePlacement::Manual).unwrap();
        }
        let tree = client.workspace().device_tree.clone();
        assert!(tree.all_manual);
        assert!(tree.computers.iter().all(|c| c.device.placement == DevicePlacement::Manual));

        client.set_device_placement(&computers[0], DevicePlacement::Normal).unwrap();
        let tree = client.workspace().device_tree.clone();
        assert!(!tree.all_manual);
        assert_eq!(tree.computers.iter().find(|c| c.device.id == computers[0]).unwrap().device.placement, DevicePlacement::Normal);

        let phone = tree.phones.iter().find(|phone| phone.is_self).unwrap();
        assert_eq!(phone.kind, DeviceKind::Phone);
        assert!(matches!(
            client.set_device_placement(&phone.id, DevicePlacement::Preferred),
            Err(ClientError::InvalidArgument(_))
        ));
        // A sandbox is no computer to place on either.
        assert!(matches!(
            client.set_device_placement("sbx-quill", DevicePlacement::Preferred),
            Err(ClientError::InvalidArgument(_))
        ));
        assert!(matches!(client.set_device_placement("nope", DevicePlacement::Rare), Err(ClientError::NotFound(_))));
        assert_eq!(client.workspace().device_tree.phones.iter().find(|p| p.is_self).unwrap().placement, DevicePlacement::Normal);
    }

    #[test]
    fn an_agent_is_written_to_in_its_main_chat_and_what_it_needs_is_put_away() {
        let (client, _dir) = demo();
        let ws = client.workspace();
        let juno = ws.agents.agent("juno").unwrap();
        assert_eq!(juno.main_chat_id.as_deref(), Some("chat-juno"));
        assert!(juno.tasks.is_empty(), "its main chat is no task");
        make_agent(&client, "fresh", "dev-mac", None);

        assert!(client.session("chat-juno").is_none());
        client.message_agent("juno", SendRequest::text("Where are we?")).unwrap();
        let main = client.session("chat-juno").expect("the main chat is the one written to");
        wait_for("its reply", || {
            let snapshot = main.snapshot();
            snapshot.transcript_len >= 4 && !snapshot.working
        });
        // An agent whose computer is away takes the message for later.
        client.message_agent("penny", SendRequest::text("Anything new?")).unwrap();
        assert!(client.session("chat-penny").is_some());
        // Its home device hasn't made the main chat yet: nowhere to write.
        assert!(matches!(client.message_agent("fresh", SendRequest::text("hi")), Err(ClientError::NotFound(_))));
        client.inner.workspace.mutate(|doc| doc.set_agent_archived("juno", true));
        client.inner.recompute_workspace();
        assert!(matches!(client.message_agent("juno", SendRequest::text("hi")), Err(ClientError::InvalidArgument(_))));
        client.inner.workspace.mutate(|doc| doc.set_agent_archived("juno", false));

        client.inner.workspace.mutate(|doc| doc.set_chat_needs("chat-juno", Some("Pick a date")).unwrap());
        client.inner.recompute_workspace();
        // Beside what Juno asked to change, which names the same chat.
        let of_chat = |item: &&crate::workspace::NeedsYouItem| {
            item.request.is_none() && item.chat_id.as_deref() == Some("chat-juno")
        };
        let needs = client.workspace().needs_you.clone();
        let asked = needs.items.iter().find(of_chat).unwrap();
        assert_eq!((asked.kind, asked.note.as_deref(), asked.main), (NeedsYouKind::Asks, Some("Pick a date"), true));
        assert_eq!(client.workspace().agents.agent("juno").unwrap().status, AgentStatus::NeedsYou);

        client.dismiss_needs("chat-juno").unwrap();
        let needs = client.workspace().needs_you.clone();
        // Its reply is still one nobody looked at, which is all that is left.
        assert!(needs.items.iter().filter(of_chat).all(|item| item.kind == NeedsYouKind::Done && item.note.is_none()));
        assert_ne!(client.workspace().agents.agent("juno").unwrap().status, AgentStatus::NeedsYou);
        assert!(needs.items.iter().any(|item| item.id == "agent-request:dev-mac:req-ledger"), "a request isn't put away");
        assert!(matches!(client.dismiss_needs("no-such-chat"), Err(ClientError::NotFound(_))));

        // What a task's agent asked is put away the same, and the task is
        // no longer one that waits.
        assert_eq!(client.workspace().agents.agent("quill").unwrap().status, AgentStatus::NeedsYou);
        client.dismiss_needs("chat-task-email").unwrap();
        let ws = client.workspace();
        let email = ws.needs_you.items.iter().find(|item| item.chat_id.as_deref() == Some("chat-task-email")).unwrap();
        assert_eq!((email.kind, email.note.as_deref()), (NeedsYouKind::Done, None), "finished, and not looked at");
        assert_ne!(ws.agents.agent("quill").unwrap().status, AgentStatus::NeedsYou);
    }

    #[test]
    fn writing_in_a_chat_answers_what_its_agent_needed() {
        let (client, _dir) = demo();
        let task = client.open_session("chat-task-email").unwrap();
        task.send(SendRequest::text("Welcome aboard")).unwrap();
        wait_for("the note to go", || {
            client.workspace().needs_you.items.iter().all(|item| item.note.is_none() || item.request.is_some())
        });
        wait_for("the turn to end", || !task.snapshot().working && task.snapshot().transcript_len >= 4);
    }

    #[test]
    fn following_requests_is_a_switch_that_the_demo_takes_and_ignores() {
        let (client, _dir) = demo();
        let before = needs(&client);
        client.set_requests_live(true);
        client.on_background();
        client.on_foreground();
        client.set_requests_live(false);
        assert_eq!(needs(&client), before);
    }
}
