//! A team's agents and who may do what with them.
//!
//! A team's rooms have one owner like anyone's: the team itself,
//! `team-{org}`. Its devices sign in as it and keep its registry whole; its
//! members come in as guests and read the part of it they were granted. Who
//! may do what with an agent is one `agentGrants` row per agent and member.
//!
//! Every name and format here is the edge's (`edge/src/team.ts`,
//! `edge/src/registry-member.ts`, `AGENT_GRANT_FIELDS` in
//! `edge/src/registry-core.ts`), which is what decides; this side only reads
//! what the edge would and never asks for more than it gives.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// A device that keeps a team's registry beside the person's own and runs
/// or reaches the team's agents advertises it.
pub const TEAM_AGENTS_CAPABILITY: &str = "team-agents-v1";

/// How the id a team owns its rooms under starts. No person's token carries
/// an id of this shape.
pub const TEAM_OWNER_PREFIX: &str = "team-";

/// The owner of the team's registry, chats and blobs.
pub fn team_owner(org_id: &str) -> String {
    format!("{TEAM_OWNER_PREFIX}{org_id}")
}

pub fn is_team_owner(user_id: &str) -> bool {
    user_id.starts_with(TEAM_OWNER_PREFIX)
}

/// The organization a team's owner id is for.
pub fn team_org(owner: &str) -> Option<&str> {
    owner.strip_prefix(TEAM_OWNER_PREFIX).filter(|org| !org.is_empty())
}

/// Whom a grant names when it is for every member of the team.
pub const EVERYONE: &str = "everyone";

pub const MAX_MEMBER_ID_BYTES: usize = 120;

/// The ids a member may have: what a chat room takes for a guest, and never
/// the name that means all of them.
pub fn is_member_id(user_id: &str) -> bool {
    !user_id.is_empty()
        && user_id.len() <= MAX_MEMBER_ID_BYTES
        && user_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && user_id != EVERYONE
}

/// What a member may do with one of the team's agents. Each level holds the
/// ones before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GrantLevel {
    /// Know it is there.
    See,
    /// Talk to it, in a chat of their own.
    Use,
    /// Change it, and say who else may use it.
    Manage,
}

impl GrantLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            GrantLevel::See => "see",
            GrantLevel::Use => "use",
            GrantLevel::Manage => "manage",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "see" => Some(GrantLevel::See),
            "use" => Some(GrantLevel::Use),
            "manage" => Some(GrantLevel::Manage),
            _ => None,
        }
    }

    /// Whether a member granted this may do what `need` asks for.
    pub fn allows(self, need: GrantLevel) -> bool {
        self >= need
    }
}

/// A level a newer build named grants nothing here, as it grants nothing at
/// the edge (`isGrantLevel`): read as the least it would show an agent the
/// edge never sends, and read as anything more it would be a right nobody
/// gave.
pub fn lenient_grant_level<'de, D>(deserializer: D) -> Result<Option<GrantLevel>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.as_ref().and_then(serde_json::Value::as_str).and_then(GrantLevel::parse))
}

/// One row of `agentGrants`: what `member_id` (or [`EVERYONE`]) may do with
/// `agent_id`. The row's id says both ([`grant_id`]), and that is what the
/// edge reads them from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentGrant {
    pub agent_id: String,
    pub member_id: String,
    /// `None` where the row names a level this build doesn't know: it
    /// grants nothing ([`lenient_grant_level`]).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient_grant_level")]
    pub level: Option<GrantLevel>,
    #[serde(default, with = "chrono::serde::ts_milliseconds")]
    pub created_at: DateTime<Utc>,
}

impl AgentGrant {
    pub fn id(&self) -> String {
        grant_id(&self.agent_id, &self.member_id)
    }

    /// Whether the grant counts for `member_id`: theirs, or everyone's.
    pub fn is_for(&self, member_id: &str) -> bool {
        self.member_id == member_id || self.member_id == EVERYONE
    }
}

