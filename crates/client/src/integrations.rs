//! The person's accounts in other services (Outlook, SharePoint, …) and the
//! MCP servers of their devices, as the agents' editor and "needs you" use
//! them.
//!
//! Integrations are the person's own at the edge: every device of theirs
//! asks it itself (`GET /integrations/{org}`), as each engine does for its
//! window (`ListIntegrations`, which the engine never sends on to another
//! device). Connecting happens in the browser; the desktop asks again every
//! few seconds for five minutes after it opened the page, and when its
//! window comes back to the front. The phone does the same: while a sign-in
//! is under way the list is asked again, and again when the app comes back.
//!
//! An MCP server belongs to one device. What an agent asked to change about
//! them waits there (`ListMcpServers` lists it), and is answered there: by
//! the person, from any of their own devices (an engine from before takes
//! the answer only in its own window).

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use wavex_proto::{
    IntegrationConnectionState, IntegrationsState, McpRequestStatus, McpRequestView,
    McpServerStatus, McpServersSnapshot,
};
use wavex_rpc::methods;

use crate::agent_edit::{AgentsError, AgentsResult};
use crate::agents::{RequestOutcome, RequestStatus};
use crate::client::{Client, ClientInner};
use crate::now_ms;

/// How long after a sign-in is started its app is asked after.
pub(crate) const SIGN_IN_WAIT_MS: i64 = 5 * 60 * 1000;
/// How often it is asked meanwhile: the desktop's pace.
const ASK_EVERY: Duration = Duration::from_secs(4);
/// The demo's browser is quick.
const DEMO_ASK_EVERY: Duration = Duration::from_millis(250);

/// How an app stands for the person.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IntegrationState {
    #[default]
    NotConnected,
    Connected,
    /// A sign-in was started and hasn't finished.
    Pending,
    /// The service no longer honours it: connect again.
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrationAppView {
    pub id: String,
    pub name: String,
    pub state: IntegrationState,
    /// What `disconnect_integration` takes, for an app that has a connection.
    pub connection_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IntegrationsView {
    /// Whether the edge was heard from yet. Until then nothing is known.
    pub known: bool,
    /// False where there are no integrations at all.
    pub available: bool,
    pub apps: Vec<IntegrationAppView>,
    /// Why the last ask failed; what was heard before it stays.
    pub error: Option<String>,
    /// The app a sign-in was started for in the browser, until it is
    /// connected or the wait is over. Asked after meanwhile.
    pub connecting: Option<String>,
    pub(crate) connecting_until_ms: i64,
}

impl IntegrationsView {
    fn heard(&mut self, state: &IntegrationsState) {
        self.known = true;
        self.available = state.available;
        self.error = None;
        self.apps = state
            .apps
            .iter()
            .map(|app| IntegrationAppView {
                id: app.id.clone(),
                name: app.name.clone(),
                state: match app.connection.as_ref().map(|c| c.state) {
                    None => IntegrationState::NotConnected,
                    Some(IntegrationConnectionState::Connected) => IntegrationState::Connected,
                    Some(IntegrationConnectionState::Pending) => IntegrationState::Pending,
                    Some(IntegrationConnectionState::Broken) => IntegrationState::Broken,
                },
                connection_id: app.connection.as_ref().map(|c| c.id.clone()).filter(|id| !id.is_empty()),
            })
            .collect();
        let done = self
            .connecting
            .as_deref()
            .is_some_and(|app| self.apps.iter().any(|a| a.id == app && a.state == IntegrationState::Connected));
        if done || now_ms() >= self.connecting_until_ms {
            self.connecting = None;
        }
    }

    pub(crate) fn waiting(&self) -> bool {
        self.connecting.is_some() && now_ms() < self.connecting_until_ms
    }
}

/// How one of a device's MCP servers stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpServerState {
    Connected,
    NeedsAuth,
    Authorizing,
    ReauthRequired,
    Error,
    Disabled,
}

/// One of a device's MCP servers, for an agent's allow-list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerInfo {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub state: McpServerState,
    pub account_label: Option<String>,
}

/// Path segments the edge takes: ids are letters, digits, `-` and `_`.
pub(crate) fn segment(id: &str) -> AgentsResult<&str> {
    if !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        Ok(id)
    } else {
        Err(AgentsError::InvalidArgument(format!("`{id}` isn't an id")))
    }
}

impl Client {
    /// The person's accounts in other services as last heard; ask with
    /// [`Client::refresh_integrations`]. Changes with `WorkspaceChanged`.
    pub fn integrations(&self) -> IntegrationsView {
        self.inner.workspace.integrations()
    }

