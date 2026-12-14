//! A team beside the person's own account.
//!
//! The person's own registry is theirs: this phone writes it as an owner.
//! A team's registry belongs to the team, and the person reads it as one of
//! its members: the agents they were granted and their own chats with them
//! (`wavex_sync::GuestRegistry` over `RegistryDoc::guest`). The two are
//! never one doc and never one list. Each team is kept in a store of its
//! own, shown in views of its own ([`TeamsView`]), and written through
//! paths of its own, which wait for the team's word and name its refusal
//! ([`TeamError`]).
//!
//! A chat with a team's agent is opened like any other
//! (`Client::open_session`) and its messages go through its chat room, by
//! the team's route (`/team/{org}/chat2/…`). Nothing else of a team's is
//! reached from here: its devices, its grants and its agents' settings are
//! the admin's to change, elsewhere.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use chrono::Utc;
use futures::future::BoxFuture;
use tokio::sync::Notify;
use wavex_doc::{DocError, GuestRefusal, RegistryDoc, RegistryRow};
use wavex_proto::{Chat, ChatIndicator, GrantLevel, team};
use wavex_sync::registry::guest::{team_consents_path, team_http_error, team_registry_path};
use wavex_sync::{
    GuestAccess, GuestRegistry, GuestWriteError, RegistryEvent, RegistryTransport, RegistryTuning,
    SyncError, UrlProvider,
};

use crate::client::{Client, ClientInner};
use crate::live::{Bearer, LiveBackend, urls};
use crate::workspace::{AgentMood, AgentStatus, AgentView, WorkspaceSnapshot, WorkspaceStore};
use crate::{lock, now_ms, read, write};

/// How long a write waits for the team's word before it is taken back.
const WRITE_PATIENCE: Duration = Duration::from_secs(12);
/// How often a team that granted this member nothing is asked again. The
/// app coming forward, or [`Client::refresh_teams`], asks sooner.
const EMPTY_TEAM_RECHECK: Duration = Duration::from_secs(300);
/// How long after a team refused this member it is asked once more: the
/// edge answers `left_team` for 60 s after a member's place in the team
/// changed, whether they left or only became something else in it.
const REFUSED_RECHECK: Duration = Duration::from_secs(65);
/// How long until a team's registry that couldn't be joined is tried again,
/// doubling up to the longest.
const JOIN_RETRY_BASE: Duration = Duration::from_secs(2);
const JOIN_RETRY_MAX: Duration = Duration::from_secs(60);
const SAVE_DEBOUNCE: Duration = Duration::from_secs(1);
const CONSENTS_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_PARENTS: usize = 16;
/// The most apps one yes names, and how long an app's id may be
/// (`namedApps` in `edge/src/registry-consents.ts`).
const MAX_CONSENT_APPS: usize = 64;
const MAX_APP_ID: usize = 128;

/// What a member may do with one of a team's agents. Each holds the ones
/// before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TeamRight {
    /// Know it is there.
    See,
    /// Talk to it, in a chat of their own.
    Use,
    /// Change it and say who else may use it (done elsewhere, not here).
    Manage,
}

impl From<GrantLevel> for TeamRight {
    fn from(level: GrantLevel) -> Self {
        match level {
            GrantLevel::See => TeamRight::See,
            GrantLevel::Use => TeamRight::Use,
            GrantLevel::Manage => TeamRight::Manage,
        }
    }
}

/// Whether the team still lets this member in.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TeamAccess {
    #[default]
    Member,
    /// They left, were removed, or are signed in elsewhere: the team's
    /// words for it. The view holds no agents and no chats while it stands.
    ClosedOut { reason: String },
}

/// Why a team's chat is read and not written into. The names are the
/// engine's (`wavex_proto::team_state::TeamChatReadOnly`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TeamChatReadOnly {
    /// The agent started it from the member's own chat.
    StartedByAgent,
    /// Its agent was put away: the chat stays to read.
    AgentArchived,
    /// The team's device the chat runs on is gone: nothing would answer
    /// what is written. Its agent may live on another device since and
    /// take new chats there.
    AgentHomeless,
    /// The member may not use its agent (any more): kept or seen without
    /// being given it to use, or the right was taken back. Their own chat
    /// stays in the list, to put away or delete; the team gives none of it
    /// to read, so no session is opened on it. Said before every other
    /// reason, as the engine does.
    NoRight,
}

impl TeamChatReadOnly {
    /// Why, in words.
    pub fn words(self) -> &'static str {
        match self {
            TeamChatReadOnly::StartedByAgent => "a chat the agent started is read, not written to",
            TeamChatReadOnly::AgentArchived => "this chat's agent was put away: the chat is read, not written to",
            TeamChatReadOnly::AgentHomeless => HOMELESS_CHAT,
            TeamChatReadOnly::NoRight => NO_RIGHT_CHAT,
        }
    }

    /// The reason the edge's code for a refused write names
    /// (`edge/src/member-access.ts`).
    pub fn of_edge_code(code: &str) -> Option<Self> {
        match code {
            "read_only_chat" => Some(TeamChatReadOnly::StartedByAgent),
            "agent_archived" => Some(TeamChatReadOnly::AgentArchived),
            "no_right" => Some(TeamChatReadOnly::NoRight),
            _ => None,
        }
    }
}

/// Why a chat of the member's own whose agent they may not use is not
/// opened.
const NO_RIGHT_CHAT: &str = "you may not use this chat's agent: the chat can be put away or deleted, not opened";

/// The edge's words for an agent no chat is started with because its home
/// is gone (`HOMELESS_AGENT_REFUSAL` in `edge/src/registry-member.ts`).
const HOMELESS_AGENT: &str = "this agent's home is no device of the team's";
/// The engine's words for a chat whose device is gone
/// (`HOMELESS_AGENTS_CHAT` in `crates/engine/src/rpc/team.rs`).
const HOMELESS_CHAT: &str =
    "The team's device this chat runs on isn't available anymore: nothing would answer, so nothing is written to it";
/// The edge's words for a chat id that was another member's once
/// (`USED_CHAT_REFUSAL`).
const USED_CHAT_ID: &str = "a chat's id is its first member's for good";

/// Whether the machine an agent runs on is reachable, as far as this
/// device is told. Not heard from is not the same as away: the team says
/// which of its machines are there only while this device listens to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TeamReach {
    /// This device isn't listening to the team just now (not yet, or
    /// offline itself), so it can't say.
    #[default]
    Unknown,
    /// Heard from just now, by the same measure a person's own devices
    /// count as reachable.
    Reachable,
    /// The team is listened to and the machine wasn't heard from.
    Unreachable,
}

/// One chat of the member's with a team's agent, or one the agent started
/// from it.
#[derive(Debug, Clone, PartialEq)]
pub struct TeamChatView {
    pub id: String,
    /// The member's own chat this one belongs to: its own id for that chat,
    /// the chat it was started from (however far up) for the others.
    pub thread_id: String,
    pub parent_chat_id: Option<String>,
    /// Nothing is written into it from here: started by the agent from the
    /// member's chat (theirs to read and to mark as read, and not renamed
    /// or put away), or one whose agent takes no message any more
    /// ([`Self::read_only_reason`] says which).
    pub read_only: bool,
    /// Why nothing is written into it, where [`Self::read_only`] says so.
    pub read_only_reason: Option<TeamChatReadOnly>,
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
}

/// One of a team's agents, as this member may know it.
#[derive(Debug, Clone, PartialEq)]
pub struct TeamAgentView {
    pub id: String,
    pub name: String,
    pub emoji: Option<String>,
    pub image: Option<String>,
    pub hue: String,
    pub role: Option<String>,
    pub group_name: Option<String>,
    /// How it is doing, by the member's own chats with it, and
    /// [`AgentStatus::Offline`] only where its machine is known to be away
    /// ([`TeamReach::Unreachable`]): a machine merely not heard from yet
    /// never reads as offline.
    pub status: AgentStatus,
    /// Whether the machine it runs on is reachable.
    pub reach: TeamReach,
    pub right: TeamRight,
    /// Whether the member may start a chat with it and write to it: `right`
    /// is at least [`TeamRight::Use`], and the agent is neither put away
    /// ([`Self::archived`]) nor without a home ([`Self::home_missing`]).
    pub can_chat: bool,
    /// Put away. Only who keeps it ([`TeamRight::Manage`]) still sees it;
    /// nobody starts a chat with it, and the chats there are with it are
    /// read and not written into ([`TeamChatReadOnly::AgentArchived`]).
    pub archived: bool,
    /// Its home is no device of the team's (removed, or never one):
    /// nothing would answer a chat with it, so none is started until who
    /// keeps it moves it ([`TeamChatReadOnly::AgentHomeless`]).
    pub home_missing: bool,
    /// Whether the member let it read their connected accounts.
    pub consented: bool,
    pub consented_at_ms: Option<i64>,
    /// The apps it may read of a member's connected accounts: the team
    /// tells everyone it shows the agent to.
    pub integrations: Vec<String>,
    /// Whether `integrations` is the team's word: it is for everyone the
    /// team shows the agent to.
    pub integrations_known: bool,
    /// The apps the member's yes is for, of the ones the agent may read
    /// now. A yes is for the apps it was given for and no other.
    pub consented_apps: Vec<String>,
    /// The apps the agent may read that the member's yes isn't for: all of
    /// them until they said yes, and then what the agent was given since.
    /// Empty for an agent they may not use.
    pub unconsented_apps: Vec<String>,
    /// Voice calls with a team's agent: never, so far.
    pub can_call: bool,
    /// The member's chats with it and what was started from them, each
    /// thread together with its own chat first, the newest thread first.
    /// Empty where the member was not given the agent to use.
    pub chats: Vec<TeamChatView>,
}

/// One team as its member sees it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TeamView {
    pub org_id: String,
    /// The organization's name, once the edge said it.
    pub name: Option<String>,
    pub revision: u64,
    pub member_id: String,
    pub access: TeamAccess,
    /// Whether the team's registry was heard from since this start. Until
    /// then the view is what this device last kept of it.
    pub synced: bool,
    pub agents: Vec<TeamAgentView>,
}

impl TeamView {
    pub fn agent(&self, agent_id: &str) -> Option<&TeamAgentView> {
        self.agents.iter().find(|agent| agent.id == agent_id)
    }