/// The id of the row that grants `member_id` something on `agent_id`.
pub fn grant_id(agent_id: &str, member_id: &str) -> String {
    format!("{agent_id}.{member_id}")
}

/// The agent and the member a grant's row is named for, the member last: an
/// agent's id may hold a dot, a member's never does.
pub fn parse_grant_id(id: &str) -> Option<(&str, &str)> {
    let dot = id.rfind('.').filter(|dot| *dot > 0)?;
    let member_id = &id[dot + 1..];
    (member_id == EVERYONE || is_member_id(member_id)).then_some((&id[..dot], member_id))
}

/// Why a grant can't be written as named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantError {
    AgentId,
    MemberId,
}

impl GrantError {
    pub fn message(self) -> &'static str {
        match self {
            GrantError::AgentId => "A grant names an agent by an id of 1 to 64 letters, digits, '-', '_', '.', ':', '@' or '/'",
            GrantError::MemberId => "A grant names a member of the team, or everyone",
        }
    }
}

impl std::fmt::Display for GrantError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for GrantError {}

pub const MAX_GRANT_AGENT_ID_BYTES: usize = 64;

/// The id of the grant's row where the edge would take it: the agent's id
/// within what the row holds and a row id may spell, the member's one a
/// member may have.
pub fn checked_grant_id(agent_id: &str, member_id: &str) -> Result<String, GrantError> {
    let spelled = |b: u8| b.is_ascii_alphanumeric() || b"_.:@/-".contains(&b);
    if agent_id.is_empty() || agent_id.len() > MAX_GRANT_AGENT_ID_BYTES || !agent_id.bytes().all(spelled) {
        return Err(GrantError::AgentId);
    }
    if member_id != EVERYONE && !is_member_id(member_id) {
        return Err(GrantError::MemberId);
    }
    Ok(grant_id(agent_id, member_id))
}

/// The most `member_id` was granted on `agent_id`: by name or as one of
/// everyone, whichever is more. `None` is no right at all.
///
/// The grants alone say this. Whether the agent is still there, and that an
/// admin keeps every agent whatever they were granted, is for who asks: at
/// the edge an admin too talks only to an agent they were given to use.
pub fn effective_level<'a>(
    grants: impl IntoIterator<Item = &'a AgentGrant>,
    agent_id: &str,
    member_id: &str,
) -> Option<GrantLevel> {
    grants
        .into_iter()
        .filter(|grant| grant.agent_id == agent_id && grant.is_for(member_id))
        .filter_map(|grant| grant.level)
        .max()
}

/// Whether what a member was granted ([`effective_level`]) holds `need`.
pub fn at_least(level: Option<GrantLevel>, need: GrantLevel) -> bool {
    level.is_some_and(|level| level.allows(need))
}

pub fn may_see(level: Option<GrantLevel>) -> bool {
    at_least(level, GrantLevel::See)
}

pub fn may_use(level: Option<GrantLevel>) -> bool {
    at_least(level, GrantLevel::Use)
}

