//! What the demo's edge and computers keep of the person's machines and
//! accounts: the apps connected, the servers added, the sandboxes the
//! MacBook runs, and its MCP servers. Each is asked and changed as the real
//! one is, and answers in its words.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{Value, json};
use wavex_proto::{
    AddedServer, IntegrationApp, IntegrationConnection, IntegrationConnectionState, IntegrationsState,
    McpChange, McpRequestStatus, McpServerStatus, McpServerView, McpServersSnapshot, Sandbox, SandboxState,
    SandboxesState, Server,
};

use super::DemoHost;
use super::fixtures::{DAY, MAC, MIN};
use super::team::{SANDBOX, SERVER};
use crate::agent_edit::{AgentsError, AgentsResult};
use crate::error::{ClientError, Result};
use crate::{lock, now_ms};

/// Where the demo's browser would sign in. Nothing is opened from it.
const SIGN_IN: &str = "https://connect.wavex.codes/demo/";

pub(super) struct DemoMachines {
    integrations: Mutex<IntegrationsState>,
    servers: Mutex<Vec<Server>>,
    sandboxes: Mutex<HashMap<String, Vec<Sandbox>>>,
    mcp: Mutex<HashMap<String, Vec<McpServerView>>>,
    made: Mutex<u32>,
}

fn app(id: &str, name: &str, connection: Option<(&str, IntegrationConnectionState)>) -> IntegrationApp {
    IntegrationApp {
        id: id.into(),
        name: name.into(),
        connection: connection.map(|(id, state)| IntegrationConnection { id: id.into(), state }),
        needs_consent: false,
    }
}

fn mcp_server(id: &str, name: &str, status: McpServerStatus, account: Option<&str>, now: i64) -> McpServerView {
    McpServerView {
        id: id.into(),
        name: name.into(),
        preset: Some(id.into()),
        enabled: status != McpServerStatus::Disabled,
        status,
        account_label: account.map(str::to_owned),
        updated_at: now,
        ..McpServerView::default()
    }
}

impl DemoMachines {
    pub(super) fn new(now: i64) -> Self {
        Self {
            integrations: Mutex::new(IntegrationsState {
                available: true,
                apps: vec![
                    app("outlook", "Outlook", Some(("ca_outlook", IntegrationConnectionState::Connected))),
                    app("sharepoint", "SharePoint", None),
                    app("teams", "Microsoft Teams", Some(("ca_teams", IntegrationConnectionState::Broken))),
                ],
            }),
            servers: Mutex::new(vec![Server {
                device_id: SERVER.into(),
                name: Some("build-box".into()),
                enrolled: true,
                created_at: now - 8 * DAY,
                enrolled_at: Some(now - 8 * DAY + 4 * MIN),
            }]),
            sandboxes: Mutex::new(HashMap::from([(
                MAC.to_owned(),
                vec![Sandbox {
                    device_id: SANDBOX.into(),
                    agent_id: Some("quill".into()),
                    chat_id: None,
                    space_id: None,
                    provider: wavex_proto::BoxProvider::Local,
                    step: None,
                    state: SandboxState::Running,
                    error: None,
                    created_at: now - 9 * DAY,
                }],
            )])),
            mcp: Mutex::new(HashMap::from([(
                MAC.to_owned(),
                vec![
                    mcp_server("github", "GitHub", McpServerStatus::Connected, Some("demo-dev"), now),
                    mcp_server("linear", "Linear", McpServerStatus::NeedsAuth, None, now),
                ],
            )])),
            made: Mutex::new(0),
        }
    }
}

impl DemoHost {
    /// What the demo's edge lists. A sign-in started is finished by the
    /// time it is asked again.
    pub(crate) fn integrations(&self) -> IntegrationsState {
        let mut state = lock(&self.machines.integrations);
        for app in &mut state.apps {
            if let Some(connection) = app.connection.as_mut().filter(|c| c.state == IntegrationConnectionState::Pending) {
                connection.state = IntegrationConnectionState::Connected;
            }
        }
        state.clone()
    }

    pub(crate) fn connect_integration(&self, app: &str) -> AgentsResult<String> {
        let mut state = lock(&self.machines.integrations);
        let known = state
            .apps
            .iter_mut()
            .find(|known| known.id == app)
            .ok_or_else(|| AgentsError::refused(format!("{app} can't be connected")))?;
        if known.connected() {
            return Err(AgentsError::refused(format!("{} is connected already", known.name)));
        }
        known.connection =
            Some(IntegrationConnection { id: format!("ca_{app}_{}", now_ms()), state: IntegrationConnectionState::Pending });
        Ok(format!("{SIGN_IN}{app}"))
    }

    pub(crate) fn disconnect_integration(&self, connection_id: &str) -> AgentsResult<()> {
        let mut state = lock(&self.machines.integrations);
        let app = state
            .apps
            .iter_mut()
            .find(|app| app.connection.as_ref().is_some_and(|c| c.id == connection_id))
            .ok_or_else(|| AgentsError::refused("That connection is gone already"))?;
        app.connection = None;
        Ok(())
    }

