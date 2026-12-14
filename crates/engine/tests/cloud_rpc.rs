use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wavex_engine::{EdgeConfig, EngineCore, HarnessId, default_registry};
use wavex_proto::{CloudState, CloudStatus, CloudUsage, VaultStatus};
use wavex_rpc::{memory_client, methods};

#[path = "cloud_rpc/agents.rs"]
mod cloud_agents;

type Seen = Arc<Mutex<Vec<(String, Option<String>)>>>;

async fn mock_edge() -> (String, Seen) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Seen = Arc::default();
    let log = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let log = log.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16 * 1024];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let line = head.lines().next().unwrap_or("").to_string();
                let mut parts = line.split_whitespace();
                let request = format!(
                    "{} {}",
                    parts.next().unwrap_or(""),
                    parts.next().unwrap_or("")
                );
                let authorization = head.lines().find_map(|l| {
                    l.split_once(':')
                        .filter(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                        .map(|(_, value)| value.trim().to_string())
                });
                let (status, body) = if request.starts_with("GET /cloud/") {
                    (
                        "200 OK",
                        r#"{"state":"ready","deviceId":"cloud-abc","available":true}"#,
                    )
                } else if request.starts_with("GET /vault/") {
                    (
                        "200 OK",
                        r#"{"connections":[],"devices":[],"available":true}"#,
                    )
                } else {
                    (
                        "404 Not Found",
                        r#"{"error":"not_found","message":"no route"}"#,
                    )
                };
                log.lock().unwrap().push((request, authorization));
                let response = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (url, seen)
}

#[tokio::test]
async fn cloud_rpcs_without_an_edge_are_unavailable_and_offline() {
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        dir.path(),
        Arc::new(default_registry()),
        HarnessId::Mock,
        None,
    )
    .unwrap();
    let client = memory_client(core.rpc_service());

    let status: CloudStatus = client
        .call_as(methods::CLOUD_STATUS, serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(status.state, CloudState::Off);
    assert!(!status.available);
    let enabled: CloudStatus = client
        .call_as(methods::CLOUD_ENABLE, serde_json::json!({}))
        .await
        .unwrap();
    assert!(!enabled.available);
    let usage: CloudUsage = client
        .call_as(methods::CLOUD_USAGE, serde_json::Value::Null)
        .await
        .unwrap();
    assert!(!usage.available);
    let vault: VaultStatus = client
        .call_as(methods::VAULT_STATUS, serde_json::json!({}))
        .await
        .unwrap();
    assert!(!vault.available);

    for method in [methods::VAULT_CONNECT_CODEX, methods::VAULT_CONNECT_CLAUDE] {
        let error = client
            .call(
                method,
                serde_json::json!({ "authorizedDevices": ["cloud-1"] }),
            )
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("signed-in"), "{method}: {error}");
    }
    assert!(
        client
            .call(
                methods::VAULT_PUT_API_KEY,
                serde_json::json!({ "provider": "anthropic-key", "key": "sk-1" }),
            )
            .await
            .is_err()
    );
    assert!(
        client
            .call(
                methods::VAULT_PUT_API_KEY,
                serde_json::json!({ "provider": "nope", "key": "sk-1" }),
            )
            .await
            .is_err()
    );
    core.shutdown().await;
}

#[tokio::test]
async fn cloud_rpcs_reach_the_edge_as_the_user_and_are_never_forwarded() {
    let (edge_url, seen) = mock_edge().await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        dir.path(),
        Arc::new(default_registry()),
        HarnessId::Mock,
        Some(EdgeConfig::with_static_token(edge_url, "dev-user")),
    )
    .unwrap();
    let client = memory_client(core.rpc_service());

    let status: CloudStatus = client
        .call_as(
            methods::CLOUD_STATUS,
            serde_json::json!({ "targetDeviceId": "some-other-device" }),
        )
        .await
        .unwrap();
    assert_eq!(status.state, CloudState::Ready);
    assert_eq!(status.device_id.as_deref(), Some("cloud-abc"));
    assert!(status.available);
    let vault: VaultStatus = client
        .call_as(methods::VAULT_STATUS, serde_json::json!({}))
        .await
        .unwrap();
    assert!(vault.available);

    let org = core.workspace.org_id().to_string();
    let seen = seen.lock().unwrap().clone();
    for path in [format!("GET /cloud/{org}"), format!("GET /vault/{org}")] {
        let (_, authorization) = seen
            .iter()
            .find(|(request, _)| *request == path)
            .unwrap_or_else(|| panic!("{path} not called: {seen:?}"));
        assert_eq!(authorization.as_deref(), Some("Bearer dev-user"));
    }
    core.shutdown().await;
}

type Requests = Arc<Mutex<Vec<(String, String)>>>;

#[tokio::test]
async fn waking_on_a_size_and_the_default_size_reach_the_edge() {
    let (edge_url, seen) = scripted_edge(|request, body| {
        if request.contains("/machine") {
            return (
                200,
                r#"{"state":"ready","deviceId":"cloud-abc","available":true,"machine":"large"}"#
                    .to_string(),
            );
        }
        if request.contains("/retry") {
            return (
                200,
                r#"{"chatId":"chat-1","deviceId":"cloud-s1","spaceId":"sp","state":"provisioning","createdAt":1}"#
                    .to_string(),
            );
        }
        if request.contains("/wake") {
            if body.contains("\"small\"") {
                return (
                    409,
                    r#"{"error":"machine_too_small","message":"That machine holds 20 GB."}"#
                        .to_string(),
                );
            }
            return (
                200,
                r#"{"chatId":"chat-1","deviceId":"cloud-s1","spaceId":"sp","state":"starting","createdAt":1,"machine":"xlarge"}"#
                    .to_string(),
            );
        }
        if request.starts_with("GET /cloud/") {
            return (
                200,
                r#"{"state":"ready","deviceId":"cloud-abc","available":true,"machine":"large"}"#
                    .to_string(),
            );
        }
        (404, r#"{"error":"not_found"}"#.to_string())
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        dir.path(),
        Arc::new(default_registry()),
        HarnessId::Mock,
        Some(EdgeConfig::with_static_token(edge_url, "dev-user")),
    )
    .unwrap();
    let client = memory_client(core.rpc_service());
    let org = core.workspace.org_id().to_string();

    let woke: wavex_proto::CloudSession = client
        .call_as(
            methods::CLOUD_SESSION_WAKE,
            serde_json::json!({ "chatId": "chat-1", "machine": "xlarge" }),
        )
        .await
        .unwrap();
    assert_eq!(woke.state, CloudState::Starting);
    assert_eq!(woke.machine.as_deref(), Some("xlarge"));
    let _: wavex_proto::CloudSession = client
        .call_as(
            methods::CLOUD_SESSION_WAKE,
            serde_json::json!({ "chatId": "chat-1" }),
        )
        .await
        .unwrap();
    let fresh: wavex_proto::CloudSession = client
        .call_as(
            methods::CLOUD_SESSION_RETRY,
            serde_json::json!({ "chatId": "chat-1", "machine": "large" }),
        )
        .await
        .unwrap();
    assert_eq!(fresh.state, CloudState::Provisioning);
    let refused = client
        .call_as::<wavex_proto::CloudSession>(
            methods::CLOUD_SESSION_WAKE,
            serde_json::json!({ "chatId": "chat-1", "machine": "small" }),
        )
        .await
        .unwrap_err();
    assert!(
        refused.to_string().contains("disk_too_small"),
        "the typed refusal survives the RPC: {refused}"
    );
    let status: CloudStatus = client
        .call_as(
            methods::CLOUD_SET_MACHINE,
            serde_json::json!({ "machine": "large" }),
        )
        .await
        .unwrap();
    assert_eq!(status.machine.as_deref(), Some("large"));

    let seen = seen.lock().unwrap().clone();
    let wake = format!("POST /cloud/{org}/sessions/chat-1/wake");
    let wakes: Vec<serde_json::Value> = seen
        .iter()
        .filter(|(request, _)| *request == wake)
        .map(|(_, body)| serde_json::from_str(body).unwrap())
        .collect();
    assert_eq!(
        wakes,
        vec![
            serde_json::json!({ "machine": "xlarge" }),
            serde_json::json!({}),
            serde_json::json!({ "machine": "small" }),
        ]
    );
    let retry = format!("POST /cloud/{org}/sessions/chat-1/retry");
    let (_, body) = seen
        .iter()
        .find(|(request, _)| *request == retry)
        .unwrap_or_else(|| panic!("{retry} not called: {seen:?}"));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(body).unwrap(),
        serde_json::json!({ "machine": "large" })
    );
    let put = format!("PUT /cloud/{org}/machine");
    let (_, body) = seen
        .iter()
        .find(|(request, _)| *request == put)
        .unwrap_or_else(|| panic!("{put} not called: {seen:?}"));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(body).unwrap(),
        serde_json::json!({ "machine": "large" })
    );
    core.shutdown().await;
}

