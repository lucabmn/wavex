//! What the phone changes about the persistent agents and the person's
//! machines: agents, groups and tasks; the apps connected; sandboxes and
//! servers; and the answers to what an agent asked of a device's MCP
//! servers. Every write here fails with an [`AgentsError`] that says why in
//! a sentence for the person.

use std::future::Future;

use wavex_client as zc;

use super::CoreClient;
use super::agents::{AgentPlace, RequestOutcome, TaskLane};
use super::types::ChatConfig;

#[path = "cloud_agents.rs"]
mod cloud_agents;

/// A lost reply need not mean that a remote change failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum AgentsError {
    /// No such agent, group, chat or device here.
    #[error("not found: {message}")]
    NotFound { message: String },
    #[error("{message}")]
    InvalidArgument { message: String },
    /// The device that would do it can't: its Wavex is too old for it, or
    /// it is not that kind of device. `capability` is what it doesn't say
    /// it has, when that is the reason.
    #[error("{message}")]
    Unsupported { device_id: String, capability: Option<String>, message: String },
    /// The device that would do it isn't reachable now.
    #[error("{message}")]
    Offline { device_id: String, message: String },
    /// Refused as asked: by the rules every device keeps, by the device
    /// that was asked, or by the edge, in their words.
    #[error("{message}")]
    Refused { message: String },
    #[error("network: {message}")]
    Network { message: String },
    #[error("auth: {message}")]
    Auth { message: String },
    #[error("{message}")]
    Internal { message: String },
}

impl From<zc::AgentsError> for AgentsError {
    fn from(error: zc::AgentsError) -> Self {
        use zc::AgentsError as E;
        match error {
            E::NotFound(message) => AgentsError::NotFound { message },
            E::InvalidArgument(message) => AgentsError::InvalidArgument { message },
            E::Unsupported { device_id, capability, reason } => {
                AgentsError::Unsupported { device_id, capability, message: reason }
            }
            E::Offline { device_id, reason } => AgentsError::Offline { device_id, message: reason },
            E::Refused { reason } => AgentsError::Refused { message: reason },
            E::Network(message) => AgentsError::Network { message },
            E::Auth(message) => AgentsError::Auth { message },
            E::Internal(message) => AgentsError::Internal { message },
        }
    }
}

pub type AgentsResult<T> = Result<T, AgentsError>;

/// Runs a write on the core's runtime.
async fn run<T, F>(fut: F) -> AgentsResult<T>
where
    F: Future<Output = zc::AgentsResult<T>> + Send + 'static,
    T: Send + 'static,
{
    match zc::runtime::run(async move { Ok(fut.await) }).await {
        Ok(done) => done.map_err(Into::into),
        Err(error) => Err(AgentsError::Internal { message: error.to_string() }),
    }
}

impl From<AgentPlace> for zc::AgentPlace {
    fn from(place: AgentPlace) -> Self {
        match place {
            AgentPlace::Host => zc::AgentPlace::Host,
            AgentPlace::Sandbox => zc::AgentPlace::Sandbox,
            AgentPlace::Cloud => zc::AgentPlace::Cloud,
            AgentPlace::Unknown => zc::AgentPlace::Unknown,
        }
    }
}

impl From<TaskLane> for zc::TaskLane {
    fn from(lane: TaskLane) -> Self {
        match lane {
            TaskLane::Todo => zc::TaskLane::Todo,
            TaskLane::Doing => zc::TaskLane::Doing,
            TaskLane::Waiting => zc::TaskLane::Waiting,
            TaskLane::Blocked => zc::TaskLane::Blocked,
            TaskLane::Done => zc::TaskLane::Done,
        }
    }
}