    pub fn chat(&self, chat_id: &str) -> Option<&TeamChatView> {
        self.agents.iter().flat_map(|agent| &agent.chats).find(|chat| chat.id == chat_id)
    }

    /// The agent a chat is with.
    pub fn agent_of_chat(&self, chat_id: &str) -> Option<&TeamAgentView> {
        self.agents.iter().find(|agent| agent.chats.iter().any(|chat| chat.id == chat_id))
    }
}

/// The teams of the person signed in. Today that is at most the one their
/// login is for: the edge lets a member into the team they are signed in
/// to and no other.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TeamsView {
    pub teams: Vec<Arc<TeamView>>,
}

impl TeamsView {
    pub fn team(&self, org_id: &str) -> Option<&Arc<TeamView>> {
        self.teams.iter().find(|team| team.org_id == org_id)
    }
}

/// What kind of write a member was refused. The names are the member rules'
/// own (`GuestRefusal` here, `memberOpRefusal` at the edge).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamRefusal {
    /// Not a row a member writes at all.
    NotAMembersToWrite,
    /// A field of a chat that is the agent's or its host's to say.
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
    /// The member may see the agent, not use it (or neither).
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
    /// The chat's id was another member's once, and stays theirs for good.
    ChatIdTaken,
    /// Too much of the member's is still waiting for the team's agents to
    /// collect it.
    MemberQuota,
}

impl From<&GuestRefusal> for TeamRefusal {
    fn from(refusal: &GuestRefusal) -> Self {
        match refusal {
            GuestRefusal::Kind(_) => TeamRefusal::NotAMembersToWrite,
            GuestRefusal::ChatField(_) => TeamRefusal::ChatField,
            GuestRefusal::NotOwnChat => TeamRefusal::NotOwnChat,
            GuestRefusal::NoChat => TeamRefusal::NoChat,
            GuestRefusal::DeletedChat => TeamRefusal::DeletedChat,
            GuestRefusal::ChatExists => TeamRefusal::ChatExists,
            GuestRefusal::NoAgent => TeamRefusal::NoAgent,
            GuestRefusal::NotGranted => TeamRefusal::NotGranted,
            GuestRefusal::NotAgentsHost => TeamRefusal::NotAgentsHost,
            GuestRefusal::ChatId => TeamRefusal::ChatId,
            GuestRefusal::StartedChat => TeamRefusal::StartedChat,
        }
    }
}

impl TeamRefusal {
    /// The kind of an edge's refusal, by its words (`memberOpRefusal`,
    /// `hostedOpRefusal` in `edge/src/registry-member.ts`). A refusal in
    /// words this build doesn't know has none, and is still a refusal.
    pub fn of_edge_words(reason: &str) -> Option<Self> {
        let exact = match reason {
            "another member's chat" => TeamRefusal::NotOwnChat,
            "no chat of this member's to delete" => TeamRefusal::NoChat,
            "a member cannot revive a deleted chat" => TeamRefusal::DeletedChat,
            "a team chat is with one of the team's agents" => TeamRefusal::NoAgent,
            "this member was not given that agent to use" => TeamRefusal::NotGranted,
            "a team chat runs where its agent does" => TeamRefusal::NotAgentsHost,
            "a chat's id is its row's" => TeamRefusal::ChatId,
            "a chat started inside another is its host's" => TeamRefusal::StartedChat,
            "a member starts no chat inside another" => TeamRefusal::StartedChat,
            "a chat is not moved into a member's thread" => TeamRefusal::MovedChat,
            "a chat is its member's own: the room says whose" => TeamRefusal::ChatField,
            HOMELESS_AGENT | HOMELESS_CHAT => TeamRefusal::AgentHomeless,
            USED_CHAT_ID => TeamRefusal::ChatIdTaken,
            "a chat in a member's thread is started by its parent's host"
            | "a chat started in a member's thread runs where its parent does"
            | "a member's chat is its host's to report on" => TeamRefusal::HostsOnly,
            _ => {
                return if reason.starts_with("a member does not set a chat's ")
                    || reason.starts_with("invalid chat field: ")
                    || reason.starts_with("a chat keeps its ")
                {
                    Some(TeamRefusal::ChatField)
                } else if reason.starts_with("kind ") && reason.ends_with(" is not writable by a member")
                    || reason.starts_with("only an admin")
                    || reason.starts_with("a team's device writes its own row")
                {
                    Some(TeamRefusal::NotAMembersToWrite)
                } else {
                    None
                };
            }
        };
        Some(exact)
    }

    /// The kind of a refusal the edge names by a code, on the routes that
    /// answer `{"error": code, "message": words}`: a chat's room
    /// (`edge/src/member-access.ts`), the consents
    /// (`edge/src/integrations/routes.ts`) and what a member uploads
    /// (`edge/src/attachment-blobs.ts`). `left_team` has none: it is no
    /// refusal of a write, the team closed the member out
    /// ([`TeamError::ClosedOut`]).
    pub fn of_edge_code(code: &str) -> Option<Self> {
        match code {
            "read_only_chat" => Some(TeamRefusal::StartedChat),
            "agent_archived" => Some(TeamRefusal::AgentArchived),
            "member_quota_exceeded" => Some(TeamRefusal::MemberQuota),
            "no_right" => Some(TeamRefusal::NotGranted),
            _ => None,
        }
    }
}

impl From<TeamChatReadOnly> for TeamRefusal {
    fn from(why: TeamChatReadOnly) -> Self {
        match why {
            TeamChatReadOnly::StartedByAgent => TeamRefusal::StartedChat,
            TeamChatReadOnly::AgentArchived => TeamRefusal::AgentArchived,
            TeamChatReadOnly::AgentHomeless => TeamRefusal::AgentHomeless,
            TeamChatReadOnly::NoRight => TeamRefusal::NotGranted,
        }
    }
}

/// Why something asked of a team wasn't done. After every one of these the
/// views show what the team has: a write that wasn't made was never more
/// than queued here.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TeamError {
    /// Not a team of the person signed in.
    #[error("no such team: {0}")]
    NoTeam(String),
    /// No such agent or chat among what the member reads of the team.
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    /// This device's own copy of the member's rules refused it; nothing
    /// was sent.
    #[error("{reason}")]
    Refused { what: TeamRefusal, reason: String },
    /// The edge refused it, in its words. `what` where they are words this
    /// build knows.
    #[error("{reason}")]
    Rejected { what: Option<TeamRefusal>, reason: String },
    /// The team no longer lets this member in.
    #[error("{reason}")]
    ClosedOut { reason: String },
    /// The team gave no answer in time (offline, or the edge is away). The
    /// write was taken back; nothing is sent later in the member's name.
    #[error("the team gave no answer")]
    Unanswered,
    #[error("network: {0}")]
    Network(String),
    #[error("auth: {0}")]
    Auth(String),
    #[error("{0}")]
    Internal(String),
}

impl From<GuestWriteError> for TeamError {
    fn from(error: GuestWriteError) -> Self {
        match error {
            GuestWriteError::Refused(refusal) => {
                TeamError::Refused { what: (&refusal).into(), reason: refusal.to_string() }
            }
            GuestWriteError::Rejected(op) => {
                TeamError::Rejected { what: TeamRefusal::of_edge_words(&op.error), reason: op.error }
            }
            GuestWriteError::Closed(reason) => TeamError::ClosedOut { reason },
            GuestWriteError::Unanswered => TeamError::Unanswered,
            GuestWriteError::Doc(reason) => TeamError::Internal(reason),
        }
    }
}

type TeamResult<T> = std::result::Result<T, TeamError>;

/// One yes as the edge says it: `{agentId, at, apps}` (`MemberConsent` in
/// `edge/src/registry-consents.ts`).
fn consent_of(said: &serde_json::Value) -> Consent {
    Consent {
        at: said["at"].as_i64().unwrap_or(0),
        apps: said["apps"]
            .as_array()
            .map(|apps| apps.iter().filter_map(|app| app.as_str().map(str::to_owned)).collect()),
    }
}

fn doc_id(org_id: &str) -> String {
    format!("team-registry.{org_id}")
}

/// The team's routes as this login reaches them.
struct TeamRoutes {
    bearer: Bearer,
    edge: String,
    org_id: String,
    device_id: String,
}

impl TeamRoutes {
    fn http(&self, leaf: &str) -> String {
        format!(
            "{}{}?device={}",
            self.edge.trim_end_matches('/'),
            team_registry_path(&self.org_id, leaf),
            urls::encode(&self.device_id)
        )
    }
}

impl UrlProvider for TeamRoutes {
    fn url(&self) -> BoxFuture<'static, std::result::Result<String, SyncError>> {
        let bearer = self.bearer.clone();
        let base = format!("{}{}", urls::ws_base(&self.edge), team_registry_path(&self.org_id, "ws"));
        let device = urls::encode(&self.device_id);
        Box::pin(async move {
            let token = bearer.get().await?;
            Ok(format!("{base}?token={}&device={device}", urls::encode(&token)))
        })
    }
}

fn http_err(err: reqwest::Error) -> SyncError {
    SyncError::WebSocket(err.to_string())
}

impl RegistryTransport for TeamRoutes {
    fn fetch(&self, _since: u64) -> BoxFuture<'static, std::result::Result<String, SyncError>> {
        let bearer = self.bearer.clone();
        // A member is sent all of it every time: no cursor to say.
        let url = self.http("rows");
        Box::pin(async move {
            let token = bearer.get().await?;
            let response = crate::auth::http().get(url).bearer_auth(token).send().await.map_err(http_err)?;
            let status = response.status().as_u16();
            let body = response.text().await.map_err(http_err)?;
            if !(200..300).contains(&status) {
                return Err(team_http_error("registry pull", status, &body));
            }
            Ok(body)
        })
    }

    fn push(&self, body: String) -> BoxFuture<'static, std::result::Result<String, SyncError>> {
        let bearer = self.bearer.clone();
        let url = self.http("push");
        Box::pin(async move {
            let token = bearer.get().await?;
            let response = crate::auth::http()
                .post(url)
                .bearer_auth(token)
                .header("content-type", "application/json")
                .body(body)
                .send()
                .await
                .map_err(http_err)?;
            let status = response.status().as_u16();
            let body = response.text().await.map_err(http_err)?;
            if !(200..300).contains(&status) {
                return Err(team_http_error("registry push", status, &body));
            }
            Ok(body)
        })
    }
}

