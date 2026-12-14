//! Needs you beside the office, and what each desk says its agent is on.

use super::*;
use zgx_script::testing::TestApp;

fn studio(asked: Rc<RefCell<Vec<(String, Json)>>>, command: &str) -> TestApp {
    let mut app = pages(asked);
    assert!(app.host.run_command(command), "no command {command}");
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
    let mut app = studio(Default::default(), "agents_page.studio");
    // Maya's request, Iris's question and Ruben's failed task; Noor's finished report waits in the tab, not here.
    assert_eq!(needs_count(&mut app), Some(3));
    assert_eq!(count_in(&mut app, "#agents-needs"), Some(3), "{}", app.tree());
    for words in ["Maya asks for a new agent: Scheduler", "Reply to the refund request", "Sync the October invoices"] {
        assert!(app.find(&format!("#agents-needs >> \"{words}\"")).is_some(), "missing {words}: {:?}", app.texts());
    }
    assert!(app.find("#agents-needs >> \"Weekly signups report\"").is_none(), "{}", app.tree());
    // A request is only reviewed from here.
    assert!(app.find("#agents-needs >> role:button \"Review\"").is_some(), "{}", app.tree());
    for answer in ["Approve", "Decline", "Confirm approval"] {
        assert!(app.find(&format!("#agents-needs >> role:button \"{answer}\"")).is_none(), "{answer}:\n{}", app.tree());
    }
    app.click("role:tab \"Needs you\"");
    app.frames(30);
    assert!(app.find("#agents-inbox >> \"Weekly signups report\"").is_some(), "{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn needs_you_over_a_small_office_closes_when_the_office_goes_or_the_window_changes() {
    let mut app = studio(Default::default(), "agents_page.studio");
    resize(&mut app, 960., 680.);
    assert!(app.find("#agents-needs-list").is_none(), "{}", app.tree());
    assert_eq!(count_in(&mut app, "#agents-needs-folded"), Some(3), "{}", app.tree());

    // Opened over the office, it goes with the office.
    app.click("role:button \"Show Needs you\"");
    app.frames(30);
    assert!(app.find("#agents-needs-list").is_some(), "{}", app.tree());
    app.click("role:tab \"Board\"");
    app.frames(20);
    app.click("role:tab \"Office\"");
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
    // Maya works in the chat she named, and has nothing else; Noor works in her main chat, past the reports she finished.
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
