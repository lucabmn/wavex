//! Agent machines are addressed by agent id, never a project chat id.
use super::{CloudClient, EdgeFailure, Failure};
use crate::EngineError;
use reqwest::Method;
use serde_json::json;
use wavex_proto::{CLOUD_AGENT_DEVICE_PREFIX, CloudAgentSession, CloudAgentSessions, CloudState, valid_agent_id};

fn invalid() -> EngineError {
    EngineError::Other("Cloud returned a machine that doesn't belong to this agent".into())
}

// Treat the whole prefix as reserved when routing chats. For a paid
// operation accept only the canonical UUIDv4 issued by the Edge.
fn valid_device(device: &str) -> bool {
    let Some(suffix) = device.strip_prefix(CLOUD_AGENT_DEVICE_PREFIX) else { return false };
    uuid::Uuid::try_parse(suffix).is_ok_and(|id| {
        id.get_version_num() == 4 && id.get_variant() == uuid::Variant::RFC4122 && id.to_string() == suffix
    })
}

// Only the saved assignment may constrain an operation. Checking just the
// response would be too late if a stale home still names a replaced disk.
fn expected_device(device: Option<&str>) -> Result<Vec<(&str, &str)>, EngineError> {
    match device {
        Some(id) if valid_device(id) => Ok(vec![("expectedDeviceId", id)]),
        Some(_) => Err(invalid()),
        None => Ok(Vec::new()),
    }
}

fn check(session: &CloudAgentSession, id: &str) -> Result<(), EngineError> {
    if !valid_agent_id(id) || session.agent_id != id || !valid_device(&session.device_id)
        || session.details.get("reach").is_some_and(|v| v != "isolated")
    {
        return Err(invalid());
    }
    Ok(())
}

impl CloudClient {
    pub(crate) async fn check_agent_offer(&self) -> Result<(), EngineError> {
        let status = self.status().await?;
        let reason = if !status.available || !status.agent_sessions {
            "Cloud agents aren't available on this server or account"
        } else if status.state != CloudState::Ready {
            "Turn on Cloud in Settings and wait until it's ready"
        } else {
            return Ok(());
        };
        Err(EngineError::Other(reason.into()))
    }

    pub(crate) async fn agent_sessions(&self) -> Result<Vec<CloudAgentSession>, EngineError> {
        let list = self.target()?.call::<CloudAgentSessions>(
            Method::GET, &["cloud", "agent-sessions"], &[], None, "Cloud agents",
        ).await.map_err(Failure::into_error)?;
        let mut agents = std::collections::HashSet::new();
        let mut devices = std::collections::HashSet::new();
        for session in &list.sessions {
            check(session, &session.agent_id)?;
            if !agents.insert(&session.agent_id) || !devices.insert(&session.device_id) {
                return Err(invalid());
            }
        }
        Ok(list.sessions)
    }

    pub(crate) async fn agent_action(
        &self, id: &str, action: &str, device: Option<&str>,
    ) -> Result<CloudAgentSession, EngineError> {
        if !valid_agent_id(id) {
            return Err(invalid());
        }
        let mut path = vec!["cloud", "agent-sessions"];
        let body = match action {
            "create" if device.is_none() => json!({"agentId": id}),
            "retry" | "fresh" if device.is_none() => return Err(invalid()),
            "wake" | "sleep" | "retry" | "fresh" => {
                path.extend([id, action]);
                json!({})
            }
            _ => return Err(EngineError::Other("Unknown Cloud agent action".into())),
        };
        let query = expected_device(device)?;
        let session = self.target()?.call(Method::POST, &path, &query, Some(body), "Cloud agent")
            .await.map_err(Failure::into_error)?;
        check(&session, id)?;
        if device.is_some_and(|d| d != session.device_id) {
            return Err(invalid());
        }
        Ok(session)
    }

    /// A stop may fail after acceptance. Never hide a machine until the
    /// Edge confirms it is asleep, even when the first reply was stopping.
    pub(crate) async fn sleep_before_archive(&self, id: &str, device: Option<&str>) -> Result<(), EngineError> {
        self.sleep_before_archive_checked(id, device, || Ok(())).await
    }

    pub(crate) async fn sleep_before_archive_checked(
        &self, id: &str, device: Option<&str>, before_stop: impl FnOnce() -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        let current = || async {
            Ok::<_, EngineError>(self.agent_sessions().await?.into_iter().find(|s| s.agent_id == id))
        };
        let Some(session) = current().await? else {
            return if device.is_none() { Ok(()) } else { Err(invalid()) };
        };
        if device.is_some_and(|d| d != session.device_id) {
            return Err(invalid());
        }
        let asleep = |state| matches!(state, CloudState::Sleeping | CloudState::DataExpired | CloudState::Off);
        if asleep(session.state) {
            return Ok(());
        }
        let wait = || EngineError::Other("Wait for the Cloud machine to sleep, then archive the agent again".into());
        before_stop()?;
        let mut stopped = self.agent_action(id, "sleep", device).await?;
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                if stopped.device_id != session.device_id {
                    return Err(invalid());
                }
                if asleep(stopped.state) {
                    return Ok(());
                }
                if stopped.state != CloudState::Stopping {
                    return Err(stopped.error.map(EngineError::Other).unwrap_or_else(wait));
                }
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                stopped = current().await?.ok_or_else(wait)?;
            }
        }).await.map_err(|_| wait())?
    }

    /// The Edge owns retries after it accepts a deletion. A lost response
    /// can be retried, but a missing *route* is not proof of deletion.
    pub(crate) async fn delete_agent_session(&self, id: &str, device: Option<&str>) -> Result<(), EngineError> {
        if !valid_agent_id(id) {
            return Err(invalid());
        }
        let query = expected_device(device)?;
        match self.target()?.call_coded::<CloudAgentSession>(
            Method::DELETE, &["cloud", "agent-sessions", id], &query, None, "Delete Cloud agent",
        ).await {
            Ok(session) => {
                check(&session, id)?;
                if device.is_some_and(|d| d != session.device_id) {
                    return Err(invalid());
                }
                if matches!(session.state, CloudState::Deleting | CloudState::Off) {
                    Ok(())
                } else {
                    Err(EngineError::Other(session.error.unwrap_or_else(|| "Cloud didn't confirm deletion".into())))
                }
            }
            Err(EdgeFailure::Refused(e)) if e.status == 404 && e.code == "unknown_session" => Ok(()),
            Err(EdgeFailure::Refused(e)) if e.status == 409 && e.code == "machine_changed" => {
                Err(EngineError::Other("The Cloud machine changed. Refresh this agent".into()))
            }
            Err(EdgeFailure::Refused(e)) => Err(EngineError::Other(format!("Couldn't delete the Cloud machine: {} ({})", e.message, e.code))),
            Err(EdgeFailure::Failed(e)) => Err(e),
        }
    }
}
