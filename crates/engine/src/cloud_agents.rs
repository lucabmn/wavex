//! The home computer owns the registry row. Only a person's explicit save
//! or setup can reserve a machine. Recovery can attach an existing
//! reservation but never buy one or retry an expired disk.
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wavex_proto::{Agent, AgentPlace, CloudAgentSession, CloudState, WorkspaceScope};
use crate::{DocHost, EngineError, WorkspaceHost, auth::Auth, cloud_client};

pub(crate) fn project_machine(id: &str) -> bool {
    wavex_proto::is_cloud_device(id, "") && !wavex_proto::is_cloud_agent_device(id)
}

pub(crate) fn personal_device(id: &str, platform: &str) -> bool {
    !id.trim().is_empty() && !wavex_proto::is_cloud_device(id, platform)
        && !wavex_proto::is_enrolled_computer(id) && !wavex_proto::is_sandbox_device(id)
        && !crate::runner::session_machine()
}

pub(crate) fn at_home(workspace: &WorkspaceHost, agent: &Agent) -> bool {
    agent.place == AgentPlace::Cloud && agent.home_device_id == workspace.device_id()
}

pub(crate) fn client(scope: WorkspaceScope, workspace: &WorkspaceHost, auth: Option<&Auth>) -> cloud_client::CloudClient {
    // A sign-in change can precede replacement of the workspace. Do not
    // attach this account's registry to the next account's machines.
    if let Some(auth) = auth.filter(|auth| auth.workos_enabled()) {
        let state = auth.state();
        if state.org_id() != Some(workspace.org_id()) || state.user().is_none_or(|user| user.id != workspace.owner()) {
            return cloud_client::CloudClient::unavailable();
        }
    }
    cloud_client::for_workspace(scope, workspace, auth)
}

pub(crate) fn attach(workspace: &WorkspaceHost, session: &CloudAgentSession) -> Result<Agent, EngineError> {
    let mismatch = || EngineError::Other("The Cloud agent or its machine changed. Refresh and try again".into());
    let agent = workspace.agent(&session.agent_id)
        .filter(|a| at_home(workspace, a) && a.run_device_id.as_ref().is_none_or(|d| d == &session.device_id))
        .ok_or_else(mismatch)?;
    if matches!(session.state, CloudState::Off | CloudState::Deleting | CloudState::Unknown)
        || workspace.read_agents().iter().any(|a| a.id != agent.id && a.run_device() == session.device_id)
    {
        return Err(mismatch());
    }
    if agent.run_device_id.is_some() && agent.main_chat_id.is_some() {
        return Ok(agent);
    }
    if agent.archived {
        return Ok(agent);
    }
    let saved = workspace.set_agent_run_device(&agent.id, Some(&session.device_id))?.ok_or_else(mismatch)?;
    workspace.persist_agents()?;
    Ok(saved)
}

fn pending(workspace: &WorkspaceHost, agent: &Agent) -> bool {
    at_home(workspace, agent) && !agent.archived && (agent.run_device_id.is_none() || agent.main_chat_id.is_none())
}

pub(crate) fn reconcile(workspace: &WorkspaceHost, sessions: &[CloudAgentSession]) {
    for session in sessions {
        if workspace.agent(&session.agent_id).is_some_and(|a| pending(workspace, &a))
            && let Err(error) = attach(workspace, session)
        {
            tracing::warn!(agent = %session.agent_id, %error, "Cloud agent assignment pending");
        }
    }
}

pub(crate) fn spawn(scope: WorkspaceScope, workspace: WorkspaceHost, host: &DocHost, auth: Arc<Mutex<Option<Auth>>>) {
    if scope == WorkspaceScope::Local || workspace.edge().is_none()
        || !personal_device(workspace.device_id(), &crate::runner::device_platform())
    {
        return;
    }
    let mut agents = workspace.watch_agents();
    host.spawn_worker(async move {
        loop {
            let needed = agents.borrow_and_update().agents.iter().any(|a| pending(&workspace, a));
            if needed {
                let _guard = workspace.lock_cloud_agents().await;
                if workspace.read_agents().iter().any(|a| pending(&workspace, a)) {
                    let auth = auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                    let cloud = client(scope, &workspace, auth.as_ref());
                    if cloud.check_agent_offer().await.is_ok()
                        && let Ok(sessions) = cloud.agent_sessions().await
                    {
                        reconcile(&workspace, &sessions);
                    }
                }
            }
            tokio::select! {
                changed = agents.changed() => if changed.is_err() { return },
                _ = tokio::time::sleep(Duration::from_secs(60)), if needed => {}
            }
        }
    });
}
