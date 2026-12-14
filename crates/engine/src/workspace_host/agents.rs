//! Persistent agents in the workspace registry: saving one, its main chat,
//! and the tasks handed to it.

use serde_json::Value;
use wavex_proto::{Agent, AgentGroup, AgentPlace, AgentsState, ChatTask, TaskLane};

use super::*;
use crate::team_device::{TEAM_KEEPS_AGENTS, TEAM_TAKES_NO_TASKS};

fn other(error: impl std::fmt::Display) -> EngineError {
    EngineError::Other(error.to_string())
}

impl WorkspaceHost {
    pub(crate) async fn lock_cloud_agents(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.inner.cloud_agents.lock().await
    }

    pub(crate) fn persist_agents(&self) -> Result<(), EngineError> {
        self.inner.persist(false).map(drop)
    }

    pub(crate) fn bind_cloud_side_chat(&self, chat: &str, agent: &str) -> Result<(), EngineError> {
        self.mutate(|doc| doc.set_chat_agent(chat, Some(agent)))?;
        Ok(())
    }

    pub fn agent(&self, agent_id: &str) -> Option<Agent> {
        self.read(|doc| doc.agent(agent_id))
    }

    /// Keep a returning assignment from racing the rename of the old folder.
    /// A forgotten agent, an archive or a split home/run assignment proves nothing.
    pub(crate) fn with_other_team_home<T>(&self, id: &str, action: impl FnOnce(&RegistryDoc) -> T) -> Option<T> {
        if !self.connected() || self.team_device().is_none() {
            return None;
        }
        self.read(|doc| {
            let agent = doc.agent(id)?;
            let home = agent.home_device_id.as_str();
            if agent.id != id
                || agent.archived
                || agent.place != AgentPlace::Host
                || home == self.device_id()
                || agent.run_device() != home
                || !home.strip_prefix(wavex_proto::TEAM_DEVICE_PREFIX).is_some_and(|id| !id.is_empty())
                || !doc.read_devices().ok()?.iter().any(|device| device.id == home)
            {
                return None;
            }
            Some(action(doc))
        })
    }

    /// Every agent, archived ones too, oldest first.
    pub fn read_agents(&self) -> Vec<Agent> {
        self.read(|doc| doc.read_agents())
    }

    pub fn read_agent_groups(&self) -> Vec<AgentGroup> {
        self.read(|doc| doc.read_agent_groups())
    }

    pub fn watch_agents(&self) -> watch::Receiver<AgentsState> {
        self.inner.agents_tx.subscribe()
    }

    /// A team's device runs the team's agents and keeps none of them: a team
    /// admin makes and changes them, and the edge takes no `agents` or
    /// `agentGroups` row from a device. Every write of one passes here, so
    /// none is queued that would only be refused.
    pub(crate) fn keeps_agents(&self) -> Result<(), EngineError> {
        if wavex_proto::is_cloud_agent_device(self.device_id()) {
            return Err(EngineError::Other("A Cloud agent is managed on its home computer".into()));
        }
        match self.team_device() {
            Some(_) => Err(EngineError::Other(TEAM_KEEPS_AGENTS.into())),
            None => Ok(()),
        }
    }

    /// Whether `device_id` runs agents: this device, or one that says so.
    fn runs_agents(&self, device_id: &str) -> Result<bool, EngineError> {
        if device_id == self.inner.config.device_id {
            return Ok(true);
        }
        Ok(self.read_devices()?.iter().any(|device| {
            device.id == device_id && device.capabilities.iter().any(|c| c == wavex_proto::capabilities::AGENTS_V1)
        }))
    }

    /// Makes the agent, or changes what `patch` names on it (see
    /// [`wavex_proto::patched_agent`]). A new agent gets its main chat here,
    /// and there is one chief: making an agent the chief unmakes the other.
    pub fn save_agent(&self, agent_id: &str, patch: &Value) -> Result<Agent, EngineError> {
        self.keeps_agents()?;
        let current = self.agent(agent_id);
        let here = &self.inner.config.device_id;
        // A new agent nobody gave a home goes where the person prefers.
        let home = if current.is_none() && patch.get("homeDeviceId").is_none_or(Value::is_null) {
            wavex_proto::home_for_new_agent(&self.read_devices()?, here, Utc::now()).ok_or_else(|| {
                EngineError::Other(
                    "Every computer here takes an agent only when the person places it there: make the agent in Wavex, under Agents, and pick its computer".into(),
                )
            })?
        } else {
            here.clone()
        };
        let agent =
            wavex_proto::patched_agent(current.as_ref(), agent_id, patch, &home, Utc::now()).map_err(other)?;
        if current.is_none() && !self.runs_agents(&agent.home_device_id)? {
            return Err(EngineError::Other(
                "That device's Wavex doesn't run agents yet: update it, or pick another device".into(),
            ));
        }
        let saved = self.mutate(|doc| doc.save_agent(agent)).map_err(other)?;
        if saved.chief && !current.as_ref().is_some_and(|current| current.chief) {
            let others: Vec<Agent> = self.read_agents().into_iter().filter(|a| a.chief && a.id != saved.id).collect();
            for mut other_chief in others {
                other_chief.chief = false;
                self.mutate(|doc| doc.save_agent(other_chief)).map_err(other)?;
            }
        }
        match (&current, saved.main_chat_id.as_deref()) {
            (Some(current), Some(main)) if current.name != saved.name => {
                self.mutate(|doc| doc.rename_chat(main, &saved.name))?;
                Ok(saved)
            }
            (_, Some(_)) => Ok(saved),
            (_, None) => self.make_main_chat(saved),
        }
    }

