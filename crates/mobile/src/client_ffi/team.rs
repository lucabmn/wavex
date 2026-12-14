//! A team the person is a member of, beside their own account: its agents
//! as this member may know them, and the member's own chats with them.
//!
//! None of it is in `workspace()`, `agents()` or `needs_you()`: a team's
//! rows are read from the team and shown as the team's. Managing a team's
//! agents is not here, and neither are voice calls with them
//! (`TeamAgentView::can_call`).

use std::sync::{Arc, Mutex};

use wavex_client as zc;

use super::CoreClient;
use super::agents::AgentStatus;
use super::types::ChatIndicator;

/// What a member may do with one of a team's agents. Each holds the ones
/// before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TeamRight {
    /// Know it is there: shown, with no way to write to it.
    See,
    /// Talk to it, in a chat of their own.
    Use,
    /// Change it and say who else may use it. That is done on a computer;
    /// here it reads as `Use` does, and `integrations` is the team's word.
    Manage,
}

impl From<zc::TeamRight> for TeamRight {
    fn from(right: zc::TeamRight) -> Self {
        match right {
            zc::TeamRight::See => TeamRight::See,
            zc::TeamRight::Use => TeamRight::Use,
            zc::TeamRight::Manage => TeamRight::Manage,
        }
    }
}

/// Whether the team still lets this member in.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TeamAccess {
    Member,
    /// They left, were removed, or are signed in elsewhere; `reason` is the
    /// team's sentence for it. The team then holds no agents and no chats.
    ClosedOut { reason: String },
}

impl From<&zc::TeamAccess> for TeamAccess {
    fn from(access: &zc::TeamAccess) -> Self {
        match access {
            zc::TeamAccess::Member => TeamAccess::Member,
            zc::TeamAccess::ClosedOut { reason } => TeamAccess::ClosedOut { reason: reason.clone() },
        }
    }
}

/// Why a team's chat is read and not written into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TeamChatReadOnly {
    /// The agent started it from the member's own chat.
    StartedByAgent,
    /// Its agent was put away: the chat stays to read.
    AgentArchived,
    /// Its agent's home is no device of the team's any more: nothing would
    /// answer what is written.
    AgentHomeless,
    /// The member may not use its agent (any more). Their own chat stays
    /// in the list to archive or delete; it is never opened, and opening
    /// its session is refused (`CoreError::ReadOnly`).
    NoRight,
}

impl From<zc::TeamChatReadOnly> for TeamChatReadOnly {
    fn from(why: zc::TeamChatReadOnly) -> Self {
        match why {
            zc::TeamChatReadOnly::StartedByAgent => TeamChatReadOnly::StartedByAgent,
            zc::TeamChatReadOnly::AgentArchived => TeamChatReadOnly::AgentArchived,
            zc::TeamChatReadOnly::AgentHomeless => TeamChatReadOnly::AgentHomeless,
            zc::TeamChatReadOnly::NoRight => TeamChatReadOnly::NoRight,
        }
    }
}

/// Whether the machine an agent runs on is reachable, as far as this
/// device is told. Not heard from is not the same as away: where this
/// device can't say (it isn't listening to the team just now), an agent's
/// `reach` is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TeamReach {
    /// Heard from just now.
    Reachable,
    /// The team is listened to and the machine wasn't heard from: shown as
    /// not reachable.
    Unreachable,
}

fn reach(reach: zc::TeamReach) -> Option<TeamReach> {
    match reach {
        zc::TeamReach::Unknown => None,
        zc::TeamReach::Reachable => Some(TeamReach::Reachable),
        zc::TeamReach::Unreachable => Some(TeamReach::Unreachable),
    }
}

/// One chat of the member's with a team's agent, or one the agent started
/// from it. Opened like any chat, by its id.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TeamChatView {
    pub id: String,
    /// The member's own chat this one belongs to: its own id for that chat,
    /// the chat it was started from for the others.
    pub thread_id: String,
    pub parent_chat_id: Option<String>,
    /// Read and marked as read, with no composer: started by the agent
    /// from the member's chat (then with no rename or archive either), or
    /// one whose agent takes no message any more. `read_only_reason` says
    /// which.
    pub read_only: bool,
    pub title: String,
    pub has_title: bool,
    pub preview: Option<String>,
    pub archived: bool,
    pub unseen: bool,
    pub indicator: ChatIndicator,
    pub last_activity_ms: i64,
    pub created_at_ms: i64,
    pub time_label: String,
    /// What the team calls the member on this chat, once it said so.
    pub member_name: Option<String>,
    /// Why nothing is written into it, where `read_only` says so.
    #[uniffi(default = None)]
    pub read_only_reason: Option<TeamChatReadOnly>,
}

