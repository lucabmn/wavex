//! Button sizes across the agents pages, the dock and the chat's field: what
//! stands side by side in a line (a button, an icon button, a field, a picker,
//! a clickable pill) is as tall and as round as its neighbours and lettered
//! alike, an icon button is square, every button's height is one of the
//! design system's four steps (`ui/ds/button.luau`: xs 24, sm 28, md 32,
//! lg 40), a button inside a field sits as far from its top, foot and right
//! edge, and one action is one size wherever it shows.
//!
//! Measured, not eyed: each view is opened from its fixture, every clickable
//! thing that shows is read off the scene, and neighbours are those on one
//! line with at most a small gap between them, in the same part of the window.
//! `BUTTON_SIZES_OUT=<file>` writes what `inventory` measured.

use std::{collections::BTreeSet, path::PathBuf};

use zgx::scene::{NodeId, NodeKind, Rect, Scene};
use zgx_script::{ScriptHost, Value, testing::TestApp};

/// The design system's four heights.
const STEPS: [f32; 4] = [24., 28., 32., 40.];
/// The most room between two things that still sit side by side.
const NEAR: f32 = 24.;
/// The tallest a field with a button in it gets and is still one line.
const FIELD: f32 = 56.;
/// A clickable thing wider than this is a row of a list, not a button.
const ROW: f32 = 0.6;

fn ui_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui")
}

/// Every host call the scripts name, answered empty, so no page errs.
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
        // What the agents pages read as they open, answered as the pictures answer it.
        let read = [
            ("roster.device_stats", serde_json::json!({})),
            ("roster.servers", serde_json::json!([])),
            ("integrations.list", serde_json::json!({ "available": false, "apps": [] })),
        ];
        for name in actions() {
            host.action(name.clone(), |_| {});
            if !read.iter().any(|(r, _)| *r == name) {
                host.async_action(name, |_| async { Ok(Value::Nil) });
            }
        }
        for (name, reply) in read {
            host.async_action(name, move |_| {
                let reply = crate::plugins::json_value(&reply);
                async move { Ok(reply) }
            });
        }
        host
    });
    assert_eq!(app.error(), None);
    app.ui.scene.borrow_mut().resize(w, h);
    app.frames(20);
    let _ = app.tree();
    app
}

/// One clickable thing as it shows.
#[derive(Clone, Debug)]
struct Item {
    node: NodeId,
    /// `button`, `link`, `switch`, `combobox`, or `field` for a text field's box.
    role: &'static str,
    label: String,
    at: Rect,
    radius: Option<f32>,
    font: Option<f32>,
    /// Shows a glyph and no words.
    glyph: bool,
    /// A row of a list (it fills most of what holds it), not a button.
    row: bool,
}

impl Item {
    fn says(&self) -> String {
        let label = if self.label.is_empty() { "?" } else { &self.label };
        let r = self.radius.map_or("-".to_owned(), |r| if r > 100. { "full".to_owned() } else { format!("{r:.0}") });
        let f = self.font.map_or("-".to_owned(), |f| format!("{f:.0}"));
        let role = if self.row() { "row" } else { self.role };
        format!("{role} \"{label}\" {:.0}x{:.0} r{r} t{f}", self.at.width, self.at.height)
    }
    fn row(&self) -> bool {
        self.role != "field" && self.row
    }
}

fn painted(kind: &NodeKind) -> Option<f32> {
    match kind {
        NodeKind::Panel { quad, .. } | NodeKind::Quad(quad) => Some(quad.radius),
        _ => None,
    }
}

/// A box that shows itself: a fill or an edge.
fn boxed(kind: &NodeKind) -> Option<f32> {
    match kind {
        NodeKind::Panel { quad, .. } | NodeKind::Quad(quad) if quad.fill.3 > 0 || (quad.border_width > 0. && quad.border_color.3 > 0) => {
            Some(quad.radius)
        }
        _ => None,
    }
}

fn same(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() < 0.6 && (a.y - b.y).abs() < 0.6 && (a.width - b.width).abs() < 0.6 && (a.height - b.height).abs() < 0.6
}

