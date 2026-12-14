//! A member's engine against an edge, end to end over RPC: the team shows
//! beside the person's own registry, a chat with one of its agents is
//! started, written to and read through the team's routes, and nothing of
//! it lands in the person's own registry.
//!
//! The edge is the phone core's mock (`crates/client/tests/support`): the
//! person's own registry, the team's with the edge's member rules, and the
//! chat rooms under both.

#[path = "../../client/tests/support/mock_edge.rs"]
mod mock_edge;

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use futures::StreamExt;
use loro::{ExportMode, LoroDoc};
use mock_edge::MockEdge;
use serde_json::{Value, json};
use wavex_doc::{MessagePart, MessageRole, MessageStatus, RegistryDoc, SessionDoc, SessionMessageEntry};
use wavex_engine::{EdgeConfig, EngineCore, EngineProfile, HarnessRegistry};
use wavex_proto::{Agent, AgentPlace, Device, HarnessId, TeamAccess, TeamRole, TeamState};
use wavex_rpc::{Caller, RpcError, RpcReply, RpcService, methods, with_caller};
use wavex_sync::registry::mock_team::LEFT_TEAM;

const ORG: &str = "org-1";
const ME: &str = "user-1";
const DESK: &str = "desk-1";
const HOST: &str = "tdev-1";
const RESEARCH: &str = "research";

async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let waited = tokio::time::timeout(Duration::from_secs(30), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(waited.is_ok(), "timed out waiting for {what}");
}

fn seed(edge: &MockEdge) {
    let mut host = RegistryDoc::new(HOST);
    host.upsert_device(&Device {
        id: HOST.into(),
        name: "Team box".into(),
        platform: "linux".into(),
        last_seen_at: Some(Utc::now()),
        created_at: Some(Utc::now()),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        cursor_sdk_version: None,
        capabilities: vec![wavex_proto::capabilities::TEAM_AGENTS_V1.to_string()],
        placement: Default::default(),
    })
    .unwrap();
    host.save_agent(Agent {
        id: RESEARCH.into(),
        name: "Research".into(),
        icon: None,
        role: None,
        group_id: None,
        chief: false,
        instructions: "Keep to the brief.".into(),
        config: None,
        home_device_id: HOST.into(),
        run_device_id: None,
        place: AgentPlace::Host,
        voice: None,
        allowed_servers: None,
        allowed_integrations: None,
        main_chat_id: None,
        archived: false,
        created_at: Utc::now(),
    })
    .unwrap();
    for batch in host.take_pushable() {
        edge.team.host_push(batch.ops);
    }
    edge.team.name_member(ME, "Robin Vale");
    edge.team.grant(RESEARCH, ME, Some("use"));
}