/// An agent as its editor saves it: every field the editor shows, as the
/// person left it. A new agent's `home_device_id` and `place` are fixed once
/// it is made; for one that exists they are ignored (a different home is
/// refused).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AgentDraft {
    pub name: String,
    #[uniffi(default = None)]
    pub role: Option<String>,
    #[uniffi(default = "")]
    pub instructions: String,
    /// What a new chat of the agent starts with; `None` is its device's own.
    #[uniffi(default = None)]
    pub config: Option<ChatConfig>,
    /// Where a new agent lives (`agent_homes`); `None` lets the person's
    /// computers pick.
    #[uniffi(default = None)]
    pub home_device_id: Option<String>,
    pub place: AgentPlace,
    #[uniffi(default = None)]
    pub group_id: Option<String>,
    #[uniffi(default = None)]
    pub voice: Option<String>,
    #[uniffi(default = None)]
    pub emoji: Option<String>,
    /// Its own colour; `None` is the one its id lands on.
    #[uniffi(default = None)]
    pub hue: Option<String>,
    /// Making it the chief unmakes the one before.
    #[uniffi(default = false)]
    pub chief: bool,
    /// The connected apps its chats may use; `None` is none.
    #[uniffi(default = None)]
    pub allowed_integrations: Option<Vec<String>>,
    /// The MCP servers of its home its chats may use; `None` is every
    /// enabled one.
    #[uniffi(default = None)]
    pub allowed_servers: Option<Vec<String>>,
}

impl TryFrom<AgentDraft> for zc::AgentDraft {
    type Error = AgentsError;

