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
        assert!(rows.iter().all(|row| row.active));
        assert!(!json!(rows).to_string().contains(CLIENT));
        assert_eq!(rows[0].display_name.as_deref(), Some("CLIProxyAPI · Test"));
        assert_eq!(accounts.pin_mechanism(&rows[1]), Some("env"));
        for (row, ids) in rows.iter().zip([
            &["claude-new", "vendor/claude-test", "other"][..],
            &["codex-test", "gpt-future"][..],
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
                assert_eq!(r.model.unwrap(), "codex-test");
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
    let args = json!({"url":server.base,"managementKey":KEY,"useForChats":true});
    let hub = rpc(&hubs, methods::ADD_USAGE_HUB, args).await.unwrap();
    assert_eq!(hub["state"], "ok");
    assert_eq!(hub["useForChats"], true);
    assert_eq!(hub["chatHarnesses"], json!([]));
    assert_eq!(hub["chatError"], "no_client_key");
    let update = json!({"id":hub["id"], "clientKey":CLIENT});
    let failed = rpc(&hubs, methods::UPDATE_USAGE_HUB, update).await.unwrap();
    assert_eq!(failed["chatError"], "client_key_refused");
    assert!(!failed.to_string().contains(CLIENT));
    step.store(1, Ordering::SeqCst);
    hubs.refresh(true).await;
    let recovered = rpc(&hubs, methods::LIST_USAGE_HUBS, json!({})).await.unwrap();
    assert!(recovered["hubs"][0]["chatError"].is_null());
    assert_eq!(recovered["hubs"][0]["chatHarnesses"], json!(["claude-code"]));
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
    assert!(rows.iter().all(|row| row.active));
    step.store(3, Ordering::SeqCst);
    let list = accounts
        .hub_models(rows[0].harness, Some(&rows[0].id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(list[0].id, "claude-next");
    assert_eq!(hubs.entries.lock().await[0].snapshot.chat_error.as_deref(), Some("unreachable"));
    assert_eq!(server.hits("GET /v8/management/config/access/api-keys"), 1);
}

#[tokio::test]
async fn hub_setup_uses_codes_and_run_errors_remain_readable() {
    let (_dir, hubs) = store();
    let server = MockServer::start(|_, path, _| match path {
        "/v8/management/credentials" => reply(json!({"files":[]})),
        "/v8/management/config/access/api-keys" => (403, KEY.into()),
        "/v1/models" => reply(json!({"data":[]})),
        _ => panic!("unexpected route"),
    }).await;
    let add = json!({"url":server.base,"managementKey":KEY,"useForChats":true});
    let hub = rpc(&hubs, methods::ADD_USAGE_HUB, add).await.unwrap();
    assert_eq!(hub["chatError"], "unauthorized");
    let update = json!({"id":hub["id"], "clientKey": CLIENT});
    let empty = rpc(&hubs, methods::UPDATE_USAGE_HUB, update).await.unwrap();
    assert_eq!(empty["chatError"], "no_models");
    let mut entry = hubs.entries.lock().await[0].clone();
    assert!(entry.message(empty["chatError"].as_str().unwrap()).contains("no usable models"));
    let bad = json!({"url":"http://hub.invalid","viaDeviceId":"source","managementKey":KEY});
    assert_eq!(rpc(&hubs, methods::ADD_USAGE_HUB, bad).await, Err("unsupported"));
    entry.snapshot.url = "http://hub.invalid".into();
    hubs.configure_chat(&mut entry, None).await.unwrap();
    assert_eq!(entry.snapshot.chat_error.as_deref(), Some("unsupported"));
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
        .select_hub(harness, Some(&rows[0].id))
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
            assert_eq!(server.hits("GET /v8/"), 2);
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
    let details = json!({"url":server.base,"managementKey":KEY,"name":CLIENT,
        "clientKey":CLIENT,"useForChats":false});
    let error = rpc(&hubs, methods::ADD_USAGE_HUB, details).await.unwrap_err();
    assert!(!error.contains(CLIENT));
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

#[tokio::test]
async fn hub_catalog_orders_models_and_prepares_only_supported_options() {
    use wavex_proto::HarnessId::{ClaudeCode, Codex};
    let (dir, hubs) = store();
    let server = MockServer::start(|_, path, _| match path {
        "/v8/management/credentials" => reply(json!({"files":[]})),
        "/v1/models" => reply(json!({"data":[
            {"id":"gemini-3-pro"}, {"id":"claude-opus-4-8"},
            {"id":"provider/claude-opus-5-5-20251101"}, {"id":"claude-fable-5-2"},
            {"id":"gpt-6-astra"}, {"id":"gpt-5.4"}, {"id":"claude-opus-4-5-20251101"}
        ]})),
        _ => panic!("unexpected route"),
    }).await;
    rpc(&hubs, methods::ADD_USAGE_HUB, json!({
        "url":server.base, "managementKey":KEY, "clientKey":CLIENT, "useForChats":true
    })).await.unwrap();
    let accounts = AgentAccounts::new(super::super::AgentAccountsConfig::isolated(dir.path()));
    accounts.inner.hubs.set(hubs).ok().unwrap();
    let rows = accounts.hub_models(ClaudeCode, None).await.unwrap().unwrap();
    assert_eq!(rows[0].id, "claude-fable-5-2");
    assert_eq!(rows[1].label, "Opus 5.5");
    assert!(rows[1].description.is_some() && !rows[1].reasoning_levels.is_empty());
    assert_eq!(rows.iter().filter(|row| row.default).count(), 1);
    assert!(rows[1].default);
    assert_eq!(rows[3].label, "Opus 4.5");
    assert_eq!(rows[4].provider.as_ref().unwrap().name, "Google");
    for (harness, id, options) in [
        (ClaudeCode, rows[1].id.as_str(), json!({"fastMode":"on"})),
        (Codex, "gpt-6-astra", json!({"serviceTier":"fast"})),
    ] {
        let mut r: wavex_proto::RunRequest = serde_json::from_value(json!({
            "prompt":"p","cwd":".","sandbox":"workspace-write",
            "modelOptions":{"contextWindow":"1m","fastMode":"on","serviceTier":"fast"}
        })).unwrap();
        accounts.prepare_hub(harness, None, &mut r).await.unwrap();
        assert_eq!(r.model.as_deref(), Some(id));
        assert_eq!(json!(r.model_options), options);
    }
}

#[tokio::test]
async fn stored_v0_upgrades_for_discovery_and_limits() {
    let (_dir, hubs) = store();
    let server = MockServer::start(|_, path, _| match path {
        "/v8/management/credentials" => reply(json!({"files":[]})),
        "/v8/management/config/access/api-keys" => reply(json!([CLIENT])),
        "/v1/models" => reply(json!({"data":[{"id":"kimi-k2"}]})),
        _ => reply(json!({"files":[]})),
    }).await;
    let hub = add(&hubs, &server.base).await.unwrap();
    hubs.entries.lock().await[0].snapshot.api = Some("v0".into());
    // Discovery may run before the next credential list negotiates v8.
    let mut stale = hubs.entries.lock().await[0].clone();
    stale.snapshot.use_for_chats = true;
    hubs.configure_chat(&mut stale, None).await.unwrap();
    assert_eq!(stale.snapshot.chat_error, None);
    assert_eq!(server.hits("GET /v8/management/config/access/api-keys"), 1);
    let updated = rpc(&hubs, methods::UPDATE_USAGE_HUB,
        json!({"id":hub["id"], "useForChats":true})).await.unwrap();
    assert_eq!(updated["api"], "v8");
    assert_eq!(updated["chatHarnesses"], json!(["claude-code"]));
    assert_eq!(server.hits("GET /v0/"), 0);
}

#[test]
fn hub_sharing_checks_the_relay_stamps_devices_and_loopback() {
    use wavex_rpc::Caller;
    let devices = ["source", "tdev-x", "cloud-x", "sbx-x", "srv-x"].map(|id| {
        serde_json::from_value(json!({"id":id, "name":id, "platform":"linux"})).unwrap()
    });
    let allowed = |here: &str, caller| {
        tunnel::authorize("owner", here, &devices, &caller, Some("source")).is_ok()
    };
    let peer = |id: &str, user: &str, runner| Caller::Peer {
        device: Some(id.into()), user: Some(user.into()), runner,
    };
    assert!(allowed("desktop", Caller::Local));
    assert!(allowed("desktop", peer("source", "owner", false)));
    for caller in [
        Caller::Agent { chat: None }, Caller::peer(Some("source".into())),
        peer("source", "guest", false), peer("source", "owner", true),
        peer("unknown", "owner", false), peer("other", "owner", false),
    ] {
        assert!(!allowed("desktop", caller));
    }
    for id in ["tdev-x", "cloud-x", "sbx-x", "srv-x"] {
        assert!(!allowed(id, Caller::Local));
        assert!(tunnel::peer(&devices, "desktop", id).is_err());
    }
    assert!(tunnel::authorize("team-org", "desktop", &devices, &Caller::Local, None).is_err());
    for url in ["http://hub.invalid", "http://localhost.example", "http://127.0.0.1:0"] {
        assert!(tunnel::address(url).is_err());
    }
    assert!(wavex_proto::capabilities::CURRENT.contains(&"usage-hubs-share-v1"));
}

fn accounts(dir: &tempfile::TempDir, hubs: Arc<Hubs>) -> AgentAccounts {
    let accounts = AgentAccounts::new(super::super::AgentAccountsConfig::isolated(dir.path()));
    accounts.inner.hubs.set(hubs).ok().unwrap();
    accounts
}

fn run() -> wavex_proto::RunRequest {
    serde_json::from_value(json!({"prompt":"p","cwd":".","sandbox":"workspace-write"})).unwrap()
}

fn chat_reply(_: &str, path: &str, _: &str) -> (u16, String) {
    match path {
        "/v8/management/credentials" => reply(json!({"files":[]})),
        "/v1/models" => reply(json!({"data":[{"id":"claude-fable-5"}]})),
        _ => panic!("unexpected route"),
    }
}

#[tokio::test]
async fn hub_selection_unwinds_across_restart_and_respects_pins() {
    use wavex_proto::HarnessId::ClaudeCode;
    let (dir, hubs) = store();
    let server = MockServer::start(chat_reply).await;
    let args = json!({"url":server.base,"managementKey":KEY,"clientKey":CLIENT,"useForChats":true});
    let first = rpc(&hubs, methods::ADD_USAGE_HUB, args.clone()).await.unwrap();
    let second = rpc(&hubs, methods::ADD_USAGE_HUB, args).await.unwrap();
    let hubs = Hubs::open(hubs.path.clone()).unwrap();
    let accounts = accounts(&dir, hubs.clone());
    let mut rows = vec![];
    accounts.append_hubs(&mut rows).await;
    assert!(!rows[0].active && rows[1].active);
    assert!(!accounts.prepare_hub(ClaudeCode, Some("native"), &mut run()).await.unwrap());
    let mut native = rows[0].clone();
    native.id = "native".into();
    native.active = true;
    rpc(&hubs, methods::REMOVE_USAGE_HUB, json!({"id":second["id"]})).await.unwrap();
    let mut restored = vec![native.clone()];
    accounts.append_hubs(&mut restored).await;
    assert!(!restored[0].active && restored[1].active);
    rpc(&hubs, methods::UPDATE_USAGE_HUB, json!({"id":first["id"], "useForChats":false})).await.unwrap();
    let mut restored = vec![native];
    accounts.append_hubs(&mut restored).await;
    assert_eq!(restored.len(), 1);
    assert!(restored[0].active);
}

#[tokio::test]
async fn hub_share_updates_reconnects_and_holds_a_running_chat() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use wavex_proto::HarnessId::ClaudeCode;
    let (dir, from) = store();
    let server = MockServer::start(chat_reply).await;
    let saved = rpc(&from, methods::ADD_USAGE_HUB, json!({
        "name":"Test","url":server.base,"managementKey":KEY,"clientKey":CLIENT,"useForChats":true
    })).await.unwrap();
    let id = saved["id"].as_str().unwrap();
    let sender = accounts(&dir, from.clone());
    let up = Arc::new(AtomicBool::new(true));
    let state = up.clone();
    let ports: Ports = Arc::new(move |device, port| {
        assert_eq!(device, "source");
        let online = state.clone();
        let state = state.clone();
        Ok(("Test computer".into(), Arc::new(move || {
            let up = state.load(Ordering::SeqCst);
            Box::pin(async move {
                anyhow::ensure!(up, "down");
                Ok(Box::new(tokio::net::TcpStream::connect(("127.0.0.1", port)).await?)
                    as wavex_preview::mux::BoxIo)
            })
        }), Arc::new(move || online.load(Ordering::SeqCst))))
    });
    let path = dir.path().join("receiving.json");
    let to = Hubs::with_ports(path.clone(), Some(ports.clone())).unwrap();
    for name in ["Test", "Renamed"] {
        rpc(&from, methods::UPDATE_USAGE_HUB, json!({"id":id,"name":name})).await.unwrap();
        let reply = share(&sender, id, "source", async |payload| {
            assert_eq!(payload["clientKey"], CLIENT);
            to.dispatch(methods::ADD_USAGE_HUB, payload).await.map_err(|e| RpcError::Failed(e.into()))
        }).await.unwrap();
        let RpcReply::Value(snapshot) = reply else { panic!("snapshot") };
        assert_eq!(snapshot["viaDeviceId"], "source");
        assert_eq!(snapshot["url"], server.base);
        assert_eq!(snapshot["name"], name);
        assert!(!snapshot.to_string().contains(CLIENT) && !snapshot.to_string().contains(KEY));
        assert_eq!(to.entries.lock().await.len(), 1);
    }
    let old = to.entries.lock().await[0].endpoint().to_owned();
    assert!(!std::fs::read_to_string(&path).unwrap().contains(&old));
    let reopened = Hubs::with_ports(path, Some(ports)).unwrap();
    let receiver = accounts(&dir, reopened.clone());
    up.store(false, Ordering::SeqCst);
    let error = receiver.prepare_hub(ClaudeCode, None, &mut run()).await.unwrap_err();
    assert!(error.contains("Test computer"));
    let error = receiver.hub_models(ClaudeCode, None).await.unwrap_err();
    assert!(error.contains("Test computer") && error.contains("offline"));
    let snapshot = reopened.entries.lock().await[0].snapshot.clone();
    assert_eq!(snapshot.chat_error.as_deref(), Some("offline"));
    let update = json!({"id":snapshot.id, "name":"New"});
    assert_eq!(rpc(&reopened, methods::UPDATE_USAGE_HUB, update).await, Err("offline"));
    up.store(true, Ordering::SeqCst);
    hold_for_run(async {
        let mut r = run();
        assert!(receiver.prepare_hub(ClaudeCode, None, &mut r).await.unwrap());
        let local = &r.env["ANTHROPIC_BASE_URL"];
        assert!(local.starts_with("http://127.0.0.1:"));
        assert_ne!(local, &old);
        assert_ne!(local, &server.base);
        let id = reopened.entries.lock().await[0].snapshot.id.clone();
        rpc(&reopened, methods::REMOVE_USAGE_HUB, json!({"id":id})).await.unwrap();
        assert!(reopened.client.get(format!("{local}/v1/models")).send().await.unwrap().status().is_success());
    }).await;
}

#[tokio::test]
async fn hub_disable_reactivates_a_saved_native_login_if_the_live_one_disappeared() {
    use wavex_proto::HarnessId::ClaudeCode;
    let (dir, hubs) = store();
    let accounts = accounts(&dir, hubs.clone());
    let server = MockServer::start(chat_reply).await;
    accounts.add_key_at(ClaudeCode, "anthropic", "test-native-key", Some("Login"),
        Some(&server.base)).await.unwrap();
    let hub = rpc(&hubs, methods::ADD_USAGE_HUB, json!({
        "url":server.base,"managementKey":KEY,"clientKey":CLIENT,"useForChats":true
    })).await.unwrap();
    accounts.set_claude_key(None).unwrap();
    handle(&accounts, methods::UPDATE_USAGE_HUB, json!({
        "id":hub["id"], "useForChats":false
    })).await.unwrap();
    assert!(accounts.claude_key().is_some());
}

#[test]
fn hub_hosted_alias_and_default_survive_shuffled_ids() {
    let list = serde_json::from_value::<crate::hosted_models::HostedHarness>(json!({
        "models":[
            {"id":"claude-new","label":"New","order":1,"aliases":["claude-older-name"],
             "default":true,"efforts":["high"],"options":["thinking"]},
            {"id":"claude-opus-5-5","order":2}
        ]
    })).unwrap();
    let mut ids = ["claude-z", "claude-opus-5-5", "vendor/claude-older-name", "claude-a"]
        .map(str::to_owned);
    let harness = wavex_proto::HarnessId::ClaudeCode;
    let catalog = models::catalog(harness, Some(&list), vec![]);
    let rows = |ids: &[String]| models::rows(harness, ids.iter(), Some(&list), &catalog);
    let first = rows(&ids);
    ids.reverse();
    assert_eq!(first, rows(&ids));
    assert_eq!(models::resolve(&first, "claude-new[1m]", Some(&list)), Some(&first[0]));
    let alias = "vendor/claude-older-name-20251101[1m]";
    assert_eq!(models::resolve(&catalog, alias, Some(&list)).unwrap().id, "claude-new");
    assert_eq!(first[0].label, "New");
    assert_eq!(first[0].reasoning_levels, [wavex_proto::ReasoningLevel::High]);
    assert!(first[0].default && !first[1].default);
    assert_eq!(first[0].options[0].id, "thinking");
}

#[tokio::test]
async fn hub_stream_survives_the_management_timeout() {
    use wavex_preview::{mux::BoxIo, ports::Forward};
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    let forward = Forward::private(Arc::new(move || {
        let (client, remote) = tokio::io::duplex(128);
        tx.try_send(remote).unwrap();
        Box::pin(async move { Ok(Box::new(client) as BoxIo) })
    })).unwrap();
    let mut local = tokio::net::TcpStream::connect(("127.0.0.1", forward.port())).await.unwrap();
    let mut remote = rx.recv().await.unwrap();
    remote.write_u8(1).await.unwrap();
    assert_eq!(local.read_u8().await.unwrap(), 1);
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(3_600)).await;
    remote.write_u8(2).await.unwrap();
    assert_eq!(local.read_u8().await.unwrap(), 2);
}

#[tokio::test]
async fn hub_share_discards_credential_echoes_in_errors_and_successful_replies() {
    let (dir, hubs) = store();
    let server = MockServer::start(chat_reply).await;
    let hub = rpc(&hubs, methods::ADD_USAGE_HUB, json!({
        "url":server.base,"managementKey":KEY,"clientKey":CLIENT,"useForChats":true
    })).await.unwrap();
    let sender = accounts(&dir, hubs);
    for success in [true, false] {
        let result = share(&sender, hub["id"].as_str().unwrap(), "source", async |payload| {
            if success {
                let mut reply = hub.clone();
                reply["viaDeviceId"] = "source".into();
                reply["name"] = payload["clientKey"].clone();
                Ok(RpcReply::Value(reply))
            } else {
                Err(RpcError::Failed(payload.to_string()))
            }
        }).await;
        let Err(error) = result else { panic!("private response escaped") };
        assert!(!error.to_string().contains(CLIENT) && !error.to_string().contains(KEY));
    }
}

#[test]
fn hub_family_versions_keep_the_newest_opus_next_to_the_default() {
    let mut ids = [
        "claude-opus-4-8",
        "claude-fable-5",
        "claude-opus-4-1-20250805",
        "claude-sonnet-4-20250514",
        "claude-sonnet-4-5-20250929",
        "claude-haiku-5-5",
        "claude-opus-4-5-20251101",
        "claude-sonnet-5-6",
        "claude-haiku-4-5-20251001",
        "claude-sonnet-4-6",
        "claude-opus-4-7",
        "claude-sonnet-5",
        "claude-fable-5-2",
        "claude-opus-5-6",
        "claude-sonnet-5-5",
        "claude-opus-4-6",
        "claude-opus-5",
        "claude-fable-5-1",
        "claude-opus-5-5",
        "claude-opus-4-20250514",
        "claude-3-7-sonnet-20250219",
        "claude-3-5-haiku-20241022",
    ].map(str::to_owned);
    let harness = wavex_proto::HarnessId::ClaudeCode;
    let catalog = models::catalog(harness, None, vec![]);
    let list = |ids: &[String]| models::rows(harness, ids.iter(), None, &catalog);
    let rows = list(&ids);
    ids.rotate_left(9);
    ids.reverse();
    assert_eq!(list(&ids), rows);
    let opus = rows.iter().position(|m| m.id == "claude-opus-5-6").unwrap();
    assert_eq!(rows[opus + 1].id, "claude-opus-5-5");
    assert!(rows[opus + 1].default);
    assert!(!rows[opus].reasoning_levels.is_empty());
    assert_eq!(rows[opus].options, rows[opus + 1].options);
    let versions: Vec<_> = rows.iter().filter(|m| m.label.starts_with("Opus"))
        .map(|m| m.label.as_str()).collect();
    assert_eq!(versions, ["Opus 5.6", "Opus 5.5", "Opus 5", "Opus 4.8", "Opus 4.7",
        "Opus 4.6", "Opus 4.5", "Opus 4.1", "Opus 4"]);
    assert_eq!(rows.last().unwrap().label, "Haiku 3.5");
    let fallback = models::rows(harness, ids.iter().filter(|id| *id != "claude-opus-5-5"), None, &catalog);
    assert_eq!(fallback.iter().find(|row| row.default).unwrap().id, "claude-opus-5-6");
}

#[tokio::test]
async fn hub_prefers_latest_live_metadata_and_maps_model_spellings_both_ways() {
    use wavex_proto::HarnessId::ClaudeCode;
    let (dir, hubs) = store();
    let accounts = accounts(&dir, hubs.clone());
    let root = accounts.inner.config.data_dir.join("model-catalogs/claude-code");
    std::fs::create_dir_all(&root).unwrap();
    for (name, fetched_at, schema_version) in [("latest", 20, 3), ("older", 10, 3), ("future", 30, 99)] {
        let saved = json!({
            "schema_version":schema_version, "fetched_at":fetched_at, "binary_version":"former",
            "catalog":[{"id":"claude-opus-5-6","label":name,"reasoningLevels":["high"],
                "default":true,"options":[{"id":"thinking","label":"Thinking","choices":[],
                "defaultChoice":"off"}]}]
        });
        std::fs::write(root.join(format!("{name}.json")), saved.to_string()).unwrap();
    }
    let server = MockServer::start(|_, path, _| match path {
        "/v8/management/credentials" => reply(json!({"files":[]})),
        "/v1/models" => reply(json!({"data":[
            {"id":"claude-haiku-4-5-20251001"},{"id":"provider/claude-opus-5-6"},
            {"id":"claude-opus-5-5"}
        ]})),
        _ => panic!("unexpected route"),
    }).await;
    rpc(&hubs, methods::ADD_USAGE_HUB, json!({
        "url":server.base,"managementKey":KEY,"clientKey":CLIENT,"useForChats":true
    })).await.unwrap();
    let rows = accounts.hub_models(ClaudeCode, None).await.unwrap().unwrap();
    let latest = rows.iter().find(|m| m.default).unwrap();
    assert_eq!(latest.label, "latest");
    assert_eq!(latest.options[0].id, "thinking");
    assert_eq!(latest.reasoning_levels, [wavex_proto::ReasoningLevel::High]);
    for (id, routed) in [
        ("claude-haiku-4-5", "claude-haiku-4-5-20251001"),
        ("claude-opus-5-6", "provider/claude-opus-5-6"),
    ] {
        let mut r = run();
        r.model = Some(format!("{id}[1m]"));
        assert!(accounts.prepare_hub(ClaudeCode, None, &mut r).await.unwrap());
        assert_eq!(r.model.as_deref(), Some(routed));
        assert!(!accounts.prepare_hub(ClaudeCode, Some("native"), &mut r).await.unwrap());
        assert_eq!(r.model.as_deref(), Some(id));
    }
    let mut r = run();
    r.model = Some("claude-missing".into());
    assert!(accounts.prepare_hub(ClaudeCode, None, &mut r).await.is_err());
}

#[test]
fn hub_gpt_versions_are_numeric_and_inherit_the_closest_lower_ladder() {
    let harness = wavex_proto::HarnessId::Codex;
    let catalog = models::catalog(harness, None, vec![]);
    let ids = ["gpt-6-sol", "gpt-5.10-sol", "gpt-5.6-sol"].map(str::to_owned);
    let rows = models::rows(harness, ids.iter(), None, &catalog);
    assert_eq!(rows[0].id, "gpt-6-sol");
    assert_eq!(rows[1].id, "gpt-5.10-sol");
    assert_eq!(rows[1].reasoning_levels, rows[2].reasoning_levels);
    assert!(!rows[1].reasoning_levels.is_empty());
}

#[tokio::test]
async fn hub_limit_matches_model_aliases_and_recovers_on_a_fresh_pool_reading() {
    use wavex_proto::HarnessId::ClaudeCode;
    let (dir, hubs) = store();
    let server = MockServer::start(|_, path, _| match path {
        "/v8/management/credentials" => reply(json!({"files":[]})),
        "/v1/models" => reply(json!({"data":[{"id":"provider/claude-opus-5-5-20251101"}]})),
        _ => panic!("unexpected route"),
    }).await;
    rpc(&hubs, methods::ADD_USAGE_HUB, json!({
        "url":server.base, "managementKey":KEY, "clientKey":CLIENT, "useForChats":true
    })).await.unwrap();
    let accounts = AgentAccounts::new(super::super::AgentAccountsConfig::isolated(dir.path()));
    accounts.inner.hubs.set(hubs.clone()).ok().unwrap();
    accounts.published(Ok(Default::default())).unwrap();
    let hub = accounts.active_id(ClaudeCode, "chat").await.unwrap();
    accounts.set_policy(ClaudeCode, Some(vec![hub.clone()]), None).unwrap();
    let next = accounts.candidate(ClaudeCode, Some("claude-opus-5-5"), &[], None).await.unwrap();
    assert_eq!(next.account_id, hub);
    assert_eq!(next.model, "provider/claude-opus-5-5-20251101");
    assert!(accounts.candidate(ClaudeCode, Some("claude-haiku-4-5"), &[], None).await.is_none());
    accounts.record_limit("chat", ClaudeCode, Some(hub.clone()), Some(next.model),
        "message".into(), true, None).await.unwrap();
    assert!(accounts.candidate(ClaudeCode, None, &[], None).await.is_some());
    assert_eq!(accounts.blocked(ClaudeCode, &hub), Some(None));
    let mut upstream = wavex_proto::UsageHubAccount {
        harness: Some(ClaudeCode), usage_fetched_at: Some(now_ms() + 1),
        usage_windows: vec![serde_json::from_value(json!({"label":"session","usedFraction":1.0})).unwrap()],
        ..Default::default()
    };
    hubs.entries.lock().await[0].snapshot.accounts = vec![upstream.clone()];
    assert!(accounts.candidate(ClaudeCode, None, &[], None).await.is_some());
    assert_eq!(accounts.blocked(ClaudeCode, &hub), Some(None));
    upstream.usage_windows[0].used_fraction = 0.2;
    hubs.entries.lock().await[0].snapshot.accounts.push(upstream);
    assert!(accounts.candidate(ClaudeCode, None, &[], None).await.is_some());
    assert_eq!(accounts.blocked(ClaudeCode, &hub), None);
}

struct HubRetry(String);

#[async_trait::async_trait]
impl wavex_harness::Harness for HubRetry {
    fn id(&self) -> wavex_proto::HarnessId { wavex_proto::HarnessId::ClaudeCode }
    fn display_name(&self) -> &str { "Fixture" }
    fn supports_steering(&self) -> bool { false }
    fn steering_mode(&self) -> wavex_proto::SteeringMode { wavex_proto::SteeringMode::TurnBoundary }
    fn reasoning_levels(&self) -> &[wavex_proto::ReasoningLevel] { &[] }
    async fn models(&self) -> std::result::Result<Vec<wavex_proto::Model>, wavex_harness::HarnessError> { Ok(vec![]) }

    async fn run(
        &self, request: wavex_proto::RunRequest, controls: wavex_harness::RunControls,
    ) -> std::result::Result<
        futures::stream::BoxStream<'static, std::result::Result<wavex_proto::AgentEvent, wavex_harness::HarnessError>>,
        wavex_harness::HarnessError,
    > {
        use wavex_proto::{AgentEvent, DoneStatus};
        let base = &request.env["ANTHROPIC_BASE_URL"];
        assert_eq!(base, &self.0);
        let response = reqwest::Client::builder().no_proxy().build().unwrap()
            .post(format!("{base}/v1/messages")).body(request.prompt).send().await.unwrap();
        let limited = response.status().as_u16() == 429;
        if limited && response.text().await.unwrap() == "dated" {
            controls.turn.set_plan_limit(Some(wavex_harness::PlanLimit { resets_at: Some(now_ms() + 120_000) }));
        }
        Ok(Box::pin(futures::stream::once(async move {
            Ok(AgentEvent::Done {
                status: if limited { DoneStatus::Errored } else { DoneStatus::Completed },
                error: limited.then(|| "HTTP 429".into()), result: None, session_id: None,
            })
        })))
    }
}

#[tokio::test]
async fn hub_without_usage_accepts_a_new_message_after_429_even_before_a_known_reset() {
    use wavex_proto::HarnessId::ClaudeCode;
    let dir = tempfile::tempdir().unwrap();
    let requests = std::sync::atomic::AtomicUsize::new(0);
    let server = MockServer::start(move |_, path, _| match path {
        "/v8/management/credentials" => reply(json!({"files":[]})),
        "/v1/models" => reply(json!({"data":[{"id":"claude-opus-5-5"}]})),
        "/v1/messages" => match requests.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
            0 => (429, "undated".into()),
            2 => (429, "dated".into()),
            _ => reply(json!({})),
        },
        _ => panic!("unexpected route"),
    }).await;
    let registry = crate::HarnessRegistry::new();
    registry.register(Arc::new(HubRetry(server.base.clone())));
    let core = crate::EngineCore::assemble_with_profile(
        crate::EngineProfile::local(dir.path()).unwrap(), Arc::new(registry), ClaudeCode, None,
    ).unwrap();
    core.workspace.create_chat("chat", None, Some(&core.device_id), None, None).unwrap();
    let accounts = &core.agent_accounts;
    rpc(hubs(accounts).await.unwrap(), methods::ADD_USAGE_HUB, json!({
        "url":server.base, "managementKey":KEY, "clientKey":CLIENT, "useForChats":true
    })).await.unwrap();
    accounts.published(Ok(Default::default())).unwrap();
    let hub = accounts.active_id(ClaudeCode, "chat").await.unwrap();
    let mut watch = accounts.watch_limit("chat");
    for (i, prompt) in ["undated", "retry", "dated", "retry again"].into_iter().enumerate() {
        let request = serde_json::from_value(json!({
            "harness":"claude-code", "prompt":prompt, "cwd":dir.path(), "model":"claude-opus-5-5",
            "sandbox":"workspace-write", "resume":null, "reasoning":null
        })).unwrap();
        core.sessions.dispatch("chat", ClaudeCode, request, Some(format!("m{i}"))).await.unwrap();
        tokio::time::timeout(Duration::from_secs(30), async {
            if i % 2 == 0 {
                let limited = watch.wait_for(Option::is_some).await.unwrap().clone().unwrap();
                assert_eq!(limited.resets_at.is_some(), i == 2);
                assert_eq!(accounts.blocked(ClaudeCode, &hub), Some(limited.resets_at));
            }
            while core.sessions.has_run("chat") {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }).await.unwrap();
        assert_eq!(server.hits("POST /v1/messages"), i + 1);
        if i % 2 == 1 {
            assert_eq!(accounts.blocked(ClaudeCode, &hub), None);
            assert!(accounts.limit("chat").is_none());
        }
    }
    core.sessions.shutdown().await;
}
