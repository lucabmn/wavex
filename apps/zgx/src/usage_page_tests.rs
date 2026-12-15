//! Activity and usage (`ui/screens/usage`): the button at the sidebar's foot
//! opens and leaves the page and is lit while it is open; the plan limits
//! show every window of every account; the range asks the engine for its
//! report; and the page says so when nothing ran or the report failed. The
//! shell runs with `ui/usage_fixture.luau`'s accounts and stub report.

use std::{collections::BTreeSet, path::PathBuf};

use zgx_script::{ScriptHost, Value, testing::TestApp};

fn ui_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui")
}

/// Every host call the scripts name, so a page that asks for something gets
/// an empty answer and not an error.
fn actions() -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut dirs = vec![ui_dir()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("luau") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            for needle in ["call(\"", "invoke(\""] {
                for (at, _) in text.match_indices(needle) {
                    let rest = &text[at + needle.len()..];
                    let Some(end) = rest.find('"') else { continue };
                    let name = &rest[..end];
                    if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') {
                        names.insert(name.to_owned());
                    }
                }
            }
        }
    }
    names
}

fn mount(w: f32, h: f32) -> TestApp {
    let path = ui_dir().join("usage_fixture.luau");
    let mut app = TestApp::new(move |runtime| {
        let host = crate::plugins::lend_design_system(ScriptHost::new(runtime, path.clone()), &path);
        host.shared("zgx.window.size", zgx_script::window_size_value(w, h));
        for name in actions() {
            host.action(name.clone(), |_| {});
            host.async_action(name, |_| async { Ok(Value::Nil) });
        }
        host
    });
    assert_eq!(app.error(), None);
    app.ui.scene.borrow_mut().resize(w, h);
    app.frames(20);
    let _ = app.tree();
    app
}

/// The page open, its report in.
fn opened() -> TestApp {
    let mut app = mount(1400., 2600.);
    assert!(app.host.run_command("usage.open"), "no command usage.open");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert!(app.find("#usage-page").is_some(), "the page isn't showing:\n{}", app.tree());
    app
}

fn state(app: &TestApp, name: &str) -> Value {
    app.host
        .states()
        .into_iter()
        .find(|(key, _)| key == name || key.ends_with(&format!("::{name}")))
        .unwrap_or_else(|| panic!("no state named {name}"))
        .1
}

/// A state's text, if it is text.
fn text(v: &Value) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(&v.to_json()).ok()?.as_str().map(str::to_owned)
}

/// The report's asks so far, as `range:day:device`.
fn asked(app: &TestApp) -> Vec<String> {
    state(app, "usage_fixture_asked").items().iter().filter_map(text).collect()
}

/// The whole window's tree, deep enough for the page's lower rows.
fn deep_tree(app: &TestApp) -> String {
    let options = zgx_script::driver::TreeOptions { budget: 200_000, ..Default::default() };
    let (lines, hidden) = zgx_script::driver::tree_lines(&app.ui, &app.handle, None, &options);
    zgx_script::driver::tree_lines_text(&lines, hidden)
}

/// Whether the foot's button named `label` is lit, as the window's tree says.
fn lit(app: &TestApp, label: &str) -> Option<bool> {
    let named = format!("\"{label}\"");
    deep_tree(app).lines().find(|line| line.contains("checkbox") && line.contains(&named)).map(|line| line.contains(" checked"))
}

/// What the scripts were warned about in the page's own files.
fn warned(app: &TestApp) -> Vec<String> {
    app.host.warnings().into_iter().filter(|w| w.contains("screens/usage") || w.contains("usage_fixture")).collect()
}