impl From<&zc::TeamChatView> for TeamChatView {
    fn from(chat: &zc::TeamChatView) -> Self {
        Self {
            id: chat.id.clone(),
            thread_id: chat.thread_id.clone(),
            parent_chat_id: chat.parent_chat_id.clone(),
            read_only: chat.read_only,
            title: chat.title.clone(),
            has_title: chat.has_title,
            preview: chat.preview.clone(),
            archived: chat.archived,
            unseen: chat.unseen,
            indicator: chat.indicator.into(),
            last_activity_ms: chat.last_activity_ms,
            created_at_ms: chat.created_at_ms,
            time_label: chat.time_label.clone(),
            member_name: chat.member_name.clone(),
            read_only_reason: chat.read_only_reason.map(Into::into),
        }
    }
}

/// One of a team's agents, as this member may know it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TeamAgentView {
    pub id: String,
    pub name: String,
    pub emoji: Option<String>,
    pub image: Option<String>,
    pub hue: String,
    pub role: Option<String>,
    pub group_name: Option<String>,
    /// How it is doing, by the member's own chats with it. `Offline` only
    /// where its machine is known to be away (`reach` is `Unreachable`): a
    /// machine merely not heard from yet never reads as offline.
    pub status: AgentStatus,
    pub right: TeamRight,
    /// Whether the member may start a chat with it and write to it: given
    /// to use, not put away (`archived`) and with a home (`home_missing`).
    pub can_chat: bool,
    /// Whether the member let it read their connected accounts.
    pub consented: bool,
    pub consented_at_ms: Option<i64>,
    /// The apps it may read of a member's connected accounts. The team
    /// tells everyone it shows the agent to.
    pub integrations: Vec<String>,
    /// Whether `integrations` is the team's word: it is for everyone the
    /// team shows the agent to.
    pub integrations_known: bool,
    /// Voice calls with a team's agent: never, so far.
    pub can_call: bool,
    /// The member's chats with it and what was started from them: each
    /// thread together, its own chat first, the newest thread first.
    pub chats: Vec<TeamChatView>,
    /// Whether the machine it runs on is reachable; none while this device
    /// can't say (not listening to the team just now).
    #[uniffi(default = None)]
    pub reach: Option<TeamReach>,
    /// Put away. Only who keeps it (`Manage`) still sees it; nobody starts
    /// a chat with it, and its chats are read and not written into.
    #[uniffi(default = false)]
    pub archived: bool,
    /// Its home is no device of the team's: no chat is started with it
    /// until who keeps it moves it.
    #[uniffi(default = false)]
    pub home_missing: bool,
    /// The apps the member's yes is for, of the ones it may read now.
    #[uniffi(default = [])]
    pub consented_apps: Vec<String>,
    /// The apps it may read that the member's yes isn't for: all of them
    /// until they said yes, and then what it was given since. Empty for an
    /// agent they may not use.
    #[uniffi(default = [])]
    pub unconsented_apps: Vec<String>,
}

fn status(status: zc::workspace::AgentStatus) -> AgentStatus {
    match status {
        zc::workspace::AgentStatus::NeedsYou => AgentStatus::NeedsYou,
        zc::workspace::AgentStatus::Failed => AgentStatus::Failed,
        zc::workspace::AgentStatus::Working => AgentStatus::Working,
        zc::workspace::AgentStatus::Done => AgentStatus::Done,
        zc::workspace::AgentStatus::Idle => AgentStatus::Idle,
        zc::workspace::AgentStatus::Asleep => AgentStatus::Asleep,
        zc::workspace::AgentStatus::Offline => AgentStatus::Offline,
    }
}

