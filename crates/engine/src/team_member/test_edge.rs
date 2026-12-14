//! The edge as a team's member meets it, for this crate's tests: the
//! team's registry is the sync's own mock (`wavex_sync::registry::mock_team`,
//! the edge's member rules ported), and around it what the edge answers for
//! the team's devices, the organization's members and an admin's changes.
//!
//! The mock has no admin's view of the registry (the edge shows an admin
//! all of it). Here an admin is shown what they were granted, as any member,
//! and is given `manage` on each agent they make, so that it shows to them.

use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use serde_json::{Value, json};
use wavex_doc::{OpKind, RowOp};
use wavex_sync::registry::mock_team::MockTeamRegistry;
use wavex_sync::{StaticUrl, UrlProvider};

use super::{TeamEdge, Unreached, lock};
use crate::doc_host::EdgeConfig;

pub(crate) const NOT_ADMIN: &str = "Only an admin adds or removes the team's devices.";

#[derive(Default)]
struct State {
    admin: bool,
    /// How many of the next new devices are refused as somebody's already.
    taken: usize,
    devices: Vec<Value>,
    members: Vec<Value>,
    /// What the organization is called in the person's sign-in.
    org_name: Option<String>,
    calls: Vec<String>,
}

pub(crate) struct TestEdge {
    pub(crate) team: MockTeamRegistry,
    org: String,
    member: String,
    state: Mutex<State>,
}

impl TestEdge {
    pub(crate) async fn start(org: &str, member: &str) -> Arc<Self> {
        Arc::new(Self {
            team: MockTeamRegistry::start().await,
            org: org.to_owned(),
            member: member.to_owned(),
            state: Mutex::new(State::default()),
        })
    }

    /// The same edge as another person of the team asks it.
    pub(crate) fn make_admin(&self, admin: bool) {
        lock(&self.state).admin = admin;
        // The room reads them as what they are now: an admin reads every
        // agent, also one put away, and their sockets are closed for it.
        self.team.set_admin(&self.member, admin);
    }

    /// Has the next `times` new devices refused: their ids are taken.
    pub(crate) fn take_ids(&self, times: usize) {
        lock(&self.state).taken = times;
    }

    /// Names the organization in the person's sign-in (`/auth/orgs`).
    pub(crate) fn name_org(&self, name: Option<&str>) {
        lock(&self.state).org_name = name.map(str::to_owned);
    }

    pub(crate) fn set_members(&self, members: Vec<Value>) {
        lock(&self.state).members = members;
    }

    /// Every call made so far, as `METHOD /path` without its query.
    pub(crate) fn calls(&self) -> Vec<String> {
        lock(&self.state).calls.clone()
    }

    pub(crate) fn called(&self, call: &str) -> usize {
        lock(&self.state).calls.iter().filter(|made| made.as_str() == call).count()
    }

    pub(crate) fn devices(&self) -> Vec<Value> {
        lock(&self.state).devices.clone()
    }

