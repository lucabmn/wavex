mod agents;
mod view;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use wavex_doc::{RegistryDoc, WorkspaceState};
use wavex_proto::{CheckoutChangeRequestStatus, SidebarPreferences};

pub use crate::agents::RequestReview;
pub(crate) use agents::{DeviceRequests, HeldRequests, Roster, readable, review_item, takes_placement};
pub use agents::{
    AgentChangeKind, AgentGroupView, AgentMood, AgentSandbox, AgentStatus, AgentTask, AgentView,
    AgentsView, ComputerNode, DeviceKind, DeviceNode, DeviceTree, McpChangeKind, McpRequestDetail, McpServerKind, NeedsYou,
    NeedsYouItem, NeedsYouKind, RequestLine, RequestView,
};
pub(crate) use view::{DeriveContext, device_display_name, device_online};
pub use view::{
    DeviceView, FrontPage, PROJECT_COLOR_COUNT, ProjectRef, ProjectView, PullRequestGroups,
    SearchField, SearchHit, SectionView, SessionRow, WorkspaceSnapshot, project_color_index,
    relative_time_label,
};

use crate::{lock, read, write};

struct StateCache {
    generation: u64,
    state: Arc<WorkspaceState>,
    prefs: Option<SidebarPreferences>,
    roster: Arc<Roster>,
}

pub(crate) struct WorkspaceStore {
    doc: Arc<Mutex<RegistryDoc>>,
    presence: Mutex<HashMap<String, i64>>,
    change_requests: Mutex<Vec<CheckoutChangeRequestStatus>>,
    /// What each device last said it holds for the person to answer.
    requests: Mutex<HeldRequests>,
    /// The person's accounts in other services, as last heard.
    integrations: Mutex<crate::integrations::IntegrationsView>,
    cache: Mutex<Option<StateCache>>,
    snapshot: RwLock<Arc<WorkspaceSnapshot>>,
    recompute: Mutex<()>,
    revision: AtomicU64,
}

impl WorkspaceStore {
    pub(crate) fn new(doc: RegistryDoc) -> Self {
        Self {
            doc: Arc::new(Mutex::new(doc)),
            presence: Mutex::new(HashMap::new()),
            change_requests: Mutex::new(Vec::new()),
            requests: Mutex::new(HeldRequests::new()),
            integrations: Mutex::new(Default::default()),
            cache: Mutex::new(None),
            snapshot: RwLock::new(Arc::new(WorkspaceSnapshot::default())),
            recompute: Mutex::new(()),
            revision: AtomicU64::new(0),
        }
    }

    #[allow(dead_code)]
    pub(crate) fn doc(&self) -> &Arc<Mutex<RegistryDoc>> {
        &self.doc
    }

    pub(crate) fn mutate<R>(&self, f: impl FnOnce(&mut RegistryDoc) -> R) -> R {
        f(&mut lock(&self.doc))
    }

    pub(crate) fn state(&self) -> (Arc<WorkspaceState>, Option<SidebarPreferences>) {
        let (state, prefs, _) = self.read();
        (state, prefs)
    }

    /// The agents and groups the registry holds, read with the state they
    /// belong to.
    pub(crate) fn roster(&self) -> Arc<Roster> {
        self.read().2
    }

    fn read(&self) -> (Arc<WorkspaceState>, Option<SidebarPreferences>, Arc<Roster>) {
        let doc = lock(&self.doc);
        let generation = doc.generation();
        let mut cache = lock(&self.cache);
        if let Some(cached) = cache.as_ref()
            && cached.generation == generation
        {
            return (cached.state.clone(), cached.prefs.clone(), cached.roster.clone());
        }
        let state = Arc::new(doc.read_all().unwrap_or_else(|err| {
            tracing::warn!(error = %err, "registry read failed");
            WorkspaceState {
                devices: vec![],
                spaces: vec![],
                chats: vec![],
                sessions: vec![],
            }
        }));
        let prefs = doc.sidebar_preferences();
        let roster = Arc::new(Roster {
            agents: doc.read_agents(),
            groups: doc.read_agent_groups(),
            device_parents: doc.device_parents(),
        });
        *cache = Some(StateCache {
            generation,
            state: state.clone(),
            prefs: prefs.clone(),
            roster: roster.clone(),
        });
        (state, prefs, roster)
    }

    /// The computer that keeps a chat's Box, where the chat is in one: its
    /// device's parent, or before that is known the one its project is on.
    /// It starts a Box that is stopped.
    pub(crate) fn box_keeper(&self, chat: &wavex_proto::Chat) -> Option<String> {
        if !wavex_proto::is_sandbox_device(&chat.device_id) {
            return None;
        }
        let (state, _, roster) = self.read();
        let project = || state.spaces.iter().find(|s| Some(&s.id) == chat.space_id.as_ref()).map(|s| &s.device_id);
        let keeper = roster.device_parents.get(&chat.device_id).or_else(project)?;
        (!wavex_proto::is_sandbox_device(keeper)).then(|| keeper.clone())
    }

    pub(crate) fn chat(&self, chat_id: &str) -> Option<wavex_proto::Chat> {
        self.state()
            .0
            .chats
            .iter()
            .find(|c| c.id == chat_id)
            .cloned()
    }

