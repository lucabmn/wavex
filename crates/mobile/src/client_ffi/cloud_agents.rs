use super::{AgentDraft, AgentsResult, CoreClient, run, zc};

#[derive(uniffi::Record)]
pub struct CloudAgentModel {
    pub harness: String,
    pub id: String,
    pub label: String,
    pub reasoning_levels: Vec<String>,
}

#[derive(uniffi::Record)]
pub struct CloudAgentOffer {
    pub home: String,
    pub cost: String,
    pub models: Vec<CloudAgentModel>,
}

#[derive(uniffi::Enum)]
pub enum CloudCommand {
    Wake,
    Sleep,
    Retry,
    SetUp,
    StartFresh,
}

impl From<CloudCommand> for zc::CloudCommand {
    fn from(value: CloudCommand) -> Self {
        match value {
            CloudCommand::Wake => Self::Wake,
            CloudCommand::Sleep => Self::Sleep,
            CloudCommand::Retry => Self::Retry,
            CloudCommand::SetUp => Self::SetUp,
            CloudCommand::StartFresh => Self::StartFresh,
        }
    }
}

#[derive(uniffi::Record)]
pub struct CloudAgentMachine {
    pub agent_id: String,
    pub device_id: String,
    pub status: String,
    pub command: Option<CloudCommand>,
    pub expires_at: Option<f64>,
}

impl From<zc::CloudAgentMachine> for CloudAgentMachine {
    fn from(row: zc::CloudAgentMachine) -> Self {
        Self {
            agent_id: row.agent_id,
            device_id: row.device_id,
            status: row.status,
            expires_at: row.expires_at,
            command: row.command.map(|command| match command {
                zc::CloudCommand::Wake => CloudCommand::Wake,
                zc::CloudCommand::Sleep => CloudCommand::Sleep,
                zc::CloudCommand::Retry => CloudCommand::Retry,
                zc::CloudCommand::SetUp => CloudCommand::SetUp,
                zc::CloudCommand::StartFresh => CloudCommand::StartFresh,
            }),
        }
    }
}

#[uniffi::export]
impl CoreClient {
    pub fn cloud_agent_home(&self, home: String) -> bool {
        self.client.cloud_agent_home(&home)
    }

    pub async fn cloud_agent_offer(&self, home: String) -> AgentsResult<CloudAgentOffer> {
        let client = self.client.clone();
        let offer = run(async move { client.cloud_agent_offer(&home).await }).await?;
        Ok(CloudAgentOffer {
            home: offer.home,
            cost: offer.cost,
            models: offer.models.into_iter().map(|m| CloudAgentModel {
                harness: m.harness, id: m.id, label: m.label, reasoning_levels: m.reasoning_levels,
            }).collect(),
        })
    }

    pub async fn cloud_agent_machines(&self, home: String) -> AgentsResult<Vec<CloudAgentMachine>> {
        let client = self.client.clone();
        let rows = run(async move { client.cloud_agent_machines(&home).await }).await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn cloud_agent_action(
        &self, home: String, agent_id: String, device: String, command: CloudCommand,
    ) -> AgentsResult<CloudAgentMachine> {
        let client = self.client.clone();
        Ok(run(async move {
            client.cloud_agent_action(&home, &agent_id, &device, command.into()).await
        }).await?.into())
    }

    pub async fn save_cloud_agent(
        &self, agent_id: String, draft: AgentDraft, creating: bool, confirmed_cost: Option<String>,
    ) -> AgentsResult<String> {
        let client = self.client.clone();
        let draft = draft.try_into()?;
        Ok(run(async move {
            client.save_cloud_agent(&agent_id, &draft, creating, confirmed_cost.as_deref()).await
        }).await?.id)
    }

    pub async fn set_cloud_agent_archived(&self, home: String, agent_id: String, archived: bool) -> AgentsResult<()> {
        let client = self.client.clone();
        run(async move { client.change_cloud_agent(&home, &agent_id, Some(archived)).await }).await
    }

    pub async fn delete_cloud_agent(&self, home: String, agent_id: String) -> AgentsResult<()> {
        let client = self.client.clone();
        run(async move { client.change_cloud_agent(&home, &agent_id, None).await }).await
    }
}
