//! The sidebar's two views, Chats and Agents: the switch over them, the number beside Agents, the view following what opens, and the keys.

use super::*;
use zgx_script::testing::TestApp;

pub(super) fn state_of(app: &TestApp, name: &str) -> Json {
    let found = app.host.states().into_iter().find(|(n, _)| n == name || n.ends_with(&format!("::{name}")));
    found.map(|(_, value)| value_json(&value)).unwrap_or(Json::Null)
}

/// The full day: ten agents in three groups, the team's three, five projects.
fn full() -> TestApp {
    let mut app = pages(Default::default());
    app.ui.scene.borrow_mut().resize(1280., 720.);
    app.host.run_command("agents_page.full");
    app.frames(30);
    app
}

/// Whether `what` stands whole inside `within` on the screen.
fn in_sight(app: &mut TestApp, what: &str, within: &str) -> bool {
    if app.find(what).is_none() || app.find(within).is_none() {
        return false;
    }
    let b = app.bounds(what);
    let w = app.bounds(within);
    b.height > 0. && w.height > 0. && b.y >= w.y - 0.5 && b.y + b.height <= w.y + w.height + 0.5
}

/// What a node holds, as the tree says it: its texts and its parts' names.
fn under(app: &mut TestApp, what: &str) -> String {
    let Some(node) = app.find(what) else { return String::new() };
    let (lines, hidden) = zgx_script::driver::tree_lines(&app.ui, &app.handle, Some(node), &zgx_script::driver::TreeOptions { budget: 100_000, ..Default::default() });
    zgx_script::driver::tree_lines_text(&lines, hidden)
}

/// Whether a part stands on the screen: there, and not hidden (a hidden part keeps its place in the tree).
fn showing(app: &mut TestApp, what: &str) -> bool {
    let said = under(app, what);
    !said.is_empty() && !said.lines().next().unwrap_or("").contains(" hidden")
}

fn agents_shown(app: &mut TestApp) -> bool {
    showing(app, "#sidebar-alt")
}

fn chats_shown(app: &mut TestApp) -> bool {
    showing(app, "#sidebar")
}

fn go(app: &mut TestApp, command: &str) {
    app.host.run_command(command);
    app.frames(30);
    assert_eq!(app.error(), None);
}

/// The switch updates both the page and the sidebar. Each view retains its place.
#[test]
fn the_switch_opens_the_workspace_and_restores_its_last_page() {
    let mut app = full();
    // Incoming requests must not take over a new chat.
    assert_eq!(state_of(&app, "shell_sidebar_side"), json!("chats"));
    app.click("#sidebar-switch-agents");
    app.frames(30);
    assert!(showing(&mut app, "#agents-overview"));
    assert_eq!(state_of(&app, "shell_route_path"), json!("/office"));
    assert_eq!(state_of(&app, "shell_sidebar_side"), json!("agents"));
    assert!(agents_shown(&mut app) && !chats_shown(&mut app), "{}", app.tree());
    assert!(app.find("#agent-row-maya").is_some() && app.find("#team-agents").is_some());
    assert!(app.find("role:button \"Overview\"").is_some(), "the agents' pages head the view");
    // The section of the person's own agents doesn't fold; its groups do.
    let head = app.find("#sidebar-agents-head").expect("the agents' title");
    assert!(app.find("#sidebar-agents-head >> role:button \"Agents\"").is_none(), "{:?}", head);
    app.click("#sidebar-agents-group-group-eng >> role:button");
    app.frames(20);
    assert!(app.find("#agent-row-theo").is_none() && app.find("#agent-row-iris").is_some(), "{}", app.tree());
    app.click("#sidebar-agents-group-group-eng >> role:button");
    app.frames(20);

    go(&mut app, "agents_page.nav_page_tasks");
    let path = state_of(&app, "shell_route_path");
    app.click("#sidebar-switch-chats");
    app.frames(30);
    assert_eq!(state_of(&app, "shell_sidebar_side"), json!("chats"), "kept");
    assert!(chats_shown(&mut app) && !agents_shown(&mut app), "{}", app.tree());
    assert!(app.find("role:button \"Cobalt\"").is_some(), "the projects");
    assert!(app.find("role:button \"Overview\"").is_none(), "the agents' pages are the other view's");
    assert_eq!(state_of(&app, "shell_route_path"), json!("/"));
    assert!(app.find("role:button \"New chat\"").is_some() && app.find("role:button \"Search\"").is_some());
    go(&mut app, "agents_page.go_chat.d4");
    app.click("#sidebar-switch-agents");
    app.frames(30);
    assert_eq!(state_of(&app, "shell_route_path"), path, "return to Tasks");
    assert!(showing(&mut app, "#agents-board"));
    app.click("#sidebar-switch-chats");
    app.frames(30);
    assert_eq!(state_of(&app, "shell_route_path"), json!("/session/d4"));
    assert_eq!(app.error(), None);
}

/// Requests are visible from either workspace, in words for a screen reader.
#[test]
fn the_agents_segment_says_how_much_needs_the_person() {
    let mut app = full();
    let needing = under(&mut app, "#sidebar-switch-agents");
    // Three of the agents, and two chats of no agent stopped on the person ("Fix the flaky login test", "Ship the release").
    assert!(needing.contains("\"5\""), "{needing}");
    app.click("#sidebar-switch-agents");
    app.frames(30);
    assert_eq!(needs_count(&mut app), Some(5));
    let office = under(&mut app, "role:button \"Overview\"");
    assert!(!office.contains("\"5\""), "no duplicate badge: {office}");
    assert!(app.find("#sidebar-switch >> role:radio \"Agents, 5 need you\"").is_some(), "{}", app.tree());
    let chats = under(&mut app, "#sidebar-switch-chats");
    assert!(!(0..1000).any(|n| chats.contains(&format!("text \"{n}\""))), "no number: {chats}");
    assert!(app.find("#sidebar-switch >> role:radio \"Chats\"").is_some());
}

