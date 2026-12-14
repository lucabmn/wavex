//! What a phone changes about the persistent agents: making and changing an
//! agent, putting one away or back, deleting it, its groups, and the tasks
//! handed to it.
//!
//! Private Cloud changes go to the home engine (cloud_agents.rs). Local
//! changes are writes to the workspace registry, as the desktop's engine makes
//! it (`crates/engine/src/workspace_host/agents.rs`, which the desktop's
//! `Mutate` ops reach): the device the agent lives on hears of it there and
//! does the rest (a sandbox made or stopped, a chat run). So a write needs
//! no device to be on; what it checks first is that the device it is for
//! can do it at all. What the other devices do on the person's word (a
//! sandbox started, a server added) is in `machines.rs`.

use chrono::Utc;
use serde_json::{Map, Value, json};
use wavex_doc::SaveAgentError;
use wavex_proto::{Agent, AgentError, AgentPlace, Chat, ChatConfig, ChatTask, Device, TaskLane, capabilities};

use crate::client::Client;
use crate::error::ClientError;

/// A failed call can include a lost reply after a remote write.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AgentsError {
    /// No such agent, group, chat or device here.
    #[error("not found: {0}")]
    NotFound(String),
    #[error("{0}")]
    InvalidArgument(String),
    /// The device that would do it can't: a Wavex too old for it, or not
    /// that kind of device. `capability` is what it doesn't say it has,
    /// when that is the reason.
    #[error("{reason}")]
    Unsupported { device_id: String, capability: Option<String>, reason: String },
    /// The device that would do it isn't reachable now.
    #[error("{reason}")]
    Offline { device_id: String, reason: String },
    /// Refused as asked: by the rules every device keeps (a name that is
    /// empty, instructions that are too long, where an agent runs once it
    /// is made), by the device that was asked, or by the edge.
    #[error("{reason}")]
    Refused { reason: String },
    #[error("network: {0}")]
    Network(String),
    #[error("auth: {0}")]
    Auth(String),
    #[error("{0}")]
    Internal(String),
}

pub type AgentsResult<T> = std::result::Result<T, AgentsError>;

impl AgentsError {
    pub(crate) fn refused(reason: impl Into<String>) -> Self {
        AgentsError::Refused { reason: reason.into() }
    }

    /// A device's answer that wasn't a yes. `method` is stripped from the
    /// words the relay puts before the device's own.
    pub(crate) fn of_host(device_id: &str, method: &str, err: ClientError) -> Self {
        match err {
            ClientError::HostUnavailable(_) => AgentsError::Offline {
                device_id: device_id.to_owned(),
                reason: "That device isn't reachable right now: try again once it's on".into(),
            },
            ClientError::Unsupported(_) => AgentsError::Unsupported {
                device_id: device_id.to_owned(),
                capability: None,
                reason: "That device's Wavex can't do this yet: update it".into(),
            },
            ClientError::HostError(words) => {
                let words = words.strip_prefix(&format!("{method}: ")).unwrap_or(&words).to_owned();
                AgentsError::Refused { reason: words }
            }
            ClientError::NotFound(what) => AgentsError::NotFound(what),
            ClientError::InvalidArgument(why) => AgentsError::InvalidArgument(why),
            ClientError::Network(why) => AgentsError::Network(why),
            ClientError::Auth(why) => AgentsError::Auth(why),
            other => AgentsError::Internal(other.to_string()),
        }
    }
}

impl From<AgentError> for AgentsError {
    fn from(error: AgentError) -> Self {
        AgentsError::refused(error.message())
    }
}

impl From<SaveAgentError> for AgentsError {
    fn from(error: SaveAgentError) -> Self {
        match error {
            SaveAgentError::Doc(error) => AgentsError::Internal(error.to_string()),
            other => AgentsError::refused(other.to_string()),
        }
    }
}

impl From<wavex_doc::DocError> for AgentsError {
    fn from(error: wavex_doc::DocError) -> Self {
        AgentsError::Internal(error.to_string())
    }
}

/// What the person's devices answer when none of them takes a new agent by
/// itself (the engine's own words, `save_agent`).
pub(crate) const NO_HOME: &str =
    "Every computer here takes an agent only when you place it there: pick the computer it lives on";
