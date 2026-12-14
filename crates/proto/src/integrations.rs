//! Integrations: the person's accounts in other services (SharePoint,
//! Outlook, …), connected once at the edge and used by their agents as
//! them. Reading goes straight through. A tool that changes something waits
//! as an [`IntegrationRequest`] until the person says yes.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// An engine that lists, connects and runs integrations.
pub const INTEGRATIONS_CAPABILITY: &str = "integrations-v1";

/// How many requests may wait for the person at once.
pub const MAX_INTEGRATION_REQUESTS_PENDING: usize = 8;

/// The most a request's arguments may come to as JSON. The person has to be
/// able to read what they approve.
pub const MAX_INTEGRATION_REQUEST_BYTES: usize = 64 * 1024;

pub const MAX_INTEGRATION_REQUEST_REASON_CHARS: usize = 500;

/// The longest one argument is shown at.
const MAX_LINE_CHARS: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IntegrationConnectionState {
    Connected,
    /// The person hasn't finished signing in.
    Pending,
    /// The service no longer honours it; they connect again. Also what a
    /// state this build doesn't know reads as.
    #[serde(other)]
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrationConnection {
    pub id: String,
    pub state: IntegrationConnectionState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrationApp {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<IntegrationConnection>,
    /// A team's agent was given this app, and the member whose chat it is
    /// hasn't said yes to it yet: nothing of their account there is told,
    /// and no tool of it runs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_consent: bool,
}

impl IntegrationApp {
    pub fn connected(&self) -> bool {
        self.connection.as_ref().is_some_and(|c| c.state == IntegrationConnectionState::Connected)
    }
}

/// What can be connected and what is. `available` is false where there are
/// no integrations at all: signed out, a local workspace, or a server
/// without them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrationsState {
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub apps: Vec<IntegrationApp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrationTool {
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// JSON Schema of its arguments.
    #[serde(default)]
    pub input: Value,
    /// Whether it changes anything. The edge decides; a tool it can't tell
    /// counts as one that does.
    #[serde(default = "yes")]
    pub writes: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IntegrationRequestStatus {
    Pending,
    /// The person said yes and the tool ran.
    Approved,
    Declined,
    /// The person said yes, and it couldn't be run or the tool failed.
    Failed,
}

/// One argument of a request, as the person is shown it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrationRequestLine {
    pub field: String,
    pub value: String,
}

/// A tool that changes something, waiting for the person's yes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrationRequest {
    pub id: String,
    pub app: String,
    pub app_name: String,
    pub tool: String,
    /// The tool's name for people ("Send email").
    pub title: String,
    /// Exactly what would be run.
    pub arguments: Map<String, Value>,
    pub lines: Vec<IntegrationRequestLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The chat that asked, which is told the answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_agent_id: Option<String>,
    pub status: IntegrationRequestStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// When it was asked, then when it was answered (epoch milliseconds).
    pub at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrationRequestsState {
    #[serde(default)]
    pub requests: Vec<IntegrationRequest>,
}

/// Each argument on a line of its own: text as it is, anything else as
/// JSON, cut where it gets too long to read.
pub fn integration_request_lines(arguments: &Map<String, Value>) -> Vec<IntegrationRequestLine> {
    arguments
        .iter()
        .map(|(field, value)| {
            let whole = match value {
                Value::String(text) => text.clone(),
                other => serde_json::to_string_pretty(other).unwrap_or_default(),
            };
            let mut shown: String = whole.chars().take(MAX_LINE_CHARS).collect();
            if shown.len() < whole.len() {
                shown.push('…');
            }
            IntegrationRequestLine { field: field.clone(), value: shown }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_the_edge_lists_is_read_and_an_unknown_state_is_a_broken_connection() {
        let state: IntegrationsState = serde_json::from_value(json!({
            "available": true,
            "apps": [
                { "id": "outlook", "name": "Outlook", "connection": { "id": "ca_1", "state": "connected" } },
                { "id": "teams", "name": "Microsoft Teams", "connection": { "id": "ca_2", "state": "suspended" } },
                { "id": "sharepoint", "name": "SharePoint" }
            ]
        }))
        .unwrap();
        assert!(state.available && state.apps[0].connected());
        assert_eq!(state.apps[1].connection.as_ref().unwrap().state, IntegrationConnectionState::Broken);
        assert!(!state.apps[1].connected() && !state.apps[2].connected());
        assert!(state.apps.iter().all(|app| !app.needs_consent));
        assert!(serde_json::to_value(&state.apps[2]).unwrap().get("needsConsent").is_none());
        let waits: IntegrationApp = serde_json::from_value(json!({ "id": "teams", "name": "Microsoft Teams", "needsConsent": true })).unwrap();
        assert!(waits.needs_consent && !waits.connected());
        assert_eq!(serde_json::to_value(&waits).unwrap()["needsConsent"], true);
        assert_eq!(IntegrationsState::default(), serde_json::from_value(json!({})).unwrap());
    }

    #[test]
    fn a_tool_that_doesnt_say_whether_it_writes_is_one_that_does() {
        let tool: IntegrationTool = serde_json::from_value(json!({ "name": "OUTLOOK_SEND_EMAIL" })).unwrap();
        assert!(tool.writes);
        let read: IntegrationTool = serde_json::from_value(json!({ "name": "OUTLOOK_LIST_MESSAGES", "writes": false })).unwrap();
        assert!(!read.writes);
    }

    #[test]
    fn a_requests_arguments_are_shown_one_to_a_line_and_cut_when_long() {
        let arguments = json!({ "to": "a@example.com", "cc": ["b@example.com"], "body": "x".repeat(MAX_LINE_CHARS + 10) });
        let lines = integration_request_lines(arguments.as_object().unwrap());
        let line = |field: &str| lines.iter().find(|line| line.field == field).unwrap().value.clone();
        assert_eq!(line("to"), "a@example.com");
        assert_eq!(line("cc"), "[\n  \"b@example.com\"\n]");
        assert_eq!(line("body").chars().count(), MAX_LINE_CHARS + 1);
        assert!(line("body").ends_with('…'));
    }
}
