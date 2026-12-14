//! Who may do what with a team's agents, as registry rows.
//!
//! One `agentGrants` row per agent and member (or everyone), named for both
//! (`wavex_proto::team`). Only a team's registry holds them: a registry of
//! one's own has none, and reads as no grants at all.

use wavex_proto::AgentGrant;
use wavex_proto::team::{self, GrantLevel};

use super::*;

pub const KIND_AGENT_GRANTS: &str = "agentGrants";

/// The row as a grant. Whose it is comes from the row's id, as at the edge:
/// what its fields say of that is not read, so a row can't grant in one
/// name and read as another. A row not named as a grant is none.
fn grant_of_row(row: &RegistryRow) -> Option<AgentGrant> {
    let (agent_id, member_id) = team::parse_grant_id(&row.id)?;
    Some(AgentGrant {
        agent_id: agent_id.to_owned(),
        member_id: member_id.to_owned(),
        level: row.fields.get("level").and_then(Value::as_str).and_then(GrantLevel::parse),
        created_at: DateTime::from_timestamp_millis(row.fields.get("createdAt").and_then(Value::as_i64).unwrap_or(0))
            .unwrap_or(DateTime::UNIX_EPOCH),
    })
}

fn grant_row_id(agent_id: &str, member_id: &str) -> Result<String, DocError> {
    team::checked_grant_id(agent_id, member_id).map_err(|error| DocError::Schema(error.message().into()))
}

impl RegistryDoc {
    /// Every grant this registry holds, by agent and then member. One whose
    /// level this build doesn't know is among them, granting nothing
    /// (`AgentGrant::level`), so that who manages grants still sees it.
    pub fn read_agent_grants(&self) -> Vec<AgentGrant> {
        let mut grants: Vec<AgentGrant> = self
            .overlay_rows(KIND_AGENT_GRANTS)
            .iter()
            .filter_map(grant_of_row)
            .collect();
        grants.sort_by(|a, b| a.agent_id.cmp(&b.agent_id).then_with(|| a.member_id.cmp(&b.member_id)));
        grants
    }

    pub fn agent_grant(&self, agent_id: &str, member_id: &str) -> Option<AgentGrant> {
        self.overlay_row(KIND_AGENT_GRANTS, &team::grant_id(agent_id, member_id))
            .as_ref()
            .and_then(grant_of_row)
    }

    /// The most `member_id` was granted on the agent, by name or as one of
    /// everyone. Nothing where the agent is gone or archived, whatever its
    /// grants still say: that is how the edge reads it (`memberView`).
    pub fn member_level(&self, agent_id: &str, member_id: &str) -> Option<GrantLevel> {
        self.live_agent_row(agent_id)?;
        self.granted_level(agent_id, member_id)
    }

    /// What `member_id` was granted on the agent while it is there, put
    /// away or not: who keeps an archived agent still sees, changes and
    /// brings it back, and reads the chats they had with it (`memberView`
    /// keeps a put-away agent's levels for that; `memberReads`). Nothing
    /// where the agent is gone. What may be written is still
    /// [`Self::member_level`]'s to say.
    pub fn granted_level(&self, agent_id: &str, member_id: &str) -> Option<GrantLevel> {
        self.overlay_row(KIND_AGENTS, agent_id).filter(|agent| !agent.deleted)?;
        let grants: Vec<AgentGrant> = [member_id, team::EVERYONE]
            .into_iter()
            .filter_map(|whom| self.agent_grant(agent_id, whom))
            .collect();
        team::effective_level(&grants, agent_id, member_id)
    }

    /// Grants `member_id` (or `team::EVERYONE`) `level` on the agent, or
    /// changes what they were granted. Returns the grant as it now reads.
    pub fn set_agent_grant(
        &mut self,
        agent_id: &str,
        member_id: &str,
        level: GrantLevel,
        created_at: DateTime<Utc>,
    ) -> Result<AgentGrant, DocError> {
        let id = grant_row_id(agent_id, member_id)?;
        let created_at = created_at.max(DateTime::UNIX_EPOCH);
        match self.overlay_row(KIND_AGENT_GRANTS, &id).as_ref().and_then(grant_of_row) {
            Some(current) => {
                self.update_changed(
                    KIND_AGENT_GRANTS,
                    &id,
                    fields([("level", json!(level.as_str()))]),
                    same_value,
                )?;
                Ok(AgentGrant { level: Some(level), ..current })
            }
            None => {
                self.write(
                    KIND_AGENT_GRANTS,
                    &id,
                    OpKind::Upsert,
                    fields([
                        ("agentId", json!(agent_id)),
                        ("memberId", json!(member_id)),
                        ("level", json!(level.as_str())),
                        ("createdAt", json!(created_at.timestamp_millis())),
                    ]),
                )?;
                Ok(AgentGrant {
                    agent_id: agent_id.to_owned(),
                    member_id: member_id.to_owned(),
                    level: Some(level),
                    created_at,
                })
            }
        }
    }

    /// Takes back what `member_id` (or everyone) was granted on the agent.
    /// Returns whether there was a grant.
    pub fn delete_agent_grant(&mut self, agent_id: &str, member_id: &str) -> Result<bool, DocError> {
        let id = team::grant_id(agent_id, member_id);
        if !self.row_exists(KIND_AGENT_GRANTS, &id) {
            return Ok(false);
        }
        self.delete_row_ops(&[(KIND_AGENT_GRANTS, &id)])?;
        Ok(true)
    }
}
