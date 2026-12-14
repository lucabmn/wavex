//! The demo's team: an organization the person is a member of, beside
//! their own account. Four of its agents are theirs to know. One they may
//! use: they let it read two of their connected accounts and not yet the
//! third it was given since, have a chat with it, and it started one more
//! from that chat. One they may only see. One they may use runs on a
//! machine that isn't there just now. And one they keep was put away: its
//! chat stays to read.
//!
//! The rows are what the team's room would send this member: of a chat
//! only what a list shows, no instructions of an agent they don't keep,
//! and each chat saying whose it is.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde_json::json;
use wavex_doc::{DocError, RegistryDoc, RegistryRow};
use wavex_proto::team::{self, EVERYONE};
use wavex_proto::{Agent, AgentPlace, Chat, Device, GrantLevel, Session, SessionStatus, SpaceIcon};

use super::fixtures::{DAY, HOUR, MIN};
use crate::client::ms;
use crate::team::{Consent, TeamState, as_a_member_reads};

pub(crate) const ORG: &str = "org-harbor";
pub(crate) const ORG_NAME: &str = "Harbor Studio";
/// Who the demo's person is to the team.
pub(crate) const MEMBER: &str = "demo";
pub(crate) const MEMBER_NAME: &str = "Robin Vale";
/// The team's own machine, which its agents run on.
pub(crate) const HOST: &str = "tdev-harbor-1";

/// A second machine of the team's, which isn't heard from: what runs on
/// it reads as not reachable.
pub(crate) const HOST_AWAY: &str = "tdev-harbor-2";

/// May be used, and was let read the member's connected accounts: two of
/// the three apps it may read now, the third was given to it since.
pub(crate) const MARLOW: &str = "team-marlow";
/// May only be seen.
pub(crate) const PIKE: &str = "team-pike";
/// May be used, and runs on the machine that isn't there.
pub(crate) const SABLE: &str = "team-sable";
/// Kept by the member, and put away: nobody starts a chat with it.
pub(crate) const FINCH: &str = "team-finch";

/// The apps Marlow may read, and the ones the member's yes is for.
pub(crate) const MARLOW_APPS: [&str; 3] = ["github", "linear", "notion"];
pub(crate) const MARLOW_CONSENTED: [&str; 2] = ["github", "linear"];

pub(crate) const NOTES_CHAT: &str = "team-chat-notes";
/// Started by Marlow from the notes chat: read, not written to.
pub(crate) const CHANGES_CHAT: &str = "team-chat-changes";
/// The member's chat with Finch from before it was put away: read, not
/// written to.
pub(crate) const HANDBOOK_CHAT: &str = "team-chat-handbook";

fn agent(id: &str, name: &str, emoji: &str, hue: &str, role: &str, age: i64, now: i64) -> Agent {
    Agent {
        id: id.into(),
        name: name.into(),
        icon: Some(SpaceIcon { emoji: Some(emoji.into()), image: None, hue: Some(hue.into()) }),
        role: Some(role.into()),
        group_id: None,
        chief: false,
        instructions: String::new(),
        config: None,
        home_device_id: HOST.into(),
        run_device_id: None,
        place: AgentPlace::Host,
        voice: None,
        allowed_servers: None,
        allowed_integrations: None,
        main_chat_id: None,
        archived: false,
        created_at: ms(now - age),
    }
}

fn device(id: &str, name: &str, seen_ago: i64, capabilities: Vec<String>, now: i64) -> Device {
    Device {
        id: id.into(),
        name: name.into(),
        platform: "linux".into(),
        last_seen_at: Some(ms(now - seen_ago)),
        created_at: Some(ms(now - 20 * DAY)),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        cursor_sdk_version: None,
        capabilities,
        placement: Default::default(),
    }
}

fn chat(id: &str, title: &str, preview: &str, parent: Option<&str>, last_ago: i64, age: i64, now: i64) -> Chat {
    Chat {
        id: id.into(),
        device_id: HOST.into(),
        title: Some(title.into()),
        archived: false,
        cwd: None,
        branch: None,
        checkout_id: None,
        source_context: None,
        config: None,
        last_message_preview: Some(preview.into()),
        last_message_at: Some(ms(now - last_ago)),
        created_at: ms(now - age),
        harness_session_id: None,
        harness_session_cwd: None,
        harness_session_harness: None,
        parent_chat_id: parent.map(str::to_owned),
        child_kind: None,
        space_id: None,
        last_seen_at: Some(ms(now)),
        room_gen: Some(2),
        sleep: None,
        agent_id: Some(MARLOW.into()),
        task: None,
        member_id: None,
    }
}