fn inside(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x - 0.5
        && inner.y >= outer.y - 0.5
        && inner.x + inner.width <= outer.x + outer.width + 0.5
        && inner.y + inner.height <= outer.y + outer.height + 0.5
}

/// The words a node shows, their size, and whether it shows any.
fn lettering(scene: &Scene, node: NodeId) -> (Option<f32>, bool) {
    let mut font = None;
    let mut words = false;
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        match scene.kind(n) {
            NodeKind::Text { text, font_size, .. } if !text.trim().is_empty() && zgx_script::driver::shows(scene, n) => {
                font.get_or_insert(*font_size);
                words = true;
            }
            NodeKind::RichText { .. } => words = true,
            _ => {}
        }
        stack.extend(scene.children(n).iter().rev());
    }
    (font, words)
}

/// Every clickable thing that shows inside `scope` (the whole view without
/// one), as big as a button gets; a text field as the box it is drawn in.
fn items(app: &mut TestApp, scope: Option<&str>, skip: &[&str]) -> Vec<Item> {
    let within = scope.map(|s| {
        let node = app.target(s).unwrap_or_else(|e| panic!("{e}\n{:?}", app.texts()));
        app.ui.scene.borrow().transformed_bounds(node)
    });
    let skipped: Vec<Rect> = skip
        .iter()
        .flat_map(|s| {
            let target = zgx_script::driver::parse(s).expect("a target");
            zgx_script::driver::find_all(&app.ui, &app.handle, &target).unwrap_or_default()
        })
        .map(|n| app.ui.scene.borrow().transformed_bounds(n))
        .collect();
    let scene = app.ui.scene.borrow();
    let semantics = app.ui.semantics.borrow();
    let window = scene.bounds(app.handle.node());
    let mut out: Vec<Item> = Vec::new();
    let mut fields: Vec<(NodeId, NodeId, Rect, Option<f32>)> = Vec::new();
    for (node, semantic) in semantics.iter() {
        let role = zgx_script::driver::semantic_role_name(semantic);
        if !matches!(role, "button" | "textbox" | "combobox" | "link" | "switch") {
            continue;
        }
        if !zgx_script::driver::shows(&scene, node) {
            continue;
        }
        // A link that is a stretch of a line of words (an agent or a file named in a message): it keeps to the line, not to a step.
        if role == "link"
            && scene.children(node).is_empty()
            && scene.ancestors(node).next().is_some_and(|p| scene.children(p).iter().any(|c| matches!(scene.kind(*c), NodeKind::RichText { .. })))
        {
            continue;
        }
        // Where it shows, at the size it is laid out at: a seat that grows while open or pointed at keeps its step.
        let shown = scene.transformed_bounds(node);
        let laid = scene.bounds(node);
        let at = Rect {
            x: shown.x + (shown.width - laid.width) / 2.,
            y: shown.y + (shown.height - laid.height) / 2.,
            width: laid.width,
            height: laid.height,
        };
        if at.width < 4. || at.height < 4. || !inside(window, at) {
            continue;
        }
        if within.is_some_and(|w| !inside(w, at)) || skipped.iter().any(|s| inside(*s, at)) {
            continue;
        }
        if role == "textbox" {
            // The box the field is drawn in: the nearest one with a fill or an edge.
            let found = std::iter::once(node).chain(scene.ancestors(node)).find_map(|n| boxed(scene.kind(n)).map(|r| (n, r)));
            if let Some((n, r)) = found {
                let b = scene.transformed_bounds(n);
                if b.height <= FIELD && inside(b, at) {
                    fields.push((n, node, b, Some(r)));
                }
            }
            continue;
        }
        if at.height > 48. || at.width > 360. {
            continue;
        }
        let mut radius = painted(scene.kind(node));
        if radius.is_none() {
            let mut stack = vec![node];
            while let Some(n) = stack.pop() {
                if same(scene.transformed_bounds(n), at) && let Some(r) = painted(scene.kind(n)) {
                    radius = Some(r);
                    break;
                }
                stack.extend(scene.children(n).iter().rev());
            }
        }
        let (font, words) = lettering(&scene, node);
        // What holds it: the nearest box wider than it.
        let holder = scene.ancestors(node).map(|n| scene.bounds(n).width).find(|w| *w > at.width + 2.).unwrap_or(window.width);
        let row = at.width > 120. && at.width >= holder * ROW;
        out.push(Item { node, role, label: semantic.label.clone(), at, radius, font, glyph: !words, row });
    }
    for (n, field, at, radius) in fields {
        let label = semantics.get(field).map(|s| s.label.clone()).unwrap_or_default();
        let (font, _) = lettering(&scene, field);
        // A field that is a button itself (it takes the click to its text): one thing.
        if let Some(it) = out.iter_mut().find(|i| same(i.at, at)) {
            it.role = "field";
            it.font = it.font.or(font);
            continue;
        }
        out.push(Item { node: n, role: "field", label, at, radius, font, glyph: false, row: false });
    }
    out.sort_by(|a, b| (a.at.y, a.at.x).partial_cmp(&(b.at.y, b.at.x)).unwrap());
    out
}