pub fn may_manage(level: Option<GrantLevel>) -> bool {
    at_least(level, GrantLevel::Manage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn grant(agent: &str, member: &str, level: &str) -> AgentGrant {
        serde_json::from_value(json!({ "agentId": agent, "memberId": member, "level": level })).unwrap()
    }

    #[test]
    fn a_teams_owner_is_named_for_its_organization_and_read_back() {
        assert_eq!(team_owner("org_01H"), "team-org_01H");
        assert!(is_team_owner("team-org_01H"));
        assert!(!is_team_owner("user_01H") && !is_team_owner("Team-org"));
        assert_eq!(team_org("team-org_01H"), Some("org_01H"));
        assert_eq!(team_org(&team_owner("a-b")), Some("a-b"));
        assert_eq!(team_org("team-"), None);
        assert_eq!(team_org("user_01H"), None);
    }

    #[test]
    fn a_member_id_is_what_a_room_takes_and_never_everyone() {
        assert!(is_member_id("user_01H") && is_member_id("a-b_C9"));
        assert!(is_member_id(&"a".repeat(120)) && !is_member_id(&"a".repeat(121)));
        for id in ["", "everyone", "a b", "bob@x", "a.b", "ü"] {
            assert!(!is_member_id(id), "{id}");
        }
    }

    #[test]
    fn a_grants_name_says_its_agent_and_its_member_the_member_last() {
        assert_eq!(grant_id("research", "bob"), "research.bob");
        assert_eq!(parse_grant_id("research.bob"), Some(("research", "bob")));
        assert_eq!(parse_grant_id("ag.v2.user_01H"), Some(("ag.v2", "user_01H")));
        assert_eq!(parse_grant_id("research.everyone"), Some(("research", EVERYONE)));
        for id in ["research", ".bob", "research.", "research.a b", "research.bob@x", ""] {
            assert_eq!(parse_grant_id(id), None, "{id}");
        }
        let id = grant_id("ag.v2", "user_01H");
        assert_eq!(parse_grant_id(&id), Some(("ag.v2", "user_01H")));
    }

    #[test]
    fn a_grant_is_only_written_under_a_name_the_edge_takes() {
        assert_eq!(checked_grant_id("research", "bob").as_deref(), Ok("research.bob"));
        assert_eq!(checked_grant_id("research", EVERYONE).as_deref(), Ok("research.everyone"));
        assert_eq!(checked_grant_id(&"a".repeat(64), "bob").map(|id| id.len()), Ok(68));
        for agent in ["", "a b", "ü", &"a".repeat(65)] {
            assert_eq!(checked_grant_id(agent, "bob"), Err(GrantError::AgentId), "{agent}");
        }
        for member in ["", "a.b", "bob@x", &"a".repeat(121)] {
            assert_eq!(checked_grant_id("research", member), Err(GrantError::MemberId), "{member}");
        }
    }

    #[test]
    fn levels_are_ordered_and_each_holds_the_ones_before_it() {
        assert!(GrantLevel::See < GrantLevel::Use && GrantLevel::Use < GrantLevel::Manage);
        assert!(GrantLevel::Manage.allows(GrantLevel::See) && GrantLevel::Manage.allows(GrantLevel::Manage));
        assert!(GrantLevel::Use.allows(GrantLevel::Use) && !GrantLevel::Use.allows(GrantLevel::Manage));
        assert!(!GrantLevel::See.allows(GrantLevel::Use));
        assert!(may_see(Some(GrantLevel::See)) && !may_use(Some(GrantLevel::See)));
        assert!(may_use(Some(GrantLevel::Use)) && !may_manage(Some(GrantLevel::Use)));
        assert!(may_manage(Some(GrantLevel::Manage)));
        assert!(!may_see(None) && !may_use(None) && !may_manage(None));
        // No right at all is less than the least of them.
        assert!(None < Some(GrantLevel::See));
    }

    #[test]
    fn a_level_and_a_grant_round_trip_as_the_edge_writes_them() {
        for (level, name) in [(GrantLevel::See, "see"), (GrantLevel::Use, "use"), (GrantLevel::Manage, "manage")] {
            assert_eq!(serde_json::to_value(level).unwrap(), json!(name));
            assert_eq!(serde_json::from_value::<GrantLevel>(json!(name)).unwrap(), level);
            assert_eq!(GrantLevel::parse(name), Some(level));
            assert_eq!(level.as_str(), name);
        }
        let row = json!({ "agentId": "research", "memberId": "user_01H", "level": "use", "createdAt": 1_700_000_000_000i64 });
        let grant: AgentGrant = serde_json::from_value(row.clone()).unwrap();
        assert_eq!(grant.level, Some(GrantLevel::Use));
        assert_eq!(grant.created_at.timestamp_millis(), 1_700_000_000_000);
        assert_eq!(grant.id(), "research.user_01H");
        assert_eq!(serde_json::to_value(&grant).unwrap(), row);
        // A row the edge wrote with nothing but its level.
        let bare: AgentGrant = serde_json::from_value(json!({ "agentId": "research", "memberId": "everyone", "level": "see" })).unwrap();
        assert_eq!(bare.level, Some(GrantLevel::See));
        assert_eq!(bare.created_at, DateTime::UNIX_EPOCH);
    }

    #[test]
    fn a_level_this_build_does_not_know_grants_nothing() {
        for level in [json!("owner"), json!("MANAGE"), json!(3), json!(true), json!(null), json!({ "level": "manage" })] {
            let grant: AgentGrant =
                serde_json::from_value(json!({ "agentId": "finance", "memberId": "bob", "level": level })).unwrap();
            assert_eq!(grant.level, None, "{level}");
            assert_eq!(effective_level([&grant], "finance", "bob"), None);
            assert!(!may_see(effective_level([&grant], "finance", "bob")));
            // Said again, it still names no level.
            assert!(serde_json::to_value(&grant).unwrap().get("level").is_none());
        }
        assert_eq!(GrantLevel::parse("owner"), None);
        assert!(serde_json::from_value::<GrantLevel>(json!("owner")).is_err());
        // Beside one that is known, it takes nothing away and adds nothing.
        let grants = [grant("finance", "bob", "owner"), grant("finance", "everyone", "see")];
        assert_eq!(effective_level(&grants, "finance", "bob"), Some(GrantLevel::See));
    }

    #[test]
    fn the_capability_is_named_and_not_offered_yet() {
        assert_eq!(crate::capabilities::TEAM_AGENTS_V1, "team-agents-v1");
        assert!(!crate::capabilities::CURRENT.contains(&TEAM_AGENTS_CAPABILITY));
    }

    #[test]
    fn a_chat_reads_whose_it_is_and_says_nothing_where_it_is_no_ones() {
        let row = json!({
            "id": "chat-1",
            "deviceId": "tdev-1",
            "archived": false,
            "createdAt": "2026-01-01T00:00:00Z",
            "agentId": "research",
        });
        let plain: crate::Chat = serde_json::from_value(row.clone()).unwrap();
        assert_eq!(plain.member_id, None);
        assert!(serde_json::to_value(&plain).unwrap().get("memberId").is_none());
        let mut stamped = row;
        stamped["memberId"] = json!("user_01H");
        let theirs: crate::Chat = serde_json::from_value(stamped).unwrap();
        assert_eq!(theirs.member_id.as_deref(), Some("user_01H"));
        assert_eq!(serde_json::to_value(&theirs).unwrap()["memberId"], json!("user_01H"));
    }

    #[test]
    fn a_member_has_the_most_they_or_everyone_were_granted_on_an_agent() {
        let grants = [
            grant("research", "everyone", "see"),
            grant("research", "bob", "use"),
            grant("finance", "alice", "manage"),
            grant("desk", "everyone", "use"),
            grant("desk", "bob", "see"),
        ];
        assert_eq!(effective_level(&grants, "research", "bob"), Some(GrantLevel::Use));
        assert_eq!(effective_level(&grants, "research", "carol"), Some(GrantLevel::See));
        assert_eq!(effective_level(&grants, "finance", "bob"), None);
        assert_eq!(effective_level(&grants, "finance", "alice"), Some(GrantLevel::Manage));
        // Everyone's grant is theirs too where it is the larger one.
        assert_eq!(effective_level(&grants, "desk", "bob"), Some(GrantLevel::Use));
        assert_eq!(effective_level(&grants, "nowhere", "bob"), None);
        assert!(may_use(effective_level(&grants, "research", "bob")));
        assert!(!may_use(effective_level(&grants, "research", "carol")));
        assert!(may_manage(effective_level(&grants, "finance", "alice")));
        assert!(!may_manage(effective_level(&grants, "research", "bob")));
    }
}
