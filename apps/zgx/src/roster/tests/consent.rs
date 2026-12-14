use super::*;
use zgx_script::testing::TestApp;

type Calls = Rc<RefCell<Vec<(String, Json)>>>;

fn click(app: &mut TestApp, button: &str) {
    let button = format!("role:button \"{button}\"");
    into_view(app, &button);
    app.click(&button);
    app.frames(25);
    assert_eq!(app.error(), None);
}

/// The full review may reach below the fold (a long patch is shown uncut, a page holds several cards): the inbox is scrolled to the button first, as a person would.
fn into_view(app: &mut TestApp, button: &str) {
    if app.find("#agents-inbox").is_none() || app.find(button).is_none() {
        return;
    }
    let at = app.bounds(button);
    let list = app.bounds("#agents-inbox");
    if at.y + at.height > list.y + list.height {
        app.scroll("#agents-inbox", at.y - list.y - 100.);
        app.frames(12);
        if app.bounds(button).y >= at.y {
            app.scroll("#agents-inbox", -(at.y - list.y - 100.));
            app.frames(12);
        }
    }
}

pub(super) fn confirm_decline(app: &mut TestApp) {
    let button = "role:button \"Confirm decline\"";
    into_view(app, button);
    app.click(button);
}

fn pending(kind: &str) -> Json {
    if kind == "agent" {
        json!({"id":"ask","agentName":"Reader","at":1000,"status":"pending",
            "change":{"kind":"create","patch":{"name":"Reader","instructions":format!("{}Last line", "a\n".repeat(2001))}}})
    } else {
        json!({"id":"ask","action":"setEnabled","server":"mcp:docs","enabled":true,
            "title":"Docs","createdAt":1000,"status":"pending","reason":"Read docs"})
    }
}

fn server() -> Json {
    json!({"id":"docs","name":"Documents","agentName":"docs_alias","enabled":false,
        "transport":"stdio","command":"reader","args":["--all","two words"],"authKind":"none",
        "envKeys":["DOCS_KEY"],"headerKeys":[],"storage":"local","status":"disabled",
        "scopes":["docs.read"],"updatedAt":0})
}

fn reply(kind: &str) -> Json {
    use sha2::{Digest, Sha256};
    let hash = format!("{:x}", Sha256::digest(b"[null,null,[],null]"));
    json!({"requests":[pending(kind)],"revision":"a".repeat(64),"contextHash":hash,"canApprove":true,
        "servers":if kind == "mcp" {vec![server()]} else {vec![]},"presets":[]})
}

fn example(kind: &str, mode: &str) -> Json {
    let mut answer = reply(kind);
    match mode {
        "missing_args" => { answer["servers"][0].as_object_mut().unwrap().remove("args"); }
        "vault" => answer["servers"][0]["storage"] = json!("vault"),
        "no_args" => answer["servers"][0]["args"] = json!([]),
        "no_program" => answer["servers"][0]["command"] = Json::Null,
        "empty_path" => {
            answer["servers"][0]["transport"] = json!("http");
            answer["servers"][0]["url"] = json!("https://example.test");
            answer["servers"][0]["args"] = json!([]);
            answer["servers"][0].as_object_mut().unwrap().remove("command");
        }
        "legacy_disable" => {
            answer["requests"][0]["enabled"] = json!(false);
            answer["requests"][0]["server"] = json!("docs");
        }
        "grant" | "changed_target" => {
            use sha2::{Digest,Sha256};
            answer["requests"] = json!([{
                "id":"ask","agentName":"Scout","at":1000,"status":"pending","chatId":"t-report","byAgentId":"scout",
                "change":{"kind":"allowMcpServer","agentId":"scout","serverId":"docs"},
                "lines":[{"field":"allowedServers","value":"Documents"}]
            }]);
            answer["servers"] = json!([server()]);
            let agent = serde_json::from_value::<wavex_proto::Agent>(grant_target()).unwrap();
            let context = wavex_proto::agent_requests::review_context(Some(&agent), Some("t-report"), |_| Some(agent.clone()), |id| {
                serde_json::from_value(json!({"id":id,"deviceId":"mac","agentId":"scout","archived":false,
                    "createdAt":"2026-01-01T00:00:00Z"})).ok()
            });
            answer["contextHash"] = json!(format!("{:x}", Sha256::digest(context.to_string().as_bytes())));
        }
        "ambiguous" => answer["servers"] = json!([server(),server()]),
        "secret" => {
            answer["servers"][0]["args"] = json!(["--api-key", "private-test-value"]);
            answer["servers"][0]["headers"] = json!({"X-Key":"private-header-value"});
        }
        _ => {}
    }
    answer
}

