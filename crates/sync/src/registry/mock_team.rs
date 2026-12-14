//! A team's registry room as its members meet it, for tests: what the edge
//! lets a member read and write there (`edge/src/registry-member.ts`,
//! `registry-room.ts`, `registry-consents.ts`), kept in this one place so
//! that the sync's tests and the client's fake edge ask the same room.
//!
//! A member reads a full state every time, of the agents they were granted
//! and of their own chats and the chats started from those; what they push
//! is taken write by write, and the ack says which it refused. A team's own
//! machine reads and writes as the edge lets a team's device
//! (`registry-runner.ts`, `hostedOpRefusal`): over a socket of its own
//! ([`MockTeamRegistry::machine_ws_url`]) or [`MockTeamRegistry::machine_push`].
//! What an admin sets up, and a machine whose rules a test doesn't ask
//! about, goes through [`MockTeamRegistry::host_push`], which refuses
//! nothing. Nothing here stands in for a login: who a member or a machine
//! is, is what the caller says.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

use wavex_doc::{OpKind, RegistryRow, RowOp, apply_op, encode_hlc};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the edge answers who is no longer in the team (`team-routes.ts`).
pub const LEFT_TEAM: &str = "You are no longer in this team.";

const EVERYONE: &str = "everyone";
/// What only who keeps an agent reads. Which apps it may read of a member's
/// accounts (`allowedIntegrations`) is read by everyone who sees it.
const KEPT_FIELDS: &[&str] = &["instructions", "config", "allowedServers"];

/// All a member is sent of a chat's row (`MEMBER_SEEN_CHAT_FIELDS`).
const MEMBER_SEEN_CHAT_FIELDS: &[&str] = &[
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

/// All a member is sent of what a chat of theirs is doing
/// (`MEMBER_SEEN_SESSION_FIELDS`): neither the commands left going on the
/// team's device nor what a terminal there reports (`terminalActivity`).
const MEMBER_SEEN_SESSION_FIELDS: &[&str] = &[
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

const DELETED_AGENT_REFUSAL: &str = "this team agent was deleted";
const USED_CHAT_REFUSAL: &str = "a chat's id is its first member's for good";
const HOMELESS_AGENT_REFUSAL: &str = "this agent's home is no device of the team's";
const UNKEPT_DEVICE_REFUSAL: &str = "an agent lives and runs on a device of the team's";
const UNSEEN_DEVICE_REFUSAL: &str = "who keeps an agent moves it only to a device they are told of";
const ANOTHER_DEVICES_REFUSAL: &str = "hosted by another device";
const UNDER_ANOTHERS_REFUSAL: &str = "a team's device starts a chat only under one it hosts";
const TEAM_DEVICE_PREFIX: &str = "tdev-";
const SERVER_DEVICE_PREFIX: &str = "srv-";

/// The close a member's socket gets when they left the team or their place
/// in it changed (`REACH_REVOKED`).
pub const REACH_REVOKED: u16 = 4403;

/// What the room knows beside its rows (`TeamFacts`).
#[derive(Default)]
struct Facts {
    /// The member each chat's id was first a chat of, for good.
    first_member: HashMap<String, String>,
    /// The team's own devices, once a test said which they are. Until then
    /// no agent's home is asked about, as before there was this rule.
    kept_devices: Option<HashSet<String>>,
}

impl Facts {
    fn kept(&self, device: &str) -> bool {
        self.kept_devices.as_ref().is_none_or(|kept| kept.contains(device))
    }
}

/// What a member does in a chat's room (`memberChatGate`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemberGate {
    /// The chat they opened, with an agent that is theirs to use: read,
    /// listened to and written.
    Writes,
    /// A chat started from theirs, or a room of a chat's that is not the
    /// chat's own: read and listened to, never written (`read_only_chat`).
    Listens,
    /// A chat whose agent was put away: read by one request at a time, no
    /// socket and no write (`agent_archived`).
    Reads,
    /// Not theirs, or no longer.
    Refused,
}
/// The room a member's new chat is kept in (`MEMBER_CHAT_ROOM_GEN`), said
/// by the room under a clock older than any device's (`ROOM_SAID`).
const MEMBER_CHAT_ROOM_GEN: u32 = 2;
const HOSTED_CHAT_FIELDS: &[&str] = &["agentId", "deviceId", "parentChatId"];
const MOVED_CHAT_REFUSAL: &str = "a chat is not moved into a member's thread";
/// The kinds a team's machine writes besides its own device row, and reads
/// besides the devices and the agents (`HOSTED_KINDS`).
const HOSTED_KINDS: &[&str] = &["chats", "spaces", "sessions"];
const CHILD_FIELDS: &[&str] = &["title", "archived"];
const STAMPED_CHAT_FIELDS: &[&str] = &["memberId", "memberName"];
const FIXED_CHAT_FIELDS: &[&str] = &["memberId", "memberName", "agentId", "deviceId", "parentChatId"];
const MEMBER_CHAT_FIELDS: &[&str] = &["title", "archived", "lastSeenAt", "sleepUntil", "sleptAt", "sleepWokeAt"];
const STARTED_CHAT_FIELDS: &[&str] = &["lastSeenAt"];
const NEW_CHAT_FIELDS: &[&str] = &["id", "agentId", "deviceId", "memberId", "createdAt"];
const STARTED_CHAT_REFUSAL: &str = "a chat started inside another is its host's";
/// A member's chat whose agent is there and theirs to use no more: theirs
/// to put away, bring back or delete, and nothing else said of it
/// (`NO_RIGHT_CHAT_REFUSAL`, `edge/src/registry-member.ts`).
pub const NO_RIGHT_CHAT_REFUSAL: &str =
    "this member may no longer use this chat's agent: the chat is theirs to put away or delete, and no more";
const MAX_PARENTS: usize = 16;

/// An HTTP answer that wasn't a success: its status and its body.
pub type Refused = (u16, String);

fn refused(status: u16, error: &str, message: &str) -> Refused {
    (status, json!({ "error": error, "message": message }).to_string())
}

fn rank(level: &str) -> Option<u8> {
    match level {
        "see" => Some(1),
        "use" => Some(2),
        "manage" => Some(3),
        _ => None,
    }
}

fn text<'a>(row: &'a RegistryRow, field: &str) -> Option<&'a str> {
    row.fields.get(field).and_then(Value::as_str).filter(|value| !value.is_empty())
}

fn is_member_id(id: &str) -> bool {
    (1..=120).contains(&id.len())
        && id != EVERYONE
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn parse_grant_id(id: &str) -> Option<(&str, &str)> {
    let dot = id.rfind('.').filter(|dot| *dot > 0)?;
    let member = &id[dot + 1..];
    (member == EVERYONE || is_member_id(member)).then_some((&id[..dot], member))
}

fn live_agent(row: Option<&RegistryRow>) -> bool {
    row.is_some_and(|row| !row.deleted && row.fields.get("archived") != Some(&Value::Bool(true)))
}

fn agent_host(agent: &RegistryRow) -> Option<&str> {
    text(agent, "runDeviceId").or_else(|| text(agent, "homeDeviceId"))
}

fn host_only(key: &str) -> bool {
    key == "cwd" || key.starts_with("harnessSession")
}

type Rows = HashMap<(String, String), RegistryRow>;

fn row<'a>(rows: &'a Rows, kind: &str, id: &str) -> Option<&'a RegistryRow> {
    rows.get(&(kind.to_owned(), id.to_owned()))
}

/// The member's chat a chat started from (`memberChat`).
fn member_chat<'a>(rows: &'a Rows, start: Option<&'a RegistryRow>) -> Option<&'a RegistryRow> {
    let mut at = start;
    let mut found: Option<&RegistryRow> = None;
    for _ in 0..=MAX_PARENTS {
        let Some(chat) = at.filter(|chat| !chat.deleted) else { break };
        let whose = text(chat, "memberId");
        if found.is_some_and(|found| whose != text(found, "memberId")) {
            break;
        }
        if whose.is_some() {
            found = Some(chat);
        }
        let Some(parent) = text(chat, "parentChatId") else { break };
        at = row(rows, "chats", parent);
    }
    found
}

/// What a member reaches (`memberView`).
struct View {
    member: String,
    admin: bool,
    /// The most they were given on each agent they still reach: one that
    /// is there and not put away, or one put away that they keep.
    levels: HashMap<String, u8>,
    /// Of those, the agents that are put away: kept, and used by nobody.
    shelved: HashSet<String>,
    groups: HashSet<String>,
    devices: HashSet<String>,
    chats: HashSet<String>,
    /// The agents a grant names for them, whatever became of the agent.
    granted: HashSet<String>,
    /// Every chat that was ever theirs, by the room's own record.
    had: HashSet<String>,
}

impl View {
    /// As one who is no admin, and with no record of what was theirs once.
    fn of(member: &str, rows: &Rows) -> Self {
        Self::seen(member, false, rows, &Facts::default())
    }

