//! What a computer holds for the person is followed live while the app asks
//! for it, and only then.

mod support;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use serde_json::{Value, json};
use support::mock_edge::MockEdge;
use tokio::sync::watch;
use wavex_client::events::NullListener;
use wavex_client::{Client, ClientConfig, Credentials};
use wavex_doc::RegistryDoc;
use wavex_proto::{
    AgentChange, AgentRequest, AgentRequestStatus, Device, IntegrationRequest,
    IntegrationRequestStatus,
};
use wavex_rpc::methods;
use wavex_sync::RegistryClient;

const HOST: &str = "dev-mac";
const HOLDS: [&str; 2] = ["agent-requests-v1", "integrations-v1"];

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
    _doc: Arc<Mutex<RegistryDoc>>,
}

impl Computer {
    async fn start(edge: &MockEdge, id: &str, holds: &[&str]) -> Self {
        let now = Utc::now();
        let device = Device {
            id: id.into(),
            name: id.into(),
            platform: "macos".into(),
            last_seen_at: Some(now),
            created_at: Some(now),
            version: Some(env!("CARGO_PKG_VERSION").into()),
            cursor_sdk_version: None,
            capabilities: wavex_client::rpc::capability::ALL_QUEUE
                .iter()
                .chain(holds)
                .map(|c| (*c).to_owned())
                .collect(),
            placement: Default::default(),
        };
        let doc = Arc::new(Mutex::new(RegistryDoc::new(id)));
        doc.lock().unwrap().upsert_device(&device).unwrap();
        let registry = RegistryClient::connect(&edge.registry.url(), doc.clone(), id).await.unwrap();
        registry.nudge();
        registry.set_presence(now_ms());
        Self { registry, _doc: doc }
    }

    fn here(&self) {
        self.registry.set_presence(now_ms());
    }

    fn away(&self) {
        self.registry.set_presence(now_ms() - 300_000);
    }
}

fn serve(edge: &MockEdge, id: &str, engine: &Arc<Engine>) -> wavex_rpc::HostRelay {
    wavex_rpc::HostRelay::spawn(
        wavex_rpc::HostRelayConfig::new(edge.edge_url(), id, Arc::new(wavex_rpc::StaticToken("t".into()))),
        engine.clone(),
        Arc::new(|_| true),
    )
}

/// Counts a stream for as long as its caller keeps it.
struct Open(Arc<AtomicUsize>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The engine's side of the two streams: what it holds, how often it was
/// asked, and how many streams are open now.
struct Engine {
    agent: watch::Sender<Value>,
    integration: watch::Sender<Value>,
    /// Bumped to end every open stream, as an engine that restarts does.
    cut: watch::Sender<u32>,
    subscribed: [AtomicUsize; 2],
    open: Arc<AtomicUsize>,
    listed: AtomicUsize,
    fail_list: AtomicBool,
    answers: Mutex<Vec<(String, Value)>>,
    /// An engine that says it holds requests and doesn't know the methods.
    unknown: AtomicBool,
    /// What it says of its MCP servers when read: only read, not followed.
    mcp: Mutex<Value>,
}

impl Engine {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            agent: watch::channel(json!({ "requests": [] })).0,
            integration: watch::channel(json!({ "requests": [] })).0,
            cut: watch::channel(0).0,
            subscribed: [AtomicUsize::new(0), AtomicUsize::new(0)],
            open: Arc::new(AtomicUsize::new(0)),
            listed: AtomicUsize::new(0),
            fail_list: AtomicBool::new(false),
            answers: Mutex::new(Vec::new()),
            unknown: AtomicBool::new(false),
            mcp: Mutex::new(json!({})),
        })
    }

    fn holds_agent(&self, ids: &[&str]) {
        let requests: Vec<AgentRequest> = ids.iter().map(|id| asked(id)).collect();
        self.agent.send_replace(json!({ "requests": requests }));
    }

    fn holds_integration(&self, ids: &[&str]) {
        let requests: Vec<IntegrationRequest> = ids.iter().map(|id| write(id)).collect();
        self.integration.send_replace(json!({ "requests": requests }));
    }

    fn subscribed(&self) -> (usize, usize) {
        (self.subscribed[0].load(Ordering::SeqCst), self.subscribed[1].load(Ordering::SeqCst))
    }

    fn open(&self) -> usize {
        self.open.load(Ordering::SeqCst)
    }

    fn cut(&self) {
        self.cut.send_modify(|cuts| *cuts += 1);
    }

    /// The state now, then every later one, until the stream is cut.
    fn follow(&self, state: &watch::Sender<Value>, which: usize) -> wavex_rpc::RpcReply {
        self.subscribed[which].fetch_add(1, Ordering::SeqCst);
        self.open.fetch_add(1, Ordering::SeqCst);
        let mut state = state.subscribe();
        state.mark_changed();
        let seed = (state, self.cut.subscribe(), Open(self.open.clone()));
        let stream = futures::stream::unfold(seed, |(mut state, mut cut, open)| async move {
            tokio::select! {
                _ = cut.changed() => None,
                changed = state.changed() => {
                    changed.ok()?;
                    let item = state.borrow_and_update().clone();
                    Some((item, (state, cut, open)))
                }
            }
        });
        wavex_rpc::RpcReply::Stream(Box::pin(stream))
    }
}