    /// Asks the edge what can be connected and what is.
    pub async fn refresh_integrations(&self) -> AgentsResult<IntegrationsView> {
        let heard = match self.inner.demo() {
            Some(demo) => Ok(demo.integrations()),
            None => {
                let path = format!("/integrations/{}", segment(self.org_id())?);
                self.edge_call(reqwest::Method::GET, &path, None)
                    .await
                    .and_then(|said| serde_json::from_value::<IntegrationsState>(said).map_err(|e| AgentsError::Internal(e.to_string())))
            }
        };
        let view = self.inner.workspace.update_integrations(|view| {
            match &heard {
                Ok(state) => view.heard(state),
                Err(error) => view.error = Some(error.to_string()),
            }
            view.clone()
        });
        self.inner.recompute_workspace();
        heard.map(|_| view)
    }

    /// Starts connecting `app`: the answer is the page the person signs in
    /// on, which the app opens in the browser. The list is asked after
    /// until the app is connected (five minutes at most), and when the app
    /// comes back to the front.
    pub async fn connect_integration(&self, app: &str) -> AgentsResult<String> {
        let url = match self.inner.demo() {
            Some(demo) => demo.connect_integration(app)?,
            None => {
                let path = format!("/integrations/{}/connect", segment(self.org_id())?);
                let said = self.edge_call(reqwest::Method::POST, &path, Some(json!({ "app": app }))).await?;
                said["url"].as_str().map(str::to_owned).unwrap_or_default()
            }
        };
        if !url.starts_with("https://") {
            return Err(AgentsError::refused("The sign-in page didn't come back; try again"));
        }
        self.inner.workspace.update_integrations(|view| {
            view.connecting = Some(app.to_owned());
            view.connecting_until_ms = now_ms() + SIGN_IN_WAIT_MS;
        });
        self.inner.recompute_workspace();
        follow_sign_in(&self.inner, app.to_owned());
        Ok(url)
    }

    /// Removes a connection (`connection_id` from the app's row), then asks
    /// for the list again.
    pub async fn disconnect_integration(&self, connection_id: &str) -> AgentsResult<()> {
        match self.inner.demo() {
            Some(demo) => demo.disconnect_integration(connection_id)?,
            None => {
                let path = format!("/integrations/{}/connections/{}", segment(self.org_id())?, segment(connection_id)?);
                self.edge_call(reqwest::Method::DELETE, &path, None).await?;
            }
        }
        self.refresh_integrations().await.map(drop)
    }

    /// The app came back to the front: a sign-in under way is asked after.
    pub(crate) fn integrations_foreground(&self) {
        if self.inner.workspace.integrations().waiting() {
            let client = self.clone();
            crate::runtime::shared().spawn(async move {
                let _ = client.refresh_integrations().await;
            });
        }
    }

    /// The MCP servers `device_id` has, for an agent's allow-list. What an
    /// agent asked to change about them is kept for "needs you" as well.
    pub async fn list_mcp_servers(&self, device_id: &str) -> AgentsResult<Vec<McpServerInfo>> {
        let device = self.device_row(device_id).ok_or_else(|| AgentsError::NotFound(device_id.to_owned()))?;
        self.reachable(&device)?;
        let reply = self
            .inner
            .host_rpc(device_id, methods::LIST_MCP_SERVERS, json!({}))
            .await
            .map_err(|err| AgentsError::of_host(device_id, methods::LIST_MCP_SERVERS, err))?;
        let snapshot = crate::agents::held_requests(reply, |held: &mut McpServersSnapshot| &mut held.requests)
            .ok_or_else(|| AgentsError::Internal(format!("{}: unreadable reply", methods::LIST_MCP_SERVERS)))?;
        self.inner.workspace.put_mcp_requests(device_id, Some(snapshot.requests.clone()));
        self.inner.recompute_workspace();
        Ok(snapshot
            .servers
            .into_iter()
            .map(|server| McpServerInfo {
                state: match server.status {
                    McpServerStatus::Connected => McpServerState::Connected,
                    McpServerStatus::NeedsAuth => McpServerState::NeedsAuth,
                    McpServerStatus::Authorizing => McpServerState::Authorizing,
                    McpServerStatus::ReauthRequired => McpServerState::ReauthRequired,
                    McpServerStatus::Error => McpServerState::Error,
                    McpServerStatus::Disabled => McpServerState::Disabled,
                },
                id: server.id,
                name: server.name,
                enabled: server.enabled,
                account_label: server.account_label,
            })
            .collect())
    }

    /// The person's yes or no to a change an agent asked for to one of
    /// `device_id`'s MCP servers, sent to that device.
    pub async fn answer_mcp_request(&self, device_id: &str, request_id: &str, approve: bool) -> AgentsResult<RequestOutcome> {
        self.resolve_mcp_request(device_id, request_id, approve, None).await
    }