const CLOUD_HOME_REQUIRED: &str = "Manage Cloud agents through their home computer";
const MOVED: &str = "Where an agent runs is fixed when it's made: make a new agent to run it somewhere else";

/// An agent as the editor saves it: every field the editor shows, as the
/// person left it. Fields it doesn't show stay as they are.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentDraft {
    pub name: String,
    pub role: Option<String>,
    pub instructions: String,
    /// What a new chat of the agent starts with; `None` is its device's own.
    pub config: Option<ChatConfig>,
    /// Where a new agent lives; `None` lets the person's devices pick by how
    /// readily each takes one. An agent's home is fixed once it is made.
    pub home_device_id: Option<String>,
    /// Where its runs happen; fixed once it is made.
    pub place: AgentPlace,
    pub group_id: Option<String>,
    pub voice: Option<String>,
    pub emoji: Option<String>,
    /// Its own colour; `None` is the one its id lands on.
    pub hue: Option<String>,
    /// Whether it is the chief. There is one: making this one the chief
    /// unmakes the one before.
    pub chief: bool,
    /// The integrations its chats may use; `None` is none.
    pub allowed_integrations: Option<Vec<String>>,
    /// The MCP servers its chats may use; `None` is every enabled one.
    pub allowed_servers: Option<Vec<String>>,
}

impl AgentDraft {
    /// The fields a save names, as `saveAgent` takes them: `null` clears.
    pub(crate) fn patch(&self, current: Option<&Agent>) -> Value {
        let text = |value: &Option<String>| match value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            Some(value) => json!(value),
            None => Value::Null,
        };
        // An emoji or an image, never both: an image the agent has stays
        // until the person picks an emoji.
        let image = current.and_then(|agent| agent.icon.as_ref()).and_then(|icon| icon.image.clone());
        let emoji = self.emoji.as_deref().map(str::trim).filter(|e| !e.is_empty());
        let hue = self.hue.as_deref().map(str::trim).filter(|h| !h.is_empty());
        let mut icon = Map::new();
        match (emoji, image) {
            (Some(emoji), _) => {
                icon.insert("emoji".into(), json!(emoji));
            }
            (None, Some(image)) => {
                icon.insert("image".into(), json!(image));
            }
            (None, None) => {}
        }
        if let Some(hue) = hue {
            icon.insert("hue".into(), json!(hue));
        }
        let mut patch = json!({
            "name": self.name,
            "role": text(&self.role),
            "instructions": self.instructions,
            "config": self.config.as_ref().map_or(Value::Null, |c| serde_json::to_value(c).unwrap_or(Value::Null)),
            "place": self.place,
            "groupId": text(&self.group_id),
            "voice": text(&self.voice),
            "icon": if icon.is_empty() { Value::Null } else { Value::Object(icon) },
            "chief": self.chief,
            "allowedIntegrations": self.allowed_integrations,
            "allowedServers": self.allowed_servers,
        });
        if current.is_none()
            && let Some(home) = self.home_device_id.as_deref()
        {
            patch["homeDeviceId"] = json!(home);
        }
        patch
    }
}

/// A group as the editor saves it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentGroupDraft {
    pub name: String,
    pub hue: Option<String>,
    pub lead_agent_id: Option<String>,
}

/// A computer an agent can be made to live on, with what it can do.
/// An agent's main chat archived and a new one started
/// ([`Client::archive_and_continue_main_chat`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainChatContinued {
    pub agent_id: String,
    /// The new main chat, which the agent carries on in.
    pub main_chat_id: String,
    /// The one before it, archived and still there to read.
    pub previous_chat_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentHome {
    pub device_id: String,
    pub name: String,
    pub online: bool,
    /// Its Wavex runs agents (`agents-v1`); one that doesn't is listed so
    /// the editor can say why it can't be picked.
    pub runs_agents: bool,
    /// It runs sandbox machines for the agents at home on it.
    pub runs_sandboxes: bool,
    /// Where a new agent nobody places goes now.
    pub is_default: bool,
}

