//! Persistent agents: an identity with instructions, a home device and a
//! long-lived main chat, plus the task chats handed to it.
//!
//! An agent is a row of the workspace registry (`agents`), and so are its
//! groups (`agentGroups`); a chat names its agent in `agentId`. Everything
//! here is additive: a client that knows none of it shows the chats as chats.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{ChatConfig, SpaceIcon};

/// Devices that run agents advertise it; clients offer agents only on those.
pub const AGENTS_CAPABILITY: &str = "agents-v1";

pub const MAX_AGENT_NAME_CHARS: usize = 64;
pub const MAX_AGENT_ROLE_CHARS: usize = 160;
pub const MAX_AGENT_GROUP_NAME_CHARS: usize = 64;
/// The most an agent's instructions may measure as the registry room measures
/// them (`JSON.stringify(text).length`, UTF-16 code units): a registry op
/// holds 16 KB, and a field that can't fit one alone is cut. Longer knowledge
/// belongs in the agent's workspace folder.
pub const MAX_AGENT_INSTRUCTIONS_UNITS: usize = 12_000;
/// The most servers or integrations an agent's allow-list names.
pub const MAX_AGENT_ALLOWED: usize = 64;
pub const MAX_AGENT_ALLOWED_ID_BYTES: usize = 128;
pub const MAX_AGENT_VOICE_BYTES: usize = 64;

/// The folder under the engine's data directory that holds agent workspaces,
/// one per agent id.
pub const AGENT_WORKSPACES_DIR: &str = "agents";
pub const AGENT_MEMORY_DIR: &str = "memory";
pub const AGENT_SKILLS_DIR: &str = "skills";

/// What an agent's main chat names as its working folder. Like a scratch
/// folder it is a name, not a path: the chat's host resolves it to the
/// agent's folder under its own data directory, wherever that is.
pub const AGENT_CWD_ROOT: &str = "~/.wavex/agents";

pub fn agent_cwd(agent_id: &str) -> String {
    format!("{AGENT_CWD_ROOT}/{agent_id}")
}

/// The agent whose folder `cwd` names, if it names one.
pub fn agent_of_cwd(cwd: &str) -> Option<&str> {
    cwd.trim()
        .strip_prefix(AGENT_CWD_ROOT)
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|id| valid_agent_id(id))
}

/// Where an agent's runs happen. Fixed when the agent is made: moving one
/// means a new main chat.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentPlace {
    /// On its home device, as the person.
    #[default]
    Host,
    /// In its own microVM on its home device.
    Sandbox,
    /// On a Cloud machine.
    Cloud,
    /// A place a newer build named. Never run as `Host`: that would drop the
    /// isolation the agent was made with.
    #[serde(other)]
    Unknown,
}

impl AgentPlace {
    pub fn as_str(self) -> &'static str {
        match self {
            AgentPlace::Host => "host",
            AgentPlace::Sandbox => "sandbox",
            AgentPlace::Cloud => "cloud",
            AgentPlace::Unknown => "unknown",
        }
    }

    pub fn runnable(self) -> bool {
        !matches!(self, AgentPlace::Unknown)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<SpaceIcon>,
    /// One line on what it is for ("Research", "Inbox").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    /// The chief manages the other agents; at most one per registry is
    /// honoured (the oldest).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub chief: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub instructions: String,
    /// What a new chat of this agent starts with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<ChatConfig>,
    pub home_device_id: String,
    /// The device its runs happen on when that isn't its home: its sandbox,
    /// or its Cloud machine. Written by the home device once that exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_device_id: Option<String>,
    #[serde(default)]
    pub place: AgentPlace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// MCP servers its chats may use; `None` is every enabled server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_servers: Option<Vec<String>>,
    /// Integrations its chats may use; `None` is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_integrations: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_chat_id: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentGroup {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_key: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// Why an agent or group can't be saved as given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentError {
    Id,
    Name,
    Role,
    Icon,
    Instructions,
    HomeDevice,
    Place,
    Voice,
    Allowed,
    Hue,
    /// A field isn't the kind of value it holds.
    Shape,
}

