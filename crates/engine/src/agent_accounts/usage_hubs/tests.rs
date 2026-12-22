use super::super::provider_tests::MockServer;
use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const KEY: &str = "synthetic-management-secret";

const CLIENT: &str = "synthetic-client-secret";

#[tokio::test]
async fn hub_chat_discovery_maps_models_without_returning_secrets() {
    for legacy in [false, true] {
        let (_dir, hubs) = store();
        let server = MockServer::start(move |method, path, _| {
            assert_eq!(method, "GET");
            match path {
                "/v8/management/credentials" => reply(json!({"files":[]})),
                "/v8/management/config/access/api-keys" if legacy => (404, "{}".into()),
                "/v8/management/config/access/api-keys" => reply(json!(["", CLIENT])),
                "/v0/management/api-keys" if legacy => reply(json!({"api-keys":[CLIENT]})),
                "/v1/models" => reply(json!({"data":[
                    {"id":"claude-new"},{"id":"gpt-future"},{"id":"codex-test"},
                    {"id":"vendor/claude-test"},{"id":"gpt-future"},{"id":"other"},
                    {"id":format!("gpt-{CLIENT}")},{"id":format!("claude-{KEY}")}
                ]})),
                _ => panic!("unexpected route"),
            }
        })
        .await;
        let hub = rpc(
            &hubs,
            methods::ADD_USAGE_HUB,
            json!({
                "name":"Test","url":server.base,"managementKey":KEY,"useForChats":true
            }),
        )
        .await
        .unwrap();
        assert_eq!(hub["useForChats"], true);
        assert!(!hub.to_string().contains(CLIENT));
        let accounts = AgentAccounts::new(super::super::AgentAccountsConfig::isolated(_dir.path()));
        accounts.inner.hubs.set(hubs.clone()).ok().unwrap();
        let mut rows = vec![];
        accounts.append_hubs(&mut rows).await;
        assert_eq!(rows.len(), 2);
        assert!(!json!(rows).to_string().contains(CLIENT));
        assert_eq!(rows[0].display_name.as_deref(), Some("CLIProxyAPI · Test"));
        assert_eq!(accounts.pin_mechanism(&rows[1]), Some("env"));
        for (row, ids) in rows.iter().zip([
            ["claude-new", "vendor/claude-test"],
            ["gpt-future", "codex-test"],
        ]) {
            let models = accounts
                .hub_models(row.harness, Some(&row.id))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
                ids
            );
            let listed = accounts.activate(row.harness, &row.id).await.unwrap();
            let active: Vec<_> = listed
                .accounts
                .iter()
                .filter(|a| a.harness == row.harness && a.active)
                .collect();
            assert_eq!(active.len(), 1);
            assert_eq!(active[0].id, row.id);
        }
        assert_eq!(server.hits("GET /v1/models"), 5);
        let reopened = Hubs::open(hubs.path.clone()).unwrap();
        let entries = reopened.entries.lock().await;
        assert_eq!(entries[0].chat.as_ref().unwrap().key, CLIENT);
        drop(entries);
        let again = AgentAccounts::new(super::super::AgentAccountsConfig::isolated(_dir.path()));
        again.inner.hubs.set(reopened.clone()).ok().unwrap();
        let mut restored = vec![];
        again.append_hubs(&mut restored).await;
        assert!(restored.iter().all(|row| row.active));
        assert_eq!(restored.len(), 2);
        let env = super::super::PinRunEnvironment(again.clone());
        use crate::registry::RunEnvironment;
        let codex = restored[1].clone();
        again.select_hub(codex.harness, None).await.unwrap();
        again.set_pin_hook(Arc::new(move |harness, chat| {
            let id = (harness == codex.harness && chat == "first").then(|| codex.id.clone());
            Box::pin(async move { id })
        }));
        let mut first: wavex_proto::RunRequest = serde_json::from_value(json!({
            "prompt":"p","cwd":".","sandbox":"workspace-write"
        }))
        .unwrap();
        env.prepare(wavex_proto::HarnessId::Codex, Some("first"), &mut first)
            .await
            .unwrap();
        assert_eq!(first.env["WAVEX_CLIPROXYAPI_KEY"], CLIENT);
        for row in &restored {
            let claude = row.harness == wavex_proto::HarnessId::ClaudeCode;
            again.set_pin(row.harness, "chat", Some(&row.id));
            again.select_hub(row.harness, None).await.unwrap();
            let mut r: wavex_proto::RunRequest = serde_json::from_value(json!({
                "prompt":"p","cwd":".","sandbox":"workspace-write"
            }))
            .unwrap();
            for key in [
                "CLAUDE_CODE_OAUTH_TOKEN",
                "anthropic_api_key",
                "OPENAI_API_KEY",
                "ANTHROPIC_AUTH_TOKEN",
                "CLAUDE_CODE_USE_BEDROCK",
            ] {
                r.env.insert(key.into(), "unrelated-secret".into());
            }
            env.prepare(row.harness, Some("chat"), &mut r)
                .await
                .unwrap();
            assert!(!r.env.values().any(|v| v == "unrelated-secret" || v == KEY));
            assert!(!format!("{r:?}").contains(CLIENT));
            assert!(!json!(r).to_string().contains(CLIENT));
            assert!(
                !env.credential(row.harness, Some("chat"))
                    .await
                    .unwrap()
                    .contains(CLIENT)
            );
            if claude {
                assert_eq!(r.env["ANTHROPIC_BASE_URL"], server.base);
                assert_eq!(r.env["ANTHROPIC_AUTH_TOKEN"], CLIENT);
                assert_eq!(r.model.unwrap(), "claude-new");
            } else {
                assert_eq!(
                    r.env["WAVEX_CLIPROXYAPI_URL"],
                    format!("{}/v1", server.base)
                );
                assert_eq!(r.env["WAVEX_CLIPROXYAPI_KEY"], CLIENT);
                assert_eq!(r.model.unwrap(), "gpt-future");
            }
        }
        assert_eq!(server.hits("GET /v1/models"), 5);
        rpc(
            &reopened,
            methods::UPDATE_USAGE_HUB,
            json!({"id":hub["id"],"useForChats":false}),
        )
        .await
        .unwrap();
        assert!(
            !std::fs::read_to_string(&hubs.path)
                .unwrap()
                .contains(CLIENT)
        );
        assert!(
            again
                .hub_models(rows[0].harness, Some(&rows[0].id))
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn hub_chat_manual_key_refresh_and_last_good_catalog() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (_dir, hubs) = store();
    let step = Arc::new(AtomicUsize::new(0));
    let state = step.clone();
    let server = MockServer::start(move |_, path, _| match path {
        "/v8/management/credentials" => reply(json!({"files":[]})),
        "/v8/management/config/access/api-keys" => reply(json!([])),
        "/v1/models" => match state.load(Ordering::SeqCst) {
            0 => (401, CLIENT.into()),
            1 => reply(json!({"data":[{"id":"claude-first"}]})),
            2 => reply(json!({"data":[{"id":"claude-next"},{"id":"gpt-next"}]})),
            _ => (503, CLIENT.into()),
        },
        _ => panic!("unexpected route"),
    })
    .await;
    let mut args = json!({"url":server.base,"managementKey":KEY,"useForChats":true});
    assert_eq!(
        rpc(&hubs, methods::ADD_USAGE_HUB, args.clone())
            .await
            .unwrap_err(),
        "Add a key under access.api-keys in the hub's config"
    );
    args["clientKey"] = CLIENT.into();
    assert_eq!(
        rpc(&hubs, methods::ADD_USAGE_HUB, args.clone())
            .await
            .unwrap_err(),
        "The hub refused the client key."
    );
    assert!(hubs.entries.lock().await.is_empty());
    step.store(1, Ordering::SeqCst);
    rpc(&hubs, methods::ADD_USAGE_HUB, args).await.unwrap();
    let accounts = AgentAccounts::new(super::super::AgentAccountsConfig::isolated(_dir.path()));
    accounts.inner.hubs.set(hubs.clone()).ok().unwrap();
    let mut rows = vec![];
    accounts.append_hubs(&mut rows).await;
    assert_eq!(rows.len(), 1);
    step.store(2, Ordering::SeqCst);
    accounts.refresh_hub_models().await;
    rows.clear();
    accounts.append_hubs(&mut rows).await;
    assert_eq!(rows.len(), 2);
    step.store(3, Ordering::SeqCst);
    let list = accounts
        .hub_models(rows[0].harness, Some(&rows[0].id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(list[0].id, "claude-next");
    assert_eq!(server.hits("GET /v8/management/config/access/api-keys"), 1);
}

#[test]
fn hub_chat_only_on_the_connected_computer() {
    for target in ["sbx-test", "cloud-test", wavex_proto::CLOUD_ACCOUNTS_DEVICE] {
        assert_eq!(
            check_target(target),
            Err("Hub accounts are unavailable on Boxes and Cloud machines.")
        );
    }
    assert!(check_target("desktop").is_ok());
    assert!(chats::check_url("http://hub.invalid").is_err());
    assert!(chats::check_url("https://hub.invalid").is_ok());
    assert!(chats::check_url("http://127.0.0.1:8317").is_ok());
}

#[tokio::test]
async fn hub_chat_uses_separate_bearers_and_refreshes_stale_runs() {
    use crate::model_source::ModelSource;
    let (dir, hubs) = store();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        for (route, key, data) in [
            ("/v8/management/credentials", KEY, json!({"files":[]})),
            (
                "/v8/management/config/access/api-keys",
                KEY,
                json!([CLIENT]),
            ),
            ("/v1/models", CLIENT, json!({"data":[{"id":"gpt-first"}]})),
            ("/v1/models", CLIENT, json!({"data":[{"id":"gpt-second"}]})),
            ("/v1/models", CLIENT, json!({"data":[{"id":"gpt-third"}]})),
        ] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut raw = vec![];
            while !raw.ends_with(b"\r\n\r\n") {
                raw.push(socket.read_u8().await.unwrap());
                assert!(raw.len() < 8192);
            }
            let request = String::from_utf8(raw).unwrap().to_ascii_lowercase();
            assert!(request.starts_with(&format!("get {route} ")));
            assert!(request.contains(&format!("authorization: bearer {key}\r\n")));
            assert!(!request.contains(if key == KEY { CLIENT } else { KEY }));
            let body = data.to_string();
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        }
    });
    let hub = rpc(
        &hubs,
        methods::ADD_USAGE_HUB,
        json!({"url":url,"managementKey":KEY,"useForChats":true}),
    )
    .await
    .unwrap();
    let accounts = AgentAccounts::new(super::super::AgentAccountsConfig::isolated(dir.path()));
    accounts.inner.hubs.set(hubs.clone()).ok().unwrap();
    let harness = wavex_proto::HarnessId::Codex;
    let mut rows = vec![];
    accounts.append_hubs(&mut rows).await;
    accounts
        .select_hub(harness, Some(&rows[1].id))
        .await
        .unwrap();
    let mut r: wavex_proto::RunRequest =
        serde_json::from_value(json!({"prompt":"p","cwd":".","sandbox":"workspace-write"}))
            .unwrap();
    accounts.prepare_hub(harness, None, &mut r).await.unwrap();
    assert_eq!(r.model.take().unwrap(), "gpt-first");
    hubs.entries.lock().await[0]
        .chat
        .as_mut()
        .unwrap()
        .models
        .fetched_at = now_ms() - AUTO_MS;
    accounts.prepare_hub(harness, None, &mut r).await.unwrap();
    assert_eq!(r.model.take().unwrap(), "gpt-second");
    hubs.entries.lock().await[0]
        .chat
        .as_mut()
        .unwrap()
        .models
        .fetched_at = now_ms() - 1_800_000;
    hubs.refresh_models(1_800_000).await;
    assert_eq!(hubs.entries.lock().await[0].cached().ids, ["gpt-third"]);
    assert_eq!(hub["useForChats"], true);
    server.await.unwrap();
}