/// The id of a new row: the shape the registry and the agents' folders take.
fn new_row_id() -> String {
    crate::new_id()
}

impl Client {
    pub(crate) fn device_row(&self, device_id: &str) -> Option<Device> {
        let (state, _) = self.inner.workspace.state();
        state.devices.iter().find(|device| device.id == device_id).cloned()
    }

    pub(crate) fn device_name(&self, device: &Device) -> String {
        crate::workspace::device_display_name(device).unwrap_or_else(|| "That device".to_owned())
    }

    /// Whether `device_id` is on now, as the workspace shows it.
    pub(crate) fn device_on(&self, device_id: &str) -> bool {
        crate::workspace::device_online(device_id, &self.inner.workspace.presence(), self.device_id(), crate::now_ms())
    }

    /// The device, when it says it can do `capability`; otherwise why not.
    pub(crate) fn device_that(
        &self,
        device_id: &str,
        capability: &str,
        cannot: impl FnOnce(&str) -> String,
    ) -> AgentsResult<Device> {
        let device = self.device_row(device_id).ok_or_else(|| AgentsError::NotFound(device_id.to_owned()))?;
        if !device.supports(capability) {
            return Err(AgentsError::Unsupported {
                device_id: device_id.to_owned(),
                capability: Some(capability.to_owned()),
                reason: cannot(&self.device_name(&device)),
            });
        }
        Ok(device)
    }

    /// `device`, when it is on to be asked now.
    pub(crate) fn reachable(&self, device: &Device) -> AgentsResult<()> {
        if self.device_on(&device.id) {
            return Ok(());
        }
        Err(AgentsError::Offline {
            device_id: device.id.clone(),
            reason: format!("{} isn't reachable right now: try again once it's on", self.device_name(device)),
        })
    }

    /// The computers an agent can be made to live on, by name, and which of
    /// them a new agent nobody places goes to.
    pub fn agent_homes(&self) -> Vec<AgentHome> {
        let (state, _) = self.inner.workspace.state();
        let default = wavex_proto::home_for_new_agent(&state.devices, self.device_id(), Utc::now())
            .filter(|id| id != self.device_id());
        let tree = self.workspace().device_tree.clone();
        tree.computers
            .iter()
            .filter_map(|computer| state.devices.iter().find(|d| d.id == computer.device.id))
            .map(|device| AgentHome {
                device_id: device.id.clone(),
                name: self.device_name(device),
                online: self.device_on(&device.id),
                runs_agents: device.supports(capabilities::AGENTS_V1),
                runs_sandboxes: device.supports(capabilities::SANDBOX_DEVICE_V1),
                is_default: default.as_deref() == Some(device.id.as_str()),
            })
            .collect()
    }