    pub(crate) fn servers(&self) -> Vec<Server> {
        lock(&self.machines.servers).clone()
    }

    pub(crate) fn add_server(&self, name: Option<&str>) -> AddedServer {
        let now = now_ms();
        let mut made = lock(&self.machines.made);
        *made += 1;
        let server = Server {
            device_id: format!("srv-demo{made}"),
            name: name.map(str::to_owned),
            enrolled: false,
            created_at: now,
            enrolled_at: None,
        };
        lock(&self.machines.servers).push(server.clone());
        AddedServer { server, code: format!("DEMO-{:04}", 1000 + *made), expires_at: now + 10 * MIN }
    }

    pub(crate) fn remove_server(&self, device_id: &str) {
        lock(&self.machines.servers).retain(|server| server.device_id != device_id);
    }

    /// The sandboxes and MCP servers a demo computer keeps, listed and
    /// changed as a computer does.
    pub(super) fn machines_rpc(&self, device_id: &str, method: &str, params: &Value) -> Result<Option<Value>> {
        use wavex_rpc::methods as m;
        let failed = |words: String| ClientError::HostError(format!("{method}: {words}"));
        Ok(Some(match method {
            m::LIST_SANDBOXES => {
                let kept = lock(&self.machines.sandboxes).get(device_id).cloned();
                let state = match kept {
                    Some(sandboxes) => SandboxesState { unavailable: None, sandboxes },
                    None => SandboxesState { unavailable: Some("This device runs no sandboxes".into()), sandboxes: Vec::new() },
                };
                serde_json::to_value(state).unwrap_or_default()
            }
            m::SANDBOX_ACTION => {
                let id = params["deviceId"].as_str().unwrap_or_default();
                let mut kept = lock(&self.machines.sandboxes);
                let sandbox = kept
                    .get_mut(device_id)
                    .ok_or_else(|| failed("This device runs no sandboxes".into()))?
                    .iter_mut()
                    .find(|sandbox| sandbox.device_id == id)
                    .ok_or_else(|| failed(format!("No sandbox {id} here")))?;
                match (params["action"].as_str(), sandbox.state) {
                    (Some("start"), SandboxState::Stopped | SandboxState::Running) => sandbox.state = SandboxState::Running,
                    (Some("stop"), SandboxState::Running | SandboxState::Stopped) => sandbox.state = SandboxState::Stopped,
                    (Some("retry"), SandboxState::Failed) => {
                        sandbox.state = SandboxState::Running;
                        sandbox.error = None;
                    }
                    (Some("start" | "stop" | "retry"), state) => {
                        return Err(failed(format!("The sandbox is {state:?} now; that can't be done to it").to_lowercase()));
                    }
                    (other, _) => return Err(ClientError::InvalidArgument(format!("{method}: action {other:?}"))),
                }
                json!({ "sandbox": sandbox })
            }
            m::LIST_MCP_SERVERS => {
                let servers = lock(&self.machines.mcp).get(device_id).cloned().unwrap_or_default();
                let requests = lock(&self.requests).get(device_id).map(|held| held.mcp.clone()).unwrap_or_default();
                serde_json::to_value(McpServersSnapshot { servers, requests, ..McpServersSnapshot::default() })
                    .unwrap_or_default()
            }
            m::RESOLVE_MCP_REQUEST => {
                let id = params["id"].as_str().unwrap_or_default();
                let approve = params["approve"].as_bool().unwrap_or(false);
                let mut held = lock(&self.requests);
                let request = held
                    .get_mut(device_id)
                    .and_then(|held| held.mcp.iter_mut().find(|r| r.id == id && r.status == McpRequestStatus::Pending))
                    .ok_or_else(|| failed(format!("no request `{id}` waits for an answer")))?;
                request.status = if approve { McpRequestStatus::Approved } else { McpRequestStatus::Declined };
                if approve {
                    let mut servers = lock(&self.machines.mcp);
                    let servers = servers.entry(device_id.to_owned()).or_default();
                    match &request.change {
                        McpChange::Add { preset, name, .. } => {
                            let id = preset
                                .clone()
                                .or_else(|| name.as_deref().map(str::to_lowercase).filter(|id| id.bytes().all(|b| b.is_ascii_alphanumeric())))
                                .unwrap_or_else(|| format!("mcp-{}", servers.len() + 1));
                            let name = name.clone().unwrap_or_else(|| id.clone());
                            servers.push(mcp_server(&id, &name, McpServerStatus::NeedsAuth, None, now_ms()));
                            request.server_id = Some(id);
                        }
                        McpChange::Remove { server } => servers.retain(|known| &known.id != server),
                        McpChange::SetEnabled { server, enabled } => {
                            for known in servers.iter_mut().filter(|known| &known.id == server) {
                                known.enabled = *enabled;
                            }
                        }
                    }
                }
                serde_json::to_value(&*request).unwrap_or_default()
            }
            _ => return Ok(None),
        }))
    }
}