async fn scripted_edge(
    respond: impl Fn(&str, &str) -> (u16, String) + Send + Sync + 'static,
) -> (String, Requests) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Requests = Arc::default();
    let log = seen.clone();
    let respond = Arc::new(respond);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let log = log.clone();
            let respond = respond.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = vec![0u8; 16 * 1024];
                let (head, mut body) = loop {
                    let Ok(n) = stream.read(&mut chunk).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break (
                            String::from_utf8_lossy(&buf[..at]).to_string(),
                            buf[at + 4..].to_vec(),
                        );
                    }
                };
                let length = head
                    .lines()
                    .find_map(|l| {
                        l.split_once(':')
                            .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                            .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                while body.len() < length {
                    let Ok(n) = stream.read(&mut chunk).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    body.extend_from_slice(&chunk[..n]);
                }
                let line = head.lines().next().unwrap_or("").to_string();
                let mut parts = line.split_whitespace();
                let request = format!(
                    "{} {}",
                    parts.next().unwrap_or(""),
                    parts.next().unwrap_or("")
                );
                let body = String::from_utf8_lossy(&body).to_string();
                let (status, reply) = respond(&request, &body);
                log.lock().unwrap().push((request, body));
                let response = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (url, seen)
}

static MODELS_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

fn cloud_edge(request: &str, body: &str) -> (u16, String) {
    let json: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    if request.starts_with("GET /cloud/") && request.ends_with("/models") {
        if !MODELS_UP.load(std::sync::atomic::Ordering::SeqCst) {
            return (503, r#"{"error":"unavailable"}"#.into());
        }
        return (
            200,
            r#"{"models":{"claude-code":[{"id":"cloud-opus","label":"Cloud Opus","reasoningLevels":["low","high","ultrathink"],"options":[]}],"codex":[{"id":"cloud-codex","label":"Cloud Codex","reasoningLevels":["low"],"options":[]}]}}"#
                .into(),
        );
    }
    if request.starts_with("GET /vault/") && request.contains("/accounts/") {
        if request.ends_with("/accounts/codex") {
            return (
                200,
                r#"{"accounts":[{"slot":"a1","status":"connected","active":true,"kind":"oauth","account":"me@example.com","email":"me@example.com","authorizedDevices":["cloud-acct"],"createdAt":1,"updatedAt":1}]}"#
                    .into(),
            );
        }
        if request.contains("/usage") {
            return (404, r#"{"error":"not_found","message":"no usage"}"#.into());
        }
        return (200, r#"{"accounts":[]}"#.into());
    }
    if request.starts_with("GET ") && request.contains("/github/repos") {
        return (
            200,
            r#"{"repos":[{"fullName":"acme/app","cloneUrl":"https://github.com/acme/app.git","defaultBranch":"main","private":true,"pushedAt":1}]}"#
                .into(),
        );
    }
    if request.starts_with("GET ") && request.contains("/github/branches?repo=acme%2Fapp") {
        return (200, r#"{"branches":["dev","main","feature/x"]}"#.into());
    }
    if request.starts_with("POST ") && request.ends_with("/sessions") {
        let chat_id = json["chatId"].as_str().unwrap_or_default();
        if chat_id == "chat-fail" {
            return (
                503,
                r#"{"error":"unavailable","message":"Cloud is down"}"#.into(),
            );
        }
        let name = json["repo"]["fullName"]
            .as_str()
            .and_then(|full| full.split('/').nth(1))
            .unwrap_or_default();
        let session = serde_json::json!({
            "chatId": chat_id, "deviceId": format!("cloud-s-{chat_id}"),
            "spaceId": json["spaceId"], "repo": json["repo"]["fullName"],
            "path": format!("/home/user/{name}"), "state": "provisioning", "createdAt": 1
        });
        return (200, session.to_string());
    }
    if request.starts_with("GET /cloud/") {
        return (
            200,
            r#"{"state":"ready","deviceId":"cloud-acct","awakeSessions":0,"maxAwakeSessions":5,"available":true}"#
                .into(),
        );
    }
    (404, r#"{"error":"not_found","message":"no route"}"#.into())
}

async fn create(
    client: &wavex_rpc::RpcClient,
    body: serde_json::Value,
) -> Result<serde_json::Value, wavex_rpc::RpcError> {
    let mut op = serde_json::json!({ "op": "createChat" });
    op.as_object_mut()
        .unwrap()
        .extend(body.as_object().unwrap().clone());
    client
        .call_as::<serde_json::Value>(methods::MUTATE, op)
        .await
}

async fn local_project(
    core: &EngineCore,
    client: &wavex_rpc::RpcClient,
    dir: &std::path::Path,
    space_id: &str,
    github_repo: Option<&str>,
) {
    let path = dir.join(space_id);
    // SpacesSync refreshes local metadata from disk. Model an empty Git
    // repository with an optional origin and wait for its first check.
    let git = path.join(".git");
    std::fs::create_dir_all(git.join("objects")).unwrap();
    std::fs::create_dir_all(git.join("refs/heads")).unwrap();
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    if let Some(repo) = github_repo {
        std::fs::write(
            git.join("config"),
            format!("[remote \"origin\"]\n\turl = https://github.com/{repo}.git\n"),
        )
        .unwrap();
    }
    client
        .call_as::<serde_json::Value>(
            methods::MUTATE,
            serde_json::json!({ "op": "createSpace", "spaceId": space_id,
                "deviceId": core.workspace.device_id(), "path": path, "gitDetected": true }),
        )
        .await
        .unwrap();
    let mut spaces = core.workspace.watch_spaces();
    let rows = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        spaces.wait_for(|rows| {
            rows.iter()
                .any(|s| s.id == space_id && s.git_checked_at.is_some())
        }),
    )
    .await
    .expect("local Git metadata check timed out")
    .unwrap();
    let space = rows.iter().find(|s| s.id == space_id).unwrap();
    assert!(space.git_detected);
    assert_eq!(space.github_repo.as_deref(), github_repo);
}

#[tokio::test]
async fn policy_device_reach_requires_a_local_choice_for_one_project_chat() {
    use wavex_rpc::{Caller, RpcService, with_caller};
    use serde_json::json;
    let (url, seen) = scripted_edge(|request, _| {
        if request.ends_with("/sessions/chat-1/reach") {
            return (200, json!({"chatId":"chat-1","deviceId":"cloud-1","spaceId":"sp","createdAt":1,
                "state":"ready","reach":"devices"}).to_string());
        }
        (200, json!({"state":"ready","available":true,"reach":"devices"}).to_string())
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let home = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test"))).unwrap();
    let rpc = home.rpc_service();
    let grant = json!({"chatId":"chat-1","reach":"devices"});
    let phone = Caller::Peer { runner: false, device: None, user: Some(home.workspace.owner().to_owned()) };
    for who in [phone, Caller::Agent { chat: Some("chat-1".into()) }] {
        assert!(with_caller(who, rpc.handle(methods::CLOUD_SESSION_SET_REACH, grant.clone())).await.is_err());
    }
    assert!(rpc.handle(methods::CLOUD_SET_REACH, json!({"reach":"devices"})).await.is_err());
    assert!(!seen.lock().unwrap().iter().any(|(path, _)| path.ends_with("/reach")));
    let client = memory_client(rpc);
    let status = client.call(methods::CLOUD_STATUS, json!({})).await.unwrap();
    assert_eq!(status["reach"], "isolated");
    let session = client.call(methods::CLOUD_SESSION_SET_REACH, grant).await.unwrap();
    assert_eq!(session["reach"], "devices");
    assert_eq!(seen.lock().unwrap().iter().filter(|(path, _)| path.ends_with("/sessions/chat-1/reach")).count(), 1);
    home.shutdown().await;
}

#[tokio::test]
async fn chats_run_on_cloud_get_their_own_session_machines() {
    let (edge_url, seen) = scripted_edge(cloud_edge).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        dir.path(),
        Arc::new(default_registry()),
        HarnessId::Mock,
        Some(EdgeConfig::with_static_token(edge_url, "dev-user")),
    )
    .unwrap();
    let client = memory_client(core.rpc_service());
    local_project(&core, &client, dir.path(), "sp-app", Some("acme/app")).await;
    local_project(&core, &client, dir.path(), "sp-plain", None).await;
    local_project(&core, &client, dir.path(), "sp-other", Some("someone/else")).await;

    let created = create(
        &client,
        serde_json::json!({
        "chatId": "chat-1", "spaceId": "sp-app", "cloud": true }),
    )
    .await
    .unwrap();
    assert_eq!(created["deviceId"], "cloud-s-chat-1");
    assert_eq!(created["cwd"], "/home/user/app");
    let chat = core.workspace.chat("chat-1").unwrap().unwrap();
    assert_eq!(chat.device_id, "cloud-s-chat-1");
    assert_eq!(chat.space_id.as_deref(), Some("sp-app"));
    assert_eq!(chat.cwd.as_deref(), Some("/home/user/app"));

    create(
        &client,
        serde_json::json!({
        "chatId": "chat-2", "spaceId": "sp-app", "cloud": true, "branch": "dev" }),
    )
    .await
    .unwrap();
    assert_eq!(
        core.workspace.chat("chat-2").unwrap().unwrap().device_id,
        "cloud-s-chat-2"
    );

    create(
        &client,
        serde_json::json!({
        "chatId": "side-1", "spaceId": "sp-app", "parentChatId": "chat-1" }),
    )
    .await
    .unwrap();
    let side = core.workspace.chat("side-1").unwrap().unwrap();
    assert_eq!(side.device_id, "cloud-s-chat-1");
    assert_eq!(side.cwd.as_deref(), Some("/home/user/app"));

    use wavex_rpc::RpcService as _;
    let rpc = core.rpc_service();
    let agent_creates = |chat_id: &str, device: Option<String>| {
        let mut op = serde_json::json!({
            "op": "createChat", "chatId": chat_id, "spaceId": "sp-app", "parentChatId": "chat-1",
            "config": { "harness": "mock", "sandbox": "workspace-write", "access": "full-access" },
        });
        if let Some(device) = device {
            op["deviceId"] = serde_json::json!(device);
        }
        wavex_rpc::with_caller(
            wavex_rpc::Caller::Agent { chat: None },
            rpc.handle(methods::MUTATE, op),
        )
    };
    agent_creates("side-here", Some(core.workspace.device_id().to_owned()))
        .await
        .unwrap();
    assert_eq!(
        core.workspace.chat("side-here").unwrap().unwrap().device_id,
        core.workspace.device_id()
    );
    agent_creates("side-there", Some("cloud-s-chat-1".into()))
        .await
        .unwrap();
    assert_eq!(
        core.workspace
            .chat("side-there")
            .unwrap()
            .unwrap()
            .device_id,
        "cloud-s-chat-1"
    );
    agent_creates("side-unnamed", None).await.unwrap();
    assert_eq!(
        core.workspace
            .chat("side-unnamed")
            .unwrap()
            .unwrap()
            .device_id,
        "cloud-s-chat-1"
    );

    let session_bodies = |chat_id: &str| -> Vec<serde_json::Value> {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|(request, _)| request.starts_with("POST ") && request.ends_with("/sessions"))
            .filter_map(|(_, body)| serde_json::from_str::<serde_json::Value>(body).ok())
            .filter(|body| body["chatId"] == chat_id)
            .collect()
    };
    assert_eq!(session_bodies("chat-1")[0]["reach"], "isolated");
    create(&client, serde_json::json!({
        "chatId": "chat-devices", "spaceId": "sp-app", "cloud": true, "cloudReach": "devices"
    })).await.unwrap();
    assert_eq!(session_bodies("chat-devices")[0]["reach"], "devices");
    create(
        &client,
        serde_json::json!({
        "chatId": "chat-isolated", "spaceId": "sp-app", "cloud": true, "cloudReach": "isolated" }),
    )
    .await
    .unwrap();
    assert_eq!(session_bodies("chat-isolated")[0]["reach"], "isolated");
    wavex_rpc::with_caller(
        wavex_rpc::Caller::Agent { chat: None },
        rpc.handle(
            methods::MUTATE,
            serde_json::json!({
                "op": "createChat", "chatId": "chat-by-agent", "spaceId": "sp-app",
                "cloud": true, "cloudReach": "devices",
                "config": { "harness": "mock", "sandbox": "workspace-write", "access": "full-access" },
            }),
        ),
    )
    .await
    .unwrap();
    assert_eq!(session_bodies("chat-by-agent")[0]["reach"], "isolated");

    create(
        &client,
        serde_json::json!({ "chatId": "chat-local", "spaceId": "sp-app" }),
    )
    .await
    .unwrap();
    assert_eq!(
        core.workspace
            .chat("chat-local")
            .unwrap()
            .unwrap()
            .device_id,
        core.workspace.device_id()
    );

    for (chat_id, space_id, message) in [
        ("chat-plain", "sp-plain", "no GitHub repository"),
        ("chat-other", "sp-other", "Cloud can't reach someone/else"),
        (
            "chat-fail",
            "sp-app",
            "Couldn't start a Cloud session: Cloud is down",
        ),
    ] {
        let failed = create(
            &client,
            serde_json::json!({
            "chatId": chat_id, "spaceId": space_id, "cloud": true }),
        )
        .await
        .unwrap_err();
        assert!(failed.to_string().contains(message), "{failed}");
        assert!(core.workspace.chat(chat_id).unwrap().is_none());
    }

    let sessions: Vec<serde_json::Value> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|(request, _)| request.starts_with("POST ") && request.ends_with("/sessions"))
        .map(|(_, body)| serde_json::from_str(body).unwrap())
        .collect();
    let summary: Vec<(&str, &str, &str, Option<&str>)> = sessions
        .iter()
        .map(|body| {
            (
                body["chatId"].as_str().unwrap(),
                body["spaceId"].as_str().unwrap(),
                body["repo"]["cloneUrl"].as_str().unwrap(),
                body["branch"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("chat-1", "sp-app", "https://github.com/acme/app.git", None),
            (
                "chat-2",
                "sp-app",
                "https://github.com/acme/app.git",
                Some("dev")
            ),
            ("chat-devices", "sp-app", "https://github.com/acme/app.git", None),
            (
                "chat-isolated",
                "sp-app",
                "https://github.com/acme/app.git",
                None
            ),
            (
                "chat-by-agent",
                "sp-app",
                "https://github.com/acme/app.git",
                None
            ),
            (
                "chat-fail",
                "sp-app",
                "https://github.com/acme/app.git",
                None
            ),
        ]
    );
    core.shutdown().await;
}

#[tokio::test]
async fn cloud_branches_are_github_branches_default_first() {
    let (edge_url, seen) = scripted_edge(cloud_edge).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        dir.path(),
        Arc::new(default_registry()),
        HarnessId::Mock,
        Some(EdgeConfig::with_static_token(edge_url, "dev-user")),
    )
    .unwrap();
    let client = memory_client(core.rpc_service());
    let refs: Vec<wavex_proto::RepoRef> = client
        .call_as(
            methods::LIST_CLOUD_BRANCHES,
            serde_json::json!({ "repo": "acme/app", "defaultBranch": "main" }),
        )
        .await
        .unwrap();
    let names: Vec<(&str, bool)> = refs.iter().map(|r| (r.name.as_str(), r.current)).collect();
    assert_eq!(
        names,
        [("main", true), ("dev", false), ("feature/x", false)]
    );
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|(r, _)| !r.contains("/device/"))
    );
    core.shutdown().await;
}

#[tokio::test]
async fn catalogs_for_cloud_devices_are_answered_here() {
    let (edge_url, seen) = scripted_edge(cloud_edge).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        dir.path(),
        Arc::new(default_registry()),
        HarnessId::Mock,
        Some(EdgeConfig::with_static_token(edge_url, "dev-user")),
    )
    .unwrap();
    core.workspace.upsert_device_row(&wavex_proto::Device {
        id: "cloud-acct".into(),
        name: "Cloud".into(),
        platform: "cloud".into(),
        // Keep the background presence probe out of the catalog request log.
        // A row with no heartbeat triggers an unrelated GET /device/.../status.
        last_seen_at: Some(chrono::Utc::now()),
        created_at: None,
        version: None,
        cursor_sdk_version: None,
        capabilities: vec![wavex_proto::CLOUD_ACCOUNT_CAPABILITY.into()],
        placement: Default::default(),
    });
    let client = memory_client(core.rpc_service());

    for target in ["cloud-acct", "cloud-s-chat-1"] {
        let harnesses: Vec<serde_json::Value> = client
            .call_as(
                methods::LIST_HARNESSES,
                serde_json::json!({ "targetDeviceId": target }),
            )
            .await
            .unwrap();
        let mut ids: Vec<&str> = harnesses.iter().filter_map(|h| h["id"].as_str()).collect();
        ids.sort_unstable();
        let mut cloud: Vec<&str> = wavex_proto::CLOUD_HARNESSES.to_vec();
        cloud.sort_unstable();
        assert_eq!(ids, cloud, "{harnesses:?}");
        assert!(harnesses.iter().all(|h| h["installed"] == true));
    }
    let refused = client
        .call_as::<serde_json::Value>(
            methods::LIST_MODELS,
            serde_json::json!({ "targetDeviceId": "cloud-acct", "harness": "mock" }),
        )
        .await
        .unwrap_err();
    assert!(
        refused.to_string().contains("doesn't run on Cloud"),
        "{refused}"
    );

    for target in ["cloud-s-chat-1", "cloud"] {
        let snapshot: serde_json::Value = client
            .call_as(
                methods::LIST_AGENT_ACCOUNTS,
                serde_json::json!({ "targetDeviceId": target }),
            )
            .await
            .unwrap();
        let codex: Vec<&serde_json::Value> = snapshot["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["harness"] == "codex")
            .collect();
        assert_eq!(codex.len(), 1, "{target}: {snapshot}");
        assert_eq!(codex[0]["id"], "codex:a1");
        assert_eq!(codex[0]["active"], true);
    }

    for (target, harness, id) in [
        ("cloud-s-chat-1", "codex", "cloud-codex"),
        ("cloud-s-chat-1", "claude-code", "cloud-opus"),
        ("cloud-acct", "claude-code", "cloud-opus"),
    ] {
        let models: Vec<serde_json::Value> = client
            .call_as(
                methods::LIST_MODELS,
                serde_json::json!({ "targetDeviceId": target, "harness": harness }),
            )
            .await
            .unwrap();
        let ids: Vec<&str> = models.iter().filter_map(|m| m["id"].as_str()).collect();
        assert_eq!(ids, [id], "{target} {harness}");
    }
    MODELS_UP.store(false, std::sync::atomic::Ordering::SeqCst);
    let kept: Vec<serde_json::Value> = client
        .call_as(
            methods::LIST_MODELS,
            serde_json::json!({ "targetDeviceId": "cloud-s-chat-1", "harness": "codex" }),
        )
        .await
        .unwrap();
    MODELS_UP.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(kept[0]["id"], "cloud-codex");
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|(r, _)| !r.contains("cloud-s-chat-1")),
        "no request names the machine"
    );

    let folders = client
        .call_as::<serde_json::Value>(
            methods::LIST_FOLDERS,
            serde_json::json!({ "targetDeviceId": "cloud-acct", "path": "/" }),
        )
        .await
        .unwrap_err();
    assert!(folders.to_string().contains("isn't a machine"), "{folders}");
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|(r, _)| !r.contains("/device/"))
    );
    core.shutdown().await;
}