    /// The agent's main chat, on the device its runs happen on. An agent
    /// that runs in a sandbox or on a Cloud machine has no chat until that
    /// machine exists: its home device makes one then.
    pub(crate) fn make_main_chat(&self, agent: Agent) -> Result<Agent, EngineError> {
        // A team's agent has no main chat: each member has a chat of their own.
        self.keeps_agents()?;
        if agent.run_device().is_empty() || (agent.place != AgentPlace::Host && agent.run_device_id.is_none()) {
            return Ok(agent);
        }
        let chat_id = crate::new_id();
        self.create_chat_hosted(
            &chat_id,
            None,
            Some(agent.run_device()),
            None,
            agent.config.clone(),
            Some(wavex_proto::agent_cwd(&agent.id)),
            None,
            None,
        )?;
        self.mutate(|doc| {
            doc.set_chat_agent(&chat_id, Some(&agent.id))?;
            doc.rename_chat(&chat_id, &agent.name)?;
            doc.set_agent_main_chat(&agent.id, Some(&chat_id));
            Ok::<_, wavex_doc::DocError>(())
        })?;
        Ok(Agent { main_chat_id: Some(chat_id), ..agent })
    }

    /// Archives the agent's main chat and gives it a new one, where it runs
    /// its main chat: what the person asks for, never done on its own. The
    /// old chat stays the agent's, archived, to be read. Answers the agent
    /// as it is now and the chat it had.
    pub fn archive_and_continue_main_chat(&self, agent_id: &str) -> Result<(Agent, Chat), EngineError> {
        self.keeps_agents()?;
        let agent = self.agent(agent_id).ok_or_else(|| EngineError::Other(format!("No agent {agent_id} here")))?;
        if agent.archived {
            return Err(EngineError::Other(format!(
                "{} is archived: bring it back before it carries on in a new main chat",
                agent.name
            )));
        }
        let Some(old_id) = agent.main_chat_id.clone() else {
            return Err(EngineError::Other(format!("{} has no main chat yet", agent.name)));
        };
        let old = self
            .chat(&old_id)?
            .ok_or_else(|| EngineError::Other(format!("{}'s main chat isn't here", agent.name)))?;
        let agent = self.make_main_chat(Agent { main_chat_id: None, ..agent })?;
        if agent.main_chat_id.is_none() {
            return Err(EngineError::Other(format!("{} has nowhere to run a new main chat yet", agent.name)));
        }
        self.mutate(|doc| doc.set_chat_archived(&old_id, true))?;
        Ok((agent, old))
    }

    /// Records where the agent's runs happen once its machine exists, and
    /// makes its main chat there if it has none.
    pub fn set_agent_run_device(&self, agent_id: &str, device_id: Option<&str>) -> Result<Option<Agent>, EngineError> {
        self.keeps_agents()?;
        if !self.mutate(|doc| doc.set_agent_run_device(agent_id, device_id)) {
            return Ok(None);
        }
        match self.agent(agent_id) {
            Some(agent) if agent.main_chat_id.is_none() => self.make_main_chat(agent).map(Some),
            agent => Ok(agent),
        }
    }

    /// Archives the agent with its main chat, or brings both back.
    pub fn set_agent_archived(&self, agent_id: &str, archived: bool) -> Result<bool, EngineError> {
        self.keeps_agents()?;
        let Some(agent) = self.agent(agent_id) else {
            return Ok(false);
        };
        self.mutate(|doc| {
            doc.set_agent_archived(agent_id, archived);
            if let Some(main) = agent.main_chat_id.as_deref() {
                doc.set_chat_archived(main, archived)?;
            }
            Ok::<_, wavex_doc::DocError>(())
        })?;
        Ok(true)
    }