#[async_trait::async_trait]
impl wavex_rpc::RpcService for Engine {
    async fn handle(&self, method: &str, params: Value) -> Result<wavex_rpc::RpcReply, wavex_rpc::RpcError> {
        if self.fail_list.load(Ordering::SeqCst) && method == methods::LIST_AGENT_REQUESTS {
            return Err(wavex_rpc::RpcError::Failed("unavailable".into()));
        }
        let watched = [methods::WATCH_AGENT_REQUESTS, methods::WATCH_INTEGRATION_REQUESTS];
        if let Some(which) = watched.iter().position(|watch| *watch == method)
            && self.unknown.load(Ordering::SeqCst)
        {
            self.subscribed[which].fetch_add(1, Ordering::SeqCst);
            return Err(wavex_rpc::RpcError::UnknownMethod(method.to_owned()));
        }
        match method {
            // What a new link asks first, to know the engine answers.
            methods::LIST_HARNESSES => Ok(wavex_rpc::RpcReply::Value(json!([]))),
            methods::WATCH_AGENT_REQUESTS => Ok(self.follow(&self.agent, 0)),
            methods::WATCH_INTEGRATION_REQUESTS => Ok(self.follow(&self.integration, 1)),
            methods::LIST_AGENT_REQUESTS => {
                self.listed.fetch_add(1, Ordering::SeqCst);
                Ok(wavex_rpc::RpcReply::Value(self.agent.borrow().clone()))
            }
            methods::LIST_INTEGRATION_REQUESTS => {
                self.listed.fetch_add(1, Ordering::SeqCst);
                Ok(wavex_rpc::RpcReply::Value(self.integration.borrow().clone()))
            }
            methods::LIST_MCP_SERVERS => Ok(wavex_rpc::RpcReply::Value(self.mcp.lock().unwrap().clone())),
            methods::RESOLVE_INTEGRATION_REQUEST => {
                // Simulate a host replying about the first row regardless of the id asked for.
                let mut row = self.integration.borrow()["requests"][0].clone();
                row["status"] = if params["approve"] == true { json!("approved") } else { json!("declined") };
                Ok(wavex_rpc::RpcReply::Value(json!({ "request": row })))
            }
            "ReviewRequest" => {
                self.listed.fetch_add(1, Ordering::SeqCst);
                let reply = if params["kind"] == "agent" {
                    self.agent.borrow().clone()
                } else {
                    self.mcp.lock().unwrap().clone()
                };
                Ok(wavex_rpc::RpcReply::Value(reply))
            }
            methods::RESOLVE_AGENT_REQUEST | methods::RESOLVE_MCP_REQUEST | "ResolveReviewedRequest" => {
                self.answers.lock().unwrap().push((method.to_owned(), params.clone()));
                let agent = method == methods::RESOLVE_AGENT_REQUEST || params["kind"] == "agent";
                let mut row = if agent {
                    self.agent.borrow()["requests"][0].clone()
                } else {
                    self.mcp.lock().unwrap()["requests"][0].clone()
                };
                row["status"] = if params["approve"] == true { json!("approved") } else { json!("declined") };
                Ok(wavex_rpc::RpcReply::Value(if agent { json!({"request":row}) } else { row }))
            }
            other => Err(wavex_rpc::RpcError::UnknownMethod(other.to_owned())),
        }
    }
}

fn asked(id: &str) -> AgentRequest {
    AgentRequest {
        id: id.into(),
        agent_name: "Ledger".into(),
        lines: Vec::new(),
        change: AgentChange::Create {
            patch: json!({ "name": "Ledger" }).as_object().cloned().unwrap(),
        },
        reason: None,
        chat_id: None,
        by_agent_id: None,
        status: AgentRequestStatus::Pending,
        agent_id: None,
        error: None,
        at: now_ms(),
    }
}