#[tokio::test]
async fn cloud_agent_settings_are_the_accounts_and_answered_here() {
    use wavex_rpc::RpcService;
    let (edge_url, seen) = scripted_edge(cloud_edge).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        dir.path(),
        Arc::new(default_registry()),
        HarnessId::Mock,
        Some(EdgeConfig::with_static_token(edge_url, "dev-user")),
    )
    .unwrap();
    let client = memory_client(core.rpc_service());

    let got: serde_json::Value = client
        .call_as(methods::GET_WAVEX_MCP_ONLY, serde_json::json!({ "targetDeviceId": "cloud" }))
        .await
        .unwrap();
    assert_eq!(got["on"], serde_json::json!([]), "{got}");
    let supported: Vec<&str> = got["supported"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
    assert!(supported.contains(&"codex") && supported.contains(&"claude-code"), "{got}");

    let set: serde_json::Value = client
        .call_as(
            methods::SET_WAVEX_MCP_ONLY,
            serde_json::json!({ "targetDeviceId": "cloud", "harness": "codex", "enabled": true }),
        )
        .await
        .unwrap();
    assert_eq!(set["on"], serde_json::json!(["codex"]));
    let _: serde_json::Value = client
        .call_as(
            methods::SET_NATIVE_SUBAGENTS,
            serde_json::json!({ "targetDeviceId": "cloud-s-chat-1", "harness": "claude-code", "enabled": false }),
        )
        .await
        .unwrap();
    let native: serde_json::Value = client
        .call_as(methods::GET_NATIVE_SUBAGENTS, serde_json::json!({ "targetDeviceId": "cloud" }))
        .await
        .unwrap();
    assert_eq!(native["off"], serde_json::json!(["claude-code"]), "{native}");
    let choices = core.workspace.cloud_agent_choices(HarnessId::Codex);
    assert_eq!(choices.wavex_mcp_only, Some(true));
    let here: serde_json::Value = client.call_as(methods::GET_WAVEX_MCP_ONLY, serde_json::json!({})).await.unwrap();
    assert_eq!(here["on"], serde_json::json!([]), "{here}");

    let refused = client
        .call_as::<serde_json::Value>(
            methods::SET_CODE_MODE,
            serde_json::json!({ "targetDeviceId": "cloud", "harness": "claude-code", "enabled": true }),
        )
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("can't change that on Cloud"), "{refused}");

    for caller in [
        wavex_rpc::Caller::Peer { device: None, user: Some(core.workspace.owner().to_owned()), runner: false },
        wavex_rpc::Caller::Agent { chat: None },
    ] {
        let service = core.rpc_service();
        let (set, got) = wavex_rpc::with_caller(caller.clone(), async move {
            let set = service
                .handle(
                    methods::SET_WAVEX_MCP_ONLY,
                    serde_json::json!({ "targetDeviceId": "cloud", "harness": "codex", "enabled": false }),
                )
                .await;
            let got = service
                .handle(methods::GET_WAVEX_MCP_ONLY, serde_json::json!({ "targetDeviceId": "cloud" }))
                .await;
            (set.err().map(|e| e.to_string()), got.is_ok())
        })
        .await;
        assert!(set.is_some_and(|e| e.contains("Wavex's own window")), "{caller:?}");
        assert!(got, "{caller:?}");
    }
    let legacy = core.rpc_service();
    let legacy_read = wavex_rpc::with_caller(wavex_rpc::Caller::peer(None),
        legacy.handle(methods::GET_WAVEX_MCP_ONLY, serde_json::json!({ "targetDeviceId": "cloud" }))).await;
    assert!(legacy_read.is_ok());
    assert_eq!(core.workspace.cloud_agent_choices(HarnessId::Codex).wavex_mcp_only, Some(true));
    assert!(seen.lock().unwrap().iter().all(|(r, _)| !r.contains("/device/")), "no machine dialed");
    core.shutdown().await;
}

