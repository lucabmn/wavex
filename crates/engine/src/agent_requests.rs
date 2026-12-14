//! Requests to change agents (`wavex_proto::agent_requests`).
//!
//! An agent that wants a new agent, or another one changed or put away,
//! asks here. This device keeps what was asked in `agent-requests.json`,
//! shows it to the person, and makes the change only on their yes. The chat
//! that asked is then told the answer, so it need not wait or ask again.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use chrono::Utc;
use serde_json::Value;
use tokio::sync::watch;
use wavex_proto::{
    AgentChange, AgentRequest, AgentRequestReach, AgentRequestStatus, AgentRequestsState, MAX_AGENT_REQUEST_REASON_CHARS,
    MAX_AGENT_REQUESTS_PENDING, allowed_after, summarize_agent_change_with,
};

use crate::{WorkspaceHost, now_ms};

/// How long an answered request stays listed, so the agent that asked and
/// the person's other windows still see how it ended.
const KEEP_ANSWERED_MS: i64 = 30 * 60 * 1000;

#[derive(Clone)]
pub struct AgentRequests {
    inner: Arc<Store>,
}

struct Store {
    path: PathBuf,
    device_id: String,
    review_salt: uuid::Uuid,
    requests: Mutex<Vec<AgentRequest>>,
    /// Requests being answered right now: a second answer to one waits for
    /// nothing and is refused.
    answering: Mutex<HashSet<String>>,
    changed: watch::Sender<AgentRequestsState>,
}

/// Held through the status write, including while a Cloud machine is
/// stopped or deleted. Cancellation releases the claim for another answer.
pub(crate) struct Answering<'a>(&'a Store, &'a str);

