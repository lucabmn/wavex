use std::sync::Arc;

use serde_json::{Value, json};
use wavex_rpc::{Caller, RpcReply, RpcService, methods, with_caller};

use crate::EngineCore;

fn holder() -> (tempfile::TempDir, EngineCore) {
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(crate::default_registry()), crate::HarnessId::Mock, None).unwrap();
    (dir, core)
}

fn phone(core: &EngineCore) -> Caller {
    Caller::Peer { device: None, user: Some(core.workspace.owner().to_owned()), runner: false }
}

#[tokio::test]
async fn review_capability_requires_both_request_stores_and_the_owner() {
    let (_dir, core) = holder();
    async fn supports(rpc: &super::EngineRpc) -> bool {
        let RpcReply::Value(reply) = rpc.handle(methods::ENGINE_INFO, json!({})).await.unwrap() else { panic!() };
        reply["capabilities"].as_array().unwrap().iter().any(|c| c == wavex_proto::capabilities::REQUEST_REVIEW_V1)
    }
    let mut rpc = core.rpc_service();
    assert!(supports(&rpc).await);
    assert!(with_caller(Caller::Peer { runner: true, device: None, user: Some(core.workspace.owner().into()) },
        rpc.handle(methods::ENGINE_INFO, json!({}))).await.is_err());
    assert!(!with_caller(Caller::Peer { runner: false, device: None, user: Some("other".into()) },
        supports(&rpc)).await);
    Arc::get_mut(&mut rpc).unwrap().agent_requests = None;
    assert!(!supports(&rpc).await);
    let mut rpc = core.rpc_service();
    Arc::get_mut(&mut rpc).unwrap().mcp_servers = None;
    assert!(!supports(&rpc).await);
    core.shutdown().await;
}

async fn read(core: &EngineCore, kind: &str, id: &str) -> Value {
    let rpc = core.rpc_service();
    let RpcReply::Value(result) = with_caller(phone(core), rpc.handle("ReviewRequest", json!({"id":id,"kind":kind})))
        .await.unwrap() else { panic!("expected review") };
    assert_eq!(result["requests"][0]["id"], id);
    assert!(!result["revision"].as_str().unwrap().is_empty());
    result
}

async fn ask(core: &EngineCore, change: Value, chat: Option<&str>) -> String {
    let RpcReply::Value(result) = core.rpc_service().handle(methods::REQUEST_AGENT_CHANGE,
        json!({"change":change,"chatId":chat})).await.unwrap() else { panic!("expected request") };
    result["request"]["id"].as_str().unwrap().into()
}

#[tokio::test]
async fn incomplete_local_server_cannot_be_enabled_or_granted_by_review() {
    let dir = tempfile::tempdir().unwrap();
    // A readable older store may have a server id and name but no command.
    std::fs::write(dir.path().join("mcp-local-servers.json"), json!({
        "version":1,"servers":[{"id":"docs","name":"Docs","transport":"stdio","enabled":false}]
    }).to_string()).unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(crate::default_registry()), crate::HarnessId::Mock, None).unwrap();
    let rpc = core.rpc_service();
    let _window = rpc.handle(methods::WATCH_MCP_SERVERS, json!({})).await.unwrap();
    let RpcReply::Value(enable) = rpc.handle(methods::REQUEST_MCP_CHANGE, json!({
        "action":"setEnabled","server":"docs","enabled":true
    })).await.unwrap() else { panic!() };
    core.workspace.save_agent("reader", &json!({"name":"Reader","allowedServers":[]})).unwrap();
    let grant = ask(&core, json!({"kind":"allowMcpServer","agentId":"reader","serverId":"docs"}), None).await;
    for (kind, id) in [("mcp", enable["id"].as_str().unwrap()), ("agent", grant.as_str())] {
        let RpcReply::Value(review) = rpc.handle(methods::REVIEW_REQUEST, json!({"kind":kind,"id":id}))
            .await.unwrap() else { panic!() };
        assert_eq!(review["canApprove"], false, "{kind}");
        let resolve = |approve: bool| rpc.handle(methods::RESOLVE_REVIEWED_REQUEST, json!({
            "kind":kind,"id":id,"approve":approve,"expectedRevision":review["revision"]
        }));
        assert!(resolve(true).await.is_err());
        resolve(false).await.unwrap();
    }
    assert!(!core.mcp_servers.snapshot().servers[0].enabled);
    assert!(core.workspace.agent("reader").unwrap().allowed_servers.unwrap().is_empty());
    core.shutdown().await;
}

