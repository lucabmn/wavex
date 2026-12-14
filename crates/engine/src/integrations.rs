//! Integrations (`wavex_proto::integrations`): the person's accounts in
//! other services, used by their agents as them.
//!
//! The connections live at the edge, which runs every tool on the account of
//! whoever is signed in here; this device never holds one. What it adds is
//! the say over which chat reaches which app, and the person's yes before
//! anything is changed: a tool that only reads runs at once, one that
//! changes something waits in `integration-requests.json` until the person
//! answers, and the chat that asked is then told how it went.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use serde_json::{Map, Value};
use tokio::sync::watch;
use wavex_proto::{
    IntegrationRequest, IntegrationRequestStatus, IntegrationRequestsState, IntegrationTool, IntegrationsState,
    MAX_INTEGRATION_REQUEST_BYTES, MAX_INTEGRATION_REQUEST_REASON_CHARS, MAX_INTEGRATION_REQUESTS_PENDING,
    integration_request_lines,
};

use crate::cloud_client::{EdgeFailure, EdgeRefusal};
use crate::team_device::MemberThread;
use crate::{WorkspaceHost, now_ms};

/// How long an answered request stays listed.
const KEEP_ANSWERED_MS: i64 = 30 * 60 * 1000;
/// How long an app's tools are remembered before the edge is asked again.
const TOOLS_TTL: Duration = Duration::from_secs(5 * 60);
/// The most of a result the asking chat is told in a message.
const MAX_TOLD_CHARS: usize = 12_000;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The edge's side of integrations, as the person signed in here.
#[async_trait]
pub trait IntegrationsEdge: Send + Sync {
    async fn list(&self) -> Result<IntegrationsState, String>;
    /// Starts connecting `app`; the answer holds `url`, where the person
    /// signs in.
    async fn connect(&self, app: &str) -> Result<Value, String>;
    async fn disconnect(&self, id: &str) -> Result<(), String>;
    /// Every tool of `app`, each saying whether it changes anything.
    async fn tools(&self, app: &str) -> Result<Vec<IntegrationTool>, String>;
    /// Runs `tool`; the answer is `{ ok, result, error? }`. `write` is the
    /// person's yes to a tool that changes something.
    async fn call(&self, app: &str, tool: &str, arguments: &Map<String, Value>, write: bool) -> Result<Value, String>;

    /// As a team's device: what the agent may read for the member whose
    /// chat `chat` is. The edge works out who that is, and whether they
    /// allow it, each time it is asked.
    async fn member_list(&self, _chat: &str) -> Result<IntegrationsState, EdgeFailure> {
        Err(no_member_way())
    }
    /// As a team's device: the tools of `app` that only read.
    async fn member_tools(&self, _chat: &str, _app: &str) -> Result<Vec<IntegrationTool>, EdgeFailure> {
        Err(no_member_way())
    }
    /// As a team's device: runs `tool` as the member whose chat `chat` is.
    async fn member_call(
        &self,
        _chat: &str,
        _app: &str,
        _tool: &str,
        _arguments: &Map<String, Value>,
    ) -> Result<Value, EdgeFailure> {
        Err(no_member_way())
    }
}

fn no_member_way() -> EdgeFailure {
    EdgeFailure::Failed(crate::EngineError::Other("This edge reads no member's accounts".into()))
}

pub struct CloudEdge {
    scope: crate::WorkspaceScope,
    workspace: WorkspaceHost,
    auth: Arc<Mutex<Option<crate::auth::Auth>>>,
}

impl CloudEdge {
    pub(crate) fn new(
        scope: crate::WorkspaceScope,
        workspace: WorkspaceHost,
        auth: Arc<Mutex<Option<crate::auth::Auth>>>,
    ) -> Self {
        Self { scope, workspace, auth }
    }

    fn any(&self) -> crate::cloud_client::CloudClient {
        let auth = lock(&self.auth).clone();
        crate::cloud_client::for_workspace(self.scope, &self.workspace, auth.as_ref())
    }

    fn client(&self) -> Result<crate::cloud_client::CloudClient, String> {
        let client = self.any();
        if client.is_available() {
            Ok(client)
        } else {
            Err("Integrations run through your Wavex account: sign in to Wavex to use them".into())
        }
    }
}