fn session(chat_id: &str, ago: i64, now: i64) -> Session {
    Session {
        last_completed_turn: Some("turn-1".into()),
        last_turn_outcome: None,
        terminal_activity: None,
        running_subagents: 0,
        background_tasks: Vec::new(),
        chat_id: chat_id.into(),
        device_id: HOST.into(),
        status: SessionStatus::Idle,
        started_at: None,
        updated_at: ms(now - ago),
        waiting: None,
        blocked_on_wait: false,
    }
}

fn invalid(error: wavex_doc::SaveAgentError) -> DocError {
    DocError::Schema(error.to_string())
}

/// The team as its room has it for this member.
fn rows(capabilities: Vec<String>, now: i64) -> Result<Vec<RegistryRow>, DocError> {
    // Written as the team's own machine writes them.
    let mut host = RegistryDoc::new(HOST);
    host.upsert_device(&device(HOST, "harbor-1", 0, capabilities.clone(), now))?;
    host.upsert_device(&device(HOST_AWAY, "harbor-2", 3 * DAY, capabilities, now))?;
    let marlow = Agent {
        allowed_integrations: Some(MARLOW_APPS.map(str::to_owned).to_vec()),
        ..agent(MARLOW, "Marlow", "📝", "teal", "Release notes", 14 * DAY, now)
    };
    host.save_agent(marlow).map_err(invalid)?;
    host.save_agent(agent(PIKE, "Pike", "🚨", "rose", "On-call inbox", 9 * DAY, now)).map_err(invalid)?;
    let sable = Agent {
        home_device_id: HOST_AWAY.into(),
        ..agent(SABLE, "Sable", "🧪", "amber", "Nightly test runs", 5 * DAY, now)
    };
    host.save_agent(sable).map_err(invalid)?;
    let finch = Agent {
        instructions: "Keep the team handbook short and current.".into(),
        ..agent(FINCH, "Finch", "📚", "slate", "Team handbook", 18 * DAY, now)
    };
    host.save_agent(finch).map_err(invalid)?;
    host.set_agent_grant(MARLOW, MEMBER, GrantLevel::Use, ms(now - 6 * DAY))?;
    host.set_agent_grant(PIKE, EVERYONE, GrantLevel::See, ms(now - 9 * DAY))?;
    host.set_agent_grant(SABLE, MEMBER, GrantLevel::Use, ms(now - 4 * DAY))?;
    host.set_agent_grant(FINCH, MEMBER, GrantLevel::Manage, ms(now - 18 * DAY))?;
    host.upsert_chat(&chat(
        NOTES_CHAT,
        "Release notes for 3.0",
        "Draft is ready: three headline changes and the fixes below them.",
        None,
        40 * MIN,
        2 * DAY,
        now,
    ))?;
    host.upsert_chat(&chat(
        CHANGES_CHAT,
        "Collect merged changes",
        "Found 41 merged changes since 2.1; grouped by area.",
        Some(NOTES_CHAT),
        HOUR,
        2 * DAY - 5 * MIN,
        now,
    ))?;
    host.upsert_chat(&chat(
        HANDBOOK_CHAT,
        "Handbook: time off",
        "Updated the time-off page and linked it from the first-week checklist.",
        None,
        6 * DAY,
        12 * DAY,
        now,
    ))?;
    // Which agent a chat is with is said apart from the chat itself.
    host.set_chat_agent(NOTES_CHAT, Some(MARLOW))?;
    host.set_chat_agent(CHANGES_CHAT, Some(MARLOW))?;
    host.set_chat_agent(HANDBOOK_CHAT, Some(FINCH))?;
    host.upsert_session(&session(NOTES_CHAT, 40 * MIN, now))?;
    host.upsert_session(&session(CHANGES_CHAT, HOUR, now))?;
    host.upsert_session(&session(HANDBOOK_CHAT, 6 * DAY, now))?;
    // Put away after the member's chat with it.
    host.set_agent_archived(FINCH, true);
    let grants = host.read_agent_grants();
    let mut rows: HashMap<(String, String), RegistryRow> = HashMap::new();
    for batch in host.take_pushable() {
        for op in &batch.ops {
            let key = (op.kind.clone(), op.id.clone());
            if let (Some(mut row), _) = wavex_doc::apply_op(rows.get(&key), op) {
                row.seq = 1;
                rows.insert(key, row);
            }
        }
    }
    let mut rows: Vec<RegistryRow> = rows.into_values().collect();
    for row in rows.iter_mut().filter(|row| row.kind == "chats") {
        // Whose a chat is, is the room's to say: of the member's own chat,
        // and of the one started from it.
        let clock = row.clocks.values().max().cloned().unwrap_or_default();
        for (key, value) in [("memberId", MEMBER), ("memberName", MEMBER_NAME)] {
            row.fields.insert(key.into(), json!(value));
            row.clocks.insert(key.into(), clock.clone());
        }
    }
    rows.sort_by(|a, b| (&a.kind, &a.id).cmp(&(&b.kind, &b.id)));
    Ok(rows
        .into_iter()
        .map(|row| {
            // All of an agent's row is sent only to who keeps the agent.
            let keeps = row.kind == "agents" && team::may_manage(team::effective_level(&grants, &row.id, MEMBER));
            as_a_member_reads(row, keeps)
        })
        .collect())
}