/// What an agent's row holds that only who keeps the agent reads
/// (`KEPT_FIELDS` in `edge/src/registry-member.ts`). The apps it may read
/// (`allowedIntegrations`) are told to everyone who sees it.
const KEPT_AGENT_FIELDS: [&str; 3] = ["instructions", "config", "allowedServers"];
/// All a member is sent of a chat's row (`MEMBER_SEEN_CHAT_FIELDS`).
const SEEN_CHAT_FIELDS: [&str; 18] = [
    "id",
    "title",
    "archived",
    "createdAt",
    "agentId",
    "deviceId",
    "parentChatId",
    "childKind",
    "memberId",
    "memberName",
    "roomGen",
    "lastMessageAt",
    "lastMessagePreview",
    "lastSeenAt",
    "sleepUntil",
    "sleptAt",
    "sleepWokeAt",
    "taskNeeds",
];
/// All a member is sent of what a chat is doing
/// (`MEMBER_SEEN_SESSION_FIELDS`).
const SEEN_SESSION_FIELDS: [&str; 10] = [
    "chatId",
    "deviceId",
    "status",
    "updatedAt",
    "startedAt",
    "lastTurnOutcome",
    "lastCompletedTurn",
    "runningSubagents",
    "blockedOnWait",
    "waiting",
];

/// `row` as the team's room sends it to a member (`memberRow` at the
/// edge): an agent without how it is told to work and which servers it may
/// reach unless the member keeps it (`keeps`), and of a chat and of what it
/// is doing only what a list shows. Where the chat runs, how it is
/// configured and what its machine has going stay with the machine.
pub(crate) fn as_a_member_reads(mut row: RegistryRow, keeps: bool) -> RegistryRow {
    let kept = |key: &str| match row.kind.as_str() {
        "agents" => keeps || !KEPT_AGENT_FIELDS.contains(&key),
        "chats" => SEEN_CHAT_FIELDS.contains(&key),
        "sessions" => SEEN_SESSION_FIELDS.contains(&key),
        _ => true,
    };
    let fields: Vec<String> = row.fields.keys().filter(|key| !kept(key)).cloned().collect();
    for key in fields {
        row.fields.remove(&key);
        row.clocks.remove(&key);
    }
    row
}

/// The demo's team: a room of its own in this process, which takes a
/// member's write as the edge would have and says whose a new chat is.
#[derive(Default)]
pub(crate) struct DemoRoom {
    rows: HashMap<(String, String), RegistryRow>,
    seq: u64,
    clock: u32,
    member: String,
    member_name: Option<String>,
}

impl DemoRoom {
    pub(crate) fn seeded(rows: Vec<RegistryRow>, member: &str, member_name: &str) -> Self {
        Self {
            seq: 1,
            clock: 0,
            rows: rows.into_iter().map(|row| ((row.kind.clone(), row.id.clone()), row)).collect(),
            member: member.to_owned(),
            member_name: Some(member_name.to_owned()),
        }
    }

    /// The room's own clock for a write it takes, so that the later write
    /// wins whoever made it.
    fn stamp(&mut self, op: &mut wavex_doc::RowOp, device: &str) {
        self.clock += 1;
        op.hlc = wavex_doc::encode_hlc(now_ms(), self.clock, device);
        op.clocks = None;
    }

    /// What the team's machine `device` says: applied to the room, and
    /// sent on to the member as the edge would send it.
    fn host(
        &mut self,
        guest: &mut RegistryDoc,
        device: &str,
        write: impl FnOnce(&mut RegistryDoc) -> std::result::Result<(), DocError>,
    ) -> std::result::Result<(), DocError> {
        let mut host = RegistryDoc::new(device);
        host.apply_state(self.seq, true, 0, self.rows.values().cloned().collect());
        write(&mut host)?;
        self.seq += 1;
        let (grants, member) = (host.read_agent_grants(), self.member.clone());
        let keeps = |row: &RegistryRow| {
            row.kind == "agents" && team::may_manage(team::effective_level(&grants, &row.id, &member))
        };
        let mut touched = Vec::new();
        for batch in host.take_pushable() {
            for mut op in batch.ops {
                self.stamp(&mut op, device);
                let key = (op.kind.clone(), op.id.clone());
                let (next, changed) = wavex_doc::apply_op(self.rows.get(&key), &op);
                if let Some(mut next) = next.filter(|_| changed) {
                    next.seq = self.seq;
                    let keeps = keeps(&next);
                    let next = as_a_member_reads(next, keeps);
                    self.rows.insert(key, next.clone());
                    touched.retain(|row: &RegistryRow| !(row.kind == next.kind && row.id == next.id));
                    touched.push(next);
                }
            }
        }
        let _ = guest.apply_rows(self.seq, touched);
        Ok(())
    }

    /// Takes what `doc` has queued: every write is one a member may make
    /// (the doc refused the others), so all of it is applied and acked.
    fn take(&mut self, doc: &mut RegistryDoc, member: &str) {
        for batch in doc.take_pushable() {
            self.seq += 1;
            let mut touched = Vec::new();
            for op in &batch.ops {
                let key = (op.kind.clone(), op.id.clone());
                let mut op = op.clone();
                self.stamp(&mut op, doc.device_id());
                let before = self.rows.get(&key);
                if before.is_none() && op.kind == "chats" {
                    let set = op.set.get_or_insert_with(BTreeMap::new);
                    set.insert("memberId".into(), serde_json::json!(member));
                    if let Some(name) = &self.member_name {
                        set.insert("memberName".into(), serde_json::json!(name));
                    }
                }
                let (next, changed) = wavex_doc::apply_op(before, &op);
                if let Some(mut next) = next.filter(|_| changed) {
                    next.seq = self.seq;
                    self.rows.insert(key, next.clone());
                    touched.push(next);
                }
            }
            let _ = doc.apply_rows(self.seq, touched);
            doc.ack_batch(&batch.batch, self.seq);
        }
    }
}

/// The member's yes to one agent reading their connected accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Consent {
    /// When they said it, or last added to it.
    pub(crate) at: i64,
    /// The apps it is for. `None` from an edge that doesn't say: there a
    /// yes was for all the agent may read.
    pub(crate) apps: Option<Vec<String>>,
}

/// The apps of `may` a yes is for, and the ones it isn't: all of them
/// open until the member said yes, and then what the agent was given
/// since.
fn consented_apps(may: Vec<String>, consent: Option<&Consent>) -> (Vec<String>, Vec<String>) {
    match consent {
        None => (Vec::new(), may),
        Some(Consent { apps: None, .. }) => (may, Vec::new()),
        Some(Consent { apps: Some(apps), .. }) => may.into_iter().partition(|app| apps.contains(app)),
    }
}

enum Backing {
    Live {
        registry: Mutex<Option<Arc<GuestRegistry>>>,
        /// Why the team's first answer was a refusal, before any sync ran.
        refused: Mutex<Option<String>>,
        asked: AtomicBool,
        recheck: Notify,
        save: Notify,
    },
    Demo(Mutex<DemoRoom>),
}

/// One team's state on this device.
pub(crate) struct TeamState {
    pub(crate) org_id: String,
    member: String,
    pub(crate) store: WorkspaceStore,
    backing: Backing,
    /// The agents the member lets read their connected accounts, each with
    /// when they said so and for which apps. `None` until the edge was
    /// asked.
    consents: Mutex<Option<BTreeMap<String, Consent>>>,
    name: Mutex<Option<String>>,
    view: RwLock<Arc<TeamView>>,
    revision: AtomicU64,
    /// The chats the view last showed: what a session may be opened on.
    shown: RwLock<HashSet<String>>,
    /// What the member may use and which apps each of those may read, as
    /// last derived: a change asks the edge for the consents again, which
    /// lapse with the right and are for the apps an agent had when given.
    usable: Mutex<Vec<(String, Vec<String>)>>,
    /// One derivation of the view at a time.
    deriving: Mutex<()>,
}

impl TeamState {
    fn new(org_id: &str, member: &str, doc: RegistryDoc, backing: Backing) -> Arc<Self> {
        Arc::new(Self {
            org_id: org_id.to_owned(),
            member: member.to_owned(),
            store: WorkspaceStore::new(doc),
            backing,
            consents: Mutex::new(None),
            name: Mutex::new(None),
            view: RwLock::new(Arc::new(TeamView {
                org_id: org_id.to_owned(),
                member_id: member.to_owned(),
                ..TeamView::default()
            })),
            revision: AtomicU64::new(0),
            shown: RwLock::new(HashSet::new()),
            usable: Mutex::new(Vec::new()),
            deriving: Mutex::new(()),
        })
    }

    /// The demo's team: `rows` as its room holds them, already consented
    /// to for `consents`.
    pub(crate) fn demo(
        org_id: &str,
        name: &str,
        member: &str,
        member_name: &str,
        device_id: &str,
        rows: Vec<RegistryRow>,
        consents: BTreeMap<String, Consent>,
    ) -> Arc<Self> {
        let mut doc = RegistryDoc::guest(device_id, member);
        doc.apply_state(1, true, 0, rows.clone());
        let room = DemoRoom::seeded(rows, member, member_name);
        let team = Self::new(org_id, member, doc, Backing::Demo(Mutex::new(room)));
        *lock(&team.consents) = Some(consents);
        *lock(&team.name) = Some(name.to_owned());
        team
    }

    pub(crate) fn view(&self) -> Arc<TeamView> {
        read(&self.view).clone()
    }

    /// In the demo: what the team's machine says of a chat it hosts, into
    /// the team's room and never into the person's own registry.
    pub(crate) fn demo_host_write(
        &self,
        device: &str,
        write: impl FnOnce(&mut RegistryDoc) -> std::result::Result<(), DocError>,
    ) -> std::result::Result<(), DocError> {
        match &self.backing {
            Backing::Demo(room) => self.store.mutate(|doc| lock(room).host(doc, device, write)),
            Backing::Live { .. } => Ok(()),
        }
    }

    /// Whether the view shows this chat: the only chats of a team's a
    /// session is opened on.
    pub(crate) fn shows(&self, chat_id: &str) -> bool {
        read(&self.shown).contains(chat_id)
    }

