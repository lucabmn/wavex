//! What Activity and usage costs with a large ledger: the host's report (the
//! engine's rows through `report` and into script values), the page's first
//! frames, a quiet refresh and scrolling. `usage_cost` is a benchmark, run on
//! its own:
//!
//! ```sh
//! ZGX_PROFILE=1 USAGE_TURNS=20000 USAGE_LANES=24 cargo xwin test --bin wavex-zgx \
//!   --target x86_64-pc-windows-msvc usage_cost -- --ignored --nocapture
//! ```
//!
//! `usage_quiet_refresh_keeps_the_page` holds what the benchmark found: a
//! quiet refresh with the same figures builds none of the page again.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use chrono::{Local, Utc};
use serde_json::{Value as Json, json};
use zgx_script::{ScriptHost, Value, testing::TestApp};

use super::{Period, compact_of, report};
use crate::{auth::text, plugins::json_value};

const W: f32 = 1400.;
const H: f32 = 900.;
const DAY: i64 = 86_400_000;

fn ui_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui")
}

fn env(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// A ledger as the engine answers it: `turns` turns in each of the last two
/// thirty days, over `lanes` lanes (agents, then providers) and `chats` chats.
fn ledger(now: i64, turns: usize, lanes: usize, chats: usize) -> Vec<Json> {
    let mut seed: u64 = 7;
    let mut rand = move || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as f64 / (1u64 << 31) as f64
    };
    let harnesses = ["claude-code", "codex", "opencode"];
    let mut rows = Vec::with_capacity(turns * 2);
    for _ in 0..turns * 2 {
        let start = now - 60 * DAY + (rand() * (60 * DAY) as f64) as i64;
        let end = (start + 5_000 + (rand() * 900_000.) as i64).min(now);
        let lane = (rand() * lanes as f64) as usize;
        let agent = (lane + 3 < lanes.max(3)).then(|| format!("agent-{lane}"));
        let harness = harnesses[lane % 3];
        let chat = (rand() * chats as f64) as usize;
        let tracked = rand() > 0.1;
        rows.push(json!({
            "chat": format!("chat-{chat}"), "agent": agent, "harness": harness,
            "model": format!("{harness}-model-{}", (rand() * 3.) as usize), "provider": null,
            "account": format!("account-{harness}-{}", lane % 2), "label": format!("Account {}", lane % 2),
            "start": start, "end": end, "outcome": "completed",
            "input": if tracked { json!((rand() * 80_000.) as u64) } else { Json::Null },
            "output": if tracked { json!((rand() * 4_000.) as u64) } else { Json::Null },
            "title": format!("Chat number {chat}"), "agent_name": agent.as_ref().map(|_| format!("Agent {lane}")),
        }));
    }
    rows.sort_by_key(|r| r["start"].as_i64());
    rows
}