fn store() -> (tempfile::TempDir, Arc<Hubs>) {
    let dir = tempfile::tempdir().unwrap();
    let hubs = Hubs::open(dir.path().join("hubs.json")).unwrap();
    (dir, hubs)
}

async fn rpc(hubs: &Arc<Hubs>, method: &str, data: Value) -> Result<Value> {
    match hubs.dispatch(method, data).await {
        Ok(RpcReply::Value(result)) => {
            assert!(!result.to_string().contains(KEY));
            assert!(!result.to_string().contains("managementKey"));
            Ok(result)
        }
        Ok(_) => panic!("unexpected stream"),
        Err(e) => {
            assert!(!e.contains(KEY));
            Err(e)
        }
    }
}

async fn add(hubs: &Arc<Hubs>, url: &str) -> Result<Value> {
    rpc(
        hubs,
        methods::ADD_USAGE_HUB,
        json!({
            "name":"Test", "url":url, "managementKey":KEY,
        }),
    )
    .await
}

fn reply(body: Value) -> (u16, String) {
    (200, body.to_string())
}

fn fake(method: &str, path: &str, body: &str) -> (u16, String) {
    if path.ends_with("/credentials") || path.ends_with("/auth-files") {
        assert_eq!(method, "GET");
        return reply(json!({"files":[
            {"id":"a", "auth_index":"one", "provider":"codex",
             "id_token":{"chatgpt_account_id":"workspace", "chatgpt_plan_type":"plus"}},
            {"name":"b", "auth_index":"two", "type":"claude"},
            {"id":"c", "auth_index":"three", "provider":"xai"},
            {"id":"other &", "auth_index":"four", "provider":"unsupported"},
            {"id":"d", "auth_index":"five", "provider":"codex", "disabled":true}
        ]}));
    }
    if path.contains("/models?name=") {
        return reply(json!({"models":[{"id":"model"}, {"id":KEY}]}));
    }
    assert_eq!(method, "POST");
    assert!(!body.contains(KEY));
    let request: Value = serde_json::from_str(body).unwrap();
    if path.ends_with("/cooldown/reset") || path.ends_with("/reset-quota") {
        assert_eq!(request, json!({"auth_index":"one"}));
        return reply(json!({"status":"ok"}));
    }
    assert!(path.ends_with("/api-call"));
    assert_eq!(request["header"]["Authorization"], "Bearer $TOKEN$");
    let upstream = match request["url"].as_str().unwrap() {
        super::super::CODEX_USAGE_URL => {
            assert_eq!(request["auth_index"], "one");
            assert_eq!(request["header"]["Chatgpt-Account-Id"], "workspace");
            json!({"rate_limit":{"primary_window":{"used_percent":35, "reset_at":1893456000}}})
        }
        super::super::CODEX_RESET_CREDITS_URL => json!({"credits":[
            {"id":"later","status":"available","reset_type":"codex_rate_limits","expires_at":"2099-12-01T00:00:00Z"},
            {"id":"first","status":"available","reset_type":"codex_rate_limits","expires_at":"2099-01-01T00:00:00Z"},
            {"id":"expired","status":"available","reset_type":"codex_rate_limits","expires_at":"2000-01-01T00:00:00Z"}
        ]}),
        super::super::CODEX_CONSUME_RESET_URL => {
            assert_eq!(request["method"], "POST");
            let payload: Value = serde_json::from_str(request["data"].as_str().unwrap()).unwrap();
            assert_eq!(payload["credit_id"], "first");
            assert!(uuid::Uuid::parse_str(payload["redeem_request_id"].as_str().unwrap()).is_ok());
            json!({"code":"reset"})
        }
        super::super::CLAUDE_USAGE_URL => json!({
            "five_hour":{"utilization":50}, "seven_day":{"utilization":25},
            "seven_day_sonnet":{"utilization":20},
            "limits":[{"kind":"weekly_scoped","percent":75,"scope":{"model":{"display_name":"Opus"}}}]
        }),
        "https://cli-chat-proxy.grok.com/v1/billing?format=credits" => json!({
            "config":{"creditUsagePercent":40, "currentPeriod":{
                "type":"USAGE_PERIOD_TYPE_MONTHLY", "end":"2030-01-01T00:00:00Z"
            }}
        }),
        _ => panic!("unexpected upstream"),
    };
    reply(json!({"status_code":200, "body":upstream.to_string()}))
}