#[tokio::test]
async fn deleting_a_cloud_chat_deletes_its_machine() {
    let (edge_url, seen) = mock_edge().await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        dir.path(),
        Arc::new(default_registry()),
        HarnessId::Mock,
        Some(EdgeConfig::with_static_token(edge_url, "dev-user")),
    )
    .unwrap();
    let client = memory_client(core.rpc_service());
    let cwd = dir.path().display().to_string();
    for (chat, device) in [
        ("cloud-chat", "cloud-session-1".to_string()),
        ("mac-chat", core.workspace.device_id().to_string()),
    ] {
        core.workspace
            .create_chat(chat, None, Some(&device), None, Some(cwd.clone()))
            .unwrap();
    }
    let org = core.workspace.org_id().to_string();
    let deletes = |seen: &Seen| {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|(request, _)| request.starts_with("DELETE "))
            .map(|(request, _)| request.clone())
            .collect::<Vec<_>>()
    };

    for chat in ["mac-chat", "cloud-chat"] {
        client
            .call_as::<serde_json::Value>(
                methods::MUTATE,
                serde_json::json!({ "op": "deleteChat", "chatId": chat }),
            )
            .await
            .unwrap();
    }
    let expected = format!("DELETE /cloud/{org}/sessions/cloud-chat");
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !deletes(&seen).contains(&expected) {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{expected} not called: {:?}", deletes(&seen)));
    assert_eq!(
        deletes(&seen),
        vec![expected],
        "only the Cloud chat's machine"
    );
    core.shutdown().await;
}