#[test]
fn the_foot_button_opens_the_page_and_leaves_it() {
    let mut app = mount(1400., 900.);
    assert!(app.find("#sidebar-usage").is_some(), "no usage button at the sidebar's foot:\n{}", app.tree());
    assert!(app.find("#sidebar-settings").is_some(), "the settings button left the foot:\n{}", app.tree());
    assert_eq!(lit(&app, "Activity & usage"), Some(false));
    app.click("#sidebar-usage");
    app.frames(30);
    assert!(app.find("#usage-page").is_some(), "the button didn't open the page:\n{}", app.tree());
    assert_eq!(text(&state(&app, "shell_route_path")).as_deref(), Some("/usage"));
    assert_eq!(lit(&app, "Activity & usage"), Some(true), "the button isn't lit while its page is open");
    assert_eq!(lit(&app, "Settings"), Some(false));
    // The page is no chat: no composer stands on it.
    app.click("#sidebar-usage");
    app.frames(30);
    assert!(app.find("#usage-page").is_none(), "pressed again, the button didn't leave the page:\n{}", app.tree());
    assert_ne!(text(&state(&app, "shell_route_path")).as_deref(), Some("/usage"));
    assert_eq!(lit(&app, "Activity & usage"), Some(false));
    assert_eq!(app.error(), None);
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn the_command_opens_the_page() {
    let mut app = mount(1400., 900.);
    assert!(app.host.run_command("shell.usage"), "no command shell.usage");
    app.frames(30);
    assert!(app.find("#usage-page").is_some(), "{}", app.tree());
    assert_eq!(text(&state(&app, "shell_route_path")).as_deref(), Some("/usage"));
}

#[test]
fn the_plan_limits_show_every_window_of_every_account() {
    let app = opened();
    let tree = deep_tree(&app);
    for words in [
        "Plan limits",
        "Claude Code",
        "Session (5h)",
        "Week (Opus)",
        "83%",
        "Near its limit",
        "97%",
        "Almost at its limit",
        "Codex",
        "5 hours",
        "100%",
        "At its limit",
        "2 resets in the bank",
        "Use a reset",
        "OpenCode",
        "Anthropic",
        "Credit used",
        "34%",
        "OpenAI",
        // The tree shortens long words: the error's start is enough.
        "The provider didn't answer (401). Sign in again",
        "In use",
        "Max",
    ] {
        assert!(
            tree.contains(&format!("\"{words}\"")) || (words.starts_with("The provider") && tree.contains(&format!("\"{words}"))),
            "missing {words:?} in the plan limits; near it:\n{}",
            tree.lines().filter(|l| l.contains("provider") || l.contains("Try again")).collect::<Vec<_>>().join("\n")
        );
    }
    // A provider without accounts isn't listed.
    assert!(!tree.contains("usage-provider-cursor"), "Cursor has no accounts and still shows:\n{tree}");
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn the_range_asks_for_its_report() {
    let mut app = opened();
    let first = asked(&app);
    assert!(first.last().is_some_and(|a| a.starts_with("week:")), "the page didn't ask for the week first: {first:?}");
    app.click("#usage-range-month");
    app.frames(20);
    let now = asked(&app);
    assert!(now.last().is_some_and(|a| a.starts_with("month:")), "30 days didn't ask for the month: {now:?}");
    app.click("#usage-range-day");
    app.frames(20);
    let now = asked(&app);
    assert!(now.last().is_some_and(|a| a.starts_with("day:")), "today didn't ask for the day: {now:?}");
    // The day before on the map asks for that day.
    app.click("#usage-day-back");
    app.frames(20);
    let now = asked(&app);
    let last = now.last().cloned().unwrap_or_default();
    let mut parts = last.split(':');
    assert_eq!(parts.next(), Some("day"), "{now:?}");
    assert!(parts.next().is_some_and(|d| d.len() == 10), "the day before wasn't asked for by its date: {now:?}");
    assert_eq!(app.error(), None);
}

#[test]
fn nothing_ran_and_a_failed_report_say_so() {
    let mut app = opened();
    assert!(app.find("#usage-numbers").is_some(), "{}", app.tree());
    app.host.run_command("usage.empty");
    app.frames(30);
    assert!(app.find("#usage-empty").is_some(), "no empty state:\n{}", deep_tree(&app));
    assert!(deep_tree(&app).contains("\"Nothing ran yet\""));
    // The plan limits stay: they're the providers', not the report's.
    assert!(app.find("#usage-limits").is_some());
    app.host.run_command("usage.failed");
    app.frames(30);
    assert!(app.find("#usage-failed").is_some(), "no failure:\n{}", deep_tree(&app));
    assert!(deep_tree(&app).contains("The engine closed the connection."));
    let before = asked(&app).len();
    app.host.run_command("usage.full");
    app.frames(5);
    let after = asked(&app).len();
    assert!(after > before);
    app.frames(30);
    assert!(app.find("#usage-numbers").is_some(), "{}", app.tree());
    app.host.run_command("usage.unavailable");
    app.frames(30);
    assert!(app.find("#usage-unavailable").is_some(), "{}", deep_tree(&app));
    assert_eq!(app.error(), None);
}

#[test]
fn the_activity_map_reads_a_square_by_keys() {
    let mut app = opened();
    assert!(app.find("#usage-map-grid").is_some(), "{}", app.tree());
    let lanes = deep_tree(&app).matches("#usage-lane-").count();
    assert!(lanes >= 4, "the map has {lanes} rows");
    app.click("#usage-map-grid");
    app.keys("ArrowRight");
    app.frames(5);
    let readout = deep_tree(&app);
    let line = readout.lines().find(|l| l.contains("usage-map-readout")).unwrap_or_default().to_owned();
    assert!(line.contains("Ada"), "the readout doesn't name the square's row: {line}");
    let revision = |app: &TestApp| ["usage_grid_revision", "usage_rhythm_revision", "usage_figures_revision"]
        .map(|name| format!("{:?}", state(app, name)));
    let before = revision(&app);
    let now = format!("{:?}", state(&app, "usage_grid_now"));
    assert!(app.host.run_command("usage.tick"));
    app.frames(20);
    assert_ne!(now, format!("{:?}", state(&app, "usage_grid_now")));
    assert_eq!(before, revision(&app));
    assert!(deep_tree(&app).lines().any(|l| l.contains("usage-map-readout") && l.contains("Ada")));
    app.keys("Escape");
    app.frames(5);
    let line = deep_tree(&app).lines().find(|l| l.contains("usage-map-readout")).unwrap_or_default().to_owned();
    assert!(line.contains("arrow keys"), "Escape didn't let the square go: {line}");
}

#[test]
fn partial_history_keeps_the_report_visible_and_marks_it_as_incomplete() {
    let mut app = opened();
    assert!(app.host.run_command("usage.importing"));
    app.frames(20);
    assert!(deep_tree(&app).contains("Totals are partial"));
    assert_eq!(text(&state(&app, "usage_status")).as_deref(), Some("ready"));
    assert!(app.host.run_command("usage.full"));
    app.frames(20);
    assert!(!deep_tree(&app).contains("Totals are partial"));
    assert_eq!(app.error(), None);
}