    fn seen(member: &str, admin: bool, rows: &Rows, facts: &Facts) -> Self {
        let mut levels: HashMap<String, u8> = HashMap::new();
        let mut granted = HashSet::new();
        for grant in rows.values().filter(|row| !row.deleted && row.kind == "agentGrants") {
            let Some((agent, whom)) = parse_grant_id(&grant.id) else { continue };
            let Some(level) = text(grant, "level").and_then(rank) else { continue };
            if whom != member && whom != EVERYONE {
                continue;
            }
            granted.insert(agent.to_owned());
            if !row(rows, "agents", agent).is_some_and(|agent| !agent.deleted) {
                continue;
            }
            let most = levels.entry(agent.to_owned()).or_insert(level);
            *most = (*most).max(level);
        }
        // An agent that was put away stays with who keeps it, and is gone
        // for everyone who was given less.
        let mut shelved = HashSet::new();
        levels.retain(|agent, level| {
            if live_agent(row(rows, "agents", agent)) {
                return true;
            }
            if *level >= 3 {
                shelved.insert(agent.clone());
            }
            *level >= 3
        });
        let mut groups = HashSet::new();
        let mut devices = HashSet::new();
        for agent in rows.values().filter(|row| !row.deleted && row.kind == "agents") {
            if !admin && !levels.contains_key(&agent.id) {
                continue;
            }
            groups.extend(text(agent, "groupId").map(str::to_owned));
            devices.extend(text(agent, "homeDeviceId").map(str::to_owned));
            devices.extend(text(agent, "runDeviceId").map(str::to_owned));
        }
        let chats = rows
            .values()
            .filter(|row| !row.deleted && row.kind == "chats")
            .filter(|chat| member_chat(rows, Some(chat)).and_then(|own| text(own, "memberId")) == Some(member))
            .map(|chat| chat.id.clone())
            .collect();
        let had = facts
            .first_member
            .iter()
            .filter(|(_, whose)| whose.as_str() == member)
            .map(|(chat, _)| chat.clone())
            .collect();
        Self { member: member.to_owned(), admin, levels, shelved, groups, devices, chats, granted, had }
    }

    fn at_least(&self, agent: &str, need: u8) -> bool {
        self.levels.get(agent).is_some_and(|level| *level >= need)
    }

    /// Whether the member may use the agent (`memberUses`): never one
    /// that is put away, whoever keeps it.
    fn uses(&self, agent: &str) -> bool {
        self.at_least(agent, 2) && !self.shelved.contains(agent)
    }

    /// `row` as the member may read it (`memberRow`).
    fn read(&self, row: &RegistryRow) -> Option<RegistryRow> {
        let without = |row: &RegistryRow, drop: &dyn Fn(&str) -> bool| {
            let mut out = row.clone();
            out.fields.retain(|key, _| !drop(key));
            out.clocks.retain(|key, _| !drop(key));
            out
        };
        // Only what is named is sent: a field a newer build adds is not.
        let only = |row: &RegistryRow, seen: &[&str]| without(row, &|key| !seen.contains(&key));
        match row.kind.as_str() {
            // That an agent is gone is told to who read of it, and to nobody
            // else that it ever was.
            "agents" if row.deleted => (self.admin || self.granted.contains(&row.id)).then(|| row.clone()),
            "agents" if self.admin || self.at_least(&row.id, 3) => Some(row.clone()),
            "agents" => self
                .levels
                .contains_key(&row.id)
                .then(|| without(row, &|key| KEPT_FIELDS.contains(&key))),
            "agentGroups" => (self.admin || self.groups.contains(&row.id)).then(|| row.clone()),
            "devices" => (self.admin || self.devices.contains(&row.id)).then(|| row.clone()),
            "agentGrants" if self.admin => Some(row.clone()),
            "agentGrants" => {
                let (agent, whom) = parse_grant_id(&row.id)?;
                (whom == self.member || whom == EVERYONE || self.at_least(agent, 3)).then(|| row.clone())
            }
            // A chat that went is told as gone to whose it was, and its id
            // to no colleague.
            "chats" | "sessions" if row.deleted => self.had.contains(&row.id).then(|| row.clone()),
            "chats" => self.chats.contains(&row.id).then(|| only(row, MEMBER_SEEN_CHAT_FIELDS)),
            "sessions" => self.chats.contains(&row.id).then(|| only(row, MEMBER_SEEN_SESSION_FIELDS)),
            _ => None,
        }
    }

    fn read_all<'a>(&self, rows: impl IntoIterator<Item = &'a RegistryRow>) -> Vec<RegistryRow> {
        let mut out: Vec<RegistryRow> = rows.into_iter().filter_map(|row| self.read(row)).collect();
        out.sort_by(|a, b| (&a.kind, &a.id).cmp(&(&b.kind, &b.id)));
        out
    }
}

fn moment(value: &Value) -> bool {
    value.as_i64().is_some_and(|n| n >= 0) || value.as_u64().is_some()
}

fn field_ok(key: &str, value: &Value) -> bool {
    match key {
        "title" | "id" | "agentId" | "deviceId" | "memberId" => value.is_string(),
        "archived" => value.is_boolean(),
        _ => moment(value),
    }
}

fn member_field_refusal(says: &[&str], key: &str, value: &Value) -> Option<String> {
    if !says.contains(&key) {
        return Some(format!("a member does not set a chat's {key}"));
    }
    (!value.is_null() && !field_ok(key, value)).then(|| format!("invalid chat field: {key}"))
}

/// Why the member may not make this change (`memberOpRefusal`).
fn member_op_refusal(view: &View, rows: &Rows, before: Option<&RegistryRow>, op: &RowOp, facts: &Facts) -> Option<String> {
    let live = before.filter(|row| !row.deleted);
    let none = BTreeMap::new();
    let set = op.set.as_ref().unwrap_or(&none);
    match op.kind.as_str() {
        "chats" => {
            if let Some(live) = live {
                if text(live, "memberId") != Some(view.member.as_str()) {
                    return Some("another member's chat".into());
                }
                let started = text(live, "parentChatId").is_some();
                if op.op == OpKind::Delete {
                    return started.then(|| STARTED_CHAT_REFUSAL.to_owned());
                }
                let says = if started { STARTED_CHAT_FIELDS } else { MEMBER_CHAT_FIELDS };
                let unused = !started
                    && text(live, "agentId")
                        .is_some_and(|agent| live_agent(row(rows, "agents", agent)) && !view.uses(agent));
                for (key, value) in set {
                    if live.fields.get(key).unwrap_or(&Value::Null) == value {
                        continue;
                    }
                    if !started && FIXED_CHAT_FIELDS.contains(&key.as_str()) {
                        return Some(format!("a chat keeps its {key}"));
                    }
                    if value.is_null() && host_only(key) {
                        continue;
                    }
                    if unused && key != "archived" {
                        return Some(NO_RIGHT_CHAT_REFUSAL.into());
                    }
                    if started && !says.contains(&key.as_str()) {
                        return Some(STARTED_CHAT_REFUSAL.into());
                    }
                    if let Some(refusal) = member_field_refusal(says, key, value) {
                        return Some(refusal);
                    }
                }
                return None;
            }
            if op.op == OpKind::Delete {
                return Some("no chat of this member's to delete".into());
            }
            if before.is_some() {
                return Some("a member cannot revive a deleted chat".into());
            }
            if op.op == OpKind::Update {
                return None;
            }
            let said = |key: &str| set.get(key).and_then(Value::as_str).filter(|value| !value.is_empty());
            if set.get("memberId").is_some_and(|whose| whose.as_str() != Some(view.member.as_str())) {
                return Some("a chat is its member's own: the room says whose".into());
            }
            if set.get("parentChatId").is_some_and(|parent| !parent.is_null()) {
                return Some("a member starts no chat inside another".into());
            }
            let agent = said("agentId").and_then(|id| Some((id, row(rows, "agents", id)?)));
            let Some((agent_id, agent)) = agent.filter(|(_, agent)| live_agent(Some(agent))) else {
                return Some("a team chat is with one of the team's agents".into());
            };
            if !view.uses(agent_id) {
                return Some("this member was not given that agent to use".into());
            }
            if said("deviceId").is_none() || said("deviceId") != agent_host(agent) {
                return Some("a team chat runs where its agent does".into());
            }
            if !facts.kept(text(agent, "homeDeviceId").unwrap_or_default()) {
                return Some(HOMELESS_AGENT_REFUSAL.into());
            }
            if set.get("id").is_some_and(|id| !id.is_null() && id.as_str() != Some(op.id.as_str())) {
                return Some("a chat's id is its row's".into());
            }
            if facts.first_member.get(&op.id).is_some_and(|first| *first != view.member) {
                return Some(USED_CHAT_REFUSAL.into());
            }
            // What already hangs on this id would be theirs to read with it.
            let awaited = rows.values().any(|chat| {
                chat.kind == "chats"
                    && !chat.deleted
                    && text(chat, "memberId").is_none()
                    && text(chat, "parentChatId") == Some(op.id.as_str())
            });
            if awaited {
                return Some(MOVED_CHAT_REFUSAL.into());
            }
            set.iter().filter(|(_, value)| !value.is_null()).find_map(|(key, value)| {
                let says = if NEW_CHAT_FIELDS.contains(&key.as_str()) { NEW_CHAT_FIELDS } else { MEMBER_CHAT_FIELDS };
                member_field_refusal(says, key, value)
            })
        }
        "agentGrants" => {
            let Some((agent, whom)) = parse_grant_id(&op.id) else {
                return Some("a grant is named for its agent and its member".into());
            };
            if !view.admin && !view.at_least(agent, 3) {
                return Some("only an admin, or who keeps the agent, says who may use it".into());
            }
            if set.get("agentId").is_some_and(|said| said.as_str() != Some(agent)) {
                return Some("a grant is for the agent it is named for".into());
            }
            if set.get("memberId").is_some_and(|said| said.as_str() != Some(whom)) {
                return Some("a grant is for the member it is named for".into());
            }
            // Revocation and unchanged replays still work after deletion.
            (op.op != OpKind::Delete
                && row(rows, "agents", agent).is_some_and(|agent| agent.deleted)
                && apply_op(before, op).1)
                .then(|| DELETED_AGENT_REFUSAL.to_owned())
        }
        "agents" => {
            // Where an agent lives and runs is a device of the team's, and
            // one that who moves it is told of (`agentDeviceRefusal`).
            let moved = || {
                ["homeDeviceId", "runDeviceId"].into_iter().find_map(|key| {
                    let device = set.get(key).and_then(Value::as_str).filter(|device| !device.is_empty())?;
                    if live.and_then(|live| text(live, key)) == Some(device) {
                        return None;
                    }
                    if !facts.kept(device) {
                        return Some(UNKEPT_DEVICE_REFUSAL.to_owned());
                    }
                    (!view.admin && !view.devices.contains(device)).then(|| UNSEEN_DEVICE_REFUSAL.to_owned())
                })
            };
            if !view.admin {
                let Some(live) = live.filter(|_| op.op != OpKind::Delete && view.at_least(&op.id, 3)) else {
                    return Some("only an admin adds or removes the team's agents".into());
                };
                if set.get("chief").is_some_and(|chief| chief != live.fields.get("chief").unwrap_or(&Value::Null)) {
                    return Some("only an admin names the team's chief".into());
                }
            }
            if before.is_some_and(|row| row.deleted) && op.op == OpKind::Upsert {
                return Some(DELETED_AGENT_REFUSAL.into());
            }
            if set.get("id").is_some_and(|id| id.as_str() != Some(op.id.as_str())) {
                return Some("an agent's id is its row's".into());
            }
            if op.op == OpKind::Delete { None } else { moved() }
        }
        "agentGroups" if view.admin => None,
        "agentGroups" => Some("only an admin arranges the team's groups".into()),
        "devices" if view.admin && op.op == OpKind::Delete => None,
        "devices" => Some("a team's device writes its own row; an admin may remove one".into()),
        kind => Some(format!("kind {kind} is not writable by a member")),
    }
}