#[tokio::test]
async fn review_capability_does_not_authorize_an_incomplete_local_server_card() {
    let (_dir, core) = holder();
    let rpc = core.rpc_service();
    let _window = rpc.handle(methods::WATCH_MCP_SERVERS, json!({})).await.unwrap();
    let RpcReply::Value(add) = rpc.handle(methods::REQUEST_MCP_CHANGE, json!({
        "action":"add","name":"Docs","url":"https://docs.invalid/mcp","args":["ignored"]
    })).await.unwrap() else { panic!() };
    let id = &add["id"];
    let RpcReply::Value(review) = rpc.handle(methods::REVIEW_REQUEST, json!({"kind":"mcp","id":id}))
        .await.unwrap() else { panic!() };
    assert_eq!(review["canApprove"], false);
    let resolve = |approve: bool| rpc.handle(methods::RESOLVE_REVIEWED_REQUEST, json!({
        "kind":"mcp","id":id,"approve":approve,"expectedRevision":review["revision"]
    }));
    assert!(resolve(true).await.is_err());
    let RpcReply::Value(done) = resolve(false).await.unwrap() else { panic!() };
    assert_eq!(done["status"], "declined");
    assert!(core.mcp_servers.snapshot().servers.is_empty());
    core.shutdown().await;
}

#[tokio::test]
async fn local_review_allows_a_complete_command_but_not_a_vault_write() {
    use crate::mcp_servers::vault_client::{LaptopDeviceKey, VaultClient, VaultDeviceSigner};

    let (dir, mut core) = holder();
    let ws = &core.workspace;
    let profile = crate::EngineProfile::development(dir.path(), ws.org_id(), ws.owner());
    // with_vault_client does not start a refresh loop. No network is needed.
    let vault = VaultClient::new("https://vault.invalid", ws.org_id(), ws.owner(),
        Arc::new(wavex_rpc::StaticToken("test".into())),
        VaultDeviceSigner::Laptop(Arc::new(LaptopDeviceKey::new(dir.path(), &core.device_id))),
        reqwest::Client::new());
    core.mcp_servers = crate::McpServers::with_vault_client(&profile, dir.path(), &core.device_id, Some(Arc::new(vault)));
    let rpc = core.rpc_service();
    let _window = rpc.handle(methods::WATCH_MCP_SERVERS, json!({})).await.unwrap();
    for (change, local) in [
        (json!({"action":"add","name":"Remote","url":"https://docs.invalid/mcp"}), false),
        (json!({"action":"add","name":"Docs","command":"dummy","args":["read"]}), true),
    ] {
        let RpcReply::Value(add) = rpc.handle(methods::REQUEST_MCP_CHANGE, change).await.unwrap() else { panic!() };
        let id = &add["id"];
        let RpcReply::Value(review) = rpc.handle(methods::REVIEW_REQUEST, json!({"kind":"mcp","id":id}))
            .await.unwrap() else { panic!() };
        assert_eq!(review["canApprove"], local);
        let resolve = |approve: bool| rpc.handle(methods::RESOLVE_REVIEWED_REQUEST, json!({
            "kind":"mcp","id":id,"approve":approve,"expectedRevision":review["revision"]
        }));
        if !local {
            assert!(resolve(true).await.is_err());
        }
        resolve(local).await.unwrap();
    }
    let snapshot = core.mcp_servers.snapshot();
    assert_eq!(snapshot.servers.len(), 1);
    assert_eq!(snapshot.servers[0].args, ["read"]);
    core.shutdown().await;
}