impl Drop for Answering<'_> {
    fn drop(&mut self) {
        lock(&self.0.answering).remove(self.1);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn forget_answered(requests: &mut Vec<AgentRequest>, now: i64) {
    requests.retain(|request| request.status == AgentRequestStatus::Pending || now - request.at < KEEP_ANSWERED_MS);
}

/// Who asked, as the person is shown it.
#[derive(Debug, Clone, Default)]
pub struct Asker {
    pub chat_id: Option<String>,
    pub agent_id: Option<String>,
}

impl AgentRequests {
    pub fn open(data_dir: &Path, device_id: &str) -> Self {
        let path = data_dir.join("agent-requests.json");
        let mut requests: Vec<AgentRequest> = std::fs::read(&path)
            .ok()
            .and_then(|bytes| match serde_json::from_slice(&bytes) {
                Ok(requests) => Some(requests),
                Err(error) => {
                    tracing::error!(%error, "agent requests couldn't be read; starting with none");
                    None
                }
            })
            .unwrap_or_default();
        forget_answered(&mut requests, now_ms());
        Self {
            inner: Arc::new(Store {
                path,
                device_id: device_id.to_owned(),
                review_salt: uuid::Uuid::new_v4(),
                changed: watch::channel(AgentRequestsState { requests: requests.clone() }).0,
                requests: Mutex::new(requests),
                answering: Mutex::new(HashSet::new()),
            }),
        }
    }

    pub fn list(&self) -> Vec<AgentRequest> {
        let mut requests = lock(&self.inner.requests).clone();
        forget_answered(&mut requests, now_ms());
        requests
    }

    pub fn watch(&self) -> watch::Receiver<AgentRequestsState> {
        self.inner.changed.subscribe()
    }

    pub fn get(&self, id: &str) -> Option<AgentRequest> {
        self.list().into_iter().find(|request| request.id == id)
    }

    fn update<T>(&self, change: impl FnOnce(&mut Vec<AgentRequest>) -> T) -> T {
        let (out, now) = {
            let mut requests = lock(&self.inner.requests);
            forget_answered(&mut requests, now_ms());
            let out = change(&mut requests);
            let written = serde_json::to_vec_pretty(&*requests).map_err(std::io::Error::other).and_then(|bytes| {
                let tmp = self.inner.path.with_extension("json.tmp");
                std::fs::write(&tmp, bytes)?;
                std::fs::rename(&tmp, &self.inner.path)
            });
            if let Err(error) = written {
                tracing::error!(%error, "agent requests weren't saved");
            }
            (out, requests.clone())
        };
        self.inner.changed.send_replace(AgentRequestsState { requests: now });
        out
    }

    /// Takes a request from `asker`. One that asks what already waits is
    /// that request again, so an agent that asks twice gets one card.
    /// `reach` is what this device has for an agent to be allowed: asked
    /// of only for a change that names an app or an MCP server.
    pub fn ask(
        &self,
        workspace: &WorkspaceHost,
        change: AgentChange,
        reason: Option<String>,
        asker: Asker,
        reach: &AgentRequestReach,
    ) -> Result<AgentRequest, String> {
        // A request waits for the person on the device that keeps it, and a
        // team's device has nobody: its agents are a team admin's to change.
        if workspace.team_device().is_some() {
            return Err(crate::team_device::TEAM_TAKES_NO_REQUESTS.into());
        }
        let summary =
            summarize_agent_change_with(&change, &workspace.read_agents(), reach, &self.inner.device_id, Utc::now())
                .map_err(|error| error.to_string())?;
        let reason = reason
            .map(|reason| reason.trim().chars().take(MAX_AGENT_REQUEST_REASON_CHARS).collect::<String>())
            .filter(|reason| !reason.is_empty());
        let request = self.update(|requests| {
            let waiting = |request: &&AgentRequest| request.status == AgentRequestStatus::Pending;
            if let Some(same) = requests.iter().filter(waiting).find(|request| {
                request.change == change && request.chat_id == asker.chat_id && request.by_agent_id == asker.agent_id
            }) {
                return Ok(same.clone());
            }
            let pending = requests.iter().filter(waiting).count();
            if pending >= MAX_AGENT_REQUESTS_PENDING {
                return Err(format!(
                    "{pending} requests already wait for the person: they answer those in Wavex, under Agents, first"
                ));
            }
            let request = AgentRequest {
                id: crate::new_id(),
                change,
                agent_name: summary.agent_name,
                lines: summary.lines,
                reason,
                chat_id: asker.chat_id,
                by_agent_id: asker.agent_id,
                status: AgentRequestStatus::Pending,
                agent_id: None,
                error: None,
                at: now_ms(),
            };
            requests.push(request.clone());
            Ok(request)
        })?;
        tracing::info!(request = %request.id, agent = %request.agent_name, "agents: an agent asks for a change");
        Ok(request)
    }

    pub(crate) fn review_salt(&self) -> &[u8] {
        self.inner.review_salt.as_bytes()
    }

    pub(crate) fn claim<'a>(&'a self, id: &'a str) -> Result<(Answering<'a>, AgentRequest), String> {
        let requests = lock(&self.inner.requests);
        let mut matching = requests.iter().filter(|r| r.id == id);
        let request = matching.next().ok_or_else(|| format!("No request `{id}`"))?;
        if matching.next().is_some() {
            return Err("The request ID is ambiguous".into());
        }
        if request.status != AgentRequestStatus::Pending || !lock(&self.inner.answering).insert(id.to_owned()) {
            return Err("That request was already answered".into());
        }
        Ok((Answering(&self.inner, id), request.clone()))
    }

    /// The person's answer. A yes makes the change as it stands now: the
    /// roster may have moved on since it was asked, and a change that no
    /// longer applies fails instead of doing something else.
    pub(crate) async fn resolve(
        &self,
        workspace: &WorkspaceHost,
        id: &str,
        approve: bool,
        reach: &AgentRequestReach,
        cloud_change: impl AsyncFnOnce(&AgentChange) -> Result<String, String>,
    ) -> Result<AgentRequest, String> {
        let (_claim, request) = self.claim(id)?;
        let change = request.change;
        let outcome = if !approve {
            None
        } else if matches!(change, AgentChange::Delete { .. } | AgentChange::Archive { .. })
            && change.agent_id().and_then(|id| workspace.agent(id)).is_some_and(|a| a.place == wavex_proto::AgentPlace::Cloud)
        {
            Some(match summarize_agent_change_with(&change, &workspace.read_agents(), reach, &self.inner.device_id, Utc::now()) {
                Ok(_) => cloud_change(&change).await,
                Err(error) => Err(error.to_string()),
            })
        } else {
            Some(self.apply(workspace, &change, reach))
        };
        self.finish(id, outcome)
    }

    pub(crate) fn finish(&self, id: &str, outcome: Option<Result<String, String>>) -> Result<AgentRequest, String> {
        self.update(|requests| {
            let request = requests.iter_mut().find(|request| request.id == id).ok_or_else(|| format!("No request `{id}`"))?;
            match outcome {
                None => request.status = AgentRequestStatus::Declined,
                Some(Ok(agent_id)) => {
                    request.status = AgentRequestStatus::Approved;
                    request.agent_id = Some(agent_id);
                }
                Some(Err(error)) => {
                    request.status = AgentRequestStatus::Failed;
                    request.error = Some(error);
                }
            }
            request.at = now_ms();
            Ok(request.clone())
        })
    }

    fn apply(&self, workspace: &WorkspaceHost, change: &AgentChange, reach: &AgentRequestReach) -> Result<String, String> {
        let agents = workspace.read_agents();
        summarize_agent_change_with(change, &agents, reach, &self.inner.device_id, Utc::now())
            .map_err(|error| error.to_string())?;
        match change {
            // As the person's editor would save it: the list the agent has,
            // with the one asked for.
            AgentChange::AllowIntegration { agent_id, .. } | AgentChange::AllowMcpServer { agent_id, .. } => {
                let agent = agents.iter().find(|agent| agent.id == *agent_id).ok_or("That agent is gone")?;
                let (field, list) = allowed_after(agent, change).ok_or("That asks for no app or server")?;
                let patch = serde_json::json!({ field: list });
                workspace.save_agent(agent_id, &patch).map_err(|error| error.to_string())?;
                Ok(agent_id.clone())
            }
            // As the person deletes one in the app: a machine it had goes
            // with it once the sandboxes see the agent is gone.
            AgentChange::Delete { agent_id } => match workspace.delete_agent(agent_id) {
                Ok(true) => Ok(agent_id.clone()),
                Ok(false) => Err("That agent is gone".into()),
                Err(error) => Err(error.to_string()),
            },
            AgentChange::Create { patch } => {
                let id = crate::new_id();
                workspace.save_agent(&id, &Value::Object(patch.clone())).map_err(|error| error.to_string())?;
                Ok(id)
            }
            AgentChange::Update { agent_id, patch } => {
                workspace.save_agent(agent_id, &Value::Object(patch.clone())).map_err(|error| error.to_string())?;
                Ok(agent_id.clone())
            }
            AgentChange::Archive { agent_id } => match workspace.set_agent_archived(agent_id, true) {
                Ok(true) => Ok(agent_id.clone()),
                Ok(false) => Err("That agent is gone".into()),
                Err(error) => Err(error.to_string()),
            },
        }
    }
}

