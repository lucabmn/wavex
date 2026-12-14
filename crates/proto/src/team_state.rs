//! A team as the engine of one of its members shows it to that person's
//! apps (`WatchTeam`), and what the person asks of the team through it.
//!
//! The words are the ones the phones' core uses for the same things
//! (`crates/client/src/team.rs`): `right`, `canChat`, `consented`,
//! `threadId`, `readOnly`, `memberName`, `access`, `synced`. Where the
//! phones' core hands a view already worded for a list, the engine hands the
//! rows themselves (an [`Agent`], a [`Chat`], the chats' [`Session`]s), as
//! it does for the person's own, so an app draws both the same way.

use serde::{Deserialize, Serialize};

use crate::team::{AgentGrant, GrantLevel};
use crate::{Agent, AgentGroup, Chat, Device, Session};

/// What the person is in the team: who adds its devices, makes its agents
/// and says who may use them, or one of its members.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TeamRole {
    Admin,
    #[default]
    Member,
}

/// Whether the team lets the person in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum TeamAccess {
    /// This device keeps no team: nobody is signed in to an organization
    /// here, or it is a machine and no person's device.
    #[default]
    NoTeam,
    Member,
    /// They left, were removed, or are signed in elsewhere, in the edge's
    /// words. Nothing of the team's is shown while this stands.
    #[serde(rename_all = "camelCase")]
    ClosedOut { reason: String },
}

/// One chat of the member's with a team's agent, or one the agent started
/// from it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamChat {
    #[serde(flatten)]
    pub chat: Chat,
    /// The member's own chat this one belongs to: its own id for that chat,
    /// the chat it was started from (however far up) for the others.
    pub thread_id: String,
    /// Nothing is written into it: started by the agent from the member's
    /// chat (theirs to read and to mark as read, and not renamed or put
    /// away), or one whose agent takes no message any more
    /// ([`Self::read_only_reason`] says which).
    pub read_only: bool,
    /// What the team calls the member on this chat, once it said so. A
    /// name to show, never an instruction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_name: Option<String>,
    /// Why nothing is written into this chat, where [`Self::read_only`]
    /// says so. Absent from an engine that doesn't say: there a chat that
    /// is read only was started by the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only_reason: Option<TeamChatReadOnly>,
}

/// Why a team's chat is read and not written into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TeamChatReadOnly {
    /// The agent started it from the member's own chat.
    StartedByAgent,
    /// Its agent was put away: the chat stays to read.
    AgentArchived,
    /// The device the chat runs on is no device of the team's any more:
    /// nothing would answer what is written. Said of the chat's own device,
    /// also where its agent has moved to a new home since.
    AgentHomeless,
    /// The person may not use its agent (any more): an admin or who keeps
    /// it without being given it to use, or one whose right was taken back.
    /// Their own chat stays in the list; a team admin gives the right.
    NoRight,
}

impl TeamChat {
    /// Whether the person writes into this chat: their own, with an agent
    /// that is there and has a device to answer on.
    pub fn writable(&self) -> bool {
        !self.read_only && self.read_only_reason.is_none()
    }

    /// Whether the agent started this chat from the member's own.
    pub fn started_by_agent(&self) -> bool {
        self.chat.id != self.thread_id
    }
}

