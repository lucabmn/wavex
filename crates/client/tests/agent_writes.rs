//! What the phone changes about agents and machines goes where it belongs:
//! agents, groups and tasks into the registry, for a device that runs them;
//! a sandbox's start and stop to the computer that keeps it; servers and
//! integrations to the edge as the person; an answer about MCP servers to
//! the device that holds the request. Each says why when it can't be done.

mod support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use serde_json::{Value, json};
use support::mock_edge::MockEdge;
use wavex_client::events::NullListener;
use wavex_client::{
    AgentDraft, AgentGroupDraft, AgentPlace, AgentsError, Client, ClientConfig, Credentials, IntegrationState,
    NeedsYouKind, SandboxAction, SandboxRunState, TaskLane,
};
use wavex_doc::RegistryDoc;
use wavex_proto::Device;
use wavex_rpc::{RpcError, RpcReply, methods};
use wavex_sync::RegistryClient;

const AGENTS: &str = "agents-v1";
const SANDBOXES: &str = "sandbox-device-v1";
const REQUESTS: &str = "agent-requests-v1";

#[path = "support/cloud_agents.rs"]
mod cloud_agents;

async fn until(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(secs), "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

/// A computer as the phone knows it: its row, and the beat that says it is on.
struct Computer {
    registry: RegistryClient,
    doc: Arc<Mutex<RegistryDoc>>,
}

impl Computer {
    async fn start(edge: &MockEdge, id: &str, caps: &[&str]) -> Self {
        let now = Utc::now();
        let device = Device {
            id: id.into(),
            name: id.into(),
            platform: "macos".into(),
            last_seen_at: Some(now),
            created_at: Some(now),
            version: Some(env!("CARGO_PKG_VERSION").into()),
            cursor_sdk_version: None,
            capabilities: wavex_client::rpc::capability::ALL_QUEUE.iter().chain(caps).map(|c| (*c).to_owned()).collect(),
            placement: Default::default(),
        };
        let doc = Arc::new(Mutex::new(RegistryDoc::new(id)));
        doc.lock().unwrap().upsert_device(&device).unwrap();
        let registry = RegistryClient::connect(&edge.registry.url(), doc.clone(), id).await.unwrap();
        registry.nudge();
        registry.set_presence(now_ms());
        Self { registry, doc }
    }

    fn away(&self) {
        self.registry.set_presence(now_ms() - 300_000);
    }
}

/// An engine that answers as it is told, and keeps what it was asked.
#[derive(Default)]
struct Engine {
    replies: Mutex<HashMap<&'static str, Result<Value, RpcError>>>,
    calls: Mutex<Vec<(String, Value)>>,
    hold_cloud_list: Mutex<Option<Arc<tokio::sync::Notify>>>,
}

impl Engine {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn answers(&self, method: &'static str, reply: Result<Value, RpcError>) {
        self.replies.lock().unwrap().insert(method, reply);
    }

    /// What it was asked, but the link's own first question.
    fn calls(&self) -> Vec<(String, Value)> {
        self.calls.lock().unwrap().iter().filter(|(method, _)| method != methods::LIST_HARNESSES).cloned().collect()
    }
}

#[async_trait::async_trait]
impl wavex_rpc::RpcService for Engine {
    async fn handle(&self, method: &str, params: Value) -> Result<RpcReply, RpcError> {
        self.calls.lock().unwrap().push((method.to_owned(), params));
        if method == methods::LIST_HARNESSES {
            return Ok(RpcReply::Value(json!([])));
        }
        if method == methods::LIST_CLOUD_AGENT_SESSIONS {
            let hold = self.hold_cloud_list.lock().unwrap().take();
            if let Some(hold) = hold { hold.notified().await; }
        }
        match self.replies.lock().unwrap().get(method) {
            Some(Ok(value)) => Ok(RpcReply::Value(value.clone())),
            Some(Err(RpcError::Failed(words))) => Err(RpcError::Failed(words.clone())),
            Some(Err(_)) | None => Err(RpcError::UnknownMethod(method.to_owned())),
        }
    }
}

fn serve(edge: &MockEdge, id: &str, engine: &Arc<Engine>) -> wavex_rpc::HostRelay {
    wavex_rpc::HostRelay::spawn(
        wavex_rpc::HostRelayConfig::new(edge.edge_url(), id, Arc::new(wavex_rpc::StaticToken("t".into()))),
        engine.clone(),
        Arc::new(|_| true),
    )
}

fn phone(edge_url: String, dir: &std::path::Path) -> Client {
    let mut config = ClientConfig::new(edge_url, dir);
    config.device_id = "ios-live".into();
    config.device_name = "Live iPhone".into();
    Client::new(config, Credentials::Dev { user_id: "user-1".into(), org_id: "org-1".into() }, Arc::new(NullListener))
        .unwrap()
}

async fn known(client: &Client, devices: &[&str]) {
    until("the devices to be known", 10, || devices.iter().all(|id| client.workspace().device(id).is_some())).await;
}

async fn online(edge: &MockEdge, client: &Client, device: &str) {
    until("the computer to be reachable", 10, || {
        edge.relay_host_connected(device) && client.workspace().device(device).is_some_and(|d| d.online)
    })
    .await;
}

/// The chat as the computer has it from the registry, once `when` holds.
async fn heard(computer: &Computer, id: &str, when: impl Fn(&wavex_proto::Chat) -> bool) -> wavex_proto::Chat {
    let mut found = None;
    until("the computer to hear of the chat", 10, || {
        found = computer.doc.lock().unwrap().chat(id).unwrap().filter(|chat| when(chat));
        found.is_some()
    })
    .await;
    found.unwrap()
}

fn draft(name: &str, home: &str, place: AgentPlace) -> AgentDraft {
    AgentDraft { name: name.into(), home_device_id: Some(home.into()), place, ..AgentDraft::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agents_groups_and_tasks_are_written_for_a_computer_that_runs_agents() {
    let edge = MockEdge::start().await;
    let mac = Computer::start(&edge, "dev-mac", &[AGENTS]).await;
    let _old = Computer::start(&edge, "old-mac", &[]).await;
    let dir = tempfile::tempdir().unwrap();
    let client = phone(edge.edge_url(), dir.path());
    known(&client, &["dev-mac", "old-mac"]).await;

    let homes = client.agent_homes();
    let home = |id: &str| homes.iter().find(|home| home.device_id == id).unwrap().clone();
    assert!(home("dev-mac").runs_agents && !home("dev-mac").runs_sandboxes);
    assert!(!home("old-mac").runs_agents);

    // A computer whose Wavex doesn't run agents is named as the reason.
    let refused = client.save_agent(None, &draft("Ledger", "old-mac", AgentPlace::Host)).unwrap_err();
    assert!(
        matches!(&refused, AgentsError::Unsupported { device_id, capability: Some(cap), .. } if device_id == "old-mac" && cap == AGENTS),
        "{refused:?}"
    );
    assert_eq!(refused.to_string(), "old-mac's Wavex doesn't run agents yet: update it, or pick another device");
    // So is one that runs no sandboxes, and Cloud.
    let refused = client.save_agent(None, &draft("Ledger", "dev-mac", AgentPlace::Sandbox)).unwrap_err();
    assert!(matches!(&refused, AgentsError::Unsupported { capability: Some(cap), .. } if cap == SANDBOXES), "{refused:?}");
    assert_eq!(refused.to_string(), "dev-mac can't run sandboxes yet");
    let refused = client.save_agent(None, &draft("Ledger", "dev-mac", AgentPlace::Cloud)).unwrap_err();
    assert_eq!(refused.to_string(), "Manage Cloud agents through their home computer");
    // The rules every device keeps say why in their words.
    let long = AgentDraft { instructions: "x".repeat(12_001), ..draft("Ledger", "dev-mac", AgentPlace::Host) };
    assert!(matches!(client.save_agent(None, &long), Err(AgentsError::Refused { .. })));
    assert!(client.workspace().agents.agents.is_empty(), "nothing was written");

    // Made: the agent, at home on the computer, with its main chat there.
    let group = client.save_agent_group(None, &AgentGroupDraft { name: "Ops".into(), ..Default::default() }).unwrap();
    let made = AgentDraft {
        instructions: "Watch the invoices.".into(),
        group_id: Some(group.clone()),
        emoji: Some("📒".into()),
        chief: true,
        allowed_integrations: Some(vec!["outlook".into()]),
        ..draft("Ledger", "dev-mac", AgentPlace::Host)
    };
    let id = client.save_agent(None, &made).unwrap();
    let agent = client.workspace().agents.agent(&id).cloned().unwrap();
    assert_eq!((agent.home_device_id.as_str(), agent.group_id.as_deref()), ("dev-mac", Some(group.as_str())));
    assert_eq!(agent.instructions, "Watch the invoices.");
    assert_eq!(agent.allowed_integrations.as_deref(), Some(&["outlook".to_owned()][..]));
    assert!(agent.chief && agent.chief_marked && agent.sandbox.is_none());
    let main = agent.main_chat_id.clone().unwrap();
    // The computer hears of it, and of its main chat there, through the registry.
    until("the computer to hear of the agent", 10, || mac.doc.lock().unwrap().read_agents().iter().any(|a| a.id == id)).await;
    let chat = heard(&mac, &main, |_| true).await;
    assert_eq!((chat.device_id.as_str(), chat.agent_id.as_deref()), ("dev-mac", Some(id.as_str())));
    assert_eq!(chat.cwd.as_deref(), Some(wavex_proto::agent_cwd(&id).as_str()));

    // Changed: a new name renames its main chat; its home stays.
    let renamed = AgentDraft { name: "Ledger II".into(), ..made.clone() };
    client.save_agent(Some(&id), &renamed).unwrap();
    heard(&mac, &main, |chat| chat.title.as_deref() == Some("Ledger II")).await;
    let moved = AgentDraft { home_device_id: Some("old-mac".into()), ..renamed.clone() };
    assert!(matches!(client.save_agent(Some(&id), &moved), Err(AgentsError::Refused { .. })));

    // A task is a chat of its own on the computer; its lane is the person's.
    let task = client.create_agent_task(&id, Some("Chase the March invoice")).unwrap();
    let chat = heard(&mac, &task, |_| true).await;
    assert_eq!((chat.device_id.as_str(), chat.agent_id.as_deref()), ("dev-mac", Some(id.as_str())));
    client.set_task_lane(&task, Some(TaskLane::Blocked), Some("a0")).unwrap();
    let shown = client.workspace().agents.agent(&id).unwrap().tasks.iter().find(|t| t.chat_id == task).cloned().unwrap();
    assert_eq!((shown.picked_lane, shown.rank.as_deref()), (Some(TaskLane::Blocked), Some("a0")));
    let lane = heard(&mac, &task, |chat| chat.task.as_ref().is_some_and(|t| t.lane.is_some())).await.task.unwrap();
    assert_eq!((lane.lane, lane.rank.as_deref()), (Some(TaskLane::Blocked), Some("a0")));
    assert!(matches!(client.set_task_lane(&main, None, None), Ok(())));
    assert!(matches!(client.set_task_lane("nope", None, None), Err(AgentsError::NotFound(_))));

    // The computer being away doesn't stop a write: it hears of it when back.
    mac.away();
    until("the computer to read offline", 10, || client.workspace().device("dev-mac").is_some_and(|d| !d.online)).await;
    client.save_agent_group(Some(&group), &AgentGroupDraft { name: "Operations".into(), hue: Some("teal".into()), ..Default::default() }).unwrap();
    assert_eq!(client.workspace().agents.groups[0].name, "Operations");

    // Put away with its main chat, back, and deleted; the group goes too.
    client.set_agent_archived(&id, true).unwrap();
    assert!(client.workspace().agents.archived.iter().any(|a| a.id == id));
    heard(&mac, &main, |chat| chat.archived).await;
    assert!(matches!(client.create_agent_task(&id, None), Err(AgentsError::Refused { .. })));
    client.set_agent_archived(&id, false).unwrap();
    client.delete_agent_group(&group).unwrap();
    assert_eq!(client.workspace().agents.agent(&id).unwrap().group_id, None);
    client.delete_agent(&id).unwrap();
    assert!(client.workspace().agents.agent(&id).is_none());
    assert!(matches!(client.delete_agent(&id), Err(AgentsError::NotFound(_))));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sandbox_is_started_and_stopped_by_the_computer_that_keeps_it() {
    let edge = MockEdge::start().await;
    let mac = Computer::start(&edge, "dev-mac", &[AGENTS, SANDBOXES]).await;
    let _old = Computer::start(&edge, "old-mac", &[AGENTS]).await;
    let engine = Engine::new();
    let sandbox = json!({ "deviceId": "sbx-1", "agentId": "quill", "state": "running", "createdAt": 5 });
    engine.answers(methods::LIST_SANDBOXES, Ok(json!({ "sandboxes": [sandbox] })));
    let stopped = json!({ "sandbox": { "deviceId": "sbx-1", "agentId": "quill", "state": "stopped", "createdAt": 5 } });
    engine.answers(methods::SANDBOX_ACTION, Ok(stopped));
    let relay = serve(&edge, "dev-mac", &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(edge.edge_url(), dir.path());
    known(&client, &["dev-mac", "old-mac"]).await;
    online(&edge, &client, "dev-mac").await;

    let listed = client.list_sandboxes("dev-mac").await.unwrap();
    assert_eq!(listed.unavailable, None);
    assert_eq!((listed.sandboxes[0].device_id.as_str(), listed.sandboxes[0].keeper_device_id.as_str()), ("sbx-1", "dev-mac"));
    let after = client.sandbox_action("dev-mac", "sbx-1", SandboxAction::Stop).await.unwrap();
    assert_eq!(after.state, SandboxRunState::Stopped);
    let calls = engine.calls();
    assert_eq!(calls.last().unwrap(), &(methods::SANDBOX_ACTION.to_owned(), json!({ "deviceId": "sbx-1", "action": "stop" })));

    // The computer's no reaches the person in its words.
    engine.answers(methods::SANDBOX_ACTION, Err(RpcError::Failed("No sandbox sbx-9 here".into())));
    let refused = client.sandbox_action("dev-mac", "sbx-9", SandboxAction::Retry).await.unwrap_err();
    assert_eq!(refused, AgentsError::Refused { reason: "No sandbox sbx-9 here".into() });

    // A computer that runs none isn't asked at all.
    let asked = engine.calls().len();
    let refused = client.sandbox_action("old-mac", "sbx-1", SandboxAction::Start).await.unwrap_err();
    assert!(matches!(&refused, AgentsError::Unsupported { capability: Some(cap), .. } if cap == SANDBOXES), "{refused:?}");
    assert_eq!(engine.calls().len(), asked);

    // Nor is one that is away.
    drop(relay);
    mac.away();
    until("the computer to read offline", 10, || client.workspace().device("dev-mac").is_some_and(|d| !d.online)).await;
    let away = client.list_sandboxes("dev-mac").await.unwrap_err();
    assert!(matches!(&away, AgentsError::Offline { device_id, .. } if device_id == "dev-mac"), "{away:?}");
    assert_eq!(away.to_string(), "dev-mac isn't reachable right now: try again once it's on");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agents_main_chat_is_archived_and_continued_by_its_home() {
    let edge = MockEdge::start().await;
    let _mac = Computer::start(&edge, "dev-mac", &[AGENTS]).await;
    let engine = Engine::new();
    let _relay = serve(&edge, "dev-mac", &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(edge.edge_url(), dir.path());
    known(&client, &["dev-mac"]).await;
    online(&edge, &client, "dev-mac").await;
    let id = client.save_agent(None, &draft("Ledger", "dev-mac", AgentPlace::Host)).unwrap();
    let old = client.workspace().agents.agent(&id).and_then(|agent| agent.main_chat_id.clone()).unwrap();
    // A chat this phone knows already stands in for the one the home makes.
    let new = client.create_agent_task(&id, Some("Next")).unwrap();

    // A device that doesn't know the call says so in a sentence.
    let refused = client.archive_and_continue_main_chat(&id).await.unwrap_err();
    assert_eq!(
        refused,
        AgentsError::Unsupported {
            device_id: "dev-mac".into(),
            capability: None,
            reason: "dev-mac needs a newer Wavex to start a new main chat: update Wavex there".into(),
        }
    );

    // The home's no reaches the person in its own words.
    let busy = "Ledger is still working in its main chat. Wait until it is done or stop it, then archive the chat and start a new one";
    engine.answers(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT, Err(RpcError::Failed(busy.into())));
    let refused = client.archive_and_continue_main_chat(&id).await.unwrap_err();
    assert_eq!(refused, AgentsError::Refused { reason: busy.into() });

    // Its yes names both chats; the home was asked for the agent.
    engine.answers(
        methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT,
        Ok(json!({ "agent": {}, "mainChatId": new, "previousChatId": old })),
    );
    let done = client.archive_and_continue_main_chat(&id).await.unwrap();
    assert_eq!(
        done,
        wavex_client::MainChatContinued { agent_id: id.clone(), main_chat_id: new.clone(), previous_chat_id: old.clone() }
    );
    assert_eq!(
        engine.calls().last().unwrap(),
        &(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT.to_owned(), json!({ "agentId": id }))
    );

    // An agent there is none of isn't asked about.
    let asked = engine.calls().len();
    assert_eq!(client.archive_and_continue_main_chat("nobody").await, Err(AgentsError::NotFound("nobody".into())));
    assert_eq!(engine.calls().len(), asked);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_an_agent_asks_of_mcp_servers_waits_under_needs_you() {
    let edge = MockEdge::start().await;
    let _mac = Computer::start(&edge, "dev-mac", &[AGENTS, REQUESTS]).await;
    let engine = Engine::new();
    let request = json!({
        "id": "m1", "action": "add", "preset": "sentry", "name": "Sentry", "url": "https://mcp.sentry.dev/mcp",
        "chatId": "chat-1", "title": "Add Sentry", "status": "pending", "createdAt": now_ms()
    });
    engine.answers(
        methods::LIST_MCP_SERVERS,
        Ok(json!({
            "servers": [{ "id": "github", "name": "GitHub", "enabled": true, "status": "connected" }],
            "requests": [request]
        })),
    );
    // What a computer that holds them answers to anyone but its own window.
    engine.answers(methods::LIST_AGENT_REQUESTS, Ok(json!({ "requests": [] })));
    let _relay = serve(&edge, "dev-mac", &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(edge.edge_url(), dir.path());
    known(&client, &["dev-mac"]).await;
    online(&edge, &client, "dev-mac").await;

    client.refresh_requests().await.unwrap();
    let needs = client.workspace().needs_you.clone();
    let item = needs.items.iter().find(|item| item.kind == NeedsYouKind::McpRequest).unwrap();
    assert_eq!((item.id.as_str(), item.title.as_str()), ("mcp:dev-mac:m1", "Add Sentry"));
    let held = item.request.as_ref().unwrap();
    assert_eq!((held.device_id.as_str(), held.mcp_change), ("dev-mac", Some(wavex_client::McpChangeKind::Add)));
    assert!(held.lines.iter().any(|line| line.field == "url" && line.value == "https://mcp.sentry.dev/mcp"));

    let servers = client.list_mcp_servers("dev-mac").await.unwrap();
    assert_eq!((servers[0].id.as_str(), servers[0].enabled), ("github", true));

    // A computer from before takes the answer only in its own window, and
    // says so in one of two wordings: the person is told so, by name.
    for before in [
        "ResolveMcpRequest is only answered over this device's local IPC",
        "ResolveMcpRequest: only this device's own window can do that",
    ] {
        engine.answers(methods::RESOLVE_MCP_REQUEST, Err(RpcError::Failed(before.into())));
        let refused = client.answer_mcp_request("dev-mac", "m1", true).await.unwrap_err();
        assert!(matches!(&refused, AgentsError::Unsupported { device_id, capability: None, .. } if device_id == "dev-mac"), "{refused:?}");
        assert_eq!(
            refused.to_string(),
            "dev-mac takes a yes to a change of its MCP servers only in Wavex on it: answer it there"
        );
    }
    assert!(client.workspace().needs_you.items.iter().any(|item| item.id == "mcp:dev-mac:m1"), "still waiting");

    // Today's computer takes it from the person only, and says so in its
    // own words to anyone else.
    let only = "Only the person answers a request for an MCP server, in Wavex on one of their own devices";
    engine.answers(methods::RESOLVE_MCP_REQUEST, Err(RpcError::Failed(only.into())));
    let refused = client.answer_mcp_request("dev-mac", "m1", true).await.unwrap_err();
    assert_eq!(refused, AgentsError::Refused { reason: only.into() });
    assert!(client.workspace().needs_you.items.iter().any(|item| item.id == "mcp:dev-mac:m1"), "still waiting");

    // The person's yes reaches the computer that holds it, and the request
    // no longer waits.
    let mut approved = request.clone();
    approved["status"] = json!("approved");
    approved["serverId"] = json!("sentry");
    engine.answers(methods::RESOLVE_MCP_REQUEST, Ok(approved));
    let outcome = client.answer_mcp_request("dev-mac", "m1", true).await.unwrap();
    assert_eq!((outcome.status, outcome.error), (wavex_client::RequestStatus::Approved, None));
    assert_eq!(
        engine.calls().last().unwrap(),
        &(methods::RESOLVE_MCP_REQUEST.to_owned(), json!({ "id": "m1", "approve": true }))
    );
    assert!(!client.workspace().needs_you.items.iter().any(|item| item.id == "mcp:dev-mac:m1"), "answered");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn servers_and_integrations_are_the_persons_own_at_the_edge() {
    let edge = MockEdge::start().await;
    let _server = Computer::start(&edge, "srv-1", &[AGENTS]).await;
    let dir = tempfile::tempdir().unwrap();
    let client = phone(edge.edge_url(), dir.path());
    known(&client, &["srv-1"]).await;

    // Servers: listed, added (again when the id the edge drew is taken), removed.
    edge.personal_reply(
        "GET /servers/org-1",
        200,
        json!({ "devices": [{ "deviceId": "srv-1", "name": "box", "enrolled": true, "createdAt": 5, "enrolledAt": 6 }] }),
    );
    let listed = client.list_servers().await.unwrap();
    assert_eq!((listed[0].device_id.as_str(), listed[0].name.as_deref(), listed[0].enrolled), ("srv-1", Some("box"), true));
    edge.personal_reply("POST /servers/org-1", 409, json!({ "error": "device_taken", "message": "That id names a device kept elsewhere." }));
    edge.personal_reply(
        "POST /servers/org-1",
        200,
        json!({ "deviceId": "srv-2", "name": "build box", "enrolled": false, "createdAt": 9, "code": "ABCD-EFGH", "expiresAt": 600_009 }),
    );
    let added = client.add_server(Some(" build box ")).await.unwrap();
    assert_eq!((added.server.device_id.as_str(), added.code.as_str(), added.expires_at_ms), ("srv-2", "ABCD-EFGH", 600_009));
    let posts: Vec<String> = edge.personal_calls().into_iter().filter(|call| call.starts_with("POST /servers")).collect();
    assert_eq!(posts.len(), 2, "{posts:?}");
    assert!(posts.iter().all(|call| call.starts_with(r#"POST /servers/org-1 {"name":"build box"} as user-1"#)), "{posts:?}");

    edge.personal_reply("DELETE /servers/org-1/srv-1", 200, json!({}));
    client.remove_server("srv-1").await.unwrap();
    assert!(client.workspace().device("srv-1").is_none(), "its device goes with it");
    assert!(matches!(client.remove_server("dev-mac").await, Err(AgentsError::InvalidArgument(_))));

    // Integrations: listed, connected in the browser and followed until done.
    let apps = |outlook: Value| json!({ "available": true, "apps": [{ "id": "outlook", "name": "Outlook", "connection": outlook }] });
    edge.personal_reply("GET /integrations/org-1", 200, apps(Value::Null));
    let view = client.refresh_integrations().await.unwrap();
    assert!(view.known && view.available);
    assert_eq!((view.apps[0].state, view.apps[0].connection_id.as_deref()), (IntegrationState::NotConnected, None));
    edge.personal_reply("POST /integrations/org-1/connect", 200, json!({ "url": "https://connect.example/outlook" }));
    edge.personal_reply("GET /integrations/org-1", 200, apps(json!({ "id": "ca_1", "state": "connected" })));
    assert_eq!(client.connect_integration("outlook").await.unwrap(), "https://connect.example/outlook");
    assert_eq!(client.integrations().connecting.as_deref(), Some("outlook"));
    until("the sign-in to be heard of", 10, || {
        let view = client.integrations();
        view.connecting.is_none() && view.apps[0].state == IntegrationState::Connected
    })
    .await;
    assert!(edge.personal_calls().iter().any(|call| call.starts_with(r#"POST /integrations/org-1/connect {"app":"outlook"}"#)));

    edge.personal_reply("DELETE /integrations/org-1/connections/ca_1", 200, json!({}));
    client.disconnect_integration("ca_1").await.unwrap();
    assert!(edge.personal_calls().iter().any(|call| call.starts_with("DELETE /integrations/org-1/connections/ca_1")));

    // The edge's no, in its words.
    edge.personal_reply("POST /integrations/org-1/connect", 400, json!({ "error": "bad_request", "message": "Unknown app." }));
    assert_eq!(client.connect_integration("nope").await.unwrap_err(), AgentsError::Refused { reason: "Unknown app.".into() });

    // No edge to ask: a network error, and what was heard stays.
    let gone = tempfile::tempdir().unwrap();
    let offline = phone("http://127.0.0.1:9".into(), gone.path());
    assert!(matches!(offline.list_servers().await, Err(AgentsError::Network(_))));
    assert!(matches!(offline.refresh_integrations().await, Err(AgentsError::Network(_))));
    assert!(offline.integrations().error.is_some());
}