#[tokio::test]
async fn revision_binds_the_target_through_the_last_read_and_answers_only_once() {
    let (_dir, core) = holder();
    let rpc = core.rpc_service();
    let ws = &core.workspace;
    ws.save_agent("reader", &json!({"name":"Reader"})).unwrap();
    let id = ask(&core, json!({"kind":"update","agentId":"reader","patch":{"instructions":"Check docs"}}), None).await;
    let review = read(&core, "agent", &id).await;
    let second = read(&core, "agent", &id).await;
    assert_eq!(review["revision"], second["revision"]);
    let mut params = json!({"id":id,"kind":"agent","approve":true});
    for value in [None, Some(Value::Null), Some(json!("")), Some(json!("invented")), Some(json!(1))] {
        if let Some(value) = value { params["expectedRevision"] = value; }
        assert!(with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", params.clone())).await.is_err());
    }
    params["expectedRevision"] = second["revision"].clone();
    assert!(rpc.handle(methods::RESOLVE_AGENT_REQUEST, params.clone()).await.is_err());
    let mut forged = params.clone();
    forged["agentId"] = json!("elsewhere");
    assert!(with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", forged)).await.is_err());
    for who in [Caller::Agent { chat: None }, Caller::peer(None),
        Caller::Peer { device: None, user: Some("other".into()), runner: false },
        Caller::Peer { device: None, user: Some(ws.owner().into()), runner: true }] {
        assert!(with_caller(who.clone(), rpc.handle("ReviewRequest", json!({"kind":"agent","id":id}))).await.is_err());
        assert!(with_caller(who, rpc.handle("ResolveReviewedRequest", params.clone())).await.is_err());
    }
    ws.save_agent("reader", &json!({"instructions":"New instructions"})).unwrap();
    assert!(with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", params.clone())).await.is_err());
    assert_eq!(ws.agent("reader").unwrap().instructions, "New instructions");
    assert_eq!(core.agent_requests.get(&id).unwrap().status, wavex_proto::AgentRequestStatus::Pending);
    params["expectedRevision"] = read(&core, "agent", &id).await["revision"].clone();
    let resolve = || with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", params.clone()));
    let (a,b) = tokio::join!(resolve(), resolve());
    assert_ne!(a.is_ok(), b.is_ok());
    assert_eq!(ws.agent("reader").unwrap().instructions, "Check docs");
    core.shutdown().await;
}

#[tokio::test]
async fn revision_rechecks_acl_and_chat_assignment_before_deleting() {
    let (_dir, core) = holder();
    let rpc = core.rpc_service();
    let ws = &core.workspace;
    let chat = ws.save_agent("writer", &json!({"name":"Writer"})).unwrap().main_chat_id.unwrap();
    ws.save_agent("reader", &json!({"name":"Reader"})).unwrap();
    let id = ask(&core, json!({"kind":"delete","agentId":"reader"}), Some(&chat)).await;
    let params = |review: Value| json!({"id":id,"kind":"agent","approve":true,"expectedRevision":review["revision"]});
    let first = params(read(&core, "agent", &id).await);
    ws.set_chat_needs(&chat, Some("A note")).unwrap();
    ws.mark_chat_seen(&chat, chrono::Utc::now()).unwrap();
    assert_eq!(first, params(read(&core, "agent", &id).await));
    ws.save_agent("reader", &json!({"allowedServers":["docs"]})).unwrap();
    assert!(with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", first)).await.is_err());
    let second = params(read(&core, "agent", &id).await);
    ws.bind_cloud_side_chat(&chat, "reader").unwrap();
    assert!(with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", second)).await.is_err());
    assert_eq!(read(&core, "agent", &id).await["canApprove"], false);
    assert!(ws.agent("reader").is_some());
    assert_eq!(core.agent_requests.get(&id).unwrap().status, wavex_proto::AgentRequestStatus::Pending);
    core.shutdown().await;
}

#[tokio::test]
async fn revision_binds_hidden_arguments_and_alias_and_does_not_disclose_them() {
    let (_dir, core) = holder();
    let rpc = core.rpc_service();
    let _window = rpc.handle(methods::WATCH_MCP_SERVERS, json!({})).await.unwrap();
    let upsert = |id: &str, name: &str, argument: &str| rpc.handle(methods::UPSERT_MCP_SERVER,
        json!({"id":id,"name":name,"transport":"stdio","command":"dummy","args":[argument],"authKind":"none"}));
    upsert("one", "Docs", "hidden-a").await.unwrap();
    let RpcReply::Value(asked) = rpc.handle(methods::REQUEST_MCP_CHANGE,
        json!({"action":"setEnabled","server":"mcp:docs","enabled":false})).await.unwrap() else { panic!() };
    let id = asked["id"].as_str().unwrap();
    let params = |review: Value| json!({"id":id,"kind":"mcp","approve":true,"expectedRevision":review["revision"]});
    let first = read(&core, "mcp", id).await;
    assert!(!first.to_string().contains("hidden-a"));
    assert_eq!(first["revision"], read(&core, "mcp", id).await["revision"]);
    assert!(rpc.handle(methods::RESOLVE_MCP_REQUEST, params(first.clone())).await.is_err());
    for bad in [
        json!({"kind":"mcp","id":id,"approve":true}),
        json!({"kind":"mcp","id":id,"approve":true,"expectedRevision":"bogus"}),
        json!({"kind":"mcp","id":id,"approve":true,"expectedRevision":first["revision"],"server":"elsewhere"}),
        json!({"kind":"agent","id":id,"approve":true,"expectedRevision":first["revision"]}),
    ] {
        assert!(with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", bad)).await.is_err());
    }
    upsert("one", "Docs", "hidden-b").await.unwrap();
    assert!(with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", params(first))).await.is_err());
    let next = read(&core, "mcp", id).await;
    upsert("docs", "Other", "hidden-c").await.unwrap();
    assert!(with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", params(next))).await.is_err());
    assert!(core.mcp_servers.snapshot().servers.iter().all(|s| s.enabled));
    assert_eq!(core.mcp_servers.get_request(id).unwrap().status, wavex_proto::McpRequestStatus::Pending);
    let last = params(read(&core, "mcp", id).await);
    with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", last.clone())).await.unwrap();
    assert!(with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", last)).await.is_err());
    assert!(!core.mcp_servers.snapshot().servers.iter().find(|s| s.id == "docs").unwrap().enabled);
    core.shutdown().await;
}

#[derive(Default)]
struct Catalog {
    edge: crate::integrations::FakeEdge,
    delay: std::sync::atomic::AtomicBool,
    resume: tokio::sync::Notify,
}

#[async_trait::async_trait]
impl crate::integrations::IntegrationsEdge for Catalog {
    async fn list(&self) -> Result<wavex_proto::IntegrationsState, String> {
        if self.delay.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.resume.notified().await;
        }
        self.edge.list().await
    }
    async fn connect(&self, _: &str) -> Result<Value, String> { unreachable!() }
    async fn disconnect(&self, _: &str) -> Result<(), String> { unreachable!() }
    async fn tools(&self, _: &str) -> Result<Vec<wavex_proto::IntegrationTool>, String> { unreachable!() }
    async fn call(&self, _: &str, _: &str, _: &serde_json::Map<String, Value>, _: bool) -> Result<Value, String> {
        unreachable!()
    }
}

#[tokio::test]
async fn revision_binds_the_app_and_rechecks_after_an_await_without_losing_an_acl_edit() {
    let (dir, mut core) = holder();
    let catalog = Arc::new(Catalog::default());
    core.integrations = crate::integrations::Integrations::open(dir.path(), catalog.clone());
    let rpc = core.rpc_service();
    let ws = &core.workspace;
    ws.save_agent("reader", &json!({"name":"Reader","allowedIntegrations":[]})).unwrap();
    let id = ask(&core, json!({"kind":"allowIntegration","agentId":"reader","integration":"outlook"}), None).await;
    let answer = |review: Value| with_caller(phone(&core), rpc.handle("ResolveReviewedRequest",
        json!({"kind":"agent","id":id,"approve":true,"expectedRevision":review["revision"]})));
    let first = read(&core, "agent", &id).await;
    assert!(!first.to_string().contains("ca_outlook"));
    catalog.edge.connected.lock().unwrap().clear();
    assert!(answer(first).await.is_err());
    let second = read(&core, "agent", &id).await;
    *catalog.edge.down.lock().unwrap() = Some("offline".into());
    assert!(answer(second).await.is_err());
    *catalog.edge.down.lock().unwrap() = None;
    let third = read(&core, "agent", &id).await;
    catalog.delay.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut resolving = Box::pin(answer(third));
    assert!(futures::poll!(&mut resolving).is_pending());
    ws.save_agent("reader", &json!({"allowedIntegrations":["sharepoint"]})).unwrap();
    catalog.resume.notify_one();
    assert!(resolving.await.is_err());
    assert_eq!(core.agent_requests.get(&id).unwrap().status, wavex_proto::AgentRequestStatus::Pending);
    assert_eq!(ws.agent("reader").unwrap().allowed_integrations.unwrap(), ["sharepoint"]);
    answer(read(&core, "agent", &id).await).await.unwrap();
    let saved = ws.agent("reader").unwrap().allowed_integrations.unwrap();
    assert!(saved.contains(&"sharepoint".into()) && saved.contains(&"outlook".into()));
    core.shutdown().await;
}

#[tokio::test]
async fn revision_does_not_authorize_another_request_or_a_redacted_grant() {
    let (_dir, core) = holder();
    let rpc = core.rpc_service();
    let ws = &core.workspace;
    ws.save_agent("reader", &json!({"name":"Reader","allowedServers":[]})).unwrap();
    rpc.handle(methods::UPSERT_MCP_SERVER, json!({"id":"docs","name":"Docs","transport":"stdio",
        "command":"dummy","args":["private-argument"],"authKind":"none"})).await.unwrap();
    let id = ask(&core, json!({"kind":"allowMcpServer","agentId":"reader","serverId":"docs"}), None).await;
    let fresh = read(&core, "agent", &id).await;
    assert!(!fresh.to_string().contains("private-argument"));
    assert_eq!(fresh["canApprove"], false);
    let mut params = json!({"kind":"agent","id":id,"approve":true,"expectedRevision":fresh["revision"]});
    assert!(with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", params.clone())).await.is_err());
    assert!(ws.agent("reader").unwrap().allowed_servers.unwrap().is_empty());
    let create = ask(&core, json!({"kind":"create","patch":{"name":"Editor"}}), None).await;
    params["id"] = json!(create);
    assert!(with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", params.clone())).await.is_err());
    params["expectedRevision"] = read(&core, "agent", &create).await["revision"].clone();
    with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", params)).await.unwrap();
    let agent = core.agent_requests.get(&create).unwrap().agent_id.unwrap();
    assert!(ws.agent(&agent).unwrap().main_chat_id.is_some());
    let decline = json!({"kind":"agent","id":id,"approve":false,"expectedRevision":fresh["revision"]});
    with_caller(phone(&core), rpc.handle("ResolveReviewedRequest", decline)).await.unwrap();
    assert_eq!(core.agent_requests.get(&id).unwrap().status, wavex_proto::AgentRequestStatus::Declined);
    core.shutdown().await;
}

#[tokio::test]
async fn revision_binds_add_placement_and_private_environment_even_with_the_same_public_view() {
    let (_dir, core) = holder();
    let rpc = core.rpc_service();
    let _window = rpc.handle(methods::WATCH_MCP_SERVERS, json!({})).await.unwrap();
    let RpcReply::Value(add) = rpc.handle(methods::REQUEST_MCP_CHANGE, json!({
        "action":"add","name":"Docs","command":"dummy","args":["read"]
    })).await.unwrap() else { panic!() };
    let id = add["id"].as_str().unwrap();
    let answer = |r: Value| with_caller(phone(&core), rpc.handle("ResolveReviewedRequest",
        json!({"kind":"mcp","id":r["requests"][0]["id"],"approve":true,"expectedRevision":r["revision"]})));
    let first = read(&core, "mcp", id).await;
    let edit = |value: &str| rpc.handle(methods::UPSERT_MCP_SERVER, json!({"id":"docs","name":"Existing",
        "transport":"stdio","command":"dummy","authKind":"none","env":{"KEY":value}}));
    edit("value-one").await.unwrap();
    assert!(answer(first).await.is_err());
    let RpcReply::Value(done) = answer(read(&core, "mcp", id).await).await.unwrap() else { panic!() };
    assert_eq!(done["serverId"], "docs-2");
    let RpcReply::Value(remove) = rpc.handle(methods::REQUEST_MCP_CHANGE,
        json!({"action":"remove","server":"docs"})).await.unwrap() else { panic!() };
    let id = remove["id"].as_str().unwrap();
    let before = read(&core, "mcp", id).await;
    assert!(!before.to_string().contains("value-one"));
    edit("value-two").await.unwrap();
    let after = read(&core, "mcp", id).await;
    assert_eq!(before["servers"], after["servers"]);
    assert_ne!(before["revision"], after["revision"]);
    assert!(answer(before).await.is_err());
    assert_eq!(core.mcp_servers.snapshot().servers.len(), 2);
    answer(after).await.unwrap();
    assert_eq!(core.mcp_servers.snapshot().servers[0].id, "docs-2");
    core.shutdown().await;
}