impl From<&zc::TeamAgentView> for TeamAgentView {
    fn from(agent: &zc::TeamAgentView) -> Self {
        Self {
            id: agent.id.clone(),
            name: agent.name.clone(),
            emoji: agent.emoji.clone(),
            image: agent.image.clone(),
            hue: agent.hue.clone(),
            role: agent.role.clone(),
            group_name: agent.group_name.clone(),
            status: status(agent.status),
            right: agent.right.into(),
            can_chat: agent.can_chat,
            consented: agent.consented,
            consented_at_ms: agent.consented_at_ms,
            integrations: agent.integrations.clone(),
            integrations_known: agent.integrations_known,
            can_call: agent.can_call,
            chats: agent.chats.iter().map(Into::into).collect(),
            reach: reach(agent.reach),
            archived: agent.archived,
            home_missing: agent.home_missing,
            consented_apps: agent.consented_apps.clone(),
            unconsented_apps: agent.unconsented_apps.clone(),
        }
    }
}

/// One team as its member sees it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TeamView {
    pub org_id: String,
    /// The organization's name, once it is known.
    pub name: Option<String>,
    pub revision: u64,
    pub member_id: String,
    pub access: TeamAccess,
    /// Whether the team was heard from since this start. Until then the
    /// view is what this device last kept of it.
    pub synced: bool,
    pub agents: Vec<TeamAgentView>,
}

impl From<&zc::TeamView> for TeamView {
    fn from(team: &zc::TeamView) -> Self {
        Self {
            org_id: team.org_id.clone(),
            name: team.name.clone(),
            revision: team.revision,
            member_id: team.member_id.clone(),
            access: (&team.access).into(),
            synced: team.synced,
            agents: team.agents.iter().map(Into::into).collect(),
        }
    }
}

/// What kind of write a member was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TeamRefusal {
    /// Not something a member writes at all.
    NotAMembersToWrite,
    /// A part of a chat that is the agent's or its host's to say.
    ChatField,
    /// A chat of another member's.
    NotOwnChat,
    /// No such chat of this member's.
    NoChat,
    /// The chat was deleted and stays so.
    DeletedChat,
    /// A chat of that id is already there.
    ChatExists,
    /// The chat names no agent of the team's, or one that is gone.
    NoAgent,
    /// The member may see the agent, not use it (or no longer either).
    NotGranted,
    /// The chat would run somewhere its agent doesn't.
    NotAgentsHost,
    /// The chat's id is not its row's.
    ChatId,
    /// A chat the agent started from the member's: only marked as read.
    StartedChat,
    /// The chat's id is one another chat already hangs on.
    MovedChat,
    /// Something only the machine that hosts the chat says.
    HostsOnly,
    /// The agent was put away: no chat is started with it, and nothing is
    /// written into the chats there are.
    AgentArchived,
    /// The agent's home is no device of the team's: no chat is started
    /// with it until who keeps it moves it.
    AgentHomeless,
    /// The chat's id was another member's once, and stays theirs.
    ChatIdTaken,
    /// Too much of the member's is still waiting for the team's agents to
    /// collect it.
    MemberQuota,
}

impl From<zc::TeamRefusal> for TeamRefusal {
    fn from(refusal: zc::TeamRefusal) -> Self {
        match refusal {
            zc::TeamRefusal::NotAMembersToWrite => TeamRefusal::NotAMembersToWrite,
            zc::TeamRefusal::ChatField => TeamRefusal::ChatField,
            zc::TeamRefusal::NotOwnChat => TeamRefusal::NotOwnChat,
            zc::TeamRefusal::NoChat => TeamRefusal::NoChat,
            zc::TeamRefusal::DeletedChat => TeamRefusal::DeletedChat,
            zc::TeamRefusal::ChatExists => TeamRefusal::ChatExists,
            zc::TeamRefusal::NoAgent => TeamRefusal::NoAgent,
            zc::TeamRefusal::NotGranted => TeamRefusal::NotGranted,
            zc::TeamRefusal::NotAgentsHost => TeamRefusal::NotAgentsHost,
            zc::TeamRefusal::ChatId => TeamRefusal::ChatId,
            zc::TeamRefusal::StartedChat => TeamRefusal::StartedChat,
            zc::TeamRefusal::MovedChat => TeamRefusal::MovedChat,
            zc::TeamRefusal::HostsOnly => TeamRefusal::HostsOnly,
            zc::TeamRefusal::AgentArchived => TeamRefusal::AgentArchived,
            zc::TeamRefusal::AgentHomeless => TeamRefusal::AgentHomeless,
            zc::TeamRefusal::ChatIdTaken => TeamRefusal::ChatIdTaken,
            zc::TeamRefusal::MemberQuota => TeamRefusal::MemberQuota,
        }
    }
}

