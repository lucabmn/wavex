//! A Cloud agent's identity survives sleeping on the same volume as its
//! workspace. It has no project checkout, base branch or GitHub grant.
use super::{CloudSession, EngineError, Path, SESSION_FILE, write_private_atomic};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentSession {
    pub account: String,
    pub agent_id: String,
}

static AGENT: OnceLock<AgentSession> = OnceLock::new();

pub fn agent_session() -> Option<&'static AgentSession> {
    AGENT.get()
}

pub fn session_machine() -> bool {
    agent_session().is_some() || super::session().is_some()
}

fn project_vars(var: &impl Fn(&str) -> Option<String>) -> bool {
    ["WAVEX_CLOUD_CHAT", "WAVEX_CLOUD_REPO", "WAVEX_CLOUD_PATH", "WAVEX_CLOUD_BRANCH"]
        .iter().any(|key| var(key).is_some_and(|s| !s.trim().is_empty()))
}

impl AgentSession {
    fn resolve_with(dir: &Path, var: impl Fn(&str) -> Option<String>) -> Result<Self, EngineError> {
        let invalid = || EngineError::Other("Missing or conflicting Cloud agent identity".into());
        if project_vars(&var) {
            return Err(invalid());
        }
        let file = dir.join(SESSION_FILE);
        let stored = match std::fs::read(&file) {
            Ok(raw) => Some(serde_json::from_slice::<Self>(&raw).map_err(|_| invalid())?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let session = match (var("WAVEX_CLOUD_ACCOUNT"), var("WAVEX_CLOUD_AGENT")) {
            (Some(account), Some(agent_id)) => Self { account, agent_id },
            (None, None) => stored.clone().ok_or_else(invalid)?,
            _ => return Err(invalid()),
        };
        if session.account.trim().is_empty() || !wavex_proto::valid_agent_id(&session.agent_id)
            || stored.as_ref().is_some_and(|s| s != &session)
        {
            return Err(invalid());
        }
        if stored.is_none() {
            let bytes = serde_json::to_vec_pretty(&session).map_err(|_| invalid())?;
            write_private_atomic(&file, &bytes)?;
        }
        Ok(session)
    }
}

pub(crate) fn load_machine(dir: &Path, device: &str) -> Result<(), EngineError> {
    if wavex_proto::is_cloud_agent_device(device) {
        let session = AgentSession::resolve_with(dir, |name| std::env::var(name).ok())?;
        crate::agents::ensure_workspace(dir, &session.agent_id)?;
        tracing::info!(agent = %session.agent_id, "runner: Cloud agent machine");
        AGENT.set(session).map_err(|_| EngineError::Other("Cloud agent already loaded".into()))?;
    } else {
        if std::env::var("WAVEX_CLOUD_AGENT").is_ok_and(|value| !value.is_empty())
            || std::fs::read(dir.join(SESSION_FILE)).ok()
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                .is_some_and(|v| v.get("agentId").is_some())
        {
            return Err(EngineError::Other("A Cloud agent needs its own machine".into()));
        }
        let session = CloudSession::resolve(dir);
        if let Some(session) = &session {
            tracing::info!(chat = %session.chat_id, account = %session.account, "runner: Cloud session machine");
        }
        super::set_session(session);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_agent_restart_retains_only_its_own_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let vars = |key: &str| match key {
            "WAVEX_CLOUD_ACCOUNT" => Some("account".into()),
            "WAVEX_CLOUD_AGENT" => Some("_reader-1".into()),
            _ => None,
        };
        let session = AgentSession::resolve_with(dir.path(), vars).unwrap();
        let folder = crate::agents::ensure_workspace(dir.path(), &session.agent_id).unwrap();
        let note = folder.join(wavex_proto::AGENT_MEMORY_DIR).join("note");
        std::fs::write(&note, "kept").unwrap();
        let again = AgentSession::resolve_with(dir.path(), |_| None).unwrap();
        assert_eq!(again, session);
        assert!(CloudSession::resolve_with(dir.path(), |_| None).is_none());
        assert_eq!(crate::agents::ensure_workspace(dir.path(), &again.agent_id).unwrap(), folder);
        assert_eq!(std::fs::read_to_string(note).unwrap(), "kept");
        for (key, value) in [("WAVEX_CLOUD_AGENT", "other"), ("WAVEX_CLOUD_ACCOUNT", "other"),
            ("WAVEX_CLOUD_CHAT", "chat"), ("WAVEX_CLOUD_REPO", "repo"), ("WAVEX_CLOUD_AGENT", "../bad")] {
            assert!(AgentSession::resolve_with(dir.path(), |k| if key == k { Some(value.into()) } else { vars(k) }).is_err());
        }
        assert_eq!(AgentSession::resolve_with(dir.path(), |_| None).unwrap(), session);
    }
}
