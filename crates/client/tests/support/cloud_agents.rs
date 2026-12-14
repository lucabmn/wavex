use super::*;

const HOME: &str = "dev-mac";
const CAP: &str = "cloud-agents-v1";
const ID: &str = "6270df20-b2f6-4f4a-af09-db874ed7e836";
const MACHINE: &str = "cloud-agent-392bae47-6207-4e31-885c-8c37d718b985";

fn row(machine: Option<&str>) -> wavex_proto::Agent {
    serde_json::from_value(json!({
        "id": ID, "name":"Ada", "place":"cloud", "homeDeviceId": HOME, "runDeviceId":machine,
        "mainChatId":machine.map(|_| "main"), "createdAt": Utc::now()
    })).unwrap()
}

async fn sync(mac: &Computer, client: &Client, machine: Option<&str>) {
    mac.doc.lock().unwrap().save_agent(row(machine)).unwrap();
    mac.registry.nudge();
    until("cloud row", 8, || client.workspace().agents.agent(ID).is_some_and(|a| a.run_device_id == machine.unwrap_or(""))).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cloud_machine_cannot_be_used_as_an_unassigned_host() {
    let edge = MockEdge::start().await;
    let mac = Computer::start(&edge, HOME, &[AGENTS, CAP]).await;
    let _machine = Computer::start(&edge, MACHINE, &[AGENTS]).await;
    let dir = tempfile::tempdir().unwrap();
    let client = phone(edge.edge_url(), dir.path());
    known(&client, &[HOME, MACHINE]).await;
    let new = client.create_session(wavex_client::NewSession {
        target: wavex_client::SessionTarget::Projectless { device_id: MACHINE.into() },
        config: None, branch: None, cwd: None, title: None,
    });
    let local = client.save_agent(None, &draft("Ada", MACHINE, AgentPlace::Host));
    let chat: wavex_proto::Chat = serde_json::from_value(json!({
        "id":"orphan", "deviceId":MACHINE, "createdAt":Utc::now(), "archived":false
    })).unwrap();
    mac.doc.lock().unwrap().upsert_chat(&chat).unwrap();
    mac.registry.nudge();
    until("orphan chat", 5, || client.workspace().session("orphan").is_some()).await;
    let send = client.open_session("orphan").unwrap().send(wavex_client::SendRequest::text("Test"));
    assert!(new.is_err() && local.is_err() && send.is_err(), "{new:?} {local:?} {send:?}");
    assert!(!client.workspace().device(MACHINE).unwrap().is_execution_host);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cloud_registry_shortcuts_are_closed() {
    let edge = MockEdge::start().await;
    let mac = Computer::start(&edge, HOME, &[AGENTS, CAP]).await;
    let dir = tempfile::tempdir().unwrap();
    let client = phone(edge.edge_url(), dir.path());
    known(&client, &[HOME]).await;
    sync(&mac, &client, None).await;
    assert!(client.create_agent_task(ID, None).is_err());
    let save = client.save_agent(Some(ID), &draft("Moved", HOME, AgentPlace::Cloud));
    let archive = client.set_agent_archived(ID, true);
    let restore = client.set_agent_archived(ID, false);
    let delete = client.delete_agent(ID);
    assert!(save.is_err() && archive.is_err() && restore.is_err() && delete.is_err(),
        "{save:?} {archive:?} {restore:?} {delete:?}");
    assert_eq!(client.workspace().agents.agent(ID).unwrap().name, "Ada");
    sync(&mac, &client, Some("cloud-agent-bad")).await;
    assert!(client.create_agent_task(ID, None).is_err());
    assert!(client.workspace().agents.agent(ID).unwrap().main_chat_id.is_none());
    assert!(client.archive_and_continue_main_chat(ID).await.is_err());
    let task_owner = client.save_agent(None, &draft("Local", HOME, AgentPlace::Host)).unwrap();
    let chat = client.create_agent_task(&task_owner, None).unwrap();
    heard(&mac, &chat, |_| true).await;
    {
        let mut doc = mac.doc.lock().unwrap();
        doc.set_chat_agent(&chat, Some(ID)).unwrap();
        doc.set_agent_main_chat(ID, Some(&chat));
    }
    mac.registry.nudge();
    until("stale task", 5, || client.workspace().agents.agent(&task_owner).unwrap().tasks.is_empty()).await;
    let send = client.open_session(&chat).unwrap().send(wavex_client::SendRequest {
        text: "Test".into(), ..Default::default()
    });
    assert!(matches!(send, Err(wavex_client::ClientError::InvalidArgument(_))), "{send:?}");
}

fn list(engine: &Engine, sessions: Value) {
    engine.answers(methods::LIST_CLOUD_AGENT_SESSIONS, Ok(json!({"available":true, "sessions":sessions})));
}

fn ready(edge: &MockEdge, engine: &Engine) {
    edge.personal_reply("GET /cloud/org-1", 200, json!({
        "available":true,"agentSessions":true,"state":"ready","deviceId":"cloud-account",
        "machine":"small","machines":[{"id":"small","name":"Small","creditMultiplier":1}]
    }));
    edge.personal_reply("GET /cloud/org-1/models", 200, json!({"models":{"codex":[{"id":"nova","label":"Nova"}]}}));
    list(engine, json!([]));
}

fn session(state: &str) -> Value {
    json!({"agentId":ID, "deviceId":MACHINE, "state":state})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cloud_offer_cannot_finish_a_paid_save_after_disconnect() {
    let edge = MockEdge::start().await;
    let mac = Computer::start(&edge, HOME, &[AGENTS, CAP]).await;
    let engine = Engine::new();
    let _relay = serve(&edge, HOME, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(edge.edge_url(), dir.path());
    online(&edge, &client, HOME).await;
    ready(&edge, &engine);
    let offer = client.cloud_agent_offer(HOME).await.unwrap();
    let hold = Arc::new(tokio::sync::Notify::new());
    *engine.hold_cloud_list.lock().unwrap() = Some(hold.clone());
    let d = draft("Nova", HOME, AgentPlace::Cloud);
    let (result, _) = tokio::join!(
        client.save_cloud_agent(ID, &d, true, Some(&offer.cost)),
        async {
            until("home checking again", 5, || engine.calls().len() == 2).await;
            mac.away();
            until("home offline", 5, || !client.cloud_agent_home(HOME)).await;
            hold.notify_one();
        }
    );
    assert!(result.is_err());
    assert!(engine.calls().iter().all(|(m, _)| m == methods::LIST_CLOUD_AGENT_SESSIONS));
    assert!(client.workspace().agents.agent(ID).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cloud_offer_is_live_personal_and_read_only_and_creation_reuses_the_id() {
    let edge = MockEdge::start().await;
    let mac = Computer::start(&edge, HOME, &[AGENTS, CAP]).await;
    let _old = Computer::start(&edge, "old", &[AGENTS]).await;
    let _server = Computer::start(&edge, "srv-rack", &[AGENTS, CAP]).await;
    let engine = Engine::new();
    let _relay = serve(&edge, HOME, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(edge.edge_url(), dir.path());
    known(&client, &[HOME, "old", "srv-rack"]).await;
    online(&edge, &client, HOME).await;
    for id in ["old", "srv-rack"] {
        assert!(!client.cloud_agent_home(id));
        assert!(client.cloud_agent_offer(id).await.is_err());
    }
    assert!(client.cloud_agent_home(HOME));
    assert!(edge.personal_calls().is_empty());
    edge.personal_reply("GET /cloud/org-1", 200, json!({"available":true,"agentSessions":true,"state":"off"}));
    assert!(client.cloud_agent_offer(HOME).await.is_err());
    ready(&edge, &engine);
    let offer = client.cloud_agent_offer(HOME).await.unwrap();
    assert!(offer.cost.contains("1 credit per minute"));
    assert_eq!(offer.models[0].id, "nova");
    assert_eq!(engine.calls(), [(methods::LIST_CLOUD_AGENT_SESSIONS.into(), json!({"targetDeviceId":HOME}))]);
    let mut d = draft("Nova", HOME, AgentPlace::Cloud);
    assert!(client.save_cloud_agent(ID, &d, true, None).await.is_err());
    let cost = Some(offer.cost.as_str());
    d.config = Some(serde_json::from_value(json!({"harness":"codex","model":"local","sandbox":"workspace-write"})).unwrap());
    assert!(client.save_cloud_agent(ID, &d, true, cost).await.is_err());
    d.config.as_mut().unwrap().model = Some("nova".into());
    edge.personal_reply("GET /cloud/org-1/models", 200, json!({"models":{}}));
    assert!(client.save_cloud_agent(ID, &d, true, cost).await.is_err());
    ready(&edge, &engine);
    engine.answers(methods::MUTATE, Err(RpcError::Failed("Reply lost".into())));
    assert!(client.save_cloud_agent(ID, &d, true, cost).await.is_err());
    engine.answers(methods::MUTATE, Ok(json!({"ok":true,"agent":row(Some(MACHINE))})));
    let saved = client.save_cloud_agent(ID, &d, true, cost).await.unwrap();
    assert_eq!(saved.run_device_id.as_deref(), Some(MACHINE));
    assert_eq!(saved.main_chat_id.as_deref(), Some("main"));
    let changes: Vec<_> = engine.calls().into_iter().filter(|(m, _)| m == methods::MUTATE).collect();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0], changes[1]);
    let p = &changes[0].1;
    assert_eq!(p["agentId"], ID);
    assert_eq!(p["op"], "saveAgent");
    assert_eq!(p["targetDeviceId"], HOME);
    assert_eq!(p["agent"]["homeDeviceId"], HOME);
    assert_eq!(p["agent"]["place"], "cloud");
    assert_eq!(p["agent"]["name"], "Nova");
    for key in ["runDeviceId", "mainChatId", "repo", "reach"] { assert!(p["agent"].get(key).is_none()); }
    assert!(client.workspace().agents.agent(ID).is_none());
    assert!(edge.personal_calls().iter().all(|c| c.starts_with("GET ")));
    engine.answers(methods::MUTATE, Ok(json!({"ok":true,"agent":row(Some("cloud-agent-bad"))})));
    assert!(client.save_cloud_agent(ID, &d, true, cost).await.is_err());
    engine.answers(methods::MUTATE, Ok(json!({"ok":true,"agent":row(None)})));
    assert!(client.save_cloud_agent(ID, &d, true, cost).await.is_err());
    mac.away();
    until("offline", 5, || !client.workspace().device(HOME).unwrap().online).await;
    assert!(!client.cloud_agent_home(HOME));
    assert!(client.cloud_agent_offer(HOME).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cloud_lifecycle_uses_the_home_and_keeps_failed_archive_retryable() {
    let edge = MockEdge::start().await;
    let mac = Computer::start(&edge, HOME, &[AGENTS, CAP]).await;
    let engine = Engine::new();
    let _relay = serve(&edge, HOME, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(edge.edge_url(), dir.path());
    online(&edge, &client, HOME).await;
    sync(&mac, &client, Some(MACHINE)).await;
    ready(&edge, &engine);
    let task = client.create_agent_task(ID, None).unwrap();
    let chat = heard(&mac, &task, |_| true).await;
    assert_eq!(chat.device_id, MACHINE);
    assert!(chat.space_id.is_none());
    list(&engine, json!([session("ready")]));
    engine.answers(methods::MUTATE, Ok(json!({"ok":true,"agent":row(Some(MACHINE))})));
    let mut d = draft("Ada", HOME, AgentPlace::Cloud);
    d.allowed_integrations = Some(vec!["mail".into()]);
    assert!(client.save_cloud_agent(ID, &d, false, None).await.is_err());
    d.allowed_integrations = None;
    client.save_cloud_agent(ID, &d, false, None).await.unwrap();
    let save = engine.calls().pop().unwrap().1;
    for field in ["place","homeDeviceId","runDeviceId"] { assert!(save["agent"].get(field).is_none()); }
    assert_eq!(save["requireCloudAgent"], true);
    assert!(client.change_cloud_agent("other", ID, Some(true)).await.is_err());
    engine.answers(methods::MUTATE, Err(RpcError::Failed("Wait for sleep".into())));
    assert!(client.change_cloud_agent(HOME, ID, Some(true)).await.is_err());
    assert!(!client.workspace().agents.agent(ID).unwrap().archived);
    engine.answers(methods::MUTATE, Ok(json!({"ok":true})));
    for archived in [Some(true), Some(false), None] {
        client.change_cloud_agent(HOME, ID, archived).await.unwrap();
        let mut p = json!({"targetDeviceId":HOME,"agentId":ID,"requireCloudAgent":true,"op":"deleteAgent"});
        if let Some(flag) = archived {
            p["op"] = json!("setAgentArchived");
            p["archived"] = json!(flag);
        }
        assert_eq!(engine.calls().pop().unwrap(), (methods::MUTATE.to_owned(), p));
    }
    assert!(client.workspace().agents.agent(ID).is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cloud_consent_does_not_survive_losing_the_assignment_during_the_second_read() {
    let edge = MockEdge::start().await;
    let mac = Computer::start(&edge, HOME, &[AGENTS, CAP]).await;
    let engine = Engine::new();
    let _relay = serve(&edge, HOME, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(edge.edge_url(), dir.path());
    online(&edge, &client, HOME).await;
    sync(&mac, &client, Some(MACHINE)).await;
    list(&engine, json!([session("data_expired")]));
    let shown = client.cloud_agent_machines(HOME).await.unwrap().remove(0);
    let hold = Arc::new(tokio::sync::Notify::new());
    *engine.hold_cloud_list.lock().unwrap() = Some(hold.clone());
    engine.answers(methods::CLOUD_AGENT_ACTION, Ok(session("provisioning")));
    let (result, _) = tokio::join!(
        client.cloud_agent_action(HOME, ID, &shown.device_id, shown.command.unwrap()),
        async {
            until("home checking again", 5, || engine.calls().len() == 2).await;
            sync(&mac, &client, None).await;
            hold.notify_one();
        }
    );
    assert!(result.is_err());
    assert!(engine.calls().iter().all(|(m, _)| m == methods::LIST_CLOUD_AGENT_SESSIONS));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cloud_actions_require_matching_machine_state_and_separate_consent() {
    use wavex_client::CloudCommand::*;
    let edge = MockEdge::start().await;
    let mac = Computer::start(&edge, HOME, &[AGENTS, CAP]).await;
    let engine = Engine::new();
    let _relay = serve(&edge, HOME, &engine);
    let dir = tempfile::tempdir().unwrap();
    let client = phone(edge.edge_url(), dir.path());
    online(&edge, &client, HOME).await;
    sync(&mac, &client, None).await;
    engine.answers(methods::LIST_CLOUD_AGENT_SESSIONS, Ok(json!({"available":true})));
    assert!(client.cloud_agent_action(HOME, ID, "", SetUp).await.is_err());
    list(&engine, json!([]));
    assert!(client.cloud_agent_action(HOME, ID, "", Retry).await.is_err());
    list(&engine, json!([session("data_expired")]));
    assert!(client.cloud_agent_action(HOME, ID, "", SetUp).await.is_err());
    assert!(engine.calls().iter().all(|(m, _)| m == methods::LIST_CLOUD_AGENT_SESSIONS));
    list(&engine, json!([]));
    engine.answers(methods::CLOUD_AGENT_ACTION, Ok(session("data_expired")));
    let found = client.cloud_agent_action(HOME, ID, "", SetUp).await.unwrap();
    assert_eq!(found.command, Some(StartFresh));
    let setup = engine.calls().pop().unwrap();
    sync(&mac, &client, Some(MACHINE)).await;
    list(&engine, json!([session("data_expired")]));
    assert!(client.cloud_agent_action(HOME, ID, MACHINE, Retry).await.is_err());
    list(&engine, json!([session("stopping")]));
    assert_eq!(client.cloud_agent_machines(HOME).await.unwrap()[0].command, None);
    list(&engine, json!([session("error")]));
    let shown = client.cloud_agent_machines(HOME).await.unwrap().remove(0);
    assert_eq!(shown.command, Some(Retry));
    list(&engine, json!([session("data_expired")]));
    assert!(client.cloud_agent_action(HOME, ID, &shown.device_id, shown.command.unwrap()).await.is_err());
    let mut other = session("data_expired");
    other["deviceId"] = json!(format!("cloud-agent-{ID}"));
    list(&engine, json!([other]));
    assert!(client.cloud_agent_action(HOME, ID, MACHINE, StartFresh).await.is_err());
    assert_eq!(engine.calls().iter().filter(|(m, _)| m == methods::CLOUD_AGENT_ACTION).count(), 1);
    let mut actual = vec![setup];
    let mut expected = vec![(methods::CLOUD_AGENT_ACTION.to_owned(),
        json!({"targetDeviceId":HOME,"agentId":ID,"action":"setup"}))];
    for (state, command, action) in [("data_expired", StartFresh, "fresh"), ("ready", Sleep, "sleep"),
        ("sleeping", Wake, "wake"), ("error", Retry, "retry")] {
        list(&engine, json!([session(state)]));
        engine.answers(methods::CLOUD_AGENT_ACTION, Ok(session("ready")));
        client.cloud_agent_action(HOME, ID, MACHINE, command).await.unwrap();
        actual.push(engine.calls().pop().unwrap());
        expected.push((methods::CLOUD_AGENT_ACTION.into(),
            json!({"targetDeviceId":HOME,"agentId":ID,"action":action,"expectedDeviceId":MACHINE})));
    }
    assert_eq!(actual, expected);
    for (key, value) in [("deviceId", json!("cloud-agent-no")), ("deviceId", json!(format!("cloud-agent-{ID}"))),
        ("wakeBlocked",json!({"reason":"disk"})), ("reach", json!("devices"))] {
        let mut wrong = session("sleeping");
        wrong[key] = value;
        list(&engine, json!([wrong]));
        assert!(client.cloud_agent_action(HOME, ID, MACHINE, Wake).await.is_err());
    }
    list(&engine, json!([session("ready")]));
    mac.doc.lock().unwrap().set_agent_archived(ID, true);
    mac.registry.nudge();
    until("archived", 5, || client.workspace().agents.archived.iter().any(|a| a.id == ID)).await;
    assert_eq!(client.cloud_agent_machines(HOME).await.unwrap()[0].command, Some(Sleep));
    list(&engine, json!([session("sleeping")]));
    assert!(client.cloud_agent_action(HOME, ID, MACHINE, Wake).await.is_err());
    client.shutdown();
    assert!(client.cloud_agent_action(HOME, ID, MACHINE, Sleep).await.is_err());
}