/// One of a team's agents, as the person may know it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamAgent {
    /// The agent's row. How it is told to work and which servers it may
    /// reach (`instructions`, `config`, `allowedServers`) are there only
    /// for who keeps it ([`Self::can_manage`]). The accounts it may read
    /// (`allowedIntegrations`) are told to everyone who sees it.
    #[serde(flatten)]
    pub agent: Agent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_name: Option<String>,
    /// The most the person was granted on it, by name or as one of
    /// everyone. An admin may keep an agent they were granted nothing on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<GrantLevel>,
    /// Whether the person may start a chat with it and write to it: an
    /// admin too talks only to an agent they were given to use.
    pub can_chat: bool,
    /// Whether the person may change it and say who else may use it.
    pub can_manage: bool,
    /// Whether the person let it read their connected accounts.
    pub consented: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consented_at_ms: Option<i64>,
    /// Whether `allowedIntegrations` is the team's word: it is for
    /// everyone the team shows the agent to.
    pub integrations_known: bool,
    /// The apps the person's yes is for, of the ones the agent may read
    /// now. A yes is for the apps it was given for and no other.
    #[serde(default)]
    pub consented_apps: Vec<String>,
    /// The apps the agent may read that the person's yes isn't for: all of
    /// them until they said yes, and then what the agent was given since.
    /// Empty for an agent they may not use.
    #[serde(default)]
    pub unconsented_apps: Vec<String>,
    /// Voice calls with a team's agent: never, so far.
    pub can_call: bool,
    /// The person's chats with it and what was started from them, each
    /// thread together with its own chat first, the newest thread first.
    #[serde(default)]
    pub chats: Vec<TeamChat>,
    /// The agent's home is no device of the team's (removed, or never one):
    /// nothing would answer a chat with it, so none is started
    /// ([`Self::can_chat`] is false) until who keeps it moves it.
    #[serde(default)]
    pub home_missing: bool,
}

/// One of the team's own devices as the edge keeps it: enrolled, or still
/// expected. Only an admin is told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamDeviceRecord {
    pub device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The admin who added it, by their id.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub added_by: String,
    /// Whether it traded its line and holds a key. Until then it is only
    /// expected.
    #[serde(default)]
    pub enrolled: bool,
    /// Milliseconds since the epoch.
    #[serde(default)]
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enrolled_at: Option<i64>,
}

/// A team's device just added: its record, and the line it enrolls with
/// (`wavex login --code`, or `WAVEX_RUNNER_ENROLL`). Shown once, good once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddedTeamDevice {
    #[serde(flatten)]
    pub device: TeamDeviceRecord,
    pub enroll: String,
    /// Milliseconds since the epoch.
    pub expires_at: i64,
}

/// One person of the organization, as the edge lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamMemberInfo {
    /// Their membership in the organization: what the account pages name
    /// them by. Not what a grant names them by ([`Self::member_id`]).
    pub id: String,
    /// What a grant and a chat name them by, where the edge says it.
    #[serde(default, alias = "userId", skip_serializing_if = "Option::is_none")]
    pub member_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Whether this is the person asking.
    #[serde(default)]
    pub you: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joined_at: Option<String>,
}

/// The team of the organization the person is signed in to, as this device
/// keeps it: apart from the person's own registry, and never in its lists.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamState {
    /// Empty where this device keeps no team ([`TeamAccess::NoTeam`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub org_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub member_id: String,
    pub revision: u64,
    pub access: TeamAccess,
    /// Whether the team's registry was heard from since this start. Until
    /// then this is what the device last kept of it.
    pub synced: bool,
    /// The organization's name as the person's sign-in lists it
    /// (`/auth/orgs`), where it has one apart from its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org_name: Option<String>,
    pub role: TeamRole,
    #[serde(default)]
    pub agents: Vec<TeamAgent>,
    #[serde(default)]
    pub groups: Vec<AgentGroup>,
    /// The team's devices the person is told of: where the agents they may
    /// see run, and for an admin every one that signed in.
    #[serde(default)]
    pub devices: Vec<Device>,
    /// The team's devices as the edge keeps them, those still expected
    /// among them. Empty for who is no admin.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub device_records: Vec<TeamDeviceRecord>,
    /// Who may do what with which agent, as far as the person is told: all
    /// of it for an admin, their own and everyone's otherwise, and an
    /// agent's whole list where they keep it.
    #[serde(default)]
    pub grants: Vec<AgentGrant>,
    /// What the chats in `agents` are doing.
    #[serde(default)]
    pub sessions: Vec<Session>,
    /// The devices of `devices` heard from just now, by the same measure a
    /// person's own devices count as reachable. One that isn't here may
    /// still be up: the team says so only while this device listens.
    #[serde(default)]
    pub live_devices: Vec<String>,
}

