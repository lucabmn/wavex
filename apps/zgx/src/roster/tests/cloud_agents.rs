use super::*;
use zgx_script::testing::TestApp;

type Calls = Rc<RefCell<Vec<(String, Json)>>>;

fn command(app: &mut TestApp, name: &str) {
    app.host.run_command(&format!("agents_page.{name}"));
    app.frames(12);
    // The fixture opens Nova as the sidebar would: a Cloud agent's machine and how it stands are its profile.
    if name == "private" || name == "pending" {
        go(app, "/agent/nova/profile");
    }
}

fn pages_for(state: &'static str) -> (TestApp, Calls) {
    let calls = Calls::default();
    let mut app = pages_at("ui/cloud_agents_fixture.luau", calls.clone(), two_apps(), false, move |host, calls| {
        let calls = calls.clone();
        let delayed = Rc::new(RefCell::new(None::<std::task::Waker>));
        let current = Rc::new(RefCell::new(state.to_owned()));
        let reply = move |method: &'static str, params: Json| {
            let session = |state: &str| json!({
                "agentId": "nova", "deviceId": "cloud-agent-12345678-1234-4abc-8def-123456789abc", "state": state, "machine": "small",
            });
            let first = all(&calls, method).is_empty();
            calls.borrow_mut().push((method.into(), params.clone()));
            let response = match method {
                "CloudStatus" => Ok(json!({
                    "state": if state == "off" { "off" } else { "ready" },
                    "available": true, "deviceId": "cloud", "agentSessions": state != "old_edge", "machine": "small",
                    "machines": [{ "id":"small", "name":"Small", "creditMultiplier":1.5 }]
                })),
                "ListCloudAgentSessions" if state == "appeared" && first => Ok(json!({"available":true, "sessions":[]})),
                "ListCloudAgentSessions" if state == "appeared" => Ok(json!({"available":true, "sessions":[session("ready")]})),
                "ListCloudAgentSessions" if state == "invalid" => Ok(json!({"available":true, "sessions":[
                    {"agentId":"nova", "deviceId":"cloud-agent-12345678-1234-4abc-7def-123456789abc", "state":"data_expired"}
                ]})),
                "ListCloudAgentSessions" if state == "swapped" => Ok(json!({"available":true, "sessions":[
                    {"agentId":"nova", "deviceId":if first { "cloud-agent-12345678-1234-4abc-8def-123456789abc" } else { "cloud-agent-12345678-1234-4abc-bdef-123456789abc" }, "state":"data_expired"}
                ]})),
                "ListCloudAgentSessions" if state == "changed" => Ok(json!({"available":true, "sessions":[session(if first {"data_expired"} else {"error"})]})),
                "ListCloudAgentSessions" if state == "failed" => Err("Home did not answer".to_owned()),
                "ListCloudAgentSessions" if state == "unassigned" => Ok(json!({"available":true, "sessions":[]})),
                "ListCloudAgentSessions" if state == "blocked" => Ok(json!({"available":true, "sessions":[
                    {"agentId":"nova", "deviceId":"cloud-agent-12345678-1234-4abc-8def-123456789abc", "state":"sleeping","wakeBlocked":{"reason":"disk_too_small"}}
                ]})),
                "ListCloudAgentSessions" if state == "wrong" => Ok(json!({"available":true, "sessions":[
                    {"agentId":"another","deviceId":"cloud-agent-12345678-1234-4abc-8def-123456789abc","state":"ready"},
                    {"agentId":"nova","deviceId":"cloud-agent-12345678-1234-4abc-bdef-123456789abc","state":"sleeping"}
                ]})),
                "ListCloudAgentSessions" if state == "stale" && params["targetDeviceId"] == "box" =>
                    Ok(json!({"available":false,"sessions":[],"unavailable":"Account unavailable"})),
                "ListCloudAgentSessions" => Ok(json!({"available":true, "sessions":[session(&current.borrow())]})),
                "CloudAgentAction" if state == "error" => Err("No credits left".to_owned()),
                "CloudAgentAction" if state == "unassigned" && first => Ok(session("data_expired")),
                "Mutate" if state == "stopping" => Err("Wait for the machine to sleep, then archive again".to_owned()),
                "CloudAgentAction" => {
                    let next = if params["action"] == "sleep" { "sleeping" } else { "ready" };
                    *current.borrow_mut() = next.to_owned();
                    Ok(session(next))
                }
                "Mutate" if first && state == "uncertain" => Err("Connection lost".to_owned()),
                "Mutate" => Ok(json!({"ok":true,"agent":{"id":params["agentId"],"runDeviceId":"cloud-agent-12345678-1234-4abc-8def-123456789abc","mainChatId":"nova-main"}})),
                _ => panic!("unexpected {method}"),
            };
            let delayed = delayed.clone();
            async move {
                if state == "stale" && method == "ListCloudAgentSessions" {
                    if first {
                        let mut waiting = false;
                        std::future::poll_fn(|cx| {
                            if waiting {
                                return std::task::Poll::Ready(());
                            }
                            waiting = true;
                            *delayed.borrow_mut() = Some(cx.waker().clone());
                            std::task::Poll::Pending
                        }).await;
                    } else if let Some(waker) = delayed.borrow_mut().take() {
                        waker.wake();
                    }
                }
                response
            }
        };
        agent_actions(host, reply);
    });
    for name in ["team", "signed_in", "capable"] {
        command(&mut app, name);
    }
    (app, calls)
}