    pub(crate) fn set_presence(&self, device_id: &str, at_ms: i64) {
        lock(&self.presence).insert(device_id.to_owned(), at_ms);
    }

    #[allow(dead_code)]
    pub(crate) fn replace_presence(&self, presence: HashMap<String, i64>) {
        *lock(&self.presence) = presence;
    }

    pub(crate) fn presence(&self) -> HashMap<String, i64> {
        lock(&self.presence).clone()
    }

    pub(crate) fn put_change_request(&self, status: CheckoutChangeRequestStatus) {
        let mut all = lock(&self.change_requests);
        all.retain(|s| {
            !(s.device_id == status.device_id
                && s.cwd == status.cwd
                && s.branch == status.branch
                && s.checkout_id == status.checkout_id)
        });
        all.push(status);
    }

    /// Keeps what `device_id` said it holds. `None` is a kind it couldn't
    /// be asked about, which stays as it last said.
    pub(crate) fn put_requests(
        &self,
        device_id: &str,
        agent: Option<Vec<wavex_proto::AgentRequest>>,
        integration: Option<Vec<wavex_proto::IntegrationRequest>>,
    ) {
        let mut all = lock(&self.requests);
        let held = all.entry(device_id.to_owned()).or_default();
        if let Some(agent) = agent {
            held.agent = agent;
        }
        if let Some(integration) = integration {
            held.integration = integration;
        }
    }

    /// Keeps what `device_id` said of the changes to its MCP servers that
    /// wait for the person; `None` keeps what it last said.
    pub(crate) fn put_mcp_requests(&self, device_id: &str, mcp: Option<Vec<wavex_proto::McpRequestView>>) {
        if let Some(mcp) = mcp {
            lock(&self.requests).entry(device_id.to_owned()).or_default().mcp = mcp;
        }
    }

    pub(crate) fn answered_mcp_request(&self, device_id: &str, request: wavex_proto::McpRequestView) {
        let mut all = lock(&self.requests);
        let held = &mut all.entry(device_id.to_owned()).or_default().mcp;
        held.retain(|known| known.id != request.id);
        held.push(request);
    }

    pub(crate) fn integrations(&self) -> crate::integrations::IntegrationsView {
        lock(&self.integrations).clone()
    }

    pub(crate) fn update_integrations<R>(&self, f: impl FnOnce(&mut crate::integrations::IntegrationsView) -> R) -> R {
        f(&mut lock(&self.integrations))
    }

    /// Forgets what devices that aren't kept said; whether any was.
    pub(crate) fn retain_requests(&self, keep: impl Fn(&str) -> bool) -> bool {
        let mut all = lock(&self.requests);
        let before = all.len();
        all.retain(|device, _| keep(device));
        all.len() != before
    }

    /// A request as its device says it stands now that it was answered.
    pub(crate) fn answered_agent_request(&self, device_id: &str, request: wavex_proto::AgentRequest) {
        let mut all = lock(&self.requests);
        let held = &mut all.entry(device_id.to_owned()).or_default().agent;
        held.retain(|known| known.id != request.id);
        held.push(request);
    }

    pub(crate) fn answered_integration_request(
        &self,
        device_id: &str,
        request: wavex_proto::IntegrationRequest,
    ) {
        let mut all = lock(&self.requests);
        let held = &mut all.entry(device_id.to_owned()).or_default().integration;
        held.retain(|known| known.id != request.id);
        held.push(request);
    }

    pub(crate) fn snapshot(&self) -> Arc<WorkspaceSnapshot> {
        read(&self.snapshot).clone()
    }

    pub(crate) fn recompute(
        &self,
        self_device_id: &str,
        send_states: &HashMap<String, crate::SendState>,
        synced: bool,
    ) -> Option<u64> {
        let _serial = lock(&self.recompute);
        let (state, prefs, roster) = self.read();
        let presence = self.presence();
        let change_requests = lock(&self.change_requests).clone();
        let previous = self.snapshot();
        let now = chrono::Utc::now();
        let mut next = view::derive(
            &state,
            prefs.as_ref(),
            &DeriveContext {
                self_device_id,
                now,
                presence: &presence,
                change_requests: &change_requests,
                send_states,
                synced,
                previous: Some(&previous),
            },
        );
        let requests = lock(&self.requests).clone();
        (next.agents, next.needs_you, next.device_tree) = agents::derive(
            &state,
            &roster,
            &requests,
            &agents::AgentsContext {
                self_device_id,
                now_ms: now.timestamp_millis(),
                presence: &presence,
                rows: &next.sessions,
            },
        );
        next.integrations = self.integrations();
        if previous.revision > 0
            && next.content_hash() == previous.content_hash()
            && next.agents == previous.agents
            && next.needs_you == previous.needs_you
            && next.device_tree == previous.device_tree
            && next.integrations == previous.integrations
        {
            return None;
        }
        let revision = self.revision.fetch_add(1, Ordering::AcqRel) + 1;
        next.revision = revision;
        *write(&self.snapshot) = Arc::new(next);
        Some(revision)
    }
}