#[tokio::test]
async fn v8_accounts_limits_and_models_survive_restart_and_a_failed_refresh() {
    let (_dir, hubs) = store();
    let server = MockServer::start(fake).await;
    let hub = add(
        &hubs,
        &format!(" {}/v8/management/management.html/#/home ", server.base),
    )
    .await
    .unwrap();
    assert_eq!(hub["url"], server.base);
    assert_eq!(hub["api"], "v8");
    let rows = &hub["accounts"];
    assert_eq!(rows[0]["planLabel"], "ChatGPT Plus");
    assert_eq!(rows[0]["usageWindows"][0]["label"], "Session");
    assert_eq!(rows[0]["codexResetCredits"]["availableCount"], 2);
    assert_eq!(rows[1]["harness"], "claude-code");
    assert_eq!(rows[1]["usageWindows"].as_array().unwrap().len(), 4);
    assert_eq!(rows[1]["usageWindows"][2]["usedFraction"], 0.75);
    assert_eq!(rows[2]["usageWindows"][0]["label"], "Month");
    assert!(
        rows[2]["usageWindows"][0]["resetsAt"]
            .as_str()
            .unwrap()
            .starts_with("2030-01")
    );
    assert_eq!(rows[3]["unsupported"], true);
    assert!(rows[3]["usageError"].is_null());
    assert_eq!(rows[3]["models"], json!(["model"]));
    assert_eq!(rows[4]["disabled"], true);
    assert_eq!(server.hits("POST /v8/management/requests/api-call"), 4);
    assert_eq!(
        server.hits("GET /v8/management/credentials/models?name=other+%26"),
        1
    );
    let restored = Hubs::open(hubs.path.clone()).unwrap();
    let list = rpc(&restored, methods::LIST_USAGE_HUBS, json!({"force":true}))
        .await
        .unwrap();
    assert_eq!(list["hubs"][0], hub);
    assert_eq!(server.hits("GET /v8/management/credentials"), 6);
    let failed = MockServer::start(|_, _, _| (401, KEY.into())).await;
    {
        let mut entries = restored.entries.lock().await;
        entries[0].snapshot.url = failed.base.clone();
        entries[0].checked_at = 0;
    }
    restored.refresh(true).await;
    restored.refresh(true).await;
    let last = rpc(&restored, methods::LIST_USAGE_HUBS, json!({}))
        .await
        .unwrap();
    assert_eq!(last["hubs"][0]["accounts"], *rows);
    assert_eq!(last["hubs"][0]["state"], "failed");
    assert_eq!(last["hubs"][0]["error"], "unauthorized");
    assert_eq!(failed.hits("GET"), 1);
}