    fn try_from(d: AgentDraft) -> AgentsResult<Self> {
        let config = match d.config {
            Some(config) => Some(
                zc::ChatConfig::try_from(config)
                    .map_err(|error| AgentsError::InvalidArgument { message: error.to_string() })?,
            ),
            None => None,
        };
        Ok(zc::AgentDraft {
            name: d.name,
            role: d.role,
            instructions: d.instructions,
            config,
            home_device_id: d.home_device_id,
            place: d.place.into(),
            group_id: d.group_id,
            voice: d.voice,
            emoji: d.emoji,
            hue: d.hue,
            chief: d.chief,
            allowed_integrations: d.allowed_integrations,
            allowed_servers: d.allowed_servers,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentGroupDraft {
    pub name: String,
    #[uniffi(default = None)]
    pub hue: Option<String>,
    #[uniffi(default = None)]
    pub lead_agent_id: Option<String>,
}

/// A computer an agent can be made to live on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentHome {
    pub device_id: String,
    pub name: String,
    pub online: bool,
    /// Its Wavex runs agents; one that doesn't can't be picked.
    pub runs_agents: bool,
    /// It runs sandbox machines (`AgentPlace::Sandbox`).
    pub runs_sandboxes: bool,
    /// Where a new agent nobody places goes now.
    pub is_default: bool,
}

impl From<zc::AgentHome> for AgentHome {
    fn from(h: zc::AgentHome) -> Self {
        Self {
            device_id: h.device_id,
            name: h.name,
            online: h.online,
            runs_agents: h.runs_agents,
            runs_sandboxes: h.runs_sandboxes,
            is_default: h.is_default,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum IntegrationState {
    NotConnected,
    Connected,
    /// A sign-in was started and hasn't finished.
    Pending,
    /// The service no longer honours it: connect again.
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IntegrationApp {
    pub id: String,
    pub name: String,
    pub state: IntegrationState,
    /// What `disconnect_integration` takes.
    pub connection_id: Option<String>,
}

/// The person's accounts in other services. Read again on
/// `WorkspaceChanged`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IntegrationsView {
    /// Whether the edge was heard from yet.
    pub known: bool,
    /// False where there are no integrations at all.
    pub available: bool,
    pub apps: Vec<IntegrationApp>,
    /// Why the last ask failed; what was heard before stays.
    pub error: Option<String>,
    /// The app a sign-in is under way for in the browser.
    pub connecting: Option<String>,
}

impl From<zc::IntegrationsView> for IntegrationsView {
    fn from(v: zc::IntegrationsView) -> Self {
        Self {
            known: v.known,
            available: v.available,
            apps: v
                .apps
                .into_iter()
                .map(|app| IntegrationApp {
                    id: app.id,
                    name: app.name,
                    state: match app.state {
                        zc::IntegrationState::NotConnected => IntegrationState::NotConnected,
                        zc::IntegrationState::Connected => IntegrationState::Connected,
                        zc::IntegrationState::Pending => IntegrationState::Pending,
                        zc::IntegrationState::Broken => IntegrationState::Broken,
                    },
                    connection_id: app.connection_id,
                })
                .collect(),
            error: v.error,
            connecting: v.connecting,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum McpServerState {
    Connected,
    NeedsAuth,
    Authorizing,
    ReauthRequired,
    Error,
    Disabled,
}

/// One of a device's MCP servers, for an agent's allow-list.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpServerInfo {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub state: McpServerState,
    pub account_label: Option<String>,
}

impl From<zc::McpServerInfo> for McpServerInfo {
    fn from(s: zc::McpServerInfo) -> Self {
        Self {
            id: s.id,
            name: s.name,
            enabled: s.enabled,
            state: match s.state {
                zc::McpServerState::Connected => McpServerState::Connected,
                zc::McpServerState::NeedsAuth => McpServerState::NeedsAuth,
                zc::McpServerState::Authorizing => McpServerState::Authorizing,
                zc::McpServerState::ReauthRequired => McpServerState::ReauthRequired,
                zc::McpServerState::Error => McpServerState::Error,
                zc::McpServerState::Disabled => McpServerState::Disabled,
            },
            account_label: s.account_label,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SandboxAction {
    Start,
    Stop,
    /// Makes one that failed anew.
    Retry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SandboxRunState {
    Creating,
    Running,
    Stopped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SandboxView {
    pub device_id: String,
    /// The computer that keeps it: where its actions go.
    pub keeper_device_id: String,
    pub agent_id: String,
    pub state: SandboxRunState,
    pub error: Option<String>,
    pub created_at_ms: i64,
}

impl From<zc::SandboxView> for SandboxView {
    fn from(s: zc::SandboxView) -> Self {
        Self {
            device_id: s.device_id,
            keeper_device_id: s.keeper_device_id,
            agent_id: s.agent_id,
            state: match s.state {
                zc::SandboxRunState::Creating => SandboxRunState::Creating,
                zc::SandboxRunState::Running => SandboxRunState::Running,
                zc::SandboxRunState::Stopped => SandboxRunState::Stopped,
                zc::SandboxRunState::Failed => SandboxRunState::Failed,
            },
            error: s.error,
            created_at_ms: s.created_at_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SandboxesView {
    /// Why the computer can't run one now; `None` when it can.
    pub unavailable: Option<String>,
    pub sandboxes: Vec<SandboxView>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServerInfo {
    pub device_id: String,
    pub name: Option<String>,
    /// Whether it traded its code; until then it is only expected.
    pub enrolled: bool,
    pub online: bool,
    pub created_at_ms: i64,
    pub enrolled_at_ms: Option<i64>,
    /// The agents that live there: what removing it is said to touch.
    pub agent_ids: Vec<String>,
}

impl From<zc::ServerInfo> for ServerInfo {
    fn from(s: zc::ServerInfo) -> Self {
        Self {
            device_id: s.device_id,
            name: s.name,
            enrolled: s.enrolled,
            online: s.online,
            created_at_ms: s.created_at_ms,
            enrolled_at_ms: s.enrolled_at_ms,
            agent_ids: s.agent_ids,
        }
    }
}

/// A server just added. The code is shown once: on the server,
/// `wavex login --code <code>` before `expires_at_ms`.
/// An agent's main chat archived and a new one started, which the app
/// opens next.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MainChatContinued {
    pub agent_id: String,
    /// The new main chat, which the agent carries on in.
    pub main_chat_id: String,
    /// The one before it, archived and still there to read.
    pub previous_chat_id: String,
}

impl From<zc::MainChatContinued> for MainChatContinued {
    fn from(done: zc::MainChatContinued) -> Self {
        MainChatContinued {
            agent_id: done.agent_id,
            main_chat_id: done.main_chat_id,
            previous_chat_id: done.previous_chat_id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AddedServer {
    pub server: ServerInfo,
    pub code: String,
    pub expires_at_ms: i64,
}

#[uniffi::export]
impl CoreClient {
    /// The computers a new agent can live on, and which one a new agent
    /// nobody places goes to.
    pub fn agent_homes(&self) -> Vec<AgentHome> {
        self.client.agent_homes().into_iter().map(Into::into).collect()
    }

    /// Makes an agent (`agent_id` null) or changes one; returns its id.
    pub fn save_agent(&self, agent_id: Option<String>, draft: AgentDraft) -> AgentsResult<String> {
        Ok(self.client.save_agent(agent_id.as_deref(), &draft.try_into()?)?)
    }

    /// Puts the agent away with its main chat, or brings both back. Its
    /// computer stops a sandbox it runs in and keeps its disk
    /// (`AgentView.sandbox`).
    pub fn set_agent_archived(&self, agent_id: String, archived: bool) -> AgentsResult<()> {
        Ok(self.client.set_agent_archived(&agent_id, archived)?)
    }

    /// Deletes the agent; its chats stay as ordinary chats. Its computer
    /// deletes a sandbox it ran in, disk and all (`AgentView.sandbox`).
    pub fn delete_agent(&self, agent_id: String) -> AgentsResult<()> {
        Ok(self.client.delete_agent(&agent_id)?)
    }

    /// Archives the person's own agent's main chat, still there to read,
    /// and starts a new one that begins with a handover note; the memory in
    /// the agent's folder stays. Its home device does it, and refuses while
    /// the main chat is busy (`Refused`, in its words). The app opens
    /// `main_chat_id` next.
    pub async fn archive_and_continue_main_chat(&self, agent_id: String) -> AgentsResult<MainChatContinued> {
        let client = self.client.clone();
        Ok(run(async move { client.archive_and_continue_main_chat(&agent_id).await }).await?.into())
    }

    /// Makes a group (`group_id` null) or changes one; returns its id.
    pub fn save_agent_group(&self, group_id: Option<String>, draft: AgentGroupDraft) -> AgentsResult<String> {
        let draft = zc::AgentGroupDraft { name: draft.name, hue: draft.hue, lead_agent_id: draft.lead_agent_id };
        Ok(self.client.save_agent_group(group_id.as_deref(), &draft)?)
    }

    /// Deletes the group; its agents stay, in no group.
    pub fn delete_agent_group(&self, group_id: String) -> AgentsResult<()> {
        Ok(self.client.delete_agent_group(&group_id)?)
    }

    /// Hands the agent a task: a new chat of its own, which the app opens
    /// for the person to write the task in. Returns the chat's id.
    pub fn create_agent_task(&self, agent_id: String, title: Option<String>) -> AgentsResult<String> {
        Ok(self.client.create_agent_task(&agent_id, title.as_deref())?)
    }

    /// Puts a task in a lane of its agent's board at `rank`; a null lane
    /// hands it back to where its chat is.
    pub fn set_task_lane(&self, chat_id: String, lane: Option<TaskLane>, rank: Option<String>) -> AgentsResult<()> {
        Ok(self.client.set_task_lane(&chat_id, lane.map(Into::into), rank.as_deref())?)
    }

    /// The person's accounts in other services as last heard.
    pub fn integrations(&self) -> IntegrationsView {
        self.client.integrations().into()
    }

    /// Asks the edge what can be connected and what is.
    pub async fn refresh_integrations(&self) -> AgentsResult<IntegrationsView> {
        let client = self.client.clone();
        Ok(run(async move { client.refresh_integrations().await }).await?.into())
    }

    /// Starts connecting `app`; the answer is the page the app opens in the
    /// browser. The list is asked after until it is connected, and when the
    /// app comes back to the front (`on_foreground`).
    pub async fn connect_integration(&self, app: String) -> AgentsResult<String> {
        let client = self.client.clone();
        run(async move { client.connect_integration(&app).await }).await
    }

    pub async fn disconnect_integration(&self, connection_id: String) -> AgentsResult<()> {
        let client = self.client.clone();
        run(async move { client.disconnect_integration(&connection_id).await }).await
    }

    /// The MCP servers `device_id` has, for an agent's allow-list.
    pub async fn list_mcp_servers(&self, device_id: String) -> AgentsResult<Vec<McpServerInfo>> {
        let client = self.client.clone();
        Ok(run(async move { client.list_mcp_servers(&device_id).await }).await?.into_iter().map(Into::into).collect())
    }

    /// The person's yes or no to a change an agent asked for to one of the
    /// device's MCP servers (`NeedsYouKind::McpRequest`).
    pub async fn answer_mcp_request(
        &self,
        device_id: String,
        request_id: String,
        approve: bool,
    ) -> AgentsResult<RequestOutcome> {
        let client = self.client.clone();
        Ok(run(async move { client.answer_mcp_request(&device_id, &request_id, approve).await }).await?.into())
    }

    /// The sandboxes `computer_id` keeps.
    pub async fn list_sandboxes(&self, computer_id: String) -> AgentsResult<SandboxesView> {
        let client = self.client.clone();
        let view = run(async move { client.list_sandboxes(&computer_id).await }).await?;
        Ok(SandboxesView { unavailable: view.unavailable, sandboxes: view.sandboxes.into_iter().map(Into::into).collect() })
    }

    /// Starts, stops or makes anew a sandbox its computer keeps.
    pub async fn sandbox_action(
        &self,
        computer_id: String,
        sandbox_id: String,
        action: SandboxAction,
    ) -> AgentsResult<SandboxView> {
        let client = self.client.clone();
        let action = match action {
            SandboxAction::Start => zc::SandboxAction::Start,
            SandboxAction::Stop => zc::SandboxAction::Stop,
            SandboxAction::Retry => zc::SandboxAction::Retry,
        };
        Ok(run(async move { client.sandbox_action(&computer_id, &sandbox_id, action).await }).await?.into())
    }

    /// The person's own servers: enrolled and still expected.
    pub async fn list_servers(&self) -> AgentsResult<Vec<ServerInfo>> {
        let client = self.client.clone();
        Ok(run(async move { client.list_servers().await }).await?.into_iter().map(Into::into).collect())
    }

    /// Adds a server and returns the code it is let in with.
    pub async fn add_server(&self, name: Option<String>) -> AgentsResult<AddedServer> {
        let client = self.client.clone();
        let added = run(async move { client.add_server(name.as_deref()).await }).await?;
        Ok(AddedServer { server: added.server.into(), code: added.code, expires_at_ms: added.expires_at_ms })
    }

    /// Sends a server away. Its agents (`ServerInfo.agent_ids`) keep it as
    /// their home until given another.
    pub async fn remove_server(&self, device_id: String) -> AgentsResult<()> {
        let client = self.client.clone();
        run(async move { client.remove_server(&device_id).await }).await
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::client_ffi::agents::NeedsYouKind;
    use crate::client_ffi::types::SandboxLevel;

    fn demo() -> CoreClient {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "wavex-agent-edit-demo-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut config = zc::ClientConfig::new("https://edge.invalid", &dir);
        config.device_id = "agent-edit-test".into();
        let client =
            zc::Client::new(config, zc::Credentials::Demo(Default::default()), Arc::new(zc::events::NullListener))
                .unwrap();
        CoreClient { client, teams: Default::default() }
    }

    fn block<T>(future: impl Future<Output = T>) -> T {
        zc::runtime::shared().block_on(future)
    }

    #[test]
    fn private_cloud_never_books_in_demo_and_preserves_distinct_confirmations() {
        use super::cloud_agents::CloudCommand;
        let core = demo();
        assert!(!core.cloud_agent_home("dev-mac".into()));
        assert!(block(core.cloud_agent_offer("dev-mac".into())).is_err());
        assert!(block(core.cloud_agent_machines("dev-mac".into())).is_err());
        assert_eq!(zc::CloudCommand::from(CloudCommand::SetUp), zc::CloudCommand::SetUp);
        assert_eq!(zc::CloudCommand::from(CloudCommand::StartFresh), zc::CloudCommand::StartFresh);
        assert_ne!(zc::CloudCommand::from(CloudCommand::Retry), zc::CloudCommand::StartFresh);
    }

    #[test]
    fn an_error_crosses_with_its_device_its_capability_and_its_sentence() {
        let crossed = AgentsError::from(zc::AgentsError::Unsupported {
            device_id: "old-mac".into(),
            capability: Some("agents-v1".into()),
            reason: "old-mac's Wavex doesn't run agents yet".into(),
        });
        assert_eq!(
            crossed,
            AgentsError::Unsupported {
                device_id: "old-mac".into(),
                capability: Some("agents-v1".into()),
                message: "old-mac's Wavex doesn't run agents yet".into(),
            }
        );
        assert_eq!(crossed.to_string(), "old-mac's Wavex doesn't run agents yet");
        let offline = AgentsError::from(zc::AgentsError::Offline { device_id: "mac".into(), reason: "Mac is off".into() });
        assert_eq!(offline, AgentsError::Offline { device_id: "mac".into(), message: "Mac is off".into() });
        assert_eq!(
            AgentsError::from(zc::AgentsError::Refused { reason: "No.".into() }),
            AgentsError::Refused { message: "No.".into() }
        );
    }

    #[test]
    fn a_draft_crosses_with_its_config_and_an_unknown_one_says_what() {
        let config = ChatConfig {
            harness: "claude-code".into(),
            model: Some("opus".into()),
            reasoning: None,
            model_options: HashMap::new(),
            sandbox: SandboxLevel::WorkspaceWrite,
            access: Some("auto".into()),
        };
        let draft = AgentDraft {
            name: "Ledger".into(),
            role: None,
            instructions: "Watch the invoices.".into(),
            config: Some(config.clone()),
            home_device_id: Some("dev-mac".into()),
            place: AgentPlace::Sandbox,
            group_id: None,
            voice: None,
            emoji: Some("📒".into()),
            hue: None,
            chief: false,
            allowed_integrations: Some(vec!["outlook".into()]),
            allowed_servers: None,
        };
        let core = zc::AgentDraft::try_from(draft.clone()).unwrap();
        assert_eq!(core.place, zc::AgentPlace::Sandbox);
        let crossed = core.config.unwrap();
        assert_eq!(crossed.access, wavex_proto::AccessMode::Auto);
        // And back, as the agent's view shows it.
        assert_eq!(ChatConfig::from(&crossed).access.as_deref(), Some("auto"));
        let unknown = AgentDraft { config: Some(ChatConfig { access: Some("sometimes".into()), ..config }), ..draft };
        let refused = zc::AgentDraft::try_from(unknown).unwrap_err();
        assert!(matches!(&refused, AgentsError::InvalidArgument { message } if message.contains("sometimes")), "{refused:?}");
    }

    #[test]
    fn the_demo_takes_writes_through_the_ffi() {
        let core = demo();
        assert!(core.agent_homes().iter().any(|home| home.device_id == "dev-mac" && home.runs_sandboxes));
        let id = core
            .save_agent(
                None,
                AgentDraft {
                    name: "Ledger".into(),
                    role: None,
                    instructions: String::new(),
                    config: None,
                    home_device_id: Some("dev-mac".into()),
                    place: AgentPlace::Host,
                    group_id: None,
                    voice: Some("sage".into()),
                    emoji: None,
                    hue: None,
                    chief: false,
                    allowed_integrations: None,
                    allowed_servers: Some(vec!["github".into()]),
                },
            )
            .unwrap();
        let agent = core.agent(id.clone()).unwrap();
        assert_eq!((agent.voice.as_deref(), agent.allowed_servers.clone()), (Some("sage"), Some(vec!["github".to_owned()])));
        assert!(core.agent("quill".into()).unwrap().sandbox.is_some());
        let task = core.create_agent_task(id.clone(), None).unwrap();
        core.set_task_lane(task, Some(TaskLane::Waiting), None).unwrap();
        assert!(matches!(core.delete_agent("nobody".into()), Err(AgentsError::NotFound { .. })));
        // A new main chat, which the app opens next; the old one is archived.
        let old = agent.main_chat_id.clone().expect("its main chat");
        let done = block(core.archive_and_continue_main_chat(id.clone())).unwrap();
        assert_eq!((done.agent_id.as_str(), done.previous_chat_id.as_str()), (id.as_str(), old.as_str()));
        assert_eq!(core.agent(id.clone()).unwrap().main_chat_id, Some(done.main_chat_id.clone()));
        assert!(matches!(
            block(core.archive_and_continue_main_chat("nobody".into())),
            Err(AgentsError::NotFound { .. })
        ));
        core.delete_agent(id).unwrap();

        let item = core.needs_you().items.into_iter().find(|item| item.kind == NeedsYouKind::McpRequest).unwrap();
        let request = item.request.unwrap();
        assert_eq!(request.mcp_change, Some(super::super::agents::McpChangeKind::Add));
        let outcome = block(core.answer_mcp_request(request.device_id, request.id, false)).unwrap();
        assert_eq!(outcome.status, super::super::agents::RequestStatus::Declined);

        let view = block(core.refresh_integrations()).unwrap();
        assert!(view.known && view.apps.iter().any(|app| app.state == IntegrationState::Broken));
        let sandbox = block(core.sandbox_action("dev-mac".into(), "sbx-quill".into(), SandboxAction::Stop)).unwrap();
        assert_eq!(sandbox.state, SandboxRunState::Stopped);
        let added = block(core.add_server(None)).unwrap();
        assert!(block(core.list_servers()).unwrap().iter().any(|server| server.device_id == added.server.device_id));
        assert!(matches!(
            block(core.list_sandboxes("dev-studio".into())),
            Err(AgentsError::Unsupported { capability: Some(_), .. })
        ));
    }
}