fn contains(app: &mut TestApp, words: &str) {
    assert!(app.texts().iter().any(|t| t.contains(words)), "missing {words}: {:?} {:?}", app.texts(), warned(app));
}

fn click(app: &mut TestApp, button: &str) {
    app.click(&format!("role:button \"{button}\""));
    app.frames(24);
}

#[test]
fn cloud_agent_creation_reads_only_then_reuses_the_id_on_error() {
    let (mut app, calls) = pages_for("uncertain");
    making(&mut app, "Nova");
    choose(&mut app, "Where it works", 3);
    assert_eq!(looked(&app).last().map(String::as_str), Some("cloud"));
    contains(&mut app, "1.5 credits per minute");
    contains(&mut app, "isolated");
    assert_eq!(all(&calls, "ListCloudAgentSessions"), [json!({"targetDeviceId":"mac"})]);
    for name in ["local_catalog", "empty_catalog"] {
        command(&mut app, name);
        click(&mut app, "Create agent");
        assert!(all(&calls, "Mutate").is_empty());
    }
    contains(&mut app, "No Cloud models");
    command(&mut app, "cloud_catalog");
    more(&mut app);
    assert!(app.find("#agent-edit-integrations").is_none());
    click(&mut app, "Create agent");
    contains(&mut app, "Connection lost");
    click(&mut app, "Create agent");
    let changes = all(&calls, "Mutate");
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0], changes[1]);
    let change = &changes[0];
    assert!(change["agentId"].as_str().is_some_and(wavex_proto::valid_agent_id));
    assert_eq!(change["targetDeviceId"], "mac");
    assert_eq!(change["op"], "saveAgent");
    assert_eq!(change["agent"]["homeDeviceId"], "mac");
    assert_eq!(change["agent"]["place"], "cloud");
    assert_eq!(change["agent"]["allowedIntegrations"], json!([]));
    assert!(change["agent"].get("repo").is_none());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn cloud_agent_bridge_leaves_normal_saves_local() {
    let (mut app, calls) = pages_for("ready");
    making(&mut app, "Normal");
    choose(&mut app, "Runs on", 2);
    click(&mut app, "Create agent");
    let changes = all(&calls, "Mutate");
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["agent"]["place"], "host");
    assert_eq!(changes[0]["agent"]["homeDeviceId"], "box");
    assert!(changes[0].get("targetDeviceId").is_none());
    assert!(all(&calls, "CloudAgentAction").is_empty());
}