/// The smallest other thing `i` lies in, if any (a button in a field).
fn holder(items: &[Item], i: usize) -> Option<usize> {
    let a = items[i].at;
    (0..items.len())
        .filter(|&j| j != i && inside(items[j].at, a) && !same(items[j].at, a))
        .min_by(|&x, &y| (items[x].at.width * items[x].at.height).partial_cmp(&(items[y].at.width * items[y].at.height)).unwrap())
}

/// The nearest node holding both.
fn common(scene: &Scene, a: NodeId, b: NodeId) -> Option<NodeId> {
    let up: Vec<NodeId> = std::iter::once(a).chain(scene.ancestors(a)).collect();
    std::iter::once(b).chain(scene.ancestors(b)).find(|n| up.contains(n))
}

/// Whether `a` and `b` sit side by side on one line, in one part of the window.
fn beside(scene: &Scene, window: Rect, a: &Item, b: &Item) -> bool {
    let top = a.at.y.max(b.at.y);
    let bottom = (a.at.y + a.at.height).min(b.at.y + b.at.height);
    if bottom - top < a.at.height.min(b.at.height) * 0.5 {
        return false;
    }
    let gap = if a.at.x <= b.at.x { b.at.x - (a.at.x + a.at.width) } else { a.at.x - (b.at.x + b.at.width) };
    if !(-0.5..=NEAR).contains(&gap) {
        return false;
    }
    // The sidebar's row and the page's first button are near, but no line holds both.
    common(scene, a.node, b.node).is_some_and(|c| scene.transformed_bounds(c).width < window.width - 100.)
}

/// The things side by side, a group per line.
fn groups(app: &TestApp, items: &[Item]) -> Vec<Vec<Item>> {
    let scene = app.ui.scene.borrow();
    let window = scene.bounds(app.handle.node());
    let holders: Vec<Option<usize>> = (0..items.len()).map(|i| holder(items, i)).collect();
    let mut seen = vec![false; items.len()];
    let mut out = Vec::new();
    for start in 0..items.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut group = vec![start];
        let mut i = 0;
        while i < group.len() {
            for j in 0..items.len() {
                if !seen[j] && holders[j] == holders[group[i]] && beside(&scene, window, &items[group[i]], &items[j]) {
                    seen[j] = true;
                    group.push(j);
                }
            }
            i += 1;
        }
        if group.len() > 1 {
            let mut members: Vec<Item> = group.into_iter().map(|k| items[k].clone()).collect();
            members.sort_by(|a, b| a.at.x.partial_cmp(&b.at.x).unwrap());
            out.push(members);
        }
    }
    out
}

/// Bars whose parts float apart, some of them no buttons (a tally, what runs
/// next): each part that shows is as tall and as round as the rest, at the
/// bar's own step. The office's bar holds the page's main field: lg.
const BARS: &[(&str, f32)] = &[("#agents-office-bar", 40.)];