impl AgentError {
    pub fn message(self) -> &'static str {
        match self {
            AgentError::Id => "An agent's id is 1 to 64 letters, digits, '-' or '_'",
            AgentError::Name => "An agent needs a name of at most 64 characters",
            AgentError::Role => "An agent's role is at most 160 characters on one line",
            AgentError::Icon => "An agent's icon is an emoji or an https image, not both",
            AgentError::Instructions => {
                "An agent's instructions are too long: keep them under 12,000 characters and put the rest in its workspace"
            }
            AgentError::HomeDevice => "An agent needs a home device",
            AgentError::Place => "This build doesn't know the place the agent runs in",
            AgentError::Voice => "An agent's voice is a short name",
            AgentError::Allowed => "An allow-list names at most 64 short ids",
            AgentError::Hue => "A group's hue is a lowercase colour name",
            AgentError::Shape => "One of the fields isn't the kind of value it holds",
        }
    }
}

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for AgentError {}

/// `JSON.stringify(text).length` without the quotes: what the registry room
/// counts a string field at.
pub fn js_units(text: &str) -> usize {
    text.chars()
        .map(|c| match c {
            '"' | '\\' | '\u{8}' | '\u{c}' | '\n' | '\r' | '\t' => 2,
            c if (c as u32) < 0x20 => 6,
            c => c.len_utf16(),
        })
        .sum()
}

pub fn agent_instructions_fit(text: &str) -> bool {
    js_units(text) <= MAX_AGENT_INSTRUCTIONS_UNITS
}

/// An id safe as a registry row id and as a folder name on every platform.
pub fn valid_agent_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && !id.starts_with('-')
}

fn one_line(value: &str, max_chars: usize) -> Option<String> {
    let trimmed = value.trim();
    (trimmed.chars().count() <= max_chars && !trimmed.chars().any(char::is_control)).then(|| trimmed.to_owned())
}

fn optional_line(value: Option<String>, max_chars: usize) -> Result<Option<String>, ()> {
    match value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some(v) => one_line(v, max_chars).map(Some).ok_or(()),
    }
}

pub(crate) fn allow_list(list: Option<Vec<String>>) -> Result<Option<Vec<String>>, AgentError> {
    let Some(list) = list else { return Ok(None) };
    let mut out: Vec<String> = Vec::with_capacity(list.len());
    for id in list {
        let id = id.trim();
        if id.is_empty() || id.len() > MAX_AGENT_ALLOWED_ID_BYTES || id.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(AgentError::Allowed);
        }
        if !out.iter().any(|seen| seen == id) {
            out.push(id.to_owned());
        }
    }
    if out.len() > MAX_AGENT_ALLOWED {
        return Err(AgentError::Allowed);
    }
    Ok(Some(out))
}