#[test]
fn cloud_agent_existing_with_legacy_home_is_visible_but_cannot_be_changed() {
    let (mut app, calls) = pages_for("ready");
    command(&mut app, "old_engine");
    command(&mut app, "private");
    contains(&mut app, "cloud-agent-12345678-1234-4abc-8def-123456789abc");
    contains(&mut app, "Update Wavex");
    click(&mut app, "More");
    assert!(app.find("role:menuitem \"Delete\"").is_none());
    assert!(all(&calls, "ListCloudAgentSessions").is_empty());
    assert!(all(&calls, "Mutate").is_empty());
}

#[test]
fn cloud_agent_missing_capability_or_old_version_does_not_probe() {
    let (mut app, calls) = pages_for("ready");
    command(&mut app, "legacy");
    making(&mut app, "Nova");
    for name in ["legacy", "old_engine"] {
        command(&mut app, name);
        click(&mut app, "Where it works");
        contains(&mut app, "Update Wavex");
        app.click("#select-option-1");
        app.frames(10);
    }
    assert!(all(&calls, "ListCloudAgentSessions").is_empty());
}

#[test]
fn cloud_agent_capability_overrides_release_label_and_errors_keep_deletion_accessible() {
    let (mut app, calls) = pages_for("failed");
    command(&mut app, "old_version");
    command(&mut app, "private");
    command(&mut app, "empty_catalog");
    contains(&mut app, "cloud-agent-12345678-1234-4abc-8def-123456789abc");
    contains(&mut app, "Home did not answer");
    click(&mut app, "More");
    menu_row(&mut app, "Delete");
    app.frames(20);
    contains(&mut app, "permanently");
    click(&mut app, "Delete agent");
    assert_eq!(all(&calls, "Mutate"), [json!({"op":"deleteAgent","agentId":"nova","targetDeviceId":"box"})]);
}

#[test]
fn cloud_agent_off_and_home_errors_do_not_book() {
    for (state, reason) in [("off", "Turn on Cloud"), ("old_edge", "unavailable on this account"), ("failed", "Home did not answer")] {
        let (mut app, calls) = pages_for(state);
        making(&mut app, "Nova");
        click(&mut app, "Where it works");
        contains(&mut app, reason);
        assert!(all(&calls, "Mutate").is_empty());
        assert!(all(&calls, "CloudEnable").is_empty());
    }
}

#[test]
fn cloud_agent_signing_out_revokes_a_selection() {
    let (mut app, calls) = pages_for("ready");
    making(&mut app, "Nova");
    choose(&mut app, "Where it works", 3);
    command(&mut app, "cloud_catalog");
    command(&mut app, "signed_out");
    contains(&mut app, "Sign in to Wavex to use a private Cloud machine.");
    click(&mut app, "Create agent");
    assert!(all(&calls, "Mutate").is_empty());
}