impl TeamState {
    pub fn agent(&self, agent_id: &str) -> Option<&TeamAgent> {
        self.agents.iter().find(|agent| agent.agent.id == agent_id)
    }

    pub fn chat(&self, chat_id: &str) -> Option<&TeamChat> {
        self.agents.iter().flat_map(|agent| &agent.chats).find(|chat| chat.chat.id == chat_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_team_reads_as_its_rows_with_what_the_person_may_do() {
        let state: TeamState = serde_json::from_value(json!({
            "orgId": "org_1",
            "memberId": "bob",
            "revision": 3,
            "access": { "state": "member" },
            "synced": true,
            "role": "admin",
            "agents": [{
                "id": "research",
                "name": "Research",
                "homeDeviceId": "tdev-1",
                "createdAt": "2026-01-01T00:00:00Z",
                "right": "use",
                "canChat": true,
                "canManage": true,
                "consented": false,
                "integrationsKnown": true,
                "canCall": false,
                "chats": [{
                    "id": "c1",
                    "deviceId": "tdev-1",
                    "archived": false,
                    "createdAt": "2026-01-01T00:00:00Z",
                    "agentId": "research",
                    "memberId": "bob",
                    "threadId": "c1",
                    "readOnly": false,
                    "memberName": "Bob",
                }],
            }],
        }))
        .unwrap();
        assert_eq!(state.role, TeamRole::Admin);
        assert_eq!(state.access, TeamAccess::Member);
        let agent = state.agent("research").unwrap();
        assert_eq!((agent.agent.home_device_id.as_str(), agent.right), ("tdev-1", Some(GrantLevel::Use)));
        // What a newer engine adds is empty where an older one said nothing.
        assert!(agent.consented_apps.is_empty() && agent.unconsented_apps.is_empty() && state.live_devices.is_empty());
        let chat = state.chat("c1").unwrap();
        assert_eq!((chat.thread_id.as_str(), chat.chat.member_id.as_deref()), ("c1", Some("bob")));
        // Said again, a chat's row and what the team adds to it are one object.
        let said = serde_json::to_value(&state).unwrap();
        assert_eq!(said["agents"][0]["chats"][0]["threadId"], "c1");
        assert_eq!(said["agents"][0]["chats"][0]["deviceId"], "tdev-1");
        assert_eq!(said["agents"][0]["name"], "Research");
    }

    #[test]
    fn being_closed_out_says_why_and_no_team_says_nothing() {
        let closed = TeamAccess::ClosedOut { reason: "You are no longer in this team.".into() };
        assert_eq!(
            serde_json::to_value(&closed).unwrap(),
            json!({ "state": "closedOut", "reason": "You are no longer in this team." })
        );
        assert_eq!(serde_json::to_value(TeamAccess::NoTeam).unwrap(), json!({ "state": "noTeam" }));
        let none = serde_json::to_value(TeamState::default()).unwrap();
        assert_eq!(none["access"], json!({ "state": "noTeam" }));
        assert!(none.get("orgId").is_none() && none.get("deviceRecords").is_none());
        assert_eq!(none["role"], "member");
    }

    #[test]
    fn a_member_is_read_as_the_edge_lists_them() {
        let member: TeamMemberInfo = serde_json::from_value(json!({
            "id": "om_1", "name": "Ana", "email": null, "role": "admin", "you": true,
            "avatar": null, "title": null, "username": null, "joinedAt": "2026-01-01T00:00:00Z",
        }))
        .unwrap();
        assert_eq!((member.id.as_str(), member.member_id.as_deref(), member.you), ("om_1", None, true));
        // An edge that says whom a grant would name is read for it.
        let named: TeamMemberInfo = serde_json::from_value(json!({ "id": "om_2", "userId": "user_2" })).unwrap();
        assert_eq!(named.member_id.as_deref(), Some("user_2"));
        assert_eq!(serde_json::to_value(&named).unwrap(), json!({ "id": "om_2", "memberId": "user_2", "you": false }));
    }
}
