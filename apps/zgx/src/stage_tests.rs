//! The office stage: which pod everyone sits at, how the fixed stage fits its
//! room, the cards and chips that float over it, what flies across it, the
//! bar along its foot, and the design system's bricks it is built from. The
//! arithmetic is checked in Luau, where it runs (`ui/stage_fixture.luau`); a
//! test here reads what each group of checks got wrong.

use std::{collections::BTreeSet, path::PathBuf};

use zgx::scene::Rect;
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
    const OWN: [&str; 11] = [
        "stage.luau",
        "needs.luau",
        "office.luau",
        "office_plan.luau",
        "office_draw.luau",
        "agent_seat.luau",
        "agent_card.luau",
        "agent_state.luau",
        "task_board.luau",
        "inbox_card.luau",
        "status.luau",
    ];
    app.host.warnings().into_iter().filter(|w| OWN.iter().any(|file| w.contains(file))).collect()
}

/// Where a node shows in the window.
fn shown(app: &mut TestApp, target: &str) -> Rect {
    let node = app.target(target).unwrap_or_else(|e| panic!("{e}"));
    app.ui.scene.borrow().transformed_bounds(node)
}

fn inside(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x - 0.5
        && inner.y >= outer.y - 0.5
        && inner.x + inner.width <= outer.x + outer.width + 0.5
        && inner.y + inner.height <= outer.y + outer.height + 0.5
}

fn apart(a: Rect, b: Rect) -> bool {
    a.x + a.width <= b.x + 0.5 || b.x + b.width <= a.x + 0.5 || a.y + a.height <= b.y + 0.5 || b.y + b.height <= a.y + 0.5
}

fn middle(r: Rect) -> (f32, f32) {
    (r.x + r.width / 2., r.y + r.height / 2.)
}

fn far(a: Rect, b: Rect) -> f32 {
    let (ax, ay) = middle(a);
    let (bx, by) = middle(b);
    ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt()
}

/// A quiet pod's chip, by its group and who sits there.
fn chip(words: &str) -> String {
    format!("#agents-stage >> role:button \"{words}\"")
}

/// An agent's row on a card over its pod.
fn row(words: &str) -> String {
    format!("#agents-stage >> .office-card >> role:button \"{words}\"")
}

#[test]
fn each_agent_sits_at_its_groups_pod_four_to_a_pod_and_more_make_a_list() {
    assert_eq!(failed("arrange"), Vec::<String>::new());
}