impl Agent {
    /// The agent as it may be saved: trimmed, within every limit.
    pub fn normalized(mut self) -> Result<Agent, AgentError> {
        if !valid_agent_id(&self.id) {
            return Err(AgentError::Id);
        }
        self.name = one_line(&self.name, MAX_AGENT_NAME_CHARS)
            .filter(|name| !name.is_empty())
            .ok_or(AgentError::Name)?;
        self.role = optional_line(self.role, MAX_AGENT_ROLE_CHARS).map_err(|()| AgentError::Role)?;
        self.icon = match self.icon {
            Some(icon) => icon.normalized().map_err(|_| AgentError::Icon)?,
            None => None,
        };
        self.group_id = self.group_id.filter(|id| !id.trim().is_empty());
        if self.group_id.as_deref().is_some_and(|id| !valid_agent_id(id)) {
            return Err(AgentError::Id);
        }
        self.instructions = self.instructions.trim().to_owned();
        if !agent_instructions_fit(&self.instructions) {
            return Err(AgentError::Instructions);
        }
        if self.home_device_id.trim().is_empty() {
            return Err(AgentError::HomeDevice);
        }
        if !self.place.runnable() {
            return Err(AgentError::Place);
        }
        self.run_device_id = self.run_device_id.filter(|id| !id.trim().is_empty());
        self.voice = optional_line(self.voice, MAX_AGENT_VOICE_BYTES).map_err(|()| AgentError::Voice)?;
        // The registry room measures plain text fields in UTF-16 units.
        if self.voice.as_deref().is_some_and(|voice| voice.encode_utf16().count() > MAX_AGENT_VOICE_BYTES) {
            return Err(AgentError::Voice);
        }
        self.allowed_servers = allow_list(self.allowed_servers)?;
        self.allowed_integrations = allow_list(self.allowed_integrations)?;
        self.main_chat_id = self.main_chat_id.filter(|id| !id.trim().is_empty());
        Ok(self)
    }

    pub fn display_role(&self) -> &str {
        self.role.as_deref().unwrap_or_default()
    }

    /// The device this agent's chats are hosted on. The empty string is
    /// never a device. In particular a pending Cloud agent cannot run at home.
    pub fn run_device(&self) -> &str {
        if self.place == AgentPlace::Cloud {
            return self.run_device_id.as_deref().filter(|id| crate::is_cloud_device(id, "")).unwrap_or("");
        }
        self.run_device_id.as_deref().unwrap_or(&self.home_device_id)
    }

    /// Whether `server` (an MCP server id) is offered to this agent's chats.
    pub fn allows_server(&self, server: &str) -> bool {
        self.allowed_servers
            .as_ref()
            .is_none_or(|list| list.iter().any(|id| id == server))
    }

    /// Whether `integration` is offered to this agent's chats. Integrations
    /// act with a person's own rights, so none is offered until named.
    pub fn allows_integration(&self, integration: &str) -> bool {
        self.allowed_integrations
            .as_ref()
            .is_some_and(|list| list.iter().any(|id| id == integration))
    }
}

impl AgentGroup {
    pub fn normalized(mut self) -> Result<AgentGroup, AgentError> {
        if !valid_agent_id(&self.id) {
            return Err(AgentError::Id);
        }
        self.name = one_line(&self.name, MAX_AGENT_GROUP_NAME_CHARS)
            .filter(|name| !name.is_empty())
            .ok_or(AgentError::Name)?;
        self.hue = self.hue.map(|h| h.trim().to_owned()).filter(|h| !h.is_empty());
        if self
            .hue
            .as_deref()
            .is_some_and(|h| h.len() > SpaceIcon::MAX_HUE_BYTES || !h.chars().all(|c| c.is_ascii_lowercase()))
        {
            return Err(AgentError::Hue);
        }
        if self.order_key.as_deref().is_some_and(|key| key.encode_utf16().count() > 8192) {
            return Err(AgentError::Shape);
        }
        self.lead_agent_id = self.lead_agent_id.filter(|id| !id.trim().is_empty());
        if self.lead_agent_id.as_deref().is_some_and(|id| !valid_agent_id(id)) {
            return Err(AgentError::Id);
        }
        Ok(self)
    }
}

/// Every agent and group of a workspace, as a device publishes them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentsState {
    #[serde(default)]
    pub agents: Vec<Agent>,
    #[serde(default)]
    pub groups: Vec<AgentGroup>,
}

/// The fields of an agent no save sets: Wavex writes them itself.
const AGENT_KEPT: [&str; 5] = ["id", "createdAt", "mainChatId", "runDeviceId", "archived"];
const GROUP_KEPT: [&str; 2] = ["id", "createdAt"];