/// Why something asked of a team wasn't done. After every one of these the
/// team reads as the team has it: nothing the person asked for stays shown
/// that wasn't done.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum TeamError {
    /// Not a team of the person signed in.
    #[error("no such team: {message}")]
    NoTeam { message: String },
    /// No such agent or chat among what the member reads of the team.
    #[error("not found: {message}")]
    NotFound { message: String },
    #[error("invalid argument: {message}")]
    InvalidArgument { message: String },
    /// Refused on this device, by the member's rules; nothing was sent.
    #[error("{message}")]
    Refused { what: TeamRefusal, message: String },
    /// Refused by the team, in its words; `what` where this build knows
    /// them.
    #[error("{message}")]
    Rejected { what: Option<TeamRefusal>, message: String },
    /// The team no longer lets this member in.
    #[error("{message}")]
    ClosedOut { message: String },
    /// The team gave no answer in time. The write was taken back; nothing
    /// is sent later in the person's name.
    #[error("the team gave no answer")]
    Unanswered,
    #[error("network: {message}")]
    Network { message: String },
    #[error("auth: {message}")]
    Auth { message: String },
    #[error("{message}")]
    Internal { message: String },
}

impl From<zc::TeamError> for TeamError {
    fn from(error: zc::TeamError) -> Self {
        use zc::TeamError as E;
        match error {
            E::NoTeam(message) => TeamError::NoTeam { message },
            E::NotFound(message) => TeamError::NotFound { message },
            E::InvalidArgument(message) => TeamError::InvalidArgument { message },
            E::Refused { what, reason } => TeamError::Refused { what: what.into(), message: reason },
            E::Rejected { what, reason } => TeamError::Rejected { what: what.map(Into::into), message: reason },
            E::ClosedOut { reason } => TeamError::ClosedOut { message: reason },
            E::Unanswered => TeamError::Unanswered,
            E::Network(message) => TeamError::Network { message },
            E::Auth(message) => TeamError::Auth { message },
            E::Internal(message) => TeamError::Internal { message },
        }
    }
}

pub type TeamResult<T> = Result<T, TeamError>;

/// Hears that a team reads differently: `team(org_id)` again.
#[uniffi::export(with_foreign)]
pub trait TeamListener: Send + Sync {
    fn on_team_changed(&self, org_id: String, revision: u64);
}

/// Who hears a team change, if anyone does.
#[derive(Clone, Default)]
pub(crate) struct TeamEars(Arc<Mutex<Option<Arc<dyn TeamListener>>>>);

impl TeamEars {
    fn set(&self, listener: Option<Arc<dyn TeamListener>>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = listener;
    }

    pub(crate) fn changed(&self, org_id: String, revision: u64) {
        // Told outside the lock: the listener may set another from inside.
        let listener = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(listener) = listener {
            listener.on_team_changed(org_id, revision);
        }
    }
}

async fn asked<T, F>(ask: F) -> TeamResult<T>
where
    F: std::future::Future<Output = Result<T, zc::TeamError>> + Send + 'static,
    T: Send + 'static,
{
    match zc::runtime::shared().spawn(ask).await {
        Ok(result) => result.map_err(Into::into),
        Err(err) => Err(TeamError::Internal {
            message: format!("task ended: {err}"),
        }),
    }
}

#[uniffi::export]
impl CoreClient {
    /// The teams of the person signed in, each beside their own account
    /// and never part of it. Today at most the one their login is for.
    pub fn teams(&self) -> Vec<TeamView> {
        self.client.teams().teams.iter().map(|team| (&**team).into()).collect()
    }

    pub fn team(&self, org_id: String) -> Option<TeamView> {
        self.client.team(&org_id).map(|team| (&*team).into())
    }

    /// Follows the teams as they change: `listener` hears each change,
    /// `None` ends it. One listener at a time.
    pub fn set_team_listener(&self, listener: Option<Arc<dyn TeamListener>>) {
        self.teams.set(listener);
    }