fn write(id: &str) -> IntegrationRequest {
    let arguments = json!({ "to": "ops@example.com" }).as_object().cloned().unwrap();
    IntegrationRequest {
        id: id.into(),
        app: "mail".into(),
        app_name: "Mail".into(),
        tool: "send_email".into(),
        title: "Send email".into(),
        lines: wavex_proto::integration_request_lines(&arguments),
        arguments,
        reason: None,
        chat_id: None,
        by_agent_id: None,
        status: IntegrationRequestStatus::Pending,
        error: None,
        at: now_ms(),
    }
}

fn phone(edge: &MockEdge, dir: &std::path::Path) -> Client {
    let mut config = ClientConfig::new(edge.edge_url(), dir);
    config.device_id = "ios-live".into();
    config.device_name = "Live iPhone".into();
    Client::new(
        config,
        Credentials::Dev { user_id: "user-1".into(), org_id: "org-1".into() },
        Arc::new(NullListener),
    )
    .unwrap()
}

/// What the workspace says needs the person, in a stable order.
fn needs(client: &Client) -> Vec<String> {
    let mut ids: Vec<String> = client.workspace().needs_you.items.iter().map(|item| item.id.clone()).collect();
    ids.sort();
    ids
}

async fn online(edge: &MockEdge, client: &Client, device: &str) {
    until("the computer to be reachable", 10, || {
        edge.relay_host_connected(device) && client.workspace().device(device).is_some_and(|d| d.online)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn integration_answer_for_another_id_leaves_both_cards_waiting() {
    let edge = MockEdge::start().await;
    let _host = Computer::start(&edge, HOST, &HOLDS).await;
    let engine = Engine::new();
    engine.holds_integration(&["first", "second"]);
    let _relay = serve(&edge, HOST, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(&edge, dir.path());
    online(&edge, &client, HOST).await;
    client.refresh_requests().await.unwrap();
    let both = ["integration:dev-mac:first", "integration:dev-mac:second"];
    assert_eq!(needs(&client), both);
    let answer = client.answer_integration_request(HOST, "second", true).await;
    assert_eq!(needs(&client), both);
    assert!(answer.is_err());
    client.answer_integration_request(HOST, "first", false).await.unwrap();
    assert_eq!(needs(&client), ["integration:dev-mac:second"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn held_requests_are_followed_only_while_the_app_asks_for_them() {
    let edge = MockEdge::start().await;
    let host = Computer::start(&edge, HOST, &HOLDS).await;
    let engine = Engine::new();
    engine.holds_agent(&["a1"]);
    engine.holds_integration(&["w1"]);
    let relay = serve(&edge, HOST, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(&edge, dir.path());
    online(&edge, &client, HOST).await;

    // Nobody looks: nothing is asked, and no link is made to ask on.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(engine.subscribed(), (0, 0));
    assert_eq!(edge.relay_client_dials(HOST), 0);
    assert!(needs(&client).is_empty());

    // On: what the computer holds arrives by itself, without a read.
    client.set_requests_live(true);
    let both = ["agent-request:dev-mac:a1", "integration:dev-mac:w1"];
    until("what is held", 10, || needs(&client) == both).await;
    assert_eq!(engine.subscribed(), (1, 1));
    assert_eq!(engine.listed.load(Ordering::SeqCst), 0, "followed, not read");
    client.set_requests_live(true);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(engine.subscribed(), (1, 1), "asked for twice is followed once");

    // Every later state replaces the one before.
    engine.holds_agent(&["a1", "a2"]);
    until("the second request", 5, || needs(&client).len() == 3).await;
    engine.holds_agent(&["a2"]);
    engine.holds_integration(&[]);
    until("the answered ones to go", 5, || needs(&client) == ["agent-request:dev-mac:a2"]).await;
    assert_eq!(engine.subscribed(), (1, 1));
    assert_eq!(client.workspace().needs_you.urgent_count, 1);

    // The engine ends its streams: both are asked for again, and what was
    // last heard stays in between.
    engine.cut();
    until("the streams again", 10, || engine.subscribed() == (2, 2) && engine.open() == 2).await;
    assert_eq!(needs(&client), ["agent-request:dev-mac:a2"]);
    engine.holds_integration(&["w2"]);
    until("a state on the new stream", 5, || needs(&client).len() == 2).await;

    // The computer goes away: what it last said stays, and it isn't dialed
    // over and over while it is gone.
    drop(relay);
    host.away();
    until("the computer to read offline", 10, || {
        client.workspace().device(HOST).is_some_and(|d| !d.online)
    })
    .await;
    until("its streams to end", 10, || engine.open() == 0).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let dials = edge.relay_client_dials(HOST);
    let asked_before = engine.subscribed();
    engine.holds_agent(&["a2", "a3"]);
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(edge.relay_client_dials(HOST), dials, "kept dialing a computer that is away");
    assert_eq!(needs(&client), ["agent-request:dev-mac:a2", "integration:dev-mac:w2"], "the last heard stays");

    // Back: followed again, with what changed meanwhile.
    let relay = serve(&edge, HOST, &engine);
    until("the computer's relay", 10, || edge.relay_host_connected(HOST)).await;
    let back = Instant::now();
    host.here();
    until("what changed while it was away", 10, || needs(&client).len() == 3).await;
    assert!(back.elapsed() < Duration::from_secs(5), "followed again {:?} after its beat", back.elapsed());
    assert!(engine.subscribed().0 > asked_before.0 && engine.subscribed().1 > asked_before.1);
    until("both streams", 5, || engine.open() == 2).await;

    // In the background nothing is followed, whatever was asked for.
    client.on_background();
    until("the streams to close in the background", 5, || engine.open() == 0).await;
    let asked_before = engine.subscribed();
    engine.holds_agent(&[]);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(engine.subscribed(), asked_before);
    assert_eq!(needs(&client).len(), 3);
    host.here();
    client.on_foreground();
    until("the catch-up in the foreground", 10, || needs(&client) == ["integration:dev-mac:w2"]).await;
    until("both streams again", 5, || engine.open() == 2).await;

    // Off: the streams end, and later states are no longer heard.
    client.set_requests_live(false);
    until("the streams to close", 5, || engine.open() == 0).await;
    let asked_before = engine.subscribed();
    engine.holds_integration(&["w2", "w3"]);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(engine.subscribed(), asked_before);
    assert_eq!(needs(&client), ["integration:dev-mac:w2"]);

    // The one read still works with nothing followed.
    let listed = engine.listed.load(Ordering::SeqCst);
    wavex_client::runtime::run({
        let client = client.clone();
        async move { client.refresh_requests().await }
    })
    .await
    .unwrap();
    assert_eq!(needs(&client), ["integration:dev-mac:w2", "integration:dev-mac:w3"]);
    assert_eq!(engine.listed.load(Ordering::SeqCst), listed + 2);
    assert_eq!(engine.subscribed(), asked_before);

    drop(relay);
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_computer_that_says_it_holds_requests_is_asked() {
    let edge = MockEdge::start().await;
    // A 2.x computer, one that holds only integration requests, and one
    // whose engine doesn't know the methods its row promises.
    let _old = Computer::start(&edge, "dev-old", &[]).await;
    let _half = Computer::start(&edge, "dev-half", &HOLDS[1..]).await;
    let _odd = Computer::start(&edge, "dev-odd", &HOLDS).await;
    let (old, half, odd) = (Engine::new(), Engine::new(), Engine::new());
    half.holds_agent(&["never-asked"]);
    half.holds_integration(&["w1"]);
    odd.unknown.store(true, Ordering::SeqCst);
    let _relays = [serve(&edge, "dev-old", &old), serve(&edge, "dev-half", &half), serve(&edge, "dev-odd", &odd)];
    let dir = tempfile::tempdir().unwrap();
    let client = phone(&edge, dir.path());
    for device in ["dev-old", "dev-half", "dev-odd"] {
        online(&edge, &client, device).await;
    }

    client.set_requests_live(true);
    until("the one request that is held", 10, || needs(&client) == ["integration:dev-half:w1"]).await;
    until("the odd one to be asked", 10, || odd.subscribed() == (1, 1)).await;
    // Long enough for a retry, were one to come.
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(old.subscribed(), (0, 0));
    assert_eq!(edge.relay_client_dials("dev-old"), 0, "a computer with nothing to say isn't dialed");
    assert_eq!(half.subscribed(), (0, 1));
    assert_eq!(odd.subscribed(), (1, 1), "a method it doesn't know isn't asked for again");
    assert_eq!(needs(&client), ["integration:dev-half:w1"]);

    client.set_requests_live(false);
    until("the stream to close", 5, || half.open() == 0).await;
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_this_build_cannot_read_leaves_the_others_on_the_list() {
    let edge = MockEdge::start().await;
    let _host = Computer::start(&edge, HOST, &HOLDS).await;
    let engine = Engine::new();
    // Beside each request this build reads, one a newer Wavex holds: a kind
    // of change, a state and an action it doesn't know yet.
    let mut later = serde_json::to_value(asked("a2")).unwrap();
    later["change"] = json!({ "kind": "moveToCloud", "machine": "cloud-1" });
    engine.agent.send_replace(json!({ "requests": [asked("a1"), later] }));
    let mut later = serde_json::to_value(write("w2")).unwrap();
    later["status"] = json!("waitingForAdmin");
    engine.integration.send_replace(json!({ "requests": [write("w1"), later] }));
    let server = |id: &str, action: &str| {
        json!({ "id": id, "action": action, "server": "notes", "title": "Remove Notes", "status": "pending", "createdAt": 1 })
    };
    *engine.mcp.lock().unwrap() =
        json!({ "servers": [], "requests": [server("m1", "remove"), server("m2", "renameServer")] });
    let _relay = serve(&edge, HOST, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(&edge, dir.path());
    online(&edge, &client, HOST).await;

    // Followed: what it reads arrives, what it doesn't is left out.
    client.set_requests_live(true);
    let read = ["agent-request:dev-mac:a1", "integration:dev-mac:w1"];
    until("the requests this build reads", 10, || read.iter().all(|id| needs(&client).iter().any(|n| n == id))).await;
    assert!(!needs(&client).iter().any(|id| id.ends_with(":a2") || id.ends_with(":w2") || id.ends_with(":m2")));
    client.set_requests_live(false);
    until("the streams to close", 5, || engine.open() == 0).await;

    // Read once: the same, and the server change it reads.
    wavex_client::runtime::run({
        let client = client.clone();
        async move { client.refresh_requests().await }
    })
    .await
    .unwrap();
    assert_eq!(needs(&client), ["agent-request:dev-mac:a1", "integration:dev-mac:w1", "mcp:dev-mac:m1"]);
    client.shutdown();
}

fn server_request() -> Value {
    json!({ "id":"m1", "action":"add", "name":"Notes", "command":"runner", "args":["hello\nworld", "end"],
            "title":"Notes", "status":"pending", "createdAt":1 })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_revision_is_required_rechecked_and_sent_for_both_kinds() {
    let edge = MockEdge::start().await;
    let _host = Computer::start(&edge, HOST, &["agent-requests-v1", "request-review-v1"]).await;
    let engine = Engine::new();
    let _relay = serve(&edge, HOST, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(&edge, dir.path());
    online(&edge, &client, HOST).await;
    for (kind, id, row) in [("agent","q1",json!(asked("q1"))), ("mcp","m1",server_request())] {
        let set = |reply: Value| {
            if kind == "agent" { engine.agent.send_replace(reply); }
            else { *engine.mcp.lock().unwrap() = reply; }
        };
        let mut reply = json!({"requests":[row],"canApprove":true});
        set(reply.clone());
        assert!(client.review_request(kind, HOST, id).await.is_err(), "missing revision");
        for invalid in [Value::Null, json!(""), json!(42)] {
            reply["revision"] = invalid;
            set(reply.clone());
            assert!(client.review_request(kind, HOST, id).await.is_err());
        }
        reply["revision"] = json!("first");
        set(reply.clone());
        let review = client.review_request(kind, HOST, id).await.unwrap();
        reply["revision"] = json!("second");
        set(reply.clone());
        assert!(client.confirm_request(&review, true).await.is_err());
        assert!(engine.answers.lock().unwrap().is_empty());
        let review = client.review_request(kind, HOST, id).await.unwrap();
        client.confirm_request(&review, true).await.unwrap();
        assert_eq!(std::mem::take(&mut *engine.answers.lock().unwrap()), [
            ("ResolveReviewedRequest".into(), json!({"kind":kind,"id":id,"approve":true,"expectedRevision":"second"}))
        ]);
    }
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_targets_only_the_holder_and_confirms_once_after_a_second_read() {
    // A pre-review holder still takes a non-destructive create on its
    // original method, without any revision field it could silently ignore.
    let edge = MockEdge::start().await;
    let _host = Computer::start(&edge, HOST, &HOLDS).await;
    let engine = Engine::new();
    engine.holds_agent(&["q:1"]);
    let _relay = serve(&edge, HOST, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(&edge, dir.path());
    online(&edge, &client, HOST).await;

    let review = client.review_request("agent", HOST, "q:1").await.unwrap();
    assert_eq!(review.item().id, "agent-request:dev-mac:q:1");
    assert!(engine.answers.lock().unwrap().is_empty());
    assert_eq!(engine.listed.load(Ordering::SeqCst), 1);
    let (a, b) = tokio::join!(client.confirm_request(&review, true), client.confirm_request(&review, true));
    assert_ne!(a.is_ok(), b.is_ok());
    assert_eq!(engine.listed.load(Ordering::SeqCst), 2);
    assert_eq!(*engine.answers.lock().unwrap(), [(methods::RESOLVE_AGENT_REQUEST.to_owned(), json!({"id":"q:1","approve":true}))]);
    *engine.mcp.lock().unwrap() = json!({
        "requests":[{"id":"m1","action":"remove","server":"docs","title":"Docs","status":"pending","createdAt":1}],
        "servers":[{"id":"docs","name":"Docs","transport":"http","url":"https://example.test/mcp"}]
    });
    let remove = client.review_request("mcp", HOST, "m1").await.unwrap();
    assert!(!remove.can_approve());
    assert!(client.confirm_request(&remove, true).await.is_err());
    assert_eq!(engine.answers.lock().unwrap().len(), 1);
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_rejects_an_offline_cached_card_and_a_failed_read() {
    let edge = MockEdge::start().await;
    let host = Computer::start(&edge, HOST, &HOLDS).await;
    let engine = Engine::new();
    engine.holds_agent(&["q1"]);
    let _relay = serve(&edge, HOST, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(&edge, dir.path());
    online(&edge, &client, HOST).await;
    client.refresh_requests().await.unwrap();
    let review = client.review_request("agent", HOST, "q1").await.unwrap();
    engine.fail_list.store(true, Ordering::SeqCst);
    assert!(client.review_request("agent", HOST, "q1").await.is_err());
    assert!(client.confirm_request(&review, true).await.is_err());
    engine.fail_list.store(false, Ordering::SeqCst);
    assert!(client.confirm_request(&review, true).await.is_err());
    host.away();
    until("offline", 10, || client.workspace().device(HOST).is_some_and(|d| !d.online)).await;
    assert_eq!(needs(&client), ["agent-request:dev-mac:q1"]);
    assert!(client.review_request("agent", HOST, "q1").await.is_err());
    assert!(engine.answers.lock().unwrap().is_empty());
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_rejects_replaced_clients_and_unreadable_or_changed_agent_data() {
    let edge = MockEdge::start().await;
    let _host = Computer::start(&edge, HOST, &HOLDS).await;
    let engine = Engine::new();
    engine.holds_agent(&["q1"]);
    let _relay = serve(&edge, HOST, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(&edge, dir.path());
    online(&edge, &client, HOST).await;
    let review = client.review_request("agent", HOST, "q1").await.unwrap();
    let other_dir = tempfile::tempdir().unwrap();
    let other = phone(&edge, other_dir.path());
    assert!(other.confirm_request(&review, true).await.is_err());
    other.shutdown();

    let review = client.review_request("agent", HOST, "q1").await.unwrap();
    let mut row = engine.agent.borrow().clone()["requests"][0].clone();
    row["change"]["patch"]["instructions"] = json!("one\n\u{202e}two");
    engine.agent.send_replace(json!({"requests":[row]}));
    assert!(client.confirm_request(&review, true).await.is_err());
    let fresh = client.review_request("agent", HOST, "q1").await.unwrap();
    assert!(fresh.item().request.as_ref().unwrap().lines.iter().any(|l| l.value.contains(r"one\u{a}\u{202e}two")));
    engine.holds_agent(&[]);
    assert!(client.confirm_request(&fresh, false).await.is_err());

    for rows in [json!([row,row]), json!([{"id":"q1","status":"pending","change":{"kind":"future"}}])] {
        engine.agent.send_replace(json!({"requests":rows}));
        assert!(client.review_request("agent", HOST, "q1").await.is_err());
    }
    for status in [json!("approved"), json!(null)] {
        row["status"] = status;
        engine.agent.send_replace(json!({"requests":[row]}));
        assert!(client.review_request("agent", HOST, "q1").await.is_err());
    }
    assert!(engine.answers.lock().unwrap().is_empty());
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_mcp_decline_uses_the_exact_command_and_rechecks_it() {
    let edge = MockEdge::start().await;
    let _host = Computer::start(&edge, HOST, &HOLDS).await;
    let engine = Engine::new();
    let mut row = server_request();
    *engine.mcp.lock().unwrap() = json!({"requests":[row]});
    let _relay = serve(&edge, HOST, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(&edge, dir.path());
    online(&edge, &client, HOST).await;
    for (kind, device, id) in [("future", HOST, "m1"), ("agent", HOST, "m1"), ("mcp", "dev-other", "m1"), ("mcp", HOST, "m2")] {
        assert!(client.review_request(kind, device, id).await.is_err());
    }
    let review = client.review_request("mcp", HOST, "m1").await.unwrap();
    let detail = review.item().request.as_ref().unwrap().mcp_detail.as_ref().unwrap();
    assert_eq!(detail.command_line.as_deref(), Some(r#"runner "hello\u{a}world" end"#));
    row["args"][1] = json!("changed");
    *engine.mcp.lock().unwrap() = json!({"requests":[row]});
    assert!(client.confirm_request(&review, true).await.is_err());
    let fresh = client.review_request("mcp", HOST, "m1").await.unwrap();
    client.confirm_request(&fresh, false).await.unwrap();
    assert_eq!(*engine.answers.lock().unwrap(), [(methods::RESOLVE_MCP_REQUEST.to_owned(), json!({"id":"m1","approve":false}))]);
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_rechecks_the_existing_server_behind_an_enable_request() {
    let edge = MockEdge::start().await;
    let _host = Computer::start(&edge, HOST, &HOLDS).await;
    let engine = Engine::new();
    *engine.mcp.lock().unwrap() = json!({
        "requests":[{"id":"m1","action":"setEnabled","server":"notes","enabled":true,"title":"Notes","status":"pending","createdAt":1}],
        "servers":[{"id":"s1","name":"Notes","agentName":"notes","transport":"stdio","authKind":"none","command":"runner","args":["a"]}]
    });
    let _relay = serve(&edge, HOST, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(&edge, dir.path());
    online(&edge, &client, HOST).await;
    let review = client.review_request("mcp", HOST, "m1").await.unwrap();
    let detail = review.item().request.as_ref().unwrap().mcp_detail.as_ref().unwrap();
    assert_eq!(detail.command_line.as_deref(), Some("runner a"));
    engine.mcp.lock().unwrap()["servers"][0]["args"] = json!(["b"]);
    assert!(client.confirm_request(&review, true).await.is_err());
    assert!(engine.answers.lock().unwrap().is_empty());
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_shows_permission_ids_and_rechecks_resolved_preset_auth() {
    let edge = MockEdge::start().await;
    let _host = Computer::start(&edge, HOST, &HOLDS).await;
    let engine = Engine::new();
    let mut ask = asked("q1");
    ask.change = AgentChange::AllowMcpServer { agent_id: "ledger".into(), server_id: "notes".into() };
    engine.agent.send_replace(json!({"requests":[ask]}));
    *engine.mcp.lock().unwrap() = json!({
        "requests":[{"id":"m1","action":"add","preset":"calendar","title":"Calendar","status":"pending","createdAt":1}],
        "presets":[{"id":"calendar","name":"Calendar","url":"https://example.test/mcp","authKind":"oauth","transport":"http"}],
        "servers":[{"id":"notes","name":"Notes","scopes":["read\nwrite"],"transport":"http","authKind":"none","url":"https://example.test/notes"}]
    });
    let _relay = serve(&edge, HOST, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(&edge, dir.path());
    online(&edge, &client, HOST).await;
    let grant = client.review_request("agent", HOST, "q1").await.unwrap();
    let request = grant.item().request.as_ref().unwrap();
    for value in ["ledger", "notes", r"read\u{a}write"] {
        assert!(request.lines.iter().any(|l| l.value == value));
    }
    let review = client.review_request("mcp", HOST, "m1").await.unwrap();
    let detail = review.item().request.as_ref().unwrap().mcp_detail.as_ref().unwrap();
    assert_eq!(detail.url.as_deref(), Some("https://example.test/mcp"));
    assert_eq!(detail.auth_kind.as_deref(), Some("OAuth"));
    engine.mcp.lock().unwrap()["presets"][0]["authKind"] = json!("none");
    assert!(client.confirm_request(&review, true).await.is_err());
    engine.mcp.lock().unwrap()["servers"][0]["scopes"] = json!(["all"]);
    assert!(client.confirm_request(&grant, false).await.is_err());
    assert!(engine.answers.lock().unwrap().is_empty());
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_redacted_server_blocks_only_the_unsafe_approval() {
    let edge = MockEdge::start().await;
    let _host = Computer::start(&edge, HOST, &HOLDS).await;
    let engine = Engine::new();
    let _relay = serve(&edge, HOST, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(&edge, dir.path());
    online(&edge, &client, HOST).await;
    for server in [
        json!({"id":"s1","name":"Notes","transport":"stdio","authKind":"none","command":"runner","args":[]}),
        json!({"id":"s1","name":"Notes","transport":"http","authKind":"oauth","url":"https://example.test"}),
    ] {
        *engine.mcp.lock().unwrap() = json!({
            "requests":[{"id":"m1","action":"setEnabled","server":"s1","enabled":true,"title":"Notes","status":"pending","createdAt":1}],
            "servers":[server]
        });
        let read = || client.review_request("mcp", HOST, "m1");
        let review = read().await.unwrap();
        assert!(!review.can_approve());
        assert!(client.confirm_request(&review, true).await.is_err());
        let review = read().await.unwrap();
        client.confirm_request(&review, false).await.unwrap();
        engine.mcp.lock().unwrap()["requests"][0]["enabled"] = json!(false);
        let review = read().await.unwrap();
        assert!(review.can_approve());
        client.confirm_request(&review, true).await.unwrap();
    }
    assert_eq!(engine.answers.lock().unwrap().len(), 4);
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_missing_agent_allows_only_decline_even_with_complete_server_data() {
    let edge = MockEdge::start().await;
    let _host = Computer::start(&edge, HOST, &HOLDS).await;
    let engine = Engine::new();
    *engine.mcp.lock().unwrap() = json!({
        "servers":[{"id":"s1","name":"Notes","transport":"http","authKind":"none","url":"https://example.test/mcp"}]
    });
    let _relay = serve(&edge, HOST, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(&edge, dir.path());
    online(&edge, &client, HOST).await;
    for change in [
        AgentChange::Delete { agent_id: "missing".into() },
        AgentChange::AllowIntegration { agent_id: "missing".into(), integration: "mail".into() },
        AgentChange::AllowMcpServer { agent_id: "missing".into(), server_id: "s1".into() },
        AgentChange::AllowMcpServer { agent_id: "missing".into(), server_id: "gone".into() },
    ] {
        let row = AgentRequest { change, ..asked("q1") };
        engine.agent.send_replace(json!({"requests":[row]}));
        let review = client.review_request("agent", HOST, "q1").await.unwrap();
        assert!(client.confirm_request(&review, true).await.is_err());
        let review = client.review_request("agent", HOST, "q1").await.unwrap();
        assert!(!review.can_approve());
        client.confirm_request(&review, false).await.unwrap();
    }
    let answers = engine.answers.lock().unwrap();
    assert_eq!(answers.len(), 4);
    assert!(answers.iter().all(|(_, params)| params["approve"] == false));
    drop(answers);
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_revision_cannot_substitute_a_different_holder_target_for_the_local_one() {
    use sha2::{Digest, Sha256};
    let edge = MockEdge::start().await;
    let host = Computer::start(&edge, HOST, &["agent-requests-v1", "request-review-v1"]).await;
    let engine = Engine::new();
    let mut row = asked("q1");
    row.change = AgentChange::Delete { agent_id: "reader".into() };
    let mut agent = {
        let mut doc = host._doc.lock().unwrap();
        doc.save_agent(wavex_proto::patched_agent(None, "reader", &json!({"name":"Reader"}), HOST, Utc::now()).unwrap()).unwrap();
        doc.agent("reader").unwrap()
    };
    host.registry.nudge();
    let _relay = serve(&edge, HOST, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(&edge, dir.path());
    online(&edge, &client, HOST).await;
    until("the agent", 10, || client.workspace().agents.agent("reader").is_some()).await;
    let set = |a: &wavex_proto::Agent| {
        let context = wavex_proto::agent_requests::review_context(Some(a), None, |_| None, |_| None);
        let digest = format!("{:x}", Sha256::digest(context.to_string().as_bytes()));
        engine.agent.send_replace(json!({"requests":[row],"revision":"same","contextHash":digest,"canApprove":true}));
    };
    set(&agent);
    let review = client.review_request("agent", HOST, "q1").await.unwrap();
    assert!(review.can_approve());
    agent.instructions = "Different at holder".into();
    set(&agent);
    assert!(client.confirm_request(&review, true).await.is_err());
    let mismatch = client.review_request("agent", HOST, "q1").await.unwrap();
    assert!(!mismatch.can_approve());
    assert!(client.confirm_request(&mismatch, true).await.is_err());
    assert!(engine.answers.lock().unwrap().is_empty());
    let decline = client.review_request("agent", HOST, "q1").await.unwrap();
    client.confirm_request(&decline, false).await.unwrap();
    assert_eq!(engine.answers.lock().unwrap()[0].1["expectedRevision"], "same");
    client.shutdown();
}