#[tokio::test]
async fn provider_switch_is_refused_for_a_host_that_cannot_switch() {
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        dir.path(),
        Arc::new(default_registry()),
        HarnessId::Mock,
        None,
    )
    .unwrap();
    let client = memory_client(core.rpc_service());
    let config =
        |harness: &str| serde_json::json!({ "harness": harness, "sandbox": "workspace-write" });
    let cwd = dir.path().display().to_string();
    for (chat, device) in [
        ("old-host-chat", "cloud-old-machine".to_string()),
        ("own-chat", core.workspace.device_id().to_string()),
    ] {
        core.workspace
            .create_chat(
                chat,
                None,
                Some(&device),
                Some(serde_json::from_value(config("claude-code")).unwrap()),
                Some(cwd.clone()),
            )
            .unwrap();
    }
    let switch = |chat: &str, harness: &str| {
        client.call_as::<serde_json::Value>(
            methods::MUTATE,
            serde_json::json!({ "op": "setChatConfig", "chatId": chat, "config": config(harness) }),
        )
    };
    let refused = switch("old-host-chat", "codex")
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("newer Wavex"), "{refused}");
    switch("old-host-chat", "claude-code").await.unwrap();
    switch("own-chat", "codex").await.unwrap();
    core.shutdown().await;
}