    /// Asks the teams again now: what was granted, and what the member
    /// let the agents read. For a screen that just opened.
    pub fn refresh_teams(&self) {
        self.client.refresh_teams();
    }

    /// Starts a chat of the member's own with one of the team's agents and
    /// returns its id, once the team took it. Only with `can_chat`.
    pub async fn start_team_chat(&self, org_id: String, agent_id: String, title: Option<String>) -> TeamResult<String> {
        let client = self.client.clone();
        asked(async move { client.start_team_chat(&org_id, &agent_id, title.as_deref()).await }).await
    }

    pub async fn rename_team_chat(&self, org_id: String, chat_id: String, title: String) -> TeamResult<()> {
        let client = self.client.clone();
        asked(async move { client.rename_team_chat(&org_id, &chat_id, &title).await }).await
    }

    pub async fn archive_team_chat(&self, org_id: String, chat_id: String, archived: bool) -> TeamResult<()> {
        let client = self.client.clone();
        asked(async move { client.archive_team_chat(&org_id, &chat_id, archived).await }).await
    }

    /// Deletes a chat of the member's own for good, also one whose agent
    /// they may no longer use.
    pub async fn delete_team_chat(&self, org_id: String, chat_id: String) -> TeamResult<()> {
        let client = self.client.clone();
        asked(async move { client.delete_team_chat(&org_id, &chat_id).await }).await
    }

    /// Marks a chat as read: the member's own, and the ones started from
    /// it. Opening its session does the same.
    pub fn mark_team_chat_seen(&self, org_id: String, chat_id: String) -> TeamResult<()> {
        Ok(self.client.mark_team_chat_seen(&org_id, &chat_id)?)
    }

    /// Lets the agent read the member's connected accounts, or takes that
    /// back. A yes is for the apps `integrations` lists now and no other;
    /// `consent_to_team_apps` says which apps the member was shown. Only
    /// for an agent given to use.
    pub async fn set_team_consent(&self, org_id: String, agent_id: String, consent: bool) -> TeamResult<()> {
        let client = self.client.clone();
        asked(async move { client.set_team_consent(&org_id, &agent_id, consent).await }).await
    }

    /// The member's yes to the agent reading `apps` of their connected
    /// accounts: the apps the screen showed when they said it. It is for
    /// those of them the agent may read and for no other, so an app the
    /// agent is given later stays in `unconsented_apps` until they say yes
    /// again; a yes said again only adds.
    pub async fn consent_to_team_apps(&self, org_id: String, agent_id: String, apps: Vec<String>) -> TeamResult<()> {
        let client = self.client.clone();
        asked(async move { client.consent_to_team_apps(&org_id, &agent_id, &apps).await }).await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use super::*;
    use crate::client_ffi::{ClientEvent, ClientListener, ListenerBridge};

    const ORG: &str = "org-harbor";
    const USABLE: &str = "team-marlow";
    const SEEN: &str = "team-pike";
    const OWN_CHAT: &str = "team-chat-notes";
    const STARTED_CHAT: &str = "team-chat-changes";
    const AWAY: &str = "team-sable";
    const SHELVED: &str = "team-finch";
    const SHELVED_CHAT: &str = "team-chat-handbook";

    #[derive(Default)]
    struct Heard {
        app: Mutex<Vec<ClientEvent>>,
        teams: Mutex<Vec<(String, u64)>>,
    }

    impl ClientListener for Heard {
        fn on_event(&self, event: ClientEvent) {
            self.app.lock().unwrap().push(event);
        }
    }

    impl TeamListener for Heard {
        fn on_team_changed(&self, org_id: String, revision: u64) {
            self.teams.lock().unwrap().push((org_id, revision));
        }
    }

    fn demo() -> (CoreClient, Arc<Heard>) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "wavex-team-demo-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut config = zc::ClientConfig::new("https://edge.invalid", &dir);
        config.device_id = "team-test".into();
        let heard = Arc::new(Heard::default());
        let teams = TeamEars::default();
        let client = zc::Client::new(
            config,
            zc::Credentials::Demo(Default::default()),
            Arc::new(ListenerBridge {
                app: heard.clone(),
                teams: teams.clone(),
            }),
        )
        .unwrap();
        (CoreClient { client, teams }, heard)
    }

