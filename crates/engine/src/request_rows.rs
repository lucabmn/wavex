//! Says in the person's own registry what waits for them on this device
//! (`requests` rows, `wavex_doc::registry::requests`), so that the edge can
//! tell their phone: a request to change agents or MCP servers that an
//! agent made here. A row is written when such a request starts waiting and
//! deleted once it is answered or gone; at start, what this device said
//! before is brought in line with what waits now. A Cloud machine, a
//! sandbox and a team's device have nobody to tell and write none.

use std::time::Duration;

use wavex_doc::WaitingRequest;
use wavex_proto::{AgentRequestStatus, AgentRequestsState, McpRequestStatus, McpServersSnapshot};

use crate::WorkspaceHost;

/// How often what this device said is checked against what waits, beside
/// every change to its requests.
const RECHECK: Duration = Duration::from_secs(10 * 60);

/// Whether this device tells the person of what waits on it: one of their
/// own, not a machine that runs for them or a team's.
pub fn tells(workspace: &WorkspaceHost, device_id: &str) -> bool {
    !device_id.starts_with(wavex_proto::TEAM_DEVICE_PREFIX)
        && workspace.team_device().is_none()
        && !wavex_proto::is_sandbox_device(device_id)
        && !wavex_proto::is_cloud_device(device_id, &crate::runner::device_platform())
        && !crate::runner::session_machine()
}

/// What waits for the person among this device's requests, each under an id
/// no other kind of request has.
pub fn waiting(agents: &AgentRequestsState, mcp: &McpServersSnapshot) -> Vec<WaitingRequest> {
    let agent = agents
        .requests
        .iter()
        .filter(|request| request.status == AgentRequestStatus::Pending)
        .map(|request| WaitingRequest { id: format!("agent:{}", request.id), ask: "agent", created_at: request.at });
    let server = mcp
        .requests
        .iter()
        .filter(|request| request.status == McpRequestStatus::Pending)
        .map(|request| WaitingRequest { id: format!("mcp:{}", request.id), ask: "mcp", created_at: request.created_at });
    agent.chain(server).collect()
}

/// Keeps this device's rows in line with its requests for as long as the
/// engine runs.
pub fn spawn(core: &crate::EngineCore) {
    let workspace = core.workspace.clone();
    let device = core.device_id.clone();
    if !tells(&workspace, &device) {
        return;
    }
    let mut agents = core.agent_requests.watch();
    let mut mcp = core.mcp_servers.watch_snapshot();
    tokio::spawn(async move {
        loop {
            let now = waiting(&agents.borrow_and_update(), &mcp.borrow_and_update());
            if let Err(error) = workspace.sync_request_rows(&device, &now) {
                tracing::warn!(%error, "requests: what waits here wasn't said in the registry");
            }
            tokio::select! {
                changed = agents.changed() => if changed.is_err() { break },
                changed = mcp.changed() => if changed.is_err() { break },
                _ = tokio::time::sleep(RECHECK) => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_what_waits_is_said_and_each_kind_under_its_own_ids() {
        let agents: AgentRequestsState = serde_json::from_value(json!({ "requests": [
            { "id": "r1", "change": { "kind": "delete", "agentId": "a" }, "agentName": "A", "status": "pending", "at": 5 },
            { "id": "r2", "change": { "kind": "delete", "agentId": "a" }, "agentName": "A", "status": "declined", "at": 6 },
        ]}))
        .unwrap();
        let mcp: McpServersSnapshot = serde_json::from_value(json!({
            "storage": "local", "vaultAvailable": false, "presets": [], "servers": [], "clientRedirectUri": "",
            "requests": [
                { "id": "r1", "action": "remove", "server": "linear", "title": "Remove Linear", "status": "pending", "createdAt": 7 },
                { "id": "m2", "action": "remove", "server": "linear", "title": "Remove Linear", "status": "approved", "createdAt": 8 },
            ],
        }))
        .unwrap();
        assert_eq!(
            waiting(&agents, &mcp),
            vec![
                WaitingRequest { id: "agent:r1".into(), ask: "agent", created_at: 5 },
                WaitingRequest { id: "mcp:r1".into(), ask: "mcp", created_at: 7 },
            ]
        );
    }
}
