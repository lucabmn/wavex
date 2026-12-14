//! Private machines belong to agents, never to project sessions. Only the
//! home may write their assignment, create a chat or change the reservation.
use std::collections::HashSet;

use serde_json::{Value, json};
use wavex_proto::{Agent, AgentPlace, CloudAgentSession, CloudAgentSessions, CloudState, capabilities};
use wavex_rpc::methods;

use crate::{AgentDraft, AgentsError, AgentsResult, Client};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudAgentModel {
    pub harness: String,
    pub id: String,
    pub label: String,
    pub reasoning_levels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudAgentOffer {
    pub home: String,
    pub cost: String,
    pub models: Vec<CloudAgentModel>,
}

/// The home must receive exactly the decision confirmed on the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudCommand {
    Wake,
    Sleep,
    Retry,
    SetUp,
    StartFresh,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CloudAgentMachine {
    pub agent_id: String,
    pub device_id: String,
    pub status: String,
    pub command: Option<CloudCommand>,
    pub expires_at: Option<f64>,
}

pub(crate) fn valid_machine(device: &str) -> bool {
    device.strip_prefix(wavex_proto::CLOUD_AGENT_DEVICE_PREFIX).is_some_and(|suffix| {
        uuid::Uuid::try_parse(suffix).is_ok_and(|id| {
            id.get_version_num() == 4 && id.get_variant() == uuid::Variant::RFC4122 && id.to_string() == suffix
        })
    })
}

fn changed() -> AgentsError {
    AgentsError::refused("The Cloud agent or its machine changed. Refresh and try again")
}

// A stale main chat or task can still be open while the home reconciles.
// Check the chat at send time too, before adding anything to the outbox.
pub(crate) fn check_assignment(client: &crate::client::ClientInner, chat: &wavex_proto::Chat) -> crate::error::Result<()> {
    let private = chat.device_id.starts_with(wavex_proto::CLOUD_AGENT_DEVICE_PREFIX);
    if !private && chat.agent_id.is_none() { return Ok(()); }
    let roster = client.workspace.roster();
    let owner = roster.agents.iter().find(|a| Some(&a.id) == chat.agent_id.as_ref());
    if private || owner.is_some_and(|a| a.place == AgentPlace::Cloud) {
        if owner.is_some_and(|a| a.place == AgentPlace::Cloud && !a.archived
            && valid_machine(a.run_device()) && a.run_device() == chat.device_id)
        {
            return Ok(());
        }
        return Err(crate::ClientError::InvalidArgument("This Cloud agent has no active machine for this chat".into()));
    }
    Ok(())
}

fn valid_session(s: &CloudAgentSession) -> bool {
    wavex_proto::valid_agent_id(&s.agent_id) && valid_machine(&s.device_id)
        && s.details.get("reach").is_none_or(|reach| reach == "isolated")
}

fn machine(agent: &Agent, session: Option<&CloudAgentSession>) -> CloudAgentMachine {
    use CloudCommand::*;
    let pending = agent.run_device_id.is_none();
    let mut row = CloudAgentMachine {
        agent_id: agent.id.clone(),
        device_id: agent.run_device_id.clone().unwrap_or_default(),
        status: "Machine status unavailable. Check the home computer.".into(),
        command: None,
        expires_at: None,
    };
    let Some(s) = session else {
        if pending {
            row.status = "Waiting for the home computer to connect the Cloud machine.".into();
            row.command = (!agent.archived).then_some(SetUp);
        }
        return row;
    };
    if !pending && row.device_id != s.device_id {
        return row;
    }
    row.device_id.clone_from(&s.device_id);
    row.expires_at = s.expires_at;
    let (state, command) = match s.state {
        CloudState::Ready => ("Awake", Some(Sleep)),
        CloudState::Sleeping => ("Asleep", Some(Wake)),
        CloudState::Error => ("Machine error", Some(Retry)),
        CloudState::DataExpired => ("Files expired", Some(StartFresh)),
        CloudState::Off => ("Off", None),
        CloudState::Provisioning => ("Setting up", None),
        CloudState::Starting => ("Starting", None),
        CloudState::Stopping => ("Going to sleep", None),
        CloudState::Deleting => ("Deleting", None),
        CloudState::Unknown => ("Unknown machine state", None),
    };
    row.status = state.into();
    if s.wake_blocked.is_some() {
        row.status.push_str(" · Can't wake. Check the disk space this machine needs.");
    } else {
        row.command = command.filter(|c| !agent.archived || *c == Sleep);
    }
    if let Some(error) = &s.error {
        row.status.push_str(" · ");
        row.status.push_str(error);
    }
    if pending {
        row.status.push_str(" · Waiting for the home computer to connect the machine.");
    }
    row
}

impl Client {
    pub fn cloud_agent_home(&self, home: &str) -> bool {
        self.cloud_home(home).is_ok()
    }

    fn cloud_home(&self, home: &str) -> AgentsResult<()> {
        if self.inner.cancel.is_cancelled() || self.inner.is_demo() || !self.inner.network_online()
            || !self.inner.is_foreground() || home == self.device_id()
        {
            return Err(AgentsError::refused("Connect to your Wavex account to manage Cloud agents"));
        }
        let device = self.device_that(home, capabilities::CLOUD_AGENTS_V1, |name| {
            format!("Update Wavex on {name} to use Cloud agents")
        })?;
        if !crate::workspace::takes_placement(&device) || wavex_proto::is_enrolled_computer(home)
            || !device.supports(capabilities::AGENTS_V1)
        {
            return Err(AgentsError::refused("Choose a personal home computer"));
        }
        self.reachable(&device)
    }

    fn cloud_row(&self, home: &str, id: &str) -> AgentsResult<Agent> {
        self.cloud_home(home)?;
        let agent = self.agent_row(id)?;
        if agent.home_device_id != home || agent.place != AgentPlace::Cloud
            || agent.run_device_id.as_deref().is_some_and(|id| !valid_machine(id))
        {
            return Err(changed());
        }
        Ok(agent)
    }

    async fn home_call(&self, home: &str, method: &str, mut params: Value) -> AgentsResult<Value> {
        self.cloud_home(home)?;
        params["targetDeviceId"] = json!(home);
        let reply = self.inner.host_rpc(home, method, params).await
            .map_err(|e| AgentsError::of_host(home, method, e))?;
        self.cloud_home(home)?;
        Ok(reply)
    }

    async fn cloud_list(&self, home: &str) -> AgentsResult<Vec<CloudAgentSession>> {
        let reply = self.home_call(home, methods::LIST_CLOUD_AGENT_SESSIONS, json!({})).await?;
        let list: CloudAgentSessions = serde_json::from_value(reply).map_err(|_| changed())?;
        if !list.available || list.unavailable.is_some() {
            return Err(AgentsError::refused(list.unavailable.unwrap_or_else(|| "Cloud agents are unavailable".into())));
        }
        let mut agents = HashSet::new();
        let mut devices = HashSet::new();
        for session in &list.sessions {
            if !valid_session(session) || !agents.insert(&session.agent_id) || !devices.insert(&session.device_id) {
                return Err(changed());
            }
        }
        Ok(list.sessions)
    }

    pub async fn cloud_agent_offer(&self, home: &str) -> AgentsResult<CloudAgentOffer> {
        self.cloud_home(home)?;
        let status = self.cloud_status().await.map_err(|e| AgentsError::of_host(home, "Cloud", e))?;
        if !status.available || !status.agent_sessions {
            return Err(AgentsError::refused("Cloud agents are unavailable on this account or server"));
        }
        if status.state != CloudState::Ready || status.device_id.as_deref().is_none_or(str::is_empty) {
            return Err(AgentsError::refused("Turn on Cloud in Settings and wait until it's ready"));
        }
        let cost = status.machines.iter()
            .find(|m| Some(&m.id) == status.machine.as_ref() && m.credit_multiplier > 0.0)
            .map(|m| {
                let name = if m.name.is_empty() { &m.id } else { &m.name };
                let rate = m.credit_multiplier;
                let unit = if rate == 1.0 { "credit" } else { "credits" };
                format!("{name} uses {rate} {unit} per minute while awake.")
            }).unwrap_or_else(|| "One credit buys one minute on a small machine. Larger machines cost more.".into());
        self.cloud_list(home).await?;
        let mut catalog = self.live_cloud_models().await.map_err(|e| AgentsError::of_host(home, "Cloud", e))?;
        self.cloud_home(home)?;
        let mut models = Vec::new();
        for &harness in wavex_proto::CLOUD_HARNESSES {
            for model in catalog.remove(harness).unwrap_or_default() {
                if !model.id.trim().is_empty() {
                    models.push(CloudAgentModel {
                        harness: harness.into(), id: model.id, label: model.label, reasoning_levels: model.reasoning_levels,
                    });
                }
            }
        }
        if models.is_empty() {
            return Err(AgentsError::refused("No Cloud models are available. Check your model accounts in Settings"));
        }
        Ok(CloudAgentOffer { home: home.into(), cost, models })
    }

    pub async fn cloud_agent_machines(&self, home: &str) -> AgentsResult<Vec<CloudAgentMachine>> {
        let sessions = self.cloud_list(home).await?;
        Ok(self.inner.workspace.roster().agents.iter()
            .filter(|a| a.place == AgentPlace::Cloud && a.home_device_id == home)
            .map(|a| machine(a, sessions.iter().find(|s| s.agent_id == a.id))).collect())
    }

    pub async fn cloud_agent_action(
        &self, home: &str, id: &str, device: &str, command: CloudCommand,
    ) -> AgentsResult<CloudAgentMachine> {
        let shown = self.cloud_row(home, id)?;
        if shown.run_device_id.as_deref().is_some_and(|assigned| assigned != device) {
            return Err(changed());
        }
        // A stale dialog must never turn a retry into a purchase or a disk reset.
        let sessions = self.cloud_list(home).await?;
        let agent = self.cloud_row(home, id)?;
        let current = machine(&agent, sessions.iter().find(|s| s.agent_id == id));
        if current.command != Some(command) || current.device_id != device
            || (shown.run_device_id.is_some() && agent.run_device_id.is_none())
        {
            return Err(changed());
        }
        let action = match command {
            CloudCommand::Wake => "wake",
            CloudCommand::Sleep => "sleep",
            CloudCommand::Retry => "retry",
            CloudCommand::SetUp => "setup",
            CloudCommand::StartFresh => "fresh",
        };
        let mut params = json!({"agentId":id, "action":action});
        if command != CloudCommand::SetUp {
            params["expectedDeviceId"] = json!(device);
        }
        let reply = self.home_call(home, methods::CLOUD_AGENT_ACTION, params).await?;
        let session: CloudAgentSession = serde_json::from_value(reply).map_err(|_| changed())?;
        let latest = self.cloud_row(home, id)?;
        if !valid_session(&session) || session.agent_id != id || (!device.is_empty() && session.device_id != device)
            || (agent.run_device_id.is_some() && latest.run_device_id.is_none())
            || latest.run_device_id.as_ref().is_some_and(|d| d != &session.device_id)
        {
            return Err(changed());
        }
        Ok(machine(&latest, Some(&session)))
    }

    /// The editor owns the creation id until success, including across a lost reply.
    pub async fn save_cloud_agent(
        &self, id: &str, draft: &AgentDraft, creating: bool, confirmed_cost: Option<&str>,
    ) -> AgentsResult<Agent> {
        let home = draft.home_device_id.as_deref().ok_or_else(changed)?;
        if draft.place != AgentPlace::Cloud || !wavex_proto::valid_agent_id(id)
            || draft.allowed_integrations.as_ref().is_some_and(|apps| !apps.is_empty())
        {
            return Err(changed());
        }
        let offer = self.cloud_agent_offer(home).await?;
        if creating && confirmed_cost != Some(offer.cost.as_str()) {
            return Err(AgentsError::refused("Review the current Cloud cost before creating the agent"));
        }
        if let Some(config) = &draft.config
            && !offer.models.iter().any(|m| m.harness == config.harness.as_str()
                && config.model.as_ref().is_none_or(|id| id == &m.id))
        {
            return Err(AgentsError::refused("Choose a model available in Cloud"));
        }
        let current = match self.cloud_row(home, id) {
            Ok(agent) => Some(agent),
            Err(AgentsError::NotFound(_)) if creating => None,
            Err(error) => return Err(error),
        };
        let mut patch = draft.patch(current.as_ref());
        if current.is_some() {
            patch.as_object_mut().unwrap().remove("place");
        }
        wavex_proto::patched_agent(current.as_ref(), id, &patch, home, chrono::Utc::now())?;
        let mut params = json!({"op":"saveAgent", "agentId":id, "agent":patch});
        if current.is_some() {
            params["requireCloudAgent"] = json!(true);
        }
        let reply = self.home_call(home, methods::MUTATE, params).await?;
        let saved: Agent = serde_json::from_value(reply["agent"].clone()).map_err(|_| changed())?;
        if reply["ok"] != true || saved.id != id || saved.place != AgentPlace::Cloud || saved.home_device_id != home
            || saved.run_device_id.as_deref().is_some_and(|d| !valid_machine(d))
            || current.as_ref().and_then(|a| a.run_device_id.as_ref()).is_some_and(|d| Some(d) != saved.run_device_id.as_ref())
            || (current.is_none() && (saved.run_device_id.is_none() || saved.main_chat_id.as_deref().is_none_or(str::is_empty)))
        {
            return Err(changed());
        }
        Ok(saved)
    }

    /// None deletes. Archive and restore must remain available even when
    /// the editor cannot list models. The home checks sleep before archive.
    pub async fn change_cloud_agent(&self, home: &str, id: &str, archived: Option<bool>) -> AgentsResult<()> {
        self.cloud_row(home, id)?;
        let mut params = json!({"agentId":id, "requireCloudAgent":true, "op":"deleteAgent"});
        if let Some(archived) = archived {
            params["op"] = json!("setAgentArchived");
            params["archived"] = json!(archived);
        }
        let reply = self.home_call(home, methods::MUTATE, params).await?;
        if reply["ok"] != true { return Err(changed()); }
        Ok(())
    }
}