fn grant_target() -> Json {
    json!({"id":"scout","name":"Scout","homeDeviceId":"mac","mainChatId":"scout-main",
        "place":"host","createdAt":"2026-01-02T00:00:00Z","allowedServers":[]})
}

fn page(kind: &'static str, settings: bool, mode: &'static str) -> (TestApp, Calls) {
    let calls = Calls::default();
    let mut app = pages_at("ui/agents_page_fixture.luau", calls.clone(), two_apps(), false, move |host, calls| {
        for name in ["mcp.refresh", "mcp.start_auth", "mcp.cancel_auth"] {
            host.async_action(name, |_| async { Ok(Value::Nil) });
        }
        let asked = calls.clone();
        crate::mcp::review::wire(host, move || {
            let asked = asked.clone();
            let call: crate::mcp::review::Call = Rc::new(move |method, params| {
                let first = all(&asked, method).is_empty();
                asked.borrow_mut().push((method.into(), params.clone()));
                let mut answer = example(kind, mode);
                match method {
                    "EngineReady" => answer = json!({"ready": mode != "starting"}),
                    "EngineInfo" => answer = json!({
                        "workspaceScope":"synced",
                        "deviceId": if mode == "holder" && !first {"other"} else {"mac"},
                        "capabilities":if mode.starts_with("legacy") || (mode == "downgrade" && !first) {vec![]} else {vec!["request-review-v1"]}
                    }),
                    "ReviewRequest" => match mode {
                        "unavailable" => return Box::pin(async { Err("offline".into()) }),
                        "foreign" => answer["requests"][0]["id"] = json!("foreign"),
                        "duplicate" => answer["requests"] = json!([pending(kind),pending(kind)]),
                        "not_pending" => answer["requests"][0].as_object_mut().unwrap().remove("status").map(drop).unwrap(),
                        "forbidden" => answer["canApprove"] = json!(false),
                        "no_revision" => answer["revision"] = Json::Null,
                        "unknown" => answer["requests"][0]["newField"] = json!("hidden"),
                        "bad_context" => answer["contextHash"] = json!("0".repeat(64)),
                        "revision" if !first => answer["revision"] = json!("b".repeat(64)),
                        "arguments" if !first => answer["servers"][0]["args"] = json!(["--different"]),
                        "reason" if !first => answer["requests"][0]["reason"] = json!("another reason"),
                        "read_error" if !first => return Box::pin(async { Err("error".into()) }),
                        _ => {}
                    },
                    "ListMcpServers" | "ListAgentRequests" => {
                        for key in ["revision","contextHash","canApprove"] { answer.as_object_mut().unwrap().remove(key); }
                    }
                    "ResolveReviewedRequest" | "ResolveMcpRequest" | "ResolveAgentRequest" => {
                        if mode == "resolve_error" { return Box::pin(async { Err("closed".into()) }); }
                        let done = json!({"id":"ask","status":if params["approve"] == true {"approved"} else {"declined"}});
                        answer = if kind == "agent" { json!({"request":done}) } else { done };
                    }
                    _ => panic!("unexpected {method}"),
                }
                Box::pin(async move { Ok(answer) })
            });
            async move { Ok(call) }
        });
    });
    for name in ["team", "signed_in", "open"] {
        app.host.run_command(&format!("agents_page.{name}"));
        app.frames(12);
    }
    if matches!(mode, "grant" | "changed_target") {
        let mut target = grant_target();
        if mode == "changed_target" { target["name"] = json!("New agent"); }
        ROSTER.with(|r| r.heard(json!({"agents":[target]})));
        app.host.shared("roster", Value::Nil).set(ROSTER.with(|r| r.value()));
    }
    let snapshot = example(kind, mode);
    if kind == "agent" {
        app.host.shared("roster.requests", Value::Nil).set(json_value(&requests_shown(&snapshot)));
    } else {
        app.host.shared("mcp.servers", Value::Nil).set(json_value(&json!({
            "loaded":true,"requests":snapshot["requests"],"servers":snapshot["servers"],"presets":[]
        })));
    }
    app.frames(24);
    go(&app, "/office/needs");
    app.frames(24);
    if settings { click(&mut app, "Open in Settings"); }
    (app, calls)
}

