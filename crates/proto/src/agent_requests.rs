//! Changes to the person's agents that an agent asks for. An agent changes
//! no agent itself: it asks, the person sees what is asked and by whom, and
//! only their yes makes the change.
//!
//! The device the asking chat runs on keeps its requests and applies the
//! ones that are approved (`crates/engine/src/agent_requests.rs`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::agents::{Agent, AgentError, patched_agent};

/// A device that takes agents' requests to change agents and applies the
/// approved ones.
pub const AGENT_REQUESTS_CAPABILITY: &str = "agent-requests-v1";

/// Shared registry projection for ReviewRequest. Only its SHA-256 digest
/// crosses the wire. Follow the asking chat's ownership like chat_owner,
/// ignoring activity, read receipts, timestamps and other chat updates.
pub fn review_context(
    target: Option<&Agent>,
    chat_id: Option<&str>,
    agent: impl Fn(&str) -> Option<Agent>,
    chat: impl Fn(&str) -> Option<crate::Chat>,
) -> Value {
    let binding = |c: &crate::Chat| serde_json::json!([c.id, c.device_id, c.agent_id, c.parent_chat_id]);
    let main = target.and_then(|a| a.main_chat_id.as_deref()).and_then(&chat);
    let mut path = Vec::new();
    let mut next = chat_id.map(str::to_owned);
    let mut asker = None;
    for _ in 0..16 {
        let Some(c) = next.as_deref().and_then(&chat) else { break };
        path.push(binding(&c));
        if let Some(id) = c.agent_id {
            asker = agent(&id);
            break;
        }
        next = c.parent_chat_id;
    }
    serde_json::json!([target, main.as_ref().map(binding), path, asker])
}

/// The most requests that wait for the person at once on one device.
pub const MAX_AGENT_REQUESTS_PENDING: usize = 8;

/// The longest reason an agent gives with a request, in characters.
pub const MAX_AGENT_REQUEST_REASON_CHARS: usize = 300;

/// What an agent may ask to set on an agent: who it is and what it is told.
/// Where it lives, what it may reach and whether it is the chief are the
/// person's to set, in the app.
pub const AGENT_REQUEST_FIELDS: [&str; 4] = ["name", "role", "instructions", "groupId"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AgentChange {
    /// A new agent, at home on the device that takes the request.
    #[serde(rename_all = "camelCase")]
    Create { patch: Map<String, Value> },
    #[serde(rename_all = "camelCase")]
    Update { agent_id: String, patch: Map<String, Value> },
    /// Puts the agent away with its main chat. It can be brought back.
    #[serde(rename_all = "camelCase")]
    Archive { agent_id: String },
    /// Lets the agent use one more app of the integrations catalog.
    #[serde(rename_all = "camelCase")]
    AllowIntegration { agent_id: String, integration: String },
    /// Lets the agent use one more of the device's MCP servers.
    #[serde(rename_all = "camelCase")]
    AllowMcpServer { agent_id: String, server_id: String },
    /// Deletes the agent as the person would in the app. It can't be brought
    /// back.
    #[serde(rename_all = "camelCase")]
    Delete { agent_id: String },
}

impl AgentChange {
    /// The agent the change is to, when it is to one that exists.
    pub fn agent_id(&self) -> Option<&str> {
        match self {
            AgentChange::Create { .. } => None,
            AgentChange::Update { agent_id, .. }
            | AgentChange::Archive { agent_id }
            | AgentChange::AllowIntegration { agent_id, .. }
            | AgentChange::AllowMcpServer { agent_id, .. }
            | AgentChange::Delete { agent_id } => Some(agent_id),
        }
    }

    fn patch(&self) -> Option<&Map<String, Value>> {
        match self {
            AgentChange::Create { patch } | AgentChange::Update { patch, .. } => Some(patch),
            AgentChange::Archive { .. }
            | AgentChange::AllowIntegration { .. }
            | AgentChange::AllowMcpServer { .. }
            | AgentChange::Delete { .. } => None,
        }
    }
}

/// An app or MCP server a request may name, as the device that takes the
/// request knows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OfferedReach {
    pub id: String,
    pub name: Option<String>,
}

