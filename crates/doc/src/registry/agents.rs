//! Persistent agents and their groups as registry rows, and the fields that
//! tie a chat to its agent.
//!
//! Every write here names only the fields that changed, so two devices
//! editing one agent (its name here, its instructions there) both land.

use serde::Deserialize;

use wavex_proto::{Agent, AgentError, AgentGroup, AgentPlace, ChatTask, SpaceIcon};

use super::*;

pub const KIND_AGENTS: &str = "agents";
pub const KIND_AGENT_GROUPS: &str = "agentGroups";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAgent {
    id: String,
    name: String,
    #[serde(default)]
    icon: Option<Value>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    group_id: Option<String>,
    #[serde(default)]
    chief: bool,
    #[serde(default)]
    instructions: Option<String>,
    #[serde(default, deserialize_with = "crate::workspace::lenient_chat_config")]
    config: Option<ChatConfig>,
    home_device_id: String,
    #[serde(default)]
    run_device_id: Option<String>,
    #[serde(default)]
    place: AgentPlace,
    #[serde(default)]
    voice: Option<String>,
    #[serde(default)]
    allowed_servers: Option<Vec<String>>,
    #[serde(default)]
    allowed_integrations: Option<Vec<String>>,
    #[serde(default)]
    main_chat_id: Option<String>,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    created_at: i64,
}