    /// Makes an agent (`agent_id` `None`) or changes one, as the desktop's
    /// `saveAgent` does, and returns its id. A new agent that runs on its
    /// computer gets its main chat there; one in a sandbox gets it once its
    /// computer has made the machine.
    pub fn save_agent(&self, agent_id: Option<&str>, draft: &AgentDraft) -> AgentsResult<String> {
        let roster = self.inner.workspace.roster();
        let current = match agent_id {
            Some(id) => Some(
                roster
                    .agents
                    .iter()
                    .find(|agent| agent.id == id)
                    .cloned()
                    .ok_or_else(|| AgentsError::NotFound(id.to_owned()))?,
            ),
            None => None,
        };
        let id = agent_id.map_or_else(new_row_id, str::to_owned);
        let home = match (&current, draft.home_device_id.as_deref()) {
            (Some(current), Some(home)) if home != current.home_device_id => return Err(AgentsError::refused(MOVED)),
            (Some(current), _) => current.home_device_id.clone(),
            (None, Some(home)) => home.to_owned(),
            (None, None) => {
                let (state, _) = self.inner.workspace.state();
                wavex_proto::home_for_new_agent(&state.devices, self.device_id(), Utc::now())
                    .filter(|home| home != self.device_id())
                    .ok_or_else(|| AgentsError::refused(NO_HOME))?
            }
        };
        if current.is_none() {
            if home.starts_with(wavex_proto::CLOUD_AGENT_DEVICE_PREFIX) {
                return Err(AgentsError::refused("Choose a personal home computer"));
            }
            self.device_that(&home, capabilities::AGENTS_V1, |name| {
                format!("{name}'s Wavex doesn't run agents yet: update it, or pick another device")
            })?;
            match draft.place {
                AgentPlace::Host => {}
                AgentPlace::Sandbox => {
                    self.device_that(&home, capabilities::SANDBOX_DEVICE_V1, |name| {
                        format!("{name} can't run sandboxes yet")
                    })?;
                }
                AgentPlace::Cloud => {
                    return Err(AgentsError::Unsupported {
                        device_id: home,
                        capability: None,
                        reason: CLOUD_HOME_REQUIRED.into(),
                    });
                }
                AgentPlace::Unknown => return Err(AgentError::Place.into()),
            }
        }
        let now = Utc::now();
        let agent = wavex_proto::patched_agent(current.as_ref(), &id, &draft.patch(current.as_ref()), &home, now)?;
        let renamed = current.as_ref().is_some_and(|current| current.name != agent.name);
        let saved = self.inner.workspace.mutate(|doc| -> AgentsResult<Agent> {
            if draft.place == AgentPlace::Cloud || doc.agent(&id).is_some_and(|a| a.place == AgentPlace::Cloud) {
                return Err(AgentsError::refused(CLOUD_HOME_REQUIRED));
            }
            if agent.chief && !current.as_ref().is_some_and(|a| a.chief)
                && doc.read_agents().iter().any(|a| a.chief && a.place == AgentPlace::Cloud)
            {
                return Err(AgentsError::refused("Remove the Cloud agent as chief first"));
            }
            let saved = doc.save_agent(agent)?;
            // One chief: making this one the chief unmakes the others.
            if saved.chief && !current.as_ref().is_some_and(|current| current.chief) {
                for mut other in doc.read_agents().into_iter().filter(|a| a.chief && a.id != saved.id) {
                    other.chief = false;
                    doc.save_agent(other)?;
                }
            }
            match saved.main_chat_id.as_deref() {
                Some(main) if renamed => {
                    doc.rename_chat(main, &saved.name)?;
                }
                Some(_) => {}
                // A machine of its own makes its main chat once it is there.
                None if saved.place != AgentPlace::Host && saved.run_device_id.is_none() => {}
                None => {
                    let chat = agent_chat(&saved, new_row_id(), Some(saved.name.clone()));
                    doc.upsert_chat(&chat)?;
                    doc.set_chat_agent(&chat.id, Some(&saved.id))?;
                    doc.set_agent_main_chat(&saved.id, Some(&chat.id));
                }
            }
            Ok(saved)
        })?;
        self.inner.after_registry_write();
        Ok(saved.id)
    }

    /// Puts the agent away with its main chat, or brings both back. Its
    /// computer stops a sandbox it runs in and keeps the machine's disk.
    pub fn set_agent_archived(&self, agent_id: &str, archived: bool) -> AgentsResult<()> {
        let agent = self.agent_row(agent_id)?;
        self.inner.workspace.mutate(|doc| -> AgentsResult<()> {
            Self::local_agent(doc, agent_id)?;
            doc.set_agent_archived(agent_id, archived);
            if let Some(main) = agent.main_chat_id.as_deref() {
                doc.set_chat_archived(main, archived)?;
            }
            Ok(())
        })?;
        self.inner.after_registry_write();
        Ok(())
    }

    /// Deletes the agent. Its chats stay as ordinary chats and its folder on
    /// its computer; its computer deletes a sandbox it ran in, disk and all.
    pub fn delete_agent(&self, agent_id: &str) -> AgentsResult<()> {
        if !self.inner.workspace.mutate(|doc| -> AgentsResult<bool> {
            Self::local_agent(doc, agent_id)?;
            Ok(doc.delete_agent(agent_id))
        })? {
            return Err(AgentsError::NotFound(agent_id.to_owned()));
        }
        self.inner.after_registry_write();
        Ok(())
    }

