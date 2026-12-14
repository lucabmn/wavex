use super::*;
use zgx_script::testing::TestApp;

#[test]
fn project_drafts_start_isolated_and_grants_are_single_use() {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let mut app = pages_at("ui/cloud_policy_fixture.luau", asked.clone(), json!({"available":false,"apps":[]}), false, |host, asked| {
        let asked = asked.clone();
        host.async_action("sessions.create", move |args| {
            asked.borrow_mut().push(("sessions.create".to_owned(), value_json(&args)));
            async { Err("Try again".to_owned()) }
        });
    });
    for cmd in ["cloud_stub.offer", "fixture.cloud_projects", "policy.draft"] {
        app.host.run_command(cmd);
        app.frames(30);
    }
    let grant = |app: &mut TestApp| {
        app.click("#composer-place-lead");
        app.frames(20);
        assert!(app.shown("role:menuitem \"Reaches\""), "{}", app.tree());
        assert!(has(app, "Isolated"), "{:?}", app.texts());
        app.click("role:menuitem \"Reaches\"");
        app.frames(20);
        assert!(has(app, "Can run commands and write to chats on your computers."), "{:?}", app.texts());
        app.click("role:option \"All devices Can run commands and write to chats on your computers.\"");
        app.frames(30);
    };
    let send = |app: &mut TestApp, expected: Json| {
        let before = all(&asked, "sessions.create").len();
        app.fill("role:textbox \"Message\"", "Try it");
        app.key(zgx::input::Key::Enter);
        app.frames(50);
        let creates = all(&asked, "sessions.create");
        assert_eq!(creates.len(), before + 1, "{creates:?} {:?}", app.texts());
        let req = creates.last().unwrap();
        assert_eq!(req["cloud"], true);
        assert_eq!(req["reach"], expected, "{req}");
    };
    grant(&mut app);
    send(&mut app, json!("devices"));
    send(&mut app, json!("isolated"));
    for command in ["policy.draft", "policy.switch"] {
        grant(&mut app);
        app.host.run_command(command);
        app.frames(30);
        send(&mut app, json!("isolated"));
    }
    grant(&mut app);
    app.host.run_command("cloud_stub.old_edge");
    app.frames(30);
    send(&mut app, Json::Null);
    assert_eq!(app.error(), None);
}

#[test]
fn settings_explain_each_chat_and_hide_the_choice_on_old_edge() {
    let mut app = pages_at("ui/cloud_policy_fixture.luau", Default::default(), json!({"available":false,"apps":[]}), false, |_, _| {});
    app.host.run_command("cloud_stub.offer");
    app.host.run_command("policy.settings");
    app.frames(40);
    let note = "New Cloud chats start isolated.";
    assert!(app.texts().iter().any(|t| t.contains(note)), "{:?}", app.texts());
    assert!(!app.shown("role:button \"New chats reach\""));
    app.host.run_command("cloud_stub.old_edge");
    app.frames(30);
    assert!(!app.texts().iter().any(|t| t.contains(note)));
}
