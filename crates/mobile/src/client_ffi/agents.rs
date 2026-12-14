use std::sync::Arc;
use wavex_client as zc;

use super::session::{SendOutcome, SendRequest};
use super::types::{ChatConfig, ChatIndicator, CoreResult};
use super::{CoreClient, on_runtime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentMood {
    NeedsYou,
    Failed,
    Working,
    Done,
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentStatus {
    NeedsYou,
    Failed,
    Working,
    Done,
    Idle,
    Asleep,
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentPlace {
    Host,
    Sandbox,
    Cloud,
    Unknown,
}

impl From<zc::AgentPlace> for AgentPlace {
    fn from(place: zc::AgentPlace) -> Self {
        match place {
            zc::AgentPlace::Host => AgentPlace::Host,
            zc::AgentPlace::Sandbox => AgentPlace::Sandbox,
            zc::AgentPlace::Cloud => AgentPlace::Cloud,
            zc::AgentPlace::Unknown => AgentPlace::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TaskLane {
    Todo,
    Doing,
    Waiting,
    Blocked,
    Done,
}

impl From<zc::TaskLane> for TaskLane {
    fn from(lane: zc::TaskLane) -> Self {
        match lane {
            zc::TaskLane::Todo => TaskLane::Todo,
            zc::TaskLane::Doing => TaskLane::Doing,
            zc::TaskLane::Waiting => TaskLane::Waiting,
            zc::TaskLane::Blocked => TaskLane::Blocked,
            zc::TaskLane::Done => TaskLane::Done,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AgentTask {
    pub chat_id: String,
    pub title: String,
    pub lane: TaskLane,
    pub picked_lane: Option<TaskLane>,
    pub rank: Option<String>,
    pub assigned_by_chat_id: Option<String>,
    pub assigned_by_agent_id: Option<String>,
    pub assigned_by_agent_name: Option<String>,
    pub needs: Option<String>,
    pub asks: bool,
    pub indicator: ChatIndicator,
    pub created_at_ms: i64,
    pub last_activity_ms: i64,
}

impl From<&zc::AgentTask> for AgentTask {
    fn from(t: &zc::AgentTask) -> Self {
        Self {
            chat_id: t.chat_id.clone(),
            title: t.title.clone(),
            lane: t.lane.into(),
            picked_lane: t.picked_lane.map(Into::into),
            rank: t.rank.clone(),
            assigned_by_chat_id: t.assigned_by_chat_id.clone(),
            assigned_by_agent_id: t.assigned_by_agent_id.clone(),
            assigned_by_agent_name: t.assigned_by_agent_name.clone(),
            needs: t.needs.clone(),
            asks: t.asks,
            indicator: t.indicator.into(),
            created_at_ms: t.created_at_ms,
            last_activity_ms: t.last_activity_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AgentView {
    pub id: String,
    pub name: String,
    pub emoji: Option<String>,
    pub image: Option<String>,
    pub hue: String,
    pub role: Option<String>,
    pub group_id: Option<String>,
    pub group_name: Option<String>,
    pub chief: bool,
    pub home_device_id: String,
    pub home_device_name: Option<String>,
    pub run_device_id: String,
    pub place: AgentPlace,
    pub main_chat_id: Option<String>,
    pub archived: bool,
    pub created_at_ms: i64,
    pub mood: AgentMood,
    pub status: AgentStatus,
    pub offline: bool,
    pub asleep_until_ms: Option<i64>,
    pub needs_count: u32,
    pub working_count: u32,
    pub open_tasks: u32,
    pub tasks: Vec<AgentTask>,
    /// What its editor shows beside the above.
    #[uniffi(default = "")]
    pub instructions: String,
    /// What a new chat of it starts with; `None` is its device's own.
    #[uniffi(default = None)]
    pub config: Option<ChatConfig>,
    #[uniffi(default = None)]
    pub voice: Option<String>,
    /// Whether it is marked the chief; `chief` is the one the workspace
    /// honours.
    #[uniffi(default = false)]
    pub chief_marked: bool,
    /// The connected apps its chats may use; `None` is none.
    #[uniffi(default = None)]
    pub allowed_integrations: Option<Vec<String>>,
    /// The MCP servers its chats may use; `None` is every enabled one.
    #[uniffi(default = None)]
    pub allowed_servers: Option<Vec<String>>,
    /// The machine it runs in, for an agent in a sandbox.
    #[uniffi(default = None)]
    pub sandbox: Option<AgentSandbox>,
}

/// An agent's sandbox machine and the computer that keeps it. Archiving the
/// agent stops the machine there and keeps its disk; deleting the agent
/// deletes the machine there, disk and all. The agent's folder on the
/// computer is never in it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentSandbox {
    pub keeper_device_id: String,
    #[uniffi(default = None)]
    pub keeper_device_name: Option<String>,
    /// The machine, once its computer has made it.
    #[uniffi(default = None)]
    pub device_id: Option<String>,
}

impl From<&zc::AgentView> for AgentView {
    fn from(a: &zc::AgentView) -> Self {
        Self {
            id: a.id.clone(),
            name: a.name.clone(),
            emoji: a.emoji.clone(),
            image: a.image.clone(),
            hue: a.hue.clone(),
            role: a.role.clone(),
            group_id: a.group_id.clone(),
            group_name: a.group_name.clone(),
            chief: a.chief,
            home_device_id: a.home_device_id.clone(),
            home_device_name: a.home_device_name.clone(),
            run_device_id: a.run_device_id.clone(),
            place: a.place.into(),
            main_chat_id: a.main_chat_id.clone(),
            archived: a.archived,
            created_at_ms: a.created_at_ms,
            mood: match a.mood {
                zc::AgentMood::NeedsYou => AgentMood::NeedsYou,
                zc::AgentMood::Failed => AgentMood::Failed,
                zc::AgentMood::Working => AgentMood::Working,
                zc::AgentMood::Done => AgentMood::Done,
                zc::AgentMood::Idle => AgentMood::Idle,
            },
            status: match a.status {
                zc::AgentStatus::NeedsYou => AgentStatus::NeedsYou,
                zc::AgentStatus::Failed => AgentStatus::Failed,
                zc::AgentStatus::Working => AgentStatus::Working,
                zc::AgentStatus::Done => AgentStatus::Done,
                zc::AgentStatus::Idle => AgentStatus::Idle,
                zc::AgentStatus::Asleep => AgentStatus::Asleep,
                zc::AgentStatus::Offline => AgentStatus::Offline,
            },
            offline: a.offline,
            asleep_until_ms: a.asleep_until_ms,
            needs_count: a.needs_count,
            working_count: a.working_count,
            open_tasks: a.open_tasks,
            tasks: a.tasks.iter().map(Into::into).collect(),
            instructions: a.instructions.clone(),
            config: a.config.as_ref().map(Into::into),
            voice: a.voice.clone(),
            chief_marked: a.chief_marked,
            allowed_integrations: a.allowed_integrations.clone(),
            allowed_servers: a.allowed_servers.clone(),
            sandbox: a.sandbox.as_ref().map(|s| AgentSandbox {
                keeper_device_id: s.keeper_device_id.clone(),
                keeper_device_name: s.keeper_device_name.clone(),
                device_id: s.device_id.clone(),
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentGroupView {
    pub id: String,
    pub name: String,
    pub hue: Option<String>,
    pub lead_agent_id: Option<String>,
    pub agent_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AgentsView {
    pub agents: Vec<AgentView>,
    pub archived: Vec<AgentView>,
    pub groups: Vec<AgentGroupView>,
    pub chief_id: Option<String>,
}

impl From<&zc::AgentsView> for AgentsView {
    fn from(v: &zc::AgentsView) -> Self {
        Self {
            agents: v.agents.iter().map(Into::into).collect(),
            archived: v.archived.iter().map(Into::into).collect(),
            groups: v
                .groups
                .iter()
                .map(|g| AgentGroupView {
                    id: g.id.clone(),
                    name: g.name.clone(),
                    hue: g.hue.clone(),
                    lead_agent_id: g.lead_agent_id.clone(),
                    agent_ids: g.agent_ids.clone(),
                })
                .collect(),
            chief_id: v.chief_id.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NeedsYouKind {
    IntegrationRequest,
    AgentRequest,
    /// An agent asks to add, remove or switch one of a device's MCP
    /// servers; answered with `answer_mcp_request`.
    McpRequest,
    Asks,
    Failed,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum McpChangeKind {
    Add,
    Remove,
    Enable,
    Disable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentChangeKind {
    Create,
    Update,
    Archive,
    AllowIntegration,
    AllowMcpServer,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RequestLine {
    pub field: String,
    pub value: String,
    pub before: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RequestView {
    pub id: String,
    pub device_id: String,
    pub device_name: Option<String>,
    pub change: Option<AgentChangeKind>,
    pub target_agent_id: Option<String>,
    pub app: Option<String>,
    pub app_name: Option<String>,
    pub tool: Option<String>,
    pub lines: Vec<RequestLine>,
    /// For a request to change a device's MCP servers: what kind of change,
    /// and the server it names when there is one already.
    #[uniffi(default = None)]
    pub mcp_change: Option<McpChangeKind>,
    #[uniffi(default = None)]
    pub server_id: Option<String>,
    /// For a request to change a device's MCP servers: all it says, for
    /// the person to read before they answer.
    #[uniffi(default = None)]
    pub mcp_detail: Option<McpRequestDetail>,
}

/// The kind of server a request to add one names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum McpServerKind {
    /// One the device knows by name (`preset`).
    Preset,
    /// One reached over the network at `url`.
    Remote,
    /// A program the device starts itself (`command`), as the person
    /// signed in there.
    Local,
}

/// Everything a request about a device's MCP servers says. Keys and
/// headers are never in it: an agent can't ask for a server that takes
/// them.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpRequestDetail {
    /// For an addition, the kind of server; none for a removal or a switch.
    pub kind: Option<McpServerKind>,
    pub name: Option<String>,
    pub preset: Option<String>,
    pub url: Option<String>,
    pub auth_kind: Option<String>,
    /// The program a local server is, and every argument, as asked.
    pub command: Option<String>,
    pub args: Vec<String>,
    /// `command` and `args` on one line, an argument quoted where it holds
    /// a space or a quote: what the person reads before saying yes.
    pub command_line: Option<String>,
    pub account_label: Option<String>,
    /// For a removal or a switch: the server it names.
    pub server: Option<String>,
    pub enabled: Option<bool>,
    pub reason: Option<String>,
    /// The chat the agent asked in.
    pub chat_id: Option<String>,
    pub chat_title: Option<String>,
}

impl From<&zc::McpRequestDetail> for McpRequestDetail {
    fn from(d: &zc::McpRequestDetail) -> Self {
        Self {
            kind: d.kind.map(|kind| match kind {
                zc::McpServerKind::Preset => McpServerKind::Preset,
                zc::McpServerKind::Remote => McpServerKind::Remote,
                zc::McpServerKind::Local => McpServerKind::Local,
            }),
            name: d.name.clone(),
            preset: d.preset.clone(),
            url: d.url.clone(),
            auth_kind: d.auth_kind.clone(),
            command: d.command.clone(),
            args: d.args.clone(),
            command_line: d.command_line.clone(),
            account_label: d.account_label.clone(),
            server: d.server.clone(),
            enabled: d.enabled,
            reason: d.reason.clone(),
            chat_id: d.chat_id.clone(),
            chat_title: d.chat_title.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct NeedsYouItem {
    pub id: String,
    pub kind: NeedsYouKind,
    pub title: String,
    pub note: Option<String>,
    pub chat_id: Option<String>,
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    pub main: bool,
    pub indicator: Option<ChatIndicator>,
    pub at_ms: i64,
    pub urgent: bool,
    pub request: Option<RequestView>,
}

impl From<&zc::NeedsYouItem> for NeedsYouItem {
    fn from(i: &zc::NeedsYouItem) -> Self {
        Self {
            id: i.id.clone(),
            kind: match i.kind {
                zc::NeedsYouKind::IntegrationRequest => NeedsYouKind::IntegrationRequest,
                zc::NeedsYouKind::AgentRequest => NeedsYouKind::AgentRequest,
                zc::NeedsYouKind::McpRequest => NeedsYouKind::McpRequest,
                zc::NeedsYouKind::Asks => NeedsYouKind::Asks,
                zc::NeedsYouKind::Failed => NeedsYouKind::Failed,
                zc::NeedsYouKind::Done => NeedsYouKind::Done,
            },
            title: i.title.clone(),
            note: i.note.clone(),
            chat_id: i.chat_id.clone(),
            agent_id: i.agent_id.clone(),
            agent_name: i.agent_name.clone(),
            main: i.main,
            indicator: i.indicator.map(Into::into),
            at_ms: i.at_ms,
            urgent: i.urgent,
            request: i.request.as_ref().map(|r| RequestView {
                id: r.id.clone(),
                device_id: r.device_id.clone(),
                device_name: r.device_name.clone(),
                change: r.change.map(|change| match change {
                    zc::AgentChangeKind::Create => AgentChangeKind::Create,
                    zc::AgentChangeKind::Update => AgentChangeKind::Update,
                    zc::AgentChangeKind::Archive => AgentChangeKind::Archive,
                    zc::AgentChangeKind::AllowIntegration => AgentChangeKind::AllowIntegration,
                    zc::AgentChangeKind::AllowMcpServer => AgentChangeKind::AllowMcpServer,
                    zc::AgentChangeKind::Delete => AgentChangeKind::Delete,
                }),
                target_agent_id: r.target_agent_id.clone(),
                app: r.app.clone(),
                app_name: r.app_name.clone(),
                tool: r.tool.clone(),
                lines: r
                    .lines
                    .iter()
                    .map(|line| RequestLine {
                        field: line.field.clone(),
                        value: line.value.clone(),
                        before: line.before.clone(),
                    })
                    .collect(),
                mcp_change: r.mcp_change.map(|change| match change {
                    zc::McpChangeKind::Add => McpChangeKind::Add,
                    zc::McpChangeKind::Remove => McpChangeKind::Remove,
                    zc::McpChangeKind::Enable => McpChangeKind::Enable,
                    zc::McpChangeKind::Disable => McpChangeKind::Disable,
                }),
                server_id: r.server_id.clone(),
                mcp_detail: r.mcp_detail.as_ref().map(Into::into),
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct NeedsYou {
    pub items: Vec<NeedsYouItem>,
    pub urgent_count: u32,
}

impl From<&zc::NeedsYou> for NeedsYou {
    fn from(n: &zc::NeedsYou) -> Self {
        Self {
            items: n.items.iter().map(Into::into).collect(),
            urgent_count: n.urgent_count,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DeviceKind {
    Computer,
    Server,
    Sandbox,
    Cloud,
    Phone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DevicePlacement {
    Preferred,
    Normal,
    Rare,
    Manual,
}

impl From<zc::DevicePlacement> for DevicePlacement {
    fn from(placement: zc::DevicePlacement) -> Self {
        match placement {
            zc::DevicePlacement::Preferred => DevicePlacement::Preferred,
            zc::DevicePlacement::Normal => DevicePlacement::Normal,
            zc::DevicePlacement::Rare => DevicePlacement::Rare,
            zc::DevicePlacement::Manual => DevicePlacement::Manual,
        }
    }
}

impl From<DevicePlacement> for zc::DevicePlacement {
    fn from(placement: DevicePlacement) -> Self {
        match placement {
            DevicePlacement::Preferred => zc::DevicePlacement::Preferred,
            DevicePlacement::Normal => zc::DevicePlacement::Normal,
            DevicePlacement::Rare => zc::DevicePlacement::Rare,
            DevicePlacement::Manual => zc::DevicePlacement::Manual,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DeviceNode {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub kind: DeviceKind,
    pub online: bool,
    pub last_seen_ms: Option<i64>,
    pub is_self: bool,
    pub version: Option<String>,
    pub placement: DevicePlacement,
    pub can_place: bool,
    pub parent_device_id: Option<String>,
    pub agent_ids: Vec<String>,
}

impl From<&zc::DeviceNode> for DeviceNode {
    fn from(d: &zc::DeviceNode) -> Self {
        Self {
            id: d.id.clone(),
            name: d.name.clone(),
            platform: d.platform.clone(),
            kind: match d.kind {
                zc::DeviceKind::Computer => DeviceKind::Computer,
                zc::DeviceKind::Server => DeviceKind::Server,
                zc::DeviceKind::Sandbox => DeviceKind::Sandbox,
                zc::DeviceKind::Cloud => DeviceKind::Cloud,
                zc::DeviceKind::Phone => DeviceKind::Phone,
            },
            online: d.online,
            last_seen_ms: d.last_seen_ms,
            is_self: d.is_self,
            version: d.version.clone(),
            placement: d.placement.into(),
            can_place: d.can_place,
            parent_device_id: d.parent_device_id.clone(),
            agent_ids: d.agent_ids.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ComputerNode {
    pub device: DeviceNode,
    pub sandboxes: Vec<DeviceNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DeviceTree {
    pub computers: Vec<ComputerNode>,
    pub cloud: Vec<DeviceNode>,
    pub phones: Vec<DeviceNode>,
    pub stray_sandboxes: Vec<DeviceNode>,
    pub all_manual: bool,
}

impl From<&zc::DeviceTree> for DeviceTree {
    fn from(t: &zc::DeviceTree) -> Self {
        let nodes = |nodes: &[zc::DeviceNode]| nodes.iter().map(DeviceNode::from).collect();
        Self {
            computers: t
                .computers
                .iter()
                .map(|c| ComputerNode {
                    device: (&c.device).into(),
                    sandboxes: nodes(&c.sandboxes),
                })
                .collect(),
            cloud: nodes(&t.cloud),
            phones: nodes(&t.phones),
            stray_sandboxes: nodes(&t.stray_sandboxes),
            all_manual: t.all_manual,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RequestStatus {
    Pending,
    Approved,
    Declined,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RequestOutcome {
    pub status: RequestStatus,
    pub error: Option<String>,
}

impl From<zc::RequestOutcome> for RequestOutcome {
    fn from(o: zc::RequestOutcome) -> Self {
        Self {
            status: match o.status {
                zc::RequestStatus::Pending => RequestStatus::Pending,
                zc::RequestStatus::Approved => RequestStatus::Approved,
                zc::RequestStatus::Declined => RequestStatus::Declined,
                zc::RequestStatus::Failed => RequestStatus::Failed,
            },
            error: o.error,
        }
    }
}

/// A native screen may inspect the card, but cannot supply the bytes that
/// authorize an answer. Retain the same object until explicit confirmation.
#[derive(uniffi::Object)]
pub struct RequestReview(zc::workspace::RequestReview);

#[uniffi::export]
impl RequestReview {
    pub fn can_approve(&self) -> bool {
        self.0.can_approve()
    }

    pub fn item(&self) -> NeedsYouItem {
        self.0.item().into()
    }
}

#[uniffi::export]
impl CoreClient {
    pub async fn review_request(
        &self,
        kind: String,
        device_id: String,
        request_id: String,
    ) -> CoreResult<Arc<RequestReview>> {
        let client = self.client.clone();
        let review = on_runtime(async move { client.review_request(&kind, &device_id, &request_id).await }).await?;
        Ok(Arc::new(RequestReview(review)))
    }

    pub async fn confirm_request(&self, review: Arc<RequestReview>, approve: bool) -> CoreResult<RequestOutcome> {
        let client = self.client.clone();
        Ok(on_runtime(async move { client.confirm_request(&review.0, approve).await }).await?.into())
    }

    /// The persistent agents and their groups. Changes with the workspace:
    /// read again on `WorkspaceChanged`.
    pub fn agents(&self) -> AgentsView {
        (&self.client.workspace().agents).into()
    }

    pub fn agent(&self, agent_id: String) -> Option<AgentView> {
        self.client.workspace().agents.agent(&agent_id).map(Into::into)
    }

    /// What waits on the person across all agents, most pressing first.
    pub fn needs_you(&self) -> NeedsYou {
        (&self.client.workspace().needs_you).into()
    }

    /// The devices as a tree: computers with their sandboxes, then Cloud.
    pub fn device_tree(&self) -> DeviceTree {
        (&self.client.workspace().device_tree).into()
    }

    pub fn message_agent(&self, agent_id: String, request: SendRequest) -> CoreResult<SendOutcome> {
        Ok(self.client.message_agent(&agent_id, request.into())?.into())
    }

    pub fn set_device_placement(&self, device_id: String, placement: DevicePlacement) -> CoreResult<()> {
        Ok(self.client.set_device_placement(&device_id, placement.into())?)
    }

    pub fn dismiss_needs(&self, chat_id: String) -> CoreResult<()> {
        Ok(self.client.dismiss_needs(&chat_id)?)
    }

    /// Follows what the person's computers hold for them to answer as it
    /// changes, into `needs_you` and `WorkspaceChanged`. On while a screen
    /// shows it, off when that closes; in the background nothing is
    /// followed either way.
    pub fn set_requests_live(&self, live: bool) {
        self.client.set_requests_live(live);
    }

    /// Asks the person's devices that are on what they hold for the person
    /// to answer; `needs_you` lists it once heard. The one read behind
    /// `set_requests_live`.
    pub async fn refresh_requests(&self) -> CoreResult<()> {
        let client = self.client.clone();
        on_runtime(async move { client.refresh_requests().await }).await
    }

    pub async fn answer_agent_request(
        &self,
        device_id: String,
        request_id: String,
        approve: bool,
    ) -> CoreResult<RequestOutcome> {
        let client = self.client.clone();
        Ok(
            on_runtime(async move { client.answer_agent_request(&device_id, &request_id, approve).await })
                .await?
                .into(),
        )
    }

    pub async fn answer_integration_request(
        &self,
        device_id: String,
        request_id: String,
        approve: bool,
    ) -> CoreResult<RequestOutcome> {
        let client = self.client.clone();
        Ok(
            on_runtime(async move { client.answer_integration_request(&device_id, &request_id, approve).await })
                .await?
                .into(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review_demo() -> CoreClient {
        let mut config = zc::ClientConfig::new("https://edge.invalid", std::env::temp_dir().join("wavex-review-demo"));
        config.device_id = "review-test".into();
        let client = zc::Client::new(
            config,
            zc::Credentials::Demo(Default::default()),
            Arc::new(zc::events::NullListener),
        ).unwrap();
        CoreClient { client, teams: Default::default() }
    }

    #[test]
    fn only_the_same_client_can_confirm_the_displayed_card_once() {
        let client = review_demo();
        let other = review_demo();
        zc::runtime::shared().block_on(async {
            let review = client.review_request("agent".into(), "dev-mac".into(), "req-ledger".into()).await.unwrap();
            assert_eq!(review.item().id, "agent-request:dev-mac:req-ledger");
            assert!(other.confirm_request(review.clone(), true).await.is_err());
            assert_eq!(client.confirm_request(review.clone(), false).await.unwrap().status, RequestStatus::Declined);
            assert!(client.confirm_request(review, true).await.is_err());
            assert!(client.review_request("agent".into(), "dev-mac".into(), "req-ledger".into()).await.is_err());
        });
        client.client.shutdown();
        other.client.shutdown();
    }

    #[test]
    fn command_and_auth_cross_the_bridge_but_shutdown_invalidates_the_review() {
        let client = review_demo();
        zc::runtime::shared().block_on(async {
            let review = client.review_request("mcp".into(), "dev-mac".into(), "req-sentry".into()).await.unwrap();
            let detail = review.item().request.unwrap().mcp_detail.unwrap();
            assert_eq!(detail.command_line.as_deref(), Some("npx -y @sentry/mcp-server@latest --host=sentry.io"));
            assert_eq!(detail.auth_kind.as_deref(), Some("None"));
            client.client.shutdown();
            assert!(client.confirm_request(review, true).await.is_err());
        });
    }

    #[test]
    fn a_tree_crosses_with_each_sandbox_under_its_computer() {
        let node = |id: &str, kind: zc::DeviceKind, parent: Option<&str>| zc::DeviceNode {
            id: id.into(),
            name: id.into(),
            platform: "linux".into(),
            kind,
            online: true,
            last_seen_ms: Some(7),
            is_self: false,
            version: None,
            placement: zc::DevicePlacement::Manual,
            can_place: kind == zc::DeviceKind::Computer,
            parent_device_id: parent.map(str::to_owned),
            agent_ids: vec!["ada".into()],
        };
        let tree = zc::DeviceTree {
            computers: vec![zc::ComputerNode {
                device: node("desk", zc::DeviceKind::Computer, None),
                sandboxes: vec![node("sbx-1", zc::DeviceKind::Sandbox, Some("desk"))],
            }],
            cloud: vec![node("cloud-1", zc::DeviceKind::Cloud, None)],
            phones: Vec::new(),
            stray_sandboxes: Vec::new(),
            all_manual: true,
        };
        let crossed = DeviceTree::from(&tree);
        assert!(crossed.all_manual);
        let desk = &crossed.computers[0];
        assert_eq!((desk.device.kind, desk.device.placement), (DeviceKind::Computer, DevicePlacement::Manual));
        assert_eq!(desk.sandboxes[0].parent_device_id.as_deref(), Some("desk"));
        assert_eq!(desk.sandboxes[0].kind, DeviceKind::Sandbox);
        assert_eq!(crossed.cloud[0].agent_ids, ["ada"]);
        for placement in [DevicePlacement::Preferred, DevicePlacement::Normal, DevicePlacement::Rare, DevicePlacement::Manual] {
            assert_eq!(DevicePlacement::from(zc::DevicePlacement::from(placement)), placement);
        }
    }

    #[test]
    fn nothing_to_show_crosses_as_nothing() {
        let agents = AgentsView::from(&zc::AgentsView::default());
        assert!(agents.agents.is_empty() && agents.archived.is_empty() && agents.groups.is_empty());
        assert_eq!(agents.chief_id, None);
        let needs = NeedsYou::from(&zc::NeedsYou::default());
        assert!(needs.items.is_empty() && needs.urgent_count == 0);
        let tree = DeviceTree::from(&zc::DeviceTree::default());
        assert!(tree.computers.is_empty() && tree.cloud.is_empty() && !tree.all_manual);
    }
}