    fn wait(what: &str, mut ready: impl FnMut() -> bool) {
        for _ in 0..500 {
            if ready() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("never happened: {what}");
    }

    fn ask<T: Send + 'static>(ask: impl std::future::Future<Output = T> + Send + 'static) -> T {
        zc::runtime::shared().block_on(ask)
    }

    #[test]
    fn a_chat_whose_agent_may_not_be_used_crosses_as_such() {
        use crate::client_ffi::CoreError;
        assert_eq!(TeamChatReadOnly::from(zc::TeamChatReadOnly::NoRight), TeamChatReadOnly::NoRight);
        let refused = CoreError::from(zc::ClientError::ReadOnly {
            why: zc::TeamChatReadOnly::NoRight,
            reason: zc::TeamChatReadOnly::NoRight.words().into(),
        });
        assert!(matches!(refused, CoreError::ReadOnly { why: TeamChatReadOnly::NoRight, .. }));
    }

    #[test]
    fn a_team_crosses_with_its_agents_and_the_members_chats() {
        let (core, _) = demo();
        let teams = core.teams();
        assert_eq!(teams.len(), 1);
        let team = core.team(ORG.into()).expect("the demo's team");
        assert_eq!(team, teams[0]);
        assert_eq!(team.name.as_deref(), Some("Harbor Studio"));
        assert_eq!(team.access, TeamAccess::Member);
        assert!(team.synced);

        let usable = team.agents.iter().find(|a| a.id == USABLE).expect("the agent to use");
        assert_eq!(usable.right, TeamRight::Use);
        assert!(usable.can_chat && usable.consented && usable.consented_at_ms.is_some());
        assert!(!usable.can_call, "no voice calls with a team's agent");
        assert!(usable.integrations_known, "the team tells everyone it shows the agent to");
        assert_eq!(usable.integrations, ["github", "linear", "notion"]);
        assert_eq!(usable.consented_apps, ["github", "linear"]);
        assert_eq!(usable.unconsented_apps, ["notion"], "given since the member said yes");
        assert_eq!(usable.reach, Some(TeamReach::Reachable));
        assert_eq!(reach(zc::TeamReach::Unknown), None, "not known is no reach at all");
        assert_ne!(usable.status, AgentStatus::Offline);
        assert!(!usable.archived && !usable.home_missing);
        let ids: Vec<&str> = usable.chats.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, [OWN_CHAT, STARTED_CHAT]);
        let (own, started) = (&usable.chats[0], &usable.chats[1]);
        assert!(!own.read_only && own.read_only_reason.is_none() && own.parent_chat_id.is_none());
        assert!(started.read_only);
        assert_eq!(started.read_only_reason, Some(TeamChatReadOnly::StartedByAgent));
        assert_eq!(started.parent_chat_id.as_deref(), Some(OWN_CHAT));
        assert_eq!(started.thread_id, OWN_CHAT);
        assert_eq!(own.member_name.as_deref(), Some("Robin Vale"));

        let seen = team.agents.iter().find(|a| a.id == SEEN).expect("the agent to see");
        assert_eq!(seen.right, TeamRight::See);
        assert!(!seen.can_chat && !seen.consented && seen.chats.is_empty());
        assert!(seen.consented_apps.is_empty() && seen.unconsented_apps.is_empty());