    fn registry(&self) -> Option<Arc<GuestRegistry>> {
        match &self.backing {
            Backing::Live { registry, .. } => lock(registry).clone(),
            Backing::Demo(_) => None,
        }
    }

    fn access(&self) -> TeamAccess {
        let refused = match &self.backing {
            Backing::Live { registry, refused, .. } => match lock(registry).as_ref() {
                Some(registry) => match registry.access() {
                    GuestAccess::Member => None,
                    GuestAccess::Refused(reason) => Some(reason),
                },
                None => lock(refused).clone(),
            },
            Backing::Demo(_) => None,
        };
        match refused {
            Some(reason) => TeamAccess::ClosedOut { reason },
            None => TeamAccess::Member,
        }
    }

    fn synced(&self) -> bool {
        match &self.backing {
            Backing::Live { registry, asked, .. } => match lock(registry).as_ref() {
                Some(registry) => registry.client().stats().synced || asked.load(Ordering::Acquire),
                None => asked.load(Ordering::Acquire),
            },
            Backing::Demo(_) => true,
        }
    }

    /// Whether this device listens to the team now: joined, with what the
    /// team said of its machines when it let this device in. Only then is
    /// a machine that wasn't heard from one that is away.
    fn listening(&self) -> bool {
        match &self.backing {
            Backing::Live { registry, .. } => {
                lock(registry).as_ref().is_some_and(|registry| registry.client().stats().connected)
            }
            Backing::Demo(_) => true,
        }
    }

    /// How long until the first of the machines heard from stops counting
    /// as reachable, if it isn't heard from again.
    fn next_lapse(&self) -> Option<Duration> {
        let now = now_ms();
        let left = self
            .store
            .presence()
            .values()
            .map(|at| at + crate::connectivity::PRESENCE_FRESH_MS - now)
            .filter(|left| *left > 0)
            .min()?;
        Some(Duration::from_millis(left as u64 + 50))
    }

    /// Asks the team again now: its registry, and what the member consented
    /// to.
    pub(crate) fn kick(&self) {
        if let Backing::Live { registry, recheck, .. } = &self.backing {
            recheck.notify_one();
            if let Some(registry) = lock(registry).as_ref() {
                if registry.client().stats().connected {
                    registry.client().probe();
                } else {
                    registry.client().redial();
                }
            }
        }
    }

    /// A member's write that waits for the team's word on it.
    async fn write<T: Send + 'static>(
        self: &Arc<Self>,
        kind: &'static str,
        id: String,
        write: impl FnOnce(&mut RegistryDoc) -> std::result::Result<T, DocError> + Send + 'static,
    ) -> TeamResult<T> {
        match &self.backing {
            Backing::Demo(room) => {
                let result = self.store.mutate(|doc| {
                    let result = write(doc).map_err(GuestWriteError::from)?;
                    lock(room).take(doc, &self.member);
                    Ok::<T, GuestWriteError>(result)
                })?;
                Ok(result)
            }
            Backing::Live { refused, .. } => {
                let Some(registry) = self.registry() else {
                    return Err(match lock(refused).clone() {
                        Some(reason) => TeamError::ClosedOut { reason },
                        None => TeamError::Unanswered,
                    });
                };
                crate::runtime::shared()
                    .spawn(async move { registry.write(kind, &id, WRITE_PATIENCE, write).await })
                    .await
                    .map_err(|err| TeamError::Internal(err.to_string()))?
                    .map_err(TeamError::from)
            }
        }
    }

    /// A member's write nobody waits on.
    fn write_queued<T>(
        &self,
        write: impl FnOnce(&mut RegistryDoc) -> std::result::Result<T, DocError>,
    ) -> TeamResult<T> {
        match &self.backing {
            Backing::Demo(room) => self
                .store
                .mutate(|doc| {
                    let result = write(doc).map_err(GuestWriteError::from)?;
                    lock(room).take(doc, &self.member);
                    Ok::<T, GuestWriteError>(result)
                })
                .map_err(TeamError::from),
            Backing::Live { .. } => match self.registry() {
                Some(registry) => registry.write_queued(write).map_err(TeamError::from),
                None => self.store.mutate(|doc| write(doc)).map_err(|err| GuestWriteError::from(err).into()),
            },
        }
    }

    fn mark_dirty(&self) {
        if let Backing::Live { save, .. } = &self.backing {
            save.notify_one();
        }
    }
}

/// The teams of the person signed in, each in a store of its own.
#[derive(Default)]
pub(crate) struct Teams {
    teams: RwLock<Vec<Arc<TeamState>>>,
}

impl Teams {
    pub(crate) fn add(&self, team: Arc<TeamState>) {
        write(&self.teams).push(team);
    }

    pub(crate) fn all(&self) -> Vec<Arc<TeamState>> {
        read(&self.teams).clone()
    }

    pub(crate) fn get(&self, org_id: &str) -> Option<Arc<TeamState>> {
        read(&self.teams).iter().find(|team| team.org_id == org_id).cloned()
    }

    /// The team whose view shows this chat.
    pub(crate) fn of_chat(&self, chat_id: &str) -> Option<Arc<TeamState>> {
        read(&self.teams).iter().find(|team| team.shows(chat_id)).cloned()
    }

    pub(crate) fn view(&self) -> Arc<TeamsView> {
        Arc::new(TeamsView { teams: read(&self.teams).iter().map(|team| team.view()).collect() })
    }
}

/// Whether the machine the agent runs on is reachable. `listening` is
/// whether this device listens to the team now: without that a machine
/// that wasn't heard from is only not heard from.
fn reach_of(agent: &AgentView, listening: bool) -> TeamReach {
    match (agent.offline, listening) {
        (false, _) => TeamReach::Reachable,
        (true, true) => TeamReach::Unreachable,
        (true, false) => TeamReach::Unknown,
    }
}

fn status_of(agent: &AgentView, reach: TeamReach) -> AgentStatus {
    match agent.status {
        // Away only where the team said so: not heard from is not away.
        AgentStatus::Offline if reach != TeamReach::Unreachable => match agent.mood {
            AgentMood::NeedsYou => AgentStatus::NeedsYou,
            AgentMood::Failed => AgentStatus::Failed,
            AgentMood::Working => AgentStatus::Working,
            AgentMood::Done => AgentStatus::Done,
            AgentMood::Idle => AgentStatus::Idle,
        },
        status => status,
    }
}

/// The member's own chat each chat belongs to, by the chat it was started
/// from, however far up.
fn threads(chats: &[Chat], member: &str) -> HashMap<String, String> {
    let by_id: HashMap<&str, &Chat> = chats.iter().map(|chat| (chat.id.as_str(), chat)).collect();
    let mut out = HashMap::new();
    for chat in chats {
        let mut at = chat;
        let mut root = None;
        for _ in 0..=MAX_PARENTS {
            match at.parent_chat_id.as_deref().and_then(|parent| by_id.get(parent)) {
                Some(parent) => at = parent,
                None => {
                    // The top of the thread is a chat the member opened: the
                    // room says it is theirs, or it is still on its way there.
                    let theirs = at.parent_chat_id.is_none()
                        && at.member_id.as_deref().is_none_or(|whose| whose == member);
                    root = theirs.then(|| at.id.clone());
                    break;
                }
            }
        }
        if let Some(root) = root {
            out.insert(chat.id.clone(), root);
        }
    }
    out
}