#[tokio::test]
async fn fallback_only_on_list_and_reset_uses_the_selected_version() {
    for legacy in [true, false] {
        let (_dir, hubs) = store();
        let server = MockServer::start(move |method, path, body| {
            if legacy && path.starts_with("/v8/") {
                return (404, String::new());
            }
            fake(method, path, body)
        })
        .await;
        let hub = add(&hubs, &server.base).await.unwrap();
        assert_eq!(hub["api"], if legacy { "v0" } else { "v8" });
        let result = rpc(
            &hubs,
            methods::USE_USAGE_HUB_RESET,
            json!({
                "hubId":hub["id"], "accountId":"a",
            }),
        )
        .await
        .unwrap();
        assert_eq!(
            result["accounts"][0]["codexResetCredits"]["availableCount"],
            1
        );
        assert_eq!(
            server.hits(if legacy {
                "POST /v0/management/reset-quota"
            } else {
                "POST /v8/management/routing/cooldown/reset"
            }),
            1
        );
        if legacy {
            assert_eq!(server.hits("GET /v8/"), 1);
            assert_eq!(
                server.hits("GET /v0/management/auth-files/models?name=a"),
                2
            );
            assert_eq!(server.hits("POST /v0/management/api-call"), 7);
        }
    }
}

#[tokio::test]
async fn rejected_or_malformed_hubs_are_never_saved_or_logged_with_the_key() {
    let (dir, hubs) = store();
    let path = dir.path().join("trace.log");
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(Arc::new(std::fs::File::create(&path).unwrap()))
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    tracing::info!("testing usage hub");
    let server = MockServer::start(|_, _, _| (401, KEY.into())).await;
    assert_eq!(add(&hubs, &server.base).await, Err("unauthorized"));
    assert_eq!(server.hits("GET"), 1);
    let echo = MockServer::start(|_, _, _| {
        reply(json!({"files":[{"id":"a","provider":"codex","email":KEY}]}))
    })
    .await;
    assert_eq!(add(&hubs, &echo.base).await, Err("not_a_hub"));
    assert!(!hubs.path.exists());
    let logs = std::fs::read_to_string(path).unwrap();
    assert!(logs.contains("testing usage hub"));
    assert!(!logs.contains(KEY));
}