/// A member's write to a chat as the room applies it (`stampMember`).
fn stamp_member(op: &RowOp, before: Option<&RegistryRow>, member: &str, name: Option<&str>) -> RowOp {
    let Some(set) = op.set.as_ref().filter(|_| op.kind == "chats") else {
        return op.clone();
    };
    let fresh = op.op == OpKind::Upsert && before.is_none();
    let started = before.is_some_and(|row| !row.deleted && text(row, "parentChatId").is_some());
    let theirs = if started { STARTED_CHAT_FIELDS } else { MEMBER_CHAT_FIELDS };
    let mut said: BTreeMap<String, Value> = set
        .iter()
        .filter(|(key, _)| theirs.contains(&key.as_str()) || (fresh && NEW_CHAT_FIELDS.contains(&key.as_str())))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    if !fresh {
        return RowOp { set: Some(said), ..op.clone() };
    }
    said.insert("memberId".into(), json!(member));
    if let Some(name) = name {
        said.insert("memberName".into(), json!(name));
    }
    // Which room it is, is said under no clock of the member's: its host's
    // next word on it stands, whatever clock they sent.
    said.insert("roomGen".into(), json!(MEMBER_CHAT_ROOM_GEN));
    let mut clocks = op.clocks.clone().unwrap_or_default();
    clocks.insert("roomGen".into(), encode_hlc(0, 0, "room"));
    RowOp { set: Some(said), clocks: Some(clocks), ..op.clone() }
}

/// The member's chat a new chat is started from, by the parent it names
/// (`startedFrom`).
fn started_from<'a>(op: &RowOp, rows: &'a Rows) -> Option<&'a RegistryRow> {
    let parent = op.set.as_ref()?.get("parentChatId")?.as_str().filter(|parent| !parent.is_empty())?;
    member_chat(rows, row(rows, "chats", parent))
}

/// Whether a chat that is there and no member's says it was started from
/// `id` (`awaitedParent`).
fn awaited(rows: &Rows, id: &str) -> bool {
    rows.values().any(|chat| {
        chat.kind == "chats" && !chat.deleted && text(chat, "memberId").is_none() && text(chat, "parentChatId") == Some(id)
    })
}

/// Why one of the team's own machines may not make this change
/// (`hostedOpRefusal`): whose a chat is, which agent it is with, where it
/// runs and what it hangs on never change by a machine's word.
fn hosted_op_refusal(
    rows: &Rows,
    before: Option<&RegistryRow>,
    op: &RowOp,
    machine: Option<&str>,
    facts: &Facts,
) -> Option<String> {
    let set = op.set.as_ref()?;
    let live = before.filter(|row| !row.deleted);
    if op.kind == "sessions" {
        let chat = row(rows, "chats", &op.id).filter(|chat| !chat.deleted);
        let elsewhere = machine.is_some()
            && chat.is_some_and(|chat| {
                chat.fields.get("deviceId").and_then(Value::as_str) != machine && member_chat(rows, Some(chat)).is_some()
            });
        return (elsewhere && live.is_none()).then(|| "a member's chat is its host's to report on".to_owned());
    }
    if op.kind != "chats" {
        return None;
    }
    let said = |key: &str| set.get(key).unwrap_or(&Value::Null);
    let sent: Vec<&str> = STAMPED_CHAT_FIELDS.iter().copied().filter(|key| set.contains_key(*key)).collect();
    if let Some(live) = live {
        let kept = |key: &str| live.fields.get(key).unwrap_or(&Value::Null);
        let threaded = member_chat(rows, Some(live)).is_some();
        let mut held = sent.clone();
        if threaded {
            held.extend(HOSTED_CHAT_FIELDS.iter().copied().filter(|key| set.contains_key(*key)));
        }
        if let Some(key) = held.into_iter().find(|key| said(key) != kept(key)) {
            return Some(format!("a chat keeps its {key}"));
        }
        let moved = !threaded && said("parentChatId") != kept("parentChatId") && started_from(op, rows).is_some();
        return moved.then(|| MOVED_CHAT_REFUSAL.to_owned());
    }
    if op.op != OpKind::Upsert {
        return None;
    }
    if started_from(op, rows).is_none() {
        return sent
            .into_iter()
            .find(|key| !said(key).is_null())
            .map(|key| format!("a chat started from no member's has no {key}"));
    }
    if before.is_some_and(|row| row.deleted) || awaited(rows, &op.id) {
        return Some(MOVED_CHAT_REFUSAL.into());
    }
    // Nor under an id that was another member's chat once.
    let whose = started_from(op, rows).and_then(|from| text(from, "memberId"));
    if facts.first_member.get(&op.id).is_some_and(|first| Some(first.as_str()) != whose) {
        return Some(USED_CHAT_REFUSAL.into());
    }
    let machine = machine?;
    let parent = said("parentChatId").as_str().and_then(|parent| row(rows, "chats", parent)).filter(|row| !row.deleted);
    if parent.and_then(|parent| parent.fields.get("deviceId")).and_then(Value::as_str) != Some(machine) {
        return Some("a chat in a member's thread is started by its parent's host".into());
    }
    (said("deviceId").as_str() != Some(machine)).then(|| "a chat started in a member's thread runs where its parent does".to_owned())
}