#[derive(Default)]
struct Host {
    query: Duration,
    wire: Duration,
    report: Duration,
    values: Duration,
    rows: usize,
    calls: usize,
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::new(Host::default());
    // With `USAGE_GPU=1`: the app's fonts set the text, and each frame is drawn.
    static GPU: RefCell<Option<zgx_gpu::GpuRenderer>> = const { RefCell::new(None) };
    static DRAWN: RefCell<Duration> = const { RefCell::new(Duration::ZERO) };
    // With `USAGE_FRAMES=1`: each frame that drew, while this is on.
    static VERBOSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The report the host makes of the ledger, as `usage.report` makes it, with
/// what each step took.
fn answer(rows: &[Json], range: &str, day: Option<&str>) -> Value {
    let now = Utc::now().timestamp_millis();
    let period = Period::new(range, day, now, &Local).expect("a period");
    let t = Instant::now();
    // The engine's query: the range and the one before it, and the map's day.
    let picked: Vec<Json> = rows
        .iter()
        .filter(|r| {
            let (s, e) = (r["start"].as_i64().unwrap(), r["end"].as_i64().unwrap());
            (e >= period.previous && s < period.end) || (e >= period.map_start && s < period.map_end)
        })
        .cloned()
        .collect();
    let n = picked.len();
    let query = t.elapsed();
    // Over the wire: the engine writes it (as the host asks it, compact, unless `USAGE_WIRE=objects`), the host reads it.
    let sent = if std::env::var("USAGE_WIRE").as_deref() == Ok("objects") {
        json!({ "rows": picked, "tracked_since": null })
    } else {
        compact_of(&picked)
    };
    let t = Instant::now();
    let wire = serde_json::to_vec(&sent).unwrap();
    let data: Json = serde_json::from_slice(&wire).unwrap();
    let wire = t.elapsed();
    let t = Instant::now();
    let result = report(period, &data, |ms| chrono::DateTime::from_timestamp_millis(ms).unwrap().with_timezone(&Local).naive_local());
    let made = t.elapsed();
    let t = Instant::now();
    let value = json_value(&result);
    let values = t.elapsed();
    HOST.with(|h| {
        let mut h = h.borrow_mut();
        h.query += query;
        h.wire += wire;
        h.report += made;
        h.values += values;
        h.rows = n;
        h.calls += 1;
    });
    value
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
    names.remove("usage.report");
    names
}

fn mount(rows: Rc<Vec<Json>>) -> TestApp {
    let path = ui_dir().join("usage_bench_fixture.luau");
    let app = TestApp::new(move |runtime| {
        let host = crate::plugins::lend_design_system(ScriptHost::new(runtime, path.clone()), &path);
        host.shared("zgx.window.size", zgx_script::window_size_value(W, H));
        for name in actions() {
            host.action(name.clone(), |_| {});
            host.async_action(name, |_| async { Ok(Value::Nil) });
        }
        let rows = rows.clone();
        host.async_action("usage.report", move |args| {
            let arg = |key| args.field(key).map(text).filter(|v| !v.is_empty());
            let range = arg("range").unwrap_or_else(|| "week".into());
            let value = answer(&rows, &range, arg("day").as_deref());
            async move { Ok(value) }
        });
        host
    });
    assert_eq!(app.error(), None);
    app.ui.scene.borrow_mut().resize(W, H);
    if std::env::var_os("USAGE_GPU").is_some() {
        let mut gpu = zgx_gpu::GpuRenderer::new((W * 2.) as u32, (H * 2.) as u32).expect("a GPU");
        gpu.set_scale_factor(2.);
        // As a window does: a scroll moves what was drawn and paints what came in.
        gpu.debug_allow_scroll_copies();
        for font in crate::fonts() {
            font.expect("the app's fonts").install(&mut gpu.text_system().borrow_mut());
        }
        gpu.install_text(&mut app.ui.scene.borrow_mut());
        app.ui.refresh_text_geometry();
        GPU.with(|g| *g.borrow_mut() = Some(gpu));
    }
    for _ in 0..30 {
        frame(&app);
    }
    app
}

/// With `USAGE_DAMAGE=1`: what a still page repaints, frame by frame, as the
/// smallest nodes under each repainted rectangle.
fn show_damage(app: &TestApp, frames: usize) {
    if std::env::var_os("USAGE_DAMAGE").is_none() {
        return;
    }
    if let Ok(out) = std::env::var("USAGE_TREE") {
        let options = zgx_script::driver::TreeOptions { budget: 200_000, ..Default::default() };
        let (lines, hidden) = zgx_script::driver::tree_lines(&app.ui, &app.handle, None, &options);
        std::fs::write(out, zgx_script::driver::tree_lines_text(&lines, hidden)).unwrap();
    }
    for f in 0..frames {
        let wanted = app.clock.wants_frame();
        app.frame();
        let report = app.ui.scene.borrow_mut().flush();
        let scene = app.ui.scene.borrow();
        println!("  still frame {f}: wanted {wanted}, {} rects", report.damage.len());
        for r in report.damage.iter().take(6) {
            let mut best: Vec<(f32, String)> = Vec::new();
            let mut stack = vec![scene.root()];
            while let Some(id) = stack.pop() {
                let b = scene.bounds(id);
                let inside = b.x <= r.x + r.width && r.x <= b.x + b.width && b.y <= r.y + r.height && r.y <= b.y + b.height;
                if !inside {
                    continue;
                }
                let kind: String = format!("{:?}", scene.kind(id)).chars().take(60).collect();
                best.push((b.width * b.height, format!("#{} {kind} {:.0},{:.0} {:.0}x{:.0}", id.number(), b.x, b.y, b.width, b.height)));
                stack.extend(scene.children(id).iter().copied());
            }
            best.sort_by(|a, b| a.0.total_cmp(&b.0));
            println!("    rect {:.1},{:.1} {:.1}x{:.1}: {:?}", r.x, r.y, r.width, r.height, best.iter().take(3).map(|b| &b.1).collect::<Vec<_>>());
        }
    }
}

/// What drawing took since last asked.
fn drawn() -> f64 {
    DRAWN.with(|d| ms(std::mem::take(&mut *d.borrow_mut())))
}

/// One frame and what it took, by the wall clock.
fn frame(app: &TestApp) -> Duration {
    let t = Instant::now();
    app.frame();
    let report = app.ui.scene.borrow_mut().flush();
    let script = t.elapsed();
    let mut draw = Duration::ZERO;
    let mut stats = String::new();
    if !report.damage.is_empty() {
        GPU.with(|g| {
            if let Some(gpu) = g.borrow_mut().as_mut() {
                let d = Instant::now();
                let s = gpu.render(&app.ui.scene.borrow(), &report.damage).expect("a frame drawn");
                draw = d.elapsed();
                stats = format!("draws {} passes {} quads {} shaped {} glyphs {} svgs {} canvases {} px {} layers {} backdrops {}",
                    s.draw_calls, s.render_passes, s.instances, s.shaped_nodes, s.glyph_uploads, s.svg_rasterizations,
                    s.canvas_rasterizations, s.damaged_pixels, s.layer_repaints, s.backdrop_copies);
                DRAWN.with(|x| *x.borrow_mut() += draw);
            }
        });
        if VERBOSE.get() && std::env::var_os("USAGE_FRAMES").is_some() {
            let area: f32 = report.damage.iter().map(|r| r.width * r.height).sum();
            println!("    frame: script+layout {:.1} ms, draw {:.1} ms, {} rects, {:.0}% of the window; {stats}", ms(script), ms(draw), report.damage.len(), area / (W * H) * 100.);
        }
    }
    t.elapsed()
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

fn phases() -> String {
    zgx::profile::take()
        .into_iter()
        .filter(|(_, _, t)| !t.is_zero())
        .map(|(p, _, t)| format!("{p:?} {:.1}", ms(t)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn nodes(app: &TestApp) -> usize {
    app.ui.scene.borrow().len()
}

/// The ids of the page's sections, to tell what a refresh built again.
const PARTS: [&str; 8] = [
    "#usage-head",
    "#usage-limits",
    "#usage-numbers",
    "#usage-map-grid",
    "#usage-rhythm",
    "#usage-tokens",
    "#usage-by-table",
    "#usage-chats-table",
];

fn ids(app: &mut TestApp) -> Vec<Option<String>> {
    PARTS.iter().map(|p| app.find(p).map(|n| format!("{n:?}"))).collect()
}

fn rebuilt(before: &[Option<String>], after: &[Option<String>]) -> Vec<&'static str> {
    PARTS.iter().zip(before.iter().zip(after)).filter(|(_, (a, b))| a != b).map(|(p, _)| *p).collect()
}

fn host_line(what: &str) {
    HOST.with(|h| {
        let mut h = h.borrow_mut();
        if h.calls > 0 {
            let n = h.calls as f64;
            println!(
                "  host {what}: {} calls, {} rows; per call query {:.1} ms, wire {:.1} ms, report {:.1} ms, values {:.1} ms",
                h.calls,
                h.rows,
                ms(h.query) / n,
                ms(h.wire) / n,
                ms(h.report) / n,
                ms(h.values) / n
            );
        }
        *h = Host::default();
    });
}

/// Frames until nothing more is asked of them, at most `max`: their count,
/// the slowest and the sum.
fn until_still(app: &TestApp, max: usize) -> (usize, Duration, Duration) {
    let (mut n, mut worst, mut sum) = (0, Duration::ZERO, Duration::ZERO);
    let mut quiet = 0;
    while n < max && quiet < 5 {
        let wanted = app.clock.wants_frame();
        let d = frame(app);
        n += 1;
        worst = worst.max(d);
        sum += d;
        quiet = if wanted { 0 } else { quiet + 1 };
    }
    (n, worst, sum)
}

#[test]
#[ignore = "a benchmark: run it on its own, as the doc above says"]
fn usage_cost() {
    let turns = env("USAGE_TURNS", 20_000);
    let lanes = env("USAGE_LANES", 24);
    let chats = env("USAGE_CHATS", 400);
    let now = Utc::now().timestamp_millis();
    let rows = Rc::new(ledger(now, turns, lanes, chats));
    println!("usage_cost: {turns} turns a month over {lanes} lanes and {chats} chats");

    // The host alone, every range.
    for range in ["day", "week", "month"] {
        for _ in 0..3 {
            let _ = answer(&rows, range, None);
        }
        host_line(range);
    }

    let mut app = mount(rows.clone());
    let _ = phases();
    let _ = drawn();
    let base = nodes(&app);
    let range = std::env::var("USAGE_RANGE").unwrap_or_else(|_| "month".into());
    if let Some(v) = app.host.states().into_iter().find(|(k, _)| k.ends_with("usage_range")).map(|(_, v)| v) {
        println!("  range was {}", v.to_json());
    }

    VERBOSE.set(true);
    for visit in 1..=2 {
        // Open the page: its first frame, then until the report shows.
        let t = Instant::now();
        assert!(app.host.run_command("usage.open"));
        let first = frame(&app);
        let page = app.find("#usage-page").is_some();
        let mut to_data = first;
        let mut n = 1;
        while app.find("#usage-map-grid").is_none() && app.find("#usage-map-empty").is_none() && n < 120 {
            to_data += frame(&app);
            n += 1;
        }
        let wall_data = t.elapsed();
        let (more, worst, rest) = until_still(&app, 240);
        println!(
            "visit {visit}: first frame {:.1} ms (page shown: {page}); report shown after {n} frames, {:.1} ms in frames ({:.1} ms wall); then {more} frames to still, worst {:.1} ms, {:.1} ms in all; {} nodes on the page",
            ms(first),
            ms(to_data),
            ms(wall_data),
            ms(worst),
            ms(rest),
            nodes(&app) - base
        );
        println!("  phases: {}; drawing {:.1} ms", phases(), drawn());
        host_line("open");
        if visit == 1 && range != "week" {
            // The range the person keeps: switch to it and measure that.
            let t = Instant::now();
            app.click(&format!("#usage-range-{range}"));
            let (n, worst, sum) = until_still(&app, 240);
            println!("  to {range}: {n} frames, worst {:.1} ms, {:.1} ms in frames ({:.1} ms wall), {} nodes", ms(worst), ms(sum), ms(t.elapsed()), nodes(&app) - base);
            println!("  phases: {}; drawing {:.1} ms", phases(), drawn());
            host_line(&range);
        }
        // Leave it, and come back.
        if visit == 1 {
            app.click("#sidebar-usage");
            let (n, worst, _) = until_still(&app, 240);
            println!("  left: {n} frames, worst {:.1} ms", ms(worst));
            let _ = phases();
            host_line("leave");
        }
    }

    VERBOSE.set(false);
    show_damage(&app, 4);
    // A quiet refresh with the same ledger, as each minute makes.
    for what in ["bench.quiet", "bench.clock"] {
        let before = ids(&mut app);
        let count = nodes(&app);
        assert!(app.host.run_command(what));
        let (n, worst, sum) = until_still(&app, 240);
        let after = ids(&mut app);
        println!(
            "{what}: {n} frames, worst {:.1} ms, {:.1} ms in all; nodes {} -> {}; built again: {:?}",
            ms(worst),
            ms(sum),
            count,
            nodes(&app),
            rebuilt(&before, &after)
        );
        println!("  phases: {}; drawing {:.1} ms", phases(), drawn());
        host_line(what);
    }

    // A minute of the page left open: its half-minute ticks and its quiet refresh.
    let before = ids(&mut app);
    let t = Instant::now();
    let mut worst = Duration::ZERO;
    for _ in 0..3600 {
        worst = worst.max(frame(&app));
    }
    println!("a minute open: {:.1} ms in all, worst frame {:.1} ms; built again: {:?}", ms(t.elapsed()), ms(worst), rebuilt(&before, &ids(&mut app)));
    println!("  phases: {}; drawing {:.1} ms", phases(), drawn());
    host_line("minute");

    // Scrolling down the page and back.
    VERBOSE.set(true);
    let mut times = Vec::new();
    for dy in std::iter::repeat_n(60., 40).chain(std::iter::repeat_n(-60., 40)) {
        let t = Instant::now();
        app.scroll("#usage-scroll", dy);
        frame(&app);
        times.push(t.elapsed());
    }
    times.sort();
    println!(
        "scroll: {} steps, median {:.2} ms, p95 {:.2} ms, worst {:.2} ms",
        times.len(),
        ms(times[times.len() / 2]),
        ms(times[times.len() * 95 / 100]),
        ms(*times.last().unwrap())
    );
    println!("  phases: {}; drawing {:.1} ms", phases(), drawn());
    assert_eq!(app.error(), None);
}

/// A quiet refresh of the same ledger builds none of the page again (the
/// period before slides with the clock, so the totals change: their numbers
/// follow in place); and the page left and opened again builds its map once,
/// for the width it had, not for none and then again.
#[test]
fn usage_quiet_refresh_keeps_the_page() {
    let now = Utc::now().timestamp_millis();
    let mut rows = ledger(now, 1_500, 6, 40);
    // A turn across where the week before starts: its time in that week moves with every refresh.
    let mut long = rows[0].clone();
    long["start"] = json!(now - 20 * DAY);
    long["end"] = json!(now - DAY);
    rows.push(long);
    let mut app = mount(Rc::new(rows));
    assert!(app.host.run_command("usage.open"));
    app.frames(30);
    let before = ids(&mut app);
    for (part, id) in PARTS.iter().zip(&before) {
        assert!(id.is_some(), "{part} isn't showing:\n{}", app.tree());
    }
    let numbers = app.text("#usage-number-active");
    for what in ["bench.quiet", "bench.clock", "bench.quiet"] {
        assert!(app.host.run_command(what));
        app.frames(30);
        assert_eq!(rebuilt(&before, &ids(&mut app)), Vec::<&str>::new(), "after {what}");
    }
    assert_eq!(app.text("#usage-number-active"), numbers);
    app.click("#sidebar-usage");
    app.frames(30);
    assert!(app.find("#usage-page").is_none());
    assert!(app.host.run_command("usage.open"));
    app.frame();
    let map = app.find("#usage-map-grid").map(|n| format!("{n:?}"));
    assert!(map.is_some(), "the map isn't there in the page's first frame:\n{}", app.tree());
    app.frames(30);
    assert_eq!(app.find("#usage-map-grid").map(|n| format!("{n:?}")), map, "the map was built again");
    assert_eq!(app.error(), None);
}