    /// Removes the agent. Its chats stay, as ordinary chats; its folder
    /// stays on its home device.
    pub fn delete_agent(&self, agent_id: &str) -> Result<bool, EngineError> {
        self.keeps_agents()?;
        Ok(self.mutate(|doc| doc.delete_agent(agent_id)))
    }

    /// Brings `device`'s `requests` rows in line with what waits on it for
    /// the person (`crate::request_rows`). Writes nothing where they agree.
    pub fn sync_request_rows(&self, device: &str, waiting: &[wavex_doc::WaitingRequest]) -> Result<(), EngineError> {
        let had = self.read(|doc| doc.request_rows_of(device));
        if had.len() == waiting.len() && waiting.iter().all(|request| had.contains(&request.id)) {
            return Ok(());
        }
        self.mutate(|doc| doc.sync_request_rows(device, waiting)).map(drop).map_err(other)
    }

    pub fn save_agent_group(&self, group_id: &str, patch: &Value) -> Result<AgentGroup, EngineError> {
        self.keeps_agents()?;
        let current = self.read_agent_groups().into_iter().find(|group| group.id == group_id);
        let group = wavex_proto::patched_agent_group(current.as_ref(), group_id, patch, Utc::now()).map_err(other)?;
        self.mutate(|doc| doc.save_agent_group(group)).map_err(other)
    }

    /// Removes the group. Its agents stay, in no group: the id each still
    /// names is cleared with the group, in the same write to the registry.
    ///
    /// Another device may place an agent in the group while this one
    /// removes it, and a registry read as a guest writes no agent at all,
    /// so an agent can still be left naming a group that is gone. Whoever
    /// reads an agent goes on taking such an id for no group.
    pub fn delete_agent_group(&self, group_id: &str) -> Result<bool, EngineError> {
        self.keeps_agents()?;
        Ok(self.mutate(|doc| {
            if !doc.delete_agent_group(group_id) {
                return false;
            }
            for mut agent in doc.read_agents() {
                if agent.group_id.as_deref() != Some(group_id) {
                    continue;
                }
                agent.group_id = None;
                // One that can't be saved is left as it is: the group is
                // gone either way, and its id reads as no group.
                if let Err(error) = doc.save_agent(agent) {
                    tracing::warn!(%error, group = %group_id, "an agent's group wasn't cleared with the group");
                }
            }
            true
        }))
    }

    /// Resolve the entire ancestry in one registry snapshot, including
    /// when a review already holds its lock. Only a known, unowned root
    /// means a personal chat. A missing link or cycle proves no such thing.
    pub(crate) fn chat_binding_in(doc: &RegistryDoc, chat_id: &str) -> Option<Option<String>> {
        let mut next = chat_id.to_owned();
        for _ in 0..16 {
            let chat = doc.chat(&next).ok()??;
            if chat.agent_id.is_some() || chat.parent_chat_id.is_none() {
                return Some(chat.agent_id);
            }
            next = chat.parent_chat_id?;
        }
        None
    }

    pub(crate) fn chat_binding(&self, chat_id: &str) -> Option<Option<String>> {
        self.read(|doc| Self::chat_binding_in(doc, chat_id))
    }

    /// The nearest agent the chat acts for, if it still exists.
    pub fn agent_of_chat(&self, chat_id: &str) -> Option<Agent> {
        self.chat_owner(chat_id).flatten()
    }

    /// Ties the hidden chat a call with an agent is held through to that
    /// agent, so its persona, its servers and its standing with the gate go
    /// by the agent. Only such a chat: any other would be handed over whole.
    pub fn set_voice_chat_agent(&self, chat_id: &str, agent_id: &str) -> Result<bool, EngineError> {
        // No call is held with a team's agent: it has no main chat to hand on to.
        if !wavex_proto::voice::is_agent_voice_chat(chat_id) || self.team_device().is_some() {
            return Ok(false);
        }
        Ok(self.mutate(|doc| doc.set_chat_agent(chat_id, Some(agent_id)))?)
    }

    /// Whose `chat_id` is: the agent it is tied to, or the one the nearest
    /// chat it descends from is tied to, since a chat an agent starts acts
    /// for that agent. `Some(None)` is a missing agent or broken ancestry.
    /// `None` is a chat known to have no agent.
    pub fn chat_owner(&self, chat_id: &str) -> Option<Option<Agent>> {
        self.read(|doc| match Self::chat_binding_in(doc, chat_id) {
            Some(id) => id.map(|id| doc.agent(&id)),
            None => Some(None),
        })
    }