/// Why a team's own device may not make this change besides what holds
/// for every machine of the team's (`teamDeviceOpRefusal`): the team's
/// devices are closed to each other. A chat that is there is its host's
/// alone to write, also with what it already says; what a chat is doing is
/// said only by the device that hosts it; and a chat hangs only under one
/// its own device hosts.
fn team_device_op_refusal(device: &str, rows: &Rows, before: Option<&RegistryRow>, op: &RowOp) -> Option<String> {
    let live_chat = |id: &str| row(rows, "chats", id).filter(|chat| !chat.deleted);
    if op.kind == "sessions" {
        return live_chat(&op.id)
            .is_some_and(|chat| host_of(chat) != Some(device))
            .then(|| ANOTHER_DEVICES_REFUSAL.to_owned());
    }
    if op.kind != "chats" {
        return None;
    }
    let live = before.filter(|row| !row.deleted);
    if live.is_some_and(|live| host_of(live) != Some(device)) {
        return Some(ANOTHER_DEVICES_REFUSAL.into());
    }
    let parent = op.set.as_ref()?.get("parentChatId")?.as_str().filter(|parent| !parent.is_empty())?;
    if live.and_then(|live| text(live, "parentChatId")) == Some(parent) {
        return None;
    }
    live_chat(parent).is_some_and(|under| host_of(under) != Some(device)).then(|| UNDER_ANOTHERS_REFUSAL.to_owned())
}

/// How far a machine reaches for a write (`RunnerReach`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    Devices,
    Isolated,
}

fn host_of(row: &RegistryRow) -> Option<&str> {
    if row.deleted {
        return None;
    }
    row.fields.get("deviceId").and_then(Value::as_str)
}

/// A lost ack may bring the same batch back (`runnerSettled`). Only the
/// former host can repeat a deletion or a write that leaves it intact.
fn runner_settled(device: &str, before: Option<&RegistryRow>, op: &RowOp, host_when_deleted: Option<&str>) -> bool {
    HOSTED_KINDS.contains(&op.kind.as_str())
        && before.is_some_and(|row| row.deleted)
        && host_when_deleted == Some(device)
        && (op.op == OpKind::Delete || !apply_op(before, op).1)
}

/// Why the machine `device` may not make this change (`runnerOpRefusal`):
/// it writes its own device row, and the chats, projects and sessions it
/// hosts.
fn runner_op_refusal(
    device: &str,
    before: Option<&RegistryRow>,
    op: &RowOp,
    reach: Reach,
    children: &HashSet<String>,
) -> Option<String> {
    if op.kind == "devices" {
        return (op.id != device).then(|| "not this runner's device row".to_owned());
    }
    if !HOSTED_KINDS.contains(&op.kind.as_str()) {
        return Some(format!("kind {} is not writable by a runner", op.kind));
    }
    let live = before.filter(|row| !row.deleted);
    if live.is_some_and(|live| host_of(live) != Some(device)) {
        let child = children.contains(&op.id);
        let elsewhere = || Some("hosted by another device".to_owned());
        if op.op == OpKind::Delete {
            return if child && (op.kind == "chats" || op.kind == "sessions") { None } else { elsewhere() };
        }
        if op.kind != "chats" {
            return elsewhere();
        }
        let mut keys = op.set.iter().flat_map(|set| set.keys()).chain(op.clocks.iter().flat_map(|clocks| clocks.keys()));
        if reach == Reach::Isolated {
            if !child {
                return elsewhere();
            }
            return (!keys.all(|key| CHILD_FIELDS.contains(&key.as_str())))
                .then(|| "a parent may only rename, archive or delete its child chats".to_owned());
        }
        return keys.any(|key| key == "deviceId").then(|| "a chat on another device stays hosted there".to_owned());
    }
    if op.op == OpKind::Delete {
        return live.is_none().then(|| "no row of this runner's to delete".to_owned());
    }
    if before.is_some_and(|row| row.deleted) {
        return Some("a runner cannot revive a deleted row".into());
    }
    let (next, _) = apply_op(before, op);
    let next = next.filter(|row| !row.deleted)?;
    let host = host_of(&next);
    if reach == Reach::Devices && before.is_none() && op.kind == "chats" && host.is_some() {
        return None;
    }
    (host != Some(device)).then(|| "the row would not be hosted by this runner".to_owned())
}

/// Whether a team's machine reads this row (`runnerCanSee`, as far as a
/// team's device reaches: the team's other devices too).
fn runner_can_see(row: &RegistryRow) -> bool {
    matches!(row.kind.as_str(), "devices" | "cloudAgents" | "agents") || HOSTED_KINDS.contains(&row.kind.as_str())
}

/// The chats started from one `device` hosts (`runnerScope`).
fn children_of(rows: &Rows, device: &str) -> HashSet<String> {
    rows.values()
        .filter(|chat| chat.kind == "chats" && !chat.deleted)
        .filter(|chat| {
            text(chat, "parentChatId")
                .and_then(|parent| row(rows, "chats", parent))
                .is_some_and(|parent| host_of(parent) == Some(device))
        })
        .map(|chat| chat.id.clone())
        .collect()
}