impl From<RawAgent> for Agent {
    fn from(raw: RawAgent) -> Self {
        Agent {
            icon: raw
                .icon
                .and_then(|v| serde_json::from_value::<SpaceIcon>(v).ok())
                .and_then(|icon| icon.normalized().ok().flatten()),
            id: raw.id,
            name: raw.name,
            role: raw.role,
            group_id: raw.group_id,
            chief: raw.chief,
            instructions: raw.instructions.unwrap_or_default(),
            config: raw.config,
            home_device_id: raw.home_device_id,
            run_device_id: raw.run_device_id,
            place: raw.place,
            voice: raw.voice,
            allowed_servers: raw.allowed_servers,
            allowed_integrations: raw.allowed_integrations,
            main_chat_id: raw.main_chat_id,
            archived: raw.archived,
            created_at: ms(raw.created_at),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAgentGroup {
    id: String,
    name: String,
    #[serde(default)]
    hue: Option<String>,
    #[serde(default)]
    lead_agent_id: Option<String>,
    #[serde(default)]
    order_key: Option<String>,
    #[serde(default)]
    created_at: i64,
}

impl From<RawAgentGroup> for AgentGroup {
    fn from(raw: RawAgentGroup) -> Self {
        AgentGroup {
            id: raw.id,
            name: raw.name,
            hue: raw.hue,
            lead_agent_id: raw.lead_agent_id,
            order_key: raw.order_key,
            created_at: ms(raw.created_at),
        }
    }
}

fn ms(value: i64) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(value).unwrap_or(DateTime::UNIX_EPOCH)
}

fn opt_list(value: Option<&[String]>) -> Value {
    value.map_or(Value::Null, |list| json!(list))
}

fn agent_fields(agent: &Agent) -> Result<BTreeMap<String, Value>, DocError> {
    let config = match &agent.config {
        Some(config) => serde_json::to_value(config)?,
        None => Value::Null,
    };
    Ok(fields([
        ("id", json!(agent.id)),
        ("name", json!(agent.name)),
        ("icon", agent.icon.as_ref().map_or(Value::Null, |icon| json!(icon))),
        ("role", opt_str(agent.role.as_deref())),
        ("groupId", opt_str(agent.group_id.as_deref())),
        ("chief", json!(agent.chief)),
        // An empty text is no text: null clears the field on the row.
        (
            "instructions",
            opt_str(Some(agent.instructions.as_str()).filter(|text| !text.is_empty())),
        ),
        ("config", config),
        ("homeDeviceId", json!(agent.home_device_id)),
        ("runDeviceId", opt_str(agent.run_device_id.as_deref())),
        ("place", json!(agent.place.as_str())),
        ("voice", opt_str(agent.voice.as_deref())),
        ("allowedServers", opt_list(agent.allowed_servers.as_deref())),
        ("allowedIntegrations", opt_list(agent.allowed_integrations.as_deref())),
        ("mainChatId", opt_str(agent.main_chat_id.as_deref())),
        ("archived", json!(agent.archived)),
        ("createdAt", json!(agent.created_at.timestamp_millis())),
    ]))
}

/// Why an agent or group wasn't saved.
#[derive(Debug)]
pub enum SaveAgentError {
    Invalid(AgentError),
    /// The agent exists and runs somewhere else: where an agent runs is
    /// fixed when it is made.
    PlaceFixed,
    Doc(DocError),
}

impl std::fmt::Display for SaveAgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveAgentError::Invalid(error) => error.fmt(f),
            SaveAgentError::PlaceFixed => {
                f.write_str("Where an agent runs is fixed when it's made: make a new agent to run it somewhere else")
            }
            SaveAgentError::Doc(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for SaveAgentError {}

impl From<AgentError> for SaveAgentError {
    fn from(error: AgentError) -> Self {
        SaveAgentError::Invalid(error)
    }
}

impl From<DocError> for SaveAgentError {
    fn from(error: DocError) -> Self {
        SaveAgentError::Doc(error)
    }
}

impl RegistryDoc {
    pub fn agent(&self, agent_id: &str) -> Option<Agent> {
        self.overlay_row(KIND_AGENTS, agent_id)
            .and_then(|row| row_to::<RawAgent>(&row))
            .map(Agent::from)
    }

    /// Whether the agent's row was deleted: its tombstone is still kept. An
    /// agent never heard of, or whose tombstone is gone, says nothing.
    pub fn agent_deleted(&self, agent_id: &str) -> bool {
        self.overlay_row_or_tombstone(KIND_AGENTS, agent_id).is_some_and(|row| row.deleted)
    }

    /// Every agent, archived ones too, oldest first.
    pub fn read_agents(&self) -> Vec<Agent> {
        let mut agents: Vec<Agent> = self
            .overlay_rows(KIND_AGENTS)
            .iter()
            .filter_map(row_to::<RawAgent>)
            .map(Agent::from)
            .collect();
        agents.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
        agents
    }

    /// Makes the agent, or writes what changed on it. Returns the agent as
    /// saved (trimmed).
    pub fn save_agent(&mut self, agent: Agent) -> Result<Agent, SaveAgentError> {
        let agent = agent.normalized()?;
        let mut set = agent_fields(&agent)?;
        match self.agent(&agent.id) {
            None => self.write(KIND_AGENTS, &agent.id, OpKind::Upsert, set)?,
            Some(current) => {
                // A team's agent may move to another of the team's devices
                // (the edge judges where to); one's own stays where it was made.
                let rehomed = current.home_device_id != agent.home_device_id && !self.is_guest();
                if current.place != agent.place || rehomed {
                    return Err(SaveAgentError::PlaceFixed);
                }
                // Compare the two typed views first. A field this build
                // defaults or only partly understands (config, icon) must
                // keep its original wire value on an unrelated edit.
                let before = agent_fields(&current)?;
                set.retain(|key, value| before.get(key) != Some(value));
                self.update_changed(KIND_AGENTS, &agent.id, set, same_value)?;
            }
        }
        Ok(agent)
    }

    pub fn set_agent_main_chat(&mut self, agent_id: &str, chat_id: Option<&str>) -> bool {
        self.update_agent_field(agent_id, "mainChatId", opt_str(chat_id))
    }

    pub fn set_agent_run_device(&mut self, agent_id: &str, device_id: Option<&str>) -> bool {
        self.update_agent_field(agent_id, "runDeviceId", opt_str(device_id))
    }

    pub fn set_agent_archived(&mut self, agent_id: &str, archived: bool) -> bool {
        self.update_agent_field(agent_id, "archived", json!(archived))
    }

    fn update_agent_field(&mut self, agent_id: &str, field: &str, value: Value) -> bool {
        if !self.row_exists(KIND_AGENTS, agent_id) {
            return false;
        }
        let updated = self.update_changed(KIND_AGENTS, agent_id, fields([(field, value)]), same_value);
        self.written(updated, "update an agent")
    }

    /// Removes the agent. Its chats stay, as ordinary chats.
    pub fn delete_agent(&mut self, agent_id: &str) -> bool {
        if !self.row_exists(KIND_AGENTS, agent_id) {
            return false;
        }
        let deleted = self.delete_row_ops(&[(KIND_AGENTS, agent_id)]);
        self.written(deleted, "delete_agent")
    }

    pub fn read_agent_groups(&self) -> Vec<AgentGroup> {
        let mut groups: Vec<AgentGroup> = self
            .overlay_rows(KIND_AGENT_GROUPS)
            .iter()
            .filter_map(row_to::<RawAgentGroup>)
            .map(AgentGroup::from)
            .collect();
        groups.sort_by(|a, b| {
            a.order_key
                .cmp(&b.order_key)
                .then_with(|| a.created_at.cmp(&b.created_at))
                .then_with(|| a.id.cmp(&b.id))
        });
        groups
    }

    pub fn save_agent_group(&mut self, group: AgentGroup) -> Result<AgentGroup, SaveAgentError> {
        let group = group.normalized()?;
        let set = fields([
            ("id", json!(group.id)),
            ("name", json!(group.name)),
            ("hue", opt_str(group.hue.as_deref())),
            ("leadAgentId", opt_str(group.lead_agent_id.as_deref())),
            ("orderKey", opt_str(group.order_key.as_deref())),
            ("createdAt", json!(group.created_at.timestamp_millis())),
        ]);
        if self.row_exists(KIND_AGENT_GROUPS, &group.id) {
            self.update_changed(KIND_AGENT_GROUPS, &group.id, set, same_value)?;
        } else {
            self.write(KIND_AGENT_GROUPS, &group.id, OpKind::Upsert, set)?;
        }
        Ok(group)
    }

    /// Removes the group. Its agents stay, in no group.
    pub fn delete_agent_group(&mut self, group_id: &str) -> bool {
        if !self.row_exists(KIND_AGENT_GROUPS, group_id) {
            return false;
        }
        let deleted = self.delete_row_ops(&[(KIND_AGENT_GROUPS, group_id)]);
        self.written(deleted, "delete_agent_group")
    }

    /// Ties the chat to an agent, or unties it. Its own write, never part of
    /// a chat upsert: an upsert writes every field it knows, and a device
    /// that never heard of the agent would clear this one.
    pub fn set_chat_agent(&mut self, chat_id: &str, agent_id: Option<&str>) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(KIND_CHATS, chat_id, fields([("agentId", opt_str(agent_id))]), same_value)?;
        Ok(true)
    }

    /// Writes what the chat's agent needs the person for, or clears it.
    /// A write of its own for the reason `set_chat_agent` is one, and so
    /// that moving a task on the board leaves it alone.
    pub fn set_chat_needs(&mut self, chat_id: &str, needs: Option<&str>) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(KIND_CHATS, chat_id, fields([("taskNeeds", opt_str(needs))]), same_value)?;
        Ok(true)
    }

    /// Writes who handed the task over and where it sits on the board.
    pub fn set_chat_task(&mut self, chat_id: &str, task: &ChatTask) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(
            KIND_CHATS,
            chat_id,
            fields([
                ("assignedBy", opt_str(task.assigned_by.as_deref())),
                ("taskLane", opt_str(task.lane.map(wavex_proto::TaskLane::as_str))),
                ("taskRank", opt_str(task.rank.as_deref())),
            ]),
            same_value,
        )?;
        Ok(true)
    }

    /// The chats of an agent: its main chat and its tasks.
    pub fn agent_chats(&self, agent_id: &str) -> Result<Vec<Chat>, DocError> {
        Ok(self
            .read_chats()?
            .into_iter()
            .filter(|chat| chat.agent_id.as_deref() == Some(agent_id))
            .collect())
    }
}