fn no_write(calls: &Calls) {
    for name in ["roster.answer_request", "mcp.resolve_request", "ResolveReviewedRequest", "ResolveMcpRequest", "ResolveAgentRequest"] {
        assert!(all(calls, name).is_empty(), "{name}");
    }
}

#[test]
fn consent_long_agent_patch_needs_uncut_review_and_exact_revision() {
    let (mut app, calls) = page("agent", false, "");
    click(&mut app, "Approve");
    no_write(&calls);
    assert!(app.texts().iter().any(|t| t.ends_with("Last line")));
    click(&mut app, "Confirm approval");
    assert_eq!(all(&calls, "ReviewRequest"), vec![json!({"kind":"agent","id":"ask"}); 2]);
    assert_eq!(all(&calls, "ResolveReviewedRequest"), [json!({"kind":"agent","id":"ask","approve":true,"expectedRevision":"a".repeat(64)})]);
}

#[test]
fn consent_local_server_details_in_both_views() {
    for settings in [false, true] {
        let (mut app, calls) = page("mcp", settings, "");
        click(&mut app, "Allow");
        no_write(&calls);
        for words in ["docs", "Documents", "docs.read", "DOCS_KEY", "reader --all \"two words\""] {
            assert!(has(&mut app, words), "{words}");
        }
        assert!(app.texts().iter().any(|s| s.contains("with your permissions")));
        click(&mut app, "Confirm approval");
        assert_eq!(all(&calls, "ResolveReviewedRequest"), [json!({"kind":"mcp","id":"ask","approve":true,"expectedRevision":"a".repeat(64)})]);
    }
}

#[test]
fn consent_no_legacy_retry_or_unverified_approval() {
    for mode in ["unavailable", "foreign", "duplicate", "not_pending", "forbidden", "no_revision", "legacy", "unknown", "bad_context", "no_program", "ambiguous"] {
        let (mut app, calls) = page("mcp", true, mode);
        click(&mut app, "Allow");
        no_write(&calls);
        assert!(app.find("role:button \"Confirm approval\"").is_none(), "{mode}");
        assert_eq!(all(&calls, "ReviewRequest").len(), usize::from(mode != "legacy"));
        assert_eq!(all(&calls, "ListMcpServers").len(), usize::from(mode == "legacy"));
    }
}

#[test]
fn consent_changed_details_revision_or_holder_require_new_decision() {
    for mode in ["revision", "arguments", "reason", "holder", "downgrade", "read_error", "resolve_error"] {
        let (mut app, calls) = page("mcp", false, mode);
        click(&mut app, "Allow");
        no_write(&calls);
        click(&mut app, "Confirm approval");
        if mode == "resolve_error" {
            assert_eq!(all(&calls, "ResolveReviewedRequest").len(), 1);
            assert!(all(&calls, "ResolveMcpRequest").is_empty());
        } else {
            no_write(&calls);
        }
        assert!(app.find("role:button \"Confirm approval\"").is_none(), "{mode}");
    }
}

#[test]
fn consent_decline_is_also_bound_and_legacy_create_remains_possible() {
    for (kind, mode, action, confirm, method) in [
        ("mcp", "forbidden", "Decline", "Confirm decline", "ResolveReviewedRequest"),
        ("mcp", "legacy", "Decline", "Confirm decline", "ResolveMcpRequest"),
        ("agent", "legacy", "Approve", "Confirm approval", "ResolveAgentRequest"),
    ] {
        let (mut app, calls) = page(kind, false, mode);
        click(&mut app, action);
        no_write(&calls);
        click(&mut app, confirm);
        let replies = all(&calls, method);
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0]["approve"], action == "Approve");
        assert_eq!(replies[0].get("expectedRevision").is_some(), mode != "legacy");
    }
}