#[test]
fn cloud_agent_retry_cannot_cross_accounts() {
    let (mut app, calls) = pages_for("uncertain");
    making(&mut app, "Nova");
    choose(&mut app, "Where it works", 3);
    command(&mut app, "cloud_catalog");
    click(&mut app, "Create agent");
    contains(&mut app, "Connection lost");
    // A replacement session may arrive without a signed-out frame closing the window.
    app.host.shared("account", Value::Nil).set(json_value(&json!({
        "state": "signed_in", "env": "test", "user": {"id": "u-2", "email": "second@example.test"}
    })));
    app.frames(30);
    assert_eq!(app.error(), None);
    let editor = app.host.states().into_iter()
        .filter(|(key, _)| key.ends_with("agent_edit_open") || key.ends_with("agent_edit_reservation"))
        .map(|(key, v)| (key, value_json(&v))).collect::<Vec<_>>();
    assert!(editor.iter().any(|(key, v)| key.ends_with("agent_edit_open") && v == false), "{editor:?}");
    assert!(!editor.iter().any(|(key, v)| key.ends_with("agent_edit_reservation") && v.is_string()), "{editor:?}");
    if let Some(node) = app.find("#agent-edit") {
        let visible = zgx_script::driver::shows(&app.ui.scene.borrow(), node);
        assert!(!visible, "{}", tree_under(&mut app, "#agent-edit"));
    }
    assert_eq!(all(&calls, "Mutate").len(), 1);
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn cloud_agent_stale_response_cannot_authorize_another_home() {
    let (mut app, calls) = pages_for("stale");
    making(&mut app, "Nova");
    choose(&mut app, "Runs on", 2);
    assert_eq!(all(&calls, "ListCloudAgentSessions"), [json!({"targetDeviceId":"mac"}), json!({"targetDeviceId":"box"})]);
    click(&mut app, "Where it works");
    contains(&mut app, "Account unavailable");
    app.click("#select-option-1");
    app.frames(12);
    choose(&mut app, "Runs on", 1);
    choose(&mut app, "Where it works", 3);
    command(&mut app, "cloud_catalog");
    choose(&mut app, "Runs on", 2);
    click(&mut app, "Create agent");
    assert!(all(&calls, "Mutate").is_empty());
    contains(&mut app, "Account unavailable");
    command(&mut app, "away");
    contains(&mut app, "offline");
    command(&mut app, "gone");
    contains(&mut app, "unavailable");
    // The vanished computer no longer counts towards the number of choices.
    // The person must still be able to pick the remaining one explicitly.
    choose(&mut app, "Runs on", 1);
    click(&mut app, "Create agent");
    let changes = all(&calls, "Mutate");
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["targetDeviceId"], "mac");
    assert_eq!(changes[0]["agent"]["place"], "cloud");
}