fn derive(team: &TeamState, snapshot: &WorkspaceSnapshot, access: TeamAccess, synced: bool) -> TeamView {
    let (state, _) = team.store.state();
    let roster = team.store.roster();
    let closed = matches!(access, TeamAccess::ClosedOut { .. });
    let listening = team.listening();
    let consents = lock(&team.consents).clone().unwrap_or_default();
    let threads = threads(&state.chats, &team.member);
    let (levels, names): (HashMap<String, GrantLevel>, HashMap<String, String>) = team.store.mutate(|doc| {
        let grants = doc.read_agent_grants();
        let levels = roster
            .agents
            .iter()
            .filter_map(|agent| {
                let level = if agent.archived {
                    // Put away: there for who keeps it, so that they can
                    // bring it back, and for no one who was given less
                    // (`memberView` at the edge).
                    team::effective_level(&grants, &agent.id, &team.member)
                        .filter(|level| *level == GrantLevel::Manage)
                } else {
                    doc.member_level(&agent.id, &team.member)
                };
                Some((agent.id.clone(), level?))
            })
            .collect();
        let names = state
            .chats
            .iter()
            .filter_map(|chat| Some((chat.id.clone(), doc.chat_member_name(&chat.id)?)))
            .collect();
        (levels, names)
    });
    let chat_of = |chat: &Chat, thread: &str, agent: Option<TeamChatReadOnly>| -> Option<TeamChatView> {
        let row = snapshot.session(&chat.id)?;
        // What its agent or its device says comes first, as the engine
        // names it (`derive` in `crates/engine/src/team_member.rs`).
        let read_only_reason = agent.or((chat.id != thread).then_some(TeamChatReadOnly::StartedByAgent));
        Some(TeamChatView {
            id: chat.id.clone(),
            thread_id: thread.to_owned(),
            parent_chat_id: chat.parent_chat_id.clone(),
            read_only: read_only_reason.is_some(),
            read_only_reason,
            title: row.title.clone(),
            has_title: row.has_title,
            preview: row.preview.clone(),
            archived: row.archived,
            unseen: row.unseen,
            indicator: row.indicator,
            last_activity_ms: row.last_activity_ms,
            created_at_ms: row.created_at_ms,
            time_label: row.time_label.clone(),
            member_name: names.get(&chat.id).cloned(),
        })
    };
    let mut agents = Vec::new();
    // The agents in use, and after them the ones put away that the member
    // keeps.
    for agent in snapshot.agents.agents.iter().chain(&snapshot.agents.archived).filter(|_| !closed) {
        let Some(level) = levels.get(&agent.id).copied() else {
            continue;
        };
        let right = TeamRight::from(level);
        let granted = right >= TeamRight::Use;
        let archived = agent.archived;
        let gone = |device: &str| !state.devices.iter().any(|row| row.id == device);
        // No row of the team's says where its home is: removed, or never
        // one of the team's devices. Only a new chat is ruled out by it.
        let home_missing = !archived && gone(&agent.home_device_id);
        // Use it as the edge lets them (`memberUses`): never one put away.
        let uses = granted && !archived;
        let can_chat = uses && !home_missing;
        let raw = roster.agents.iter().find(|raw| raw.id == agent.id);
        // Where the agent runs now: its machine, or else its home.
        let runs_on = raw.map(|raw| raw.run_device());
        // A chat runs on the device it was started on, wherever its agent
        // lives since: where that device is gone, or is no longer where the
        // agent runs (it moved, and the device refuses the run), nothing
        // answers in it (`derive` in `crates/engine/src/team_member.rs`).
        let unwritten = |chat: &Chat| {
            if !granted {
                // Their own chat, without the right to use its agent now:
                // listed, and not opened (`NoRight` in the engine).
                Some(TeamChatReadOnly::NoRight)
            } else if archived {
                Some(TeamChatReadOnly::AgentArchived)
            } else if gone(&chat.device_id) || runs_on.is_some_and(|runs_on| chat.device_id != runs_on) {
                Some(TeamChatReadOnly::AgentHomeless)
            } else {
                None
            }
        };
        let integrations = raw.and_then(|raw| raw.allowed_integrations.clone()).unwrap_or_default();
        let mut chats: Vec<TeamChatView> = Vec::new();
        // The member's own chats, whatever they may do with the agent now
        // (`memberRow` at the edge): to read where nothing is written into
        // them, and only to put away or delete without the right to use it.
        {
            // Threads with this agent: the member's own chats with it.
            let mut own: Vec<&Chat> = state
                .chats
                .iter()
                .filter(|chat| chat.agent_id.as_deref() == Some(agent.id.as_str()))
                .filter(|chat| threads.get(&chat.id) == Some(&chat.id))
                .collect();
            let activity = |thread: &str| {
                state
                    .chats
                    .iter()
                    .filter(|chat| threads.get(&chat.id).map(String::as_str) == Some(thread))
                    .filter_map(|chat| snapshot.session(&chat.id))
                    .map(|row| row.last_activity_ms)
                    .max()
                    .unwrap_or(0)
            };
            own.sort_by(|a, b| activity(&b.id).cmp(&activity(&a.id)).then_with(|| a.id.cmp(&b.id)));
            for thread in own {
                chats.extend(chat_of(thread, &thread.id, unwritten(thread)));
                let mut started: Vec<&Chat> = state
                    .chats
                    .iter()
                    .filter(|chat| chat.id != thread.id && threads.get(&chat.id) == Some(&thread.id))
                    .collect();
                started.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
                chats.extend(started.into_iter().filter_map(|chat| chat_of(chat, &thread.id, unwritten(chat))));
            }
        }
        // A yes stands only for an agent the member may use: it lapses at
        // the edge with the right, and with the agent being put away.
        let consent = consents.get(&agent.id).filter(|_| uses);
        let consented_at_ms = consent.map(|consent| consent.at);
        let (consented_apps, unconsented_apps) =
            if uses { consented_apps(integrations.clone(), consent) } else { (Vec::new(), Vec::new()) };
        let reach = reach_of(agent, listening);
        agents.push(TeamAgentView {
            id: agent.id.clone(),
            name: agent.name.clone(),
            emoji: agent.emoji.clone(),
            image: agent.image.clone(),
            hue: agent.hue.clone(),
            role: agent.role.clone(),
            group_name: agent.group_name.clone(),
            status: status_of(agent, reach),
            reach,
            right,
            can_chat,
            archived,
            home_missing,
            consented: consented_at_ms.is_some(),
            consented_at_ms,
            integrations,
            integrations_known: true,
            consented_apps,
            unconsented_apps,
            can_call: false,
            chats,
        });
    }
    TeamView {
        org_id: team.org_id.clone(),
        name: lock(&team.name).clone(),
        revision: 0,
        member_id: team.member.clone(),
        access,
        synced,
        agents,
    }
}

impl ClientInner {
    /// The team whose view shows this chat, if it is a team's.
    pub(crate) fn team_of_chat(&self, chat_id: &str) -> Option<Arc<TeamState>> {
        self.teams.of_chat(chat_id)
    }

    /// Whether the chat is a team's: shown by a team's view, and no chat
    /// of the person's own.
    pub(crate) fn is_team_chat(&self, chat_id: &str) -> bool {
        self.workspace.chat(chat_id).is_none() && self.teams.of_chat(chat_id).is_some()
    }

    /// Why nothing is written into this chat, where it is a team's and
    /// only read: one the agent started, or one whose agent takes no
    /// message any more. `None` for a chat of the person's own and for a
    /// team's chat the member writes into.
    pub(crate) fn unwritten_team_chat(&self, chat_id: &str) -> Option<TeamChatReadOnly> {
        if self.workspace.chat(chat_id).is_some() {
            return None;
        }
        let team = self.teams.of_chat(chat_id)?;
        match team.view().chat(chat_id) {
            Some(chat) => chat.read_only_reason,
            // Shown a moment ago and not now: not theirs to write into.
            None => Some(TeamChatReadOnly::StartedByAgent),
        }
    }

    /// The chat's row: from the person's own registry, or from the team
    /// that shows it.
    pub(crate) fn chat_row(&self, chat_id: &str) -> Option<Chat> {
        self.workspace
            .chat(chat_id)
            .or_else(|| self.teams.of_chat(chat_id).and_then(|team| team.store.chat(chat_id)))
    }

    /// The rows and devices the chat is read with: the person's own, or
    /// its team's. The two are never one list.
    pub(crate) fn chat_workspace(&self, chat_id: &str) -> Arc<WorkspaceSnapshot> {
        match self.teams.of_chat(chat_id) {
            Some(team) if self.workspace.chat(chat_id).is_none() => team.store.snapshot(),
            _ => self.workspace.snapshot(),
        }
    }

    /// Where the chat's room is reached: the edge, or under it the team's
    /// route for its members.
    pub(crate) fn chat_edge(&self, live: &LiveBackend, team: Option<&TeamState>) -> String {
        match team {
            Some(team) => format!("{}/team/{}", live.edge.trim_end_matches('/'), urls::encode(&team.org_id)),
            None => live.edge.clone(),
        }
    }

    /// Reads the team's store again and tells the app where its view
    /// changed. Sessions open on chats the view no longer shows are let go.
    pub(crate) fn team_changed(self: &Arc<Self>, team: &Arc<TeamState>) {
        if let Some(registry) = team.registry() {
            team.store.replace_presence(registry.client().presence());
        }
        let deriving = lock(&team.deriving);
        let access = team.access();
        if matches!(access, TeamAccess::ClosedOut { .. }) {
            *lock(&team.consents) = Some(BTreeMap::new());
        }
        let synced = team.synced();
        let send_states: HashMap<String, crate::SendState> = self
            .cores()
            .iter()
            .filter_map(|core| core.send_state().map(|state| (core.chat_id.clone(), state)))
            .collect();
        team.store.recompute(&self.config.device_id, &send_states, synced);
        let mut next = derive(team, &team.store.snapshot(), access, synced);
        let shown: HashSet<String> =
            next.agents.iter().flat_map(|agent| &agent.chats).map(|chat| chat.id.clone()).collect();
        let gone: Vec<String> = {
            let mut before = write(&team.shown);
            let gone = before.difference(&shown).cloned().collect();
            *before = shown;
            gone
        };
        // What a yes may be for: the agents the member uses, and the apps
        // each may read.
        let mut usable: Vec<(String, Vec<String>)> = next
            .agents
            .iter()
            .filter(|agent| agent.right >= TeamRight::Use && !agent.archived)
            .map(|agent| (agent.id.clone(), agent.integrations.clone()))
            .collect();
        usable.sort();
        let rights_moved = std::mem::replace(&mut *lock(&team.usable), usable.clone()) != usable;
        let previous = team.view();
        next.revision = previous.revision;
        let changed = *previous != next;
        if changed {
            next.revision = team.revision.fetch_add(1, Ordering::AcqRel) + 1;
            let revision = next.revision;
            *write(&team.view) = Arc::new(next);
            self.events.team(&team.org_id, revision);
        }
        drop(deriving);
        // A chat whose agent the member may no longer use is left too: the
        // team gives none of it to read.
        let barred: Vec<String> = team
            .view()
            .agents
            .iter()
            .flat_map(|agent| &agent.chats)
            .filter(|chat| chat.read_only_reason == Some(TeamChatReadOnly::NoRight))
            .map(|chat| chat.id.clone())
            .collect();
        for chat_id in gone.into_iter().chain(barred.iter().cloned()) {
            self.drop_session(&chat_id);
        }
        for core in self.cores() {
            if team.shows(&core.chat_id) && !barred.contains(&core.chat_id) {
                core.ensure_room(self);
                core.refresh_relay(self);
                core.refresh();
            }
        }
        team.mark_dirty();
        if rights_moved && self.live().is_some() {
            self.refresh_team_consents(team);
        }
    }

    fn refresh_team_consents(self: &Arc<Self>, team: &Arc<TeamState>) {
        let (inner, team) = (Arc::downgrade(self), team.clone());
        crate::runtime::shared().spawn(async move {
            let Some(inner) = inner.upgrade() else { return };
            match inner.team_consents(&team).await {
                Ok(consents) => {
                    *lock(&team.consents) = Some(consents);
                    inner.team_changed(&team);
                }
                Err(err) => tracing::debug!(org = %team.org_id, error = %err, "team consents not read"),
            }
        });
    }

