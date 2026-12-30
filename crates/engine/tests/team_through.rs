//! A team's member and the team's own device, two engines at one edge: the
//! member's chat with one of the team's agents from its start to its end,
//! by the calls a person's window makes, with nothing handed from one
//! engine to the other but what the edge carries.
//!
//! The edge is `support/team_edge.rs`: the team's registry with the edge's
//! rules for members and for the team's machines, the chat rooms under both
//! ways in, and the wake a room sends the machine a chat runs on.

#[path = "support/team_edge.rs"]
mod team_edge;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use team_edge::{TeamEdge, TeamRoutes};
use wavex_engine::{Auth, AuthConfig, EdgeConfig, EngineCore, EngineProfile, EngineRpc, HarnessRegistry};
use wavex_harness::{Harness, HarnessError, RunControls};
use wavex_proto::{
    AccessMode, AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel, SteeringMode,
    TeamAccess, TeamChatReadOnly, TeamRole, TeamState, UserInputQuestion,
};
use wavex_rpc::{Caller, HostRelay, RpcError, RpcReply, RpcService, methods, with_caller};

const ORG: &str = "org-1";
/// Held alone by a test that counts how often a member knocks, and shared
/// by every other: a socket made anywhere in the process wakes every
/// backoff in it (`wavex_sync::wake::notify_online`), so another test's
/// sockets would count as the member's knocks.
static KNOCKS_COUNTED: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());
const ALICE: &str = "user-alice";
const BOB: &str = "user-bob";
const BOX: &str = "tdev-1";
const RESEARCH: &str = "research";

fn team_owner() -> String {
    format!("team-{ORG}")
}

async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let waited = tokio::time::timeout(Duration::from_secs(45), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await;
    assert!(waited.is_ok(), "timed out waiting for {what}");
}

/// What a run on the team's device was started with.
#[derive(Clone, Debug)]
struct Seen {
    prompt: String,
    cwd: String,
    harness: Option<HarnessId>,
    model: Option<String>,
    sandbox: SandboxLevel,
    access: AccessMode,
    auto_approve: bool,
    instructions: String,
}

/// The team's agent, scripted: it answers what it is asked, waits where it
/// is told to until it is stopped, and asks back where it is told to.
#[derive(Default)]
struct Script {
    seen: Mutex<Vec<Seen>>,
    stopped: AtomicUsize,
}

struct TeamHarness(Arc<Script>);

#[async_trait]
impl Harness for TeamHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Codex
    }
    fn display_name(&self) -> &str {
        "Scripted"
    }
    fn supports_steering(&self) -> bool {
        false
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::TurnBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[]
    }
    // Short of full access, or a team's device runs no member's chat on it.
    fn access_modes(&self) -> &[AccessMode] {
        &AccessMode::ALL
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let turn = {
            let mut seen = self.0.seen.lock().unwrap();
            seen.push(Seen {
                prompt: request.prompt.clone(),
                cwd: request.cwd.clone(),
                harness: request.harness,
                model: request.model.clone(),
                sandbox: request.sandbox,
                access: request.access,
                auto_approve: request.auto_approve,
                instructions: request.system_instructions.clone().unwrap_or_default(),
            });
            seen.len()
        };
        // The team's account with the agent's provider lapsed: the run
        // doesn't start.
        if request.prompt.contains("signed out") {
            return Err(HarnessError::NotSignedIn("The team's provider account is signed out on this device".into()));
        }
        let script = self.0.clone();
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<AgentEvent, HarnessError>>(16);
        tokio::spawn(async move {
            let session = format!("hs-{turn}");
            let done = |status| AgentEvent::Done { status, result: None, error: None, session_id: Some(session.clone()) };
            let _ = tx
                .send(Ok(AgentEvent::SessionStarted {
                    harness: HarnessId::Codex,
                    model: request.model.clone().unwrap_or_default(),
                    tools: vec![],
                    cwd: request.cwd.clone(),
                    session_id: session.clone(),
                    assistant_message_id: format!("a-{turn}"),
                }))
                .await;
            // Taken up again after a restart, the turn is done at once.
            if request.prompt.trim_start().starts_with("wait for me") {
                let _ = tx.send(Ok(AgentEvent::TextDelta { text: "working on it".into() })).await;
                controls.interrupt.cancelled().await;
                script.stopped.fetch_add(1, Ordering::Relaxed);
                let _ = tx.send(Ok(done(DoneStatus::Interrupted))).await;
                return;
            }
            if request.prompt.contains("ask me") {
                let answers = (controls.request_input)(vec![UserInputQuestion {
                    note: None,
                    id: "q1".into(),
                    header: "Pick".into(),
                    question: "Which quarter?".into(),
                    options: vec!["third".into(), "fourth".into()],
                    prefill: None,
                    multiline: false,
                    multi_select: false,
                    ..Default::default()
                }])
                .await
                .unwrap_or_default();
                let picked = answers.first().and_then(|answer| answer.labels.first().cloned()).unwrap_or_else(|| "nothing".into());
                let _ = tx.send(Ok(AgentEvent::TextDelta { text: format!("you picked {picked}") })).await;
                let _ = tx.send(Ok(done(DoneStatus::Completed))).await;
                return;
            }
            let _ = tx.send(Ok(AgentEvent::TextDelta { text: format!("answer to: {}", request.prompt) })).await;
            let _ = tx.send(Ok(done(DoneStatus::Completed))).await;
        });
        Ok(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|event| (event, rx)) }).boxed())
    }
}

/// What a team admin set up: an agent at home on the team's device, and who
/// may use it.
fn seed(edge: &TeamEdge) {
    edge.team.host_set(
        "admin",
        "agents",
        RESEARCH,
        json!({
            "id": RESEARCH, "name": "Research", "homeDeviceId": BOX, "instructions": "Keep to the brief.",
            "allowedIntegrations": ["outlook"], "createdAt": 1_000,
            "config": { "harness": "codex", "model": "team-model", "sandbox": "danger-full-access", "access": "full-access" },
        }),
    );
    edge.team.name_member(ALICE, "Alice Example");
    edge.team.name_member(BOB, "Bob Example");
    edge.team.grant(RESEARCH, ALICE, Some("use"));
    edge.team.grant(RESEARCH, BOB, Some("use"));
}

/// One of the team's own computers: enrolled as `BOX`, signed in as the
/// team, with its way in for a wake (the host relay every engine starts).
struct TeamBox {
    core: EngineCore,
    rpc: Arc<EngineRpc>,
    script: Arc<Script>,
    _relay: HostRelay,
}

impl TeamBox {
    fn start(dir: &Path, edge: &TeamEdge) -> Self {
        Self::start_as(dir, edge, BOX)
    }

    /// Another of the team's computers, enrolled as `device`.
    fn start_as(dir: &Path, edge: &TeamEdge, device: &str) -> Self {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("device-id"), device).unwrap();
        let script = Arc::new(Script::default());
        let harnesses = HarnessRegistry::new();
        harnesses.register(Arc::new(TeamHarness(script.clone())));
        // The key a team's machine holds is that one device's.
        let token = format!("{}@{ORG}~{device}", team_owner());
        let core = EngineCore::assemble_with_profile(
            EngineProfile::synced(dir, ORG, &team_owner()),
            Arc::new(harnesses),
            HarnessId::Codex,
            Some(EdgeConfig::with_static_token(edge.url(), token.clone())),
        )
        .expect("the team's device assembles");
        assert!(core.team.is_none(), "a team's device is no member of its team");
        let mut auth = AuthConfig::new(edge.url(), dir.join("auth"));
        auth.dev_user_id = token;
        core.set_auth(Auth::new(auth));
        let relay = core.start_host_relay(&edge.url());
        let rpc = core.rpc_service();
        Self { core, rpc, script, _relay: relay }
    }

    fn seen(&self) -> Vec<Seen> {
        self.script.seen.lock().unwrap().clone()
    }

    async fn stop(self) {
        self.core.shutdown().await;
    }
}

/// A person's own computer, signed in to the organization.
fn member(dir: &Path, edge: &TeamEdge, user: &str, device: &str) -> EngineCore {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("device-id"), device).unwrap();
    EngineCore::assemble_with_profile(
        EngineProfile::synced(dir, ORG, user),
        Arc::new(HarnessRegistry::new()),
        HarnessId::Mock,
        Some(EdgeConfig::with_static_token(edge.url(), format!("{user}@{ORG}"))),
    )
    .expect("the member's engine assembles")
}

async fn value(rpc: &dyn RpcService, method: &str, params: Value) -> Value {
    match rpc.handle(method, params.clone()).await {
        Ok(RpcReply::Value(value)) => value,
        Ok(RpcReply::Stream(mut stream)) => stream.next().await.expect("a first snapshot"),
        Err(error) => panic!("{method} {params}: {error:?}"),
    }
}

async fn refusal(rpc: &dyn RpcService, method: &str, params: Value) -> String {
    match rpc.handle(method, params.clone()).await {
        Err(RpcError::Failed(words)) => words,
        Err(other) => panic!("{method} {params}: expected a refusal in words, got {other:?}"),
        Ok(_) => panic!("{method} {params}: expected a refusal, and it passed"),
    }
}

fn team(core: &EngineCore) -> TeamState {
    core.team.as_ref().expect("this engine keeps a team").state()
}

/// Everything the chat's messages said so far, read the way a window reads
/// any chat.
#[derive(Clone, Default)]
struct Read(Arc<Mutex<Vec<Value>>>);

impl Read {
    fn follow(rpc: Arc<EngineRpc>, chat: &str) -> Self {
        let read = Self::default();
        let (into, chat) = (read.clone(), chat.to_owned());
        tokio::spawn(async move {
            let Ok(RpcReply::Stream(mut messages)) = rpc.handle(methods::WATCH_DOC_MESSAGES, json!({ "chatId": chat })).await
            else {
                panic!("the chat's messages are a stream");
            };
            while let Some(snapshot) = messages.next().await {
                into.0.lock().unwrap().push(snapshot);
            }
        });
        read
    }

