//! Needs you beside the office, and what each desk says its agent is on.

use super::*;
use zgx_script::testing::TestApp;

fn studio(asked: Rc<RefCell<Vec<(String, Json)>>>, command: &str) -> TestApp {
    let mut app = pages(asked);
    assert!(app.host.run_command(command), "no command {command}");
    app.host.set_state("agents_show_office", zgx_script::Value::Bool(true)).unwrap();
    app.host.run_command("agents_page.open");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert!(app.find("#agents-stage").is_some(), "the office isn't showing:\n{}", app.tree());
    app
}

fn resize(app: &mut TestApp, w: f32, h: f32) {
    app.ui.scene.borrow_mut().resize(w, h);
    app.frames(30);
    assert_eq!(app.error(), None);
}

#[test]
fn beside_the_office_only_a_chat_whose_agent_said_what_it_needs_is_put_away() {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let mut app = studio(asked.clone(), "agents_page.studio");
    // Iris said what she needs: that is put away from here. Ruben's task went wrong and said nothing: it is opened, not put away.
    assert!(app.find("#agents-needs >> \"Refund it in full, or offer a credit first?\"").is_some(), "{}", app.tree());
    assert!(app.find("#agents-needs >> \"Sync the October invoices\"").is_some(), "{}", app.tree());
    // A card shows what can be done about it once it is open; the first is open to begin with.
    assert!(app.find("#agents-needs >> role:button \"Put away\"").is_none(), "{}", app.tree());
    app.click("#agents-needs >> role:button \"Reply to the refund request\"");
    app.frames(20);
    app.click("#agents-needs >> role:button \"Sync the October invoices\"");
    app.frames(20);
    assert!(app.find("#agents-needs >> role:button \"Open chat\"").is_some(), "{}", app.tree());
    assert!(app.find("#agents-needs >> role:button \"Put away\"").is_none(), "{}", app.tree());
    app.click("#agents-needs >> role:button \"Reply to the refund request\"");
    app.frames(20);
    assert!(app.find("#agents-needs >> role:button \"Put away\"[1]").is_some(), "{}", app.tree());
    assert!(app.find("#agents-needs >> role:button \"Put away\"[2]").is_none(), "{}", app.tree());
    app.click("#agents-needs >> role:button \"Put away\"");
    app.frames(20);
    assert_eq!(app.error(), None);
    assert_eq!(asked.borrow().last().cloned(), Some(("roster.put_away".to_owned(), json!({ "chat": "s-refund" }))));
    // Nothing is archived or deleted from here.
    assert!(all(&asked, "roster.set_archived").is_empty() && all(&asked, "roster.delete").is_empty());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn beside_the_office_needs_you_counts_and_lists_what_the_tab_counts() {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let mut app = studio(asked.clone(), "agents_page.studio");
    // Maya's request, Iris's question, Ruben's failed task and a chat of no agent waiting on the person; Noor's finished report waits in the tab, not here.
    assert_eq!(needs_count(&mut app), Some(4));
    assert_eq!(count_in(&mut app, "#agents-needs"), Some(4), "{}", app.tree());
    for words in ["Maya asks for a new agent: Scheduler", "Reply to the refund request", "Sync the October invoices", "Ship the release"] {
        assert!(app.find(&format!("#agents-needs >> \"{words}\"")).is_some(), "missing {words}: {:?}", app.texts());
    }
    assert!(app.find("#agents-needs >> \"Weekly signups report\"").is_none(), "{}", app.tree());
    // A request is answered in its card, through the same review as on the Needs you page: the first press shows all it would change and only the second answers.
    for answer in ["Approve", "Decline"] {
        assert!(app.find(&format!("#agents-needs >> role:button \"{answer}\"")).is_some(), "{answer}:\n{}", app.tree());
    }
    assert!(app.find("#agents-needs >> role:button \"Confirm approval\"").is_none(), "{}", app.tree());
    app.click("#agents-needs >> role:button \"Approve\"");
    app.frames(20);
    assert_eq!(app.error(), None);
    assert!(all(&asked, "roster.answer_request").is_empty(), "answered on the first press");
    assert!(app.find("#agents-needs >> role:button \"Confirm approval\"").is_some(), "{}", app.tree());
    assert!(app.find("#agents-needs >> \"Keeps the calendar\"").is_some(), "the review shows the change: {:?}", app.texts());
    app.click("#agents-needs >> role:button \"Confirm approval\"");
    app.frames(20);
    assert_eq!(app.error(), None);
    let answered = all(&asked, "roster.answer_request");
    assert_eq!(answered.len(), 1, "{answered:?}");
    assert!(answered[0].to_string().contains("q-scheduler"), "{answered:?}");
    go(&app, "/office/needs");
    app.frames(30);
    assert!(app.find("#agents-inbox >> \"Weekly signups report\"").is_some(), "{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn needs_you_over_a_small_office_closes_when_the_office_goes_or_the_window_changes() {
    let mut app = studio(Default::default(), "agents_page.studio");
    resize(&mut app, 960., 680.);
    assert!(app.find("#agents-needs-list").is_none(), "{}", app.tree());
    assert_eq!(count_in(&mut app, "#agents-needs-folded"), Some(4), "{}", app.tree());

    // Opened over the office, it goes with the office.
    app.click("role:button \"Show Needs you\"");
    app.frames(30);
    assert!(app.find("#agents-needs-list").is_some(), "{}", app.tree());
    go(&app, "/tasks");
    app.frames(20);
    go(&app, "/office");
    app.frames(30);
    assert!(app.find("#agents-needs-list").is_none(), "it stayed over the office:\n{}", app.tree());

    // Opened again, a wider window puts it beside the office, and a small one again folds it.
    app.click("role:button \"Show Needs you\"");
    app.frames(30);
    assert!(app.find("#agents-needs-list").is_some(), "{}", app.tree());
    resize(&mut app, 1400., 1000.);
    assert!(app.find("#agents-needs-list").is_some(), "{}", app.tree());
    resize(&mut app, 960., 680.);
    assert!(app.find("#agents-needs-list").is_none(), "it stayed over the office:\n{}", app.tree());

    // What the person chose in a wide window stays as they left it.
    resize(&mut app, 1400., 1000.);
    app.click("role:button \"Hide Needs you\"");
    app.frames(30);
    resize(&mut app, 960., 680.);
    resize(&mut app, 1400., 1000.);
    assert!(app.find("#agents-needs-list").is_none(), "{}", app.tree());
    app.click("role:button \"Show Needs you\"");
    app.frames(30);
    assert!(app.find("#agents-needs-list").is_some(), "{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_desk_says_its_agent_is_at_work_in_its_own_chat_and_not_on_nothing_or_on_old_tasks() {
    let mut app = studio(Default::default(), "agents_page.studio_main_at_work");
    for seat in ["Maya, Working", "Noor, Working"] {
        assert!(app.find(&format!("#agents-stage >> role:button \"{seat}\"")).is_some(), "{}", app.tree());
    }
    // Maya works in the chat she named, and has nothing else: her plate on the glass shows it while pointed at. Noor works in her main chat, past the reports she finished.
    app.hover("#agents-stage >> role:button \"Maya, Working\"");
    app.frames(10);
    assert!(app.find("#agents-stage >> \"Plan the offsite\"").is_some(), "{:?}", app.texts());
    assert!(app.find("#agents-stage >> \"Main chat\"").is_some(), "{:?}", app.texts());
    assert!(app.find("#agents-stage >> \"Nothing right now\"").is_none(), "{:?}", app.texts());
    assert!(app.find("#agents-stage >> \"Weekly signups report\"").is_none(), "{:?}", app.texts());
    // The others are as they were: at work on their tasks, waiting on the person, or gone wrong.
    for words in ["Fix the flaky upload test", "Reply to the refund request", "Sync the October invoices"] {
        assert!(app.find(&format!("#agents-stage >> \"{words}\"")).is_some(), "missing {words}: {:?}", app.texts());
    }
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn the_bar_under_the_office_sends_what_the_person_types_into_the_chiefs_own_chat() {
    let asked: Rc<RefCell<Vec<(String, Json)>>> = Default::default();
    let mut app = pages_at("ui/agents_page_fixture.luau", asked.clone(), json!({ "available": false, "apps": [] }), false, |host, asked| {
        let asked = asked.clone();
        host.async_action("chat.send", move |args| {
            asked.borrow_mut().push(("chat.send".to_owned(), value_json(&args)));
            async move { Ok(Value::Nil) }
        });
    });
    assert!(app.host.run_command("agents_page.studio"));
    app.host.set_state("agents_show_office", zgx_script::Value::Bool(true)).unwrap();
    app.host.run_command("agents_page.open");
    app.frames(40);
    assert_eq!(app.error(), None);
    // Nothing to send yet.
    app.click("#agents-office-bar >> role:button \"Send\"");
    app.frames(10);
    assert!(all(&asked, "chat.send").is_empty());
    app.fill("#agents-office-bar >> role:textbox \"Message to Maya\"", "Plan the offsite for May");
    app.frames(5);
    app.click("#agents-office-bar >> role:button \"Send\"");
    app.frames(20);
    assert_eq!(app.error(), None);
    let sent = all(&asked, "chat.send");
    assert_eq!(sent.len(), 1, "{:?} {:?}", asked.borrow(), app.texts());
    assert_eq!(sent[0]["session"], json!("maya-main"), "{sent:?}");
    assert_eq!(sent[0]["text"], json!("Plan the offsite for May"), "{sent:?}");
    // The box is empty again, and nothing new was asked of the roster.
    assert!(app.find("#agents-office-bar >> \"Plan the offsite for May\"").is_none(), "{}", app.tree());
    assert!(all(&asked, "roster.create_task").is_empty());
    // Over the glass office, first the words that went, then Maya writing.
    assert!(app.find("#office-bubble").is_some(), "no bubble:\n{}", app.tree());
    assert!(app.find("role:button \"Maya: Plan the offsite for May\"").is_some(), "{}", app.tree());
    app.skip_frames(150);
    app.frames(5);
    assert!(app.find("role:button \"Maya is writing\"").is_some(), "{}", app.tree());
    // Enter sends the next, and that replaces what the bubble said.
    app.fill("#agents-office-bar >> role:textbox \"Message to Maya\"", "And book the train");
    app.frames(5);
    app.keys("enter");
    app.frames(20);
    let sent = all(&asked, "chat.send");
    assert_eq!(sent.len(), 2, "{:?}", asked.borrow());
    assert_eq!(sent[1]["text"], json!("And book the train"), "{sent:?}");
    assert!(app.find("role:button \"Maya: And book the train\"").is_some(), "{}", app.tree());
    assert!(app.find("#agents-office-bar >> \"And book the train\"").is_none(), "{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn what_the_bar_could_not_send_stays_in_it_with_why_beside_it() {
    let asked: Rc<RefCell<Vec<(String, Json)>>> = Default::default();
    let mut app = pages_at("ui/agents_page_fixture.luau", asked.clone(), json!({ "available": false, "apps": [] }), false, |host, _| {
        host.async_action("chat.send", |_| async { Err("The device is offline".to_owned()) });
    });
    assert!(app.host.run_command("agents_page.studio"));
    app.host.set_state("agents_show_office", zgx_script::Value::Bool(true)).unwrap();
    app.host.run_command("agents_page.open");
    app.frames(40);
    app.fill("#agents-office-bar >> role:textbox \"Message to Maya\"", "Plan the offsite for May");
    app.frames(5);
    app.click("#agents-office-bar >> role:button \"Send\"");
    app.frames(20);
    assert_eq!(app.error(), None);
    // The words stay, why stands at the field, and nothing floats over the glass office.
    assert!(app.find("#agents-office-talk-failed").is_some(), "{}", app.tree());
    assert!(app.texts().iter().any(|t| t.contains("The device is offline")), "{:?}", app.texts());
    assert!(app.find("#office-bubble").is_none(), "{}", app.tree());
    assert!(app.texts().iter().any(|t| t == "Plan the offsite for May"), "{:?}", app.texts());
    // Changed, the words are new, and the error goes.
    app.fill("#agents-office-bar >> role:textbox \"Message to Maya\"", "Plan the offsite");
    app.frames(5);
    assert!(app.find("#agents-office-talk-failed").is_none(), "{}", app.tree());
}

#[test]
fn maya_answering_shows_over_her_office_and_opens_her() {
    let asked: Rc<RefCell<Vec<(String, Json)>>> = Default::default();
    let mut app = studio(asked, "agents_page.studio_answered");
    let reply = "role:button \"Maya: Yes. I'll draft a plan and ask Noor for a venue shortlist by Friday.\"";
    assert!(app.find(reply).is_some(), "{}", app.tree());
    app.click(reply);
    app.frames(30);
    assert_eq!(app.error(), None);
    assert!(app.find("#agents-stage").is_none(), "the office is still showing");
}

#[test]
fn an_office_of_the_chief_alone_invites_a_first_hire_and_one_with_no_chief_a_chief() {
    let asked: Rc<RefCell<Vec<(String, Json)>>> = Default::default();
    let mut app = studio(asked.clone(), "agents_page.studio_solo");
    assert!(app.find("#agents-office-invite >> role:button \"Hire\"").is_some(), "{}", app.tree());
    assert!(app.texts().iter().any(|t| t.starts_with("Only Maya is here so far")), "{:?}", app.texts());
    // The bar does not hire a second time.
    assert!(app.find("#agents-office-hire").is_none(), "{}", app.tree());

    let mut app = studio(asked.clone(), "agents_page.studio_no_chief");
    assert!(app.find("#agents-office-invite >> role:button \"Create your chief\"").is_some(), "{}", app.tree());

    // A team with a chief has nothing to be invited to.
    let mut app = studio(asked, "agents_page.studio");
    assert!(app.find("#agents-office-invite").is_none(), "{}", app.tree());
    assert!(app.find("#agents-office-hire").is_some(), "{}", app.tree());
}

fn overview(asked: Rc<RefCell<Vec<(String, Json)>>>) -> TestApp {
    let mut app = pages_at("ui/agents_page_fixture.luau", asked.clone(), json!({ "available": false, "apps": [] }), false, |host, asked| {
        let asked = asked.clone();
        host.async_action("chat.send", move |args| {
            asked.borrow_mut().push(("chat.send".to_owned(), value_json(&args)));
            async move { Ok(Value::Nil) }
        });
    });
    app.host.run_command("agents_page.studio");
    app.host.run_command("agents_page.open");
    app.frames(36);
    app
}

#[test]
fn shortcuts_keep_the_chats_in_reach_and_can_be_changed_or_hidden() {
    let mut app = overview(Default::default());
    app.click("#sidebar-switch-chats");
    app.frames(36);
    assert!(app.find("#agents-above-chats").is_some());
    assert!(app.find("#agent-shortcut-question").is_some());
    assert!(app.find("role:button \"Fix the build\"").is_some());
    app.click("#agent-pins");
    app.frames(16);
    app.click("#pin-agent-felix");
    app.frames(16);
    assert!(app.find("#agent-shortcut-3").is_none());
    if app.find("#pin-agent-iris").is_none() {
        app.click("#agent-pins");
        app.frames(16);
    }
    app.click("#pin-agent-iris");
    app.frames(16);
    assert!(app.find("#agent-shortcut-3 >> \"Iris\"").is_some());
    if app.find("#hide-agent-pins").is_none() {
        app.click("#agent-pins");
        app.frames(16);
    }
    app.click("#hide-agent-pins");
    app.frames(24);
    assert!(app.find("#agents-above-chats").is_none());
    app.click("#sidebar-switch-agents");
    app.frames(36);
    app.click("#office-more");
    app.frames(16);
    app.click("#toggle-agent-pins");
    app.frames(16);
    app.click("#sidebar-switch-chats");
    app.frames(36);
    app.click("#agent-shortcut-3");
    app.frames(36);
    assert_eq!(super::sidebar_switch::state_of(&app, "shell_route_path"), json!("/session/iris-main"));
    assert_eq!(app.error(), None);
}

#[test]
fn an_agent_removed_while_planning_can_be_deselected_without_losing_the_goal() {
    let asked: Rc<RefCell<Vec<(String, Json)>>> = Default::default();
    let mut app = overview(asked.clone());
    resize(&mut app, 1240., 970.);
    app.fill("#agents-overview >> role:textbox \"What should the team do?\"", "Inspect the UI");
    app.frames(8);
    app.click("#toggle-parallel");
    app.frames(12);
    app.click("#parallel-agent-theo");
    app.frames(16);
    app.click("#scope-test-theo");
    app.frames(8);
    app.host.run_command("agents_page.studio_solo");
    app.frames(24);
    assert!(app.find("#parallel-agent-theo").is_none());
    app.click("#remove-unavailable");
    app.frames(12);
    assert!(app.find("#remove-unavailable").is_none());
    assert_eq!(super::sidebar_switch::state_of(&app, "parallel_members"), json!(["maya"]));
    assert_eq!(super::sidebar_switch::state_of(&app, "parallel_focus_theo"), json!(""));
    assert_eq!(super::sidebar_switch::state_of(&app, "team_goal"), json!("Inspect the UI"));
    assert!(all(&asked, "roster.create_task").is_empty());
    assert!(all(&asked, "chat.send").is_empty());
    assert_eq!(app.error(), None);
}

#[test]
fn parallel_agents_receive_distinct_scopes_and_only_failed_creations_retry() {
    let asked: Rc<RefCell<Vec<(String, Json)>>> = Default::default();
    let mut app = pages_at("ui/agents_page_fixture.luau", asked.clone(), json!({ "available": false, "apps": [] }), false, |host, asked| {
        let created = asked.clone();
        let dispatched = asked.clone();
        host.async_action("roster.create_task", move |args| {
            let input = value_json(&args);
            let id = input["agent"].as_str().unwrap().to_owned();
            created.borrow_mut().push(("roster.create_task".to_owned(), input));
            let fail = id == "theo" && all(&created, "roster.create_task").iter().filter(|v| v["agent"] == "theo").count() == 1;
            async move {
                if fail {
                    Err("Computer unavailable".to_owned())
                } else {
                    Ok(json_value(&json!(format!("run-{id}"))))
                }
            }
        });
        host.async_action("chat.send", move |args| {
            dispatched.borrow_mut().push(("chat.send".to_owned(), value_json(&args)));
            async move { Ok(Value::Nil) }
        });
    });
    app.host.run_command("agents_page.studio");
    app.host.run_command("agents_page.open");
    app.frames(36);
    resize(&mut app, 1240., 970.);
    app.fill("#agents-overview >> role:textbox \"What should the team do?\"", "Inspect the UI");
    app.frames(8);
    app.click("#toggle-parallel");
    app.frames(16);
    assert_eq!(app.error(), None);
    assert!(app.find("#parallel-agent-theo").is_some(), "{:?}", app.texts());
    app.click("#parallel-agent-theo");
    app.frames(18);
    app.click("#scope-plan-maya");
    app.frames(8);
    app.click("#scope-test-theo");
    app.frames(12);
    assert!(all(&asked, "roster.create_task").is_empty());
    app.click("#start-parallel");
    app.frames(38);
    assert_eq!(app.error(), None);
    assert_eq!(all(&asked, "roster.create_task").len(), 2);
    assert_eq!(all(&asked, "chat.send").len(), 1);
    app.click("#parallel-result-theo");
    app.frames(36);
    let tasks = all(&asked, "roster.create_task");
    assert_eq!(tasks.len(), 3);
    assert_eq!(tasks[2]["agent"], "theo");
    let sent = all(&asked, "chat.send");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0]["session"], "run-maya");
    assert_eq!(sent[1]["session"], "run-theo");
    assert_eq!(super::sidebar_switch::state_of(&app, "parallel_focus_maya"), json!(""));
    assert_eq!(super::sidebar_switch::state_of(&app, "parallel_focus_theo"), json!(""));
    let plan = sent[0]["text"].as_str().unwrap();
    let check = sent[1]["text"].as_str().unwrap();
    assert!(plan.starts_with("Inspect the UI") && plan.contains("dependencies") && !plan.contains("commands"));
    assert!(check.starts_with("Inspect the UI") && check.contains("commands") && !check.contains("dependencies"));
    assert_eq!(app.error(), None);
}

#[test]
fn a_goal_opens_an_editable_routine_without_sending_or_saving_it() {
    let asked: Rc<RefCell<Vec<(String, Json)>>> = Default::default();
    let mut app = overview(asked.clone());
    app.fill("#agents-overview >> role:textbox \"What should the team do?\"", "Review pending requests");
    app.frames(8);
    app.click("#schedule-goal");
    app.frames(24);
    assert_eq!(super::sidebar_switch::state_of(&app, "agent_routine_open"), json!(true));
    assert_eq!(super::sidebar_switch::state_of(&app, "agent_routine_prompt"), json!("Review pending requests"));
    assert_eq!(super::sidebar_switch::state_of(&app, "agent_routine_target"), json!("task"));
    assert!(all(&asked, "roster.save_routine").is_empty());
    assert!(all(&asked, "chat.send").is_empty());
    assert_eq!(app.error(), None);
}

#[test]
fn the_first_task_is_an_editable_draft_until_sent() {
    let asked: Rc<RefCell<Vec<(String, Json)>>> = Default::default();
    let mut app = overview(asked.clone());
    app.host.run_command("agents_page.studio_solo");
    app.frames(32);
    app.click("#suggest-review");
    app.frames(16);
    assert!(all(&asked, "chat.send").is_empty());
    assert!(app.find("#suggest-review").is_none());
    app.fill("#agents-overview >> role:textbox \"What should the team do?\"", "Only check the UI");
    app.frames(8);
    app.click("#dispatch");
    app.frames(32);
    let sent = all(&asked, "chat.send");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["text"], json!("Only check the UI"));
    assert_eq!(sent[0]["session"], json!("maya-main"));
    assert_eq!(app.error(), None);
}

#[test]
fn the_overview_keeps_the_recipient_and_draft_across_view_changes() {
    let asked: Rc<RefCell<Vec<(String, Json)>>> = Default::default();
    let mut app = overview(asked.clone());
    app.click("#choose-recipient");
    app.frames(12);
    app.click("#recipient-theo");
    app.frames(12);
    app.fill("#agents-overview >> role:textbox \"What should the team do?\"", "Check the build");
    app.frames(8);
    app.click("#sidebar-switch-chats");
    app.frames(30);
    assert!(app.find("#agents-overview").is_none());
    app.click("#sidebar-switch-agents");
    app.frames(30);
    assert!(app.find("#choose-recipient >> \"Theo\"").is_some(), "{:?}", app.texts());
    app.click("#dispatch");
    app.frames(32);
    let sent = all(&asked, "chat.send");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["session"], json!("theo-main"));
    assert_eq!(sent[0]["text"], json!("Check the build"));
    assert_eq!(app.error(), None);
}

#[test]
fn overview_shows_each_question_once_and_requires_confirmation_inline() {
    let asked: Rc<RefCell<Vec<(String, Json)>>> = Default::default();
    let mut app = overview(asked.clone());
    assert!(app.find("#agents-overview >> \"Reply to the refund request\"").is_some());
    assert!(app.find("#work-thread-s-refund").is_none());
    assert!(app.find("#work-thread-s-invoices").is_none());
    assert!(app.find("role:button \"Approve\"").is_none());
    app.click(".agents-needs-head[1]");
    app.frames(20);
    app.click("role:button \"Approve\"");
    app.frames(20);
    assert!(all(&asked, "roster.answer_request").is_empty());
    assert!(app.find("#agents-overview >> \"Keeps the calendar\"").is_some());
    app.click("role:button \"Confirm approval\"");
    app.frames(20);
    let answered = all(&asked, "roster.answer_request");
    assert_eq!(answered.len(), 1, "{answered:?}");
    assert!(answered[0].to_string().contains("q-scheduler"), "{answered:?}");
    assert_eq!(app.error(), None);
}

#[test]
fn overview_dispatches_once_and_groups_only_this_leads_delegations() {
    let asked: Rc<RefCell<Vec<(String, Json)>>> = Default::default();
    let mut app = overview(asked.clone());
    assert!(app.find("#agents-overview").is_some(), "{}", app.tree());
    assert!(app.find("#agents-stage").is_none());
    assert!(app.find("#work-thread-s-billing").is_some());
    app.fill("#agents-overview >> role:textbox \"What should the team do?\"", "  Check this week's release  ");
    app.frames(5);
    app.click("#dispatch");
    app.frames(32);
    let sent = all(&asked, "chat.send");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["session"], json!("maya-main"));
    assert_eq!(sent[0]["text"], json!("Check this week's release"));
    app.click("#crew-toggle");
    app.frames(16);
    assert!(app.find("#work-thread-s-upload").is_some());
    assert!(app.find("#work-thread-s-billing").is_none());
    app.click("#work-thread-s-refund");
    app.frames(24);
    assert!(app.find("#crew-toggle").is_none());
    assert_eq!(app.error(), None);
}

#[test]
fn office_is_optional_and_switches_back_to_work() {
    let mut app = pages(Default::default());
    app.host.run_command("agents_page.studio");
    app.host.run_command("agents_page.open");
    app.frames(36);
    for (name, view) in [("Office", "#agents-stage"), ("Overview", "#agents-overview")] {
        app.click("#office-more");
        app.frames(16);
        menu_row(&mut app, name);
        app.frames(36);
        assert!(app.find(view).is_some(), "{}", app.tree());
    }
    assert_eq!(app.error(), None);
}

#[test]
fn assigned_child_is_also_visible_under_the_agent_that_delegated_it() {
    let mut app = pages(Default::default());
    app.host.run_command("agents_page.team");
    app.host.run_command("agents_page.linked_work");
    app.host.run_command("agents_page.open");
    app.frames(36);
    app.click("#open-lead");
    app.frames(20);
    app.click("#crew-toggle");
    app.frames(20);
    assert!(app.find("#work-thread-linked").is_some());
    assert!(app.find("#work-thread-helper").is_none());
    app.click("#work-thread-linked");
    app.frames(20);
    assert_eq!(app.error(), None);
}