#[async_trait]
impl IntegrationsEdge for CloudEdge {
    async fn list(&self) -> Result<IntegrationsState, String> {
        self.any().integrations().await.map_err(|error| error.to_string())
    }
    async fn connect(&self, app: &str) -> Result<Value, String> {
        self.client()?.connect_integration(app).await.map_err(|error| error.to_string())
    }
    async fn disconnect(&self, id: &str) -> Result<(), String> {
        self.client()?.disconnect_integration(id).await.map_err(|error| error.to_string())
    }
    async fn tools(&self, app: &str) -> Result<Vec<IntegrationTool>, String> {
        self.client()?.integration_tools(app).await.map_err(|error| error.to_string())
    }
    async fn call(&self, app: &str, tool: &str, arguments: &Map<String, Value>, write: bool) -> Result<Value, String> {
        self.client()?.integration_call(app, tool, arguments, write).await.map_err(|error| error.to_string())
    }
    async fn member_list(&self, chat: &str) -> Result<IntegrationsState, EdgeFailure> {
        self.any().member_integrations(chat).await
    }
    async fn member_tools(&self, chat: &str, app: &str) -> Result<Vec<IntegrationTool>, EdgeFailure> {
        self.any().member_integration_tools(chat, app).await
    }
    async fn member_call(
        &self,
        chat: &str,
        app: &str,
        tool: &str,
        arguments: &Map<String, Value>,
    ) -> Result<Value, EdgeFailure> {
        self.any().member_integration_call(chat, app, tool, arguments).await
    }
}

/// Which apps a chat may use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Allowed {
    /// The person's own conversation: whatever they connected.
    All,
    /// A chat of one of their agents: what they allowed that agent.
    Only(Vec<String>),
}

impl Allowed {
    pub fn has(&self, app: &str) -> bool {
        match self {
            Allowed::All => true,
            Allowed::Only(apps) => apps.iter().any(|allowed| allowed == app),
        }
    }
}

/// What `chat_id` may use. A chat belongs to an agent when it, or a chat it
/// descends from, is one of the agent's: a chat an agent starts reaches no
/// more than the agent does.
pub fn allowed_for(workspace: &WorkspaceHost, chat_id: Option<&str>) -> Allowed {
    match chat_id.and_then(|id| workspace.chat_owner(id)) {
        // An agent that is gone leaves its chats with nothing.
        Some(agent) => Allowed::Only(agent.and_then(|agent| agent.allowed_integrations).unwrap_or_default()),
        None => Allowed::All,
    }
}

/// Who asked, as the person is shown it.
#[derive(Debug, Clone, Default)]
pub struct Asker {
    pub chat_id: Option<String>,
    pub agent_id: Option<String>,
}

/// How a call ended: it ran, or it waits for the person.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The edge's answer, `{ ok, result, error? }`.
    Done(Value),
    Asked(IntegrationRequest),
}

#[derive(Clone)]
pub struct Integrations {
    inner: Arc<Store>,
}

struct Store {
    path: PathBuf,
    edge: Arc<dyn IntegrationsEdge>,
    requests: Mutex<Vec<IntegrationRequest>>,
    answering: Mutex<HashSet<String>>,
    changed: watch::Sender<IntegrationRequestsState>,
    tools: Mutex<HashMap<String, (Instant, Arc<Vec<IntegrationTool>>)>>,
}

fn forget_answered(requests: &mut Vec<IntegrationRequest>, now: i64) {
    requests.retain(|request| request.status == IntegrationRequestStatus::Pending || now - request.at < KEEP_ANSWERED_MS);
}