    /// One call to the member's consents. `apps` is what a yes names: the
    /// apps the member was shown, which it is then for and no other.
    async fn consents_call(
        &self,
        team: &TeamState,
        method: reqwest::Method,
        agent_id: Option<&str>,
        apps: Option<&[String]>,
    ) -> TeamResult<serde_json::Value> {
        let Some(live) = self.live() else {
            return Err(TeamError::Internal("no edge in the demo".into()));
        };
        let url = format!("{}{}", live.edge.trim_end_matches('/'), team_consents_path(&team.org_id, agent_id));
        let token = self.tokens.bearer().await.map_err(|err| match err {
            crate::ClientError::Auth(reason) => TeamError::Auth(reason),
            other => TeamError::Network(other.to_string()),
        })?;
        let mut request = crate::auth::http().request(method, url).bearer_auth(token).timeout(CONSENTS_TIMEOUT);
        if let Some(apps) = apps {
            request = request
                .header("content-type", "application/json")
                .body(serde_json::json!({ "apps": apps }).to_string());
        }
        let response = request.send().await.map_err(|err| TeamError::Network(err.to_string()))?;
        let status = response.status().as_u16();
        let body = response.text().await.map_err(|err| TeamError::Network(err.to_string()))?;
        let said: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
        if (200..300).contains(&status) {
            return Ok(said);
        }
        let code = said["error"].as_str().unwrap_or_default();
        let reason = said["message"].as_str().map_or_else(|| format!("consents http {status}"), str::to_owned);
        Err(match (status, code) {
            (403, "no_right") => TeamError::Rejected { what: Some(TeamRefusal::NotGranted), reason },
            // `left_team` and every other 403: the team lets them in no more.
            (403, _) => TeamError::ClosedOut { reason },
            (404, _) => TeamError::NotFound(agent_id.unwrap_or_default().to_owned()),
            (401, _) => TeamError::Auth(reason),
            (400 | 413, _) => TeamError::Rejected { what: TeamRefusal::of_edge_code(code), reason },
            _ => TeamError::Network(reason),
        })
    }

    async fn team_consents(&self, team: &TeamState) -> TeamResult<BTreeMap<String, Consent>> {
        let said = self.consents_call(team, reqwest::Method::GET, None, None).await?;
        Ok(said["consents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|consent| Some((consent["agentId"].as_str()?.to_owned(), consent_of(consent))))
            .collect())
    }

    /// Starts the team of the login beside the person's own account. A
    /// login reaches one team: the organization it is for.
    pub(crate) fn start_teams(self: &Arc<Self>) {
        let Some(live) = self.live() else { return };
        let org_id = self.credentials.org_id().to_owned();
        let member = self.credentials.user_id().to_owned();
        // The edge takes no member under an id a chat room couldn't name.
        if org_id.is_empty() || !wavex_proto::team::is_member_id(&member) {
            return;
        }
        let device_id = self.config.device_id.clone();
        let kept = live.store.load_snapshot(&doc_id(&org_id)).ok().flatten();
        let doc = kept
            .and_then(|bytes| match RegistryDoc::guest_from_bytes(&bytes, &device_id, &member) {
                Ok(doc) => Some(doc),
                Err(err) => {
                    // Kept for someone else, or unreadable: never shown.
                    tracing::warn!(error = %err, "team registry snapshot not opened; starting empty");
                    None
                }
            })
            .unwrap_or_else(|| RegistryDoc::guest(device_id.clone(), member.clone()));
        let team = TeamState::new(
            &org_id,
            &member,
            doc,
            Backing::Live {
                registry: Mutex::new(None),
                refused: Mutex::new(None),
                asked: AtomicBool::new(false),
                recheck: Notify::new(),
                save: Notify::new(),
            },
        );
        self.teams.add(team.clone());
        self.team_changed(&team);
        self.spawn_team_sync(&team);
        self.spawn_team_saver(&team);
        self.spawn_team_name(&team);
    }

    fn spawn_team_name(self: &Arc<Self>, team: &Arc<TeamState>) {
        let (weak, team) = (Arc::downgrade(self), team.clone());
        let path = self.path_gate();
        let cancel = self.cancel.clone();
        // A dev login has no organizations to list.
        if !matches!(self.credentials, crate::Credentials::WorkOs { .. }) {
            return;
        }
        crate::runtime::shared().spawn(async move {
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = path.ready() => {}
            }
            let Some(inner) = weak.upgrade() else { return };
            let Ok(token) = inner.tokens.bearer().await else { return };
            let Ok(orgs) = crate::auth::list_orgs(inner.config.edge_base(), &token).await else { return };
            let name = orgs
                .into_iter()
                .find(|org| org.organization_id == team.org_id || org.id == team.org_id)
                .map(|org| org.name);
            if name.is_some() {
                *lock(&team.name) = name;
                inner.team_changed(&team);
            }
        });
    }

    fn spawn_team_saver(self: &Arc<Self>, team: &Arc<TeamState>) {
        let (weak, team) = (Arc::downgrade(self), team.clone());
        let cancel = self.cancel.clone();
        crate::runtime::shared().spawn(async move {
            let mut saved = u64::MAX;
            loop {
                let Backing::Live { save, .. } = &team.backing else { return };
                tokio::select! {
                    _ = cancel.cancelled() => return,
                    _ = save.notified() => {}
                }
                tokio::select! {
                    _ = cancel.cancelled() => {}
                    _ = tokio::time::sleep(SAVE_DEBOUNCE) => {}
                }
                let Some(inner) = weak.upgrade() else { return };
                let generation = team.store.mutate(|doc| doc.generation());
                if generation != saved {
                    inner.persist_team(&team);
                    saved = generation;
                }
                if cancel.is_cancelled() {
                    return;
                }
            }
        });
    }

    pub(crate) fn persist_team(&self, team: &TeamState) {
        let Some(live) = self.live() else { return };
        match team.store.mutate(|doc| doc.to_bytes()) {
            Ok(bytes) => {
                if let Err(err) = live.store.save_snapshot(&doc_id(&team.org_id), &bytes) {
                    tracing::warn!(error = %err, "team registry snapshot save failed");
                }
            }
            Err(err) => tracing::warn!(error = %err, "team registry snapshot not written"),
        }
    }

    fn spawn_team_sync(self: &Arc<Self>, team: &Arc<TeamState>) {
        let Some(live) = self.live() else { return };
        let routes = Arc::new(TeamRoutes {
            bearer: LiveBackend::bearer(self),
            edge: live.edge.clone(),
            org_id: team.org_id.clone(),
            device_id: self.config.device_id.clone(),
        });
        let (weak, team) = (Arc::downgrade(self), team.clone());
        let cancel = self.cancel.clone();
        let path = self.path_gate();
        let doc = team.store.doc().clone();
        let device_id = self.config.device_id.clone();
        crate::runtime::shared().spawn(async move {
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = path.ready() => {}
            }
            let Backing::Live { registry: slot, refused, asked, recheck, .. } = &team.backing else { return };
            // A team that granted this member nothing is asked over HTTPS
            // now and then, and holds no socket: most people's organization
            // has no team agents for them.
            let mut wake = wavex_sync::wake::subscribe();
            let mut backoff = JOIN_RETRY_BASE;
            // Whether the team's last answer was a refusal already.
            let mut refused_before = false;
            'session: loop {
                let registry = 'join: loop {
                    loop {
                        let kept_any = team.store.mutate(|doc| !doc.read_agents().is_empty() || doc.pending_len() > 0);
                        let answer = routes.fetch(0).await;
                        let granted = match &answer {
                            Ok(body) => {
                                *lock(refused) = None;
                                asked.store(true, Ordering::Release);
                                serde_json::from_str::<serde_json::Value>(body)
                                    .ok()
                                    .and_then(|state| state["rows"].as_array().map(|rows| !rows.is_empty()))
                                    .unwrap_or(false)
                            }
                            Err(SyncError::JoinRefused(reason)) => {
                                *lock(refused) = Some(reason.clone());
                                // Not theirs to keep looking at.
                                team.store.mutate(|doc| {
                                    let seq = doc.cursor();
                                    doc.apply_state(seq, true, 0, Vec::new());
                                });
                                false
                            }
                            Err(err) => {
                                tracing::debug!(org = %team.org_id, error = %err, "team registry not reached");
                                false
                            }
                        };
                        let Some(inner) = weak.upgrade() else { return };
                        // With something granted the sync takes over; and unreached,
                        // what was kept from before is shown until it is.
                        let start = match &answer {
                            Ok(_) => granted,
                            Err(SyncError::JoinRefused(_)) => false,
                            Err(_) => kept_any,
                        };
                        if start {
                            break;
                        }
                        if answer.is_ok() {
                            // Nothing granted: what was kept from before is gone too.
                            team.store.mutate(|doc| {
                                let seq = doc.cursor();
                                doc.apply_state(seq, true, 0, Vec::new());
                            });
                        }
                        inner.team_changed(&team);
                        drop(inner);
                        // A team that answered is asked again now and then; one
                        // that wasn't reached, soon.
                        let pause = match &answer {
                            // Refused: for a minute after a member's place in the
                            // team changed the edge says so to everyone it asks
                            // again (`left_team`), so it is asked once more when
                            // that is over, and from then on as rarely as a team
                            // that granted nothing.
                            Err(SyncError::JoinRefused(_)) => {
                                backoff = JOIN_RETRY_BASE;
                                if std::mem::replace(&mut refused_before, true) { EMPTY_TEAM_RECHECK } else { REFUSED_RECHECK }
                            }
                            Ok(_) => {
                                refused_before = false;
                                backoff = JOIN_RETRY_BASE;
                                EMPTY_TEAM_RECHECK
                            }
                            Err(_) => {
                                let pause = backoff;
                                backoff = (backoff * 2).min(JOIN_RETRY_MAX);
                                pause
                            }
                        };
                        tokio::select! {
                            _ = cancel.cancelled() => return,
                            _ = tokio::time::sleep(pause) => {}
                            _ = recheck.notified() => {}
                            _ = wake.recv() => {}
                        }
                    }
                    let transport: Arc<dyn RegistryTransport> = routes.clone();
                    let provider: Arc<dyn UrlProvider> = routes.clone();
                    let joining =
                        GuestRegistry::connect(provider, doc.clone(), &device_id, RegistryTuning::default(), transport);
                    let joined = tokio::select! {
                        _ = cancel.cancelled() => return,
                        joined = joining => joined,
                    };
                    match joined {
                        Ok(registry) => break 'join Arc::new(registry),
                        // Not reached, or turned away meanwhile: asked again, as
                        // the person's own registry is.
                        Err(err) => tracing::debug!(org = %team.org_id, error = %err, "team registry not joined"),
                    }
                    tokio::select! {
                        _ = cancel.cancelled() => return,
                        _ = tokio::time::sleep(backoff) => {}
                        _ = recheck.notified() => {}
                        _ = wake.recv() => {}
                    }
                    backoff = (backoff * 2).min(JOIN_RETRY_MAX);
                };
                let mut events = registry.client().events();
                *lock(slot) = Some(registry);
                if let Some(inner) = weak.upgrade() {
                    inner.team_changed(&team);
                    inner.refresh_team_consents(&team);
                }
                // Closed out while joined (the room closed the socket with 4403
                // and refuses the pull): the socket is let go, and the team is
                // asked again as above, once when the edge's minute of saying so
                // is over and then rarely, or when the person asks for it. Never
                // in a loop, and never left to the sync's own long wait.
                let mut closed = None;
                loop {
                    let lapse = team.next_lapse();
                    let event = tokio::select! {
                        _ = cancel.cancelled() => break,
                        event = events.recv() => Some(event),
                        // A machine that stopped saying it is there sends nothing
                        // to say so: the view is read again when its last word
                        // is too old to count.
                        _ = tokio::time::sleep(lapse.unwrap_or(Duration::MAX)), if lapse.is_some() => None,
                    };
                    let Some(inner) = weak.upgrade() else { break };
                    match event {
                        Some(Ok(RegistryEvent::Connected)) => {
                            inner.team_changed(&team);
                            inner.refresh_team_consents(&team);
                        }
                        Some(Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) | None => {
                            inner.team_changed(&team)
                        }
                        Some(Err(tokio::sync::broadcast::error::RecvError::Closed)) => break,
                    }
                    if let TeamAccess::ClosedOut { reason } = team.access() {
                        closed = Some(reason);
                        break;
                    }
                }
                // Said closed out before the registry goes, so the view never
                // reads as a member's in between.
                if let Some(reason) = &closed {
                    *lock(refused) = Some(reason.clone());
                }
                let registry = lock(slot).take();
                if let Some(registry) = registry.and_then(Arc::into_inner) {
                    registry.shutdown().await;
                }
                if closed.is_none() {
                    break 'session;
                }
                refused_before = false;
                let Some(inner) = weak.upgrade() else { return };
                inner.team_changed(&team);
                drop(inner);
            }
        });
    }

    pub(crate) fn stop_teams(&self) {
        for team in self.teams.all() {
            self.persist_team(&team);
        }
    }

    fn team(&self, org_id: &str) -> TeamResult<Arc<TeamState>> {
        self.teams.get(org_id).ok_or_else(|| TeamError::NoTeam(org_id.to_owned()))
    }

    pub(crate) fn mark_team_chat_seen(self: &Arc<Self>, team: &Arc<TeamState>, chat_id: &str) -> TeamResult<()> {
        let found = team.write_queued(|doc| doc.set_chat_seen(chat_id, Utc::now()))?;
        self.team_changed(team);
        if found { Ok(()) } else { Err(TeamError::NotFound(chat_id.to_owned())) }
    }
}

