//! The office stage: where everyone sits, how its camera moves, what flies
//! over it, and the design system's bricks it is built from. The arithmetic
//! is checked in Luau, where it runs (`ui/stage_fixture.luau`); a test here
//! reads what each group of checks got wrong.

use std::{collections::BTreeSet, path::PathBuf};

use zgx::{
    input::{InputEvent, Key},
    scene::Rect,
};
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

fn mount(entry: &str, w: f32, h: f32) -> TestApp {
    let path = ui_dir().join(entry);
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

/// The shell with the office open: a chief, two groups and an agent in none.
fn office() -> TestApp {
    let mut app = mount("stage_fixture.luau", 1400., 1000.);
    app.host.run_command("stage.office");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert!(app.find("#agents-stage").is_some(), "the office isn't showing:\n{}", app.tree());
    app
}

fn state(app: &TestApp, name: &str) -> (String, Value) {
    app.host
        .states()
        .into_iter()
        .find(|(key, _)| key == name || key.ends_with(&format!("::{name}")))
        .unwrap_or_else(|| panic!("no state named {name}"))
}

/// What a group of the fixture's checks got wrong, having run at all.
fn failed(group: &str) -> Vec<String> {
    let app = mount("stage_fixture.luau", 1400., 1000.);
    let (_, checks) = state(&app, "stage_checks");
    let checks = checks.field(group).unwrap_or_else(|| panic!("no checks named {group}")).clone();
    let ran = checks.field("ran").and_then(Value::as_f64).unwrap_or(0.);
    assert!(ran >= 5., "only {ran} checks of {group} ran");
    checks.field("failed").map(|list| list.items().iter().map(Value::to_json).collect()).unwrap_or_default()
}

/// What the scripts were warned about in the stage's own files.
fn warned(app: &TestApp) -> Vec<String> {
    const OWN: [&str; 9] = [
        "stage.luau",
        "office.luau",
        "office_plan.luau",
        "agent_seat.luau",
        "agent_card.luau",
        "agent_state.luau",
        "task_board.luau",
        "inbox_card.luau",
        "status.luau",
    ];
    app.host.warnings().into_iter().filter(|w| w.contains("design lint") || OWN.iter().any(|file| w.contains(file))).collect()
}

/// Where a node shows in the window, through the camera.
fn shown(app: &mut TestApp, target: &str) -> Rect {
    let node = app.target(target).unwrap_or_else(|e| panic!("{e}"));
    app.ui.scene.borrow().transformed_bounds(node)
}

/// Turn the wheel over the middle of where a node shows.
fn wheel(app: &mut TestApp, target: &str, dy: f32) {
    let at = shown(app, target);
    app.ui.dispatch(InputEvent::Scroll { x: at.x + at.width / 2., y: at.y + at.height / 2., delta_x: 0., delta_y: dy });
    app.frame();
}

fn seat(name: &str) -> String {
    format!("#agents-stage >> role:button \"{name}, Idle\"")
}

fn zoom(app: &mut TestApp) -> u32 {
    let text = app.text("office-zoom");
    text.trim_end_matches('%').parse().unwrap_or_else(|_| panic!("the zoom reads {text:?}"))
}

fn inside(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x - 0.5
        && inner.y >= outer.y - 0.5
        && inner.x + inner.width <= outer.x + outer.width + 0.5
        && inner.y + inner.height <= outer.y + outer.height + 0.5
}

#[test]
fn everyone_has_a_desk_of_their_own_and_no_one_moves_without_cause() {
    assert_eq!(failed("arrange"), Vec::<String>::new());
}

#[test]
fn the_camera_keeps_what_is_under_the_pointer_and_never_loses_the_floor() {
    assert_eq!(failed("camera"), Vec::<String>::new());
}

#[test]
fn only_what_changed_between_two_looks_is_news() {
    assert_eq!(failed("news"), Vec::<String>::new());
}

#[test]
fn how_an_agent_is_doing_is_said_as_one_status() {
    assert_eq!(failed("status"), Vec::<String>::new());
}

#[test]
fn the_office_is_one_floor_with_a_part_per_group_and_the_chief_at_its_head() {
    let mut app = office();
    let texts = app.texts();
    for words in ["Chief", "Lab", "Front desk", "No group", "Boss", "Ivy", "Kai", "Remy", "Sol", "Chief of staff", "Show all"] {
        assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
    }
    // One floor holds them all, each wholly in view as the office opens.
    let stage = shown(&mut app, "#agents-stage");
    let mut seats = Vec::new();
    for name in ["Boss", "Ivy", "Kai", "Remy", "Sol"] {
        let at = shown(&mut app, &seat(name));
        assert!(inside(stage, at), "{name} sits at {at:?}, outside the office {stage:?}");
        seats.push((name, at));
    }
    for (i, (a, at)) in seats.iter().enumerate() {
        for (b, other) in &seats[i + 1..] {
            let apart = at.x + at.width <= other.x || other.x + other.width <= at.x || at.y + at.height <= other.y || other.y + other.height <= at.y;
            assert!(apart, "{a} at {at:?} and {b} at {other:?} share a place");
        }
    }
    // The chief heads the floor: no one sits further up it.
    let chief = seats[0].1;
    for (name, at) in &seats[1..] {
        assert!(chief.y < at.y, "{name} at {at:?} sits ahead of the chief at {chief:?}");
    }
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_seat_opens_its_agent() {
    let mut app = office();
    app.click(&seat("Ivy"));
    app.frames(30);
    assert_eq!(app.error(), None);
    let texts = app.texts();
    for words in ["Ivy", "Open chat", "New task", "Instructions"] {
        assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
    }
    assert!(app.find("#agents-stage").is_none(), "the office is still showing");
}

#[test]
fn the_wheel_zooms_where_it_points_and_show_all_brings_the_floor_back() {
    let mut app = office();
    let fitted = zoom(&mut app);
    let before = shown(&mut app, &seat("Ivy"));
    assert!(app.find("role:button \"Show all\"").is_some());

    // The wheel turns over Ivy's seat: the floor grows around that point.
    wheel(&mut app, &seat("Ivy"), -120.);
    app.frames(20);
    assert_eq!(app.error(), None);
    let closer = zoom(&mut app);
    assert!(closer > fitted, "the wheel zoomed from {fitted}% to {closer}%");
    let after = shown(&mut app, &seat("Ivy"));
    assert!(after.width > before.width, "the seat grew: {before:?} to {after:?}");
    let (was, is) = ((before.x + before.width / 2., before.y + before.height / 2.), (after.x + after.width / 2., after.y + after.height / 2.));
    assert!((was.0 - is.0).abs() < 1.5 && (was.1 - is.1).abs() < 1.5, "what the pointer was on moved from {was:?} to {is:?}");

    // However far it turns, the zoom ends at its most and its least.
    for _ in 0..40 {
        wheel(&mut app, "#agents-stage", -400.);
    }
    app.frames(20);
    let most = zoom(&mut app);
    assert!((100..=200).contains(&most), "zoomed in as far as it goes: {most}%");
    for _ in 0..80 {
        wheel(&mut app, "#agents-stage", 400.);
    }
    app.frames(20);
    let least = zoom(&mut app);
    assert!(least <= 50 && least >= 5, "zoomed out as far as it goes: {least}%");

    app.click("role:button \"Show all\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert_eq!(zoom(&mut app), fitted, "everything is shown as it was");
    let back = shown(&mut app, &seat("Ivy"));
    assert!((back.x - before.x).abs() < 1. && (back.y - before.y).abs() < 1., "Ivy is back at {before:?}: {back:?}");
}

#[test]
fn the_keyboard_zooms_and_moves_the_floor() {
    let mut app = office();
    let fitted = zoom(&mut app);
    // A press on the floor's own controls leaves focus on the office.
    app.click("#office-zoom");
    app.frames(5);

    app.key(Key::Character("+".into()));
    app.frames(40);
    let closer = zoom(&mut app);
    assert!(closer > fitted, "plus zoomed from {fitted}% to {closer}%");
    app.keys("-");
    app.frames(40);
    app.keys("-");
    app.frames(40);
    let further = zoom(&mut app);
    assert!(further < closer, "minus zoomed from {closer}% to {further}%");

    let before = shown(&mut app, &seat("Ivy"));
    app.keys("ArrowRight");
    app.frames(40);
    let right = shown(&mut app, &seat("Ivy"));
    assert!(right.x < before.x - 40. && (right.y - before.y).abs() < 1., "the view moved right, the floor left: {before:?} to {right:?}");
    app.keys("ArrowDown");
    app.frames(40);
    let down = shown(&mut app, &seat("Ivy"));
    assert!(down.y < right.y - 40. && (down.x - right.x).abs() < 1., "the view moved down, the floor up: {right:?} to {down:?}");

    app.keys("0");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert_eq!(zoom(&mut app), fitted, "zero shows everything again");

    // The camera is the window's while it runs: the office comes back as it was left.
    app.keys("=");
    app.frames(40);
    let left = zoom(&mut app);
    let at = shown(&mut app, &seat("Ivy"));
    app.click("role:tab \"Board\"");
    app.frames(20);
    assert!(app.find("#agents-stage").is_none());
    app.click("role:tab \"Office\"");
    app.frames(30);
    assert_eq!(app.error(), None);
    assert_eq!(zoom(&mut app), left, "the zoom was kept");
    let again = shown(&mut app, &seat("Ivy"));
    assert!((again.x - at.x).abs() < 1. && (again.y - at.y).abs() < 1., "and so was the place: {at:?}, {again:?}");
}

#[test]
fn a_task_handed_over_sends_exactly_one_mark_across_the_floor() {
    let mut app = office();
    // What was there as the office opened is not news, the old task included.
    assert!(app.find(".office-mark").is_none() && app.find(".office-ring").is_none(), "{}", app.tree());

    app.host.run_command("stage.handed");
    app.frames(3);
    assert_eq!(app.error(), None);
    assert!(app.target(".office-mark").is_ok(), "one mark flies: {:?}", app.target(".office-mark"));
    assert!(app.find(".office-ring").is_none());
    // It leaves the chief's desk for Kai's and is gone within a second and a half.
    let boss = shown(&mut app, &seat("Boss"));
    let kai = shown(&mut app, &seat("Kai"));
    let early = shown(&mut app, ".office-mark");
    let far = |a: Rect, b: Rect| ((a.x + a.width / 2. - b.x - b.width / 2.).powi(2) + (a.y + a.height / 2. - b.y - b.height / 2.).powi(2)).sqrt();
    assert!(far(early, boss) < far(early, kai), "it starts by the chief: {early:?}");
    app.frames(9);
    let seen = app.opacity(".office-mark");
    assert!(seen > 0.9, "on its way the mark shows: {seen}");
    app.frames(15);
    let late = shown(&mut app, ".office-mark");
    assert!(far(late, kai) < far(early, kai), "and heads for Kai: {early:?} to {late:?}");
    app.frames(90);
    assert!(app.find(".office-mark").is_none(), "the mark is gone");
    // The seat it flew over still opens its agent: a mark takes no press.
    assert!(app.find(&seat("Kai")).is_some());

    // One the person hands over flies too; a week-old one that shows late doesn't.
    app.host.run_command("stage.asked");
    app.frames(3);
    assert!(app.target(".office-mark").is_ok(), "{:?}", app.target(".office-mark"));
    app.frames(120);
    app.host.run_command("stage.late");
    app.frames(3);
    assert!(app.find(".office-mark").is_none() && app.find(".office-ring").is_none(), "old work is not news");

    // An agent that stops on the person rings once at its seat, and says so there.
    app.host.run_command("stage.stopped");
    app.frames(3);
    assert_eq!(app.error(), None);
    assert!(app.target(".office-ring").is_ok(), "{:?}", app.target(".office-ring"));
    let seen = app.opacity(".office-ring");
    assert!(seen > 0.2 && seen <= 0.7, "the ring shows, and faintly: {seen}");
    assert!(app.find(".office-mark").is_none());
    assert!(app.find("#agents-stage >> role:button \"Ivy, Needs you\"").is_some(), "{}", app.tree());
    app.frames(120);
    assert!(app.find(".office-ring").is_none(), "the ring is gone");
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn with_motion_reduced_nothing_flies_and_the_seat_still_says_it() {
    let mut app = office();
    let (motion, _) = state(&app, "motion_reduce");
    app.host.set_state(&motion, Value::Bool(true)).unwrap();
    app.frames(5);

    app.host.run_command("stage.handed");
    for _ in 0..30 {
        app.frame();
        assert!(app.find(".office-mark").is_none(), "a mark flew with motion reduced");
    }
    app.host.run_command("stage.stopped");
    for _ in 0..30 {
        app.frame();
        assert!(app.find(".office-ring").is_none(), "a seat rang with motion reduced");
    }
    assert_eq!(app.error(), None);
    assert!(app.find("#agents-stage >> role:button \"Ivy, Needs you\"").is_some(), "{}", app.tree());

    // The camera still goes where it is sent, at once.
    let fitted = zoom(&mut app);
    app.click("#office-zoom");
    app.keys("=");
    app.frames(2);
    assert!(zoom(&mut app) > fitted);
}

#[test]
fn sixty_agents_are_seated_on_one_floor() {
    let mut app = mount("stage_fixture.luau", 1400., 1000.);
    app.host.run_command("stage.crowd");
    app.frames(60);
    assert_eq!(app.error(), None);
    let texts = app.texts();
    for n in 1..=59 {
        let name = format!("Agent {n}");
        assert!(texts.iter().any(|t| *t == name), "{name} has no seat");
    }
    for words in ["Boss", "Lab", "Front desk", "Annex", "No group"] {
        assert!(texts.iter().any(|t| t == words), "missing {words}");
    }
    // All of it shows at once, smaller than life.
    let stage = shown(&mut app, "#agents-stage");
    for name in ["Boss", "Agent 1", "Agent 30", "Agent 59"] {
        let at = shown(&mut app, &seat(name));
        assert!(inside(stage, at), "{name} sits at {at:?}, outside the office {stage:?}");
    }
    assert!(zoom(&mut app) < 100);
    // It still zooms and moves.
    wheel(&mut app, &seat("Agent 30"), -200.);
    app.frames(20);
    app.click("#office-zoom");
    app.keys("ArrowLeft");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn the_gallery_builds_the_agents_bricks_in_both_themes() {
    // Tall enough that every page of the gallery is in reach.
    let mut app = mount("gallery.luau", 1400., 2800.);
    let (dark, _) = state(&app, "dark");
    for is_dark in [true, false] {
        app.host.set_state(&dark, Value::Bool(is_dark)).unwrap();
        app.frames(10);
        for page in ["Statuses", "Seat", "Agent card", "Task board", "Inbox card", "Office"] {
            app.click(&format!("role:button \"{page}\"[1]"));
            app.frames(30);
            assert_eq!(app.error(), None, "the gallery's {page} page failed (dark: {is_dark})");
        }
        // The office in each of its states, and what flies over it.
        for filled in ["Empty", "One", "Many", "Team"] {
            app.click(&format!("role:radiogroup \"State\" >> role:radio \"{filled}\""));
            app.frames(30);
            assert_eq!(app.error(), None, "the office with {filled} failed (dark: {is_dark})");
        }
        app.click("role:button \"The chief hands over\"");
        app.frames(3);
        assert!(app.target(".office-mark").is_ok(), "{:?}", app.target(".office-mark"));
        app.click("role:button \"Finished\"");
        app.frames(3);
        assert!(app.target(".office-ring").is_ok(), "{:?}", app.target(".office-ring"));
        app.frames(120);
        assert_eq!(app.error(), None);
    }
    let texts = app.texts();
    assert!(texts.iter().any(|t| t == "Research") && texts.iter().any(|t| t == "No group"), "{texts:?}");
    assert_eq!(warned(&app), Vec::<String>::new());
}

/// The agents page of `agents_page_fixture.luau` in a `w`×`h` window, with
/// its team and whatever `more` of its commands add, open on the office.
fn team_page(w: f32, h: f32, more: &[&str]) -> TestApp {
    let mut app = mount("agents_page_fixture.luau", w, h);
    app.host.run_command("agents_page.team");
    for command in more {
        assert!(app.host.run_command(command), "no command {command}");
    }
    app.host.run_command("agents_page.open");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert!(app.find("#agents-stage").is_some(), "the office isn't showing:\n{}", app.tree());
    app
}

fn no_two_overlap(app: &mut TestApp, names: &[&str], what: impl Fn(&str) -> String) {
    let mut seats = Vec::new();
    let stage = shown(app, "#agents-stage");
    for name in names {
        let at = shown(app, &what(name));
        assert!(inside(stage, at), "{name} sits at {at:?}, outside the office {stage:?}");
        seats.push((*name, at));
    }
    for (i, (a, at)) in seats.iter().enumerate() {
        for (b, other) in &seats[i + 1..] {
            let apart = at.x + at.width <= other.x + 0.5 || other.x + other.width <= at.x + 0.5 || at.y + at.height <= other.y + 0.5 || other.y + other.height <= at.y + 0.5;
            assert!(apart, "{a} at {at:?} and {b} at {other:?} share a place");
        }
    }
}

#[test]
fn each_desk_says_who_sits_there_what_it_is_for_and_what_it_is_on_now() {
    let mut app = office();
    // At rest each says what it is for, and the one with work waiting says which.
    for words in ["Research", "Experiments", "Mail", "Odd jobs", "Chief of staff"] {
        assert!(app.find(&format!("#agents-stage >> \"{words}\"")).is_some(), "no {words} on a desk: {:?}", app.texts());
    }
    assert!(app.find("#agents-stage >> \"Sort last week's mail\"").is_some(), "Remy's open task: {:?}", app.texts());
    assert!(app.find("#agents-stage >> \"Nothing right now\"[1]").is_some(), "{:?}", app.texts());
    // A task handed over is what its agent is on from then on.
    app.host.run_command("stage.handed");
    app.frames(20);
    assert_eq!(app.error(), None);
    assert!(app.find("#agents-stage >> \"Run the trial again\"").is_some(), "Kai's new task: {:?}", app.texts());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn the_office_reads_at_a_laptops_size_and_shows_what_needs_the_person_beside_it() {
    let mut app = team_page(1320., 870., &["agents_page.requests"]);
    // Three agents are drawn near life size, each wholly in view and none over another.
    let zoom = zoom(&mut app);
    assert!(zoom >= 80, "the office opens at {zoom}%");
    no_two_overlap(&mut app, &["Ada, Idle", "Scout, Needs you", "Otto, Something went wrong"], |s| format!("#agents-stage >> role:button \"{s}\""));

    // Beside it, not over it: what waits for the person, each in its own words.
    let office = shown(&mut app, "#agents-stage");
    let needs = shown(&mut app, "#agents-needs");
    assert!(office.x + office.width <= needs.x + 0.5, "the office {office:?} runs under the column {needs:?}");
    assert!(needs.x + needs.width <= 1320.5 && needs.y + needs.height <= 870.5, "{needs:?}");
    for words in ["Read the Q3 report", "Cut the release", "Ada asks for a new agent: Inbox", "Scout asks to change itself"] {
        assert!(app.find(&format!("#agents-needs >> \"{words}\"")).is_some(), "missing {words}: {:?}", app.texts());
    }
    // Nothing is approved from here: a request is reviewed where it can be answered with care.
    for answer in ["Approve", "Decline", "Confirm approval"] {
        assert!(app.find(&format!("role:button \"{answer}\"")).is_none(), "{answer} on the office:\n{}", app.tree());
    }
    app.click("#agents-needs >> role:button \"Review\"[1]");
    app.frames(30);
    assert_eq!(app.error(), None);
    assert!(app.find("#agents-inbox").is_some() && app.find("#agents-stage").is_none(), "Review opens Needs you:\n{}", app.tree());
    assert!(app.find("#agents-inbox >> role:button \"Approve\"[1]").is_some(), "{}", app.tree());

    // The column folds away and stays folded, and the office takes its room.
    app.click("role:tab \"Office\"");
    app.frames(30);
    app.click("role:button \"Hide Needs you\"");
    app.frames(30);
    assert!(app.find("#agents-needs-list").is_none(), "{}", app.tree());
    let wider = shown(&mut app, "#agents-stage");
    assert!(wider.width > office.width + 150., "the office grew from {office:?} to {wider:?}");
    app.click("role:tab \"Board\"");
    app.frames(20);
    app.click("role:tab \"Office\"");
    app.frames(30);
    assert!(app.find("#agents-needs-list").is_none(), "it stayed folded");
    app.click("role:button \"Show Needs you\"");
    app.frames(30);
    assert!(app.find("#agents-needs >> \"Read the Q3 report\"").is_some());

    // A chat that waits opens from there.
    app.click("#agents-needs >> role:button \"Open chat\"[1]");
    app.frames(30);
    assert_eq!(app.error(), None);
    assert!(app.find("#agents-page").is_none(), "the chat opened:\n{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn the_office_bar_hands_the_chief_a_task_and_says_how_everyone_is_doing() {
    let mut app = team_page(1440., 900., &[]);
    assert!(app.find("#agents-office-bar").is_some(), "{}", app.tree());
    for words in ["1 needs you", "1 went wrong", "1 idle"] {
        assert!(app.find(&format!("#agents-office-bar >> \"{words}\"")).is_some(), "missing {words}: {:?}", app.texts());
    }
    app.click("#agents-office-bar >> role:button \"New task for Ada\"");
    app.frames(20);
    assert_eq!(app.error(), None);
    assert!(app.find("role:dialog \"New task for Ada\"").is_some() || app.texts().iter().any(|t| t == "Create task"), "{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_small_window_folds_the_column_and_still_seats_everyone() {
    let mut app = team_page(960., 680., &["agents_page.requests"]);
    assert!(app.find("#agents-needs-list").is_none(), "the column takes a small window's room:\n{}", app.tree());
    assert!(app.find("role:button \"Show Needs you\"").is_some(), "{}", app.tree());
    no_two_overlap(&mut app, &["Ada, Idle", "Scout, Needs you", "Otto, Something went wrong"], |s| format!("#agents-stage >> role:button \"{s}\""));
    assert_eq!(app.error(), None);
}

#[test]
fn the_studio_office_seats_six_agents_at_work() {
    let mut app = mount("agents_page_fixture.luau", 1440., 900.);
    assert!(app.host.run_command("agents_page.studio"), "no studio command");
    app.host.run_command("agents_page.open");
    app.frames(40);
    assert_eq!(app.error(), None);
    let seats = [
        "Maya, Idle",
        "Theo, Working",
        "Iris, Needs you",
        "Felix, Working",
        "Noor, Finished",
        "Ruben, Something went wrong",
    ];
    no_two_overlap(&mut app, &seats, |s| format!("#agents-stage >> role:button \"{s}\""));
    for words in ["Engineering", "Support", "Growth", "Fix the flaky upload test", "Reply to the refund request"] {
        assert!(app.find(&format!("#agents-stage >> \"{words}\"")).is_some(), "missing {words}: {:?}", app.texts());
    }
    assert!(app.find("#agents-needs >> \"Reply to the refund request\"").is_some(), "{:?}", app.texts());
    // The team the other commands use is still there.
    app.host.run_command("agents_page.team");
    app.frames(30);
    assert!(app.find("#agents-stage >> role:button \"Scout, Needs you\"").is_some(), "{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}

/// The floor plan of a few small teams, measured where it is made
/// (`ds/office_plan`): what each measure found wrong, by its name.
const PROBE: &str = r#"
local Plan = require("@ds/office_plan")
local function team(groups, people)
	local gs, ps = {}, {}
	for _, g in groups do
		table.insert(gs, { id = g })
	end
	for _, p in people do
		table.insert(ps, { id = p[1], group = p[2], chief = p[3] })
	end
	return gs, ps
end
local TEAMS = {
	studio = { team({ "eng", "support", "growth" }, { { "maya", nil, true }, { "theo", "eng" }, { "felix", "eng" }, { "iris", "support" }, { "ruben", "support" }, { "noor", "growth" } }) },
	shell = { team({ "lab", "desk" }, { { "boss", "lab", true }, { "ivy", "lab" }, { "kai", "lab" }, { "remy", "desk" }, { "sol" } }) },
	pair = { team({ "core" }, { { "ada", nil, true }, { "scout", "core" }, { "otto" } }) },
	four = { team({ "a", "b" }, { { "c", nil, true }, { "a1", "a" }, { "a2", "a" }, { "b1", "b" }, { "b2", "b" }, { "x" } }) },
}
local NAMES = { "studio", "shell", "pair", "four" }
local out = { middle = {}, sight = {}, island = {}, apart = {} }
-- Teams at the edge of what an island holds: wherever their cards float, no two cards or names meet.
local function many(groups, sizes, chief)
	local people = {}
	if chief then
		table.insert(people, { "boss", nil, true })
	end
	for _, s in sizes do
		for n = 1, s[2] do
			table.insert(people, { `{s[1] or "none"}{n}`, s[1] })
		end
	end
	return { team(groups, people) }
end
local EDGES = {
	six_and_two = many({ "eng", "support", "growth" }, { { "eng", 6 }, { nil, 2 } }, true),
	six_and_two_alone = many({ "eng", "support", "growth" }, { { "eng", 6 }, { nil, 2 } }, false),
	all_full = many({ "eng", "support", "growth" }, { { "eng", 6 }, { "support", 6 }, { "growth", 6 }, { nil, 6 } }, true),
	two_full = many({ "eng" }, { { "eng", 6 }, { nil, 6 } }, true),
	no_groups = many({}, { { nil, 12 } }, true),
	no_groups_few = many({}, { { nil, 5 } }, true),
}
for name, t in EDGES do
	local plan = Plan.arrange(t[1], t[2])
	local floats = {}
	for _, seat in plan.seats do
		local card = if (plan :: any).cards then (plan :: any).cards[seat.id] else Plan.card_at(seat.x, seat.y)
		table.insert(floats, { what = `{seat.id}'s card`, r = card })
	end
	for _, a in plan.areas do
		local tag = if (plan :: any).tags then (plan :: any).tags[a.key] else Plan.tag_at(a)
		table.insert(floats, { what = `{a.key}'s tag`, r = tag })
	end
	for k, f in floats do
		for n = k + 1, #floats do
			local g = floats[n].r
			if math.min(f.r.x + f.r.w, g.x + g.w) - math.max(f.r.x, g.x) > 0.5 and math.min(f.r.y + f.r.h, g.y + g.h) - math.max(f.r.y, g.y) > 0.5 then
				table.insert(out.apart, `{name}: {f.what} and {floats[n].what} meet`)
			end
		end
	end
end
local function meet(a, b)
	return math.min(a.x + a.w, b.x + b.w) - math.max(a.x, b.x) > 0.5 and math.min(a.y + a.h, b.y + b.h) - math.max(a.y, b.y) > 0.5
end
local function holds(outer, inner)
	return inner.x >= outer.x - 0.5 and inner.y >= outer.y - 0.5 and inner.x + inner.w <= outer.x + outer.w + 0.5 and inner.y + inner.h <= outer.y + outer.h + 0.5
end
local function fmt(r)
	return string.format("(%d,%d %dx%d)", r.x, r.y, r.w, r.h)
end
for _, name in NAMES do
	local plan = Plan.arrange(TEAMS[name][1], TEAMS[name][2])
	local s = (plan :: any).scale or 1
	local TW, TH = Plan.TILE_W * s, Plan.TILE_H * s
	local chief
	local others = {}
	for _, seat in plan.seats do
		if seat.area == Plan.CHIEF then
			chief = seat
		else
			table.insert(others, seat)
		end
	end
	-- The chief's office stands among the others: someone to each side of it, above it and below it.
	local x0, x1, y0, y1 = math.huge, -math.huge, math.huge, -math.huge
	for _, o in others do
		x0, x1, y0, y1 = math.min(x0, o.x), math.max(x1, o.x), math.min(y0, o.y), math.max(y1, o.y)
	end
	if not (x0 < chief.x and chief.x < x1 and y0 < chief.y and chief.y < y1) then
		table.insert(out.middle, `{name}: the chief's desk at {chief.x},{chief.y} is not among the others ({x0}..{x1}, {y0}..{y1})`)
	end
	-- Every card and tag leaves each workplace (desk, screens, chair) and the glass office in sight, and no two meet.
	local keep = {}
	for _, seat in plan.seats do
		table.insert(keep, { what = `{seat.id}'s desk`, r = { x = seat.x - 0.3 * TW, y = seat.y - 0.72 * TH, w = 0.6 * TW, h = 0.82 * TH } })
	end
	for _, a in plan.areas do
		if a.kind == "head" then
			local function at(i, j)
				return (i - j) * TW / 2, (i + j) * TH / 2
			end
			local lx = at(a.i, a.j + a.rows)
			local rx = at(a.i + a.cols, a.j)
			local _, ty = at(a.i, a.j)
			local _, by = at(a.i + a.cols, a.j + a.rows)
			table.insert(keep, { what = "the glass office", r = { x = lx + 0.12 * TW, y = ty - 0.45 * TH, w = rx - lx - 0.24 * TW, h = by - ty + 0.3 * TH } })
		end
	end
	local floats = {}
	for _, seat in plan.seats do
		local card = if (plan :: any).cards then (plan :: any).cards[seat.id] else Plan.card_at(seat.x, seat.y)
		table.insert(floats, { what = `{seat.id}'s card`, r = card })
	end
	for _, a in plan.areas do
		if a.count > 0 then
			local tag = if (plan :: any).tags then (plan :: any).tags[a.key] else Plan.tag_at(a)
			table.insert(floats, { what = `{a.key}'s tag`, r = tag })
		end
	end
	for k, f in floats do
		for _, d in keep do
			if meet(f.r, d.r) then
				table.insert(out.sight, `{name}: {f.what} {fmt(f.r)} hides {d.what} {fmt(d.r)}`)
			end
		end
		for n = k + 1, #floats do
			if meet(f.r, floats[n].r) then
				table.insert(out.sight, `{name}: {f.what} {fmt(f.r)} and {floats[n].what} {fmt(floats[n].r)} meet`)
			end
		end
	end
	-- The whole island is what the camera fits, and a small team's cards still read near life size beside it.
	local floor = (plan :: any).floor or plan.bounds
	if not holds(plan.content, floor) then
		table.insert(out.island, `{name}: the floor {fmt(floor)} runs past what is shown {fmt(plan.content)}`)
	end
	if Plan.fit_zoom(plan.content, 1066, 710) < 0.8 then
		table.insert(out.island, `{name}: at 1066x710 everything shows at {Plan.fit_zoom(plan.content, 1066, 710)}`)
	end
	if name == "pair" and Plan.fit_zoom(plan.content, 670, 680) < 0.8 then
		table.insert(out.island, `{name}: at 670x680 everything shows at {Plan.fit_zoom(plan.content, 670, 680)}`)
	end
end
ui.state("office_probe", out)
return ui.div {}
"#;

fn probe(name: &str) -> Vec<String> {
    // A script reads its packages only when it was loaded from a file: the probe is one, each test its own.
    let dir = std::env::temp_dir().join(format!("wavex-office-probe-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("office_probe.luau");
    std::fs::write(&path, PROBE).unwrap();
    let app = TestApp::new(move |runtime| ScriptHost::new(runtime, path.clone()).package("ds", ui_dir().join("ds")));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(app.error(), None);
    let (_, found) = state(&app, "office_probe");
    let list = found.field(name).unwrap_or_else(|| panic!("no measure named {name}")).clone();
    list.items().iter().map(Value::to_json).collect()
}

#[test]
fn a_small_teams_chief_sits_among_them() {
    assert_eq!(probe("middle"), Vec::<String>::new());
}

#[test]
fn cards_float_clear_of_every_desk_and_the_glass_office() {
    assert_eq!(probe("sight"), Vec::<String>::new());
}

#[test]
fn a_small_team_stands_on_a_whole_island_that_fits() {
    assert_eq!(probe("island"), Vec::<String>::new());
}

#[test]
fn focus_on_a_card_in_view_leaves_the_view_alone_and_brings_one_out_of_view_in() {
    let mut app = team_page(1440., 900., &[]);
    let names = ["Ada, Idle", "Scout, Needs you", "Otto, Something went wrong"];
    let seat_of = |s: &str| format!("#agents-stage >> role:button \"{s}\"");
    let before: Vec<Rect> = names.iter().map(|n| shown(&mut app, &seat_of(n))).collect();
    let ada = app.target(&seat_of(names[0])).unwrap_or_else(|e| panic!("{e}"));
    app.frames(40);
    app.ui.input.focus(&app.ui.scene, Some(ada));
    app.frames(40);
    assert_eq!(app.error(), None);
    assert_eq!(app.ui.input.focused(), Some(ada), "focus is on Ada's card");
    let stage = shown(&mut app, "#agents-stage");
    for (name, was) in names.iter().zip(&before) {
        let now = shown(&mut app, &seat_of(name));
        assert!((now.x - was.x).abs() < 1. && (now.y - was.y).abs() < 1., "{name} moved from {was:?} to {now:?} as Ada, already in view, took focus");
        assert!(inside(stage, now), "{name} left the office {stage:?}: {now:?}");
    }
    // Zoomed in and moved off Otto, focus brings Otto's card back into view. The keys reach the office
    // from Ada's card; a press would hold the view still for the next half second, as it should.
    for _ in 0..4 {
        app.keys("=");
        app.frames(30);
    }
    for _ in 0..12 {
        app.keys("ArrowLeft");
        app.frames(20);
    }
    let otto = app.target(&seat_of(names[2])).unwrap_or_else(|e| panic!("{e}"));
    let away = shown(&mut app, &seat_of(names[2]));
    let stage = shown(&mut app, "#agents-stage");
    assert!(!inside(stage, away), "Otto is still in view at {away:?}");
    app.frames(40);
    app.ui.input.focus(&app.ui.scene, Some(otto));
    app.frames(40);
    let back = shown(&mut app, &seat_of(names[2]));
    assert!(inside(stage, back), "focus left Otto out of view: {back:?} in {stage:?}");
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn no_two_cards_or_names_meet_at_the_edge_of_what_an_island_holds() {
    assert_eq!(probe("apart"), Vec::<String>::new());
}

/// The studio in a `w`×`h` window, open on the office, the keys going to it
/// from the chief's card.
fn studio(w: f32, h: f32) -> TestApp {
    let mut app = mount("agents_page_fixture.luau", w, h);
    assert!(app.host.run_command("agents_page.studio"), "no studio command");
    app.host.run_command("agents_page.open");
    app.frames(40);
    assert_eq!(app.error(), None);
    let maya = app.target("#agents-stage >> role:button \"Maya, Idle\"").unwrap_or_else(|e| panic!("{e}"));
    app.ui.input.focus(&app.ui.scene, Some(maya));
    app.frames(40);
    app
}

#[test]
fn focus_shows_the_whole_card_when_card_and_desk_are_wider_than_the_view() {
    let mut app = studio(820., 680.);
    for _ in 0..6 {
        app.keys("=");
        app.frames(30);
    }
    assert!(zoom(&mut app) >= 190, "zoomed in to {}%", zoom(&mut app));
    // The view goes right, the floor left: Iris's card leaves on the left.
    for _ in 0..14 {
        app.keys("ArrowRight");
        app.frames(20);
    }
    let iris = "#agents-stage >> role:button \"Iris, Needs you\"";
    let stage = shown(&mut app, "#agents-stage");
    let away = shown(&mut app, iris);
    assert!(!inside(stage, away), "Iris is still in view at {away:?}");
    let node = app.target(iris).unwrap_or_else(|e| panic!("{e}"));
    app.ui.input.focus(&app.ui.scene, Some(node));
    app.frames(40);
    assert_eq!(app.error(), None);
    let back = shown(&mut app, iris);
    assert!(inside(stage, back), "focus left part of Iris's card out of view: {back:?} in {stage:?}");
}

#[test]
fn focus_on_a_call_button_brings_its_card_into_view() {
    let mut app = studio(1440., 900.);
    for _ in 0..4 {
        app.keys("=");
        app.frames(30);
    }
    for _ in 0..14 {
        app.keys("ArrowRight");
        app.frames(20);
    }
    let theo = "#agents-stage >> role:button \"Theo, Working\"";
    let call = "#agents-stage >> role:button \"Call Theo\"";
    let stage = shown(&mut app, "#agents-stage");
    let away = shown(&mut app, theo);
    assert!(!inside(stage, away), "Theo is still in view at {away:?}");
    // Shift+Tab from the next card lands on the button that calls Theo first.
    let node = app.target(call).unwrap_or_else(|e| panic!("{e}"));
    app.ui.input.focus(&app.ui.scene, Some(node));
    app.frames(40);
    assert_eq!(app.error(), None);
    assert_eq!(app.ui.input.focused(), Some(node), "focus is on the call button");
    let back = shown(&mut app, theo);
    assert!(inside(stage, back), "Theo's card stayed out of view: {back:?} in {stage:?}");
}