    pub(crate) async fn resolve_mcp_request(
        &self, device_id: &str, request_id: &str, approve: bool, revision: Option<&str>,
    ) -> AgentsResult<RequestOutcome> {
        let device = self.device_row(device_id).ok_or_else(|| AgentsError::NotFound(device_id.to_owned()))?;
        self.reachable(&device)?;
        let (method, params) = match revision {
            Some(expected) => (methods::RESOLVE_REVIEWED_REQUEST,
                json!({"kind":"mcp","id":request_id,"approve":approve,"expectedRevision":expected})),
            None => (methods::RESOLVE_MCP_REQUEST, json!({"id":request_id,"approve":approve})),
        };
        let reply = self
            .inner
            .host_rpc(device_id, method, params)
            .await
            .map_err(|err| match err {
                // An engine from before takes the answer only in its own
                // window: its relay refuses it, in one of two wordings. Today's
                // engine takes it from the person on any of their devices, and
                // says in its own words why it doesn't from anyone else.
                crate::ClientError::HostError(words) if answered_only_there(&words) => {
                    AgentsError::Unsupported {
                        device_id: device_id.to_owned(),
                        capability: None,
                        reason: format!(
                            "{} takes a yes to a change of its MCP servers only in Wavex on it: answer it there",
                            self.device_name(&device)
                        ),
                    }
                }
                other => AgentsError::of_host(device_id, method, other),
            })?;
        let request: McpRequestView = serde_json::from_value(reply)
            .map_err(|err| AgentsError::Internal(format!("{method}: {err}")))?;
        if request.id != request_id {
            return Err(AgentsError::Internal("unexpected MCP request".into()));
        }
        let outcome = RequestOutcome {
            status: match request.status {
                McpRequestStatus::Pending => RequestStatus::Pending,
                McpRequestStatus::Approved => RequestStatus::Approved,
                McpRequestStatus::Declined => RequestStatus::Declined,
                McpRequestStatus::Failed => RequestStatus::Failed,
            },
            error: request.error.clone(),
        };
        self.inner.workspace.answered_mcp_request(device_id, request);
        self.inner.recompute_workspace();
        Ok(outcome)
    }

    /// One call to the edge as the person signed in here; the answer's
    /// JSON when it is a yes.
    pub(crate) async fn edge_call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> AgentsResult<Value> {
        match self.edge_said(method, path, body).await? {
            (status, said) if (200..300).contains(&status) => Ok(said),
            (status, said) => Err(edge_refusal(status, &said)),
        }
    }

    /// The edge's status and JSON, whatever it said.
    pub(crate) async fn edge_said(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> AgentsResult<(u16, Value)> {
        let Some(live) = self.inner.live() else {
            return Err(AgentsError::Internal("no edge in the demo".into()));
        };
        let url = format!("{}{}", live.edge.trim_end_matches('/'), path);
        let token = self.inner.tokens.bearer().await.map_err(|err| match err {
            crate::ClientError::Auth(reason) => AgentsError::Auth(reason),
            other => AgentsError::Network(other.to_string()),
        })?;
        let mut request = crate::auth::http().request(method, url).bearer_auth(token).timeout(Duration::from_secs(30));
        if let Some(body) = body {
            request = request.header("content-type", "application/json").body(body.to_string());
        }
        let response = request.send().await.map_err(|err| AgentsError::Network(err.to_string()))?;
        let status = response.status().as_u16();
        let text = response.text().await.map_err(|err| AgentsError::Network(err.to_string()))?;
        Ok((status, serde_json::from_str(&text).unwrap_or_default()))
    }
}

/// Whether a device's no to `ResolveMcpRequest` is the relay of an engine
/// from before, which took it only in its own window.
fn answered_only_there(words: &str) -> bool {
    words.contains("only answered over this device's local IPC")
        || words.contains("only this device's own window can do that")
}

/// What the edge's no means, in its own words.
pub(crate) fn edge_refusal(status: u16, said: &Value) -> AgentsError {
    let reason = said["message"]
        .as_str()
        .filter(|m| !m.trim().is_empty())
        .map_or_else(|| format!("The edge answered {status}"), str::to_owned);
    match status {
        401 => AgentsError::Auth(reason),
        400 | 403 | 404 | 409 | 413 | 429 => AgentsError::Refused { reason },
        _ => AgentsError::Network(reason),
    }
}

/// Asks after `app` while its sign-in is under way.
fn follow_sign_in(inner: &Arc<ClientInner>, app: String) {
    let weak = Arc::downgrade(inner);
    let every = if inner.is_demo() { DEMO_ASK_EVERY } else { ASK_EVERY };
    let cancel = inner.cancel.clone();
    crate::runtime::shared().spawn(async move {
        loop {
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep(every) => {}
            }
            let Some(inner) = weak.upgrade() else { return };
            let view = inner.workspace.integrations();
            if view.connecting.as_deref() != Some(app.as_str()) || !view.waiting() {
                // Over: whatever the last ask said stands.
                if view.connecting.as_deref() == Some(app.as_str()) {
                    inner.workspace.update_integrations(|view| view.connecting = None);
                    inner.recompute_workspace();
                }
                return;
            }
            let client = Client { inner };
            if let Err(error) = client.refresh_integrations().await {
                tracing::debug!(%error, %app, "integrations not heard while a sign-in is under way");
            }
        }
    });
}