    /// Archives the agent's main chat and starts a new one it carries on
    /// in, which begins with a note of where the old one is; what the
    /// agent keeps for the long run stays in its folder. Asked of the
    /// agent's home device, which does it (`ArchiveAndContinueMainChat`);
    /// it refuses while the main chat is busy (a turn running, messages
    /// waiting, a question open), in its own words ([`AgentsError::Refused`]).
    /// Returns once this device's registry shows the new chat, or after a
    /// few seconds without it.
    pub async fn archive_and_continue_main_chat(&self, agent_id: &str) -> AgentsResult<MainChatContinued> {
        let method = wavex_rpc::methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT;
        let agent = self.agent_row(agent_id)?;
        let home = agent.home_device_id.clone();
        let mut params = json!({ "agentId": agent_id });
        if agent.place == AgentPlace::Cloud {
            if !self.cloud_agent_home(&home) || !crate::cloud_agents::valid_machine(agent.run_device()) {
                return Err(AgentsError::refused("Wait for the home computer to connect the Cloud machine"));
            }
            params["targetDeviceId"] = json!(home);
        }
        let device = self.device_row(&home).ok_or_else(|| AgentsError::NotFound(home.clone()))?;
        self.reachable(&device)?;
        let reply = self
            .inner
            .host_rpc(&home, method, params)
            .await
            .map_err(|err| match err {
                ClientError::Unsupported(_) => AgentsError::Unsupported {
                    device_id: home.clone(),
                    capability: None,
                    reason: format!(
                        "{} needs a newer Wavex to start a new main chat: update Wavex there",
                        self.device_name(&device)
                    ),
                },
                other => AgentsError::of_host(&home, method, other),
            })?;
        let id = |key: &str| {
            reply[key]
                .as_str()
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| AgentsError::Internal(format!("{method}: no {key} in the answer")))
        };
        let continued = MainChatContinued {
            agent_id: agent_id.to_owned(),
            main_chat_id: id("mainChatId")?,
            previous_chat_id: id("previousChatId")?,
        };
        // The home device wrote it to the registry; the app opens the new
        // chat next, which this device has to know of by then.
        for _ in 0..50 {
            if self.inner.workspace.chat(&continued.main_chat_id).is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        Ok(continued)
    }

    fn local_agent(doc: &wavex_doc::RegistryDoc, id: &str) -> AgentsResult<()> {
        let agent = doc.agent(id).ok_or_else(|| AgentsError::NotFound(id.into()))?;
        if !matches!(agent.place, AgentPlace::Host | AgentPlace::Sandbox) {
            return Err(AgentsError::refused("Manage this agent through its home computer"));
        }
        Ok(())
    }

    pub(crate) fn agent_row(&self, agent_id: &str) -> AgentsResult<Agent> {
        self.inner
            .workspace
            .roster()
            .agents
            .iter()
            .find(|agent| agent.id == agent_id)
            .cloned()
            .ok_or_else(|| AgentsError::NotFound(agent_id.to_owned()))
    }

    /// Makes a group (`group_id` `None`) or changes one; returns its id.
    pub fn save_agent_group(&self, group_id: Option<&str>, draft: &AgentGroupDraft) -> AgentsResult<String> {
        let roster = self.inner.workspace.roster();
        let current = match group_id {
            Some(id) => Some(
                roster
                    .groups
                    .iter()
                    .find(|group| group.id == id)
                    .cloned()
                    .ok_or_else(|| AgentsError::NotFound(id.to_owned()))?,
            ),
            None => None,
        };
        let id = group_id.map_or_else(new_row_id, str::to_owned);
        let opt = |value: &Option<String>| {
            value.as_deref().map(str::trim).filter(|v| !v.is_empty()).map_or(Value::Null, |v| json!(v))
        };
        let patch = json!({ "name": draft.name, "hue": opt(&draft.hue), "leadAgentId": opt(&draft.lead_agent_id) });
        let group = wavex_proto::patched_agent_group(current.as_ref(), &id, &patch, Utc::now())?;
        let saved = self.inner.workspace.mutate(|doc| doc.save_agent_group(group))?;
        self.inner.after_registry_write();
        Ok(saved.id)
    }