/// The app or MCP server a request names, as the person was shown it.
fn shown_reach(request: &AgentRequest, id: &str) -> String {
    request.lines.first().map_or_else(|| id.to_owned(), |line| line.value.clone())
}

/// Whether the request named an app or an MCP server, so the device's
/// catalog and servers are needed to weigh it.
pub fn needs_reach(change: &AgentChange) -> bool {
    matches!(change, AgentChange::AllowIntegration { .. } | AgentChange::AllowMcpServer { .. })
}

/// Whether the chat that asked is told the answer: not once the agent that
/// asked was deleted on its own request, since its chat is no agent's any
/// more and a message would start a run there.
pub fn tells_asker(request: &AgentRequest) -> bool {
    !(request.status == AgentRequestStatus::Approved
        && matches!(&request.change, AgentChange::Delete { agent_id } if request.by_agent_id.as_deref() == Some(agent_id)))
}

/// What the chat that asked is told once the person has answered.
pub fn answer_message(request: &AgentRequest) -> String {
    let what = match &request.change {
        AgentChange::Create { .. } => format!("a new agent, {}", request.agent_name),
        AgentChange::Update { .. } => format!("a change to {}", request.agent_name),
        AgentChange::Archive { .. } => format!("archiving {}", request.agent_name),
        AgentChange::AllowIntegration { integration, .. } => {
            format!("letting {} use {}", request.agent_name, shown_reach(request, integration))
        }
        AgentChange::AllowMcpServer { server_id, .. } => {
            format!("letting {} use {}", request.agent_name, shown_reach(request, server_id))
        }
        AgentChange::Delete { .. } => format!("deleting {}", request.agent_name),
    };
    match (request.status, &request.change) {
        (AgentRequestStatus::Approved, AgentChange::Create { .. }) => format!(
            "Wavex: the person approved your request for {what}. It exists now as `{}`: hand it work with `assign_task`.",
            request.agent_id.as_deref().unwrap_or_default()
        ),
        (AgentRequestStatus::Approved, _) => format!("Wavex: the person approved your request for {what}. It is done."),
        (AgentRequestStatus::Failed, _) => format!(
            "Wavex: the person approved your request for {what}, but it couldn't be done: {}",
            request.error.as_deref().unwrap_or("no reason was given")
        ),
        (AgentRequestStatus::Declined, _) => {
            format!("Wavex: the person declined your request for {what}. Don't ask for it again unless they bring it up.")
        }
        (AgentRequestStatus::Pending, _) => format!("Wavex: your request for {what} still waits for the person."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn concurrent_answers_stay_locked_until_committed_and_cancellation_can_be_retried() {
        let dir = tempfile::tempdir().unwrap();
        let core = crate::EngineCore::assemble(dir.path(), Arc::new(crate::default_registry()), crate::HarnessId::Mock, None).unwrap();
        let workspace = &core.workspace;
        workspace.save_agent("reader", &json!({"name":"Reader","place":"cloud"})).unwrap();
        let change = AgentChange::Archive { agent_id: "reader".into() };
        let reach = AgentRequestReach::default();
        let requests = &core.agent_requests;
        let id = requests.ask(workspace, change, None, Asker::default(), &reach).unwrap().id;
        let decline = || requests.resolve(workspace, &id, false, &reach, async |_| unreachable!());
        {
            let mut in_flight = Box::pin(requests.resolve(workspace, &id, true, &reach, async |_| {
                futures::future::pending().await
            }));
            assert!(futures::poll!(&mut in_flight).is_pending());
            assert!(decline().await.unwrap_err().contains("already answered"));
            assert_eq!(requests.get(&id).unwrap().status, AgentRequestStatus::Pending);
        }
        assert_eq!(decline().await.unwrap().status, AgentRequestStatus::Declined);
        assert!(decline().await.unwrap_err().contains("already answered"));
        assert!(lock(&requests.inner.answering).is_empty());
        core.shutdown().await;
    }

    fn patch(value: Value) -> serde_json::Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    fn request(change: AgentChange, status: AgentRequestStatus) -> AgentRequest {
        AgentRequest {
            id: "r1".into(),
            change,
            agent_name: "Inbox".into(),
            lines: Vec::new(),
            reason: None,
            chat_id: None,
            by_agent_id: None,
            status,
            agent_id: Some("inbox-1".into()),
            error: Some("That agent is gone".into()),
            at: 0,
        }
    }

    #[test]
    fn the_asking_chat_is_told_how_it_ended_and_what_to_do_next() {
        let create = AgentChange::Create { patch: patch(json!({ "name": "Inbox" })) };
        let made = answer_message(&request(create.clone(), AgentRequestStatus::Approved));
        assert!(made.contains("a new agent, Inbox") && made.contains("`inbox-1`") && made.contains("assign_task"), "{made}");
        let declined = answer_message(&request(create, AgentRequestStatus::Declined));
        assert!(declined.contains("declined") && declined.contains("Don't ask for it again"), "{declined}");
        let archive = AgentChange::Archive { agent_id: "inbox-1".into() };
        let failed = answer_message(&request(archive.clone(), AgentRequestStatus::Failed));
        assert!(failed.contains("archiving Inbox") && failed.contains("That agent is gone"), "{failed}");
        assert!(answer_message(&request(archive, AgentRequestStatus::Approved)).ends_with("It is done."));
    }

    #[test]
    fn the_asking_chat_hears_which_app_or_server_and_isnt_woken_once_it_is_deleted() {
        let line = wavex_proto::AgentRequestLine { field: "allowedServers".into(), value: "Notes".into(), before: None };
        let server = AgentChange::AllowMcpServer { agent_id: "inbox-1".into(), server_id: "notes".into() };
        let allowed = answer_message(&AgentRequest { lines: vec![line], ..request(server, AgentRequestStatus::Approved) });
        assert!(allowed.contains("letting Inbox use Notes") && allowed.ends_with("It is done."), "{allowed}");
        let app = AgentChange::AllowIntegration { agent_id: "inbox-1".into(), integration: "outlook".into() };
        assert!(answer_message(&request(app, AgentRequestStatus::Declined)).contains("letting Inbox use outlook"));

        let delete = AgentChange::Delete { agent_id: "inbox-1".into() };
        let own = AgentRequest { by_agent_id: Some("inbox-1".into()), ..request(delete.clone(), AgentRequestStatus::Approved) };
        assert!(answer_message(&own).contains("deleting Inbox"));
        assert!(!tells_asker(&own), "its chat is no agent's any more");
        assert!(tells_asker(&AgentRequest { status: AgentRequestStatus::Declined, ..own }));
        let chiefs = AgentRequest { by_agent_id: Some("ada".into()), ..request(delete, AgentRequestStatus::Approved) };
        assert!(tells_asker(&chiefs));
    }

    #[test]
    fn an_answered_request_is_forgotten_after_a_while_and_a_waiting_one_never() {
        let update = AgentChange::Update { agent_id: "a".into(), patch: patch(json!({ "role": "x" })) };
        let mut kept = vec![
            AgentRequest { id: "old".into(), at: 0, ..request(update.clone(), AgentRequestStatus::Approved) },
            AgentRequest { id: "fresh".into(), at: KEEP_ANSWERED_MS, ..request(update.clone(), AgentRequestStatus::Declined) },
            AgentRequest { id: "waiting".into(), at: 0, ..request(update, AgentRequestStatus::Pending) },
        ];
        forget_answered(&mut kept, KEEP_ANSWERED_MS + 1);
        assert_eq!(kept.iter().map(|request| request.id.as_str()).collect::<Vec<_>>(), ["fresh", "waiting"]);
    }
}
