use super::*;
use serde_json::{Value, json};
use wavex_rpc::{Caller, memory_client, with_caller};

/// Simulate the authenticated stamps added by the device room. The
/// existing room fixture deliberately leaves them off for older clients.
struct Stamped {
    inner: Arc<dyn RpcService>,
    owner: String,
    from: String,
}

#[async_trait]
impl RpcService for Stamped {
    async fn handle(&self, method: &str, params: Value) -> Result<RpcReply, RpcError> {
        let caller = Caller::Peer { runner: false, device: Some(self.from.clone()), user: Some(self.owner.clone()) };
        with_caller(caller, self.inner.handle(method, params)).await
    }
}

async fn serve(url: &str, core: &EngineCore, from: &str) -> HostRelay {
    let service = Stamped { inner: core.rpc_service(), owner: core.workspace.owner().into(), from: from.into() };
    let mut config = HostRelayConfig::new(url, &core.device_id, Arc::new(StaticToken("test".into())));
    let joined = Arc::new(tokio::sync::Notify::new());
    let ready = joined.clone();
    config.on_connected = Some(Arc::new(move || ready.notify_one()));
    let relay = HostRelay::spawn(config, Arc::new(service), Arc::new(|_| true));
    tokio::time::timeout(Duration::from_secs(8), joined.notified()).await.unwrap();
    relay
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn cloud_mutation_and_status_reach_home_but_regular_mutations_stay_here() {
    let (url, relay) = fake_device_room().await;
    let dirs = tempfile::tempdir().unwrap();
    let desktop = asker(&dirs.path().join("viewer"), &url);
    let home = assemble(&dirs.path().join("home"), "home");
    let _host = serve(&url, &home, &desktop.device_id).await;
    let mut device = device_row("home", "3", 0);
    device.capabilities.push(wavex_proto::capabilities::CLOUD_AGENTS_V1.into());
    desktop.workspace.upsert_device_row(&device);
    let client = memory_client(desktop.rpc_service());
    wait_for_link(&client, "home").await;
    let list = client.call("ListCloudAgentSessions", json!({"targetDeviceId":"home"})).await.unwrap();
    assert_eq!(list["available"], false);
    let save = json!({"op":"saveAgent","agentId":"reader","agent":{"name":"Reader","place":"cloud","homeDeviceId":"home"}});
    let refusal = client.call(methods::MUTATE, save).await.unwrap_err();
    assert!(refusal.to_string().contains("available"), "{refusal}");
    assert!(desktop.workspace.read_agents().is_empty() && home.workspace.read_agents().is_empty());

    home.workspace.save_agent("reader", &json!({"name":"Reader","place":"cloud"})).unwrap();
    home.workspace.set_agent_run_device("reader", Some("cloud-agent-reader")).unwrap();
    let edit = json!({"op":"saveAgent","agentId":"reader","agent":{"name":"Reader Two","place":"cloud","homeDeviceId":"home"}});
    let saved = client.call(methods::MUTATE, edit).await.unwrap();
    assert_eq!(saved["agent"]["runDeviceId"], "cloud-agent-reader");
    assert_eq!(home.workspace.agent("reader").unwrap().name, "Reader Two");
    assert!(desktop.workspace.read_agents().is_empty());
    client.call(methods::MUTATE, json!({"op":"saveAgent","targetDeviceId":"home","agentId":"regular","agent":{"name":"Here"}})).await.unwrap();
    assert!(desktop.workspace.agent("regular").is_some() && home.workspace.agent("regular").is_none());
    relay.abort();
    desktop.shutdown().await;
    home.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn execution_device_queue_blocks_rotation_then_new_main_keeps_its_machine() {
    let (url, relay) = fake_device_room().await;
    let dirs = tempfile::tempdir().unwrap();
    let home = asker(&dirs.path().join("home"), &url);
    let device = "cloud-agent-reader";
    home.workspace.save_agent("reader", &json!({"name":"Reader","place":"cloud"})).unwrap();
    let before = home.workspace.set_agent_run_device("reader", Some(device)).unwrap().unwrap();
    let old = before.main_chat_id.as_deref().unwrap();

    // Seed a separate execution engine with the home registry, as after a
    // sync. Its actual command/queue document is private to the second core.
    home.workspace.flush();
    let snapshot = home.doc_host.store().load_snapshot(wavex_doc::REGISTRY_DOC_ID).unwrap().unwrap();
    let dir = dirs.path().join("runner");
    let profile = wavex_engine::EngineProfile::development(&dir, home.workspace.org_id(), home.workspace.owner());
    wavex_sync::DocsStore::open(profile.store_root()).unwrap().save_snapshot(wavex_doc::REGISTRY_DOC_ID, &snapshot).unwrap();
    let runner = assemble(&dir, device);
    let handle = runner.doc_host.open(old).unwrap();
    handle.doc().push_queued(&wavex_doc::QueuedMessage::new("held", "later", "phone")).unwrap();
    let _host = serve(&url, &runner, &home.device_id).await;
    let client = memory_client(home.rpc_service());
    let ask = || client.call(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT, json!({"agentId":"reader"}));
    let err = ask().await.unwrap_err();
    assert!(err.to_string().contains("queue"), "{err}");
    assert_eq!(home.workspace.agent("reader").unwrap(), before);
    handle.doc().remove_queued("held").unwrap();
    handle.doc().push_message(&wavex_doc::SessionMessageEntry {
        id: "question".into(),
        role: wavex_doc::MessageRole::Assistant,
        parts: vec![wavex_doc::MessagePart::Input {
            parent_tool_use_id: None,
            id: "pending".into(), request_id: "pending".into(), questions: vec![], resolved: false, answers: None,
        }],
        created_at: 1, device_id: device.into(), status: Some(wavex_doc::MessageStatus::Complete),
        continuation_of: None, duration_ms: None,
    }).unwrap();
    let err = ask().await.unwrap_err();
    assert!(err.to_string().contains("waiting for your answer"), "{err}");
    assert_eq!(home.workspace.agent("reader").unwrap(), before);
    assert!(handle.doc().resolve_input("pending", &[]).unwrap());
    let rotated = ask().await.unwrap();
    assert_eq!(rotated["previousChatId"], old);
    let main = rotated["mainChatId"].as_str().unwrap();
    assert_ne!(main, old);
    assert_eq!(home.workspace.chat(main).unwrap().unwrap().device_id, device);
    assert_eq!(home.workspace.agent("reader").unwrap().run_device(), device);
    assert!(home.workspace.chat(old).unwrap().unwrap().archived);
    relay.abort();
    runner.shutdown().await;
    home.shutdown().await;
}