    /// Deletes the group. Its agents stay, in no group.
    pub fn delete_agent_group(&self, group_id: &str) -> AgentsResult<()> {
        let deleted = self.inner.workspace.mutate(|doc| -> AgentsResult<bool> {
            if !doc.delete_agent_group(group_id) {
                return Ok(false);
            }
            for mut agent in doc.read_agents().into_iter().filter(|a| {
                a.place != AgentPlace::Cloud && a.group_id.as_deref() == Some(group_id)
            }) {
                agent.group_id = None;
                // One that can't be saved keeps the id, which reads as no group.
                if let Err(error) = doc.save_agent(agent) {
                    tracing::warn!(%error, group = %group_id, "an agent's group wasn't cleared with the group");
                }
            }
            Ok(true)
        })?;
        if !deleted {
            return Err(AgentsError::NotFound(group_id.to_owned()));
        }
        self.inner.after_registry_write();
        Ok(())
    }

    /// Hands the agent a task: a new chat of its own on the machine its runs
    /// happen on, which the app opens for the person to write the task in.
    /// Returns the chat's id.
    pub fn create_agent_task(&self, agent_id: &str, title: Option<&str>) -> AgentsResult<String> {
        let agent = self.agent_row(agent_id)?;
        if agent.archived {
            return Err(AgentsError::refused(format!(
                "{} is archived: bring it back before handing it work",
                agent.name
            )));
        }
        if (agent.place != AgentPlace::Host && agent.run_device_id.is_none())
            || (agent.place == AgentPlace::Cloud && !crate::cloud_agents::valid_machine(agent.run_device()))
        {
            return Err(AgentsError::refused(format!("{} has no machine to run on yet", agent.name)));
        }
        self.device_that(&agent.home_device_id, capabilities::AGENTS_V1, |name| {
            format!("{name}'s Wavex doesn't run agents yet: update it to hand this agent work")
        })?;
        let title = title.map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
        let chat = agent_chat(&agent, new_row_id(), title);
        self.inner.workspace.mutate(|doc| -> AgentsResult<()> {
            doc.upsert_chat(&chat)?;
            doc.set_chat_agent(&chat.id, Some(&agent.id))?;
            // No lane: the board puts it where the chat itself is, until the
            // person moves it by hand.
            doc.set_chat_task(&chat.id, &ChatTask::default())?;
            Ok(())
        })?;
        self.inner.after_registry_write();
        Ok(chat.id)
    }

    /// Puts a task in a lane of its agent's board by hand, at `rank` among
    /// the cards there; `None` hands it back to where its chat is. Who
    /// handed it over, and what the agent needs of the person, stay.
    pub fn set_task_lane(&self, chat_id: &str, lane: Option<TaskLane>, rank: Option<&str>) -> AgentsResult<()> {
        let chat = self.inner.workspace.chat(chat_id).ok_or_else(|| AgentsError::NotFound(chat_id.to_owned()))?;
        if chat.agent_id.is_none() {
            return Err(AgentsError::InvalidArgument("That chat is no agent's task".into()));
        }
        let task = ChatTask {
            lane,
            rank: rank.map(str::trim).filter(|r| !r.is_empty()).map(str::to_owned),
            ..chat.task.unwrap_or_default()
        };
        self.inner.workspace.mutate(|doc| doc.set_chat_task(chat_id, &task))?;
        self.inner.after_registry_write();
        Ok(())
    }
}

/// A new chat of `agent`'s, in its folder on the machine its runs happen on.
fn agent_chat(agent: &Agent, id: String, title: Option<String>) -> Chat {
    Chat {
        id,
        device_id: agent.run_device().to_owned(),
        title,
        archived: false,
        cwd: Some(wavex_proto::agent_cwd(&agent.id)),
        branch: None,
        checkout_id: None,
        source_context: None,
        config: agent.config.clone(),
        last_message_preview: None,
        last_message_at: None,
        created_at: Utc::now(),
        harness_session_id: None,
        harness_session_cwd: None,
        harness_session_harness: None,
        space_id: None,
        last_seen_at: None,
        room_gen: Some(2),
        parent_chat_id: None,
        child_kind: None,
        sleep: None,
        agent_id: None,
        task: None,
        member_id: None,
    }
}