fn patched<T: Serialize + serde::de::DeserializeOwned>(
    current: Option<&T>,
    fresh: serde_json::Value,
    patch: &serde_json::Value,
    kept: &[&str],
) -> Result<T, AgentError> {
    let mut base = match current {
        Some(current) => serde_json::to_value(current).map_err(|_| AgentError::Shape)?,
        None => fresh,
    };
    let (Some(fields), Some(patch)) = (base.as_object_mut(), patch.as_object()) else {
        return Err(AgentError::Shape);
    };
    for (key, value) in patch {
        if kept.contains(&key.as_str()) {
            continue;
        }
        if value.is_null() {
            fields.remove(key);
        } else {
            fields.insert(key.clone(), value.clone());
        }
    }
    serde_json::from_value(base).map_err(|_| AgentError::Shape)
}

/// The agent a save asks for: `current` (or a new agent at home on
/// `default_device`) with each field `patch` names laid over it, `null`
/// clearing one. A patch names only what it changes, so a client that
/// doesn't know a field leaves it as it is.
pub fn patched_agent(
    current: Option<&Agent>,
    id: &str,
    patch: &serde_json::Value,
    default_device: &str,
    now: DateTime<Utc>,
) -> Result<Agent, AgentError> {
    let fresh = serde_json::json!({ "id": id, "name": "", "homeDeviceId": default_device, "createdAt": now });
    patched(current, fresh, patch, &AGENT_KEPT)?.normalized()
}

/// The group a save asks for, as [`patched_agent`] makes an agent.
pub fn patched_agent_group(
    current: Option<&AgentGroup>,
    id: &str,
    patch: &serde_json::Value,
    now: DateTime<Utc>,
) -> Result<AgentGroup, AgentError> {
    let fresh = serde_json::json!({ "id": id, "name": "", "createdAt": now });
    patched(current, fresh, patch, &GROUP_KEPT)?.normalized()
}

/// The chief among `agents`: the oldest live one marked so (ties by id), so
/// two devices that each made one agree on which it is.
pub fn chief_of(agents: &[Agent]) -> Option<&Agent> {
    agents
        .iter()
        .filter(|agent| agent.chief && !agent.archived)
        .min_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)))
}

/// The lane a task chat sits in on its agent's board. `None` on a chat means
/// the lane follows the chat's own status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskLane {
    Todo,
    Doing,
    Waiting,
    Blocked,
    Done,
}

impl TaskLane {
    pub const ALL: [TaskLane; 5] = [
        TaskLane::Todo,
        TaskLane::Doing,
        TaskLane::Waiting,
        TaskLane::Blocked,
        TaskLane::Done,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            TaskLane::Todo => "todo",
            TaskLane::Doing => "doing",
            TaskLane::Waiting => "waiting",
            TaskLane::Blocked => "blocked",
            TaskLane::Done => "done",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|lane| lane.as_str() == value)
    }
}

/// What makes a chat a task on its agent's board, beyond naming the agent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatTask {
    /// Who handed it over: a chat id (the chief's, another agent's), or
    /// absent when the person did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assigned_by: Option<String>,
    /// A lane the person put it in by hand.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient_task_lane")]
    pub lane: Option<TaskLane>,
    /// Its place within the lane (a fractional index, as sidebar pins use).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<String>,
    /// What the agent needs the person for, in a line (`needs_you`). The
    /// agent says it of its own chat, and it is gone once the person writes
    /// there or puts it away. Not only a task has one: a main chat may.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
}

impl ChatTask {
    pub fn is_empty(&self) -> bool {
        self.assigned_by.is_none() && self.lane.is_none() && self.rank.is_none() && self.needs.is_none()
    }
}

/// The most characters of what an agent says it needs the person for.
pub const MAX_TASK_NEEDS_CHARS: usize = 300;

/// What an agent says it needs the person for, as it is kept: one line, of
/// at most [`MAX_TASK_NEEDS_CHARS`]. `None` when it says nothing.
pub fn task_needs(text: &str) -> Option<String> {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!line.is_empty()).then(|| line.chars().take(MAX_TASK_NEEDS_CHARS).collect())
}