impl OfferedReach {
    pub fn new(id: impl Into<String>, name: Option<String>) -> Self {
        Self { id: id.into(), name: name.filter(|name| !name.trim().is_empty()) }
    }

    fn shown(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.id.clone())
    }
}

/// What there is for an agent to be allowed on the device that takes a
/// request: the apps of the integrations catalog and the device's MCP
/// servers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AgentRequestReach {
    pub integrations: Vec<OfferedReach>,
    pub servers: Vec<OfferedReach>,
}

/// Why a request can't be made as asked. Its text is for the agent that
/// asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentRequestError {
    /// A field an agent may not ask to set.
    Field(String),
    Empty,
    Unnamed,
    Unknown(String),
    Archived(String),
    /// The agent is already as asked; its name.
    Same(String),
    /// An app the integrations catalog doesn't have.
    UnknownIntegration(String),
    /// An MCP server the device doesn't have.
    UnknownServer(String),
    /// The agent may use it already: the agent's name, and the app or server.
    Allowed(String, String),
    /// The agent may use every MCP server already; its name.
    AllServers(String),
    /// The chief is deleted by the person only; its name.
    Chief(String),
    Agent(AgentError),
}

impl std::fmt::Display for AgentRequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentRequestError::Field(field) => write!(
                f,
                "An agent may ask to set name, role, instructions and groupId: `{field}` is the person's to set, in Wavex under Agents"
            ),
            AgentRequestError::Empty => f.write_str("Say what to change: name, role, instructions or groupId"),
            AgentRequestError::Unnamed => f.write_str("A new agent needs a name"),
            AgentRequestError::Unknown(id) => write!(f, "No agent `{id}`: list_agents names them"),
            AgentRequestError::Archived(name) => write!(f, "{name} is archived already"),
            AgentRequestError::Same(name) => write!(f, "That changes nothing: {name} is already like that"),
            AgentRequestError::UnknownIntegration(id) => {
                write!(f, "No app `{id}` in the integrations catalog: the integrations tool's `apps` names them")
            }
            AgentRequestError::UnknownServer(id) => {
                write!(f, "No MCP server `{id}` on this device: list_mcp_servers names them")
            }
            AgentRequestError::Allowed(name, what) => write!(f, "That changes nothing: {name} may use {what} already"),
            AgentRequestError::AllServers(name) => {
                write!(f, "That changes nothing: {name} may use every MCP server on this device already")
            }
            AgentRequestError::Chief(name) => {
                write!(f, "{name} is the chief: only the person deletes the chief, in Wavex under Agents")
            }
            AgentRequestError::Agent(error) => f.write_str(error.message()),
        }
    }
}

impl std::error::Error for AgentRequestError {}

impl From<AgentError> for AgentRequestError {
    fn from(error: AgentError) -> Self {
        AgentRequestError::Agent(error)
    }
}

/// One line of what a request would set, as the person is shown it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRequestLine {
    /// The field: one of [`AGENT_REQUEST_FIELDS`].
    pub field: String,
    /// What it would hold; empty when the change clears it.
    pub value: String,
    /// What it holds now, for a change to an agent that exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
}

/// What a change comes to, checked against the agents there are: the name
/// of the agent it makes or changes, and each field it would set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentChangeSummary {
    pub agent_name: String,
    pub lines: Vec<AgentRequestLine>,
}

fn shown(agent: &Agent, field: &str) -> String {
    match field {
        "name" => agent.name.clone(),
        "role" => agent.role.clone().unwrap_or_default(),
        "instructions" => agent.instructions.clone(),
        _ => agent.group_id.clone().unwrap_or_default(),
    }
}