/// The view follows what opens, from anywhere: an agent's chat shows the agents with its row in sight, a project's chat the chats. Each view keeps where it was scrolled.
#[test]
fn the_view_follows_what_opens_and_each_keeps_its_place() {
    let mut app = full();
    app.click("#sidebar-switch-chats");
    app.frames(20);
    go(&mut app, "agents_page.go.pia");
    assert_eq!(state_of(&app, "shell_sidebar_side"), json!("agents"));
    assert!(agents_shown(&mut app));
    assert!(in_sight(&mut app, "#agent-row-pia", "#sidebar-agents-view"), "pia's row in sight: offset {} at {:?} in {:?}", state_of(&app, "shell_sidebar_agents_offset"), app.bounds("#agent-row-pia"), app.bounds("#sidebar-agents-view"));
    let agents_at = state_of(&app, "shell_sidebar_agents_offset");

    go(&mut app, "agents_page.go_chat.d4");
    assert_eq!(state_of(&app, "shell_sidebar_side"), json!("chats"), "a project's chat shows the chats");
    assert!(chats_shown(&mut app));
    app.scroll("#sidebar", 300.);
    app.frames(20);
    let chats_at = state_of(&app, "shell_sidebar_offset");
    assert_ne!(chats_at, json!(0), "scrolled");

    // Back and forward land where they were, the view with them.
    app.host.run_command("agents_page.back");
    app.frames(30);
    assert_eq!(state_of(&app, "shell_sidebar_side"), json!("agents"));
    assert_eq!(state_of(&app, "shell_sidebar_agents_offset"), agents_at, "the agents where they were");
    app.click("#sidebar-switch-chats");
    app.frames(20);
    assert_eq!(state_of(&app, "shell_sidebar_offset"), chats_at, "the chats where they were");

    // A team's agent's page, and the agents' own pages, show the agents.
    for (command, path) in [("agents_page.nav_page_tasks", "/tasks"), ("agents_page.nav_page_devices", "/devices"), ("agents_page.nav_page_office", "/office")] {
        app.click("#sidebar-switch-chats");
        app.frames(10);
        go(&mut app, command);
        assert_eq!(state_of(&app, "shell_route_path"), json!(path));
        assert_eq!(state_of(&app, "shell_sidebar_side"), json!("agents"), "{path}");
    }
    app.click("#sidebar-switch-chats");
    app.frames(10);
    assert!(app.host.open_route("/team-agent/t-scribe"));
    app.frames(30);
    assert_eq!(state_of(&app, "shell_sidebar_side"), json!("agents"));
    assert!(in_sight(&mut app, "#agent-row-team-t-scribe", "#sidebar-agents-view") || in_sight(&mut app, "#agent-row-team:t-scribe", "#sidebar-agents-view"), "{}", app.tree());
    assert_eq!(app.error(), None);
}

/// The switch is reached with Tab like any control, and the arrows go from one view to the other; the palette names both, with no key of their own.
#[test]
fn the_switch_takes_the_arrows_and_the_palette_names_both_views() {
    let mut app = full();
    app.click("#sidebar-switch-chats");
    app.frames(20);
    let chats = app.find("#sidebar-switch-chats").unwrap();
    assert_eq!(app.ui.input.focused(), Some(chats), "focusable");
    app.keys("ArrowRight");
    app.frames(20);
    assert_eq!(state_of(&app, "shell_sidebar_side"), json!("agents"));
    assert_eq!(app.ui.input.focused(), app.find("#sidebar-switch-agents"), "focus goes with it");
    app.keys("ArrowLeft");
    app.frames(20);
    assert_eq!(state_of(&app, "shell_sidebar_side"), json!("chats"));

    // The palette takes the same route as the switch.
    go(&mut app, "agents_page.go_chat.d4");
    let path = state_of(&app, "shell_route_path");
    assert!(app.host.run_command("shell.palette"));
    app.wait_until(|app| app.find("#palette-search").is_some());
    app.frames(20);
    app.type_text("#palette-search", "Show agents");
    app.frames(20);
    let row = "role:option \"Show agents\"";
    assert!(app.find(row).is_some(), "{}", app.texts().join("|"));
    let said = under(&mut app, row);
    assert!(!said.contains("Ctrl") && !said.contains("⌘"), "no key: {said}");
    app.click(row);
    app.frames(30);
    assert_eq!(state_of(&app, "shell_sidebar_side"), json!("agents"));
    assert_eq!(state_of(&app, "shell_route_path"), json!("/office"));
    assert!(app.host.run_command("shell.palette"));
    app.wait_until(|app| app.find("#palette-search").is_some());
    app.frames(20);
    app.type_text("#palette-search", "Show chats");
    app.frames(20);
    app.click("role:option \"Show chats\"");
    app.frames(30);
    assert_eq!(state_of(&app, "shell_route_path"), path);
    assert_eq!(state_of(&app, "shell_sidebar_side"), json!("chats"));
    assert_eq!(app.error(), None);
}