#[tokio::test]
async fn management_requests_do_not_follow_redirects_or_reuse_keys_on_another_origin() {
    let (_dir, hubs) = store();
    let target = MockServer::start(fake).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let redirect = format!(
        "HTTP/1.1 302 Found\r\nLocation: {}\r\nContent-Length: 0\r\n\r\n",
        target.base
    );
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut bytes = vec![];
        while !bytes.ends_with(b"\r\n\r\n") {
            bytes.push(socket.read_u8().await.unwrap());
        }
        let head = String::from_utf8(bytes).unwrap().to_ascii_lowercase();
        assert!(head.contains(&format!("authorization: bearer {KEY}")));
        socket.write_all(redirect.as_bytes()).await.unwrap();
    });
    assert_eq!(add(&hubs, &url).await, Err("not_a_hub"));
    task.await.unwrap();
    let source = MockServer::start(fake).await;
    let hub = add(&hubs, &source.base).await.unwrap();
    let update = json!({"id":hub["id"], "url":target.base});
    assert!(rpc(&hubs, methods::UPDATE_USAGE_HUB, update).await.is_err());
    assert_eq!(target.hits("GET"), 0);
    let renamed = rpc(
        &hubs,
        methods::UPDATE_USAGE_HUB,
        json!({"id":hub["id"],"name":"New"}),
    )
    .await
    .unwrap();
    assert_eq!(renamed["name"], "New");
    rpc(&hubs, methods::REMOVE_USAGE_HUB, json!({"id":hub["id"]}))
        .await
        .unwrap();
    assert!(!std::fs::read_to_string(&hubs.path).unwrap().contains(KEY));
}