impl Integrations {
    pub fn open(data_dir: &Path, edge: Arc<dyn IntegrationsEdge>) -> Self {
        let path = data_dir.join("integration-requests.json");
        let mut requests: Vec<IntegrationRequest> = std::fs::read(&path)
            .ok()
            .and_then(|bytes| match serde_json::from_slice(&bytes) {
                Ok(requests) => Some(requests),
                Err(error) => {
                    tracing::error!(%error, "integration requests couldn't be read; starting with none");
                    None
                }
            })
            .unwrap_or_default();
        forget_answered(&mut requests, now_ms());
        Self {
            inner: Arc::new(Store {
                path,
                edge,
                changed: watch::channel(IntegrationRequestsState { requests: requests.clone() }).0,
                requests: Mutex::new(requests),
                answering: Mutex::new(HashSet::new()),
                tools: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub async fn state(&self) -> Result<IntegrationsState, String> {
        self.inner.edge.list().await
    }

    pub async fn connect(&self, app: &str) -> Result<Value, String> {
        self.inner.edge.connect(app).await
    }

    pub async fn disconnect(&self, id: &str) -> Result<(), String> {
        self.inner.edge.disconnect(id).await
    }

    pub async fn tools(&self, app: &str) -> Result<Arc<Vec<IntegrationTool>>, String> {
        if let Some((at, tools)) = lock(&self.inner.tools).get(app)
            && at.elapsed() < TOOLS_TTL
        {
            return Ok(tools.clone());
        }
        let tools = Arc::new(self.inner.edge.tools(app).await?);
        lock(&self.inner.tools).insert(app.to_owned(), (Instant::now(), tools.clone()));
        Ok(tools)
    }

    /// What a team's agent may read for the member of `thread`. Always
    /// asked of the edge, as every call on a member's way is: what the
    /// member took back holds from the next call on.
    pub async fn member_state(&self, thread: &MemberThread) -> Result<IntegrationsState, String> {
        self.inner.edge.member_list(&thread.root_chat_id).await.map_err(|failure| member_failure(failure, None, None))
    }

    /// The tools of `app` a team's agent may run for the member of
    /// `thread`: the ones that only read, whatever the edge lists.
    pub async fn member_tools(&self, thread: &MemberThread, app: &str) -> Result<Vec<IntegrationTool>, String> {
        let tools = match self.inner.edge.member_tools(&thread.root_chat_id, app).await {
            Ok(tools) => tools,
            Err(failure) => return Err(self.member_failure(thread, failure, app, None).await),
        };
        Ok(tools.into_iter().filter(|tool| !tool.writes).collect())
    }

    /// What the agent is told of a failure asked for `app`. A yes that
    /// isn't for this app names the app as the member sees it, so the agent
    /// asks them for that one: the name is the member's list's, where it can
    /// be read.
    async fn member_failure(&self, thread: &MemberThread, failure: EdgeFailure, app: &str, tool: Option<&str>) -> String {
        let EdgeFailure::Refused(refusal) = failure else {
            return member_failure(failure, Some(app), tool);
        };
        let name = if refusal.consent.as_deref() == Some(CONSENT_NOT_FOR_APP) {
            self.inner
                .edge
                .member_list(&thread.root_chat_id)
                .await
                .ok()
                .and_then(|state| state.apps.into_iter().find(|listed| listed.id == app))
                .map(|listed| listed.name)
                .filter(|name| !name.trim().is_empty())
        } else {
            None
        };
        member_refusal_naming(&refusal, Some(app), name.as_deref(), tool)
    }

    /// Runs `tool` of `app` as the member of `thread`; the answer is the
    /// edge's `{ ok, result, error? }`. A tool that changes something is
    /// refused by the edge and never waits for anybody's yes here: a team's
    /// agent reads a member's accounts and changes nothing in them. Asked
    /// once: a refusal is the answer, whatever its code.
    pub async fn member_call(
        &self,
        thread: &MemberThread,
        app: &str,
        tool: &str,
        arguments: &Map<String, Value>,
    ) -> Result<Value, String> {
        match self.inner.edge.member_call(&thread.root_chat_id, app, tool, arguments).await {
            Ok(answer) => Ok(answer),
            Err(failure) => Err(self.member_failure(thread, failure, app, Some(tool)).await),
        }
    }

    pub fn list(&self) -> Vec<IntegrationRequest> {
        let mut requests = lock(&self.inner.requests).clone();
        forget_answered(&mut requests, now_ms());
        requests
    }

    pub fn watch(&self) -> watch::Receiver<IntegrationRequestsState> {
        self.inner.changed.subscribe()
    }

    fn update<T>(&self, change: impl FnOnce(&mut Vec<IntegrationRequest>) -> T) -> T {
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
                tracing::error!(%error, "integration requests weren't saved");
            }
            (out, requests.clone())
        };
        self.inner.changed.send_replace(IntegrationRequestsState { requests: now });
        out
    }

    /// Runs `tool` of `app` for `asker`, or asks the person first when it
    /// changes something.
    pub async fn call(
        &self,
        workspace: &WorkspaceHost,
        asker: Asker,
        app: &str,
        tool: &str,
        arguments: Map<String, Value>,
        reason: Option<String>,
    ) -> Result<Outcome, String> {
        if !allowed_for(workspace, asker.chat_id.as_deref()).has(app) {
            return Err(not_allowed(app));
        }
        let tools = self.tools(app).await?;
        let Some(found) = tools.iter().find(|t| t.name == tool) else {
            return Err(format!("`{app}` has no tool `{tool}`: integration_tools lists the ones it has"));
        };
        if !found.writes {
            return self.inner.edge.call(app, tool, &arguments, false).await.map(Outcome::Done);
        }
        let size = serde_json::to_vec(&arguments).map(|bytes| bytes.len()).unwrap_or(usize::MAX);
        if size > MAX_INTEGRATION_REQUEST_BYTES {
            return Err(format!(
                "`{tool}` changes something, so the person reads what you send before it runs, and {size} bytes of arguments is more than they can ({MAX_INTEGRATION_REQUEST_BYTES} at most): send less at a time"
            ));
        }
        // What the app is called is only for the card; the id does if the
        // edge can't say.
        let app_name = self
            .state()
            .await
            .ok()
            .and_then(|state| state.apps.into_iter().find(|a| a.id == app))
            .map_or_else(|| app.to_owned(), |a| a.name);
        let reason = reason
            .map(|reason| reason.trim().chars().take(MAX_INTEGRATION_REQUEST_REASON_CHARS).collect::<String>())
            .filter(|reason| !reason.is_empty());
        let title = if found.title.trim().is_empty() { found.name.clone() } else { found.title.clone() };
        let request = self.update(|requests| {
            let waiting = |request: &&IntegrationRequest| request.status == IntegrationRequestStatus::Pending;
            let same = requests.iter().filter(waiting).find(|request| {
                request.app == app && request.tool == tool && request.arguments == arguments
                    && request.chat_id == asker.chat_id && request.by_agent_id == asker.agent_id
            });
            if let Some(same) = same {
                return Ok(same.clone());
            }
            let pending = requests.iter().filter(waiting).count();
            if pending >= MAX_INTEGRATION_REQUESTS_PENDING {
                return Err(format!(
                    "{pending} requests already wait for the person: they answer those in Wavex, under Agents, first"
                ));
            }
            let request = IntegrationRequest {
                id: crate::new_id(),
                app: app.to_owned(),
                app_name,
                tool: tool.to_owned(),
                title,
                lines: integration_request_lines(&arguments),
                arguments,
                reason,
                chat_id: asker.chat_id,
                by_agent_id: asker.agent_id,
                status: IntegrationRequestStatus::Pending,
                error: None,
                at: now_ms(),
            };
            requests.push(request.clone());
            Ok(request)
        })?;
        tracing::info!(request = %request.id, app = %request.app, tool = %request.tool, "integrations: a tool waits for the person");
        Ok(Outcome::Asked(request))
    }

    /// The person's answer. A yes runs the tool as things stand now: an
    /// agent that has since lost the app is refused. The second value is
    /// what the tool answered, when it ran.
    pub async fn resolve(
        &self,
        workspace: &WorkspaceHost,
        id: &str,
        approve: bool,
    ) -> Result<(IntegrationRequest, Option<Value>), String> {
        let asked = {
            let requests = lock(&self.inner.requests);
            let request = requests.iter().find(|request| request.id == id).ok_or_else(|| format!("No request `{id}`"))?;
            if request.status != IntegrationRequestStatus::Pending || !lock(&self.inner.answering).insert(id.to_owned()) {
                return Err("That request was already answered".into());
            }
            request.clone()
        };
        let ran = if approve {
            // Check the binding and the grant in the same registry snapshot.
            let allowed = match asked.chat_id.as_deref().and_then(|chat| workspace.chat_owner(chat)) {
                None => asked.by_agent_id.is_none(),
                Some(None) => false,
                Some(Some(agent)) => asked.by_agent_id.as_ref() == Some(&agent.id)
                    && agent.allowed_integrations.is_some_and(|apps| apps.contains(&asked.app)),
            };
            Some(if allowed {
                match self.inner.edge.call(&asked.app, &asked.tool, &asked.arguments, true).await {
                    Ok(answer) if answer["ok"] == true => Ok(answer["result"].clone()),
                    Ok(answer) => Err(answer["error"].as_str().unwrap_or("The tool failed without saying why").to_owned()),
                    Err(error) => Err(error),
                }
            } else {
                Err(not_allowed(&asked.app))
            })
        } else {
            None
        };
        let (status, error, result) = match ran {
            None => (IntegrationRequestStatus::Declined, None, None),
            Some(Ok(result)) => (IntegrationRequestStatus::Approved, None, Some(result)),
            Some(Err(error)) => (IntegrationRequestStatus::Failed, Some(error), None),
        };
        let request = self.update(|requests| {
            let request = requests.iter_mut().find(|request| request.id == id).ok_or_else(|| format!("No request `{id}`"))?;
            request.status = status;
            request.error = error;
            request.at = now_ms();
            Ok::<_, String>(request.clone())
        });
        lock(&self.inner.answering).remove(id);
        Ok((request?, result))
    }
}

fn member_failure(failure: EdgeFailure, app: Option<&str>, tool: Option<&str>) -> String {
    match failure {
        EdgeFailure::Refused(refusal) => member_refusal(&refusal, app, tool),
        EdgeFailure::Failed(error) => error.to_string(),
    }
}

/// What a team's agent is told when the edge refuses it a member's
/// accounts: what is so, and what to do about it. One sentence per code the
/// edge has (`edge/src/integrations`), since each is somebody else's to put
/// right: the member, a team admin, or nobody but time.
pub fn member_refusal(refusal: &EdgeRefusal, app: Option<&str>, tool: Option<&str>) -> String {
    member_refusal_naming(refusal, app, None, tool)
}

/// What a `no_consent` says when the member never said yes to the agent,
/// or took it back (`edge/src/integrations/team.ts`).
pub const CONSENT_NONE: &str = "none";
/// What it says when their yes stands, only not for the app asked for: the
/// agent was given that app after it (`edge/src/integrations/routes.ts`).
pub const CONSENT_NOT_FOR_APP: &str = "app";

/// [`member_refusal`], with the asked app's name as the member sees it,
/// where it is known.
pub fn member_refusal_naming(refusal: &EdgeRefusal, app: Option<&str>, app_name: Option<&str>, tool: Option<&str>) -> String {
    let asked_app = app;
    let app = app.unwrap_or("that app");
    let tool = tool.unwrap_or("that tool");
    let said = |fallback: &str| if refusal.message.is_empty() { fallback.to_owned() } else { refusal.message.clone() };
    match (refusal.status, refusal.code.as_str()) {
        (_, "forbidden") => "Wavex's servers don't take this computer for one of the team's own, so no member's accounts are read from it. A team admin enrolls it again in Wavex".into(),
        (_, "unavailable") => format!("The member's accounts can't be reached just now ({}). Try again in a moment, once", said("Wavex's servers couldn't check whose chat this is")),
        // One code for a chat that is no member's, one whose agent runs on
        // another of the team's computers, and one whose agent is gone:
        // the edge doesn't say which, so neither does this.
        (_, "not_host") => "A member's accounts are read only in that member's own chat with an agent that runs on this computer, and Wavex's servers don't know this chat as one: it isn't a member's chat, or its agent doesn't run here (any more). Nothing can be read here, and trying again won't change it".into(),
        (_, "no_right") => "The member may no longer use this agent, so nothing of theirs is read for it. Who uses an agent is a team admin's to say".into(),
        // The member's yes is for the apps the agent had when they gave it.
        // The edge says which yes is missing (`consent`): none at all, or
        // the one for this app, given to the agent since. An edge that
        // doesn't say is answered as before: the app named, in its words.
        (_, "no_consent") if refusal.consent.as_deref() == Some(CONSENT_NONE) => {
            "The member hasn't allowed this agent to read their connected accounts (or took that back), so nothing of theirs is read here. Ask them to allow this agent in Wavex, where they chat with it; once they have, ask again".into()
        }
        (_, "no_consent") if refusal.consent.as_deref() == Some(CONSENT_NOT_FOR_APP) && asked_app.is_some() => {
            let named = app_name.unwrap_or(app);
            format!(
                "The member allowed this agent to read their accounts before it was given {named} (`{app}`), and that yes doesn't reach it. Ask them to allow {named} for this agent in Wavex, where they chat with it; until they do, nothing of it is read here, and the `apps` action shows which apps still wait for their yes"
            )
        }
        (_, "no_consent") => match asked_app {
            Some(app) => format!(
                "The member hasn't allowed this agent to read their `{app}`{}. They can allow it in Wavex; until they do, nothing of it is read here, and the `apps` action shows which apps still wait for their yes",
                if refusal.message.is_empty() { String::new() } else { format!(" ({})", refusal.message.trim_end_matches('.')) }
            ),
            None => "The member hasn't allowed this agent to read their connected accounts; they can allow it in Wavex".into(),
        },
        (_, "no_recent_message") => "A member's accounts are read only while they are asking, and their last message here is too long ago. Tell them what is still open; you can read again once they write".into(),
        (_, "bad_request") => format!("Wavex's servers didn't take that call: {} Check the app, the tool and its arguments; integration_tools lists the tools and what they take", said("it was malformed.")),
        (_, "app_not_allowed") => format!("This agent isn't allowed `{app}`: a team admin sets what an agent may reach in Wavex, under Agents"),
        (_, "unknown_tool") => format!("`{app}` has no tool `{tool}`: integration_tools lists the ones it has"),
        (_, "write_not_allowed") => format!("`{tool}` changes something in `{app}`, and a team's agent only reads a member's accounts. Tell the member what to change; they do it themselves"),
        (_, "not_connected") => format!("The member hasn't connected `{app}`. They connect it in Wavex, under Integrations, and then ask again"),
        (_, "too_large") => format!("That is more than fits in one call ({}). Ask for less at a time", said("too large")),
        (_, "rate_limited") => "Too many calls to the integrations service for now. Wait a minute before the next one, and don't repeat this one in a loop".into(),
        (_, "provider_failed") => format!("`{app}` didn't answer as it should ({}). Try once more later, or tell the member it isn't working", said("the integrations service failed")),
        (status, code) => format!("Wavex's servers refused the call ({status} {code}): {}", said("no reason was given")),
    }
}

fn not_allowed(app: &str) -> String {
    format!("This agent isn't allowed `{app}`: the person sets what an agent may reach in Wavex, under Agents")
}

/// What the chat that asked is told once the person has answered.
pub fn answer_message(request: &IntegrationRequest, result: Option<&Value>) -> String {
    let what = format!("`{}` in {}", request.tool, request.app_name);
    match request.status {
        IntegrationRequestStatus::Approved => {
            let whole = result.map(|result| serde_json::to_string_pretty(result).unwrap_or_default()).unwrap_or_default();
            let mut told: String = whole.chars().take(MAX_TOLD_CHARS).collect();
            if told.len() < whole.len() {
                told.push_str("\n… (cut here: the rest was too long to pass on)");
            }
            format!("Wavex: the person approved {what} and it ran. Don't run it again. Its answer:\n{told}")
        }
        IntegrationRequestStatus::Failed => format!(
            "Wavex: the person approved {what}, but it didn't go through: {}",
            request.error.as_deref().unwrap_or("no reason was given")
        ),
        IntegrationRequestStatus::Declined => {
            format!("Wavex: the person declined {what}. Nothing was changed. Don't ask for it again unless they bring it up.")
        }
        IntegrationRequestStatus::Pending => format!("Wavex: {what} still waits for the person."),
    }
}

/// An edge with two apps and a handful of tools, for tests.
pub struct FakeEdge {
    pub connected: Mutex<Vec<String>>,
    /// Every call that reached the edge: app, tool, arguments, write.
    pub calls: Mutex<Vec<(String, String, Map<String, Value>, bool)>>,
    /// Why the edge can't be reached, when it can't.
    pub down: Mutex<Option<String>>,
    /// How often a person's own way was asked: every method but the
    /// `member_` ones.
    pub personal: Mutex<usize>,
    /// Every call on a member's way: which, the chat, the app, the tool.
    pub member_calls: Mutex<Vec<(&'static str, String, String, String)>>,
    /// What the edge refuses a member's way with, when it refuses.
    pub member_refusal: Mutex<Option<EdgeRefusal>>,
    /// Apps the team's agent was given after the member said yes: listed as
    /// waiting, and refused by themselves.
    pub member_waits: Mutex<Vec<String>>,
}

impl Default for FakeEdge {
    fn default() -> Self {
        Self {
            connected: Mutex::new(vec!["outlook".into()]),
            calls: Mutex::new(Vec::new()),
            down: Mutex::new(None),
            personal: Mutex::new(0),
            member_calls: Mutex::new(Vec::new()),
            member_refusal: Mutex::new(None),
            member_waits: Mutex::new(Vec::new()),
        }
    }
}

impl FakeEdge {
    fn up(&self) -> Result<(), String> {
        *lock(&self.personal) += 1;
        lock(&self.down).clone().map_or(Ok(()), Err)
    }

    fn member(&self, way: &'static str, chat: &str, app: &str, tool: &str) -> Result<(), EdgeFailure> {
        lock(&self.member_calls).push((way, chat.to_owned(), app.to_owned(), tool.to_owned()));
        if lock(&self.member_waits).iter().any(|waits| waits == app) {
            // The edge's own sentence for it (`edge/src/integrations/routes.ts`).
            return Err(EdgeFailure::Refused(EdgeRefusal {
                status: 403,
                code: "no_consent".into(),
                message: "The chat's member hasn't let this agent read their SharePoint yet: it was given that app after they said yes.".into(),
                consent: Some(CONSENT_NOT_FOR_APP.into()),
            }));
        }
        lock(&self.member_refusal).clone().map_or(Ok(()), |refusal| Err(EdgeFailure::Refused(refusal)))
    }

    fn tools_of(app: &str) -> Vec<IntegrationTool> {
        let tool = |name: &str, title: &str, writes: bool| IntegrationTool {
            name: name.into(),
            title: title.into(),
            description: format!("{title}."),
            input: serde_json::json!({ "type": "object", "properties": { "query": { "type": "string" } } }),
            writes,
        };
        match app {
            "outlook" => vec![tool("OUTLOOK_SEARCH", "Search mail", false), tool("OUTLOOK_SEND_EMAIL", "Send email", true)],
            _ => Vec::new(),
        }
    }
}

#[async_trait]
impl IntegrationsEdge for FakeEdge {
    async fn list(&self) -> Result<IntegrationsState, String> {
        self.up()?;
        let connected = lock(&self.connected).clone();
        let app = |id: &str, name: &str| wavex_proto::IntegrationApp {
            id: id.into(),
            name: name.into(),
            connection: connected.iter().any(|c| c == id).then(|| wavex_proto::IntegrationConnection {
                id: format!("ca_{id}"),
                state: wavex_proto::IntegrationConnectionState::Connected,
            }),
            needs_consent: false,
        };
        Ok(IntegrationsState { available: true, apps: vec![app("outlook", "Outlook"), app("sharepoint", "SharePoint")] })
    }
    async fn connect(&self, app: &str) -> Result<Value, String> {
        self.up()?;
        lock(&self.connected).push(app.to_owned());
        Ok(serde_json::json!({ "url": format!("https://connect.test/{app}") }))
    }
    async fn disconnect(&self, id: &str) -> Result<(), String> {
        self.up()?;
        lock(&self.connected).retain(|app| format!("ca_{app}") != id);
        Ok(())
    }
    async fn tools(&self, app: &str) -> Result<Vec<IntegrationTool>, String> {
        self.up()?;
        let tool = |name: &str, title: &str, writes: bool| IntegrationTool {
            name: name.into(),
            title: title.into(),
            description: format!("{title}."),
            input: serde_json::json!({ "type": "object", "properties": { "query": { "type": "string" } } }),
            writes,
        };
        Ok(match app {
            "outlook" => vec![
                tool("OUTLOOK_LIST_MESSAGES", "List messages", false),
                tool("OUTLOOK_SEND_EMAIL", "Send email", true),
                tool("OUTLOOK_FAILS", "Fails", true),
            ],
            "sharepoint" => vec![tool("SHARE_POINT_SEARCH", "Search", false)],
            other => return Err(format!("Unknown app `{other}`")),
        })
    }
    async fn call(&self, app: &str, tool: &str, arguments: &Map<String, Value>, write: bool) -> Result<Value, String> {
        self.up()?;
        lock(&self.calls).push((app.to_owned(), tool.to_owned(), arguments.clone(), write));
        if !lock(&self.connected).iter().any(|c| c == app) {
            return Err(format!("{app} isn't connected. The person connects it in Wavex's settings."));
        }
        if tool == "OUTLOOK_FAILS" {
            return Ok(serde_json::json!({ "ok": false, "error": "The mailbox was not found.", "result": {} }));
        }
        Ok(serde_json::json!({ "ok": true, "result": { "tool": tool, "arguments": arguments } }))
    }
    async fn member_list(&self, chat: &str) -> Result<IntegrationsState, EdgeFailure> {
        self.member("list", chat, "", "")?;
        let outlook = wavex_proto::IntegrationApp {
            id: "outlook".into(),
            name: "Outlook".into(),
            connection: Some(wavex_proto::IntegrationConnection {
                id: String::new(),
                state: wavex_proto::IntegrationConnectionState::Connected,
            }),
            needs_consent: false,
        };
        // An app that waits for the member's yes is listed without a word
        // about their account there, as the edge lists it.
        let mut apps = vec![outlook];
        apps.extend(lock(&self.member_waits).iter().map(|id| wavex_proto::IntegrationApp {
            id: id.clone(),
            name: "SharePoint".into(),
            connection: None,
            needs_consent: true,
        }));
        Ok(IntegrationsState { available: true, apps })
    }
    /// More than the edge would list: the tool that writes is there to be
    /// left out by whoever asks.
    async fn member_tools(&self, chat: &str, app: &str) -> Result<Vec<IntegrationTool>, EdgeFailure> {
        self.member("tools", chat, app, "")?;
        Ok(Self::tools_of(app))
    }
    async fn member_call(
        &self,
        chat: &str,
        app: &str,
        tool: &str,
        arguments: &Map<String, Value>,
    ) -> Result<Value, EdgeFailure> {
        self.member("call", chat, app, tool)?;
        if Self::tools_of(app).iter().any(|known| known.name == tool && known.writes) {
            return Err(EdgeFailure::Refused(EdgeRefusal {
                status: 403,
                code: "write_not_allowed".into(),
                message: format!("{tool} changes something; a team's agent only reads a member's accounts."),
                consent: None,
            }));
        }
        Ok(serde_json::json!({ "ok": true, "result": { "tool": tool, "arguments": arguments } }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request(status: IntegrationRequestStatus) -> IntegrationRequest {
        let arguments = json!({ "to": "a@example.com" }).as_object().unwrap().clone();
        IntegrationRequest {
            id: "r1".into(),
            app: "outlook".into(),
            app_name: "Outlook".into(),
            tool: "OUTLOOK_SEND_EMAIL".into(),
            title: "Send email".into(),
            lines: integration_request_lines(&arguments),
            arguments,
            reason: None,
            chat_id: None,
            by_agent_id: None,
            status,
            error: Some("The mailbox was not found.".into()),
            at: 0,
        }
    }

    #[test]
    fn the_asking_chat_is_told_how_it_ended() {
        let ran = answer_message(&request(IntegrationRequestStatus::Approved), Some(&json!({ "id": "m1" })));
        assert!(ran.contains("`OUTLOOK_SEND_EMAIL` in Outlook") && ran.contains("\"id\": \"m1\"") && ran.contains("Don't run it again"), "{ran}");
        let failed = answer_message(&request(IntegrationRequestStatus::Failed), None);
        assert!(failed.contains("didn't go through: The mailbox was not found."), "{failed}");
        let declined = answer_message(&request(IntegrationRequestStatus::Declined), None);
        assert!(declined.contains("declined") && declined.contains("Nothing was changed"), "{declined}");
    }

    #[test]
    fn a_long_answer_is_cut_before_it_is_passed_on() {
        let long = json!({ "body": "x".repeat(MAX_TOLD_CHARS * 2) });
        let told = answer_message(&request(IntegrationRequestStatus::Approved), Some(&long));
        assert!(told.chars().count() < MAX_TOLD_CHARS + 300 && told.ends_with("too long to pass on)"), "{}", told.len());
    }

    #[test]
    fn an_agents_chats_reach_only_what_it_was_allowed() {
        assert!(Allowed::All.has("outlook"));
        let some = Allowed::Only(vec!["outlook".into()]);
        assert!(some.has("outlook") && !some.has("sharepoint"));
        assert!(!Allowed::Only(Vec::new()).has("outlook"));
    }

    #[test]
    fn an_answered_request_is_forgotten_after_a_while_and_a_waiting_one_never() {
        let mut kept = vec![
            IntegrationRequest { id: "old".into(), at: 0, ..request(IntegrationRequestStatus::Approved) },
            IntegrationRequest { id: "fresh".into(), at: KEEP_ANSWERED_MS, ..request(IntegrationRequestStatus::Declined) },
            IntegrationRequest { id: "waiting".into(), at: 0, ..request(IntegrationRequestStatus::Pending) },
        ];
        forget_answered(&mut kept, KEEP_ANSWERED_MS + 1);
        assert_eq!(kept.iter().map(|request| request.id.as_str()).collect::<Vec<_>>(), ["fresh", "waiting"]);
    }
}