/// Each part of `bar` that shows, as the first box drawn in it: its place and its corner.
fn bar_parts(app: &TestApp, bar: &str) -> Option<Vec<(Rect, f32)>> {
    let target = zgx_script::driver::parse(bar).expect("a target");
    let found = zgx_script::driver::find_all(&app.ui, &app.handle, &target).unwrap_or_default();
    let node = *found.first()?;
    let scene = app.ui.scene.borrow();
    let mut parts = Vec::new();
    for &child in scene.children(node) {
        if !zgx_script::driver::shows(&scene, child) {
            continue;
        }
        let mut stack = vec![child];
        while let Some(n) = stack.pop() {
            let b = scene.bounds(n);
            if let Some(r) = boxed(scene.kind(n)).filter(|_| b.height > 4. && b.height <= FIELD && zgx_script::driver::shows(&scene, n)) {
                parts.push((b, r));
                break;
            }
            stack.extend(scene.children(n).iter().rev());
        }
    }
    Some(parts)
}

/// What is off the measure in `view`, and how many lines were measured.
fn faults(view: &str, app: &TestApp, items: &[Item]) -> (usize, Vec<String>) {
    let mut out = Vec::new();
    let lines = groups(app, items);
    let mut bars = 0;
    for &(bar, step) in BARS {
        let Some(parts) = bar_parts(app, bar) else { continue };
        bars += 1;
        let says: Vec<String> = parts.iter().map(|(b, r)| format!("{:.0}x{:.0} r{:.0}", b.width, b.height, r.min(b.height / 2.))).collect();
        let Some(&(first, corner)) = parts.first() else { continue };
        let even = parts.iter().all(|(b, r)| (b.height - first.height).abs() <= 0.5 && (r.min(b.height / 2.) - corner.min(first.height / 2.)).abs() <= 0.5);
        let stepped = (first.height - step).abs() < 0.5;
        let level = parts.iter().all(|(b, _)| (b.y + b.height - first.y - first.height).abs() <= 0.5);
        if !even || !stepped || !level {
            out.push(format!("{view}: {bar}'s parts differ in height, corner or line, or aren't {step}: {}", says.join(" | ")));
        }
    }
    for group in &lines {
        let says: Vec<String> = group.iter().map(Item::says).collect();
        let tall = group.iter().any(|i| (i.at.height - group[0].at.height).abs() > 0.5);
        // A corner past half the height draws as round as half the height.
        let radii: Vec<f32> = group.iter().filter(|i| !i.row()).filter_map(|i| i.radius.map(|r| r.min(i.at.height / 2.))).collect();
        let round = radii.iter().any(|r| (r - radii[0]).abs() > 0.5);
        let fonts: Vec<f32> = group.iter().filter(|i| !i.row()).filter_map(|i| i.font).collect();
        let lettered = fonts.iter().any(|f| (f - fonts[0]).abs() > 0.1);
        if tall || round || lettered {
            let what: Vec<&str> = [(tall, "heights"), (round, "radii"), (lettered, "letter sizes")].iter().filter(|(bad, _)| *bad).map(|(_, w)| *w).collect();
            out.push(format!("{view}: neighbours differ in {}: {}", what.join(", "), says.join(" | ")));
        }
    }
    for (i, item) in items.iter().enumerate() {
        if item.role == "field" || item.row() {
            continue;
        }
        if !STEPS.iter().any(|s| (item.at.height - s).abs() < 0.5) {
            out.push(format!("{view}: {} is {:.1} tall, no step", item.says(), item.at.height));
        }
        if item.glyph && item.role == "button" && (item.at.width - item.at.height).abs() > 0.5 {
            out.push(format!("{view}: icon button {} isn't square", item.says()));
        }
        // A button at the end of a field: as far from its top, its foot and its right edge.
        if let Some(h) = holder(items, i).filter(|&h| items[h].role == "field") {
            let f = items[h].at;
            let last = !items.iter().enumerate().any(|(j, o)| j != i && holder(items, j) == Some(h) && o.at.x > item.at.x);
            if last {
                let top = item.at.y - f.y;
                let foot = f.y + f.height - (item.at.y + item.at.height);
                let right = f.x + f.width - (item.at.x + item.at.width);
                if (top - foot).abs() > 0.5 || (top - right).abs() > 0.5 {
                    out.push(format!(
                        "{view}: {} sits in {} {top:.1} from its top, {foot:.1} from its foot, {right:.1} from its right",
                        item.says(),
                        items[h].says()
                    ));
                }
            }
        }
    }
    (lines.len() + bars, out)
}