    /// The MCP servers `chat_id` is limited to, by id: `None` is every one.
    /// Servers are open until the person limits an agent to some, so a chat
    /// whose agent is gone is an ordinary chat again.
    ///
    /// On a team's device nothing is open: a member isn't trusted with what
    /// the computer is connected to, so a chat reaches the servers a team
    /// admin named for the agent of its member's thread, and a chat that is
    /// no member's, or whose agent was named none, reaches none.
    pub fn allowed_servers(&self, chat_id: &str) -> Option<Vec<String>> {
        if self.team_device().is_some() {
            let named = self
                .hosted_member_thread(chat_id)
                .and_then(|thread| self.agent(&thread.agent_id))
                .and_then(|agent| agent.allowed_servers);
            return Some(named.unwrap_or_default());
        }
        self.read(|doc| match Self::chat_binding_in(doc, chat_id) {
            Some(Some(id)) => doc.agent(&id)?.allowed_servers,
            Some(None) => None,
            // Preserve the existing default for an unknown chat, but never
            // widen a known child's reach while waiting for its parent.
            None if matches!(doc.chat(chat_id), Ok(None)) => None,
            None => Some(Vec::new()),
        })
    }

    /// A new chat that is one task for `agent`, on the device its runs
    /// happen on and in its folder. `assigned_by` is the chat that handed it
    /// over; `None` is the person.
    pub fn create_agent_task(
        &self,
        agent: &Agent,
        chat_id: &str,
        title: Option<&str>,
        assigned_by: Option<&str>,
    ) -> Result<(), EngineError> {
        // A task is a chat of nobody's: on a team's device every chat is a
        // member's, started by that member.
        if self.team_device().is_some() {
            return Err(EngineError::Other(TEAM_TAKES_NO_TASKS.into()));
        }
        if agent.archived {
            return Err(EngineError::Other(format!("{} is archived: bring it back before handing it work", agent.name)));
        }
        if agent.run_device().is_empty() || (agent.place != AgentPlace::Host && agent.run_device_id.is_none()) {
            return Err(EngineError::Other(format!("{} has no machine to run on yet", agent.name)));
        }
        // Naming a chat that exists would hand that chat, and all it holds,
        // to the agent.
        if self.chat(chat_id)?.is_some() || self.chat_deleted(chat_id) {
            return Err(EngineError::Other("A task is a new chat: that chat id is taken".into()));
        }
        self.create_chat_hosted(
            chat_id,
            None,
            Some(agent.run_device()),
            None,
            agent.config.clone(),
            Some(wavex_proto::agent_cwd(&agent.id)),
            None,
            None,
        )?;
        // No lane: the board puts it where the chat itself is, until the
        // person moves it by hand.
        let task = ChatTask { assigned_by: assigned_by.map(str::to_owned), ..Default::default() };
        self.mutate(|doc| {
            doc.set_chat_agent(chat_id, Some(&agent.id))?;
            doc.set_chat_task(chat_id, &task)?;
            if let Some(title) = title.map(str::trim).filter(|title| !title.is_empty()) {
                doc.rename_chat(chat_id, title)?;
            }
            Ok::<_, wavex_doc::DocError>(())
        })?;
        Ok(())
    }

    /// Moves a task on its agent's board. Who handed it over stays.
    pub fn set_chat_task(&self, chat_id: &str, lane: Option<TaskLane>, rank: Option<&str>) -> Result<bool, EngineError> {
        let Some(chat) = self.chat(chat_id)? else {
            return Ok(false);
        };
        let task = ChatTask {
            assigned_by: chat.task.and_then(|task| task.assigned_by),
            lane,
            rank: rank.map(str::to_owned),
            needs: None,
        };
        Ok(self.mutate(|doc| doc.set_chat_task(chat_id, &task))?)
    }

    /// Says what the chat's agent needs the person for (`needs_you`), or
    /// with nothing to say clears it. False when there is no such chat.
    pub fn set_chat_needs(&self, chat_id: &str, needs: Option<&str>) -> Result<bool, EngineError> {
        let needs = needs.and_then(wavex_proto::task_needs);
        Ok(self.mutate(|doc| doc.set_chat_needs(chat_id, needs.as_deref()))?)
    }

    /// The person wrote to the chat: whatever its agent needed them for,
    /// they are there now.
    pub fn person_wrote(&self, chat_id: &str) {
        let waits = self.chat(chat_id).ok().flatten().and_then(|chat| chat.task).is_some_and(|task| task.needs.is_some());
        if waits && let Err(error) = self.set_chat_needs(chat_id, None) {
            tracing::warn!(%error, chat = %chat_id, "agents: what the chat needed the person for wasn't cleared");
        }
    }
}