/// Who a batch is from.
#[derive(Clone, Copy)]
enum Who<'a> {
    Member(&'a str),
    /// One of the team's machines, held to what the edge lets one write.
    Machine(&'a str),
    /// An admin, or a machine the test asks nothing of.
    Host,
}

/// A write to a chat by one of the team's machines as the room applies it
/// (`stampHosted`): never with a word on whose the chat is, and a new chat
/// started from a member's saying it is that member's.
fn stamp_hosted(op: &RowOp, rows: &Rows, before: Option<&RegistryRow>) -> RowOp {
    let Some(set) = op.set.as_ref().filter(|_| op.kind == "chats") else {
        return op.clone();
    };
    let mut said = set.clone();
    said.retain(|key, _| !STAMPED_CHAT_FIELDS.contains(&key.as_str()));
    let fresh = op.op == OpKind::Upsert && !before.is_some_and(|row| !row.deleted);
    let from = said
        .get("parentChatId")
        .and_then(Value::as_str)
        .filter(|parent| fresh && !parent.is_empty())
        .and_then(|parent| member_chat(rows, row(rows, "chats", parent)));
    if let Some(whose) = from.and_then(|from| text(from, "memberId")) {
        said.insert("memberId".into(), json!(whose));
        if let Some(name) = from.and_then(|from| text(from, "memberName")) {
            said.insert("memberName".into(), json!(name));
        }
    }
    let clocks = op.clocks.as_ref().map(|clocks| {
        let mut clocks = clocks.clone();
        clocks.retain(|key, _| !STAMPED_CHAT_FIELDS.contains(&key.as_str()));
        clocks
    });
    RowOp { set: Some(said), clocks, ..op.clone() }
}

#[derive(Default)]
struct Shared {
    rows: Rows,
    /// Tombstones have no fields. Keep their hosts separately (`deleted_hosts`).
    deleted_hosts: HashMap<(String, String), String>,
    seq: u64,
    presence: HashMap<String, i64>,
    /// What each member is called, as the edge read it at their login.
    names: HashMap<String, String>,
    /// Who the team no longer has.
    left: HashSet<String>,
    /// Who of the team is an admin (`TeamRole`).
    admins: HashSet<String>,
    /// What the room knows beside its rows.
    facts: Facts,
    /// How long after a member's place changed their sockets are closed
    /// once more (`TEAM_ROLE_KEPT_MS`).
    role_kept: Option<std::time::Duration>,
    /// member, agent → when the member said yes, and for which apps.
    consents: BTreeMap<(String, String), (i64, Vec<String>)>,
    /// Every write a member sent, refused or not.
    sent: Vec<(String, RowOp)>,
    /// Every write a machine sent over its own way in, refused or not.
    machine_sent: Vec<(String, RowOp)>,
    /// Every write the room refused: who sent it, and `kind/id: why`.
    refused: Vec<(String, String)>,
    /// Take pushes and answer none of them.
    silent: bool,
    /// Tell the sockets nothing of what others changed.
    held: bool,
    clock: u32,
}

/// What the sockets are told after a batch.
#[derive(Clone)]
enum Note {
    /// Rows changed: `moved` where what members reach changed with them.
    Applied { seq: u64, rows: Vec<RegistryRow>, moved: bool, from: Option<u64> },
    Left(String),
    /// A member's place in the team changed: their sockets close, so that
    /// they come back as what they are now.
    Asked(String),
    /// Everything again, to everyone.
    Refresh,
    /// One of the team's machines said it is there.
    Presence { device: String, at: i64, from: Option<u64> },
}

struct Outcome {
    batch: String,
    seq: u64,
    applied: u64,
    rejected: Vec<Value>,
    touched: Vec<RegistryRow>,
    moved: bool,
}

impl Shared {
    /// What `member` reaches, as what they are now.
    fn view(&self, member: &str) -> View {
        View::seen(member, self.admins.contains(member), &self.rows, &self.facts)
    }

    fn member_state(&self, member: &str) -> Value {
        let view = self.view(member);
        let presence: HashMap<&String, &i64> =
            self.presence.iter().filter(|(device, _)| view.admin || view.devices.contains(*device)).collect();
        json!({
            "seq": self.seq,
            "full": true,
            "gcFloor": 0,
            "rows": view.read_all(self.rows.values()),
            "presence": presence,
        })
    }

    /// What one of the team's machines reads past `cursor`, or all of it.
    fn machine_state(&self, cursor: Option<u64>) -> Value {
        let full = cursor.is_none_or(|cursor| cursor > self.seq);
        let mut rows: Vec<&RegistryRow> = self
            .rows
            .values()
            .filter(|row| runner_can_see(row) && (full || row.seq > cursor.unwrap_or(0)))
            .collect();
        rows.sort_by(|a, b| (&a.kind, &a.id).cmp(&(&b.kind, &b.id)));
        json!({ "seq": self.seq, "full": full, "gcFloor": 0, "rows": rows, "presence": self.presence })
    }

    /// Applies one batch (`applyPushBatch`), as a member or as one of the
    /// team's machines.
    fn apply(&mut self, who: Who<'_>, batch: &str, ops: &[RowOp]) -> Outcome {
        let next_seq = self.seq + 1;
        let member = match who {
            Who::Member(member) => Some(member),
            _ => None,
        };
        let machine = match who {
            Who::Machine(machine) => Some(machine),
            _ => None,
        };
        let children = machine.map(|machine| children_of(&self.rows, machine)).unwrap_or_default();
        let name = member.and_then(|member| self.names.get(member).cloned());
        let view = member.map(|member| self.view(member));
        // A device of the team's own writes what it hosts, and nothing of
        // what another of them does.
        let closed = machine.filter(|machine| machine.starts_with(TEAM_DEVICE_PREFIX));
        // The batch's own rows are read as it has left them.
        let mut now = self.rows.clone();
        let mut touched: Vec<(String, String)> = Vec::new();
        let mut rejected = Vec::new();
        let mut applied = 0u64;
        for sent in ops {
            if let Some(member) = member {
                self.sent.push((member.to_owned(), sent.clone()));
            }
            if let Some(machine) = machine {
                self.machine_sent.push((machine.to_owned(), sent.clone()));
            }
            let key = (sent.kind.clone(), sent.id.clone());
            let before = now.get(&key).cloned();
            let mut refuse = |error: String| {
                self.refused.push((member.or(machine).unwrap_or_default().to_owned(), format!("{}/{}: {error}", sent.kind, sent.id)));
                rejected.push(json!({ "kind": sent.kind, "id": sent.id, "error": error }));
            };
            let op = match (&view, machine) {
                (Some(view), _) => {
                    // memberSettled: acknowledge the old batch even if its device
                    // is gone. A second delete keeps the original deletion clock.
                    if view.admin && sent.kind == "agents" && before.as_ref().is_some_and(|row| row.deleted)
                        && (sent.op == OpKind::Delete || !apply_op(before.as_ref(), sent).1)
                    {
                        continue;
                    }
                    if let Some(error) = member_op_refusal(view, &now, before.as_ref(), sent, &self.facts) {
                        refuse(error);
                        continue;
                    }
                    stamp_member(sent, before.as_ref(), &view.member, name.as_deref())
                }
                (None, Some(machine)) => {
                    if !machine.starts_with(SERVER_DEVICE_PREFIX)
                        && runner_settled(machine, before.as_ref(), sent, self.deleted_hosts.get(&key).map(String::as_str))
                    {
                        continue;
                    }
                    let refusal = hosted_op_refusal(&now, before.as_ref(), sent, Some(machine), &self.facts)
                        .or_else(|| closed.and_then(|device| team_device_op_refusal(device, &now, before.as_ref(), sent)));
                    if let Some(error) = refusal {
                        refuse(error);
                        continue;
                    }
                    let op = stamp_hosted(sent, &now, before.as_ref());
                    // A member's chat, and one started from it, is its
                    // host's to write (`hostedReach`); a team's own device
                    // reaches itself alone, and no chat on another is its
                    // child to rename or delete (`teamDeviceReach`).
                    let threaded = op.kind == "chats" && member_chat(&now, before.as_ref()).is_some();
                    let reach = if threaded || closed.is_some() { Reach::Isolated } else { Reach::Devices };
                    let none = HashSet::new();
                    let children = if closed.is_some() { &none } else { &children };
                    if let Some(error) = runner_op_refusal(machine, before.as_ref(), &op, reach, children) {
                        refuse(error);
                        continue;
                    }
                    op
                }
                (None, None) => stamp_hosted(sent, &now, before.as_ref()),
            };
            let (next, changed) = apply_op(before.as_ref(), &op);
            let Some(mut next) = next.filter(|_| changed) else { continue };
            applied += 1;
            next.seq = next_seq;
            // Later writes in this batch already see the deletion.
            if next.deleted
                && HOSTED_KINDS.contains(&next.kind.as_str())
                && let Some(host) = before.as_ref().and_then(host_of)
            {
                self.deleted_hosts.insert(key.clone(), host.to_owned());
            } else if !next.deleted && before.as_ref().is_some_and(|row| row.deleted) {
                self.deleted_hosts.remove(&key);
            }
            // Whose a chat's id was first is kept for good, apart from the
            // rows (`TeamFacts.firstMember`).
            if next.kind == "chats"
                && !next.deleted
                && let Some(whose) = text(&next, "memberId")
            {
                self.facts.first_member.entry(next.id.clone()).or_insert_with(|| whose.to_owned());
            }
            now.insert(key.clone(), next);
            if !touched.contains(&key) {
                touched.push(key);
            }
        }
        let touched: Vec<RegistryRow> = touched.iter().filter_map(|key| now.get(key).cloned()).collect();
        let moved = touched.iter().any(|row| row.kind == "agentGrants" || row.kind == "agents");
        if applied > 0 {
            self.rows = now;
            self.seq = next_seq;
        }
        if moved {
            // A yes outlasts the right it was given for by nothing (`lapse`).
            let rows = &self.rows;
            self.consents.retain(|(member, agent), _| View::of(member, rows).uses(agent));
        }
        Outcome { batch: batch.to_owned(), seq: self.seq, applied, rejected, touched, moved }
    }

    fn next_hlc(&mut self, device: &str) -> String {
        self.clock += 1;
        encode_hlc(now_ms(), self.clock, device)
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn parse_push(body: &str) -> Option<(String, Vec<RowOp>)> {
    let frame: Value = serde_json::from_str(body).ok()?;
    let batch = frame.get("batch")?.as_str()?.to_owned();
    let ops = serde_json::from_value::<Vec<RowOp>>(frame.get("ops")?.clone()).ok()?;
    Some((batch, ops))
}

pub struct MockTeamRegistry {
    addr: std::net::SocketAddr,
    state: Arc<Mutex<Shared>>,
    notes: broadcast::Sender<Note>,
    task: tokio::task::JoinHandle<()>,
}

impl MockTeamRegistry {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let state = Arc::new(Mutex::new(Shared::default()));
        let (notes, _) = broadcast::channel::<Note>(1024);
        let accept_state = state.clone();
        let accept_notes = notes.clone();
        let task = tokio::spawn(async move {
            let mut next_conn = 0u64;
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                next_conn += 1;
                let conn = next_conn;
                let state = accept_state.clone();
                let notes = accept_notes.clone();
                tokio::spawn(async move {
                    let asked = Arc::new(Mutex::new(Peer::Member(String::new())));
                    let seen = asked.clone();
                    let state_at_upgrade = state.clone();
                    #[allow(clippy::result_large_err)]
                    let callback = move |request: &Request, response: Response| {
                        let uri = request.uri().to_string();
                        let member = asked_as(&uri, "member");
                        let machine = asked_as(&uri, "machine");
                        *lock(&seen) = if machine.is_empty() { Peer::Member(member.clone()) } else { Peer::Machine(machine.clone()) };
                        // The edge refuses the upgrade itself (403).
                        if machine.is_empty() && (member.is_empty() || lock(&state_at_upgrade).left.contains(&member)) {
                            let mut refusal = tokio_tungstenite::tungstenite::handshake::server::ErrorResponse::new(
                                Some(LEFT_TEAM.to_owned()),
                            );
                            *refusal.status_mut() = tokio_tungstenite::tungstenite::http::StatusCode::FORBIDDEN;
                            return Err(refusal);
                        }
                        Ok(response)
                    };
                    let Ok(ws) = tokio_tungstenite::accept_hdr_async(stream, callback).await else {
                        return;
                    };
                    let peer = lock(&asked).clone();
                    match peer {
                        Peer::Member(member) => serve(ws, state, notes, conn, member).await,
                        Peer::Machine(machine) => serve_machine(ws, state, notes, conn, machine).await,
                    }
                });
            }
        });
        Self { addr, state, notes, task }
    }

    /// The room's socket for `member` (`/team/{org}/registry/ws` at the
    /// edge, which says who is asking from their login).
    pub fn ws_url(&self, member: &str) -> String {
        format!("ws://{}/?member={member}", self.addr)
    }

    /// `GET /team/{org}/registry/rows` as `member`.
    pub fn rows(&self, member: &str) -> Result<String, Refused> {
        let state = lock(&self.state);
        if state.left.contains(member) {
            return Err(refused(403, "left_team", LEFT_TEAM));
        }
        Ok(state.member_state(member).to_string())
    }

    /// `POST /team/{org}/registry/push` as `member`.
    pub fn push(&self, member: &str, body: &str) -> Result<String, Refused> {
        let mut state = lock(&self.state);
        if state.left.contains(member) {
            return Err(refused(403, "left_team", LEFT_TEAM));
        }
        let Some((batch, ops)) = parse_push(body) else {
            return Err(refused(400, "bad_push", "malformed push"));
        };
        if state.silent {
            return Err((503, String::new()));
        }
        let outcome = state.apply(Who::Member(member), &batch, &ops);
        drop(state);
        Ok(self.answer(outcome, None))
    }

    /// The room's socket for the team's machine `device` (`/registry/{org}/ws`
    /// at the edge, dialed with the machine's own key).
    pub fn machine_ws_url(&self, device: &str) -> String {
        format!("ws://{}/?machine={device}", self.addr)
    }

    /// `GET /registry/{org}/rows` as one of the team's machines.
    pub fn machine_rows(&self, since: Option<u64>) -> String {
        lock(&self.state).machine_state(since).to_string()
    }

    /// `POST /registry/{org}/push` as the team's machine `device`, held to
    /// what the edge lets one write.
    pub fn machine_push(&self, device: &str, body: &str) -> Result<String, Refused> {
        let Some((batch, ops)) = parse_push(body) else {
            return Err(refused(400, "bad_push", "malformed push"));
        };
        let outcome = lock(&self.state).apply(Who::Machine(device), &batch, &ops);
        Ok(self.answer(outcome, None))
    }

    /// Every write the machine `device` sent over its own way in, refused
    /// or not.
    pub fn sent_by_machine(&self, device: &str) -> Vec<RowOp> {
        lock(&self.state)
            .machine_sent
            .iter()
            .filter(|(whose, _)| whose == device)
            .map(|(_, op)| op.clone())
            .collect()
    }

    /// What the room refused of `who` (a member, or a machine), each as
    /// `kind/id: why`.
    pub fn refused_of(&self, who: &str) -> Vec<String> {
        lock(&self.state)
            .refused
            .iter()
            .filter(|(whose, _)| whose == who)
            .map(|(_, why)| why.clone())
            .collect()
    }

    /// Every row of `kind` that is there.
    pub fn all(&self, kind: &str) -> Vec<RegistryRow> {
        let state = lock(&self.state);
        let mut rows: Vec<RegistryRow> = state.rows.values().filter(|row| row.kind == kind && !row.deleted).cloned().collect();
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        rows
    }

    /// One of the team's machines says it is there, as over its socket:
    /// kept, and told to who hears of that machine.
    pub fn say_presence(&self, device: &str, at: i64) {
        lock(&self.state).presence.insert(device.to_owned(), at);
        let _ = self.notes.send(Note::Presence { device: device.to_owned(), at, from: None });
    }

    /// What an admin writes, or one of the team's machines where a test
    /// asks nothing of what a machine may write: nothing is refused.
    pub fn host_push(&self, ops: Vec<RowOp>) -> u64 {
        let outcome = lock(&self.state).apply(Who::Host, "host", &ops);
        let applied = outcome.applied;
        self.answer(outcome, None);
        applied
    }

    /// Sets `fields` on a row as the team's machine `device` (an upsert).
    pub fn host_set(&self, device: &str, kind: &str, id: &str, fields: Value) -> u64 {
        let hlc = lock(&self.state).next_hlc(device);
        let set: BTreeMap<String, Value> = serde_json::from_value(fields).expect("fields are an object");
        self.host_push(vec![RowOp { kind: kind.into(), id: id.into(), op: OpKind::Upsert, set: Some(set), hlc, clocks: None }])
    }

    pub fn host_delete(&self, device: &str, kind: &str, id: &str) -> u64 {
        let hlc = lock(&self.state).next_hlc(device);
        self.host_push(vec![RowOp { kind: kind.into(), id: id.into(), op: OpKind::Delete, set: None, hlc, clocks: None }])
    }

    /// Gives `member` (or `everyone`) `level` on an agent, or takes what
    /// they were given back with `None`.
    pub fn grant(&self, agent: &str, member: &str, level: Option<&str>) -> u64 {
        let id = format!("{agent}.{member}");
        match level {
            Some(level) => self.host_set(
                "admin",
                "agentGrants",
                &id,
                json!({ "id": id, "agentId": agent, "memberId": member, "level": level }),
            ),
            None => self.host_delete("admin", "agentGrants", &id),
        }
    }

    fn answer(&self, outcome: Outcome, from: Option<u64>) -> String {
        if outcome.applied > 0 {
            let _ = self.notes.send(Note::Applied {
                seq: outcome.seq,
                rows: outcome.touched,
                moved: outcome.moved,
                from,
            });
        }
        let mut ack = json!({ "batch": outcome.batch, "seq": outcome.seq, "applied": outcome.applied });
        if !outcome.rejected.is_empty() {
            ack["rejected"] = Value::Array(outcome.rejected);
        }
        ack.to_string()
    }

    /// What the edge calls `member` on the chats they start.
    pub fn name_member(&self, member: &str, name: &str) {
        lock(&self.state).names.insert(member.to_owned(), name.to_owned());
    }

    /// The member leaves the team, or is removed from it: their sockets
    /// close, every route answers 403, and what they consented to is
    /// forgotten.
    pub fn drop_member(&self, member: &str) {
        let mut state = lock(&self.state);
        state.left.insert(member.to_owned());
        state.consents.retain(|(whose, _), _| whose != member);
        drop(state);
        let _ = self.notes.send(Note::Left(member.to_owned()));
    }

    pub fn readmit_member(&self, member: &str) {
        lock(&self.state).left.remove(member);
    }

    /// Whether pushes are taken and never answered (the socket stays
    /// silent; HTTPS answers 503).
    pub fn set_silent(&self, silent: bool) {
        lock(&self.state).silent = silent;
    }

    /// While held, a member's socket hears nothing of what others change
    /// (frames on their way), so the member writes on what they last read;
    /// let go, every socket is sent everything again.
    pub fn hold_news(&self, held: bool) {
        lock(&self.state).held = held;
        if !held {
            let _ = self.notes.send(Note::Refresh);
        }
    }

    pub fn set_presence(&self, device: &str, at: i64) {
        lock(&self.state).presence.insert(device.to_owned(), at);
    }

    pub fn row(&self, kind: &str, id: &str) -> Option<RegistryRow> {
        row(&lock(&self.state).rows, kind, id).cloned()
    }

    pub fn seq(&self) -> u64 {
        lock(&self.state).seq
    }

    /// Every write `member` sent, refused or not.
    pub fn sent_by(&self, member: &str) -> Vec<RowOp> {
        lock(&self.state)
            .sent
            .iter()
            .filter(|(whose, _)| whose == member)
            .map(|(_, op)| op.clone())
            .collect()
    }

    /// `GET /integrations/{org}/consents` as `member`.
    pub fn consents(&self, member: &str) -> Result<String, Refused> {
        let state = lock(&self.state);
        if state.left.contains(member) {
            return Err(refused(403, "left_team", LEFT_TEAM));
        }
        let consents: Vec<Value> = state
            .consents
            .iter()
            .filter(|((whose, _), _)| whose == member)
            .map(|((_, agent), (at, apps))| json!({ "agentId": agent, "at": at, "apps": apps }))
            .collect();
        Ok(json!({ "consents": consents }).to_string())
    }

    /// `PUT /integrations/{org}/consents/{agent}` as `member`, naming no
    /// apps: a yes to every app the agent may reach now.
    pub fn give_consent(&self, member: &str, agent: &str) -> Result<String, Refused> {
        self.give_consent_for(member, agent, None)
    }

    /// `PUT /integrations/{org}/consents/{agent}` as `member`
    /// (`MemberConsents.give`): a yes to the apps the agent may reach now,
    /// or of those the ones `named`. Said again it adds to what it was for
    /// and takes nothing from it.
    pub fn give_consent_for(&self, member: &str, agent: &str, named: Option<&[String]>) -> Result<String, Refused> {
        let mut state = lock(&self.state);
        if state.left.contains(member) {
            return Err(refused(403, "left_team", LEFT_TEAM));
        }
        let view = View::of(member, &state.rows);
        match view.levels.get(agent).copied() {
            Some(level) if level >= 2 && view.uses(agent) => {}
            Some(_) => return Err(refused(403, "no_right", "You may see this agent, not use it.")),
            None => return Err(refused(404, "not_found", "No such agent in this team.")),
        }
        let may: Vec<String> = row(&state.rows, "agents", agent)
            .and_then(|agent| agent.fields.get("allowedIntegrations"))
            .and_then(Value::as_array)
            .map(|apps| apps.iter().filter_map(|app| app.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        let said: Vec<String> = may.into_iter().filter(|app| named.is_none_or(|named| named.contains(app))).collect();
        let now = now_ms();
        let kept = state.consents.entry((member.to_owned(), agent.to_owned())).or_insert_with(|| (now, Vec::new()));
        let more: Vec<String> = said.into_iter().filter(|app| !kept.1.contains(app)).collect();
        if !more.is_empty() {
            kept.0 = now;
            kept.1.extend(more);
        }
        Ok(json!({ "agentId": agent, "at": kept.0, "apps": kept.1 }).to_string())
    }

    /// The apps `member` let `agent` read, where they said yes at all.
    pub fn consented_apps(&self, member: &str, agent: &str) -> Option<Vec<String>> {
        lock(&self.state).consents.get(&(member.to_owned(), agent.to_owned())).map(|(_, apps)| apps.clone())
    }

    /// `DELETE /integrations/{org}/consents/{agent}` as `member`.
    pub fn take_consent(&self, member: &str, agent: &str) -> Result<String, Refused> {
        let mut state = lock(&self.state);
        if state.left.contains(member) {
            return Err(refused(403, "left_team", LEFT_TEAM));
        }
        let removed = state.consents.remove(&(member.to_owned(), agent.to_owned())).is_some();
        Ok(json!({ "removed": removed }).to_string())
    }

    pub fn consented(&self, member: &str, agent: &str) -> bool {
        lock(&self.state).consents.contains_key(&(member.to_owned(), agent.to_owned()))
    }

    /// Whether the chat is the member's, or started from theirs, and they
    /// may still use its agent (`admitMember`, the chat rooms' gate):
    /// whether they hold a socket there, to write or only to read.
    pub fn admits(&self, member: &str, chat: &str) -> bool {
        matches!(self.member_gate(member, chat), MemberGate::Writes | MemberGate::Listens)
    }

    /// What `member` does in `room`, a chat's own room or one beside it
    /// (`{chat}--sub--…`): `admitMember` and `memberChatGate` at the edge.
    pub fn member_gate(&self, member: &str, room: &str) -> MemberGate {
        let state = lock(&self.state);
        if state.left.contains(member) {
            return MemberGate::Refused;
        }
        let chat = room.split("--sub--").next().unwrap_or(room);
        let rows = &state.rows;
        let Some(own) = member_chat(rows, row(rows, "chats", chat)) else {
            return MemberGate::Refused;
        };
        let Some(agent) = text(own, "agentId").filter(|_| text(own, "memberId") == Some(member)) else {
            return MemberGate::Refused;
        };
        let view = View::of(member, rows);
        if !view.uses(agent) {
            // Theirs to read and no more: the agent was put away, and they
            // were given it to use.
            let shelf = row(rows, "agents", agent)
                .is_some_and(|agent| !agent.deleted && agent.fields.get("archived") == Some(&Value::Bool(true)));
            let given = rows
                .values()
                .filter(|grant| !grant.deleted && grant.kind == "agentGrants")
                .filter_map(|grant| Some((parse_grant_id(&grant.id)?, text(grant, "level").and_then(rank)?)))
                .any(|((whose, whom), level)| whose == agent && (whom == member || whom == EVERYONE) && level >= 2);
            return if shelf && given { MemberGate::Reads } else { MemberGate::Refused };
        }
        if room == chat && own.id == chat { MemberGate::Writes } else { MemberGate::Listens }
    }

    /// Whether `member` is refused `room` because they may no longer use
    /// the agent of the chat it is theirs with: the agent is there and not
    /// put away, and they are still in the team (`memberUsesNoMore`, said
    /// as `no_right`).
    pub fn member_uses_no_more(&self, member: &str, room: &str) -> bool {
        let state = lock(&self.state);
        if state.left.contains(member) {
            return false;
        }
        let chat = room.split("--sub--").next().unwrap_or(room);
        let rows = &state.rows;
        let Some(own) = member_chat(rows, row(rows, "chats", chat)) else {
            return false;
        };
        let Some(agent) = text(own, "agentId").filter(|_| text(own, "memberId") == Some(member)) else {
            return false;
        };
        let there = row(rows, "agents", agent)
            .is_some_and(|agent| !agent.deleted && agent.fields.get("archived") != Some(&Value::Bool(true)));
        there && !View::of(member, rows).uses(agent)
    }

    /// The member whose turn the team's device `device` runs in `chat`
    /// (`memberTurn`): the chat a member opened, hosted there, with an
    /// agent that runs there. With whether they may still use the agent,
    /// which apps the agent may read and which of those they said yes to.
    pub fn member_turn(&self, device: &str, chat: &str) -> Option<MemberTurn> {
        let state = lock(&self.state);
        let rows = &state.rows;
        let chat_row = row(rows, "chats", chat).filter(|chat| !chat.deleted)?;
        if host_of(chat_row) != Some(device) || text(chat_row, "parentChatId").is_some() {
            return None;
        }
        let member = text(chat_row, "memberId").filter(|member| is_member_id(member))?.to_owned();
        let agent_id = text(chat_row, "agentId")?.to_owned();
        let agent = row(rows, "agents", &agent_id).filter(|agent| !agent.deleted)?;
        if agent_host(agent) != Some(device) {
            return None;
        }
        let integrations = agent
            .fields
            .get("allowedIntegrations")
            .and_then(Value::as_array)
            .map(|apps| apps.iter().filter_map(|app| app.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        let consented = state.consents.get(&(member.clone(), agent_id.clone())).map(|(_, apps)| apps.clone());
        let uses = !state.left.contains(&member) && View::of(&member, rows).uses(&agent_id);
        Some(MemberTurn { member, agent_id, uses, integrations, consented })
    }

    /// Says who of the team is an admin. Their place changed: their sockets
    /// close now, and once more a role's keeping later (`dropMember` with
    /// `left = 0`, `askMembersAgain`), so that they come back as what they
    /// are now.
    pub fn set_admin(&self, member: &str, admin: bool) {
        let kept = {
            let mut state = lock(&self.state);
            let changed = if admin { state.admins.insert(member.to_owned()) } else { state.admins.remove(member) };
            if !changed {
                return;
            }
            state.role_kept.unwrap_or(std::time::Duration::from_secs(60))
        };
        let _ = self.notes.send(Note::Asked(member.to_owned()));
        let notes = self.notes.clone();
        let member = member.to_owned();
        tokio::spawn(async move {
            tokio::time::sleep(kept).await;
            let _ = notes.send(Note::Asked(member));
        });
    }

    /// Whether `member` is an admin of the team.
    pub fn is_admin(&self, member: &str) -> bool {
        lock(&self.state).admins.contains(member)
    }

    /// How long after a member's place changed their sockets are closed
    /// once more: a minute at the edge, less where a test waits for it.
    pub fn set_role_kept(&self, kept: std::time::Duration) {
        lock(&self.state).role_kept = Some(kept);
    }

    /// Says `device` is one of the team's own (`TeamFacts.keptDevice`):
    /// added by an admin, whether or not it has come yet. From the first
    /// one said, an agent lives and runs only on a device that was.
    pub fn keep_device(&self, device: &str) {
        lock(&self.state).facts.kept_devices.get_or_insert_with(HashSet::new).insert(device.to_owned());
    }

    /// Takes `device` from the team's own again.
    pub fn unkeep_device(&self, device: &str) {
        lock(&self.state).facts.kept_devices.get_or_insert_with(HashSet::new).remove(device);
    }

    /// The team's own devices, where a test said which they are.
    pub fn kept_devices(&self) -> Option<Vec<String>> {
        let mut kept: Vec<String> = lock(&self.state).facts.kept_devices.as_ref()?.iter().cloned().collect();
        kept.sort();
        Some(kept)
    }

    /// Whether `member` keeps an agent that lives or runs on `device`
    /// (`memberKeeps`): who may ask that device what it offers.
    pub fn keeps_agent_on(&self, member: &str, device: &str) -> bool {
        let state = lock(&self.state);
        let view = View::of(member, &state.rows);
        state.rows.values().any(|agent| {
            agent.kind == "agents"
                && !agent.deleted
                && view.at_least(&agent.id, 3)
                && (text(agent, "homeDeviceId") == Some(device) || text(agent, "runDeviceId") == Some(device))
        })
    }

    /// Whether the team has `member` no more.
    pub fn has_left(&self, member: &str) -> bool {
        lock(&self.state).left.contains(member)
    }
}

impl Drop for MockTeamRegistry {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Whose turn a team's device runs in a chat (`MemberTurn`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberTurn {
    pub member: String,
    pub agent_id: String,
    /// Whether the member may still use the agent.
    pub uses: bool,
    /// The apps the agent may read of a member's connected accounts.
    pub integrations: Vec<String>,
    /// The apps the member said yes to, where they said yes at all.
    pub consented: Option<Vec<String>>,
}

fn revoked() -> WsMessage {
    WsMessage::Close(Some(tokio_tungstenite::tungstenite::protocol::CloseFrame {
        code: tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode::from(REACH_REVOKED),
        reason: "no longer in this team".into(),
    }))
}

/// Who a socket is: a member of the team, or one of its machines.
#[derive(Clone)]
enum Peer {
    Member(String),
    Machine(String),
}

fn asked_as(uri: &str, role: &str) -> String {
    uri.split_once('?')
        .map(|(_, query)| query)
        .unwrap_or_default()
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == role)
        .map(|(_, who)| who.to_owned())
        .unwrap_or_default()
}

/// The frames a push is answered with besides the rows it changed: each
/// refusal in words, then the ack.
fn push_answers(outcome: &Outcome) -> Vec<String> {
    let mut out: Vec<String> = outcome
        .rejected
        .iter()
        .take(20)
        .map(|rejected| {
            json!({
                "t": "error",
                "code": "not_owner",
                "message": format!(
                    "{}/{}: {}",
                    rejected["kind"].as_str().unwrap_or_default(),
                    rejected["id"].as_str().unwrap_or_default(),
                    rejected["error"].as_str().unwrap_or_default(),
                ),
            })
            .to_string()
        })
        .collect();
    let mut ack = json!({ "t": "ack", "batch": outcome.batch, "seq": outcome.seq, "applied": outcome.applied });
    if !outcome.rejected.is_empty() {
        ack["rejected"] = Value::Array(outcome.rejected.clone());
    }
    out.push(ack.to_string());
    out
}

/// One of the team's machines in the room: it reads the devices, the agents
/// and every chat, is told what changes as it changes, and says it is there.
async fn serve_machine(
    ws: tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    state: Arc<Mutex<Shared>>,
    notes: broadcast::Sender<Note>,
    conn: u64,
    machine: String,
) {
    let (mut sink, mut stream) = ws.split();
    let mut heard = notes.subscribe();
    let mut ready = false;
    let told = |seq: u64, rows: &[RegistryRow]| -> String {
        let rows: Vec<&RegistryRow> = rows.iter().filter(|row| runner_can_see(row)).collect();
        json!({ "t": "rows", "seq": seq, "rows": rows }).to_string()
    };
    loop {
        tokio::select! {
            frame = stream.next() => {
                let text = match frame {
                    Some(Ok(WsMessage::Text(text))) => text.to_string(),
                    Some(Ok(WsMessage::Close(_))) | None | Some(Err(_)) => return,
                    Some(Ok(_)) => continue,
                };
                if text == "ping" {
                    if sink.send(WsMessage::Text("pong".into())).await.is_err() {
                        return;
                    }
                    continue;
                }
                let Ok(frame) = serde_json::from_str::<Value>(&text) else {
                    return;
                };
                let mut out: Vec<String> = Vec::new();
                match frame.get("t").and_then(Value::as_str) {
                    Some("hello") => {
                        ready = true;
                        let mut reply = lock(&state).machine_state(frame.get("cursor").and_then(Value::as_u64));
                        reply["t"] = json!("state");
                        out.push(reply.to_string());
                    }
                    Some("push") if ready => match parse_push(&text) {
                        None => out.push(json!({"t":"error","code":"bad_push","message":"malformed push"}).to_string()),
                        Some((batch, ops)) => {
                            let outcome = lock(&state).apply(Who::Machine(&machine), &batch, &ops);
                            if outcome.applied > 0 {
                                out.push(told(outcome.seq, &outcome.touched));
                                let _ = notes.send(Note::Applied {
                                    seq: outcome.seq,
                                    rows: outcome.touched.clone(),
                                    moved: outcome.moved,
                                    from: Some(conn),
                                });
                            }
                            out.extend(push_answers(&outcome));
                        }
                    },
                    Some("presence") if ready => {
                        let at = frame.get("at").and_then(Value::as_i64).unwrap_or_else(now_ms);
                        lock(&state).presence.insert(machine.clone(), at);
                        let _ = notes.send(Note::Presence { device: machine.clone(), at, from: Some(conn) });
                    }
                    Some("probe") => {
                        let seq = lock(&state).seq;
                        out.push(json!({"t":"probe-ok","seq":seq}).to_string());
                    }
                    _ => out.push(json!({"t":"error","code":"bad_frame","message":"unknown"}).to_string()),
                }
                for frame in out {
                    if sink.send(WsMessage::Text(frame.into())).await.is_err() {
                        return;
                    }
                }
            }
            note = heard.recv() => {
                let frame = match note {
                    Ok(Note::Applied { seq, rows, from, .. }) if ready && from != Some(conn) => told(seq, &rows),
                    Ok(Note::Presence { device, at, from }) if ready && from != Some(conn) => {
                        json!({ "t": "presence", "device": device, "at": at }).to_string()
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return,
                };
                if sink.send(WsMessage::Text(frame.into())).await.is_err() {
                    return;
                }
            }
        }
    }
}

async fn serve(
    ws: tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    state: Arc<Mutex<Shared>>,
    notes: broadcast::Sender<Note>,
    conn: u64,
    member: String,
) {
    let (mut sink, mut stream) = ws.split();
    let mut heard = notes.subscribe();
    let mut ready = false;
    // What a batch changed, as this member reads it: all of it again where
    // what they reach moved, otherwise the rows of theirs.
    let told = |state: &Shared, seq: u64, rows: &[RegistryRow], moved: bool| -> String {
        if moved {
            let mut frame = state.member_state(&member);
            frame["t"] = json!("state");
            frame.to_string()
        } else {
            let view = state.view(&member);
            json!({ "t": "rows", "seq": seq, "rows": view.read_all(rows) }).to_string()
        }
    };
    loop {
        tokio::select! {
            frame = stream.next() => {
                let text = match frame {
                    Some(Ok(WsMessage::Text(text))) => text.to_string(),
                    Some(Ok(WsMessage::Close(_))) | None | Some(Err(_)) => return,
                    Some(Ok(_)) => continue,
                };
                if text == "ping" {
                    if sink.send(WsMessage::Text("pong".into())).await.is_err() {
                        return;
                    }
                    continue;
                }
                let Ok(frame) = serde_json::from_str::<Value>(&text) else {
                    return;
                };
                let mut out: Vec<String> = Vec::new();
                match frame.get("t").and_then(Value::as_str) {
                    Some("hello") => {
                        ready = true;
                        let mut reply = lock(&state).member_state(&member);
                        reply["t"] = json!("state");
                        out.push(reply.to_string());
                    }
                    Some("push") if ready => {
                        let Some((batch, ops)) = parse_push(&text) else {
                            out.push(json!({"t":"error","code":"bad_push","message":"malformed push"}).to_string());
                            for frame in out {
                                let _ = sink.send(WsMessage::Text(frame.into())).await;
                            }
                            continue;
                        };
                        let outcome = {
                            let mut shared = lock(&state);
                            if shared.silent {
                                None
                            } else {
                                let outcome = shared.apply(Who::Member(&member), &batch, &ops);
                                if outcome.applied > 0 {
                                    out.push(told(&shared, outcome.seq, &outcome.touched, outcome.moved));
                                    let _ = notes.send(Note::Applied {
                                        seq: outcome.seq,
                                        rows: outcome.touched.clone(),
                                        moved: outcome.moved,
                                        from: Some(conn),
                                    });
                                }
                                Some(outcome)
                            }
                        };
                        let Some(outcome) = outcome else { continue };
                        out.extend(push_answers(&outcome));
                    }
                    // A member's presence is no one's to read here.
                    Some("presence") if ready => {}
                    Some("probe") => {
                        let seq = lock(&state).seq;
                        out.push(json!({"t":"probe-ok","seq":seq}).to_string());
                    }
                    _ => out.push(json!({"t":"error","code":"bad_frame","message":"unknown"}).to_string()),
                }
                for frame in out {
                    if sink.send(WsMessage::Text(frame.into())).await.is_err() {
                        return;
                    }
                }
            }
            note = heard.recv() => {
                match note {
                    // Out of the team, or in it as something else now: closed
                    // as the edge closes them (`closeMember`).
                    Ok(Note::Left(who) | Note::Asked(who)) => {
                        if who == member {
                            let _ = sink.send(revoked()).await;
                            return;
                        }
                    }
                    // Only of a machine an agent they were given is on
                    // (`memberHears`), in the frame a person's devices are sent.
                    Ok(Note::Presence { device, at, .. }) => {
                        let hears = {
                            let state = lock(&state);
                            let view = state.view(&member);
                            ready && !state.held && (view.admin || view.devices.contains(&device))
                        };
                        if !hears {
                            continue;
                        }
                        let frame = json!({ "t": "presence", "device": device, "at": at }).to_string();
                        if sink.send(WsMessage::Text(frame.into())).await.is_err() {
                            return;
                        }
                    }
                    Ok(Note::Refresh) => {
                        if !ready {
                            continue;
                        }
                        let mut frame = lock(&state).member_state(&member);
                        frame["t"] = json!("state");
                        if sink.send(WsMessage::Text(frame.to_string().into())).await.is_err() {
                            return;
                        }
                    }
                    Ok(Note::Applied { seq, rows, moved, from }) => {
                        if from == Some(conn) || !ready || lock(&state).held {
                            continue;
                        }
                        let frame = told(&lock(&state), seq, &rows, moved);
                        if sink.send(WsMessage::Text(frame.into())).await.is_err() {
                            return;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        }
    }
}