impl Client {
    /// The teams of the person signed in, beside their own account. Read
    /// again whenever [`crate::ClientEvent::TeamChanged`] says so.
    pub fn teams(&self) -> Arc<TeamsView> {
        self.inner.teams.view()
    }

    pub fn team(&self, org_id: &str) -> Option<Arc<TeamView>> {
        self.inner.teams.get(org_id).map(|team| team.view())
    }

    /// Asks every team again now, instead of when it next would be: its
    /// registry, and what the member consented to. For pull-to-refresh.
    pub fn refresh_teams(&self) {
        for team in self.inner.teams.all() {
            team.kick();
            if self.inner.live().is_some() && team.registry().is_some() {
                self.inner.refresh_team_consents(&team);
            }
        }
    }

    /// Starts a chat of the member's own with one of the team's agents, on
    /// the machine the agent runs on. Only with the right to use it, and
    /// never with one put away ([`TeamRefusal::AgentArchived`]) or without
    /// a home ([`TeamRefusal::AgentHomeless`]). The
    /// chat's id, once the team took it; it is then opened and written to
    /// like any chat ([`Client::open_session`]).
    pub async fn start_team_chat(&self, org_id: &str, agent_id: &str, title: Option<&str>) -> Result<String, TeamError> {
        let team = self.inner.team(org_id)?;
        let Some(agent) = team.view().agent(agent_id).cloned() else {
            return Err(TeamError::NotFound(agent_id.to_owned()));
        };
        // Said here by name before anything is sent: the edge would refuse
        // both, the first as no agent of the team's at all.
        let unstarted = if agent.archived {
            Some((TeamRefusal::AgentArchived, "this agent was put away: no chat is started with it"))
        } else if agent.home_missing && agent.right >= TeamRight::Use {
            Some((TeamRefusal::AgentHomeless, HOMELESS_AGENT))
        } else {
            None
        };
        if let Some((what, reason)) = unstarted {
            return Err(TeamError::Refused { what, reason: reason.to_owned() });
        }
        let chat_id = crate::new_id();
        let (id, agent, title) = (
            chat_id.clone(),
            agent_id.to_owned(),
            title.map(str::trim).filter(|title| !title.is_empty()).map(str::to_owned),
        );
        let result = team
            .write("chats", chat_id.clone(), move |doc| {
                doc.start_member_chat(&id, &agent, title.as_deref(), Utc::now())
            })
            .await;
        self.inner.team_changed(&team);
        result.map(|()| chat_id)
    }

    /// Renames a chat of the member's own. A chat the agent started from
    /// it is its host's to name ([`TeamRefusal::StartedChat`]).
    pub async fn rename_team_chat(&self, org_id: &str, chat_id: &str, title: &str) -> Result<(), TeamError> {
        let title = title.trim().to_owned();
        if title.is_empty() {
            return Err(TeamError::InvalidArgument("a chat's name can't be empty".into()));
        }
        self.team_chat_write(org_id, chat_id, move |doc, chat| doc.rename_chat(chat, &title)).await
    }

    /// Puts a chat of the member's own away, or takes it out again.
    pub async fn archive_team_chat(&self, org_id: &str, chat_id: &str, archived: bool) -> Result<(), TeamError> {
        self.team_chat_write(org_id, chat_id, move |doc, chat| doc.set_chat_archived(chat, archived)).await
    }

    /// Deletes a chat of the member's own: its row, for good. Also one
    /// whose agent they may no longer use ([`TeamChatReadOnly::NoRight`]).
    pub async fn delete_team_chat(&self, org_id: &str, chat_id: &str) -> Result<(), TeamError> {
        self.team_chat_write(org_id, chat_id, move |doc, chat| doc.delete_chat(chat)).await?;
        self.inner.drop_session(chat_id);
        Ok(())
    }

    async fn team_chat_write(
        &self,
        org_id: &str,
        chat_id: &str,
        write: impl FnOnce(&mut RegistryDoc, &str) -> Result<bool, DocError> + Send + 'static,
    ) -> Result<(), TeamError> {
        let team = self.inner.team(org_id)?;
        if !team.shows(chat_id) {
            return Err(TeamError::NotFound(chat_id.to_owned()));
        }
        let id = chat_id.to_owned();
        let result = team.write("chats", chat_id.to_owned(), move |doc| write(doc, &id)).await;
        self.inner.team_changed(&team);
        match result {
            Ok(true) => Ok(()),
            Ok(false) => Err(TeamError::NotFound(chat_id.to_owned())),
            Err(err) => Err(err),
        }
    }

    /// Marks a chat as read up to now: the member's own, or one the agent
    /// started from it. Not waited on; a refusal of it only shows in the
    /// view staying as the team has it.
    pub fn mark_team_chat_seen(&self, org_id: &str, chat_id: &str) -> Result<(), TeamError> {
        let team = self.inner.team(org_id)?;
        if !team.shows(chat_id) {
            return Err(TeamError::NotFound(chat_id.to_owned()));
        }
        self.inner.mark_team_chat_seen(&team, chat_id)
    }

    /// Lets one of the team's agents read the member's connected accounts
    /// while they are writing to it, or takes that back. A yes is for the
    /// apps the view shows the agent may read ([`TeamAgentView::integrations`])
    /// and no other; [`Client::consent_to_team_apps`] says which apps the
    /// member was shown.
    pub async fn set_team_consent(&self, org_id: &str, agent_id: &str, consent: bool) -> Result<(), TeamError> {
        let shown = match self.inner.team(org_id)?.view().agent(agent_id) {
            Some(agent) => agent.integrations.clone(),
            None => return Err(TeamError::NotFound(agent_id.to_owned())),
        };
        self.team_consent(org_id, agent_id, consent.then_some(shown)).await
    }

    /// The member's yes to one of the team's agents reading `apps` of their
    /// connected accounts: the apps the member was shown when they said it.
    /// It is for those of them the agent may read and for no other, so an
    /// app the agent is given later stays open
    /// ([`TeamAgentView::unconsented_apps`]) until they say yes again; a
    /// yes said again adds to what it was for and takes nothing from it.
    pub async fn consent_to_team_apps(&self, org_id: &str, agent_id: &str, apps: &[String]) -> Result<(), TeamError> {
        if apps.len() > MAX_CONSENT_APPS || apps.iter().any(|app| app.is_empty() || app.len() > MAX_APP_ID) {
            return Err(TeamError::InvalidArgument("not a list of apps an agent may read".into()));
        }
        self.team_consent(org_id, agent_id, Some(apps.to_vec())).await
    }

