use super::*;
use serde_json::{Value, json};
use wavex_rpc::{Caller, RpcService, with_caller};

const LIST: &str = "ListCloudAgentSessions";
const ACTION: &str = "CloudAgentAction";

#[tokio::test]
async fn stale_assignment_refuses_each_action_before_changing_a_different_machine() {
    let (url, seen) = scripted_edge(|req, _| {
        if req.contains("/agent-sessions/research") {
            return (409, json!({"error":"machine_changed","message":"The machine changed"}).to_string());
        }
        let value = if req.starts_with("GET ") && req.ends_with("/agent-sessions") {
            json!({"sessions":[session("error")]})
        } else if req.ends_with("/agent-sessions") { session("ready") } else { offered() };
        (200, value.to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    let client = memory_client(core.rpc_service());
    client.call(methods::MUTATE, save(&core.device_id)).await.unwrap();
    let before = core.workspace.agent("research").unwrap();
    let path = format!("/cloud/{}/agent-sessions/research", core.workspace.org_id());
    let mut expected = Vec::new();
    for action in ["wake", "sleep", "retry"] {
        let err = client.call(ACTION, json!({"agentId":"research","action":action,"expectedDeviceId":DEVICE}))
            .await.unwrap_err();
        assert!(err.to_string().contains("machine changed"), "{err}");
        expected.push(format!("POST {path}/{action}?expectedDeviceId={DEVICE}"));
    }
    let requests = seen.lock().unwrap().len();
    let err = client.call(methods::MUTATE, json!({"op":"deleteAgent","agentId":"research"})).await.unwrap_err();
    assert!(err.to_string().contains("machine changed"), "{err}");
    assert_eq!(core.workspace.agent("research"), Some(before));
    expected.push(format!("DELETE {path}?expectedDeviceId={DEVICE}"));
    core.shutdown().await;
    let seen = seen.lock().unwrap();
    assert_eq!(seen[requests..].iter().filter(|(req, _)| req.contains("/cloud/")).count(), 1);
    let actual = seen.iter().filter(|(req, _)| req.contains("/agent-sessions/research"))
        .map(|(req, _)| req.clone()).collect::<Vec<_>>();
    assert_eq!(actual, expected);
}

#[tokio::test]
async fn unassigned_delete_needs_no_offer_or_expected_device() {
    let (url, seen) = scripted_edge(|req, _| {
        if req.starts_with("DELETE ") {
            return (404, json!({"error":"unknown_session"}).to_string());
        }
        (503, json!({"error":"unavailable"}).to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    core.workspace.save_agent("research", &save(&core.device_id)["agent"]).unwrap();
    let client = memory_client(core.rpc_service());
    client.call(methods::MUTATE, json!({"op":"deleteAgent","agentId":"research"})).await.unwrap();
    assert!(core.workspace.agent("research").is_none());
    let path = format!("DELETE /cloud/{}/agent-sessions/research", core.workspace.org_id());
    core.shutdown().await;
    let seen = seen.lock().unwrap();
    assert_eq!(seen.iter().filter(|(req, _)| req.starts_with("DELETE ")).map(|(req, _)| req).collect::<Vec<_>>(), [&path]);
}

#[tokio::test]
async fn invalid_assignment_never_sends_machine_changes() {
    let (url, seen) = scripted_edge(|req, _| {
        let value = if req.contains("/agent-sessions") { session("ready") } else { offered() };
        (200, value.to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    let client = memory_client(core.rpc_service());
    client.call(methods::MUTATE, save(&core.device_id)).await.unwrap();
    for bad in ["cloud-project", "cloud-agent-fake", "cloud-agent-00000000-0000-1000-8000-000000000001"] {
        core.workspace.set_agent_run_device("research", Some(bad)).unwrap();
        for action in ["wake", "sleep", "retry"] {
            assert!(client.call(ACTION, json!({"agentId":"research","action":action})).await.is_err());
        }
        assert!(client.call(methods::MUTATE, json!({"op":"deleteAgent","agentId":"research"})).await.is_err());
        assert!(core.workspace.agent("research").is_some());
    }
    core.shutdown().await;
    assert!(!seen.lock().unwrap().iter().any(|(req, _)| req.contains("/agent-sessions/research")));
}

#[tokio::test]
async fn lost_create_reply_reconciles_after_restart_without_rebooking() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let recovering = Arc::new(AtomicBool::new(false));
    let now = recovering.clone();
    let (url, seen) = scripted_edge(move |req, _| {
        if req.starts_with("POST ") && req.ends_with("/agent-sessions") {
            return (503, json!({"error":"unavailable","message":"lost reply"}).to_string());
        }
        let reply = if req.ends_with("/agent-sessions") {
            if now.load(Ordering::SeqCst) { json!({"sessions":[session("data_expired")]}) }
            else { json!({"sessions":[]}) }
        } else { offered() };
        (200, reply.to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let open = || EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url.clone(), "test"))).unwrap();
    {
        let home = open();
        let rpc = home.rpc_service();
        let phone = Caller::Peer { runner: false, device: None, user: Some(home.workspace.owner().to_owned()) };
        let err = with_caller(phone, rpc.handle(methods::MUTATE, save(&home.device_id))).await.err().unwrap();
        assert!(err.to_string().contains("lost reply"), "{err}");
        let pending = home.workspace.agent("research").unwrap();
        assert_ne!(pending.run_device(), home.device_id);
        assert!(pending.main_chat_id.is_none());
        assert!(home.workspace.create_agent_task(&pending, "early", None, None).is_err());
        assert!(home.workspace.chat("early").unwrap().is_none());
        home.shutdown().await;
    }
    recovering.store(true, Ordering::SeqCst);
    let home = open();
    let client = memory_client(home.rpc_service());
    tokio::time::timeout(std::time::Duration::from_secs(8), async {
        while home.workspace.agent("research").unwrap().main_chat_id.is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }).await.unwrap();
    let reply = client.call(LIST, json!({})).await.unwrap();
    assert_eq!(reply["sessions"][0]["state"], "data_expired");
    let agent = home.workspace.agent("research").unwrap();
    assert_eq!(agent.run_device(), DEVICE);
    client.call(methods::MUTATE, save(&home.device_id)).await.unwrap();
    assert_eq!(home.workspace.agent("research").unwrap(), agent);
    home.shutdown().await;
    let seen = seen.lock().unwrap();
    assert_eq!(seen.iter().filter(|(req, _)| req.starts_with("POST ") && req.contains("/agent-sessions")).count(), 1);
}

#[tokio::test]
async fn reading_legacy_rows_never_reserves_a_machine_or_accepts_another_agents_reply() {
    let (url, seen) = scripted_edge(|req, _| {
        let value = if req.starts_with("GET ") && req.ends_with("/agent-sessions") {
            json!({"sessions":[]})
        } else if req.ends_with("/agent-sessions") {
            json!({"agentId":"other","deviceId":DEVICE,"state":"ready"})
        } else { offered() };
        (200, value.to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let home = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    home.workspace.save_agent("research", &save(&home.device_id)["agent"]).unwrap();
    let client = memory_client(home.rpc_service());
    client.call(LIST, json!({})).await.unwrap();
    client.call(methods::MUTATE, json!({"op":"saveAgent","agentId":"research","agent":{"name":"Changed"}})).await.unwrap();
    assert!(!seen.lock().unwrap().iter().any(|(req, _)| req.starts_with("POST ") && req.ends_with("/agent-sessions")));
    client.call(methods::MUTATE, save(&home.device_id)).await.unwrap();
    assert!(!seen.lock().unwrap().iter().any(|(req, _)| req.starts_with("POST ") && req.ends_with("/agent-sessions")));
    assert!(client.call(ACTION, json!({"agentId":"research","action":"setup","targetDeviceId":home.device_id})).await.is_err());
    assert_eq!(seen.lock().unwrap().iter().filter(|(req, _)| req.starts_with("POST ") && req.ends_with("/agent-sessions")).count(), 1);
    let pending = home.workspace.agent("research").unwrap();
    assert!(pending.run_device_id.is_none() && pending.main_chat_id.is_none());
    home.shutdown().await;
}

#[tokio::test]
async fn archive_sleeps_and_failed_deletion_leaves_a_retryable_agent() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let attempts = AtomicUsize::new(0);
    let (url, seen) = scripted_edge(move |req, _| {
        if req.starts_with("DELETE ") {
            return (503, json!({"error":"unavailable","message":"please retry"}).to_string());
        }
        let value = if req.starts_with("GET ") && req.ends_with("/agent-sessions") {
            let mut current = match attempts.load(Ordering::SeqCst) {
                0 => session("ready"),
                1 => session("error"),
                _ => session("sleeping"),
            };
            if current["state"] == "error" {
                current["failedAction"] = json!("sleep");
                current["error"] = json!("permission to stop denied");
            }
            json!({"sessions":[current]})
        } else if req.ends_with(&format!("/sleep?expectedDeviceId={DEVICE}")) {
            attempts.fetch_add(1, Ordering::SeqCst);
            session("stopping")
        }
        else if req.contains("/agent-sessions") { session("ready") } else { offered() };
        (200, value.to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let home = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    let client = memory_client(home.rpc_service());
    client.call(methods::MUTATE, save(&home.device_id)).await.unwrap();
    let archive = |value: bool| json!({"op":"setAgentArchived","agentId":"research","archived":value});
    let err = client.call(methods::MUTATE, archive(true)).await.unwrap_err();
    assert!(err.to_string().contains("permission to stop denied"), "{err}");
    let active = home.workspace.agent("research").unwrap();
    assert!(!active.archived);
    assert!(!home.workspace.chat(active.main_chat_id.as_deref().unwrap()).unwrap().unwrap().archived);
    client.call(methods::MUTATE, archive(true)).await.unwrap();
    assert!(home.workspace.agent("research").unwrap().archived);
    let wake = json!({"action":"wake","agentId":"research"});
    assert!(client.call(ACTION, wake.clone()).await.is_err());
    client.call(methods::MUTATE, archive(false)).await.unwrap();
    client.call(ACTION, wake).await.unwrap();
    let err = client.call(methods::MUTATE, json!({"op":"deleteAgent","agentId":"research"})).await.unwrap_err();
    assert!(err.to_string().contains("please retry"), "{err}");
    assert_eq!(home.workspace.agent("research").unwrap().run_device(), DEVICE);
    home.shutdown().await;
    let seen = seen.lock().unwrap();
    for (action, count) in [("wake", 1), ("sleep", 2)] {
        assert_eq!(seen.iter().filter(|(req, _)| req.ends_with(&format!("/agent-sessions/research/{action}?expectedDeviceId={DEVICE}"))).count(), count);
    }
}

#[tokio::test]
async fn only_an_explicit_setup_can_book_after_an_interrupted_save() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let reachable = Arc::new(AtomicBool::new(false));
    let ready = reachable.clone();
    let (url, seen) = scripted_edge(move |req, _| {
        if req.starts_with("GET ") && req.ends_with("/agent-sessions") {
            if !ready.load(Ordering::SeqCst) {
                return (503, json!({"error":"unavailable"}).to_string());
            }
            return (200, json!({"sessions":[]}).to_string());
        }
        if req.ends_with("/agent-sessions") {
            return (200, session("provisioning").to_string());
        }
        (200, offered().to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let home = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    home.workspace.save_agent("research", &save(&home.device_id)["agent"]).unwrap();
    let client = memory_client(home.rpc_service());
    let setup = json!({"action":"setup","agentId":"research","targetDeviceId":home.device_id});
    assert!(client.call(ACTION, setup.clone()).await.is_err());
    reachable.store(true, Ordering::SeqCst);
    client.call(LIST, json!({})).await.unwrap();
    for action in ["retry", "fresh", "wake", "sleep"] {
        let mut params = json!({"action":action,"agentId":"research","targetDeviceId":home.device_id});
        assert!(client.call(ACTION, params.clone()).await.is_err(), "{action}");
        params["expectedDeviceId"] = json!(DEVICE);
        assert!(client.call(ACTION, params).await.is_err(), "{action}");
    }
    assert!(client.call(ACTION, json!({"agentId":"research","action":"setup","expectedDeviceId":DEVICE})).await.is_err());
    assert!(!seen.lock().unwrap().iter().any(|(req, _)| req.starts_with("POST /cloud/")));
    let session = client.call(ACTION, setup.clone()).await.unwrap();
    assert!(client.call(ACTION, setup).await.is_err());
    assert_eq!(session["deviceId"], DEVICE);
    assert!(home.workspace.agent("research").unwrap().main_chat_id.is_some());
    home.shutdown().await;
    let seen = seen.lock().unwrap();
    assert_eq!(seen.iter().filter(|(req, _)| req.starts_with("POST ") && req.ends_with("/agent-sessions")).count(), 1);
}

#[tokio::test]
async fn setup_only_adopts_an_existing_expired_machine() {
    let (url, seen) = scripted_edge(|req, _| {
        let value = if req.ends_with("/agent-sessions") {
            json!({"sessions":[session("data_expired")]})
        } else { offered() };
        (200, value.to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let home = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    let rpc = home.rpc_service();
    home.workspace.save_agent("research", &save(&home.device_id)["agent"]).unwrap();
    let wavex_rpc::RpcReply::Value(reply) = rpc.handle(ACTION, json!({
        "action":"setup","agentId":"research","targetDeviceId":home.device_id,
    })).await.unwrap() else { panic!() };
    assert_eq!(reply["state"], "data_expired");
    assert_eq!(home.workspace.agent("research").unwrap().run_device(), DEVICE);
    home.shutdown().await;
    assert!(!seen.lock().unwrap().iter().any(|(req, _)| req.starts_with("POST /cloud/")));
}

#[tokio::test]
async fn stale_or_malformed_card_never_targets_the_assigned_machine() {
    let (url, seen) = scripted_edge(|req, _| {
        let value = if req.contains("/agent-sessions") { session("ready") } else { offered() };
        (200, value.to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    let client = memory_client(core.rpc_service());
    client.call(methods::MUTATE, save(&core.device_id)).await.unwrap();
    for action in ["wake", "sleep", "retry", "fresh", "setup"] {
        for bad in [json!("cloud-agent-00000000-0000-4000-8000-000000000002"),
            json!("cloud-agent-forged"), json!(""), json!(null), json!(1)] {
            let params = json!({"targetDeviceId":core.device_id,"agentId":"research","action":action,"expectedDeviceId":bad});
            assert!(client.call(ACTION, params).await.is_err(), "{action} {bad}");
        }
    }
    assert!(client.call(ACTION, json!({"agentId":"research","action":"fresh"})).await.is_err());
    assert!(client.call(ACTION, json!({"agentId":"research","action":"setup"})).await.is_err());
    core.shutdown().await;
    assert!(!seen.lock().unwrap().iter().any(|(req, _)| req.contains("/agent-sessions/research")));
}

#[tokio::test]
async fn personal_cloud_save_rechecks_after_the_offer_before_booking() {
    let edit = Arc::new(Mutex::new(None::<wavex_engine::WorkspaceHost>));
    let during_read = edit.clone();
    let (url, seen) = scripted_edge(move |req, _| {
        if req.starts_with("GET /cloud/") && !req.contains("/agent-sessions") {
            if let Some(ws) = during_read.lock().unwrap().take() {
                ws.save_agent("research", &save(ws.device_id())["agent"]).unwrap();
                ws.set_agent_archived("research", true).unwrap();
            }
        }
        let value = if req.contains("/agent-sessions") { session("ready") } else { offered() };
        (200, value.to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    *edit.lock().unwrap() = Some(core.workspace.clone());
    let result = core.rpc_service().handle(methods::MUTATE, save(&core.device_id)).await;
    assert!(edit.lock().unwrap().is_none());
    assert!(core.workspace.agent("research").unwrap().archived);
    core.shutdown().await;
    assert!(!seen.lock().unwrap().iter().any(|(req, _)| req.starts_with("POST ") && req.ends_with("/agent-sessions")));
    assert!(result.is_err());
}

#[tokio::test]
async fn assignment_changed_during_lookup_blocks_the_post() {
    let edit = Arc::new(Mutex::new(None::<wavex_engine::WorkspaceHost>));
    let during_read = edit.clone();
    let (url, seen) = scripted_edge(move |req, _| {
        let value = if req.starts_with("GET ") && req.ends_with("/agent-sessions") {
            if let Some(ws) = during_read.lock().unwrap().take() {
                ws.set_agent_run_device("research", Some("cloud-agent-00000000-0000-4000-8000-000000000002")).unwrap();
            }
            json!({"sessions":[session("error")]})
        } else if req.contains("/agent-sessions") { session("error") } else { offered() };
        (200, value.to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    let client = memory_client(core.rpc_service());
    client.call(methods::MUTATE, save(&core.device_id)).await.unwrap();
    *edit.lock().unwrap() = Some(core.workspace.clone());
    assert!(client.call(ACTION, json!({"targetDeviceId":core.device_id,"agentId":"research",
        "action":"retry","expectedDeviceId":DEVICE})).await.is_err());
    assert!(edit.lock().unwrap().is_none());
    core.shutdown().await;
    assert!(!seen.lock().unwrap().iter().any(|(req, _)| req.contains("/agent-sessions/research")));
}

#[tokio::test]
async fn retry_and_fresh_require_distinct_states_and_forward_the_confirmed_device() {
    let state = Arc::new(Mutex::new("ready"));
    let current = state.clone();
    let (url, seen) = scripted_edge(move |req, _| {
        let value = if req.starts_with("GET ") && req.ends_with("/agent-sessions") {
            json!({"sessions":[session(*current.lock().unwrap())]})
        } else if req.contains("/agent-sessions") { session("starting") } else { offered() };
        (200, value.to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    let client = memory_client(core.rpc_service());
    client.call(methods::MUTATE, save(&core.device_id)).await.unwrap();
    for (status, allowed) in [("ready", ""), ("error", "retry"), ("data_expired", "fresh")] {
        *state.lock().unwrap() = status;
        if status == "data_expired" {
            assert!(client.call(ACTION, json!({"agentId":"research","action":"fresh"})).await.is_err());
            assert!(client.call(ACTION, json!({"agentId":"research","action":"fresh",
                "targetDeviceId":"another-home","expectedDeviceId":DEVICE})).await.is_err());
        }
        for action in ["retry", "fresh"] {
            let params = json!({"targetDeviceId":core.device_id,"agentId":"research","action":action,"expectedDeviceId":DEVICE});
            assert_eq!(client.call(ACTION, params).await.is_ok(), action == allowed, "{action} on {status}");
        }
    }
    let path = format!("POST /cloud/{}/agent-sessions/research", core.workspace.org_id());
    core.shutdown().await;
    let actual = seen.lock().unwrap().iter().filter(|(req, _)| req.starts_with(&path))
        .map(|(req, _)| req.clone()).collect::<Vec<_>>();
    assert_eq!(actual, ["retry", "fresh"].map(|action| format!("{path}/{action}?expectedDeviceId={DEVICE}")));
}

const DEVICE: &str = "cloud-agent-00000000-0000-4000-8000-000000000001";

#[test]
fn agent_runner_never_resumes_a_project_checkout() {
    use wavex_engine::runner::CloudSession;
    let dir = tempfile::tempdir().unwrap();
    let vars = |key: &str| match key {
        "WAVEX_CLOUD_ACCOUNT" => Some("account".into()),
        "WAVEX_CLOUD_CHAT" => Some("chat".into()),
        _ => None,
    };
    assert!(CloudSession::resolve_with(dir.path(), vars).is_some());
    for chat in [true, false] {
        assert!(CloudSession::resolve_with(dir.path(), |key| match key {
            "WAVEX_CLOUD_AGENT" => Some("research".into()),
            "WAVEX_CLOUD_CHAT" if !chat => None,
            _ => vars(key),
        }).is_none());
    }
}

#[tokio::test]
async fn concurrent_answers_authorize_a_single_delete() {
    let (url, seen) = scripted_edge(|req, _| {
        let response = if req.starts_with("DELETE ") { session("deleting") }
            else if req.contains("/agent-sessions") { session("ready") } else { offered() };
        (200, response.to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    let client = memory_client(core.rpc_service());
    client.call(methods::MUTATE, save(&core.device_id)).await.unwrap();
    let asked = core.agent_requests.ask(&core.workspace,
        wavex_proto::AgentChange::Delete { agent_id: "research".into() }, None,
        Default::default(), &Default::default()).unwrap();
    let rpc = core.rpc_service();
    let answer = || rpc.handle(methods::RESOLVE_AGENT_REQUEST, json!({"id":asked.id,"approve":true}));
    let (a, b) = tokio::join!(answer(), answer());
    assert_ne!(a.is_ok(), b.is_ok());
    assert!(answer().await.is_err());
    assert_eq!(core.agent_requests.get(&asked.id).unwrap().status, wavex_proto::AgentRequestStatus::Approved);
    assert!(core.workspace.agent("research").is_none());
    assert_eq!(seen.lock().unwrap().iter().filter(|(req, _)| req.starts_with("DELETE ")).count(), 1);
    core.shutdown().await;
}

fn save(home: &str) -> Value {
    json!({"op":"saveAgent","agentId":"research","agent":{
        "name":"Research","place":"cloud","homeDeviceId":home,"runDeviceId":"forged"
    }})
}

fn session(state: &str) -> Value {
    json!({"agentId":"research","deviceId":DEVICE,"state":state,"machine":"small"})
}

fn offered() -> Value {
    json!({"state":"ready","agentSessions":true,"available":true})
}

#[tokio::test]
async fn older_edge_and_off_do_not_book() {
    for status in [
        json!({"state":"ready","available":true}),
        json!({"state":"off","available":true,"agentSessions":true}),
        json!({"state":"ready","available":false,"agentSessions":true}),
    ] {
        let (url, seen) = scripted_edge(move |_, _| (200, status.to_string())).await;
        let dir = tempfile::tempdir().unwrap();
        let core = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
            Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
        let client = memory_client(core.rpc_service());
        let reply = client.call(LIST, json!({"targetDeviceId": core.device_id})).await.unwrap();
        assert_eq!(reply["available"], false);
        assert!(reply["unavailable"].is_string());
        assert_eq!(reply["sessions"], json!([]));
        assert!(client.call(methods::MUTATE, save(&core.device_id)).await.is_err());
        assert!(core.workspace.agent("research").is_none());
        assert!(!seen.lock().unwrap().iter().any(|(path, _)| path.starts_with("POST /cloud")));
        core.shutdown().await;
    }
}

#[tokio::test]
async fn one_machine_per_agent_and_never_per_chat() {
    let (url, seen) = scripted_edge(|req, _| {
        let reply = if req.starts_with("GET ") && req.ends_with("/agent-sessions") {
            json!({"sessions":[session("ready")]})
        } else if req.contains("/agent-sessions") {
            session(if req.ends_with(&format!("/sleep?expectedDeviceId={DEVICE}")) { "sleeping" } else if req.starts_with("DELETE ") { "deleting" } else { "ready" })
        } else { offered() };
        (200, reply.to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    let client = memory_client(core.rpc_service());
    let saved = client.call(methods::MUTATE, save(&core.device_id)).await.unwrap();
    assert_eq!(saved["agent"]["runDeviceId"], DEVICE);
    let main = saved["agent"]["mainChatId"].as_str().unwrap();
    assert_eq!(core.workspace.chat(main).unwrap().unwrap().device_id, DEVICE);
    assert_eq!(client.call(methods::MUTATE, save(&core.device_id)).await.unwrap(), saved);
    let list = client.call(LIST, json!({})).await.unwrap();
    assert_eq!(list["available"], true);
    assert_eq!(list["sessions"][0]["deviceId"], DEVICE);
    let task = client.call(methods::MUTATE, json!({"op":"createAgentTask","agentId":"research","chatId":"task"})).await.unwrap();
    assert_eq!(task["deviceId"], DEVICE);
    let side = client.call(methods::MUTATE, json!({"op":"createChat","chatId":"side","parentChatId":main,
        "deviceId":core.device_id})).await.unwrap();
    assert_eq!(side["deviceId"], DEVICE);
    assert_eq!(core.workspace.chat("side").unwrap().unwrap().agent_id.as_deref(), Some("research"));
    let task_side = client.call(methods::MUTATE, json!({"op":"createChat","chatId":"task-side",
        "parentChatId":"task","cloud":true,"spaceId":"unrelated","branch":"unrelated"})).await.unwrap();
    assert_eq!(task_side["deviceId"], DEVICE);
    assert_eq!(task_side["cwd"], wavex_proto::agent_cwd("research"));
    let child = core.workspace.chat("task-side").unwrap().unwrap();
    assert!(child.space_id.is_none() && child.branch.is_none());
    assert!(client.call(methods::MUTATE, json!({"op":"setChatHost","chatId":"side","deviceId":core.device_id})).await.is_err());
    assert!(client.call(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT, json!({"agentId":"research"})).await.is_err());
    client.call(ACTION, json!({"agentId":"research","action":"wake"})).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(8), async {
        loop {
            let nudged = seen.lock().unwrap().iter().filter_map(|(req, body)| {
                if req != &format!("POST /device/{DEVICE}/nudge") { return None }
                let payload: Value = serde_json::from_str(body).ok()?;
                Some(payload["chatId"].as_str()?.to_owned())
            }).collect::<Vec<_>>();
            if [main, "task", "side", "task-side"].iter().all(|id| nudged.iter().any(|chat| chat == id)) {
                assert!(!nudged.iter().any(|id| id == "research"));
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }).await.expect("each chat nudges the shared machine with its real chat id");
    client.call(methods::MUTATE, json!({"op":"deleteChat","chatId":"task"})).await.unwrap();
    let sleep = client.call(ACTION, json!({"agentId":"research","action":"sleep"})).await.unwrap();
    assert_eq!(sleep["state"], "sleeping");
    client.call(methods::MUTATE, json!({"op":"deleteAgent","agentId":"research"})).await.unwrap();
    assert!(core.workspace.agent("research").is_none());
    core.shutdown().await;
    let seen = seen.lock().unwrap();
    assert_eq!(seen.iter().filter(|(req, _)| req.starts_with("POST ") && req.ends_with("/agent-sessions")).count(), 1);
    assert!(seen.iter().any(|(req, body)| req.ends_with("/agent-sessions") && body == r#"{"agentId":"research"}"#));
    assert!(seen.iter().any(|(req, _)| req.starts_with("DELETE ") && req.ends_with(&format!("/agent-sessions/research?expectedDeviceId={DEVICE}"))));
    assert!(!seen.iter().any(|(req, _)| req.contains("/sessions/")));
}

#[tokio::test]
async fn no_cloud_booking_by_agents_machines_or_other_users() {
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock, None).unwrap();
    let rpc = core.rpc_service();
    for caller in [
        Caller::Agent { chat: None },
        Caller::Peer { runner: true, device: Some(DEVICE.into()), user: None },
        Caller::Peer { runner: false, device: Some("phone".into()), user: Some("stranger".into()) },
        Caller::peer(None),
    ] {
        for (method, params) in [(LIST, json!({})), (ACTION, json!({"agentId":"research","action":"retry"})),
            (ACTION, json!({"agentId":"research","action":"setup"})),
            (ACTION, json!({"agentId":"research","action":"fresh","expectedDeviceId":DEVICE})),
            (methods::MUTATE, save(&core.device_id))] {
            assert!(with_caller(caller.clone(), rpc.handle(method, params)).await.is_err(), "{caller:?} {method}");
        }
    }
    assert!(core.workspace.agent("research").is_none());
    core.shutdown().await;
}

#[tokio::test]
async fn reviewed_archive_rechecks_after_the_machine_lookup_and_before_sleep() {
    let edit = Arc::new(Mutex::new(None::<wavex_engine::WorkspaceHost>));
    let during_read = edit.clone();
    let (url, seen) = scripted_edge(move |req, _| {
        let reply = if req.starts_with("GET ") && req.ends_with("/agent-sessions") {
            if let Some(ws) = during_read.lock().unwrap().take() {
                ws.save_agent("research", &json!({"instructions":"Changed during lookup"})).unwrap();
            }
            json!({"sessions":[session("ready")]})
        } else if req.contains("/sleep?") {
            session("sleeping")
        } else if req.ends_with("/agent-sessions") {
            session("ready")
        } else {
            offered()
        };
        (200, reply.to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    let client = memory_client(core.rpc_service());
    client.call(methods::MUTATE, save(&core.device_id)).await.unwrap();
    let ask = |change| core.agent_requests.ask(&core.workspace, change, None, Default::default(), &Default::default()).unwrap().id;
    let delete = ask(wavex_proto::AgentChange::Delete { agent_id: "research".into() });
    let deletion = client.call(methods::REVIEW_REQUEST, json!({"kind":"agent","id":delete})).await.unwrap();
    assert_eq!(deletion["canApprove"], false);
    assert!(client.call(methods::RESOLVE_REVIEWED_REQUEST, json!({"kind":"agent","id":delete,
        "approve":true,"expectedRevision":deletion["revision"]})).await.is_err());
    client.call(methods::RESOLVE_REVIEWED_REQUEST, json!({"kind":"agent","id":delete,
        "approve":false,"expectedRevision":deletion["revision"]})).await.unwrap();
    assert_eq!(core.agent_requests.get(&delete).unwrap().status, wavex_proto::AgentRequestStatus::Declined);
    let id = ask(wavex_proto::AgentChange::Archive { agent_id: "research".into() });
    let review = || client.call(methods::REVIEW_REQUEST, json!({"kind":"agent","id":id}));
    let answer = |r: Value| client.call(methods::RESOLVE_REVIEWED_REQUEST,
        json!({"kind":"agent","id":id,"approve":true,"expectedRevision":r["revision"]}));
    let first = review().await.unwrap();
    assert_eq!(first["canApprove"], true);
    assert_eq!(first, review().await.unwrap());
    *edit.lock().unwrap() = Some(core.workspace.clone());
    assert!(answer(first).await.is_err());
    assert_eq!(core.agent_requests.get(&id).unwrap().status, wavex_proto::AgentRequestStatus::Pending);
    assert!(!core.workspace.agent("research").unwrap().archived);
    assert!(!seen.lock().unwrap().iter().any(|(req, _)| req.contains("/sleep") || req.starts_with("DELETE ")));
    answer(review().await.unwrap()).await.unwrap();
    assert!(core.workspace.agent("research").unwrap().archived);
    assert_eq!(seen.lock().unwrap().iter().filter(|(req, _)| req.contains("/sleep?expectedDeviceId=")).count(), 1);
    core.shutdown().await;
}