    fn says(&self, words: &str) -> bool {
        self.0.lock().unwrap().iter().any(|snapshot| snapshot.to_string().contains(words))
    }

    /// The id of what the agent last asked and nobody answered yet.
    fn asked(&self) -> Option<String> {
        fn find(value: &Value) -> Option<String> {
            match value {
                Value::Object(fields) => {
                    if let (Some(id), Some(false)) = (
                        fields.get("requestId").and_then(Value::as_str),
                        fields.get("resolved").and_then(Value::as_bool),
                    ) {
                        return Some(id.to_owned());
                    }
                    fields.values().find_map(find)
                }
                Value::Array(items) => items.iter().find_map(find),
                _ => None,
            }
        }
        self.0.lock().unwrap().last().and_then(find)
    }
}

fn member_folder(member: &str) -> String {
    let digest = Sha256::digest(member.as_bytes());
    let hex: String = digest.iter().take(16).map(|byte| format!("{byte:02x}")).collect();
    format!("m-{hex}")
}

/// Whether `cwd` is the member's folder with the agent: `agents/{agent}/members/m-…`.
fn in_member_folder(cwd: &str, agent: &str, member: &str) -> bool {
    let path = PathBuf::from(cwd);
    let mut tail: Vec<String> = path.components().rev().take(4).map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
    tail.reverse();
    tail == ["agents", agent, "members", member_folder(member).as_str()] && path.is_dir()
}

/// What the team's device answers the agent running in `chat`.
async fn agent_asks(rpc: &EngineRpc, chat: &str, method: &str, mut params: Value) -> Result<Value, String> {
    params["chatId"] = json!(chat);
    match with_caller(Caller::Agent { chat: Some(chat.to_owned()) }, rpc.handle(method, params)).await {
        Ok(RpcReply::Value(value)) => Ok(value),
        Ok(RpcReply::Stream(mut stream)) => Ok(stream.next().await.unwrap_or_default()),
        Err(RpcError::Failed(words)) => Err(words),
        Err(other) => Err(format!("{other:?}")),
    }
}

async fn say(rpc: &dyn RpcService, chat: &str, text: &str) {
    let sent = value(rpc, methods::QUEUE_MESSAGE, json!({ "chatId": chat, "text": text })).await;
    assert!(sent["id"].is_string(), "{sent}");
}

/// What the team's members wrote into the chat's room: how many rows were
/// marked as a message a person typed, and how many there are in all.
fn written(edge: &TeamEdge, chat: &str) -> (usize, usize) {
    let rows = edge.member_rows(chat);
    (rows.iter().filter(|row| row.message).count(), rows.len())
}