pub(crate) fn team(self_id: &str, capabilities: Vec<String>, now: i64) -> Result<Arc<TeamState>, DocError> {
    // A yes from before Marlow was given its third app: that one is open.
    let yes = Consent { at: now - 2 * DAY, apps: Some(MARLOW_CONSENTED.map(str::to_owned).to_vec()) };
    let consents = BTreeMap::from([(MARLOW.to_owned(), yes)]);
    Ok(TeamState::demo(ORG, ORG_NAME, MEMBER, MEMBER_NAME, self_id, rows(capabilities, now)?, consents))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_teams_rows_read_as_a_member_is_sent_them() {
        let rows = rows(Vec::new(), crate::now_ms()).unwrap();
        // What the edge sends a member of each row (`memberRow` in
        // `edge/src/registry-member.ts`).
        let seen_of_a_chat = [
            "id", "title", "archived", "createdAt", "agentId", "deviceId", "parentChatId", "childKind", "memberId",
            "memberName", "roomGen", "lastMessageAt", "lastMessagePreview", "lastSeenAt", "sleepUntil", "sleptAt",
            "sleepWokeAt", "taskNeeds",
        ];
        let seen_of_a_session = [
            "chatId", "deviceId", "status", "updatedAt", "startedAt", "lastTurnOutcome", "lastCompletedTurn",
            "runningSubagents", "blockedOnWait", "waiting",
        ];
        for row in &rows {
            let seen: Option<&[&str]> = match row.kind.as_str() {
                "chats" => Some(&seen_of_a_chat),
                "sessions" => Some(&seen_of_a_session),
                _ => None,
            };
            for key in row.fields.keys() {
                assert!(
                    seen.is_none_or(|seen| seen.contains(&key.as_str())),
                    "{} {} carries {key}",
                    row.kind,
                    row.id
                );
            }
            // How an agent is told to work is for who keeps it; the apps it
            // may read are for everyone it is shown to.
            if row.kind == "agents" && row.id != FINCH {
                for kept in ["instructions", "config", "allowedServers"] {
                    assert!(!row.fields.contains_key(kept), "{} carries {kept}", row.id);
                }
            }
        }
        let field = |id: &str, key: &str| {
            rows.iter().find(|row| row.kind == "agents" && row.id == id).and_then(|row| row.fields.get(key)).cloned()
        };
        assert_eq!(field(MARLOW, "allowedIntegrations"), Some(json!(MARLOW_APPS)));
        assert!(field(FINCH, "instructions").is_some(), "who keeps an agent reads all of it");
        let mut doc = RegistryDoc::guest("phone", MEMBER);
        doc.apply_state(1, true, 0, rows.clone());
        let chats = doc.read_chats().unwrap();
        let mut ids: Vec<&str> = chats.iter().map(|chat| chat.id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, [CHANGES_CHAT, HANDBOOK_CHAT, NOTES_CHAT]);
        assert!(chats.iter().all(|chat| chat.member_id.as_deref() == Some(MEMBER)));
        // A member is sent no folder, no configuration and no project of a chat.
        assert!(chats.iter().all(|chat| chat.config.is_none() && chat.cwd.is_none() && chat.space_id.is_none()));
        assert_eq!(doc.read_sessions().unwrap().len(), 3);
        assert_eq!(doc.member_level(MARLOW, MEMBER), Some(GrantLevel::Use));
        assert_eq!(doc.member_level(PIKE, MEMBER), Some(GrantLevel::See));
        assert_eq!(doc.member_level(SABLE, MEMBER), Some(GrantLevel::Use));
        // Put away: no one's to use, whatever they were granted.
        assert_eq!(doc.member_level(FINCH, MEMBER), None);
        assert_eq!(doc.chat_member_name(NOTES_CHAT).as_deref(), Some(MEMBER_NAME));
    }
}