        // A machine that was not heard from, and an agent that was put away.
        let away = team.agents.iter().find(|a| a.id == AWAY).expect("the agent whose machine is away");
        assert_eq!(away.reach, Some(TeamReach::Unreachable));
        assert_eq!(away.status, AgentStatus::Offline);
        assert!(away.can_chat);
        let shelved = team.agents.iter().find(|a| a.id == SHELVED).expect("the agent that was put away");
        assert_eq!(shelved.right, TeamRight::Manage);
        assert!(shelved.archived && !shelved.can_chat && !shelved.consented);
        let kept: Vec<(&str, Option<TeamChatReadOnly>)> =
            shelved.chats.iter().map(|c| (c.id.as_str(), c.read_only_reason)).collect();
        assert_eq!(kept, [(SHELVED_CHAT, Some(TeamChatReadOnly::AgentArchived))]);
        assert!(shelved.chats[0].read_only);
        assert!(core.team("org-other".into()).is_none());
    }

    #[test]
    fn a_teams_agents_and_chats_are_not_the_persons_own() {
        let (core, _) = demo();
        assert!(core.agent(USABLE.into()).is_none());
        assert!(core.agents().agents.iter().all(|a| a.id != USABLE && a.id != SEEN));
        assert!(core.session_row(OWN_CHAT.into()).is_none());
        assert!(core.session_row(STARTED_CHAT.into()).is_none());
        assert!(core.search("Release notes for 3.0".into(), 20).iter().all(|hit| hit.session.id != OWN_CHAT));
    }

    #[test]
    fn a_team_change_reaches_its_own_listener_and_no_other() {
        let (core, heard) = demo();
        core.set_team_listener(Some(heard.clone()));
        let renamed = {
            let (client, org, chat) = (core.client.clone(), ORG.to_owned(), OWN_CHAT.to_owned());
            ask(async move { client.rename_team_chat(&org, &chat, "Notes, second pass").await })
        };
        assert_eq!(renamed, Ok(()));
        wait("the team's listener hears the change", || {
            heard.teams.lock().unwrap().iter().any(|(org, _)| org == ORG)
        });
        let team = core.team(ORG.into()).unwrap();
        let chat = team.agents.iter().flat_map(|a| &a.chats).find(|c| c.id == OWN_CHAT).unwrap();
        assert_eq!(chat.title, "Notes, second pass");
        let last = heard.teams.lock().unwrap().last().cloned().unwrap();
        assert!(last.1 <= team.revision);

        // Taken off, it hears no more.
        core.set_team_listener(None);
        let before = heard.teams.lock().unwrap().len();
        let (client, org, chat) = (core.client.clone(), ORG.to_owned(), OWN_CHAT.to_owned());
        assert_eq!(ask(async move { client.archive_team_chat(&org, &chat, true).await }), Ok(()));
        wait("the chat is put away", || {
            core.team(ORG.into()).unwrap().agents.iter().flat_map(|a| a.chats.clone()).any(|c| c.id == OWN_CHAT && c.archived)
        });
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(heard.teams.lock().unwrap().len(), before);
    }

    #[test]
    fn what_a_member_may_not_do_crosses_as_a_named_error() {
        let (core, _) = demo();
        let client = core.client.clone();
        let no_right = ask(async move { client.start_team_chat(ORG, SEEN, None).await }).map_err(TeamError::from);
        assert!(
            matches!(&no_right, Err(TeamError::Refused { what: TeamRefusal::NotGranted, .. })),
            "{no_right:?}"
        );
        let client = core.client.clone();
        let started = ask(async move { client.rename_team_chat(ORG, STARTED_CHAT, "Mine now").await }).map_err(TeamError::from);
        assert!(
            matches!(&started, Err(TeamError::Refused { what: TeamRefusal::StartedChat, .. })),
            "{started:?}"
        );
        let client = core.client.clone();
        let consent = ask(async move { client.set_team_consent(ORG, SEEN, true).await }).map_err(TeamError::from);
        assert!(
            matches!(&consent, Err(TeamError::Rejected { what: Some(TeamRefusal::NotGranted), .. })),
            "{consent:?}"
        );
        assert_eq!(
            core.mark_team_chat_seen("org-other".into(), OWN_CHAT.into()),
            Err(TeamError::NoTeam { message: "org-other".into() })
        );
        // Marking the started chat as read is the one write it takes.
        assert_eq!(core.mark_team_chat_seen(ORG.into(), STARTED_CHAT.into()), Ok(()));

        // An agent that was put away takes no new chat, by name.
        let client = core.client.clone();
        let shelved = ask(async move { client.start_team_chat(ORG, SHELVED, None).await }).map_err(TeamError::from);
        assert!(
            matches!(&shelved, Err(TeamError::Refused { what: TeamRefusal::AgentArchived, .. })),
            "{shelved:?}"
        );
    }

    #[test]
    fn a_yes_for_the_apps_that_were_shown_crosses_and_adds_to_what_was_said() {
        let (core, _) = demo();
        let agent = |core: &CoreClient| {
            core.team(ORG.into()).unwrap().agents.into_iter().find(|a| a.id == USABLE).unwrap()
        };
        assert_eq!(agent(&core).unconsented_apps, ["notion"]);
        let client = core.client.clone();
        let said = ask(async move { client.consent_to_team_apps(ORG, USABLE, &["notion".to_owned()]).await });
        assert_eq!(said, Ok(()));
        let now = agent(&core);
        assert_eq!(now.consented_apps, ["github", "linear", "notion"]);
        assert!(now.consented && now.unconsented_apps.is_empty());
    }

    #[test]
    fn a_chat_that_is_only_read_refuses_what_is_written_with_its_reason() {
        use crate::client_ffi::CoreError;

        let (core, _) = demo();
        for (chat, why) in [
            (STARTED_CHAT, zc::TeamChatReadOnly::StartedByAgent),
            (SHELVED_CHAT, zc::TeamChatReadOnly::AgentArchived),
        ] {
            let session = core.client.open_session(chat).unwrap();
            let refused = session.send(zc::SendRequest::text("And me?")).map(|_| ()).map_err(CoreError::from);
            assert!(
                matches!(&refused, Err(CoreError::ReadOnly { why: said, message }) if *said == why.into() && !message.is_empty()),
                "{refused:?}"
            );
            assert!(matches!(session.interrupt().map_err(CoreError::from), Err(CoreError::ReadOnly { .. })));
        }
    }

    #[test]
    fn every_team_error_crosses_with_its_words() {
        let cases = [
            (zc::TeamError::NoTeam("org-x".into()), TeamError::NoTeam { message: "org-x".into() }),
            (zc::TeamError::NotFound("chat-x".into()), TeamError::NotFound { message: "chat-x".into() }),
            (
                zc::TeamError::InvalidArgument("empty".into()),
                TeamError::InvalidArgument { message: "empty".into() },
            ),
            (
                zc::TeamError::Refused { what: zc::TeamRefusal::StartedChat, reason: "its host's".into() },
                TeamError::Refused { what: TeamRefusal::StartedChat, message: "its host's".into() },
            ),
            (
                zc::TeamError::Rejected { what: Some(zc::TeamRefusal::MovedChat), reason: "not moved".into() },
                TeamError::Rejected { what: Some(TeamRefusal::MovedChat), message: "not moved".into() },
            ),
            (
                zc::TeamError::Refused {
                    what: zc::TeamRefusal::AgentArchived,
                    reason: "this agent was put away: no chat is started with it".into(),
                },
                TeamError::Refused {
                    what: TeamRefusal::AgentArchived,
                    message: "this agent was put away: no chat is started with it".into(),
                },
            ),
            (
                zc::TeamError::Rejected {
                    what: Some(zc::TeamRefusal::AgentHomeless),
                    reason: "this agent's home is no device of the team's".into(),
                },
                TeamError::Rejected {
                    what: Some(TeamRefusal::AgentHomeless),
                    message: "this agent's home is no device of the team's".into(),
                },
            ),
            (
                zc::TeamError::Rejected {
                    what: Some(zc::TeamRefusal::ChatIdTaken),
                    reason: "a chat's id is its first member's for good".into(),
                },
                TeamError::Rejected {
                    what: Some(TeamRefusal::ChatIdTaken),
                    message: "a chat's id is its first member's for good".into(),
                },
            ),
            (
                zc::TeamError::Rejected { what: Some(zc::TeamRefusal::MemberQuota), reason: "member_quota_exceeded".into() },
                TeamError::Rejected { what: Some(TeamRefusal::MemberQuota), message: "member_quota_exceeded".into() },
            ),
            (
                zc::TeamError::Rejected { what: None, reason: "words of a later edge".into() },
                TeamError::Rejected { what: None, message: "words of a later edge".into() },
            ),
            (
                zc::TeamError::ClosedOut { reason: "You are no longer in this team.".into() },
                TeamError::ClosedOut { message: "You are no longer in this team.".into() },
            ),
            (zc::TeamError::Unanswered, TeamError::Unanswered),
            (zc::TeamError::Network("down".into()), TeamError::Network { message: "down".into() }),
            (zc::TeamError::Auth("expired".into()), TeamError::Auth { message: "expired".into() }),
            (zc::TeamError::Internal("doc".into()), TeamError::Internal { message: "doc".into() }),
        ];
        for (core, ffi) in cases {
            assert_eq!(TeamError::from(core), ffi);
        }
    }
}