/// The batches the team's members wrote into the chat's room, and whether
/// each was marked as a message.
fn batches(edge: &TeamEdge, chat: &str) -> Vec<(String, bool)> {
    edge.member_rows(chat).into_iter().map(|row| (row.batch_id, row.message)).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn a_member_and_the_teams_device_meet_in_a_chat_from_its_start_to_its_end() {
    let _shared = KNOCKS_COUNTED.read().await;
    let edge = TeamEdge::start(ORG).await;
    seed(&edge);
    let dirs = tempfile::tempdir().unwrap();
    let box_dir = dirs.path().join("box");
    let mut the_box = TeamBox::start(&box_dir, &edge);
    let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
    let alice_rpc = alice.rpc_service();
    let rpc: &dyn RpcService = &*alice_rpc;

    // The team's device says it is there, in the row only it writes, and
    // listens for a wake.
    until("the team's device in the team's registry", || edge.team.row("devices", BOX).is_some()).await;
    until("the team's device listening for a wake", || edge.host_connected(BOX)).await;
    until("the team's agent at the member", || team(&alice).agents.len() == 1).await;
    assert!(team(&alice).agents[0].can_chat);

    // --- The member starts a chat and writes; the team's device answers.
    let started = value(rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH, "title": "Kickoff" })).await;
    let chat = started["chatId"].as_str().expect("the new chat's id").to_owned();
    let row = edge.team.row("chats", &chat).expect("the team took the chat");
    assert_eq!(row.fields.get("memberId"), Some(&json!(ALICE)));
    assert_eq!(row.fields.get("memberName"), Some(&json!("Alice Example")));
    assert_eq!(row.fields.get("deviceId"), Some(&json!(BOX)));
    assert_eq!(row.fields.get("roomGen"), Some(&json!(2)), "the room says which room a member's chat is kept in");
    for sent in edge.team.sent_by(ALICE) {
        let set = sent.set.unwrap_or_default();
        for never in ["roomGen", "memberName", "cwd", "config", "parentChatId"] {
            assert!(!set.contains_key(never), "a member's engine sent the chat's {never}");
        }
    }
    until("the chat in the member's view", || team(&alice).chat(&chat).is_some()).await;
    let read = Read::follow(alice_rpc.clone(), &chat);

    // Opening the chat and following it writes nothing into its room, and
    // the agent's way to the member's accounts stays shut: first they said
    // yes to none of them, then they asked nothing yet.
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(written(&edge, &chat), (0, 0), "opening the chat wrote into its room");
    assert_eq!(edge.turn(BOX, &chat), Err("no_consent".to_owned()));
    // The agent asking for an app's tools is told to ask the member for a
    // yes at all (`consent: "none"`).
    let unasked = agent_asks(&the_box.rpc, &chat, methods::INTEGRATION_TOOLS, json!({ "app": "outlook" })).await;
    assert!(unasked.as_ref().is_err_and(|words| words.contains("Ask them to allow this agent in Wavex")), "{unasked:?}");
    // A yes is for the apps it names: one the agent may not read is no yes.
    value(rpc, methods::SET_TEAM_CONSENT, json!({ "agentId": RESEARCH, "consent": true, "apps": ["calendar"] })).await;
    assert_eq!(edge.team.consented_apps(ALICE, RESEARCH), Some(vec![]));
    assert_eq!(edge.turn(BOX, &chat), Err("no_recent_message".to_owned()), "opening the chat opened the member's accounts");

    let sent = value(rpc, methods::QUEUE_MESSAGE, json!({
        "chatId": chat, "text": "What changed in Q3?", "targetDeviceId": BOX,
        "config": { "harness": "claude-code", "model": "mine", "sandbox": "danger-full-access", "access": "full-access" },
    }))
    .await;
    assert!(sent["id"].is_string(), "{sent}");
    until("the team's device in the chat's room", || edge.joined(&chat).iter().any(|device| device == BOX)).await;
    assert_eq!(edge.room_owner(&chat), Some(team_owner()), "a member's chat is kept in a room of the team's");
    assert!(edge.wakes(BOX).contains(&chat), "the room woke the machine the chat runs on");
    until("the agent's first run", || the_box.seen().len() == 1).await;
    let first = the_box.seen()[0].clone();
    assert!(first.prompt.contains("What changed in Q3?"), "{first:?}");
    // The agent's own harness and model, never what the member named.
    assert_eq!((first.harness, first.model.as_deref()), (Some(HarnessId::Codex), Some("team-model")), "{first:?}");
    // No wider than a member's chat ever runs, whatever the agent is set to.
    assert_eq!((first.sandbox, first.access, first.auto_approve), (SandboxLevel::WorkspaceWrite, AccessMode::Auto, false), "{first:?}");
    assert!(in_member_folder(&first.cwd, RESEARCH, ALICE), "{first:?}");
    assert!(first.cwd.starts_with(&*box_dir.to_string_lossy()), "{first:?}");
    assert!(first.instructions.contains("Keep to the brief."), "the agent's own instructions reach its run");
    until("the answer at the member", || read.says("answer to: What changed in Q3?")).await;
    // What the member typed is what they wrote into the room, marked as a
    // message, and that opens the agent's way to their accounts: to the
    // app the agent may read, waiting for their yes until they say it.
    assert_eq!(written(&edge, &chat), (1, 1), "{:?}", batches(&edge, &chat));
    let outlook = vec!["outlook".to_owned()];
    assert_eq!(edge.turn(BOX, &chat), Ok((outlook.clone(), outlook.clone())));
    // Their yes stands, only not for this app (`consent: "app"`): the agent
    // is told to ask for that app by name.
    let waits = agent_asks(&the_box.rpc, &chat, methods::INTEGRATION_TOOLS, json!({ "app": "outlook" })).await;
    assert!(waits.as_ref().is_err_and(|words| words.contains("Ask them to allow outlook for this agent")), "{waits:?}");
    value(rpc, methods::SET_TEAM_CONSENT, json!({ "agentId": RESEARCH, "consent": true, "apps": ["outlook"] })).await;
    assert_eq!(edge.turn(BOX, &chat), Ok((outlook.clone(), vec![])));
    let tools = agent_asks(&the_box.rpc, &chat, methods::INTEGRATION_TOOLS, json!({ "app": "outlook" })).await;
    assert_eq!(tools.map(|tools| tools["tools"][0]["name"].clone()), Ok(json!("SEARCH")));
    until("the chat's session at the member", || team(&alice).sessions.iter().any(|session| session.chat_id == chat)).await;
    assert!(team(&alice).sessions.iter().all(|session| session.device_id == BOX));
    // The team's device beats in the team's room, and the room passes that
    // on to who may see an agent it runs.
    until("the team's device reachable, as the member sees it", || team(&alice).live_devices == [BOX]).await;
    assert!(!alice.doc_host.hosts(&chat), "a team's chat is never hosted by a member's engine");

    // --- A second message in the same chat.
    say(rpc, &chat, "And in Q4?").await;
    until("the second answer", || read.says("answer to: And in Q4?")).await;
    assert_eq!(the_box.seen().len(), 2);
    assert_eq!(the_box.seen()[1].cwd, first.cwd, "the same member, the same folder");

    // --- A running turn is stopped by the member.
    say(rpc, &chat, "wait for me").await;
    until("the turn at work", || read.says("working on it")).await;
    until("the session at work, as the member sees it", || {
        team(&alice).sessions.iter().any(|session| session.chat_id == chat && serde_json::to_value(session).unwrap()["status"] == "working")
    })
    .await;
    let before = written(&edge, &chat);
    assert_eq!(before.0, 3, "each message the member typed is marked: {:?}", batches(&edge, &chat));
    let stopped = value(rpc, methods::QUEUE_COMMAND, json!({ "chatId": chat, "command": { "kind": "interrupt" } })).await;
    assert!(stopped["commandId"].is_string(), "{stopped}");
    until("the turn stopped on the team's device", || the_box.script.stopped.load(Ordering::Relaxed) == 1).await;
    // A stop is written, and is no message.
    let after = written(&edge, &chat);
    assert!(after.1 > before.1 && after.0 == before.0, "{before:?} {after:?}: {:?}", batches(&edge, &chat));
    until("the stopped session, as the member sees it", || {
        team(&alice).sessions.iter().any(|session| session.chat_id == chat && serde_json::to_value(session).unwrap()["status"] != "working")
    })
    .await;

    // --- The agent asks, and the member answers.
    say(rpc, &chat, "ask me").await;
    until("the agent's question at the member", || read.asked().is_some()).await;
    let request = read.asked().unwrap();
    let before = written(&edge, &chat);
    value(rpc, methods::QUEUE_COMMAND, json!({ "chatId": chat, "command": {
        "kind": "respondInput", "requestId": request, "answers": [{ "questionId": "q1", "labels": ["fourth"] }],
    } }))
    .await;
    until("the answer taken", || read.says("you picked fourth")).await;
    // An answer to the agent's question is no message either.
    let after = written(&edge, &chat);
    assert!(after.1 > before.1 && after.0 == before.0, "{before:?} {after:?}: {:?}", batches(&edge, &chat));

    // --- The agent starts a chat from the member's, and one from that:
    // asked the way its own tools ask, as the agent running in that chat.
    let as_agent = |chat: &str| Caller::Agent { chat: Some(chat.to_owned()) };
    let kid = "kid-chat-1";
    let grandkid = "kid-chat-2";
    let box_rpc = the_box.rpc.clone();
    // Ask for more access than a member's chat may have.
    let wide = json!({ "harness": "codex", "model": "team-model", "sandbox": "danger-full-access", "access": "full-access" });
    with_caller(
        as_agent(&chat),
        box_rpc.handle(methods::MUTATE, json!({ "op": "createChat", "chatId": kid, "parentChatId": chat, "cwd": "/etc", "spaceId": "elsewhere", "config": wide })),
    )
    .await
    .expect("the agent starts a chat from the member's");
    with_caller(as_agent(&chat), box_rpc.handle(methods::QUEUE_MESSAGE, json!({ "chatId": kid, "text": "look this up" })))
        .await
        .expect("the agent writes to the chat it started");
    with_caller(
        as_agent(kid),
        box_rpc.handle(methods::MUTATE, json!({ "op": "createChat", "chatId": grandkid, "parentChatId": kid, "config": wide })),
    )
    .await
    .expect("the started chat starts one of its own");
    until("the started chats in the team's registry", || edge.team.row("chats", grandkid).is_some()).await;
    for (started, parent) in [(kid, chat.as_str()), (grandkid, kid)] {
        let row = edge.team.row("chats", started).unwrap();
        assert_eq!(row.fields.get("parentChatId"), Some(&json!(parent)), "{started}");
        assert_eq!(row.fields.get("deviceId"), Some(&json!(BOX)), "{started}");
        // Whose it is, the room says: as the chat it was started from.
        assert_eq!(row.fields.get("memberId"), Some(&json!(ALICE)), "{started}");
        assert_eq!(row.fields.get("memberName"), Some(&json!("Alice Example")), "{started}");
        assert!(row.fields.get("cwd") != Some(&json!("/etc")) && row.fields.get("spaceId").is_none_or(Value::is_null), "{started}");
    }
    until("the started chats at the member", || team(&alice).chat(grandkid).is_some()).await;
    for started in [kid, grandkid] {
        let shown = team(&alice).chat(started).cloned().unwrap();
        assert!(shown.read_only, "{started} is the agent's to write in");
        assert_eq!(shown.thread_id, chat, "{started} is shown in the member's thread");
        assert_eq!(shown.member_name.as_deref(), Some("Alice Example"));
        assert!(team(&alice).agents[0].chats.iter().any(|listed| listed.chat.id == started), "{started} is listed with the agent");
    }
    // It runs in the same member's folder, and the member reads it.
    until("the started chat's run", || the_box.seen().iter().any(|seen| seen.prompt.contains("look this up"))).await;
    let delegated = the_box.seen().into_iter().find(|seen| seen.prompt.contains("look this up")).unwrap();
    assert_eq!(delegated.cwd, first.cwd);
    assert_eq!(delegated.model.as_deref(), Some("team-model"));
    assert_eq!((delegated.sandbox, delegated.access, delegated.auto_approve), (SandboxLevel::WorkspaceWrite, AccessMode::Auto, false), "{delegated:?}");
    let kid_read = Read::follow(alice_rpc.clone(), kid);
    // The agent's words to the chat it started say where they come from.
    until("the started chat read by the member", || kid_read.says("answer to: [Message from Wavex chat Kickoff") && kid_read.says("look this up")).await;
    let closed = refusal(rpc, methods::QUEUE_MESSAGE, json!({ "chatId": kid, "text": "me too" })).await;
    assert!(closed.contains("agent"), "{closed}");
    let closed = refusal(rpc, methods::QUEUE_COMMAND, json!({ "chatId": kid, "command": { "kind": "interrupt" } })).await;
    assert!(closed.contains("agent"), "{closed}");
    // Read and followed, the started chats got nothing of the member's.
    tokio::time::sleep(Duration::from_millis(500)).await;
    for started in [kid, grandkid] {
        assert_eq!(written(&edge, started), (0, 0), "the member wrote into {started}: {:?}", batches(&edge, started));
    }

    // What the team's device sent the registry: a chat before the one
    // started from it, never a word on whose a chat is, and never another
    // parent. Nothing of it was refused.
    let writes = edge.team.sent_by_machine(BOX);
    let first_write = |id: &str| writes.iter().position(|op| op.kind == "chats" && op.id == id);
    assert!(first_write(kid).expect("the started chat was sent") < first_write(grandkid).expect("and the one from it"));
    for op in writes.iter().filter(|op| op.kind == "chats") {
        let set = op.set.clone().unwrap_or_default();
        assert!(!set.contains_key("memberId") && !set.contains_key("memberName"), "the team's device said whose {} is: {set:?}", op.id);
        let parent = match op.id.as_str() {
            id if id == chat => None,
            id if id == kid => Some(chat.as_str()),
            _ => Some(kid),
        };
        if let Some(said) = set.get("parentChatId") {
            assert_eq!(said.as_str(), parent, "the team's device moved {}", op.id);
        }
    }
    assert_eq!(edge.team.refused_of(BOX), Vec::<String>::new(), "the room refused a write of the team's device");
    assert_eq!(edge.team.refused_of(ALICE), Vec::<String>::new(), "the room refused a write of the member's");

    // --- What the member says of the chat reaches the team's device, and
    // leaves it at work.
    value(rpc, methods::MUTATE, json!({ "op": "renameChat", "chatId": chat, "title": "Q3 and Q4" })).await;
    until("the new name on the team's device", || {
        the_box.core.workspace.chat(&chat).ok().flatten().is_some_and(|row| row.title.as_deref() == Some("Q3 and Q4"))
    })
    .await;
    value(rpc, methods::MUTATE, json!({ "op": "setChatArchived", "chatId": chat, "archived": true })).await;
    until("the chat put away on the team's device", || {
        the_box.core.workspace.chat(&chat).ok().flatten().is_some_and(|row| row.archived)
    })
    .await;
    value(rpc, methods::MUTATE, json!({ "op": "setChatArchived", "chatId": chat, "archived": false })).await;
    value(rpc, methods::MUTATE, json!({ "op": "markChatSeen", "chatId": chat })).await;
    until("how far the member read", || {
        edge.team.row("chats", &chat).is_some_and(|row| row.fields.get("lastSeenAt").is_some_and(Value::is_number))
    })
    .await;
    value(rpc, methods::MUTATE, json!({ "op": "markChatSeen", "chatId": kid })).await;
    say(rpc, &chat, "still there?").await;
    until("an answer after all of that", || read.says("answer to: still there?")).await;
    let kept = edge.team.row("chats", &chat).unwrap();
    assert_eq!(kept.fields.get("memberId"), Some(&json!(ALICE)));
    assert_eq!(kept.fields.get("title"), Some(&json!("Q3 and Q4")));

    // --- A tool's output kept beside the chat is read through the team.
    the_box.core.doc_host.upload_tool_sidecar(
        &chat,
        wavex_doc::SidecarPayload { part_id: "tool-1".into(), output: Some("forty lines of output".into()), diff: None },
    );
    until("the tool's output at the edge", || edge.blob(&team_owner(), &chat, "tool-1").is_some()).await;
    let fetched = value(rpc, methods::FETCH_TOOL_BLOB, json!({ "blobRef": format!("{chat}/tool-1") })).await;
    assert_eq!(fetched, json!({ "text": "forty lines of output" }));
    let missing = refusal(rpc, methods::FETCH_TOOL_BLOB, json!({ "blobRef": format!("{chat}/tool-none") })).await;
    assert!(missing.contains("404"), "{missing}");

    // --- Another member of the same team: none of this is theirs to see,
    // and the same agent keeps another folder for them.
    let bob = member(&dirs.path().join("bob"), &edge, BOB, "desk-bob");
    let bob_rpc_service = bob.rpc_service();
    let bob_rpc: &dyn RpcService = &*bob_rpc_service;
    until("the team's agent at the other member", || team(&bob).agents.len() == 1).await;
    assert!(team(&bob).agents[0].chats.is_empty(), "{:?}", team(&bob).agents[0].chats);
    for theirs in [chat.as_str(), kid, grandkid] {
        assert!(team(&bob).chat(theirs).is_none(), "{theirs} is shown to another member");
        let room = format!("{}/team/{ORG}/chat2/{theirs}/ws?token={BOB}@{ORG}&device=desk-bob", edge.url().replacen("http", "ws", 1));
        assert!(tokio_tungstenite::connect_async(room).await.is_err(), "{theirs}'s room let another member in");
    }
    let not_theirs = refusal(bob_rpc, methods::FETCH_TOOL_BLOB, json!({ "blobRef": format!("{chat}/tool-1") })).await;
    assert!(!not_theirs.contains("forty lines"), "{not_theirs}");
    let bobs = value(bob_rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await["chatId"].as_str().unwrap().to_owned();
    until("the other member's chat in their view", || team(&bob).chat(&bobs).is_some()).await;
    let bob_read = Read::follow(bob_rpc_service.clone(), &bobs);
    say(bob_rpc, &bobs, "What is on my list?").await;
    until("the other member's answer", || bob_read.says("answer to: What is on my list?")).await;
    let for_bob = the_box.seen().into_iter().find(|seen| seen.prompt.contains("What is on my list?")).unwrap();
    assert!(in_member_folder(&for_bob.cwd, RESEARCH, BOB), "{for_bob:?}");
    assert_ne!(for_bob.cwd, first.cwd, "two members, two folders");
    assert!(team(&alice).chat(&bobs).is_none(), "the other member's chat is shown to the first");
    assert!(!read.says("What is on my list?"));

    // --- The team's device restarts in the middle of the thread. What was
    // written meanwhile waits at the edge and is answered once it is back.
    let waiting = edge.rows(&chat).len();
    the_box.stop().await;
    until("the team's device gone", || !edge.host_connected(BOX)).await;
    say(rpc, &chat, "are you back?").await;
    until("the message kept at the edge", || edge.rows(&chat).len() > waiting).await;
    assert!(!read.says("answer to: are you back?"));
    the_box = TeamBox::start(&box_dir, &edge);
    until("the answer after the restart", || read.says("answer to: are you back?")).await;
    let after = the_box.seen().into_iter().find(|seen| seen.prompt.contains("are you back?")).unwrap();
    assert_eq!(after.cwd, first.cwd, "the thread goes on in the member's folder");
    assert_eq!(after.model.as_deref(), Some("team-model"));
    say(rpc, &chat, "and once more").await;
    until("the thread going on", || read.says("answer to: and once more")).await;
    assert_eq!(edge.team.refused_of(BOX), Vec::<String>::new(), "the room refused a write of the restarted device");

    // --- The member deletes the chat: gone from the team's registry and
    // from the team's device, which goes on for everybody else.
    assert_eq!(value(rpc, methods::MUTATE, json!({ "op": "deleteChat", "chatId": chat })).await, json!({ "ok": true }));
    assert!(edge.team.row("chats", &chat).is_some_and(|row| row.deleted));
    until("the chat gone from the member's view", || team(&alice).chat(&chat).is_none()).await;
    until("the chat gone from the team's device", || the_box.core.workspace.chat(&chat).ok().flatten().is_none()).await;
    // What the agent started from it goes with it: the team's device deletes
    // what it hosts, from the team's registry too, and nothing is refused.
    for started in [kid, grandkid] {
        until(&format!("{started} gone from the team's device"), || {
            the_box.core.workspace.chat(started).ok().flatten().is_none()
        })
        .await;
        until(&format!("{started} gone from the team's registry"), || {
            edge.team.row("chats", started).is_some_and(|row| row.deleted)
        })
        .await;
    }
    assert_eq!(edge.team.refused_of(BOX), Vec::<String>::new(), "the room refused a deletion of the team's device");
    say(bob_rpc, &bobs, "and for me?").await;
    until("the team's device still answering", || bob_read.says("answer to: and for me?")).await;

    // A member never reached the team's machine itself, and nothing the
    // edge refused along the way was asked by one of the engines.
    assert!(edge.calls_to(&format!("/device/{BOX}")).iter().all(|(_, call)| call.starts_with("WS ")), "{:?}", edge.calls_to("/device/"));
    // But for the agent's two asks for an app's tools above, refused on
    // purpose (`consent: "none"`, then `consent: "app"`).
    let asked = format!("GET /integrations/org-1/chat/{chat}/tools as team-org-1: no_consent");
    assert_eq!(edge.refused(), vec![asked.clone(), asked]);
    assert_eq!(team(&alice).access, TeamAccess::Member);

    bob.shutdown().await;
    alice.shutdown().await;
    the_box.stop().await;
}