    fn answer(&self, method: &reqwest::Method, path: &str, body: Option<&str>) -> (u16, String) {
        let said = |result: Result<String, (u16, String)>| match result {
            Ok(body) => (200, body),
            Err(refused) => refused,
        };
        let forbidden = |message: &str| (403, json!({ "error": "forbidden", "message": message }).to_string());
        let team = format!("/team/{}", self.org);
        let consents = format!("/integrations/{}/consents", self.org);
        let admin = lock(&self.state).admin;
        // Who left the team is answered that on every route.
        let left = || self.team.rows(&self.member).err();
        if path == format!("{team}/registry/rows") && method == reqwest::Method::GET {
            return said(self.team.rows(&self.member));
        }
        if path == format!("{team}/registry/push") && method == reqwest::Method::POST {
            let body = body.unwrap_or_default();
            if let Some(refused) = left() {
                return refused;
            }
            // An admin's change is taken as the team's own; a member's is
            // weighed write by write.
            let frame: Value = serde_json::from_str(body).unwrap_or_default();
            let ops: Vec<RowOp> = serde_json::from_value(frame["ops"].clone()).unwrap_or_default();
            if admin && ops.iter().any(|op| op.kind != "chats") {
                let made: Vec<String> = ops
                    .iter()
                    .filter(|op| op.kind == "agents" && op.op == OpKind::Upsert && self.team.row("agents", &op.id).is_none())
                    .map(|op| op.id.clone())
                    .collect();
                let applied = self.team.host_push(ops);
                for agent in made {
                    self.team.grant(&agent, &self.member, Some("manage"));
                }
                return (200, json!({ "batch": frame["batch"], "seq": self.team.seq(), "applied": applied }).to_string());
            }
            return said(self.team.push(&self.member, body));
        }
        if path == consents && method == reqwest::Method::GET {
            return said(self.team.consents(&self.member));
        }
        if let Some(agent) = path.strip_prefix(&format!("{consents}/")) {
            return match method.as_str() {
                "PUT" => {
                    // The apps the member's client named, where it named any.
                    let named: Option<Vec<String>> = body
                        .as_deref()
                        .and_then(|body| serde_json::from_str::<Value>(body).ok())
                        .and_then(|body| serde_json::from_value(body["apps"].clone()).ok());
                    said(self.team.give_consent_for(&self.member, agent, named.as_deref()))
                }
                "DELETE" => said(self.team.take_consent(&self.member, agent)),
                _ => (404, json!({ "error": "not_found" }).to_string()),
            };
        }
        if path == format!("{team}/devices") {
            if let Some(refused) = left() {
                return refused;
            }
            if !admin {
                return forbidden(NOT_ADMIN);
            }
            if method == reqwest::Method::GET {
                return (200, json!({ "devices": lock(&self.state).devices }).to_string());
            }
            if method == reqwest::Method::POST {
                let asked: Value = serde_json::from_str(body.unwrap_or_default()).unwrap_or_default();
                let Some(device_id) = asked["deviceId"].as_str().filter(|id| id.starts_with("tdev-")) else {
                    return (400, json!({ "error": "bad_request", "message": "Bad deviceId." }).to_string());
                };
                {
                    let mut state = lock(&self.state);
                    if state.taken > 0 {
                        state.taken -= 1;
                        return (409, json!({ "error": "device_taken" }).to_string());
                    }
                }
                let mut record = json!({
                    "deviceId": device_id, "addedBy": self.member, "enrolled": false, "createdAt": 1_700_000_000_000i64,
                });
                if let Some(name) = asked["name"].as_str() {
                    record["name"] = json!(name);
                }
                lock(&self.state).devices.push(record.clone());
                record["enroll"] = json!(format!("{}.team-{}.{device_id}.CODE", self.org, self.org));
                record["expiresAt"] = json!(1_700_000_600_000i64);
                return (200, record.to_string());
            }
        }
        if let Some(device_id) = path.strip_prefix(&format!("{team}/devices/")) {
            if let Some(refused) = left() {
                return refused;
            }
            if !admin {
                return forbidden(NOT_ADMIN);
            }
            if device_id.ends_with("/rpc") && method == reqwest::Method::POST {
                let asked: Value = serde_json::from_str(body.unwrap()).unwrap();
                if asked["method"] == wavex_rpc::methods::LIST_HARNESSES {
                    return (200, json!({"result":[{"id":"codex"},{"id":"claude-code"},{"id":"muse"},{}]}).to_string());
                }
            }
            if method == reqwest::Method::DELETE {
                lock(&self.state).devices.retain(|device| device["deviceId"] != device_id);
                return (200, json!({ "ok": true, "pending": 0 }).to_string());
            }
        }
        if path == format!("/auth/orgs/{}/members", self.org) && method == reqwest::Method::GET {
            if let Some(refused) = left() {
                return refused;
            }
            return (200, json!({ "members": lock(&self.state).members }).to_string());
        }
        if path == "/auth/orgs" && method == reqwest::Method::GET {
            // As WorkOS lists one without a name: by its id.
            let name = lock(&self.state).org_name.clone().unwrap_or_else(|| self.org.clone());
            let orgs = json!([
                { "id": "om_other", "organizationId": "org-elsewhere", "name": "Elsewhere", "role": "member" },
                { "id": "om_1", "organizationId": self.org, "name": name, "role": if admin { "admin" } else { "member" } },
            ]);
            return (200, json!({ "orgs": orgs }).to_string());
        }
        (404, json!({ "error": "not_found" }).to_string())
    }
}

impl TeamEdge for TestEdge {
    fn socket(&self, _path: String) -> Arc<dyn UrlProvider> {
        Arc::new(StaticUrl(self.team.ws_url(&self.member)))
    }

    fn call(
        &self,
        method: reqwest::Method,
        path: String,
        body: Option<String>,
    ) -> BoxFuture<'static, Result<(u16, String), Unreached>> {
        let path = path.split('?').next().unwrap_or_default().to_owned();
        lock(&self.state).calls.push(format!("{method} {path}"));
        let answer = self.answer(&method, &path, body.as_deref());
        Box::pin(async move { Ok(answer) })
    }

    fn rooms(&self, base: &str) -> EdgeConfig {
        EdgeConfig::with_static_token(format!("http://127.0.0.1:9{base}"), "test")
    }
}