#[test]
fn consent_cloud_delete_only_via_protected_route() {
    let mut app = pages_at("ui/cloud_agents_fixture.luau", Default::default(), two_apps(), false, |host,_| {
        host.async_action("roster.cloud_sessions", |_| async { Ok(Value::Nil) });
    });
    for name in ["team","signed_in","capable","private","cloud_request_delete","open"] {
        app.host.run_command(&format!("agents_page.{name}"));
        app.frames(12);
    }
    go(&app, "/office/needs");
    app.frames(24);
    assert!(app.texts().iter().any(|t| t.contains("permanently deletes its files")));
    assert!(app.find("#agent-requests >> role:button \"Approve\"").is_none());
}

#[test]
fn consent_local_complete_empty_arguments_and_origin_and_safe_legacy_disable() {
    for mode in ["no_args", "empty_path", "legacy_disable"] {
        let (mut app, calls) = page("mcp", false, mode);
        click(&mut app, "Allow");
        no_write(&calls);
        click(&mut app, "Confirm approval");
        assert_eq!(all(&calls, if mode == "legacy_disable" { "ResolveMcpRequest" } else { "ResolveReviewedRequest" }).len(), 1);
    }
}

#[test]
fn consent_account_and_same_id_watch_changes_remove_confirmation() {
    for settings in [false, true] {
        let (mut app, calls) = page("mcp", settings, "");
        click(&mut app, "Allow");
        assert!(app.find("role:button \"Confirm approval\"").is_some());
        app.host.shared("account", Value::Nil).set(json_value(&json!({
            "state":"signed_in","env":"test","user":{"id":"other","email":"other@example.test"}
        })));
        app.frames(20);
        assert!(app.find("role:button \"Confirm approval\"").is_none());
        click(&mut app, "Allow");
        assert!(app.find("role:button \"Confirm approval\"").is_some());
        let mut next = reply("mcp");
        next["requests"][0]["reason"] = json!("Another reason");
        next["loaded"] = json!(true);
        app.host.shared("mcp.servers", Value::Nil).set(json_value(&next));
        app.frames(24);
        assert!(app.find("role:button \"Confirm approval\"").is_none());
        assert!(app.texts().iter().any(|t| t.contains("Another reason")));
        click(&mut app, "Allow");
        assert!(app.find("role:button \"Confirm approval\"").is_none());
        no_write(&calls);
    }
}

#[test]
fn consent_withheld_execution_credentials_never_authorize_or_show() {
    let (mut app, calls) = page("mcp", false, "secret");
    assert!(!app.texts().iter().any(|t| t.contains("private-test-value")));
    click(&mut app, "Allow");
    assert!(!app.texts().iter().any(|t| t.contains("private-test-value") || t.contains("private-header-value")));
    assert!(app.find("role:button \"Confirm approval\"").is_none());
    no_write(&calls);
}

#[test]
fn consent_agent_grant_checks_target_main_chat_asker_and_exact_server() {
    for mode in ["grant", "changed_target"] {
        let (mut app, calls) = page("agent", false, mode);
        click(&mut app, "Approve");
        no_write(&calls);
        for words in ["scout", "docs", "Documents", "docs.read", "reader --all \"two words\""] {
            assert!(has(&mut app, words), "{words}: {:?}", app.texts());
        }
        if mode == "grant" {
            click(&mut app, "Confirm approval");
            assert_eq!(all(&calls, "ResolveReviewedRequest").len(), 1);
        } else {
            assert!(app.find("role:button \"Confirm approval\"").is_none());
        }
    }
}

#[test]
fn consent_missing_args_does_not_mean_no_arguments() {
    let (mut app, calls) = page("mcp", false, "missing_args");
    click(&mut app, "Allow");
    assert!(app.find("role:button \"Confirm approval\"").is_none());
    no_write(&calls);
}

#[test]
fn consent_vault_edit_requires_manual_management() {
    let (mut app, calls) = page("mcp", false, "vault");
    click(&mut app, "Allow");
    assert!(app.find("role:button \"Confirm approval\"").is_none());
    no_write(&calls);
}

#[test]
fn consent_waits_for_ready_before_reading_the_capability() {
    let (mut app, calls) = page("agent", false, "starting");
    click(&mut app, "Approve");
    assert_eq!(all(&calls, "EngineReady"), [json!({})]);
    assert!(all(&calls, "EngineInfo").is_empty());
    assert!(all(&calls, "ReviewRequest").is_empty());
    assert!(all(&calls, "ListAgentRequests").is_empty());
    no_write(&calls);
}