/// What a member's engine kept of a team's chat, and of a chat of the
/// person's own beside it.
struct Kept {
    edge: TeamEdge,
    _dirs: tempfile::TempDir,
    the_box: TeamBox,
    alice: EngineCore,
    rpc: Arc<EngineRpc>,
    chat: String,
    own: String,
}

impl Kept {
    /// A chat with the team's agent that was answered and is kept here,
    /// and a chat of the person's own that is kept here too.
    async fn start() -> Self {
        let edge = TeamEdge::start(ORG).await;
        seed(&edge);
        let dirs = tempfile::tempdir().unwrap();
        let the_box = TeamBox::start(&dirs.path().join("box"), &edge);
        let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
        let rpc = alice.rpc_service();
        until("the team's device listening", || edge.host_connected(BOX)).await;
        until("the team's agent", || team(&alice).agents.len() == 1).await;
        let chat = value(&*rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await["chatId"].as_str().unwrap().to_owned();
        until("the chat shown", || team(&alice).chat(&chat).is_some()).await;
        let read = Read::follow(rpc.clone(), &chat);
        say(&*rpc, &chat, "Keep this").await;
        until("the answer", || read.says("answer to: Keep this")).await;

        // A chat of the person's own, on their own computer.
        let own = "own-chat".to_owned();
        value(&*rpc, methods::MUTATE, json!({ "op": "createChat", "chatId": own, "deviceId": "desk-alice" })).await;
        let handle = alice.doc_host.open(&own).expect("the person's own chat opens");
        handle
            .doc()
            .push_message(&wavex_doc::SessionMessageEntry {
                id: "mine-1".into(),
                role: wavex_doc::MessageRole::User,
                parts: vec![wavex_doc::MessagePart::Text { id: "t0".into(), text: "A note of my own".into() }],
                created_at: 1,
                device_id: "desk-alice".into(),
                status: Some(wavex_doc::MessageStatus::Complete),
                continuation_of: None,
                duration_ms: None,
            })
            .unwrap();
        handle.doc().doc().commit();
        drop(handle);
        let kept = Self { edge, _dirs: dirs, the_box, alice, rpc, chat, own };
        kept.alice.doc_host.flush_all();
        until("both kept on this computer", || kept.has(&kept.chat) && kept.has(&kept.own)).await;
        kept
    }

    fn has(&self, chat: &str) -> bool {
        self.alice.doc_host.store().has_snapshot(chat).unwrap()
    }

    /// The team's chat is dropped here, and the person's own stays.
    async fn expect_dropped(self, why: &str) {
        until(&format!("the team's chat dropped here ({why})"), || !self.has(&self.chat)).await;
        // It stays dropped, and it is still never taken for the person's own.
        self.alice.doc_host.flush_all();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(!self.has(&self.chat), "{why}: the team's chat was kept again");
        assert!(self.has(&self.own), "{why}: a chat of the person's own was dropped with the team's");
        assert!(!self.alice.doc_host.hosts(&self.chat), "{why}: a team's chat taken for one hosted here");
        assert!(self.alice.workspace.chat(&self.own).unwrap().is_some(), "{why}");
        let own = self.alice.doc_host.open(&self.own).unwrap();
        assert!(format!("{:?}", own.doc().read_entries().unwrap()).contains("A note of my own"), "{why}");
        drop(own);
        self.alice.shutdown().await;
        self.the_box.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_was_kept_of_a_teams_chat_goes_when_the_team_shows_it_no_more() {
    let _shared = KNOCKS_COUNTED.read().await;
    let kept = Kept::start().await;
    // An admin removed the chat's row.
    kept.edge.team.host_delete("admin", "chats", &kept.chat);
    until("the chat shown no more", || team(&kept.alice).chat(&kept.chat).is_none()).await;
    assert_eq!(team(&kept.alice).access, TeamAccess::Member);
    kept.expect_dropped("the team shows the chat no more").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_was_kept_of_a_teams_chat_goes_when_the_agent_is_taken_back() {
    let _shared = KNOCKS_COUNTED.read().await;
    let kept = Kept::start().await;
    kept.edge.team.grant(RESEARCH, ALICE, None);
    until("the agent shown no more", || team(&kept.alice).agents.is_empty()).await;
    let closed = refusal(&*kept.rpc, methods::QUEUE_MESSAGE, json!({ "chatId": kept.chat, "text": "still there?" })).await;
    assert!(!closed.is_empty());
    let blob = refusal(&*kept.rpc, methods::FETCH_TOOL_BLOB, json!({ "blobRef": format!("{}/tool-1", kept.chat) })).await;
    assert!(blob.contains("team"), "what a closed chat's tool put out is refused in words of its own: {blob}");
    kept.expect_dropped("the right was taken back").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_was_kept_of_a_teams_chat_goes_when_the_member_leaves_the_team() {
    let _shared = KNOCKS_COUNTED.read().await;
    let kept = Kept::start().await;
    kept.edge.team.drop_member(ALICE);
    until("being closed out", || matches!(team(&kept.alice).access, TeamAccess::ClosedOut { .. })).await;
    kept.expect_dropped("the member left the team").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_was_kept_of_a_teams_chat_goes_when_the_person_signs_out() {
    let _shared = KNOCKS_COUNTED.read().await;
    let kept = Kept::start().await;
    kept.alice.team.as_ref().unwrap().signed_in_to(None);
    assert_eq!(team(&kept.alice).access, TeamAccess::NoTeam);
    kept.expect_dropped("signed out").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_was_kept_of_a_teams_chat_goes_when_the_person_signs_in_elsewhere() {
    let _shared = KNOCKS_COUNTED.read().await;
    let kept = Kept::start().await;
    kept.alice.team.as_ref().unwrap().signed_in_to(Some("org-2"));
    assert_eq!(team(&kept.alice).access, TeamAccess::NoTeam);
    kept.expect_dropped("signed in to another organization").await;
}

/// The sockets the member's engines opened at `path` since `since`.
fn sockets_since(edge: &TeamEdge, path: &str, since: Instant) -> usize {
    edge.calls_to(path).iter().filter(|(at, call)| *at >= since && call.starts_with("WS ")).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_whose_agent_was_put_away_is_read_and_written_no_more() {
    let _shared = KNOCKS_COUNTED.read().await;
    let edge = TeamEdge::start(ORG).await;
    seed(&edge);
    // Who keeps the agent goes on seeing it once it is put away.
    edge.team.grant(RESEARCH, ALICE, Some("manage"));
    let dirs = tempfile::tempdir().unwrap();
    let the_box = TeamBox::start(&dirs.path().join("box"), &edge);
    let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
    let rpc = alice.rpc_service();
    until("the team's device listening", || edge.host_connected(BOX)).await;
    until("the team's agent", || team(&alice).agents.len() == 1).await;
    let chat = value(&*rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await["chatId"].as_str().unwrap().to_owned();
    until("the chat shown", || team(&alice).chat(&chat).is_some()).await;
    let read = Read::follow(rpc.clone(), &chat);
    say(&*rpc, &chat, "Before the shelf").await;
    until("the answer", || read.says("answer to: Before the shelf")).await;
    let rows = edge.rows(&chat).len();

    let shelved = Instant::now();
    edge.team.host_set("admin", "agents", RESEARCH, json!({ "archived": true }));
    let shown = tokio::time::timeout(Duration::from_secs(30), async {
        while !team(&alice).chat(&chat).is_some_and(|shown| shown.read_only_reason == Some(TeamChatReadOnly::AgentArchived)) {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await;
    assert!(
        shown.is_ok(),
        "the chat read only, for its agent put away: {:?} {:?} {:?}",
        team(&alice).chat(&chat),
        team(&alice).agents,
        edge.team.row("agents", RESEARCH)
    );
    let agent = team(&alice).agents[0].clone();
    assert!(agent.agent.archived && !agent.can_chat && agent.can_manage, "{agent:?}");
    assert!(team(&alice).chat(&chat).unwrap().read_only);

    // Nothing is written, in words that say why, and nothing new starts.
    let words = refusal(&*rpc, methods::QUEUE_MESSAGE, json!({ "chatId": chat, "text": "after the shelf" })).await;
    assert!(words.contains("put away"), "{words}");
    let words = refusal(&*rpc, methods::QUEUE_COMMAND, json!({ "chatId": chat, "command": { "kind": "interrupt" } })).await;
    assert!(words.contains("put away"), "{words}");
    let none = refusal(&*rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await;
    assert!(!none.is_empty());

    // It is still read, and the room is not knocked at again and again.
    let again = Read::follow(rpc.clone(), &chat);
    until("the chat read once more", || again.says("answer to: Before the shelf")).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(edge.rows(&chat).len(), rows, "something was written into a chat whose agent was put away");
    let knocks = sockets_since(&edge, &format!("/team/{ORG}/chat2/{chat}"), shelved);
    assert!(knocks <= 2, "{knocks} sockets asked of a room only read: {:?}", edge.calls_to(&format!("/team/{ORG}/chat2/{chat}")));
    assert_eq!(edge.team.refused_of(ALICE), Vec::<String>::new());

    alice.shutdown().await;
    the_box.stop().await;
}

/// The member's place in the team changes: the room closes their sockets
/// (4403) at once and once more a while later, and they come back as what
/// they are now. Then they leave, and are closed out in the edge's words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_whose_place_changes_comes_back_as_what_they_are_now() {
    let _alone = KNOCKS_COUNTED.write().await;
    let edge = TeamEdge::start(ORG).await;
    seed(&edge);
    edge.team.set_role_kept(Duration::from_secs(2));
    let dirs = tempfile::tempdir().unwrap();
    let the_box = TeamBox::start(&dirs.path().join("box"), &edge);
    let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
    let rpc = alice.rpc_service();
    until("the team's device listening", || edge.host_connected(BOX)).await;
    until("the team's agent", || team(&alice).agents.len() == 1).await;
    assert!(!team(&alice).agents[0].can_manage);
    let registry = format!("/team/{ORG}/registry");

    let changed = Instant::now();
    edge.team.set_admin(ALICE, true);
    until("the member back as an admin", || team(&alice).agents.first().is_some_and(|agent| agent.can_manage)).await;
    until("the sockets closed once more, a role's keeping later", || sockets_since(&edge, &registry, changed) >= 2).await;
    assert!(changed.elapsed() >= Duration::from_secs(2));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(team(&alice).agents[0].can_manage && team(&alice).access == TeamAccess::Member);

    // Two short sessions have already grown the reconnect jitter ceiling
    // to four seconds. The mock's second close needs a socket to close.
    edge.team.set_role_kept(Duration::from_secs(6));
    let changed = Instant::now();
    edge.team.set_admin(ALICE, false);
    until("the member back as a member", || team(&alice).agents.first().is_some_and(|agent| !agent.can_manage)).await;
    until("and closed once more", || sockets_since(&edge, &registry, changed) >= 2).await;
    assert!(changed.elapsed() >= Duration::from_secs(6));

    // They leave: closed out, in words, and the room is not knocked at.
    edge.team.drop_member(ALICE);
    until("closed out", || matches!(team(&alice).access, TeamAccess::ClosedOut { .. })).await;
    let TeamAccess::ClosedOut { reason } = team(&alice).access else { unreachable!() };
    assert!(!reason.is_empty());
    let left = Instant::now();
    let words = refusal(&*rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await;
    assert!(!words.is_empty());
    tokio::time::sleep(Duration::from_secs(6)).await;
    let knocks = sockets_since(&edge, &registry, left);
    assert!(knocks <= 2, "{knocks} sockets asked by a member who left: {:?}", edge.calls_to(&registry));
    assert_eq!(team(&alice).agents.len(), 0);

    alice.shutdown().await;
    the_box.stop().await;
}

/// A message the team's device takes and can't run: the member learns of
/// it from what the team shows them (the chat's session and its messages),
/// and the chat goes on with the next.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_the_teams_device_cant_run_is_told_to_the_member() {
    let _shared = KNOCKS_COUNTED.read().await;
    let edge = TeamEdge::start(ORG).await;
    seed(&edge);
    let dirs = tempfile::tempdir().unwrap();
    let the_box = TeamBox::start(&dirs.path().join("box"), &edge);
    let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
    let rpc = alice.rpc_service();
    until("the team's device listening", || edge.host_connected(BOX)).await;
    until("the team's agent", || team(&alice).agents.len() == 1).await;
    let chat = value(&*rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await["chatId"].as_str().unwrap().to_owned();
    until("the chat shown", || team(&alice).chat(&chat).is_some()).await;
    let read = Read::follow(rpc.clone(), &chat);

    say(&*rpc, &chat, "while you are signed out").await;
    until("the failed turn, as the member sees the chat's session", || {
        team(&alice).sessions.iter().any(|session| {
            session.chat_id == chat && serde_json::to_value(session).unwrap()["lastTurnOutcome"]["status"] == "errored"
        })
    })
    .await;
    until("why, in the chat", || read.says("signed out on this device")).await;
    // The queue doesn't hold it, and the next message is answered.
    let queue = value(&*rpc, methods::WATCH_QUEUE, json!({ "chatId": chat })).await;
    assert!(!queue.to_string().contains("while you are signed out"), "{queue}");
    say(&*rpc, &chat, "and now?").await;
    until("the next answer", || read.says("answer to: and now?")).await;
    until("the session done well, as the member sees it", || {
        team(&alice).sessions.iter().any(|session| {
            session.chat_id == chat && serde_json::to_value(session).unwrap()["lastTurnOutcome"]["status"] == "completed"
        })
    })
    .await;

    alice.shutdown().await;
    the_box.stop().await;
}

/// A message the team's device had taken to run after the turn at work
/// when it went down: once it is back, the message is run, in the member's
/// folder, and the member reads the answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_waiting_on_the_teams_device_when_it_went_down_runs_once_it_is_back() {
    let _shared = KNOCKS_COUNTED.read().await;
    let edge = TeamEdge::start(ORG).await;
    seed(&edge);
    let dirs = tempfile::tempdir().unwrap();
    let box_dir = dirs.path().join("box");
    let mut the_box = TeamBox::start(&box_dir, &edge);
    let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
    let rpc = alice.rpc_service();
    until("the team's device listening", || edge.host_connected(BOX)).await;
    until("the team's agent", || team(&alice).agents.len() == 1).await;
    let chat = value(&*rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await["chatId"].as_str().unwrap().to_owned();
    until("the chat shown", || team(&alice).chat(&chat).is_some()).await;
    let read = Read::follow(rpc.clone(), &chat);

    say(&*rpc, &chat, "wait for me").await;
    until("the turn at work", || read.says("working on it")).await;
    say(&*rpc, &chat, "after the restart").await;
    let box_rpc = the_box.rpc.clone();
    let mut held = false;
    for _ in 0..200 {
        let queue = value(&*box_rpc, methods::WATCH_QUEUE, json!({ "chatId": chat })).await;
        if queue.to_string().contains("after the restart") {
            held = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(held, "the message never waited on the team's device");
    drop(box_rpc);

    the_box.stop().await;
    until("the team's device gone", || !edge.host_connected(BOX)).await;
    the_box = TeamBox::start(&box_dir, &edge);
    let answered = tokio::time::timeout(Duration::from_secs(30), async {
        while !read.says("answer to: after the restart") {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await;
    if answered.is_err() {
        let queue = value(&*the_box.rpc, methods::WATCH_QUEUE, json!({ "chatId": chat })).await;
        let last = read.0.lock().unwrap().last().cloned();
        panic!("not answered after the restart: seen {:?}; queue {queue}; read {last:?}", the_box.seen());
    }
    // The turn cut off is taken up first, and the message after it.
    let seen = the_box.seen();
    let resumed = seen.iter().position(|seen| seen.prompt.contains("cut off") && seen.prompt.contains("wait for me"));
    let after = seen.iter().position(|seen| seen.prompt.contains("after the restart")).unwrap();
    assert!(resumed.is_some_and(|resumed| resumed < after), "{seen:?}");
    assert!(in_member_folder(&seen[after].cwd, RESEARCH, ALICE), "{:?}", seen[after]);
    assert_eq!(edge.team.refused_of(BOX), Vec::<String>::new());

    alice.shutdown().await;
    the_box.stop().await;
}

/// A team admin asks the team's device what it has, through the edge: the
/// device answers it as a person's call, a member who keeps no agent there
/// is refused, and a device that isn't there is said to be so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_admin_asks_the_teams_device_what_it_has() {
    let _shared = KNOCKS_COUNTED.read().await;
    let edge = TeamEdge::start(ORG).await;
    seed(&edge);
    edge.team.keep_device(BOX);
    edge.team.set_admin(ALICE, true);
    let dirs = tempfile::tempdir().unwrap();
    let the_box = TeamBox::start(&dirs.path().join("box"), &edge);
    let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
    let bob = member(&dirs.path().join("bob"), &edge, BOB, "desk-bob");
    let (rpc, bob_rpc) = (alice.rpc_service(), bob.rpc_service());
    until("the team's device listening", || edge.host_connected(BOX)).await;
    until("the admin's view", || team(&alice).agents.first().is_some_and(|agent| agent.can_manage)).await;
    until("the member's view", || team(&bob).agents.len() == 1).await;

    let ask = |method: &str| json!({ "deviceId": BOX, "method": method });
    let harnesses = value(&*rpc, methods::ASK_TEAM_DEVICE, ask(methods::LIST_HARNESSES)).await;
    assert!(harnesses["result"].to_string().contains("Scripted"), "{harnesses}");
    let models = value(&*rpc, methods::ASK_TEAM_DEVICE, json!({ "deviceId": BOX, "method": methods::LIST_MODELS, "params": { "harness": "codex" } })).await;
    assert!(!models["result"].is_null(), "{models}");
    let stats = value(&*rpc, methods::ASK_TEAM_DEVICE, ask(methods::DEVICE_STATS)).await;
    assert!(!stats["result"].is_null(), "{stats}");
    // What the device itself refuses is passed on in its words (a test's
    // engine has no updates to say anything of).
    let words = refusal(&*rpc, methods::ASK_TEAM_DEVICE, ask(methods::UPDATE_STATUS)).await;
    assert!(words.starts_with("The team's device refused this: "), "{words}");

    // Nothing else is asked this way, and it names no other device.
    let words = refusal(&*rpc, methods::ASK_TEAM_DEVICE, ask(methods::WATCH_CHATS)).await;
    assert!(words.contains("isn't asked of a team's device"), "{words}");
    let words = refusal(&*rpc, methods::ASK_TEAM_DEVICE, json!({ "deviceId": BOX, "method": methods::LIST_MODELS, "params": { "targetDeviceId": "tdev-2" } })).await;
    assert!(words.contains("no other device"), "{words}");
    // A member who keeps no agent there is refused by the edge.
    let words = refusal(&*bob_rpc, methods::ASK_TEAM_DEVICE, ask(methods::LIST_HARNESSES)).await;
    assert!(words.contains("only an admin"), "{words}");
    // A device that isn't connected says so.
    the_box.stop().await;
    until("the team's device gone", || !edge.host_connected(BOX)).await;
    let words = refusal(&*rpc, methods::ASK_TEAM_DEVICE, ask(methods::LIST_HARNESSES)).await;
    assert!(words.contains("isn't connected right now"), "{words}");
    // And an agent and a machine never ask it.
    let as_agent = with_caller(Caller::Agent { chat: None }, rpc.handle(methods::ASK_TEAM_DEVICE, ask(methods::LIST_HARNESSES))).await;
    assert!(matches!(as_agent, Err(RpcError::Failed(_))), "{:?}", as_agent.map(|_| ()));

    bob.shutdown().await;
    alice.shutdown().await;
}

/// An edge from before there were teams, or one that never answers a
/// team's routes: the member's engine shows no team, asks seldom, and the
/// person's own work goes on.
async fn stays_calm(routes: TeamRoutes) {
    let edge = TeamEdge::start(ORG).await;
    seed(&edge);
    edge.set_team_routes(routes);
    let dirs = tempfile::tempdir().unwrap();
    let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
    let rpc = alice.rpc_service();
    let began = Instant::now();

    // The person's own registry and chats work as ever.
    value(&*rpc, methods::MUTATE, json!({ "op": "createChat", "chatId": "own-chat", "deviceId": "desk-alice" })).await;
    let own = edge.person(ALICE).await;
    until("the person's own chat in their own registry", || own.row("chats", "own-chat").is_some()).await;
    let chats = value(&*rpc, methods::WATCH_CHATS, json!({})).await;
    assert!(chats.to_string().contains("own-chat"), "{chats}");

    // Asked for the team, it shows none and refuses in words, at once.
    let shown: TeamState = serde_json::from_value(value(&*rpc, methods::GET_TEAM, json!({})).await).unwrap();
    assert!(shown.agents.is_empty() && shown.sessions.is_empty(), "{shown:?}");
    assert!(!matches!(shown.access, TeamAccess::ClosedOut { .. }), "an edge without teams closes nobody out: {:?}", shown.access);
    let asked = Instant::now();
    let none = refusal(&*rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await;
    assert!(!none.is_empty() && asked.elapsed() < Duration::from_secs(20), "{none}");

    // And it doesn't keep knocking: a handful of calls, not one a second.
    tokio::time::sleep(Duration::from_secs(8)).await;
    let knocks = edge.calls_to("/team/").len() + edge.calls_to("/integrations/").len();
    assert!(knocks >= 1, "the team was never asked for");
    assert!(knocks <= 6, "{knocks} calls to an edge without teams in {:?}: {:?}", began.elapsed(), edge.calls_to("/team/"));
    assert!(team(&alice).agents.is_empty());
    alice.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_edge_that_knows_no_teams_leaves_the_members_engine_calm() {
    let _shared = KNOCKS_COUNTED.read().await;
    stays_calm(TeamRoutes::Missing).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_edge_that_never_answers_a_teams_routes_leaves_the_members_engine_calm() {
    let _shared = KNOCKS_COUNTED.read().await;
    stays_calm(TeamRoutes::Silent).await;
}

/// A team admin moves the team's agent to another of the team's devices: a
/// chat started after the move runs there, and one started before keeps
/// the device it was started on. A member who is told of that device no
/// more reads such a chat as one nothing would answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn a_teams_agent_moves_and_its_new_chats_run_where_it_lives_now() {
    let _shared = KNOCKS_COUNTED.read().await;
    const SPARE: &str = "tdev-2";
    let edge = TeamEdge::start(ORG).await;
    seed(&edge);
    edge.team.set_admin(ALICE, true);
    let dirs = tempfile::tempdir().unwrap();
    let the_box = TeamBox::start(&dirs.path().join("box"), &edge);
    let spare = TeamBox::start_as(&dirs.path().join("spare"), &edge, SPARE);
    let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
    let bob = member(&dirs.path().join("bob"), &edge, BOB, "desk-bob");
    let (rpc, bob_rpc) = (alice.rpc_service(), bob.rpc_service());
    until("both of the team's devices listening", || edge.host_connected(BOX) && edge.host_connected(SPARE)).await;
    until("the second device in the team's registry", || edge.team.row("devices", SPARE).is_some()).await;
    until("the admin and the agent", || team(&alice).role == TeamRole::Admin && team(&alice).agents.len() == 1).await;
    until("the second device shown to the admin", || team(&alice).devices.iter().any(|device| device.id == SPARE)).await;
    until("the agent at the other member", || team(&bob).agents.len() == 1).await;

    let start = |rpc: Arc<EngineRpc>| async move {
        value(&*rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await["chatId"].as_str().unwrap().to_owned()
    };
    let before = start(rpc.clone()).await;
    let bobs_before = start(bob_rpc.clone()).await;
    until("the chats shown", || team(&alice).chat(&before).is_some() && team(&bob).chat(&bobs_before).is_some()).await;
    let read = Read::follow(rpc.clone(), &before);
    say(&*rpc, &before, "before the move").await;
    until("the answer before the move", || read.says("answer to: before the move")).await;

    // Moved: where it runs is said anew, at the edge and to everyone.
    let moved = value(&*rpc, methods::SAVE_TEAM_AGENT, json!({ "agentId": RESEARCH, "agent": { "homeDeviceId": SPARE } })).await;
    assert_eq!(moved["agent"]["homeDeviceId"], SPARE, "{moved}");
    let row = edge.team.row("agents", RESEARCH).unwrap();
    assert_eq!(row.fields.get("homeDeviceId"), Some(&json!(SPARE)));
    assert!(row.fields.get("runDeviceId").is_none_or(Value::is_null), "{row:?}");
    until("the move at the other member", || {
        team(&bob).agent(RESEARCH).is_some_and(|agent| agent.agent.home_device_id == SPARE)
    })
    .await;

    // A chat started now runs on the new device.
    let after = start(rpc.clone()).await;
    assert_eq!(edge.team.row("chats", &after).unwrap().fields.get("deviceId"), Some(&json!(SPARE)));
    until("the new chat shown", || team(&alice).chat(&after).is_some()).await;
    let read_after = Read::follow(rpc.clone(), &after);
    say(&*rpc, &after, "after the move").await;
    until("the answer from the new device", || read_after.says("answer to: after the move")).await;
    assert!(spare.seen().iter().any(|seen| seen.prompt.contains("after the move")), "{:?}", spare.seen());
    assert!(!the_box.seen().iter().any(|seen| seen.prompt.contains("after the move")), "{:?}", the_box.seen());

    // The chats from before keep the device they were started on.
    for kept in [&before, &bobs_before] {
        assert_eq!(edge.team.row("chats", kept).unwrap().fields.get("deviceId"), Some(&json!(BOX)), "{kept}");
    }
    assert_eq!(team(&alice).chat(&before).unwrap().chat.device_id, BOX);
    // Who is told of that device no more reads theirs as one nothing would
    // answer; the agent itself has a home, and new chats are started.
    until("the other member's chat from before, on a device gone from their view", || {
        team(&bob).chat(&bobs_before).is_some_and(|chat| chat.read_only_reason == Some(TeamChatReadOnly::AgentHomeless))
    })
    .await;
    let agent = team(&bob).agent(RESEARCH).cloned().unwrap();
    assert!(agent.can_chat && !agent.home_missing, "{agent:?}");
    let words = refusal(&*bob_rpc, methods::QUEUE_MESSAGE, json!({ "chatId": bobs_before, "text": "still there?" })).await;
    assert!(words.contains("isn't available anymore"), "{words}");
    // An agent of the team lives on one of the team's devices only.
    let astray = refusal(&*rpc, methods::SAVE_TEAM_AGENT, json!({ "agentId": RESEARCH, "agent": { "homeDeviceId": "desk-alice" } })).await;
    assert!(astray.contains("one of the team's devices"), "{astray}");

    bob.shutdown().await;
    alice.shutdown().await;
    spare.stop().await;
    the_box.stop().await;
}

fn agent_notes(dir: &Path, agent: &str, text: &str) -> PathBuf {
    let notes = dir.join("agents").join(agent).join("memory").join("notes");
    std::fs::create_dir_all(notes.parent().unwrap()).unwrap();
    std::fs::write(&notes, text).unwrap();
    notes
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn offline_cleanup_sees_tombstones_without_a_list_change_even_on_rejoining() {
    let _shared = KNOCKS_COUNTED.read().await;
    let edge = TeamEdge::start(ORG).await;
    let dir = tempfile::tempdir().unwrap();
    let notes = agent_notes(dir.path(), RESEARCH, "first");
    let other = agent_notes(dir.path(), "other", "second");
    let unknown = agent_notes(dir.path(), "unknown", "keep");
    let marker = agent_notes(dir.path(), "initial", "start");
    edge.team.host_delete("admin", "agents", "initial");
    let the_box = TeamBox::start(dir.path(), &edge);
    let workspace = &the_box.core.workspace;
    until("the first sweep", || workspace.registry_synced() && !marker.exists()).await;
    let agents = workspace.watch_agents();
    let chats = workspace.watch_chats();
    let synced = workspace.watch_registry_synced();
    until("the first registry publication", || *synced.borrow()).await;
    let synced = workspace.watch_registry_synced();
    assert!(notes.exists() && other.exists() && unknown.exists());

    edge.team.host_delete("admin", "agents", RESEARCH);
    until("a tombstone for a row never seen here", || workspace.agent_deleted(RESEARCH)).await;
    until("the folder put aside without a visible change", || !notes.exists()).await;
    let aside = dir.path().join(format!("agents-deleted-from-team-{ORG}"));
    assert_eq!(std::fs::read(aside.join(RESEARCH).join("memory/notes")).unwrap(), b"first");

    workspace.disconnect_edge();
    edge.team.host_delete("admin", "agents", "other");
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!workspace.agent_deleted("other") && other.exists() && unknown.exists());
    workspace.connect_registry_url(&edge.team.machine_ws_url(BOX));
    until("the second sync", || workspace.connected() && workspace.agent_deleted("other")).await;
    until("the returning device put its folder aside", || !other.exists()).await;
    assert_eq!(std::fs::read(aside.join("other/memory/notes")).unwrap(), b"second");
    assert_eq!(std::fs::read(unknown).unwrap(), b"keep");
    assert!(!agents.has_changed().unwrap() && !chats.has_changed().unwrap() && !synced.has_changed().unwrap());
    the_box.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn offline_cleanup_only_sets_aside_a_live_agents_folder_for_a_confirmed_other_home() {
    let _shared = KNOCKS_COUNTED.read().await;
    let edge = TeamEdge::start(ORG).await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let notes = agent_notes(dir.path(), RESEARCH, "first");
    let the_box = TeamBox::start(dir.path(), &edge);
    let workspace = &the_box.core.workspace;
    until("the local assignment", || workspace.agent(RESEARCH).is_some_and(|agent| agent.run_device() == BOX)).await;
    let change = |fields| edge.team.host_set("admin", "agents", RESEARCH, fields);
    let spare = "tdev-2";
    change(json!({ "homeDeviceId": spare }));
    until("the unknown target", || workspace.agent(RESEARCH).is_some_and(|agent| agent.run_device() == spare)).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(notes.is_file());
    change(json!({ "archived": true }));
    edge.team.host_set(spare, "devices", spare, json!({ "id": spare, "name": "Spare", "platform": "linux" }));
    until("the archive and target", || workspace.agent(RESEARCH).is_some_and(|agent| agent.archived)
        && workspace.read_devices().unwrap().iter().any(|device| device.id == spare)).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(notes.is_file());

    let session = |status| edge.team.host_set(BOX, "sessions", "working", json!({
        "chatId": "working", "deviceId": BOX, "status": status, "updatedAt": 5_000,
    }));
    session("working");
    change(json!({ "archived": false }));
    until("a live agent and work still running here", || {
        workspace.agent(RESEARCH).is_some_and(|agent| !agent.archived)
            && workspace.read_sessions().unwrap().iter().any(|session| session.chat_id == "working")
    }).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(notes.is_file());
    session("idle");
    until("the previous home keeps the old folder separately", || !notes.exists()).await;
    let aside = dir.path().join(format!("agents-moved-from-team-{ORG}"));
    let first = aside.join(RESEARCH).join("memory/notes");
    assert_eq!(std::fs::read(&first).unwrap(), b"first");
    change(json!({ "homeDeviceId": BOX }));
    until("the agent back home", || workspace.agent(RESEARCH).is_some_and(|agent| agent.run_device() == BOX)).await;
    assert!(!notes.exists());
    agent_notes(dir.path(), RESEARCH, "second");
    change(json!({ "homeDeviceId": spare }));
    until("the second folder also set aside", || !notes.exists()).await;
    assert_eq!(std::fs::read(&first).unwrap(), b"first");
    assert_eq!(std::fs::read(aside.join("research.2/memory/notes")).unwrap(), b"second");
    assert!(!workspace.agent_deleted(RESEARCH));
    the_box.stop().await;
}

/// A team admin deletes the team's agent: the team's device deletes the
/// chats of that agent it hosts, and puts the agent's folder aside.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deleted_agents_chats_go_from_the_teams_device_and_its_folder_is_put_aside() {
    let _shared = KNOCKS_COUNTED.read().await;
    let edge = TeamEdge::start(ORG).await;
    seed(&edge);
    let dirs = tempfile::tempdir().unwrap();
    let the_box = TeamBox::start(&dirs.path().join("box"), &edge);
    let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
    let rpc = alice.rpc_service();
    until("the team's device listening", || edge.host_connected(BOX)).await;
    until("the team's agent", || team(&alice).agents.len() == 1).await;
    let chat = value(&*rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await["chatId"].as_str().unwrap().to_owned();
    until("the chat shown", || team(&alice).chat(&chat).is_some()).await;
    let read = Read::follow(rpc.clone(), &chat);
    say(&*rpc, &chat, "Keep this").await;
    until("the answer", || read.says("answer to: Keep this")).await;
    let ran = the_box.seen().into_iter().find(|seen| seen.prompt.contains("Keep this")).unwrap();
    // `agents/research/members/m-…`: the agent's folder is two up.
    let folder = PathBuf::from(&ran.cwd).parent().and_then(Path::parent).unwrap().to_path_buf();
    assert!(folder.ends_with(Path::new("agents").join(RESEARCH)) && folder.is_dir(), "{}", folder.display());

    edge.team.host_delete("admin", "agents", RESEARCH);
    until("the agent's chat gone from the team's device", || the_box.core.workspace.chat(&chat).ok().flatten().is_none()).await;
    until("and from the team's registry", || edge.team.row("chats", &chat).is_some_and(|row| row.deleted)).await;
    until("the agent's folder put aside", || !folder.exists()).await;
    let aside = folder.parent().and_then(Path::parent).unwrap().join(format!("agents-deleted-from-team-{ORG}")).join(RESEARCH);
    assert!(aside.join("members").is_dir(), "the folder, members' and all, at {}", aside.display());
    assert_eq!(edge.team.refused_of(BOX), Vec::<String>::new());

    alice.shutdown().await;
    the_box.stop().await;
}

/// The room refuses a message after it left the member's computer (here:
/// its agent was put away in the meantime): the message is taken out of the
/// member's queue, and the room's words stand in the chat.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_the_room_refuses_once_sent_leaves_the_queue_and_says_why() {
    let _shared = KNOCKS_COUNTED.read().await;
    let edge = TeamEdge::start(ORG).await;
    seed(&edge);
    // Who keeps the agent goes on reading its chats once it is put away.
    edge.team.grant(RESEARCH, ALICE, Some("manage"));
    let dirs = tempfile::tempdir().unwrap();
    let the_box = TeamBox::start(&dirs.path().join("box"), &edge);
    let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
    let rpc = alice.rpc_service();
    until("the team's device listening", || edge.host_connected(BOX)).await;
    until("the team's agent", || team(&alice).agents.len() == 1).await;
    let chat = value(&*rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await["chatId"].as_str().unwrap().to_owned();
    until("the chat shown", || team(&alice).chat(&chat).is_some()).await;
    let read = Read::follow(rpc.clone(), &chat);
    say(&*rpc, &chat, "Before the shelf").await;
    until("the answer", || read.says("answer to: Before the shelf")).await;

    // The agent is put away while the member's view hasn't heard of it.
    edge.team.hold_news(true);
    edge.team.host_set("admin", "agents", RESEARCH, json!({ "archived": true }));
    say(&*rpc, &chat, "too late").await;
    until("why, in the chat", || read.says("was put away")).await;
    assert!(!read.says("started by the agent"), "the chat is the member's own: its agent was put away");
    let queue = value(&*rpc, methods::WATCH_QUEUE, json!({ "chatId": chat })).await;
    assert!(!queue.to_string().contains("too late"), "{queue}");
    edge.team.hold_news(false);
    until("the chat read only", || team(&alice).chat(&chat).is_some_and(|shown| shown.read_only)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!the_box.seen().iter().any(|seen| seen.prompt.contains("too late")), "{:?}", the_box.seen());
    let queue = value(&*rpc, methods::WATCH_QUEUE, json!({ "chatId": chat })).await;
    assert!(!queue.to_string().contains("too late"), "{queue}");

    alice.shutdown().await;
    the_box.stop().await;
}

/// The member's right to use the agent is taken as they send: the room
/// refuses the message with `no_right`, once and for good. It leaves the
/// queue, is never sent again, and the room's words stand in the chat.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_sent_as_the_right_to_the_agent_goes_is_refused_once_and_says_why() {
    let _shared = KNOCKS_COUNTED.read().await;
    let edge = TeamEdge::start(ORG).await;
    seed(&edge);
    let dirs = tempfile::tempdir().unwrap();
    let the_box = TeamBox::start(&dirs.path().join("box"), &edge);
    let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
    let rpc = alice.rpc_service();
    until("the team's device listening", || edge.host_connected(BOX)).await;
    until("the team's agent", || team(&alice).agents.len() == 1).await;
    let chat = value(&*rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await["chatId"].as_str().unwrap().to_owned();
    until("the chat shown", || team(&alice).chat(&chat).is_some()).await;
    let read = Read::follow(rpc.clone(), &chat);
    say(&*rpc, &chat, "Before the change").await;
    until("the answer", || read.says("answer to: Before the change")).await;

    // The right goes while the member's view hasn't heard of it.
    edge.team.hold_news(true);
    edge.team.grant(RESEARCH, ALICE, Some("see"));
    say(&*rpc, &chat, "too late").await;
    until("why, in the chat", || read.says("may no longer use this chat's agent")).await;
    assert!(!read.says("was put away") && !read.says("started by the agent"), "the right went, nothing else");
    let queue = value(&*rpc, methods::WATCH_QUEUE, json!({ "chatId": chat })).await;
    assert!(!queue.to_string().contains("too late"), "{queue}");

    // Refused once: not asked again a while later.
    let no_right = || edge.refused().into_iter().filter(|said| said.contains("POST") && said.ends_with("no_right")).count();
    let once = no_right();
    assert!(once >= 1, "{:?}", edge.refused());
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(no_right(), once, "the refused message was sent again: {:?}", edge.refused());
    assert!(!the_box.seen().iter().any(|seen| seen.prompt.contains("too late")), "{:?}", the_box.seen());

    // The chat stays theirs to put away or delete, and nothing more.
    edge.team.hold_news(false);
    let said = refusal(&*rpc, methods::MUTATE, json!({ "op": "renameChat", "chatId": chat, "title": "Mine still" })).await;
    assert!(said.contains("theirs to put away or delete"), "{said}");
    value(&*rpc, methods::MUTATE, json!({ "op": "setChatArchived", "chatId": chat, "archived": true })).await;

    alice.shutdown().await;
    the_box.stop().await;
}

/// The agent is put away and the member's message is refused; it is
/// brought back, and the member's next message arrives and is answered:
/// what the room refused of them before is no gap the next write hangs on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_brought_back_answers_the_message_after_a_refused_one() {
    let _shared = KNOCKS_COUNTED.read().await;
    let edge = TeamEdge::start(ORG).await;
    seed(&edge);
    edge.team.grant(RESEARCH, ALICE, Some("manage"));
    let dirs = tempfile::tempdir().unwrap();
    let the_box = TeamBox::start(&dirs.path().join("box"), &edge);
    let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
    let rpc = alice.rpc_service();
    until("the team's device listening", || edge.host_connected(BOX)).await;
    until("the team's agent", || team(&alice).agents.len() == 1).await;
    let chat = value(&*rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await["chatId"].as_str().unwrap().to_owned();
    until("the chat shown", || team(&alice).chat(&chat).is_some()).await;
    let read = Read::follow(rpc.clone(), &chat);
    say(&*rpc, &chat, "Before the shelf").await;
    until("the answer", || read.says("answer to: Before the shelf")).await;

    // Put away while the member's view hasn't heard of it: the room
    // refuses what they send.
    edge.team.hold_news(true);
    edge.team.host_set("admin", "agents", RESEARCH, json!({ "archived": true }));
    say(&*rpc, &chat, "too late").await;
    until("why, in the chat", || read.says("was put away")).await;
    assert!(!read.says("started by the agent"), "the chat is the member's own: its agent was put away");
    edge.team.hold_news(false);
    until("the chat read only", || team(&alice).chat(&chat).is_some_and(|shown| shown.read_only)).await;

    // Brought back: written into again, and answered.
    edge.team.host_set("admin", "agents", RESEARCH, json!({ "archived": false }));
    until("the chat written into again", || team(&alice).chat(&chat).is_some_and(|shown| shown.writable())).await;
    say(&*rpc, &chat, "Back again").await;
    let again = Read::follow(rpc.clone(), &chat);
    let answered = tokio::time::timeout(Duration::from_secs(30), async {
        while !again.says("answer to: Back again") {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await;
    assert!(
        answered.is_ok(),
        "the message after the shelf: seen {:?}, refused {:?}, batches {:?}",
        the_box.seen().iter().map(|seen| seen.prompt.clone()).collect::<Vec<_>>(),
        edge.team.refused_of(ALICE),
        batches(&edge, &chat)
    );
    assert!(!the_box.seen().iter().any(|seen| seen.prompt.contains("too late")), "{:?}", the_box.seen());

    alice.shutdown().await;
    the_box.stop().await;
}

/// As above, but the member's engine stops between the refusal and the next
/// message: what the room refused of them is still no gap their next write
/// hangs on, and the refused message is still never run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_brought_back_answers_the_message_after_a_refused_one_across_a_restart() {
    let _shared = KNOCKS_COUNTED.read().await;
    let edge = TeamEdge::start(ORG).await;
    seed(&edge);
    edge.team.grant(RESEARCH, ALICE, Some("manage"));
    let dirs = tempfile::tempdir().unwrap();
    let the_box = TeamBox::start(&dirs.path().join("box"), &edge);
    let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
    let rpc = alice.rpc_service();
    until("the team's device listening", || edge.host_connected(BOX)).await;
    until("the team's agent", || team(&alice).agents.len() == 1).await;
    let chat = value(&*rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await["chatId"].as_str().unwrap().to_owned();
    until("the chat shown", || team(&alice).chat(&chat).is_some()).await;
    let read = Read::follow(rpc.clone(), &chat);
    say(&*rpc, &chat, "Before the shelf").await;
    until("the answer", || read.says("answer to: Before the shelf")).await;

    edge.team.hold_news(true);
    edge.team.host_set("admin", "agents", RESEARCH, json!({ "archived": true }));
    say(&*rpc, &chat, "too late").await;
    until("why, in the chat", || read.says("was put away")).await;
    edge.team.hold_news(false);
    until("the chat read only", || team(&alice).chat(&chat).is_some_and(|shown| shown.read_only)).await;

    // The member's engine stops; the agent is brought back meanwhile.
    alice.shutdown().await;
    drop((alice, rpc, read));
    edge.team.host_set("admin", "agents", RESEARCH, json!({ "archived": false }));
    let alice = member(&dirs.path().join("alice"), &edge, ALICE, "desk-alice");
    let rpc = alice.rpc_service();
    until("the chat written into again", || team(&alice).chat(&chat).is_some_and(|shown| shown.writable())).await;
    say(&*rpc, &chat, "Back again").await;
    let again = Read::follow(rpc.clone(), &chat);
    let answered = tokio::time::timeout(Duration::from_secs(30), async {
        while !again.says("answer to: Back again") {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await;
    assert!(
        answered.is_ok(),
        "the message after the shelf and a restart: seen {:?}, refused {:?}, batches {:?}",
        the_box.seen().iter().map(|seen| seen.prompt.clone()).collect::<Vec<_>>(),
        edge.team.refused_of(ALICE),
        batches(&edge, &chat)
    );
    assert!(!the_box.seen().iter().any(|seen| seen.prompt.contains("too late")), "{:?}", the_box.seen());

    alice.shutdown().await;
    the_box.stop().await;
}
