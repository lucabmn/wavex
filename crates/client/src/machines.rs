//! What the person does to their machines from the phone: starting,
//! stopping and making anew a sandbox an agent runs in, and adding or
//! removing a server of their own.
//!
//! A sandbox is kept by the computer it runs on, so that computer is asked
//! (`SandboxAction`, over the relay): it must be on, and its Wavex must run
//! sandboxes. Servers are the person's at the edge (`/servers/{org}`), which
//! every device of theirs asks itself, as each engine does for its window.

use serde_json::json;
use wavex_proto::{SandboxState, SandboxesState, capabilities, is_server_device};
use wavex_rpc::methods;

use crate::agent_edit::{AgentsError, AgentsResult};
use crate::client::Client;
use crate::integrations::{edge_refusal, segment};

/// How many times an id the edge made for a new server is made anew when
/// another device holds it already (`device_taken`).
const ADD_TRIES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxAction {
    Start,
    Stop,
    /// Makes one that failed anew.
    Retry,
}

impl SandboxAction {
    fn wire(self) -> &'static str {
        match self {
            SandboxAction::Start => "start",
            SandboxAction::Stop => "stop",
            SandboxAction::Retry => "retry",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxRunState {
    Creating,
    Running,
    Stopped,
    Failed,
}

/// One sandbox machine, as the computer that keeps it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxView {
    pub device_id: String,
    /// The computer that keeps it: where its actions go.
    pub keeper_device_id: String,
    pub agent_id: String,
    pub state: SandboxRunState,
    pub error: Option<String>,
    pub created_at_ms: i64,
}

/// The sandboxes one computer keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SandboxesView {
    /// Why it can't run one now, in words for the person; `None` when it can.
    pub unavailable: Option<String>,
    pub sandboxes: Vec<SandboxView>,
}

/// One of the person's own servers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInfo {
    pub device_id: String,
    pub name: Option<String>,
    /// Whether it traded its code; until then it is only expected.
    pub enrolled: bool,
    pub online: bool,
    pub created_at_ms: i64,
    pub enrolled_at_ms: Option<i64>,
    /// The agents that live there, which keep it as their home when it is
    /// removed: what the person is told before removing it.
    pub agent_ids: Vec<String>,
}

/// A server just added, and the code it is let in with. The code is shown
/// once: on the server, `wavex login --code <code>` before `expires_at_ms`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddedServer {
    pub server: ServerInfo,
    pub code: String,
    pub expires_at_ms: i64,
}

fn sandbox_view(keeper: &str, sandbox: wavex_proto::Sandbox) -> Option<SandboxView> {
    Some(SandboxView {
        device_id: sandbox.device_id,
        keeper_device_id: keeper.to_owned(),
        agent_id: sandbox.agent_id?,
        state: match sandbox.state {
            SandboxState::Creating => SandboxRunState::Creating,
            SandboxState::Running => SandboxRunState::Running,
            SandboxState::Stopped => SandboxRunState::Stopped,
            SandboxState::Failed => SandboxRunState::Failed,
        },
        error: sandbox.error,
        created_at_ms: sandbox.created_at,
    })
}

impl Client {
    /// The computer `computer_id`, when it is on and runs sandboxes.
    fn sandbox_keeper(&self, computer_id: &str) -> AgentsResult<()> {
        let device = self.device_that(computer_id, capabilities::SANDBOX_DEVICE_V1, |name| {
            format!("{name} can't run sandboxes yet")
        })?;
        self.reachable(&device)
    }

    /// The sandboxes `computer_id` keeps, and why it can't run one now if it
    /// can't.
    pub async fn list_sandboxes(&self, computer_id: &str) -> AgentsResult<SandboxesView> {
        self.sandbox_keeper(computer_id)?;
        let reply = self
            .inner
            .host_rpc(computer_id, methods::LIST_SANDBOXES, json!({}))
            .await
            .map_err(|err| AgentsError::of_host(computer_id, methods::LIST_SANDBOXES, err))?;
        let state: SandboxesState = serde_json::from_value(reply).map_err(|e| AgentsError::Internal(e.to_string()))?;
        Ok(SandboxesView {
            unavailable: state.unavailable,
            sandboxes: state.sandboxes.into_iter().filter_map(|s| sandbox_view(computer_id, s)).collect(),
        })
    }