#[test]
fn the_stage_fits_its_room_and_its_cards_stay_on_it() {
    assert_eq!(failed("layout"), Vec::<String>::new());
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
fn the_office_is_one_fixed_stage_with_a_pod_per_group_and_the_chief_behind_glass() {
    let mut app = office();
    // The chief's plate on the glass, and a chip over each quiet pod: the team's for the one in no group.
    let stage = shown(&mut app, "#agents-stage");
    let mut seen = Vec::new();
    for words in ["Boss, Idle", "Lab, 2 agents: Ivy, Kai", "Front desk: Remy", "Team: Sol"] {
        let at = shown(&mut app, &format!("#agents-stage >> role:button \"{words}\""));
        assert!(inside(stage, at), "{words} shows at {at:?}, outside the office {stage:?}");
        seen.push((words, at));
    }
    for (i, (a, at)) in seen.iter().enumerate() {
        for (b, other) in &seen[i + 1..] {
            assert!(apart(*at, *other), "{a} at {at:?} and {b} at {other:?} meet");
        }
    }
    // Nothing is a card while everyone is idle, and the stage neither pans nor zooms.
    assert!(app.find("#agents-stage >> .office-card").is_none(), "{}", app.tree());
    for gone in ["#office-zoom", "role:button \"Show all\"", "role:button \"Zoom in\""] {
        assert!(app.find(gone).is_none(), "{gone} is still there:\n{}", app.tree());
    }
    assert!(app.find(".office-floor").is_some() && app.find(".office-scene").is_some(), "{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_chip_rolls_out_its_card_while_pointed_at_and_opens_its_first_agent() {
    let mut app = office();
    app.hover(&chip("Lab, 2 agents: Ivy, Kai"));
    app.frames(20);
    assert_eq!(app.error(), None);
    assert!(app.find(".office-rolled").is_some(), "the chip rolled out no card:\n{}", app.tree());
    for words in ["Ivy, Idle", "Kai, Idle"] {
        assert!(app.find(&format!(".office-rolled >> role:button \"{words}\"")).is_some(), "no row {words}:\n{}", app.tree());
    }
    for words in ["Research", "Experiments"] {
        assert!(app.find(&format!(".office-rolled >> \"{words}\"")).is_some(), "no {words}: {:?}", app.texts());
    }

    // A row of the rolled-out card opens its own agent, not the chip's first.
    app.click(".office-rolled >> role:button \"Kai, Idle\"");
    app.frames(30);
    assert_eq!(app.error(), None);
    assert!(app.find("#agents-stage").is_none(), "the office is still showing");
    // Kai's page says what Kai is for; Ivy's role shows only in the sidebar.
    let texts = app.texts();
    let count = |words: &str| texts.iter().filter(|t| *t == words).count();
    assert!(count("Experiments") >= 2 && count("Research") == 1, "{texts:?}");

    let mut app = office();
    app.click(&chip("Lab, 2 agents: Ivy, Kai"));
    app.frames(30);
    assert_eq!(app.error(), None);
    assert!(app.find("#agents-stage").is_none(), "the office is still showing");
    let texts = app.texts();
    for words in ["Ivy", "New task"] {
        assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
    }
}

#[test]
fn the_chiefs_plate_opens_the_chief_and_shows_what_they_are_on() {
    let mut app = office();
    app.hover("#agents-stage >> role:button \"Boss, Idle\"");
    app.frames(10);
    assert!(app.find(".office-hub-card >> \"Chief of staff\"").is_some(), "{}", app.tree());
    // Only to be read: the plate is what opens the chief.
    assert!(app.find(".office-hub-card >> role:button").is_none(), "{}", app.tree());
    app.click("#agents-stage >> role:button \"Boss, Idle\"");
    app.frames(30);
    assert_eq!(app.error(), None);
    assert!(app.find("#agents-stage").is_none(), "the office is still showing");
    let texts = app.texts();
    assert!(texts.iter().any(|t| t == "Boss") && texts.iter().any(|t| t == "New task"), "{texts:?}");
}

#[test]
fn a_pod_where_someone_needs_the_person_is_a_card_and_says_so() {
    let mut app = office();
    app.host.run_command("stage.stopped");
    app.frames(30);
    assert_eq!(app.error(), None);
    // Ivy stopped on the person: the lab's pod is a card with a row each (one at rest keeps its row; a line to share takes two), and its tab says what waits and how many sit there.
    for words in ["Ivy, Needs you", "Kai, Idle"] {
        assert!(app.find(&row(words)).is_some(), "no row {words}:\n{}", app.tree());
    }
    assert!(app.find("#agents-stage >> .office-rest-line").is_none(), "{}", app.tree());
    assert!(app.find("#agents-stage >> .office-card >> \"2 agents\"").is_some(), "the tab counts no one:\n{}", app.tree());
    assert!(app.find("#agents-stage >> .office-for-you").is_some(), "{}", app.tree());
    assert!(app.find(&chip("Lab, 2 agents: Ivy, Kai")).is_none(), "the lab is still a chip");
    // The quiet pods are still chips.
    assert!(app.find(&chip("Front desk: Remy")).is_some() && app.find(&chip("Team: Sol")).is_some(), "{}", app.tree());
    // A row opens its agent.
    app.click(&row("Kai, Idle"));
    app.frames(30);
    assert!(app.find("#agents-stage").is_none() && app.texts().iter().any(|t| t == "Kai"), "{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_task_handed_over_sends_exactly_one_envelope_across_the_stage() {
    let mut app = office();
    // What was there as the office opened is not news, the old task included.
    assert!(app.find(".office-mark").is_none() && app.find(".office-ring").is_none(), "{}", app.tree());

    app.host.run_command("stage.handed");
    app.frames(3);
    assert_eq!(app.error(), None);
    assert!(app.target(".office-mark").is_ok(), "one envelope flies: {:?}", app.target(".office-mark"));
    assert!(app.find(".office-ring").is_none());
    // It leaves the chief's glass office for the lab's pod and is gone within a second and a half.
    let boss = shown(&mut app, ".office-plate");
    let lab = shown(&mut app, &chip("Lab, 2 agents: Ivy, Kai"));
    let early = shown(&mut app, ".office-mark");
    assert!(far(early, boss) < far(early, lab), "it starts by the chief: {early:?}");
    app.frames(9);
    let seen = app.opacity(".office-mark");
    assert!(seen > 0.9, "on its way the envelope shows: {seen}");
    app.frames(15);
    let late = shown(&mut app, ".office-mark");
    assert!(far(late, lab) < far(early, lab), "and heads for the lab: {early:?} to {late:?}");
    app.frames(90);
    assert!(app.find(".office-mark").is_none(), "the envelope is gone");

    // One the person hands over flies too; a week-old one that shows late doesn't.
    app.host.run_command("stage.asked");
    app.frames(3);
    assert!(app.target(".office-mark").is_ok(), "{:?}", app.target(".office-mark"));
    app.frames(120);
    app.host.run_command("stage.late");
    app.frames(3);
    assert!(app.find(".office-mark").is_none() && app.find(".office-ring").is_none(), "old work is not news");

    // An agent that stops on the person rings once at its desk, and says so there.
    app.host.run_command("stage.stopped");
    app.frames(3);
    assert_eq!(app.error(), None);
    assert!(app.target(".office-ring").is_ok(), "{:?}", app.target(".office-ring"));
    assert!(app.find(".office-mark").is_none());
    assert!(app.find(&row("Ivy, Needs you")).is_some(), "{}", app.tree());
    app.frames(120);
    assert!(app.find(".office-ring").is_none(), "the ring is gone");
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn with_motion_reduced_nothing_flies_or_moves_and_the_card_still_says_it() {
    let mut app = office();
    let (motion, _) = state(&app, "motion_reduce");
    app.host.set_state(&motion, Value::Bool(true)).unwrap();
    app.frames(5);

    app.host.run_command("stage.handed");
    for _ in 0..30 {
        app.frame();
        assert!(app.find(".office-mark").is_none(), "an envelope flew with motion reduced");
    }
    app.host.run_command("stage.stopped");
    for _ in 0..30 {
        app.frame();
        assert!(app.find(".office-ring").is_none(), "a desk rang with motion reduced");
    }
    assert_eq!(app.error(), None);
    assert!(app.find(&row("Ivy, Needs you")).is_some(), "{}", app.tree());
    // Screens and leaves stand still: drawn on the stage, not run; the light holds.
    for moving in [".office-screen", ".office-leaves"] {
        assert!(app.find(moving).is_none(), "{moving} runs with motion reduced");
    }
}

#[test]
fn sixty_agents_are_listed_as_cards_by_group() {
    let mut app = mount("stage_fixture.luau", 1400., 1000.);
    app.host.run_command("stage.crowd");
    app.frames(60);
    assert_eq!(app.error(), None);
    assert!(app.find(".office-grid").is_some() && app.find(".office-scene").is_none(), "{}", app.tree());
    let texts = app.texts();
    for n in [1, 30, 59] {
        let name = format!("Agent {n}");
        assert!(texts.iter().any(|t| *t == name), "{name} has no card");
    }
    for words in ["Chief", "Lab", "Front desk", "Annex", "Team"] {
        assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
    }
    let stage = shown(&mut app, "#agents-stage");
    let first = shown(&mut app, "#agents-stage >> role:button \"Boss, Idle\"");
    assert!(inside(stage, first), "{first:?} outside {stage:?}");
    app.click("#agents-stage >> role:button \"Agent 1, Idle\"");
    app.frames(30);
    assert!(app.find("#agents-stage").is_none(), "the card opened no agent");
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
        assert!(app.target(".office-burst").is_ok(), "{:?}", app.target(".office-burst"));
        app.frames(120);
        assert_eq!(app.error(), None);
    }
    assert_eq!(warned(&app), Vec::<String>::new());
}

/// The agents page of `agents_page_fixture.luau` in a `w`×`h` window, after
/// `commands`, open on the office.
fn page(w: f32, h: f32, commands: &[&str]) -> TestApp {
    let mut app = mount("agents_page_fixture.luau", w, h);
    for command in commands {
        assert!(app.host.run_command(command), "no command {command}");
    }
    assert!(app.host.run_command("agents_page.use_office"));
    app.host.run_command("agents_page.open");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert!(app.find("#agents-stage").is_some(), "the office isn't showing:\n{}", app.tree());
    app
}

#[test]
fn the_studio_shows_a_card_over_each_pod_at_work_and_the_needs_beside_it() {
    let mut app = page(1440., 900., &["agents_page.studio"]);
    // Engineering works and Support needs the person: cards. Growth finished: a chip.
    for words in ["Theo, Working", "Felix, Working", "Iris, Needs you", "Ruben, Something went wrong"] {
        assert!(app.find(&row(words)).is_some(), "no row {words}:\n{}", app.tree());
    }
    assert!(app.find(&chip("Growth: Noor")).is_some(), "{}", app.tree());
    let texts = app.texts();
    for words in ["Engineering", "Support"] {
        assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
    }
    for words in ["Fix the flaky upload test", "Reply to the refund request", "Backend engineer"] {
        assert!(app.find(&format!("#agents-stage >> \"{words}\"")).is_some(), "missing {words}: {:?}", app.texts());
    }
    // Cards and chips stay on the stage and clear of one another.
    let stage = shown(&mut app, "#agents-stage");
    let mut seen = Vec::new();
    for target in ["#agents-stage >> .office-card[1]", "#agents-stage >> .office-card[2]", &chip("Growth: Noor"), "#agents-stage >> role:button \"Maya, Idle\""] {
        let at = shown(&mut app, target);
        assert!(inside(stage, at), "{target} at {at:?} is outside {stage:?}");
        seen.push((target.to_owned(), at));
    }
    for (i, (a, at)) in seen.iter().enumerate() {
        for (b, other) in &seen[i + 1..] {
            assert!(apart(*at, *other), "{a} at {at:?} and {b} at {other:?} meet");
        }
    }
    // Needs you, beside the office and not over it.
    let needs = shown(&mut app, "#agents-needs");
    assert!(stage.x + stage.width <= needs.x + 0.5, "the office {stage:?} runs under the column {needs:?}");
    assert!(app.find("#agents-needs >> \"Reply to the refund request\"").is_some(), "{:?}", app.texts());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn the_bar_talks_to_the_chief_says_what_runs_next_and_hires() {
    // Wide enough for the field, the whole tally, the routine due next and Hire side by side.
    let mut app = page(1920., 1080., &["agents_page.studio", "agents_page.studio_next"]);
    // At rest, 120 frames on.
    app.frames(80);
    assert!(app.find("#agents-office-bar >> role:textbox \"Message to Maya\"").is_some(), "{}", app.tree());
    assert!(app.find("#agents-office-bar >> role:button \"Send\"").is_some(), "{}", app.tree());
    // The chip itself, not its measure out of sight.
    for words in ["Next:", "Noor, Daily signups summary"] {
        assert!(app.find(&format!("#agents-office-bar >> .agents-office-next >> \"{words}\"")).is_some(), "missing {words}: {:?}", app.texts());
    }
    assert!(app.find("#agents-office-bar >> role:button \"Hire\"").is_some(), "{}", app.tree());

    // No chief, no one to talk to: the office invites the person to make one.
    let mut app = page(1440., 900., &["agents_page.studio_no_chief"]);
    assert!(app.find("#agents-office-bar >> role:textbox").is_none(), "{}", app.tree());
    assert!(app.find("#agents-office-invite >> role:button \"Create your chief\"").is_some(), "{}", app.tree());
    // And the glass office has no plate.
    assert!(app.find(".office-plate").is_none(), "{}", app.tree());
    assert!(app.find(&chip("Team: Maya")).is_some(), "{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_small_window_folds_the_column_and_keeps_the_stage_whole() {
    let mut app = page(960., 680., &["agents_page.studio"]);
    assert!(app.find("#agents-needs-list").is_none(), "the column takes a small window's room:\n{}", app.tree());
    assert!(app.find("role:button \"Show Needs you\"").is_some(), "{}", app.tree());
    let stage = shown(&mut app, "#agents-stage");
    for target in ["#agents-stage >> .office-card[1]", "#agents-stage >> .office-card[2]", "#agents-office-bar"] {
        let at = shown(&mut app, target);
        assert!(inside(stage, at), "{target} at {at:?} is outside {stage:?}");
    }
    assert_eq!(app.error(), None);
}

/// What a card shows of each name, in every status, with names of 5, 12 and 24 characters, on the stage and in the list.
#[test]
fn a_name_on_a_card_comes_before_its_pill_and_is_cut_only_where_it_would_fill_the_line_alone() {
    const KINDS: [&str; 13] =
        ["working", "connecting", "waiting", "input", "approval", "plan", "done", "failed", "limited", "woke", "idle", "asleep", "offline"];
    const WORDS: [&str; 13] = ["Scout", "Aster", "Birch", "Cedar", "Delta", "Ember", "Fable", "Grove", "Haven", "Ivory", "Jolly", "Karma", "Lunar"];
    fn named(word: &str, len: usize) -> String {
        match len {
            5 => word.to_owned(),
            12 => format!("{word} Carver"),
            _ => format!("{word} Montgomery-Shields"),
        }
    }
    let mut app = mount("office_names_fixture.luau", 1440., 900.);
    for (form, lens) in [("stage5", &[5][..]), ("stage12", &[12]), ("stage24", &[24]), ("grid", &[5, 12, 24])] {
        assert!(app.host.run_command(&format!("names.{form}")));
        app.frames(30);
        assert_eq!(app.error(), None);
        let carded = if form == "grid" { ".office-grid" } else { ".office-world" };
        assert!(app.find(&format!("#names-office >> {carded}")).is_some(), "{form} shows no {carded}:\n{}", app.tree());
        for &len in lens {
            for (i, kind) in KINDS.iter().enumerate() {
                let name = named(WORDS[i], len);
                assert_eq!(name.chars().count(), len, "{name}");
                let row = format!("role:button \"{name}, {kind}\"");
                // A pod whose card drew back to its sign, another's lying there, shows its rows rolled out.
                reveal(&mut app, &row);
                let natural = shown(&mut app, &format!("#probe-{}-{len}", WORDS[i])).width;
                let seen = shown(&mut app, &format!("{row} >> .office-row-name"));
                let line = shown(&mut app, &format!("{row} >> .office-row-line"));
                let pill = shown(&mut app, &format!("{row} >> .office-row-pill"));
                let at = format!("{form}, {name}, {kind}: name {:.1} of {natural:.1}, line {:.1}, pill {:.1}", seen.width, line.width, pill.width);
                // Nothing lies over the name: what it measures is what shows.
                assert!(seen.x + seen.width <= pill.x + 0.5, "the pill lies over the name: {at}");
                // It has all the line the pill leaves it.
                assert!(seen.width >= natural.min(line.width - 6. - pill.width) - 1., "the name has less than the room left: {at}");
                if seen.width < natural - 0.5 {
                    // Cut only once the pill is down to its dot or glyph.
                    assert!(pill.width <= 24., "the name is cut while the pill keeps its word: {at}");
                }
                if len <= 12 {
                    assert!(seen.width >= natural - 0.5, "a name of {len} is cut: {at}");
                }
            }
        }
    }

    // The call button shows only with the pointer on the row, and the name keeps its room then too.
    assert!(app.host.run_command("names.stage12"));
    app.frames(30);
    let row = "role:button \"Scout Carver, working\"";
    assert!(app.opacity("role:button \"Call Scout Carver\"") < 0.01, "the call button shows before the row is pointed at");
    app.hover(row);
    assert_eq!(app.error(), None);
    app.frames(20);
    assert!(app.opacity("role:button \"Call Scout Carver\"") > 0.99, "the call button stays hidden on the row");
    let natural = shown(&mut app, "#probe-Scout-12").width;
    let seen = shown(&mut app, &format!("{row} >> .office-row-name"));
    assert!(seen.width >= natural - 0.5, "the call button cuts the name: {} of {natural}", seen.width);
    assert_eq!(warned(&app), Vec::<String>::new());
}

/// Rolls out the sign whose card holds `row`, if no open card does.
fn reveal(app: &mut TestApp, row: &str) {
    if app.find(row).is_some() {
        return;
    }
    for i in 1..=9 {
        let sign = format!(".office-chip[{i}]");
        if app.find(&sign).is_none() {
            break;
        }
        app.hover(&sign);
        app.frames(20);
        if app.find(row).is_some() {
            return;
        }
    }
    panic!("no card or sign holds {row}:\n{}", app.tree());
}

#[test]
fn a_role_has_its_line_and_a_task_gives_way_only_to_whom_it_works_with() {
    let mut app = mount("office_names_fixture.luau", 1440., 900.);
    assert!(app.host.run_command("names.roles"));
    app.frames(40);
    assert_eq!(app.error(), None);
    for (id, name, partner, short) in [("iris", "Iris", Some("from Maya"), false), ("theo", "Theo", Some("from Maya"), true), ("dana", "Dana", Some("from Iris"), true), ("kai", "Kai", None, false)] {
        let row = format!("role:button \"{name}, working\"");
        reveal(&mut app, &row);
        // The role has the line under the name and the pill to itself: cut only where it fills it alone.
        let role = shown(&mut app, &format!("{row} >> .office-row-role"));
        let line = shown(&mut app, &format!("{row} >> .office-row-line"));
        let natural = shown(&mut app, &format!("#probe-role-{id}")).width;
        assert!(role.width >= natural.min(line.width) - 1., "{name}'s role has {} of {natural} on a line of {}", role.width, line.width);
        // The task comes first; whom it works with stands at the line's end, the task never under it.
        let task = shown(&mut app, &format!("{row} >> .office-row-task"));
        let task_line = shown(&mut app, &format!("{row} >> .office-row-task-line"));
        let task_natural = shown(&mut app, &format!("#probe-task-{id}")).width;
        assert!(task.x + task.width <= task_line.x + task_line.width + 0.5, "{name}'s task runs past its line");
        match partner {
            Some(words) => {
                let with = shown(&mut app, &format!("{row} >> .office-row-partner"));
                assert!(task.x + task.width <= with.x + 0.5, "{name}'s task runs under {words}: {task:?} {with:?}");
                assert!(app.find(&format!("{row} >> \"{words}\"")).is_some(), "{name} doesn't say {words}:\n{}", app.tree());
                if short {
                    assert!(with.width <= 15., "{name}'s long task leaves {words} its words: {with:?}");
                    assert!(task.width < task_natural, "{name}'s task isn't cut, yet {words} gave way");
                } else {
                    assert!(with.width > 30., "{name}'s short task left {words} only the picture: {with:?}");
                    assert!(task.width >= task_natural - 0.5, "{name}'s short task is cut");
                }
            }
            None => assert!(app.find(&format!("{row} >> .office-row-partner")).is_none()),
        }
    }
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn two_open_cards_never_lie_over_each_other() {
    let mut app = mount("office_names_fixture.luau", 1440., 900.);
    for form in ["stage5", "stage12", "stage24"] {
        assert!(app.host.run_command(&format!("names.{form}")));
        app.frames(40);
        assert_eq!(app.error(), None);
        let mut cards: Vec<Rect> = Vec::new();
        for i in 1..=9 {
            let card = format!("#names-office >> .office-card[{i}]");
            if app.find(&card).is_none() {
                break;
            }
            cards.push(shown(&mut app, &card));
        }
        assert!(cards.len() >= 2, "{form}: {}", app.tree());
        for (i, a) in cards.iter().enumerate() {
            for b in &cards[i + 1..] {
                assert!(apart(*a, *b), "{form}: two open cards meet: {a:?} {b:?}");
            }
        }
    }
    // Five pods of three at work at 1440 by 900: one card draws back to its sign, with how its people stand as a dot, and rolls out over the other under the pointer.
    assert!(app.host.run_command("names.stage12"));
    app.frames(40);
    let sign = "#names-office >> .office-chip";
    assert!(app.find(&format!("{sign} >> .office-stand")).is_some(), "no card drew back:\n{}", app.tree());
    app.hover(sign);
    app.frames(20);
    assert!(app.find(".office-rolled").is_some(), "the sign rolled out no card:\n{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn the_tally_says_less_as_the_bar_narrows_and_never_cuts_itself() {
    // Three need the person: the refund, the failed invoices, and the shell's own "Ship the release",
    // a chat of no agent waiting on input, which Needs you counts too since it gathers every chat stopped on the person.
    let full = "11 agents · 2 working · 3 need you";
    let mut forms = Vec::new();
    // The test's letters run wider than the app's (Hire 106 here, 99 there): the routine due next, at 1680 in the app, needs 1920 here.
    for (w, h) in [(1920., 1080.), (1440., 900.), (1280., 720.), (1100., 720.), (980., 700.), (860., 700.)] {
        let mut app = mount("agents_page_fixture.luau", w, h);
        for command in ["agents_page.studio_team", "agents_page.studio_next", "agents_page.use_office", "agents_page.open"] {
            assert!(app.host.run_command(command), "no command {command}");
        }
        // The bar doesn't jump: what fits stands from the first frame it shows, what gives way is gone from it.
        let mut first: Option<(bool, bool)> = None;
        for frame in 0..120 {
            app.frame();
            if app.find("#agents-office-tally").is_none() {
                continue;
            }
            let now = (app.find(&format!("#agents-office-tally >> \"{full}\"")).is_some(), app.find(".agents-office-next").is_some());
            match first {
                None => first = Some(now),
                Some(was) => assert_eq!(was, now, "{w}: the bar changed at frame {frame}"),
            }
        }
        assert_eq!(app.error(), None);
        let tally = shown(&mut app, "#agents-office-tally");
        let hire = shown(&mut app, "#agents-office-hire");
        assert!(tally.x + tally.width <= hire.x + 0.5, "{w}: the tally runs under Hire: {tally:?} {hire:?}");
        let said = app.find(&format!("#agents-office-tally >> \"{full}\"")).is_some();
        let next = app.find(".agents-office-next").is_some();
        // The routine due next gives way first: it shows only beside the whole tally.
        assert!(!next || said, "{w}: the routine due next stays while the tally says less");
        // Beside the routine due next the talk field keeps 280 at least.
        if next {
            let talk = shown(&mut app, "#agents-office-bar >> .agents-office-talk");
            assert!(talk.width >= 279.5, "{w}: the talk field narrowed to {} beside the routine due next", talk.width);
        }
        if said {
            let text = shown(&mut app, &format!("#agents-office-tally >> \"{full}\""));
            assert!(inside(tally, text), "{w}: the tally's words run out of it");
        }
        forms.push((w, said, next));
    }
    assert!(forms[0].1 && forms[0].2, "at 1920 the bar holds the whole tally and the routine due next: {forms:?}");
    // At 1440 beside Needs you the routine due next gives way first, the tally still says it all.
    assert!(forms[1].1, "{forms:?}");
    assert!(forms.iter().any(|f| !f.1), "the tally never said less: {forms:?}");
}

#[test]
fn a_group_counts_everyone_and_those_at_rest_share_one_line_that_rolls_out() {
    let mut app = page(1440., 900., &["agents_page.studio_team"]);
    // Engineering: Theo and Felix work and have a row each; Kai and Lena rest, on one line.
    for words in ["Theo, Working", "Felix, Working"] {
        assert!(app.find(&row(words)).is_some(), "no row {words}:\n{}", app.tree());
    }
    for words in ["Kai, Idle", "Lena, Idle"] {
        assert!(app.find(&row(words)).is_none(), "{words} rests, yet has a row:\n{}", app.tree());
    }
    let rest = "#agents-stage >> .office-card >> role:button \"2 idle: Kai, Lena\"";
    let line = shown(&mut app, rest);
    // Its tab counts all four.
    assert!(app.find("#office-card-eng-1 >> \"4 agents\"").is_some(), "no head count of four:\n{}", app.tree());
    // Under the pointer the line rolls out into a row each, and stays under the pointer.
    app.hover(rest);
    app.frames(10);
    assert_eq!(app.error(), None);
    for words in ["Kai, Idle", "Lena, Idle"] {
        assert!(app.find(&row(words)).is_some(), "the line rolled out no row {words}:\n{}", app.tree());
    }
    let after = shown(&mut app, rest);
    assert!((after.y + after.height / 2. - (line.y + line.height / 2.)).abs() < 2. || after.y > line.y, "the line jumped from under the pointer: {line:?} to {after:?}");
    // A row of it opens its agent.
    app.click(&row("Lena, Idle"));
    app.frames(30);
    assert!(app.find("#agents-stage").is_none(), "the office is still showing");

    // Design, all three at rest: its sign, with its name and how many, rolls out into its card.
    let mut app = page(1440., 900., &["agents_page.studio_team"]);
    let sign = chip("Design, 3 agents: Ana, Bo, Cy");
    assert!(app.find(&sign).is_some(), "{}", app.tree());
    assert!(app.texts().iter().any(|t| t == "Design"), "{:?}", app.texts());
    app.hover(&sign);
    app.frames(20);
    for words in ["Ana, Idle", "Bo, Idle", "Cy, Idle"] {
        assert!(app.find(&format!(".office-rolled >> role:button \"{words}\"")).is_some(), "no row {words}:\n{}", app.tree());
    }
    // Growth's one agent keeps the chip with her name.
    assert!(app.find(&chip("Growth: Noor")).is_some(), "{}", app.tree());
    // The bar says how the office stands.
    let said = app.texts().into_iter().find(|t| t.starts_with("11 agents")).unwrap_or_default();
    assert!(said.starts_with("11 agents · 2 working · "), "{said:?}");
    assert!(said.contains("needs you") || said.contains("need you"), "{said:?}");
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn who_works_with_whom_shows_as_an_arc_on_the_stage_and_on_both_rows() {
    let mut app = page(1440., 900., &["agents_page.studio_team"]);
    // Maya handed Theo the upload test, and Theo handed Felix its progress bar: an arc each, with how many tasks are between them.
    let counts: Vec<_> = (1..=3).filter(|i| app.find(&format!(".office-link-count[{i}]")).is_some()).collect();
    assert_eq!(counts, vec![1, 2], "{}", app.tree());
    // Theo and Felix share Engineering's pod: a short line over its floor, its one mark clear of the arc's from Maya.
    let (arc, line) = (shown(&mut app, ".office-link-count[1]"), shown(&mut app, ".office-link-count[2]"));
    assert!(apart(arc, line) && far(arc, line) > 30., "the two marks crowd each other: {arc:?} {line:?}");
    // Each row says it, with whom: Theo's task came from Maya, Felix's from Theo.
    for (agent, words) in [("Theo, Working", "from Maya"), ("Felix, Working", "from Theo")] {
        assert!(app.find(&format!("{} >> \"{words}\"", row(agent))).is_some(), "{agent} doesn't say {words}: {:?}", app.texts());
    }
    // The pointer on Felix's row lights the arc between Theo and Felix; the other one steps back.
    assert!(app.opacity(".office-link-count[1]") > 0.99);
    app.hover(&row("Felix, Working"));
    app.frames(10);
    let (maya_theo, theo_felix) = (app.opacity(".office-link-count[1]"), app.opacity(".office-link-count[2]"));
    assert!(maya_theo < 0.6 && theo_felix > 0.99, "{maya_theo} {theo_felix}");

    // The chief hands Theo a task: her light falls on Engineering's floor as the envelope flies, and both go.
    app.host.run_command("agents_page.studio_handoff");
    app.frames(3);
    assert_eq!(app.error(), None);
    assert!(app.target(".office-beam").is_ok() && app.target(".office-mark").is_ok(), "{}", app.tree());
    app.frames(120);
    assert!(app.find(".office-beam").is_none(), "the light stays");
    // Noor finishes: a check bursts over her desk, and goes.
    app.host.run_command("agents_page.studio_finished");
    app.frames(3);
    assert!(app.target(".office-burst").is_ok(), "{}", app.tree());
    app.frames(120);
    assert!(app.find(".office-burst").is_none(), "the check stays");

    // With motion reduced, nothing flies or bursts, and the arcs stand still but stay.
    let (motion, _) = state(&app, "motion_reduce");
    app.host.set_state(&motion, Value::Bool(true)).unwrap();
    app.frames(5);
    app.host.run_command("agents_page.studio_handoff");
    app.host.run_command("agents_page.studio_finished");
    for _ in 0..20 {
        app.frame();
        assert!(app.find(".office-beam").is_none() && app.find(".office-burst").is_none(), "something moved with motion reduced");
    }
    assert!(app.find(".office-link-count[2]").is_some(), "{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}