    /// `apps` is what a yes is for; `None` takes the yes back.
    async fn team_consent(&self, org_id: &str, agent_id: &str, apps: Option<Vec<String>>) -> Result<(), TeamError> {
        let team = self.inner.team(org_id)?;
        let Some(agent) = team.view().agent(agent_id).cloned() else {
            return Err(TeamError::NotFound(agent_id.to_owned()));
        };
        let result = match &team.backing {
            Backing::Demo(_) => match apps {
                // As the edge has it (`MemberConsents.give`): only for an
                // agent the member may use, never one put away.
                Some(_) if agent.right < TeamRight::Use || agent.archived => Err(TeamError::Rejected {
                    what: Some(TeamRefusal::NotGranted),
                    reason: "You may see this agent, not use it.".into(),
                }),
                Some(named) => {
                    let said: Vec<String> =
                        agent.integrations.iter().filter(|app| named.contains(app)).cloned().collect();
                    let mut consents = lock(&team.consents);
                    let known = consents.get_or_insert_with(BTreeMap::new);
                    match known.get_mut(agent_id) {
                        Some(before) => {
                            let had = before.apps.get_or_insert_with(|| agent.integrations.clone());
                            let more: Vec<String> = said.into_iter().filter(|app| !had.contains(app)).collect();
                            if !more.is_empty() {
                                had.extend(more);
                                before.at = now_ms();
                            }
                        }
                        None => {
                            known.insert(agent_id.to_owned(), Consent { at: now_ms(), apps: Some(said) });
                        }
                    }
                    Ok(())
                }
                None => {
                    lock(&team.consents).get_or_insert_with(BTreeMap::new).remove(agent_id);
                    Ok(())
                }
            },
            Backing::Live { .. } => {
                let (inner, team, agent_id) = (self.inner.clone(), team.clone(), agent_id.to_owned());
                crate::runtime::shared()
                    .spawn(async move {
                        let method = if apps.is_some() { reqwest::Method::PUT } else { reqwest::Method::DELETE };
                        let said = inner.consents_call(&team, method, Some(&agent_id), apps.as_deref()).await;
                        // What stands now is the edge's to say, whatever it answered.
                        if let Ok(consents) = inner.team_consents(&team).await {
                            *lock(&team.consents) = Some(consents);
                        } else if let Ok(said) = &said {
                            let mut consents = lock(&team.consents);
                            let known = consents.get_or_insert_with(BTreeMap::new);
                            if apps.is_some() {
                                let mut consent = consent_of(said);
                                if consent.at == 0 {
                                    consent.at = now_ms();
                                }
                                known.insert(agent_id.clone(), consent);
                            } else {
                                known.remove(&agent_id);
                            }
                        }
                        said.map(|_| ())
                    })
                    .await
                    .map_err(|err| TeamError::Internal(err.to_string()))
                    .and_then(|said| said)
            }
        };
        self.inner.team_changed(&team);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edges_words_for_a_refusal_are_known_by_kind() {
        let known = [
            ("another member's chat", TeamRefusal::NotOwnChat),
            ("this member was not given that agent to use", TeamRefusal::NotGranted),
            ("a chat started inside another is its host's", TeamRefusal::StartedChat),
            ("a chat is not moved into a member's thread", TeamRefusal::MovedChat),
            ("a member does not set a chat's cwd", TeamRefusal::ChatField),
            ("a chat keeps its parentChatId", TeamRefusal::ChatField),
            ("a chat in a member's thread is started by its parent's host", TeamRefusal::HostsOnly),
            ("a chat started in a member's thread runs where its parent does", TeamRefusal::HostsOnly),
            ("kind devices is not writable by a member", TeamRefusal::NotAMembersToWrite),
            ("only an admin arranges the team's groups", TeamRefusal::NotAMembersToWrite),
            ("this agent's home is no device of the team's", TeamRefusal::AgentHomeless),
            ("a chat's id is its first member's for good", TeamRefusal::ChatIdTaken),
        ];
        for (words, kind) in known {
            assert_eq!(TeamRefusal::of_edge_words(words), Some(kind), "{words}");
        }
        // Words a newer edge found are still a refusal, of no known kind.
        assert_eq!(TeamRefusal::of_edge_words("something new"), None);
        let said = TeamError::from(GuestWriteError::Rejected(wavex_sync::RejectedOp {
            kind: "chats".into(),
            id: "c".into(),
            error: "something new".into(),
        }));
        assert_eq!(said, TeamError::Rejected { what: None, reason: "something new".into() });
    }

    #[test]
    fn the_edges_codes_for_a_refusal_are_known_by_kind() {
        let known = [
            ("read_only_chat", TeamRefusal::StartedChat),
            ("agent_archived", TeamRefusal::AgentArchived),
            ("member_quota_exceeded", TeamRefusal::MemberQuota),
            ("no_right", TeamRefusal::NotGranted),
        ];
        for (code, kind) in known {
            assert_eq!(TeamRefusal::of_edge_code(code), Some(kind), "{code}");
        }
        // Being let go is no refusal of one write: it closes the team.
        assert_eq!(TeamRefusal::of_edge_code("left_team"), None);
        assert_eq!(TeamRefusal::of_edge_code("a_later_edges_code"), None);

        // What makes a chat read and not written, and what the sync layer
        // gives up on for good, are the same two codes.
        for (code, why) in [
            ("read_only_chat", TeamChatReadOnly::StartedByAgent),
            ("agent_archived", TeamChatReadOnly::AgentArchived),
        ] {
            assert_eq!(TeamChatReadOnly::of_edge_code(code), Some(why));
            assert!(wavex_sync::chat_frames::is_final_refusal(code), "{code}");
            assert_eq!(Some(TeamRefusal::from(why)), TeamRefusal::of_edge_code(code));
            assert!(!why.words().is_empty());
        }
        assert_eq!(TeamChatReadOnly::of_edge_code("left_team"), None);
        assert!(!wavex_sync::chat_frames::is_final_refusal("left_team"));
        assert!(!wavex_sync::chat_frames::is_final_refusal("member_quota_exceeded"));
        assert_eq!(TeamChatReadOnly::AgentHomeless.words(), HOMELESS_CHAT);
        assert_eq!(TeamRefusal::of_edge_words(HOMELESS_CHAT), Some(TeamRefusal::AgentHomeless));
        assert_eq!(TeamRefusal::from(TeamChatReadOnly::AgentHomeless), TeamRefusal::AgentHomeless);
        // Without the right to use the agent: the edge's code, and the same
        // refusal a write is answered with.
        assert_eq!(TeamChatReadOnly::of_edge_code("no_right"), Some(TeamChatReadOnly::NoRight));
        assert_eq!(Some(TeamRefusal::from(TeamChatReadOnly::NoRight)), TeamRefusal::of_edge_code("no_right"));
        assert_eq!(TeamChatReadOnly::NoRight.words(), NO_RIGHT_CHAT);
    }

    #[test]
    fn a_yes_is_for_the_apps_it_names_and_for_all_where_it_names_none() {
        let may = || vec!["github".to_owned(), "linear".to_owned(), "notion".to_owned()];
        // No yes: everything the agent may read is open.
        assert_eq!(consented_apps(may(), None), (vec![], may()));
        // A yes from before a yes named its apps is for all of them.
        let all = consent_of(&serde_json::json!({ "agentId": "a", "at": 7 }));
        assert_eq!((all.at, all.apps.clone()), (7, None));
        assert_eq!(consented_apps(may(), Some(&all)), (may(), vec![]));
        // A yes for some: what the agent was given since stays open, and an
        // app it no longer may read is no part of either list.
        let some = consent_of(&serde_json::json!({ "agentId": "a", "at": 9, "apps": ["linear", "slack", 4] }));
        assert_eq!(some.apps.as_deref(), Some(&["linear".to_owned(), "slack".to_owned()][..]));
        assert_eq!(
            consented_apps(may(), Some(&some)),
            (vec!["linear".to_owned()], vec!["github".to_owned(), "notion".to_owned()])
        );
        // A yes for no app is a yes, and for nothing.
        let none = consent_of(&serde_json::json!({ "agentId": "a", "at": 9, "apps": [] }));
        assert_eq!(consented_apps(may(), Some(&none)), (vec![], may()));
    }

    #[test]
    fn every_refusal_of_the_members_own_doc_has_a_name() {
        let all = [
            (GuestRefusal::Kind("devices".into()), TeamRefusal::NotAMembersToWrite),
            (GuestRefusal::ChatField("cwd".into()), TeamRefusal::ChatField),
            (GuestRefusal::NotOwnChat, TeamRefusal::NotOwnChat),
            (GuestRefusal::NoChat, TeamRefusal::NoChat),
            (GuestRefusal::DeletedChat, TeamRefusal::DeletedChat),
            (GuestRefusal::ChatExists, TeamRefusal::ChatExists),
            (GuestRefusal::NoAgent, TeamRefusal::NoAgent),
            (GuestRefusal::NotGranted, TeamRefusal::NotGranted),
            (GuestRefusal::NotAgentsHost, TeamRefusal::NotAgentsHost),
            (GuestRefusal::ChatId, TeamRefusal::ChatId),
            (GuestRefusal::StartedChat, TeamRefusal::StartedChat),
        ];
        for (refusal, kind) in all {
            let reason = refusal.to_string();
            assert_eq!(
                TeamError::from(GuestWriteError::Refused(refusal)),
                TeamError::Refused { what: kind, reason: reason.clone() }
            );
            // The doc words its refusals as the edge does, so both read alike.
            if !matches!(kind, TeamRefusal::NoChat | TeamRefusal::ChatExists) {
                assert_eq!(TeamRefusal::of_edge_words(&reason), Some(kind), "{reason}");
            }
        }
    }

    #[test]
    fn a_thread_is_the_members_own_chat_and_what_was_started_from_it() {
        let chat = |id: &str, parent: Option<&str>, member: Option<&str>| Chat {
            id: id.into(),
            device_id: "team-mac".into(),
            title: None,
            archived: false,
            cwd: None,
            branch: None,
            checkout_id: None,
            source_context: None,
            config: None,
            last_message_preview: None,
            last_message_at: None,
            created_at: Utc::now(),
            harness_session_id: None,
            harness_session_cwd: None,
            harness_session_harness: None,
            parent_chat_id: parent.map(str::to_owned),
            child_kind: None,
            space_id: None,
            last_seen_at: None,
            room_gen: None,
            sleep: None,
            agent_id: None,
            task: None,
            member_id: member.map(str::to_owned),
        };
        let chats = vec![
            chat("own", None, Some("ana")),
            chat("child", Some("own"), Some("ana")),
            chat("grandchild", Some("child"), Some("ana")),
            chat("pending", None, None),
            chat("someone-elses", None, Some("ben")),
            chat("orphan", Some("not-here"), Some("ana")),
        ];
        let threads = threads(&chats, "ana");
        assert_eq!(threads.get("own").map(String::as_str), Some("own"));
        assert_eq!(threads.get("child").map(String::as_str), Some("own"));
        assert_eq!(threads.get("grandchild").map(String::as_str), Some("own"));
        assert_eq!(threads.get("pending").map(String::as_str), Some("pending"));
        assert_eq!(threads.get("someone-elses"), None);
        assert_eq!(threads.get("orphan"), None);
    }
}