/// One view: a fixture, a window, the commands, clicks (`^`) and hovers
/// (`*`) that open it, the part of it measured, and what is left out (a
/// picture's parts that take a click, not buttons).
struct View {
    name: &'static str,
    fixture: &'static str,
    size: (f32, f32),
    steps: &'static [&'static str],
    scope: Option<&'static str>,
    skip: &'static [&'static str],
}

const PAGE: (f32, f32) = (1440., 900.);
const AGENTS: &str = "agents_page_fixture.luau";
const TEAM: &str = "team_page_fixture.luau";
const DOCK: &str = "dock_fixture.luau";
/// The office's picture: the chief's plate on the glass takes a click, and is no button.
const SCENE: &[&str] = &[".office-plate"];

const fn view(name: &'static str, fixture: &'static str, steps: &'static [&'static str]) -> View {
    View { name, fixture, size: PAGE, steps, scope: None, skip: SCENE }
}

const VIEWS: &[View] = &[
    view("overview", AGENTS, &["agents_page.studio", "agents_page.open"]),
    view("office", AGENTS, &["agents_page.studio", "agents_page.studio_next", "agents_page.use_office", "agents_page.open"]),
    view("office, a card row pointed at", AGENTS, &["agents_page.studio", "agents_page.use_office", "agents_page.open", "*#agents-stage >> .office-card >> role:button \"Theo, Working\""]),
    view("office, no chief", AGENTS, &["agents_page.studio_no_chief", "agents_page.use_office", "agents_page.open"]),
    view("office, the chief answered", AGENTS, &["agents_page.studio_answered", "agents_page.use_office", "agents_page.open"]),
    View { name: "office, narrow", fixture: AGENTS, size: (960., 680.), steps: &["agents_page.studio", "agents_page.use_office", "agents_page.open", "^role:button \"Show Needs you\""], scope: None, skip: SCENE },
    view("needs", AGENTS, &["agents_page.studio", "agents_page.nav_page_needs"]),
    view("agent chat", AGENTS, &["agents_page.studio", "agents_page.nav_chat"]),
    view("agent tasks", AGENTS, &["agents_page.studio", "agents_page.nav_tasks"]),
    view("agent routines", AGENTS, &["agents_page.studio", "agents_page.nav_routines"]),
    view("agent profile", AGENTS, &["agents_page.studio", "agents_page.nav_profile"]),
    view("tasks", AGENTS, &["agents_page.studio", "agents_page.nav_page_tasks"]),
    view("devices", AGENTS, &["agents_page.studio", "agents_page.nav_page_devices"]),
    view("editor", AGENTS, &["agents_page.edit_scout"]),
    View { name: "new task", fixture: AGENTS, size: PAGE, steps: &["agents_page.studio", "agents_page.nav_profile", "^role:button \"New task\""], scope: Some("role:dialog"), skip: &[] },
    View { name: "delete", fixture: AGENTS, size: PAGE, steps: &["agents_page.studio", "agents_page.nav_profile", "^role:button \"More\"", "^role:menu >> role:button \"Delete\""], scope: Some("role:dialog"), skip: &[] },
    view("team agent", TEAM, &["team_page.admin", "team_page.agent.t-atlas"]),
    view("team chat", TEAM, &["team_page.admin", "team_page.chat.tc-q3"]),
    View { name: "dock", fixture: DOCK, size: (900., 760.), steps: &[], scope: None, skip: &[] },
    View { name: "dock, open", fixture: DOCK, size: (900., 760.), steps: &["dock_fixture.open"], scope: None, skip: &[] },
    View { name: "dock, approval", fixture: DOCK, size: (900., 760.), steps: &["dock_fixture.open_approval"], scope: None, skip: &[] },
    View { name: "dock, question", fixture: DOCK, size: (900., 760.), steps: &["dock_fixture.open_question"], scope: None, skip: &[] },
    View { name: "composer", fixture: "composer_chat_fixture.luau", size: (1000., 700.), steps: &[], scope: None, skip: &[] },
];