    /// Starts, stops or makes anew the sandbox `sandbox_id`, which
    /// `computer_id` keeps (`SandboxView::keeper_device_id`, or
    /// `AgentSandbox::keeper_device_id` of its agent). Returns it as the
    /// computer has it now.
    pub async fn sandbox_action(
        &self,
        computer_id: &str,
        sandbox_id: &str,
        action: SandboxAction,
    ) -> AgentsResult<SandboxView> {
        self.sandbox_keeper(computer_id)?;
        let reply = self
            .inner
            .host_rpc(
                computer_id,
                methods::SANDBOX_ACTION,
                json!({ "deviceId": sandbox_id, "action": action.wire() }),
            )
            .await
            .map_err(|err| AgentsError::of_host(computer_id, methods::SANDBOX_ACTION, err))?;
        let sandbox: wavex_proto::Sandbox = serde_json::from_value(reply["sandbox"].clone())
            .map_err(|e| AgentsError::Internal(format!("{}: {e}", methods::SANDBOX_ACTION)))?;
        sandbox_view(computer_id, sandbox).ok_or_else(|| AgentsError::Internal("This Box belongs to a chat.".into()))
    }

    /// The agents that live on `device_id`: at home there, or on it as
    /// their own machine.
    fn agents_on(&self, device_id: &str) -> Vec<String> {
        self.inner
            .workspace
            .roster()
            .agents
            .iter()
            .filter(|agent| agent.home_device_id == device_id || agent.run_device_id.as_deref() == Some(device_id))
            .map(|agent| agent.id.clone())
            .collect()
    }

    fn server_info(&self, server: wavex_proto::Server) -> ServerInfo {
        ServerInfo {
            online: self.device_on(&server.device_id),
            agent_ids: self.agents_on(&server.device_id),
            name: server.name,
            enrolled: server.enrolled,
            created_at_ms: server.created_at,
            enrolled_at_ms: server.enrolled_at,
            device_id: server.device_id,
        }
    }

    /// The person's own servers: those enrolled and those still expected.
    pub async fn list_servers(&self) -> AgentsResult<Vec<ServerInfo>> {
        let servers = match self.inner.demo() {
            Some(demo) => demo.servers(),
            None => {
                let path = format!("/servers/{}", segment(self.org_id())?);
                match self.edge_said(reqwest::Method::GET, &path, None).await? {
                    // An edge from before servers has none.
                    (404, _) => Vec::new(),
                    (status, said) if (200..300).contains(&status) => {
                        serde_json::from_value(said["devices"].clone()).unwrap_or_default()
                    }
                    (status, said) => return Err(edge_refusal(status, &said)),
                }
            }
        };
        Ok(servers.into_iter().map(|server| self.server_info(server)).collect())
    }

    /// Adds a server named `name` (or none), and returns the code it is let
    /// in with.
    pub async fn add_server(&self, name: Option<&str>) -> AgentsResult<AddedServer> {
        let name = name.map(str::trim).filter(|name| !name.is_empty());
        if name.is_some_and(|name| name.chars().count() > wavex_proto::MAX_SERVER_NAME_CHARS) {
            return Err(AgentsError::InvalidArgument(format!(
                "A server's name is at most {} characters",
                wavex_proto::MAX_SERVER_NAME_CHARS
            )));
        }
        let added = match self.inner.demo() {
            Some(demo) => demo.add_server(name),
            None => {
                let path = format!("/servers/{}", segment(self.org_id())?);
                let body = name.map_or_else(|| json!({}), |name| json!({ "name": name }));
                let mut tries = 0;
                loop {
                    tries += 1;
                    match self.edge_said(reqwest::Method::POST, &path, Some(body.clone())).await? {
                        (status, said) if (200..300).contains(&status) => {
                            break serde_json::from_value::<wavex_proto::AddedServer>(said)
                                .map_err(|e| AgentsError::Internal(e.to_string()))?;
                        }
                        // The id the edge drew is another's: it draws again.
                        (409, said) if said["error"] == "device_taken" && tries < ADD_TRIES => continue,
                        (status, said) => return Err(edge_refusal(status, &said)),
                    }
                }
            }
        };
        Ok(AddedServer { code: added.code, expires_at_ms: added.expires_at, server: self.server_info(added.server) })
    }

    /// Sends the server away: its key and any code out for it stop working,
    /// and its device row goes. Its agents keep it as their home until the
    /// person gives them another; its chats stay readable.
    pub async fn remove_server(&self, device_id: &str) -> AgentsResult<()> {
        if !is_server_device(device_id) {
            return Err(AgentsError::InvalidArgument(format!("{device_id} isn't a server added with a code")));
        }
        match self.inner.demo() {
            Some(demo) => demo.remove_server(device_id),
            None => {
                let path = format!("/servers/{}/{}", segment(self.org_id())?, segment(device_id)?);
                match self.edge_said(reqwest::Method::DELETE, &path, None).await? {
                    // One the edge doesn't know is gone already.
                    (404, _) => {}
                    (status, _) if (200..300).contains(&status) => {}
                    (status, said) => return Err(edge_refusal(status, &said)),
                }
            }
        }
        if device_id != self.device_id() {
            self.inner.workspace.mutate(|doc| doc.delete_device(device_id))?;
            self.inner.after_registry_write();
        }
        Ok(())
    }
}