#[test]
fn cloud_agent_seat_only_offers_a_call_once_the_machine_is_assigned() {
    let (mut app, _) = pages_for("ready");
    // The agent's head calls it: only once its machine is assigned does it have a chat to call into.
    for (state, callable) in [("private", true), ("pending", false)] {
        command(&mut app, state);
        let head = tree_under(&mut app, "#agent-call");
        let roster = value_json(&app.host.shared("roster", Value::Nil).signal().get());
        let line = head.lines().next().unwrap_or("");
        assert_eq!(!line.contains(" disabled"), callable, "{state}: {roster} {head}");
    }
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn cloud_agent_requests_explain_storage_and_never_grant_integrations() {
    let (mut app, calls) = pages_for("ready");
    command(&mut app, "private");
    go(&app, "/office");
    command(&mut app, "cloud_request_delete");
    go(&app, "/office/needs");
    app.frames(25);
    contains(&mut app, "permanently deletes its files");
    command(&mut app, "cloud_request_archive");
    contains(&mut app, "keeps its Cloud machine");
    command(&mut app, "cloud_request_allowIntegration");
    contains(&mut app, "Connected apps are unavailable");
    assert!(app.find("#agent-requests >> role:button \"Approve\"").is_none());
    assert!(all(&calls, "roster.answer_request").is_empty());
}

#[test]
fn cloud_agent_devices_keep_machine_visible_if_home_disappears() {
    let (mut app, calls) = pages_for("ready");
    command(&mut app, "private");
    command(&mut app, "gone");
    go(&app, "/office");
    go(&app, "/devices");
    app.frames(24);
    contains(&mut app, "cloud-agent-12345678-1234-4abc-8def-123456789abc");
    contains(&mut app, "home computer is unavailable");
    assert!(all(&calls, "CloudAgentAction").is_empty());
}

#[test]
fn cloud_agent_editor_refuses_a_local_model_unavailable_in_cloud() {
    let (mut app, calls) = pages_for("ready");
    command(&mut app, "catalog");
    making(&mut app, "Nova");
    more(&mut app);
    press(&mut app, "#agent-edit >> role:button \"Model\"");
    app.frames(20);
    app.click("role:option \"Opus\"");
    app.frames(20);
    app.key(zgx::input::Key::Escape);
    app.frames(20);
    choose(&mut app, "Where it works", 3);
    command(&mut app, "cloud_catalog");
    contains(&mut app, "Choose a model available in Cloud");
    click(&mut app, "Create agent");
    assert!(all(&calls, "Mutate").is_empty());
}

#[test]
fn cloud_agent_mismatched_and_blocked_machines_offer_no_actions() {
    for (state, reason) in [("wrong", "unavailable"), ("blocked", "disk")] {
        let (mut app, calls) = pages_for(state);
        command(&mut app, "private");
        contains(&mut app, reason);
        for action in ["Wake", "Sleep", "Retry"] {
            assert!(app.find(&format!("role:button \"{action}\"")).is_none());
        }
        assert!(all(&calls, "CloudAgentAction").is_empty());
    }
}

#[test]
fn cloud_agent_actions_match_machine_and_expiration_needs_confirmation() {
    let (mut app, calls) = pages_for("data_expired");
    command(&mut app, "private");
    contains(&mut app, "cloud-agent-12345678-1234-4abc-8def-123456789abc");
    click(&mut app, "Retry");
    contains(&mut app, "permanently lost");
    assert!(all(&calls, "CloudAgentAction").is_empty());
    click(&mut app, "Cancel");
    assert!(all(&calls, "CloudAgentAction").is_empty());
    click(&mut app, "Retry");
    // A routine refresh of device metadata must neither close the confirmation
    // nor perform another account-wide read for the same home.
    command(&mut app, "old_version");
    assert_eq!(all(&calls, "ListCloudAgentSessions").len(), 1);
    click(&mut app, "Start fresh");
    click(&mut app, "Sleep");
    click(&mut app, "Wake");
    assert_eq!(all(&calls, "CloudAgentAction"), ["fresh", "sleep", "wake"].map(|action|
        json!({"agentId":"nova", "action":action, "targetDeviceId":"box", "expectedDeviceId":"cloud-agent-12345678-1234-4abc-8def-123456789abc"})));
    go(&app, "/office");
    go(&app, "/devices");
    app.frames(24);
    contains(&mut app, "cloud-agent-12345678-1234-4abc-8def-123456789abc");
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn cloud_agent_pending_cannot_start_conversations_and_failed_actions_say_why() {
    let (mut app, calls) = pages_for("error");
    command(&mut app, "pending");
    click(&mut app, "New task");
    assert!(app.find("role:dialog >> role:button \"Create task\"").is_none(), "{:?}", app.texts());
    contains(&mut app, "Waiting for");
    command(&mut app, "private");
    click(&mut app, "Retry");
    contains(&mut app, "No credits left");
    assert_eq!(all(&calls, "CloudAgentAction"), [json!({"targetDeviceId":"box","agentId":"nova","action":"retry","expectedDeviceId":"cloud-agent-12345678-1234-4abc-8def-123456789abc"})]);
    assert!(all(&calls, "roster.create_task").is_empty());
}

#[test]
fn cloud_agent_missing_device_retry_is_explicit_and_does_not_consent_to_expired_storage() {
    let (mut app, calls) = pages_for("unassigned");
    command(&mut app, "pending");
    contains(&mut app, "Waiting for");
    assert!(all(&calls, "CloudAgentAction").is_empty());
    click(&mut app, "Retry");
    contains(&mut app, "credits");
    assert!(all(&calls, "CloudAgentAction").is_empty());
    click(&mut app, "Set up machine");
    contains(&mut app, "Files expired");
    click(&mut app, "Retry");
    contains(&mut app, "permanently lost");
    assert_eq!(all(&calls, "CloudAgentAction"), [json!({"targetDeviceId":"box","agentId":"nova","action":"setup"})]);
    click(&mut app, "Cancel");
    assert!(all(&calls, "Mutate").is_empty());
}

#[test]
fn cloud_agent_still_stopping_shows_archive_error() {
    let (mut app, calls) = pages_for("stopping");
    command(&mut app, "private");
    click(&mut app, "More");
    menu_row(&mut app, "Archive");
    app.frames(20);
    click(&mut app, "Archive");
    contains(&mut app, "Wait for the machine to sleep");
    assert_eq!(all(&calls, "Mutate").len(), 1);
}

#[test]
fn cloud_agent_edit_archive_delete_target_home_and_explain_storage() {
    let (mut app, calls) = pages_for("ready");
    command(&mut app, "private");
    command(&mut app, "cloud_catalog");
    for label in ["Edit", "Archive", "Delete"] {
        click(&mut app, "More");
        menu_row(&mut app, label);
        app.frames(30);
        match label {
            "Edit" => {
                assert!(app.find("#agent-edit >> role:button \"Where it works\"").is_none());
                click(&mut app, "Save");
            }
            "Archive" => {
                contains(&mut app, "keeps its Cloud machine");
                click(&mut app, "Archive");
            }
            _ => {
                contains(&mut app, "permanently");
                contains(&mut app, "credits");
                assert_eq!(all(&calls, "Mutate").len(), 2);
                click(&mut app, "Delete agent");
            }
        }
    }
    let changes = all(&calls, "Mutate");
    assert_eq!(changes.len(), 3);
    for (change, op) in changes.iter().zip(["saveAgent","setAgentArchived","deleteAgent"]) {
        assert_eq!(change["targetDeviceId"], "box");
        assert_eq!(change["agentId"], "nova");
        assert_eq!(change["op"], op);
        assert!(change["agent"].get("place").is_none());
        assert!(change["agent"].get("homeDeviceId").is_none());
    }
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn cloud_agent_invalid_session_cannot_request_replacement() {
    let (mut app, _) = pages_for("invalid");
    command(&mut app, "pending");
    assert!(app.find("role:button \"Retry\"").is_none());
}

#[test]
fn cloud_agent_confirmation_rechecks_machine_and_state_even_before_assignment() {
    for state in ["swapped", "changed"] {
        let (mut app, calls) = pages_for(state);
        command(&mut app, "pending");
        click(&mut app, "Retry");
        click(&mut app, "Start fresh");
        assert!(all(&calls, "CloudAgentAction").is_empty(), "{state}");
        assert_eq!(all(&calls, "ListCloudAgentSessions").len(), 2);
    }
}

#[test]
fn cloud_agent_setup_cannot_replace_a_reservation_that_appears_while_confirming() {
    let (mut app, calls) = pages_for("appeared");
    command(&mut app, "pending");
    click(&mut app, "Retry");
    click(&mut app, "Set up machine");
    assert_eq!(all(&calls, "ListCloudAgentSessions").len(), 2);
    assert!(all(&calls, "CloudAgentAction").is_empty());
    assert!(app.find("role:button \"Sleep\"").is_some());
}

#[test]
fn cloud_agent_confirmation_does_not_follow_an_organization_switch() {
    let (mut app, calls) = pages_for("data_expired");
    command(&mut app, "private");
    click(&mut app, "Retry");
    let account = app.host.shared("account", Value::Nil);
    let mut next = value_json(&account.signal().get());
    next["organization_id"] = json!("next");
    account.set(json_value(&next));
    app.frames(32);
    let target = app.find("role:button \"Start fresh\"");
    assert!(!target.is_some_and(|node| zgx_script::driver::shows(&app.ui.scene.borrow(), node)));
    assert!(all(&calls, "CloudAgentAction").is_empty());
}
