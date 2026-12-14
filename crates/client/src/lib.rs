mod agent_edit;
mod agents;
pub mod attachments;
pub mod auth;
pub mod catalog;
mod client;
pub mod cloud;
mod cloud_agents;
mod cloud_stage;
pub mod config;
pub mod connectivity;
mod crash;
mod demo;
pub mod error;
pub mod events;
mod integrations;
mod host_stream;
mod live;
mod machines;
pub mod provider_login;
pub mod providers;
pub mod rpc;
pub mod runtime;
pub mod session;
pub mod subagents;
pub mod team;
pub mod terminal;
pub mod workspace;

pub use agent_edit::{AgentDraft, AgentGroupDraft, AgentHome, AgentsError, AgentsResult, MainChatContinued};
pub use agents::{RequestOutcome, RequestStatus};
pub use integrations::{IntegrationAppView, IntegrationState, IntegrationsView, McpServerInfo, McpServerState};
pub use machines::{AddedServer, SandboxAction, SandboxRunState, SandboxView, SandboxesView, ServerInfo};
pub use client::{Client, NewSession, PRELOAD_CAP, PushPrefs, SessionTarget, WARM_SESSION_CAP};
pub use cloud::CloudRepoRef;
pub use cloud_agents::{CloudAgentMachine, CloudAgentModel, CloudAgentOffer, CloudCommand};
pub use config::{
    AuthTokens, ClientConfig, Credentials, DemoFixture, DemoOptions, StreamSpeed, TranscriptScale,
};
pub use connectivity::{Connectivity, ConnectivityState, SendState};
pub use error::ClientError;
pub use events::{ClientEvent, ClientListener};
pub use provider_login::{LoginProvider, ProviderLoginStart};
pub use session::{
    AppendHint, BusyPolicy, ComposerState, Entry, HostCapabilities, HostInfo, InputRequest,
    LiveStatus, LocalEcho, OutgoingAttachment, PendingKind, PendingSend, QueueEditAction,
    QueueEditFinish, QueueEditLease, QueueEditStart, QueueGate, QueueItem, RoomState, SendOutcome,
    SendRequest, SessionHandle, SessionSnapshot, SnapshotDelta, SnapshotWatch, TranscriptLoad,
};
pub use subagents::{SubagentInfo, SubagentOrigin, SubagentSink, SubagentState, SubagentWatch};
pub use team::{
    TeamAccess, TeamAgentView, TeamChatReadOnly, TeamChatView, TeamError, TeamReach, TeamRefusal, TeamRight,
    TeamView, TeamsView,
};
pub use terminal::{TerminalInfo, TerminalLink, TerminalReplies, TerminalSink, TerminalUpdate};
pub use workspace::{
    AgentChangeKind, AgentGroupView, AgentSandbox, McpChangeKind, McpRequestDetail, McpServerKind, AgentMood, AgentStatus, AgentTask, AgentView, AgentsView,
    ComputerNode, DeviceKind, DeviceNode, DeviceTree, DeviceView, FrontPage, NeedsYou,
    NeedsYouItem, NeedsYouKind, ProjectRef, ProjectView, PullRequestGroups, RequestLine,
    RequestView, SearchField, SearchHit, SectionView, SessionRow, WorkspaceSnapshot,
    project_color_index, relative_time_label,
};
pub use wavex_term_link::remote::TerminalPath;

pub use wavex_doc::{MessagePart, MessageRole, MessageStatus, SessionMessageEntry};
pub use wavex_proto::{
    AgentPlace, ChangeRequestState, ChangeRequestSummary, ChatConfig, ChatIndicator, ContextUsage,
    DevicePlacement, TaskLane, UserInputAnswer, UserInputQuestion, WorktreeSpec,
};

pub(crate) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub(crate) fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn read<T>(lock: &std::sync::RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn write<T>(lock: &std::sync::RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