#[tokio::test]
async fn github_logins_are_listed_and_changed_one_at_a_time() {
    fn login(slot: &str, account: &str, active: bool) -> serde_json::Value {
        serde_json::json!({
            "slot": slot, "status": "connected", "active": active, "kind": "github",
            "account": account, "avatarUrl": format!("https://github.com/{account}.png?size=64"),
            "authorizedDevices": ["cloud-acct"], "createdAt": 1, "updatedAt": 2
        })
    }
    let (edge_url, seen) = scripted_edge(|request, _body| {
        if request.starts_with("GET ") && request.ends_with("/accounts/github") {
            let accounts = [login("awork", "work-me", false), login("ahome", "home-me", true)];
            return (200, serde_json::json!({ "accounts": accounts }).to_string());
        }
        if request.starts_with("DELETE ") && request.ends_with("/accounts/github/awork") {
            let accounts = [login("ahome", "home-me", true)];
            return (200, serde_json::json!({ "accounts": accounts }).to_string());
        }
        if request.starts_with("POST ") && request.ends_with("/accounts/github/active") {
            let accounts = [login("awork", "work-me", true), login("ahome", "home-me", false)];
            return (200, serde_json::json!({ "accounts": accounts }).to_string());
        }
    if request.starts_with("GET /vault/") && request.contains("/accounts/") {
        if request.ends_with("/accounts/codex") {
            return (
                200,
                r#"{"accounts":[{"slot":"a1","status":"connected","active":true,"kind":"oauth","account":"me@example.com","email":"me@example.com","authorizedDevices":["cloud-acct"],"createdAt":1,"updatedAt":1}]}"#
                    .into(),
            );
        }
        if request.contains("/usage") {
            return (404, r#"{"error":"not_found","message":"no usage"}"#.into());
        }
        return (200, r#"{"accounts":[]}"#.into());
    }
    if request.starts_with("GET ") && request.contains("/github/repos") {
            let reply = serde_json::json!({
                "repos": [{
                    "fullName": "work-org/api", "cloneUrl": "https://github.com/work-org/api.git",
                    "defaultBranch": "main", "private": true, "pushedAt": 1,
                    "installationId": 100, "account": "work-me", "accounts": ["work-me", "home-me"]
                }, {
                    "fullName": "old/shape", "cloneUrl": "https://github.com/old/shape.git",
                    "defaultBranch": "main", "private": false, "pushedAt": 0
                }],
                "installations": [{ "id": 100, "target": "work-org", "reachedBy": ["work-me", "home-me"] }]
            });
            return (200, reply.to_string());
        }
        if request.starts_with("POST ") && request.contains("/github/device/flow1") {
            return (
                200,
                r#"{"state":"connected","account":"work-me","alreadyConnected":true}"#.into(),
            );
        }
        if request.starts_with("GET /cloud/") {
            return (200, r#"{"state":"ready","deviceId":"cloud-acct","available":true}"#.into());
        }
        (404, r#"{"error":"not_found","message":"no route"}"#.into())
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        dir.path(),
        Arc::new(default_registry()),
        HarnessId::Mock,
        Some(EdgeConfig::with_static_token(edge_url, "dev-user")),
    )
    .unwrap();
    let client = memory_client(core.rpc_service());

    let listed: serde_json::Value = client
        .call_as(methods::GITHUB_ACCOUNTS, serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(listed["accounts"][0]["account"], "work-me");
    assert_eq!(
        listed["accounts"][0]["avatarUrl"],
        "https://github.com/work-me.png?size=64"
    );
    assert_eq!(listed["accounts"][1]["active"], true);

    let left: serde_json::Value = client
        .call_as(
            methods::GITHUB_ACCOUNT_FORGET,
            serde_json::json!({ "slot": "awork" }),
        )
        .await
        .unwrap();
    assert_eq!(left["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(left["accounts"][0]["account"], "home-me");

    let picked: serde_json::Value = client
        .call_as(
            methods::GITHUB_ACCOUNT_ACTIVATE,
            serde_json::json!({ "slot": "awork" }),
        )
        .await
        .unwrap();
    assert_eq!(picked["accounts"][0]["active"], true);

    for method in [
        methods::GITHUB_ACCOUNT_FORGET,
        methods::GITHUB_ACCOUNT_ACTIVATE,
    ] {
        let refused = client
            .call(
                method,
                serde_json::json!({ "slot": "../credentials/github" }),
            )
            .await;
        assert!(refused.is_err(), "{method}");
    }

    let repos: serde_json::Value = client
        .call_as(methods::LIST_GITHUB_REPOS, serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(repos["repos"][0]["account"], "work-me");
    assert_eq!(
        repos["repos"][0]["accounts"],
        serde_json::json!(["work-me", "home-me"])
    );
    assert_eq!(repos["repos"][0]["installationId"], 100);
    assert_eq!(repos["repos"][1]["fullName"], "old/shape");
    assert!(repos["repos"][1].get("account").is_none());

    let polled: serde_json::Value = client
        .call_as(
            methods::GITHUB_CONNECT_POLL,
            serde_json::json!({ "flowId": "flow1" }),
        )
        .await
        .unwrap();
    assert_eq!(polled["alreadyConnected"], true);

    let seen = seen.lock().unwrap().clone();
    let org = core.workspace.org_id().to_string();
    for wanted in [
        format!("GET /vault/{org}/accounts/github"),
        format!("DELETE /vault/{org}/accounts/github/awork"),
        format!("POST /vault/{org}/accounts/github/active"),
    ] {
        assert!(
            seen.iter().any(|(request, _)| *request == wanted),
            "{wanted}: {seen:?}"
        );
    }
    assert!(
        !seen
            .iter()
            .any(|(request, _)| request.contains("credentials/github"))
    );
    core.shutdown().await;
}

#[tokio::test]
async fn a_message_that_waited_days_for_its_machine_goes_once_when_woken() {
    use wavex_doc::{SessionCommandEntry, SessionCommandPayload, SessionCommandStatus};
    let (edge_url, seen) = scripted_edge(|request, _| {
        if request.contains("/wake") {
            return (
                200,
                r#"{"chatId":"cloud-chat","deviceId":"cloud-s1","spaceId":"sp","state":"starting","createdAt":1,"machine":"xlarge"}"#
                    .to_string(),
            );
        }
        (404, r#"{"error":"not_found"}"#.to_string())
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        dir.path(),
        Arc::new(default_registry()),
        HarnessId::Mock,
        Some(EdgeConfig::with_static_token(edge_url, "dev-user")),
    )
    .unwrap();
    let client = memory_client(core.rpc_service());
    let cwd = dir.path().display().to_string();
    core.workspace
        .create_chat("cloud-chat", None, Some("cloud-session-1"), None, Some(cwd))
        .unwrap();
    let handle = core.doc_host.open("cloud-chat").unwrap();
    const DAY: i64 = 24 * 60 * 60 * 1000;
    let now = chrono::Utc::now().timestamp_millis();
    let run = |prompt: &str, message: &str| SessionCommandPayload::Run {
        request: wavex_proto::RunRequest {
            mcp: None,
            prompt: prompt.into(),
            harness: None,
            model: None,
            reasoning: None,
            model_options: Default::default(),
            cwd: "/tmp".into(),
            sandbox: wavex_proto::SandboxLevel::WorkspaceWrite,
            auto_approve: true,
            access: Default::default(),
            plan: false,
            code_mode: false,
            wavex_mcp_only: false,
            attachments: Vec::new(),
            worktree: None,
            resume: None,
            env: Default::default(),
            extra_mcp: Vec::new(),
            system_instructions: None,
            disable_native_subagents: false,
        },
        message_id: message.into(),
    };
    for (id, message, issued_at) in [
        ("cmd-ten-days", "m-ten-days", now - 10 * DAY),
        ("cmd-nearly", "m-nearly", now - DAY + 10 * 60 * 1000),
        ("cmd-an-hour", "m-an-hour", now - 60 * 60 * 1000),
    ] {
        handle
            .doc()
            .queue_command(&SessionCommandEntry {
                id: id.into(),
                payload: run("Fix the flaky test", message),
                issued_by: "phone".into(),
                issued_at,
                based_on: None,
                expires_at: Some(issued_at + DAY),
                status: SessionCommandStatus::Pending,
                resolution: None,
            })
            .unwrap();
    }
    let attempts = |message: &str| -> Vec<SessionCommandEntry> {
        handle
            .doc()
            .read_commands()
            .unwrap()
            .into_iter()
            .filter(|c| {
                matches!(&c.payload,
                    SessionCommandPayload::Run { message_id, .. } if message_id == message)
            })
            .collect()
    };
    let wake = || async {
        let _: wavex_proto::CloudSession = client
            .call_as(
                methods::CLOUD_SESSION_WAKE,
                serde_json::json!({ "chatId": "cloud-chat", "machine": "xlarge" }),
            )
            .await
            .unwrap();
    };

    wake().await;
    let old = attempts("m-ten-days");
    assert_eq!(old.len(), 2, "the original and one re-issue: {old:?}");
    assert_eq!(old[0].status, SessionCommandStatus::Rejected);
    let why = old[0].resolution.clone().unwrap_or_default();
    assert!(why.contains("ran out"), "{why}");
    let again = &old[1];
    assert_eq!(again.payload, old[0].payload, "the same message, as it was");
    assert!(again.issued_at >= now, "its clock starts at the wake");
    assert!(
        again.effective_expiry() > chrono::Utc::now().timestamp_millis() + DAY / 2,
        "a full clock from now: {again:?}"
    );
    assert_eq!(attempts("m-nearly").len(), 2, "one about to run out goes again too");
    assert_eq!(
        attempts("m-an-hour").len(),
        1,
        "one still within its time goes as it is"
    );

    wake().await;
    assert_eq!(attempts("m-ten-days").len(), 2);
    assert_eq!(attempts("m-nearly").len(), 2);
    assert_eq!(attempts("m-an-hour").len(), 1);
    let wakes = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|(request, _)| request.ends_with("/sessions/cloud-chat/wake"))
        .count();
    assert_eq!(wakes, 2, "both wakes reached the edge");
    core.shutdown().await;
}

/// The edge's `/servers/{org}` as far as the engine asks it: two servers
/// kept, one of them still expected; a new one comes with its code.
fn servers_edge(request: &str, body: &str) -> (u16, String) {
    if request.starts_with("GET /servers/") {
        return (
            200,
            r#"{"devices":[{"deviceId":"srv-up","name":"build box","addedBy":"user_a","enrolled":true,"createdAt":1,"enrolledAt":2},{"deviceId":"srv-wait","addedBy":"user_a","enrolled":false,"createdAt":3}]}"#
                .into(),
        );
    }
    if request.starts_with("POST /servers/") {
        let asked: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
        let mut added = serde_json::json!({
            "deviceId": "srv-new", "addedBy": "user_a", "enrolled": false, "createdAt": 4,
            "code": "ABCD-EFGH", "expiresAt": 600_004,
        });
        if let Some(name) = asked.get("name") {
            added["name"] = name.clone();
        }
        return (200, added.to_string());
    }
    if request.starts_with("DELETE /servers/") {
        if request.ends_with("/srv-gone") {
            return (404, r#"{"error":"not_found","message":"No such server."}"#.into());
        }
        if request.ends_with("/srv-broken") {
            return (500, r#"{"error":"internal","message":"Try again in a moment."}"#.into());
        }
        return (200, r#"{"ok":true}"#.into());
    }
    (404, r#"{"error":"not_found","message":"no route"}"#.into())
}

#[tokio::test]
async fn the_person_lists_adds_and_removes_their_servers_and_nobody_else_does() {
    use wavex_rpc::{Caller, RpcError, RpcService as _};
    let (edge_url, seen) = scripted_edge(servers_edge).await;
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        dir.path(),
        Arc::new(default_registry()),
        HarnessId::Mock,
        Some(EdgeConfig::with_static_token(edge_url, "dev-user")),
    )
    .unwrap();
    let client = memory_client(core.rpc_service());
    let rpc = core.rpc_service();
    let org = core.workspace.org_id().to_string();
    let asked_of_the_edge = || -> Vec<(String, String)> {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|(request, _)| request.contains(" /servers/"))
            .cloned()
            .collect()
    };

    // Asked of the edge by this device, whatever device the call names.
    let listed: serde_json::Value = client
        .call_as(methods::LIST_SERVERS, serde_json::json!({ "targetDeviceId": "some-other-device" }))
        .await
        .unwrap();
    let servers = listed["servers"].as_array().unwrap();
    assert_eq!(servers.len(), 2, "{listed}");
    assert_eq!((servers[0]["deviceId"].as_str(), servers[0]["name"].as_str()), (Some("srv-up"), Some("build box")));
    assert_eq!((servers[0]["enrolled"].as_bool(), servers[0]["enrolledAt"].as_i64()), (Some(true), Some(2)));
    assert_eq!(servers[1]["deviceId"], "srv-wait");
    assert_eq!(servers[1]["enrolled"], false);
    assert!(servers[1].get("name").is_none(), "{listed}");

    // The answer holds the code the person types on the server, and when it runs out.
    let added: serde_json::Value = client
        .call_as(methods::ADD_SERVER, serde_json::json!({ "name": "  rack 2  " }))
        .await
        .unwrap();
    assert_eq!(
        (added["deviceId"].as_str(), added["code"].as_str(), added["expiresAt"].as_i64()),
        (Some("srv-new"), Some("ABCD-EFGH"), Some(600_004)),
        "{added}"
    );
    assert_eq!((added["name"].as_str(), added["enrolled"].as_bool()), (Some("rack 2"), Some(false)), "{added}");
    // A server needs no name: none given, or only spaces, is none sent.
    for unnamed in [serde_json::Value::Null, serde_json::json!({}), serde_json::json!({ "name": "   " })] {
        let added: wavex_proto::AddedServer = client.call_as(methods::ADD_SERVER, unnamed).await.unwrap();
        assert_eq!((added.server.name, added.code.as_str()), (None, "ABCD-EFGH"));
    }
    let longest = "ä".repeat(wavex_proto::MAX_SERVER_NAME_CHARS);
    let added: wavex_proto::AddedServer =
        client.call_as(methods::ADD_SERVER, serde_json::json!({ "name": longest })).await.unwrap();
    assert_eq!(added.server.name.as_deref(), Some(longest.as_str()), "a name is counted in characters");

    // One the edge no longer knows is gone already.
    for device in ["srv-up", "srv-gone"] {
        let _: serde_json::Value = client
            .call_as(methods::REMOVE_SERVER, serde_json::json!({ "deviceId": device }))
            .await
            .unwrap();
    }
    let posts: Vec<serde_json::Value> = asked_of_the_edge()
        .iter()
        .filter(|(request, _)| *request == format!("POST /servers/{org}"))
        .map(|(_, body)| serde_json::from_str(body).unwrap())
        .collect();
    assert_eq!(
        posts,
        vec![
            serde_json::json!({ "name": "rack 2" }),
            serde_json::json!({}),
            serde_json::json!({}),
            serde_json::json!({}),
            serde_json::json!({ "name": longest }),
        ]
    );
    let requests: Vec<String> = asked_of_the_edge().into_iter().map(|(request, _)| request).collect();
    for wanted in [
        format!("GET /servers/{org}"),
        format!("DELETE /servers/{org}/srv-up"),
        format!("DELETE /servers/{org}/srv-gone"),
    ] {
        assert!(requests.contains(&wanted), "{wanted}: {requests:?}");
    }
    let before = requests.len();

    // What isn't a server's id, or a name too long, never reaches the edge.
    for (method, params) in [
        (methods::REMOVE_SERVER, serde_json::json!({ "deviceId": "mac-1" })),
        (methods::REMOVE_SERVER, serde_json::json!({ "deviceId": "srv-" })),
        (methods::REMOVE_SERVER, serde_json::json!({ "deviceId": "srv-a/../b" })),
        (methods::REMOVE_SERVER, serde_json::json!({})),
        (methods::ADD_SERVER, serde_json::json!({ "name": format!("{longest}ä") })),
    ] {
        let refused = rpc.handle(method, params.clone()).await.err().unwrap();
        assert!(matches!(refused, RpcError::BadParams(_)), "{method} {params}: {refused}");
    }

    // Only the person lets a server in or sends one away: no agent, and no machine.
    for caller in [
        Caller::Agent { chat: None },
        Caller::Agent { chat: Some("chat-1".into()) },
        Caller::Peer { device: Some("cloud-s1".into()), user: Some("user_a".into()), runner: true },
    ] {
        for (method, params) in [
            (methods::LIST_SERVERS, serde_json::json!({})),
            (methods::ADD_SERVER, serde_json::json!({ "name": "theirs" })),
            (methods::REMOVE_SERVER, serde_json::json!({ "deviceId": "srv-up" })),
        ] {
            let refused = wavex_rpc::with_caller(caller.clone(), rpc.handle(method, params)).await;
            assert!(refused.is_err(), "{caller:?} {method}");
        }
    }
    assert_eq!(asked_of_the_edge().len(), before, "none of that reached the edge: {:?}", asked_of_the_edge());

    // Another of the person's own devices asks as the person does here.
    let phone = Caller::Peer { device: Some("phone".into()), user: Some("user_a".into()), runner: false };
    assert!(wavex_rpc::with_caller(phone, rpc.handle(methods::LIST_SERVERS, serde_json::json!({}))).await.is_ok());
    core.shutdown().await;
}

#[tokio::test]
async fn a_server_sent_away_takes_its_device_with_it_even_while_it_is_on() {
    let (edge_url, seen) = scripted_edge(servers_edge).await;
    let engine = |dir: &std::path::Path, id: &str, edge: Option<EdgeConfig>| {
        std::fs::write(dir.join("device-id"), id).unwrap();
        EngineCore::assemble(dir, Arc::new(default_registry()), HarnessId::Mock, edge).unwrap()
    };
    let (desk_dir, server_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let desk = engine(desk_dir.path(), "desk", Some(EdgeConfig::with_static_token(edge_url, "dev-user")));
    // The server itself, on and in the same workspace: what keeps its card "online".
    let server = engine(server_dir.path(), "srv-up", None);
    let link = wavex_sync::registry::mock_server::MockRegistryServer::start().await;
    server.workspace.connect_registry_url(&link.url());
    let client = memory_client(desk.rpc_service());
    let org = desk.workspace.org_id().to_string();
    for id in ["srv-old", "srv-broken", "srv-gone"] {
        let row: wavex_proto::Device = serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "platform": "linux", "lastSeenAt": null,
        }))
        .unwrap();
        desk.workspace.upsert_device_row(&row);
    }
    let rows = || -> Vec<String> {
        desk.workspace.read_devices().unwrap_or_default().into_iter().map(|d| d.id).collect()
    };
    let has = |id: &str| rows().iter().any(|row| row == id);
    // An engine with an edge keeps trying the edge's own room, and that try
    // giving way takes a first link to this room down with it: link again
    // until one holds.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut linked: Option<tokio::time::Instant> = None;
    while !(has("srv-up") && desk.workspace.peer_liveness("srv-up") == wavex_rpc::PeerLiveness::Live) {
        if !desk.workspace.connected() && linked.is_none_or(|at| at.elapsed() > std::time::Duration::from_millis(500)) {
            desk.workspace.connect_registry_url(&link.url());
            linked = Some(tokio::time::Instant::now());
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the server never showed as on: {:?}, {:?}, the server's own rows {:?}",
            rows(),
            desk.workspace.peer_liveness("srv-up"),
            server.workspace.read_devices().unwrap_or_default().into_iter().map(|d| d.id).collect::<Vec<_>>(),
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    // A chat it hosts and an agent at home on it: what its going leaves behind.
    let _: serde_json::Value = client
        .call_as(methods::MUTATE, serde_json::json!({ "op": "createChat", "chatId": "on-server", "deviceId": "srv-up" }))
        .await
        .unwrap();
    let _: serde_json::Value = client
        .call_as(
            methods::MUTATE,
            serde_json::json!({ "op": "saveAgent", "agentId": "rack", "agent": { "name": "Rack", "homeDeviceId": "srv-up" } }),
        )
        .await
        .unwrap();
    let remove = |id: &'static str| {
        let client = &client;
        async move {
            client
                .call(methods::REMOVE_SERVER, serde_json::json!({ "deviceId": id }))
                .await
                .map(drop)
                .map_err(|error| error.to_string())
        }
    };

    // Removed as any other device is, one that is on stays: that is what
    // sending a server away must not wait for.
    let by_hand = client
        .call(methods::MUTATE, serde_json::json!({ "op": "removeDevice", "deviceId": "srv-up" }))
        .await
        .unwrap_err()
        .to_string();
    assert!(by_hand.contains("device_online"), "{by_hand}");

    // What the edge couldn't sign out keeps its device: it is still a server of the account.
    let failed = remove("srv-broken").await.unwrap_err();
    assert!(failed.contains("Try again in a moment."), "{failed}");
    assert!(has("srv-broken"), "{:?}", rows());

    // Signed out, its device is gone in the same call: on, off, or already unknown to the edge.
    for id in ["srv-up", "srv-old", "srv-gone"] {
        remove(id).await.unwrap();
        assert!(!has(id), "{id}: {:?}", rows());
        assert_eq!(desk.workspace.peer_liveness(id), wavex_rpc::PeerLiveness::Dark, "{id}");
        assert!(seen.lock().unwrap().iter().any(|(request, _)| *request == format!("DELETE /servers/{org}/{id}")));
    }
    assert!(has("desk") && has("srv-broken"), "{:?}", rows());
    // Nothing else went with it: its chat can still be read, and its agent
    // is still the person's, waiting for another computer.
    assert!(desk.workspace.chat("on-server").unwrap().is_some());
    let agents = desk.workspace.read_agents();
    let rack = agents.iter().find(|agent| agent.id == "rack").expect("the agent stays");
    assert_eq!(rack.home_device_id, "srv-up");
    // Sent away again, there is nothing left to take and nothing to complain of.
    remove("srv-up").await.unwrap();

    drop(link);
    server.shutdown().await;
    desk.shutdown().await;
}

#[tokio::test]
async fn without_an_edge_there_are_no_servers_and_none_can_be_added() {
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock, None).unwrap();
    let client = memory_client(core.rpc_service());

    let listed: serde_json::Value = client.call_as(methods::LIST_SERVERS, serde_json::json!({})).await.unwrap();
    assert_eq!(listed, serde_json::json!({ "servers": [] }));
    for (method, params) in [
        (methods::ADD_SERVER, serde_json::json!({ "name": "rack 2" })),
        (methods::REMOVE_SERVER, serde_json::json!({ "deviceId": "srv-up" })),
    ] {
        let failed = client.call(method, params).await.unwrap_err().to_string();
        assert!(failed.contains("Sign in from Settings"), "{method}: {failed}");
        assert!(failed.contains("server"), "{method}: {failed}");
    }
    core.shutdown().await;
}