pub fn lenient_task_lane<'de, D>(deserializer: D) -> Result<Option<TaskLane>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.as_ref().and_then(serde_json::Value::as_str).and_then(TaskLane::parse))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_changes_what_it_names_and_leaves_the_rest() {
        let now = "2026-12-08T10:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let made = patched_agent(
            None,
            "research",
            &serde_json::json!({"name": " Research ", "role": "Reads", "instructions": "Answer in German.", "chief": true}),
            "desk",
            now,
        )
        .unwrap();
        assert_eq!((made.id.as_str(), made.name.as_str(), made.home_device_id.as_str()), ("research", "Research", "desk"));
        assert_eq!((made.place, made.chief, made.created_at), (AgentPlace::Host, true, now));

        let mut current = made.clone();
        current.main_chat_id = Some("chat-1".into());
        current.run_device_id = Some("sbx-1".into());
        let later = now + chrono::Duration::days(1);
        let renamed = patched_agent(Some(&current), "research", &serde_json::json!({"name": "Reader", "role": null}), "phone", later).unwrap();
        assert_eq!((renamed.name.as_str(), renamed.role.as_deref()), ("Reader", None));
        assert_eq!(renamed.instructions, "Answer in German.");
        assert_eq!((renamed.home_device_id.as_str(), renamed.created_at), ("desk", now));

        // What Wavex writes itself, no save changes.
        let forged = serde_json::json!({
            "id": "other", "createdAt": "2020-01-01T00:00:00Z", "mainChatId": "voice-orchestrator-x",
            "runDeviceId": "elsewhere", "archived": true, "fieldFromANewerClient": 1
        });
        assert_eq!(patched_agent(Some(&current), "research", &forged, "phone", later).unwrap(), current);

        assert_eq!(patched_agent(None, "a", &serde_json::json!({}), "desk", now), Err(AgentError::Name));
        assert_eq!(patched_agent(None, "a", &serde_json::json!({"name": 7}), "desk", now), Err(AgentError::Shape));
        assert_eq!(patched_agent(None, "a", &serde_json::json!("Research"), "desk", now), Err(AgentError::Shape));
        assert_eq!(patched_agent(None, "../a", &serde_json::json!({"name": "x"}), "desk", now), Err(AgentError::Id));

        let group = patched_agent_group(None, "office", &serde_json::json!({"name": "Office", "hue": "blue"}), now).unwrap();
        let moved = patched_agent_group(Some(&group), "office", &serde_json::json!({"hue": null, "orderKey": "8"}), later).unwrap();
        assert_eq!((moved.name.as_str(), moved.hue.as_deref(), moved.order_key.as_deref()), ("Office", None, Some("8")));
        assert_eq!(moved.created_at, now);
    }

    #[test]
    fn an_agents_folder_name_names_one_agent_and_nothing_beside_it() {
        assert_eq!(agent_cwd("research-1"), "~/.wavex/agents/research-1");
        assert_eq!(agent_of_cwd("~/.wavex/agents/research-1"), Some("research-1"));
        assert_eq!(agent_of_cwd(" ~/.wavex/agents/research-1 "), Some("research-1"));
        for cwd in [
            "~/.wavex/agents",
            "~/.wavex/agents/",
            "~/.wavex/agents/..",
            "~/.wavex/agents/a/memory",
            r"~/.wavex/agents/a\b",
            "~/.wavex/agentsx/a",
            "~/.wavex/scratch/2026-01-02-ab1",
            "/home/me/.wavex/agents/a",
            "~",
        ] {
            assert_eq!(agent_of_cwd(cwd), None, "{cwd}");
        }
    }
    use crate::{AccessMode, HarnessId, SandboxLevel};

    fn agent(id: &str) -> Agent {
        Agent {
            id: id.into(),
            name: "Research".into(),
            icon: None,
            role: None,
            group_id: None,
            chief: false,
            instructions: String::new(),
            config: None,
            home_device_id: "dev-a".into(),
            run_device_id: None,
            place: AgentPlace::Host,
            voice: None,
            allowed_servers: None,
            allowed_integrations: None,
            main_chat_id: None,
            archived: false,
            created_at: DateTime::from_timestamp_millis(1_000).unwrap(),
        }
    }

    #[test]
    fn an_agent_is_trimmed_and_kept_within_its_limits() {
        let mut a = agent("research");
        a.name = "  Research  ".into();
        a.role = Some("   ".into());
        a.instructions = "\n  Read first.\n".into();
        a.allowed_servers = Some(vec!["linear".into(), " linear ".into(), "notion".into()]);
        let a = a.normalized().unwrap();
        assert_eq!(a.name, "Research");
        assert_eq!(a.role, None);
        assert_eq!(a.instructions, "Read first.");
        assert_eq!(a.allowed_servers, Some(vec!["linear".to_string(), "notion".to_string()]));

        let mut long = agent("a");
        long.name = "n".repeat(MAX_AGENT_NAME_CHARS + 1);
        assert_eq!(long.normalized(), Err(AgentError::Name));
        let mut blank = agent("a");
        blank.name = " ".into();
        assert_eq!(blank.normalized(), Err(AgentError::Name));
        assert_eq!(agent("has space").normalized(), Err(AgentError::Id));
        assert_eq!(agent("../up").normalized(), Err(AgentError::Id));
        let mut homeless = agent("a");
        homeless.home_device_id = String::new();
        assert_eq!(homeless.normalized(), Err(AgentError::HomeDevice));
    }

    #[test]
    fn agent_voice_fits_the_registry_room_in_utf16_units() {
        let mut a = agent("research");
        a.voice = Some("\u{1f3a4}".repeat(32));
        assert!(a.clone().normalized().is_ok());
        a.voice.as_mut().unwrap().push('x');
        assert_eq!(a.normalized(), Err(AgentError::Voice));
    }

    #[test]
    fn group_order_fits_the_registry_room() {
        let now = DateTime::UNIX_EPOCH;
        let group = |n| patched_agent_group(None, "office", &serde_json::json!({
            "name": "Office", "orderKey": "a".repeat(n)
        }), now);
        assert!(group(8192).is_ok());
        assert!(group(8193).is_err());
    }

    #[test]
    fn instructions_are_measured_as_the_registry_room_measures_them() {
        // A newline is two units once stringified, an emoji two, a CJK char one.
        assert_eq!(js_units("a\n"), 3);
        assert_eq!(js_units("😀"), 2);
        assert_eq!(js_units("漢"), 1);
        let mut at = agent("a");
        at.instructions = "x".repeat(MAX_AGENT_INSTRUCTIONS_UNITS);
        assert!(at.clone().normalized().is_ok());
        at.instructions.push('x');
        assert_eq!(at.normalized(), Err(AgentError::Instructions));
        let mut lines = agent("a");
        lines.instructions = "x\n".repeat(MAX_AGENT_INSTRUCTIONS_UNITS / 3 + 1);
        assert_eq!(lines.normalized(), Err(AgentError::Instructions), "escapes count");
    }

    #[test]
    fn a_place_from_a_newer_build_is_never_run_on_the_host() {
        let parsed: Agent = serde_json::from_value(serde_json::json!({
            "id": "a", "name": "A", "homeDeviceId": "dev-a", "place": "orbit", "createdAt": "1970-01-01T00:00:01Z"
        }))
        .unwrap();
        assert_eq!(parsed.place, AgentPlace::Unknown);
        assert!(!parsed.place.runnable());
        assert_eq!(parsed.normalized(), Err(AgentError::Place));
        let absent: Agent = serde_json::from_value(serde_json::json!({
            "id": "a", "name": "A", "homeDeviceId": "dev-a", "createdAt": "1970-01-01T00:00:01Z"
        }))
        .unwrap();
        assert_eq!(absent.place, AgentPlace::Host);
    }

    #[test]
    fn unassigned_cloud_agent_has_no_local_execution_device() {
        let mut agent = patched_agent(None, "reader", &serde_json::json!({
            "name":"Reader", "place":"cloud", "homeDeviceId":"home", "runDeviceId":"home",
            "mainChatId":"forged"
        }), "home", chrono::Utc::now()).unwrap();
        assert_eq!(agent.run_device(), "");
        assert!(agent.main_chat_id.is_none());
        agent.run_device_id = Some("home".into());
        assert_eq!(agent.run_device(), "");
        agent.run_device_id = Some("cloud-agent-test".into());
        assert_eq!(agent.run_device(), "cloud-agent-test");
    }

    #[test]
    fn integrations_are_offered_only_when_named_and_servers_unless_listed() {
        let mut a = agent("a");
        assert!(a.allows_server("linear"));
        assert!(!a.allows_integration("sharepoint"));
        a.allowed_servers = Some(vec!["notion".into()]);
        a.allowed_integrations = Some(vec!["sharepoint".into()]);
        assert!(!a.allows_server("linear"));
        assert!(a.allows_server("notion"));
        assert!(a.allows_integration("sharepoint"));
    }

    #[test]
    fn the_oldest_live_chief_is_the_chief_on_every_device() {
        let mut first = agent("b");
        first.chief = true;
        let mut second = agent("a");
        second.chief = true;
        second.created_at = DateTime::from_timestamp_millis(2_000).unwrap();
        let mut gone = agent("0");
        gone.chief = true;
        gone.archived = true;
        gone.created_at = DateTime::from_timestamp_millis(1).unwrap();
        let agents = vec![second.clone(), gone, first.clone(), agent("plain")];
        assert_eq!(chief_of(&agents).map(|a| a.id.as_str()), Some("b"));
        let mut tie = second.clone();
        tie.created_at = first.created_at;
        assert_eq!(chief_of(&[first, tie]).map(|a| a.id.as_str()), Some("a"));
        assert_eq!(chief_of(&[agent("plain")]), None);
    }

    #[test]
    fn a_lane_from_a_newer_build_reads_as_none() {
        let task: ChatTask = serde_json::from_value(serde_json::json!({ "lane": "review", "rank": "8" })).unwrap();
        assert_eq!(task.lane, None);
        assert_eq!(task.rank.as_deref(), Some("8"));
        assert!(ChatTask::default().is_empty());
        assert!(!ChatTask { needs: Some("Pick a date".into()), ..Default::default() }.is_empty());
        assert_eq!(task_needs("  Pick a date:\n the 3rd or the 5th?  ").as_deref(), Some("Pick a date: the 3rd or the 5th?"));
        assert_eq!(task_needs(" \n "), None);
        assert_eq!(task_needs(&"x".repeat(400)).map(|kept| kept.chars().count()), Some(MAX_TASK_NEEDS_CHARS));
        for lane in TaskLane::ALL {
            assert_eq!(TaskLane::parse(lane.as_str()), Some(lane));
        }
    }

    #[test]
    fn an_agent_round_trips_with_its_config() {
        let mut a = agent("dev");
        a.config = Some(ChatConfig {
            harness: HarnessId::ClaudeCode,
            model: None,
            reasoning: None,
            model_options: Default::default(),
            sandbox: SandboxLevel::WorkspaceWrite,
            access: AccessMode::Supervised,
            plan: false,
        });
        a.place = AgentPlace::Sandbox;
        let value = serde_json::to_value(&a).unwrap();
        assert_eq!(value["place"], "sandbox");
        assert!(value.get("chief").is_none(), "false is left out");
        assert_eq!(serde_json::from_value::<Agent>(value).unwrap(), a);
    }
}