fn open(view: &View) -> TestApp {
    let mut app = mount(view.fixture, view.size.0, view.size.1);
    for step in view.steps {
        if let Some(target) = step.strip_prefix('^') {
            app.target(target).unwrap_or_else(|e| panic!("{}: {e}\n{}", view.name, app.tree()));
            app.click(target);
        } else if let Some(target) = step.strip_prefix('*') {
            app.target(target).unwrap_or_else(|e| panic!("{}: {e}\n{}", view.name, app.tree()));
            app.hover(target);
        } else {
            assert!(app.host.run_command(step), "{}: no command {step}", view.name);
        }
        app.frames(30);
        assert_eq!(app.error(), None, "{}: after {step}", view.name);
    }
    app.frames(30);
    app
}

fn measure(view: &View) -> (TestApp, Vec<Item>) {
    let mut app = open(view);
    let found = items(&mut app, view.scope, view.skip);
    (app, found)
}

/// What is off the measure in the views named.
fn check(names: &[&str]) {
    let mut bad = Vec::new();
    for name in names {
        let view = VIEWS.iter().find(|v| v.name == *name).unwrap_or_else(|| panic!("no view {name}"));
        let (app, found) = measure(view);
        assert!(!found.is_empty(), "{name}: nothing clickable shows");
        bad.extend(faults(name, &app, &found).1);
    }
    assert!(bad.is_empty(), "{} off the measure:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn the_office_bar_cards_and_column_keep_to_the_steps() {
    check(&["overview", "office", "office, a card row pointed at", "office, no chief", "office, the chief answered", "office, narrow"]);
}

#[test]
fn the_needs_page_keeps_to_the_steps() {
    check(&["needs"]);
}

#[test]
fn an_agents_head_and_its_tabs_keep_to_the_steps() {
    check(&["agent chat", "agent tasks", "agent routines", "agent profile"]);
}

#[test]
fn tasks_devices_and_the_editor_keep_to_the_steps() {
    check(&["tasks", "devices", "editor"]);
}

#[test]
fn the_agents_dialogs_keep_to_the_steps() {
    check(&["new task", "delete"]);
}

#[test]
fn a_team_agents_pages_keep_to_the_steps() {
    check(&["team agent", "team chat"]);
}

#[test]
fn the_dock_keeps_to_the_steps() {
    check(&["dock", "dock, open", "dock, approval", "dock, question"]);
}

#[test]
fn the_chats_field_keeps_to_the_steps() {
    check(&["composer"]);
}

/// On the Needs you page every card of the list is as wide as the rest, what
/// puts one away sits in it, and how it stands is the office's pill.
#[test]
fn the_needs_pages_cards_are_one_width_and_hold_their_buttons() {
    let view = VIEWS.iter().find(|v| v.name == "needs").unwrap();
    let mut app = open(view);
    let target = zgx_script::driver::parse(".agent-ask").unwrap();
    let cards = zgx_script::driver::find_all(&app.ui, &app.handle, &target).unwrap_or_default();
    assert!(cards.len() >= 3, "the fixture's three chats aren't cards:\n{}", app.tree());
    let widths: Vec<f32> = cards.iter().map(|&c| app.ui.scene.borrow().transformed_bounds(c).width).collect();
    assert!(widths.iter().all(|w| (w - widths[0]).abs() <= 0.5), "the cards differ in width: {widths:?}");
    let away = app.target("role:button \"Put away\"").unwrap_or_else(|e| panic!("{e}"));
    let at = app.ui.scene.borrow().transformed_bounds(away);
    assert!(
        cards.iter().any(|&c| inside(app.ui.scene.borrow().transformed_bounds(c), at)),
        "Put away at {at:?} lies outside every card"
    );
    assert!((at.height - 28.).abs() < 0.5, "Put away is {} tall, not sm", at.height);
    for words in ["Needs you", "Failed", "Done"] {
        assert!(app.find(&format!(".agent-ask >> .office-pill >> \"{words}\"")).is_some(), "no pill saying {words}:\n{:?}", app.texts());
    }
    // Putting one away from inside its card doesn't open the card too: the page stays.
    app.click("role:button \"Put away\"");
    app.frames(20);
    assert_eq!(app.error(), None);
    // Opening a card goes to its chat (`route.open_session`); the page is still Needs you.
    assert!(app.find("#needs-page >> #agents-inbox").is_some(), "Put away opened its card:\n{}", app.tree());
}

/// The same action is one size wherever it shows: its height, corner and letters.
#[test]
fn one_action_is_one_size_everywhere() {
    const ACTIONS: [&str; 9] = ["Approve", "Decline", "Review", "Put away", "Open chat", "Call", "New task", "Hire", "New agent"];
    // Send: a word and an arrow in the office's field, a round arrow in the dock's and the chat's; as tall in all three.
    const SEND: [&str; 3] = ["Send", "Send message", "Send answer"];
    let mut seen: Vec<(&str, &str, Item)> = Vec::new();
    let mut sends: Vec<(&str, Item)> = Vec::new();
    for view in VIEWS {
        let (_, found) = measure(view);
        for item in found {
            if item.role == "button" && SEND.contains(&item.label.as_str()) {
                sends.push((view.name, item.clone()));
            }
            if let Some(action) = ACTIONS.iter().find(|a| item.label == **a) {
                seen.push((action, view.name, item));
            }
        }
    }
    let mut bad = Vec::new();
    for place in ["overview", "office", "dock, open", "composer"] {
        if !sends.iter().any(|(v, _)| *v == place) {
            bad.push(format!("Send: none measured in {place}"));
        }
    }
    if let Some((first_view, first)) = sends.first() {
        for (view, item) in &sends[1..] {
            if (item.at.height - first.at.height).abs() > 0.5 {
                bad.push(format!("Send: {} in {first_view}, {} in {view}", first.says(), item.says()));
            }
        }
    }
    for action in ACTIONS {
        let all: Vec<&(&str, &str, Item)> = seen.iter().filter(|(a, ..)| *a == action).collect();
        let Some((_, first_view, first)) = all.first() else { continue };
        for (_, view, item) in &all[1..] {
            let differs = (item.at.height - first.at.height).abs() > 0.5
                || item.radius.zip(first.radius).is_some_and(|(a, b)| (a.min(item.at.height / 2.) - b.min(first.at.height / 2.)).abs() > 0.5)
                || item.font.zip(first.font).is_some_and(|(a, b)| (a - b).abs() > 0.1)
                || item.glyph != first.glyph;
            if differs {
                bad.push(format!("{action}: {} in {first_view}, {} in {view}", first.says(), item.says()));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Every view's things and lines, written out (`BUTTON_SIZES_OUT=<file>`).
#[test]
fn inventory() {
    let Ok(path) = std::env::var("BUTTON_SIZES_OUT") else { return };
    let mut report = String::new();
    let mut total = 0;
    let mut faulty = 0;
    for view in VIEWS {
        let Ok((app, found)) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| measure(view))) else {
            report.push_str(&format!("\n== {}: didn't open\n", view.name));
            continue;
        };
        report.push_str(&format!("\n== {} ({} things)\n", view.name, found.len()));
        for item in &found {
            report.push_str(&format!("  {} at {:.0},{:.0}\n", item.says(), item.at.x, item.at.y));
        }
        for group in groups(&app, &found) {
            report.push_str(&format!("  LINE: {}\n", group.iter().map(Item::says).collect::<Vec<_>>().join(" | ")));
        }
        for &(bar, _) in BARS {
            if let Some(parts) = bar_parts(&app, bar) {
                let says: Vec<String> = parts.iter().map(|(b, r)| format!("{:.0}x{:.0} r{:.0} at {:.0},{:.0}", b.width, b.height, r, b.x, b.y)).collect();
                report.push_str(&format!("  BAR {bar}: {}\n", says.join(" | ")));
            }
        }
        let (n, bad) = faults(view.name, &app, &found);
        total += n;
        faulty += bad.len();
        for line in bad {
            report.push_str(&format!("  FAULT {line}\n"));
        }
    }
    report.push_str(&format!("\n{total} lines measured, {faulty} faults\n"));
    std::fs::write(path, &report).unwrap();
}