/// Checks `change` as it would be applied on `device_id` and says what it
/// comes to, for a device with nothing to reach: a request for an app or an
/// MCP server names one it doesn't have.
pub fn summarize_agent_change(
    change: &AgentChange,
    agents: &[Agent],
    device_id: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<AgentChangeSummary, AgentRequestError> {
    summarize_agent_change_with(change, agents, &AgentRequestReach::default(), device_id, now)
}

/// The list `change` leaves the agent with, for a request for one more app
/// or MCP server: what it has and the one asked for.
pub fn allowed_after(agent: &Agent, change: &AgentChange) -> Option<(&'static str, Vec<String>)> {
    let (field, had, more) = match change {
        AgentChange::AllowIntegration { integration, .. } => ("allowedIntegrations", &agent.allowed_integrations, integration),
        AgentChange::AllowMcpServer { server_id, .. } => ("allowedServers", &agent.allowed_servers, server_id),
        _ => return None,
    };
    let mut list = had.clone().unwrap_or_default();
    if !list.contains(more) {
        list.push(more.clone());
    }
    Some((field, list))
}

/// Checks `change` as it would be applied on `device_id`, which offers
/// `reach`, and says what it comes to. An agent's request names only
/// [`AGENT_REQUEST_FIELDS`], must change something, and must leave an agent
/// that could be saved. It asks for one app of the catalog or one MCP server
/// of the device at a time, never for every one, and never deletes the
/// chief.
pub fn summarize_agent_change_with(
    change: &AgentChange,
    agents: &[Agent],
    reach: &AgentRequestReach,
    device_id: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<AgentChangeSummary, AgentRequestError> {
    let current = match change.agent_id() {
        Some(id) => Some(
            agents
                .iter()
                .find(|agent| agent.id == id)
                .ok_or_else(|| AgentRequestError::Unknown(id.to_owned()))?,
        ),
        None => None,
    };
    let Some(patch) = change.patch() else {
        let agent = current.expect("a change without a patch names its agent");
        let name = agent.name.clone();
        let line = |field: &str, value: String| AgentRequestLine { field: field.to_owned(), value, before: None };
        let lines = match change {
            AgentChange::Archive { .. } if agent.archived => return Err(AgentRequestError::Archived(name)),
            // Marked chief is enough, honoured or not (`chief_of`): one put
            // away is still the person's to delete.
            AgentChange::Delete { .. } if agent.chief => return Err(AgentRequestError::Chief(name)),
            AgentChange::AllowIntegration { integration, .. } => {
                let app = reach
                    .integrations
                    .iter()
                    .find(|app| app.id == *integration)
                    .ok_or_else(|| AgentRequestError::UnknownIntegration(integration.clone()))?;
                if agent.allows_integration(&app.id) {
                    return Err(AgentRequestError::Allowed(name, app.shown()));
                }
                vec![line("allowedIntegrations", app.shown())]
            }
            AgentChange::AllowMcpServer { server_id, .. } => {
                let server = reach
                    .servers
                    .iter()
                    .find(|server| server.id == *server_id)
                    .ok_or_else(|| AgentRequestError::UnknownServer(server_id.clone()))?;
                if agent.allowed_servers.is_none() {
                    return Err(AgentRequestError::AllServers(name));
                }
                if agent.allows_server(&server.id) {
                    return Err(AgentRequestError::Allowed(name, server.shown()));
                }
                vec![line("allowedServers", server.shown())]
            }
            _ => Vec::new(),
        };
        // A grant shown for approval must fit the same list the editor saves.
        if let Some((_, list)) = allowed_after(agent, change) {
            crate::agents::allow_list(Some(list))?;
        }
        return Ok(AgentChangeSummary { agent_name: name, lines });
    };
    if let Some(key) = patch.keys().find(|key| !AGENT_REQUEST_FIELDS.contains(&key.as_str())) {
        return Err(AgentRequestError::Field(key.clone()));
    }
    if patch.is_empty() {
        return Err(AgentRequestError::Empty);
    }
    if current.is_none() && !patch.get("name").and_then(Value::as_str).is_some_and(|name| !name.trim().is_empty()) {
        return Err(AgentRequestError::Unnamed);
    }
    let id = current.map_or("new", |agent| agent.id.as_str());
    let after = patched_agent(current, id, &Value::Object(patch.clone()), device_id, now)?;
    let lines: Vec<AgentRequestLine> = AGENT_REQUEST_FIELDS
        .iter()
        .filter(|field| patch.contains_key(**field))
        .filter_map(|field| {
            let value = shown(&after, field);
            let before = current.map(|agent| shown(agent, field));
            match &before {
                Some(before) if *before == value => None,
                None if value.is_empty() => None,
                _ => Some(AgentRequestLine { field: (*field).to_owned(), value, before }),
            }
        })
        .collect();
    if lines.is_empty() {
        return Err(AgentRequestError::Same(after.name));
    }
    Ok(AgentChangeSummary { agent_name: after.name, lines })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentRequestStatus {
    #[default]
    Pending,
    Approved,
    Declined,
    Failed,
}

/// A request as the person and the asking agent see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRequest {
    pub id: String,
    pub change: AgentChange,
    /// The agent it makes or changes, by name, as it would be after.
    pub agent_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<AgentRequestLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The chat that asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    /// The agent that asked, when the chat is one's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_agent_id: Option<String>,
    #[serde(default)]
    pub status: AgentRequestStatus,
    /// The agent an approved request made or changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// When it was asked, and once answered, when that was (epoch ms).
    pub at: i64,
}

/// The requests a device holds: those waiting, and those answered a short
/// while ago.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRequestsState {
    #[serde(default)]
    pub requests: Vec<AgentRequest>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use serde_json::json;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_800_000_000, 0).unwrap()
    }

    fn agent(id: &str, name: &str) -> Agent {
        patched_agent(None, id, &json!({ "name": name, "role": "Reads", "instructions": "Be brief." }), "desk", now()).unwrap()
    }

    fn patch(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn a_new_agent_is_summed_up_by_what_it_would_be_told() {
        let change = AgentChange::Create { patch: patch(json!({ "name": "  Inbox ", "role": "Sorts your mail", "instructions": "Read, then sort." })) };
        let summary = summarize_agent_change(&change, &[], "desk", now()).unwrap();
        assert_eq!(summary.agent_name, "Inbox");
        assert_eq!(
            summary.lines,
            vec![
                AgentRequestLine { field: "name".into(), value: "Inbox".into(), before: None },
                AgentRequestLine { field: "role".into(), value: "Sorts your mail".into(), before: None },
                AgentRequestLine { field: "instructions".into(), value: "Read, then sort.".into(), before: None },
            ]
        );
        assert_eq!(
            summarize_agent_change(&AgentChange::Create { patch: patch(json!({ "role": "x" })) }, &[], "desk", now()),
            Err(AgentRequestError::Unnamed)
        );
    }

    #[test]
    fn a_change_shows_what_was_there_and_only_what_differs() {
        let agents = [agent("research", "Research")];
        let change = AgentChange::Update {
            agent_id: "research".into(),
            patch: patch(json!({ "name": "Research", "role": null, "instructions": "Be thorough." })),
        };
        let summary = summarize_agent_change(&change, &agents, "desk", now()).unwrap();
        assert_eq!(summary.agent_name, "Research");
        assert_eq!(
            summary.lines,
            vec![
                AgentRequestLine { field: "role".into(), value: String::new(), before: Some("Reads".into()) },
                AgentRequestLine { field: "instructions".into(), value: "Be thorough.".into(), before: Some("Be brief.".into()) },
            ]
        );
        let same = AgentChange::Update { agent_id: "research".into(), patch: patch(json!({ "role": "Reads" })) };
        assert_eq!(summarize_agent_change(&same, &agents, "desk", now()), Err(AgentRequestError::Same("Research".into())));
        let none = AgentChange::Update { agent_id: "research".into(), patch: Map::new() };
        assert_eq!(summarize_agent_change(&none, &agents, "desk", now()), Err(AgentRequestError::Empty));
    }

    #[test]
    fn what_an_agent_reaches_and_where_it_lives_is_not_an_agents_to_ask_for() {
        let agents = [agent("research", "Research")];
        for field in ["chief", "homeDeviceId", "place", "allowedServers", "allowedIntegrations", "config", "runDeviceId", "archived", "mainChatId"] {
            let mut asked = patch(json!({ "name": "Research 2" }));
            asked.insert(field.into(), json!(true));
            for change in [
                AgentChange::Create { patch: asked.clone() },
                AgentChange::Update { agent_id: "research".into(), patch: asked.clone() },
            ] {
                assert_eq!(
                    summarize_agent_change(&change, &agents, "desk", now()),
                    Err(AgentRequestError::Field(field.into())),
                    "{field}"
                );
            }
        }
    }

    #[test]
    fn a_request_must_leave_an_agent_that_can_be_saved_and_name_one_that_exists() {
        let agents = [agent("research", "Research")];
        let long = AgentChange::Update { agent_id: "research".into(), patch: patch(json!({ "instructions": "x".repeat(20_000) })) };
        assert!(matches!(summarize_agent_change(&long, &agents, "desk", now()), Err(AgentRequestError::Agent(_))));
        let gone = AgentChange::Archive { agent_id: "nobody".into() };
        assert_eq!(summarize_agent_change(&gone, &agents, "desk", now()), Err(AgentRequestError::Unknown("nobody".into())));
        let away = AgentChange::Archive { agent_id: "research".into() };
        assert_eq!(
            summarize_agent_change(&away, &agents, "desk", now()),
            Ok(AgentChangeSummary { agent_name: "Research".into(), lines: Vec::new() })
        );
        let mut archived = agent("old", "Old");
        archived.archived = true;
        let twice = AgentChange::Archive { agent_id: "old".into() };
        assert_eq!(summarize_agent_change(&twice, &[archived], "desk", now()), Err(AgentRequestError::Archived("Old".into())));
    }

    #[test]
    fn a_change_reads_and_writes_as_the_tools_send_it() {
        let change: AgentChange =
            serde_json::from_value(json!({ "kind": "update", "agentId": "research", "patch": { "role": "Reads more" } })).unwrap();
        assert_eq!(change.agent_id(), Some("research"));
        assert_eq!(serde_json::to_value(AgentChange::Archive { agent_id: "a".into() }).unwrap(), json!({ "kind": "archive", "agentId": "a" }));
        assert_eq!(serde_json::to_value(AgentRequestStatus::Pending).unwrap(), json!("pending"));
        for (change, wire) in [
            (
                AgentChange::AllowIntegration { agent_id: "a".into(), integration: "outlook".into() },
                json!({ "kind": "allowIntegration", "agentId": "a", "integration": "outlook" }),
            ),
            (
                AgentChange::AllowMcpServer { agent_id: "a".into(), server_id: "linear".into() },
                json!({ "kind": "allowMcpServer", "agentId": "a", "serverId": "linear" }),
            ),
            (AgentChange::Delete { agent_id: "a".into() }, json!({ "kind": "delete", "agentId": "a" })),
        ] {
            assert_eq!(serde_json::to_value(&change).unwrap(), wire);
            assert_eq!(serde_json::from_value::<AgentChange>(wire).unwrap(), change);
            assert_eq!(change.agent_id(), Some("a"));
        }
    }

    fn reach() -> AgentRequestReach {
        AgentRequestReach {
            integrations: vec![OfferedReach::new("outlook", Some("Outlook".into()))],
            servers: vec![OfferedReach::new("linear", Some("Linear".into())), OfferedReach::new("notes", None)],
        }
    }

    #[test]
    fn an_agent_asks_for_one_app_of_the_catalog_it_hasnt_got() {
        let mut mail = agent("mail", "Mail");
        let ask = |app: &str| AgentChange::AllowIntegration { agent_id: "mail".into(), integration: app.into() };
        let summary = summarize_agent_change_with(&ask("outlook"), std::slice::from_ref(&mail), &reach(), "desk", now()).unwrap();
        assert_eq!(summary.agent_name, "Mail");
        assert_eq!(summary.lines, vec![AgentRequestLine { field: "allowedIntegrations".into(), value: "Outlook".into(), before: None }]);
        assert_eq!(
            summarize_agent_change_with(&ask("dropbox"), std::slice::from_ref(&mail), &reach(), "desk", now()),
            Err(AgentRequestError::UnknownIntegration("dropbox".into()))
        );
        assert_eq!(
            summarize_agent_change(&ask("outlook"), std::slice::from_ref(&mail), "desk", now()),
            Err(AgentRequestError::UnknownIntegration("outlook".into())),
            "a device that offers nothing has nothing to allow"
        );
        mail.allowed_integrations = Some(vec!["outlook".into()]);
        assert_eq!(
            summarize_agent_change_with(&ask("outlook"), std::slice::from_ref(&mail), &reach(), "desk", now()),
            Err(AgentRequestError::Allowed("Mail".into(), "Outlook".into()))
        );
        assert_eq!(allowed_after(&mail, &ask("teams")), Some(("allowedIntegrations", vec!["outlook".into(), "teams".into()])));
    }

    #[test]
    fn a_request_cannot_offer_a_server_that_would_overfill_the_allow_list() {
        let mut lin = agent("lin", "Lin");
        let change = AgentChange::AllowMcpServer { agent_id: "lin".into(), server_id: "notes".into() };
        lin.allowed_servers = Some((0..crate::agents::MAX_AGENT_ALLOWED).map(|i| format!("s{i}")).collect());
        assert_eq!(
            summarize_agent_change_with(&change, &[lin], &reach(), "desk", now()),
            Err(AgentRequestError::Agent(AgentError::Allowed))
        );
    }

    #[test]
    fn an_agent_asks_for_one_mcp_server_of_the_device_and_never_for_every_one() {
        let mut lin = agent("lin", "Lin");
        let ask = |server: &str| AgentChange::AllowMcpServer { agent_id: "lin".into(), server_id: server.into() };
        // An agent never limited may use every server already.
        assert_eq!(
            summarize_agent_change_with(&ask("linear"), std::slice::from_ref(&lin), &reach(), "desk", now()),
            Err(AgentRequestError::AllServers("Lin".into()))
        );
        lin.allowed_servers = Some(vec!["linear".into()]);
        assert_eq!(
            summarize_agent_change_with(&ask("linear"), std::slice::from_ref(&lin), &reach(), "desk", now()),
            Err(AgentRequestError::Allowed("Lin".into(), "Linear".into()))
        );
        let summary = summarize_agent_change_with(&ask("notes"), std::slice::from_ref(&lin), &reach(), "desk", now()).unwrap();
        assert_eq!(summary.lines, vec![AgentRequestLine { field: "allowedServers".into(), value: "notes".into(), before: None }]);
        assert_eq!(
            summarize_agent_change_with(&ask("github"), std::slice::from_ref(&lin), &reach(), "desk", now()),
            Err(AgentRequestError::UnknownServer("github".into()))
        );
        assert_eq!(allowed_after(&lin, &ask("notes")), Some(("allowedServers", vec!["linear".into(), "notes".into()])));
        assert_eq!(allowed_after(&lin, &AgentChange::Delete { agent_id: "lin".into() }), None);
    }

    #[test]
    fn an_agent_may_be_asked_away_for_good_but_the_chief_never() {
        let mut ada = agent("ada", "Ada");
        ada.chief = true;
        let agents = [ada, agent("inbox", "Inbox")];
        assert_eq!(
            summarize_agent_change(&AgentChange::Delete { agent_id: "ada".into() }, &agents, "desk", now()),
            Err(AgentRequestError::Chief("Ada".into()))
        );
        assert_eq!(
            summarize_agent_change(&AgentChange::Delete { agent_id: "inbox".into() }, &agents, "desk", now()),
            Ok(AgentChangeSummary { agent_name: "Inbox".into(), lines: Vec::new() })
        );
        assert_eq!(
            summarize_agent_change(&AgentChange::Delete { agent_id: "gone".into() }, &agents, "desk", now()),
            Err(AgentRequestError::Unknown("gone".into()))
        );
    }
}