/// The person's own computer, signed in to the organization.
fn engine(dir: &std::path::Path, edge: &MockEdge) -> EngineCore {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("device-id"), DESK).unwrap();
    EngineCore::assemble_with_profile(
        EngineProfile::synced(dir, ORG, ME),
        Arc::new(HarnessRegistry::new()),
        HarnessId::Mock,
        // The mock edge reads who asks from the token.
        Some(EdgeConfig::with_static_token(edge.edge_url(), format!("{ME}@{ORG}"))),
    )
    .expect("the engine assembles")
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_engine_reads_and_writes_a_teams_chat_through_the_teams_routes() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), &edge);
    let rpc = core.rpc_service();
    let rpc: &dyn RpcService = &*rpc;

    // The engine says it keeps a team, and shows it.
    let info = value(rpc, methods::ENGINE_INFO, json!({})).await;
    let offered: Vec<&str> = info["capabilities"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(offered.contains(&wavex_proto::capabilities::TEAM_AGENTS_V1), "{offered:?}");
    until("the team's agent", || team(&core).agents.len() == 1).await;
    let shown: TeamState = serde_json::from_value(value(rpc, methods::GET_TEAM, json!({})).await).unwrap();
    assert_eq!((shown.org_id.as_str(), shown.member_id.as_str()), (ORG, ME));
    assert_eq!((shown.access.clone(), shown.role), (TeamAccess::Member, TeamRole::Member));
    assert!(shown.agents[0].can_chat && !shown.agents[0].can_manage);
    let watched: TeamState = serde_json::from_value(value(rpc, methods::WATCH_TEAM, json!({})).await).unwrap();
    assert_eq!(watched.agents.len(), 1);

    // A chat with the team's agent: the team's row, not the person's.
    let started = value(rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH, "title": "Kickoff" })).await;
    let chat = started["chatId"].as_str().expect("the new chat's id").to_owned();
    let row = edge.team.row("chats", &chat).expect("the team took the chat");
    assert_eq!(row.fields.get("deviceId"), Some(&json!(HOST)));
    assert_eq!(row.fields.get("memberId"), Some(&json!(ME)));
    for kept in ["cwd", "config", "harnessSessionId", "branch", "spaceId"] {
        assert!(row.fields.get(kept).is_none_or(Value::is_null), "a member's engine wrote the chat's {kept}");
    }
    until("the chat in the view", || team(&core).chat(&chat).is_some()).await;

    // Written to through the room under the team's routes, as its guest.
    let sent = value(rpc, methods::QUEUE_MESSAGE, json!({
        "chatId": chat, "text": "What changed in Q3?", "targetDeviceId": HOST,
        "config": { "harness": "claude-code", "model": "mine", "sandbox": "danger-full-access" },
    }))
    .await;
    assert!(sent["id"].is_string(), "{sent}");
    until("the message in the team's room", || !edge.rows(&chat).is_empty()).await;
    let room = format!("WS /team/{ORG}/chat2/{chat}/ws");
    assert!(edge.team_calls().contains(&room), "{:?}", edge.team_calls());
    assert_eq!(edge.nudges(&chat), 0, "a member wakes no device of the team's");

    // The team's machine reads it there and answers.
    let host_doc = LoroDoc::new();
    for row in edge.rows(&chat) {
        host_doc.import(&row.bytes).unwrap();
    }
    let session = SessionDoc::from_doc(host_doc.clone());
    let queued = session.read_queue().unwrap();
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert_eq!((queued[0].text.as_str(), queued[0].issued_by.as_str()), ("What changed in Q3?", DESK));
    let before = host_doc.oplog_vv();
    let entry = |id: &str, role, device: &str, text: &str| SessionMessageEntry {
        id: id.into(),
        role,
        parts: vec![MessagePart::Text { id: "t0".into(), text: text.into() }],
        created_at: Utc::now().timestamp_millis(),
        device_id: device.into(),
        status: Some(MessageStatus::Complete),
        continuation_of: None,
        duration_ms: None,
    };
    session.push_message(&entry("ask-1", MessageRole::User, DESK, "What changed in Q3?")).unwrap();
    session.push_message(&entry("reply-1", MessageRole::Assistant, HOST, "Three sources, linked below.")).unwrap();
    host_doc.commit();
    edge.inject(&chat, HOST, host_doc.export(ExportMode::updates(&before)).unwrap());

    // Read live, with the call every chat is read with.
    let Ok(RpcReply::Stream(mut messages)) = rpc.handle(methods::WATCH_DOC_MESSAGES, json!({ "chatId": chat })).await
    else {
        panic!("the chat's messages are a stream");
    };
    let answered = tokio::time::timeout(Duration::from_secs(30), async {
        while let Some(snapshot) = messages.next().await {
            if snapshot.to_string().contains("Three sources, linked below.") {
                return true;
            }
        }
        false
    })
    .await;
    assert_eq!(answered, Ok(true), "the host's answer is read through the room");
    for watch in [methods::WATCH_QUEUE, methods::WATCH_WAITING_MESSAGES] {
        assert!(rpc.handle(watch, json!({ "chatId": chat })).await.is_ok(), "{watch}");
    }

    // What a member says of the chat goes to the team's registry.
    let renamed = value(rpc, methods::MUTATE, json!({ "op": "renameChat", "chatId": chat, "title": "Q3 sources" })).await;
    assert_eq!(renamed, json!({ "ok": true }));
    assert_eq!(edge.team.row("chats", &chat).unwrap().fields.get("title"), Some(&json!("Q3 sources")));
    value(rpc, methods::MUTATE, json!({ "op": "setChatArchived", "chatId": chat, "archived": true })).await;
    assert_eq!(edge.team.row("chats", &chat).unwrap().fields.get("archived"), Some(&json!(true)));
    value(rpc, methods::MUTATE, json!({ "op": "markChatSeen", "chatId": chat })).await;

    // Nothing of it is the person's own: not in their registry here, not at
    // the edge, and never taken for a chat this computer runs.
    assert!(core.workspace.chat(&chat).unwrap().is_none());
    assert!(core.workspace.read_chats().unwrap().iter().all(|own| own.id != chat));
    assert!(!core.doc_host.hosts(&chat), "a team's chat is never hosted by a member's engine");
    assert!(edge.registry.row("chats", &chat).is_none(), "the person's registry took a team's chat");
    assert!(edge.registry.row("agents", RESEARCH).is_none());
    assert!(edge.team.row("devices", DESK).is_none(), "the person's device was written to the team's registry");
    assert!(edge.team.sent_by(ME).iter().all(|op| op.kind == "chats" && op.id == chat));
    let own: Vec<String> = value(rpc, methods::WATCH_CHATS, json!({})).await.as_array().unwrap().iter()
        .filter_map(|own| own["id"].as_str().map(str::to_owned)).collect();
    assert!(!own.contains(&chat), "a team's chat is not among the person's chats");

    // What needs the machine the chat runs on is refused, each in words.
    let run = json!({ "chatId": chat, "command": { "kind": "run", "messageId": "m",
        "request": { "prompt": "hi", "cwd": "/", "sandbox": "danger-full-access", "access": "full-access" } } });
    assert!(refusal(rpc, methods::QUEUE_COMMAND, run).await.contains("takes messages"));
    let files = json!({ "chatId": chat, "text": "see this", "attachments": ["upload-1"] });
    assert!(refusal(rpc, methods::QUEUE_MESSAGE, files).await.contains("Files can't be sent"));
    for op in ["setChatSpace", "claimChat", "setChatConfig", "setChatAgent"] {
        let said = refusal(rpc, methods::MUTATE, json!({ "op": op, "chatId": chat, "spaceId": "s" })).await;
        assert!(said.contains("isn't a member's to say of a team's chat"), "{op}: {said}");
    }
    // Nor is one of the team's agents made an agent of the person's own.
    for change in [
        json!({ "op": "saveAgent", "agentId": RESEARCH, "agent": { "name": "Mine now" } }),
        json!({ "op": "setAgentMainChat", "agentId": RESEARCH, "chatId": chat }),
        json!({ "op": "createChat", "chatId": "own-with-theirs", "agentId": RESEARCH }),
    ] {
        let said = refusal(rpc, methods::MUTATE, change.clone()).await;
        assert!(said.contains("names one of the team's agents"), "{change}: {said}");
    }
    assert!(core.workspace.read_agents().is_empty() && core.workspace.chat("own-with-theirs").unwrap().is_none());
    for method in [methods::RUN_COMMAND, methods::REMOVE_QUEUED_MESSAGE] {
        let said = refusal(rpc, method, json!({ "chatId": chat, "id": "q", "command": "whoami" })).await;
        assert!(said.contains("team's"), "{method}: {said}");
    }
    assert!(edge.team.row("chats", &chat).unwrap().fields.get("spaceId").is_none_or(Value::is_null));
    // An agent on this computer reaches no team for the person.
    let agent = Caller::Agent { chat: Some("some-chat".into()) };
    for (method, params) in [
        (methods::GET_TEAM, json!({})),
        (methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })),
        (methods::QUEUE_MESSAGE, json!({ "chatId": chat, "text": "as the person" })),
    ] {
        let asked = with_caller(agent.clone(), rpc.handle(method, params)).await;
        assert!(asked.is_err(), "{method} passed for an agent");
    }

    // Removed from the team: said in the edge's words, and the chat closes.
    edge.team.drop_member(ME);
    until("being closed out", || matches!(team(&core).access, TeamAccess::ClosedOut { .. })).await;
    assert_eq!(team(&core).access, TeamAccess::ClosedOut { reason: LEFT_TEAM.into() });
    assert!(team(&core).agents.is_empty());
    let closed = refusal(rpc, methods::QUEUE_MESSAGE, json!({ "chatId": chat, "text": "still there?" })).await;
    assert_eq!(closed, LEFT_TEAM);
    assert_eq!(refusal(rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await, LEFT_TEAM);
    assert!(!core.doc_host.hosts(&chat), "a chat the team closed is still not this computer's");
    assert!(core.workspace.chat(&chat).unwrap().is_none());

    // The team's registry is a file of its own beside the person's store.
    core.shutdown().await;
    let store = EngineProfile::synced(dir.path(), ORG, ME).store_root().to_path_buf();
    let kept = wavex_engine::team_member::registry_file(&store, ORG);
    assert!(kept.is_file() && store.join("docs.sqlite3").is_file());
    let view = RegistryDoc::guest_from_bytes(&std::fs::read(&kept).unwrap(), DESK, ME).unwrap();
    assert!(view.read_agents().is_empty(), "what the team closed is not kept");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_engine_with_no_organization_keeps_no_team() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("device-id"), DESK).unwrap();
    let core = EngineCore::assemble_with_profile(
        EngineProfile::local(dir.path()).unwrap(),
        Arc::new(HarnessRegistry::new()),
        HarnessId::Mock,
        None,
    )
    .unwrap();
    assert!(core.team.is_none());
    let rpc = core.rpc_service();
    let rpc: &dyn RpcService = &*rpc;
    let info = value(rpc, methods::ENGINE_INFO, json!({})).await;
    let offered: Vec<&str> = info["capabilities"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(!offered.contains(&wavex_proto::capabilities::TEAM_AGENTS_V1));
    // Asked anyway, it says so; nothing else changes.
    let shown: TeamState = serde_json::from_value(value(rpc, methods::WATCH_TEAM, json!({})).await).unwrap();
    assert_eq!(shown, TeamState::default());
    assert_eq!(shown.access, TeamAccess::NoTeam);
    let none = refusal(rpc, methods::START_TEAM_CHAT, json!({ "agentId": RESEARCH })).await;
    assert!(none.starts_with("This device keeps no team"), "{none}");
    core.shutdown().await;
}