#[tokio::test(start_paused = true)]
async fn unresponsive_hub_is_bounded() {
    let (_dir, hubs) = store();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let start = Instant::now();
    assert_eq!(add(&hubs, &url).await, Err("unreachable"));
    assert!(start.elapsed() >= DEADLINE && start.elapsed() < DEADLINE + Duration::from_secs(1));
    assert!(!hubs.path.exists());
}

#[tokio::test]
async fn non_objects_are_not_hubs_and_only_unavailable_routes_fall_back() {
    let (_dir, hubs) = store();
    for status in [200, 400, 405, 500, 501] {
        let server = MockServer::start(move |_, path, _| {
            if path.starts_with("/v0/") {
                return reply(json!({"files":[]}));
            }
            (status, "[]".into())
        })
        .await;
        let result = add(&hubs, &server.base).await;
        let fallback = matches!(status, 405 | 501);
        assert_eq!(result.is_ok(), fallback);
        assert_eq!(server.hits("GET /v0/"), usize::from(fallback));
    }
}

#[tokio::test]
async fn background_refresh_throttles_and_stops_when_idle() {
    let (_dir, hubs) = store();
    let server = MockServer::start(|_, _, _| reply(json!({"files":[]}))).await;
    add(&hubs, &server.base).await.unwrap();
    tokio::task::yield_now().await;
    hubs.entries.lock().await[0].checked_at = now_ms() - 60_000;
    hubs.refresh(false).await;
    assert_eq!(server.hits("GET"), 1);
    tokio::join!(hubs.refresh(true), hubs.refresh(true));
    assert_eq!(server.hits("GET"), 2);
    tokio::time::pause();
    hubs.entries.lock().await[0].checked_at = 0;
    tokio::time::advance(IDLE + Duration::from_secs(1)).await;
    tokio::task::yield_now().await;
    assert!(hubs.active.lock().await.is_none());
    assert_eq!(server.hits("GET"), 2);
}
