//! Boxes in the app itself against an engine that really runs them: the shell, its screens and the Rust behind them,
//! with no window. It takes an engine made for tests, whose `mock` agent answers; it is never run by `cargo test`
//! alone. `WAVEX_LIVE_BOXES` is a folder of the test's own, for its pictures and everything the app writes.
//! `WAVEX_LIVE_KEEPER`, `<id>|<name>`, is another test engine of the same person: the Boxes are then that computer's,
//! and everything is asked of the first one.
//!
//! What has no window stays out: the terminal's own drawing (its command is run as the terminal would run it, and
//! typed into), the dock, dictation, voice, what looks at the screen, and plugins.
use std::{
    cell::{Cell, RefCell},
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    rc::Rc,
    time::{Duration, Instant},
};

use serde_json::{Value as Json, json};
use zgx::{
    input::{InputEvent, Modifiers, PointerButton},
    platform::PlatformService,
};
use zgx_script::{ScriptHost, Value, testing::TestApp};

use crate::engine;

const SIZE: (f32, f32) = (1280., 860.);
const LOST: &str = "the engine's connection ended during the run";
const ANSWER: &str = "Mock harness reporting in";
/// What this run calls the project action it adds, and deletes again.
const ACTION: &str = "Live check";
/// A Box's first start, with nothing of it prepared.
const FIRST_START: u64 = 6 * 60;

fn env(key: &str) -> String {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| panic!("{key} isn't set"))
}

/// The other computer that keeps this run's Boxes, by its id and its name.
fn keeper() -> Option<(String, String)> {
    let said = std::env::var("WAVEX_LIVE_KEEPER").ok().filter(|v| !v.trim().is_empty())?;
    let (id, name) = said.split_once('|').expect("WAVEX_LIVE_KEEPER is <id>|<name>");
    Some((id.to_owned(), name.to_owned()))
}

/// `params` for the computer that keeps the Boxes.
fn to_keeper(mut params: Json) -> Json {
    if let Some((id, _)) = keeper() {
        params["targetDeviceId"] = Json::from(id);
    }
    params
}

/// What the interface calls that computer.
fn there() -> String {
    keeper().map_or_else(|| "this computer".into(), |(_, name)| name)
}

/// The folder this run may write to. Panics where the engine, or anything the app keeps, could be a person's.
fn own_folder() -> PathBuf {
    let out = PathBuf::from(env("WAVEX_LIVE_BOXES"));
    assert!(out.is_absolute(), "WAVEX_LIVE_BOXES is a whole path");
    let port: u16 = env("WAVEX_ZGX_ENGINE_PORT").parse().expect("a port");
    assert!(![27754, 27755, 27654, 27871].contains(&port), "port {port} is the app's own");
    assert_eq!(env("WAVEX_ZGX_ENGINE_SPAWN"), "0", "an engine is never started from here");
    assert!(std::env::var_os("WAVEX_ZGX_ENGINE_PRODUCTION").is_none());
    let edge = env("WAVEX_ZGX_EDGE");
    assert!(edge.starts_with("http://127.0.0.1:"), "{edge} isn't on this computer");
    let data = PathBuf::from(env("WAVEX_ZGX_ENGINE_DATA"));
    assert!(data.join("ipc-token").is_file(), "no engine's data in {}", data.display());
    let project = PathBuf::from(env("WAVEX_LIVE_PROJECT"));
    let (beside, at) = (project.parent().and_then(Path::parent), data.parent());
    // Another computer's project lies beside that one's data, in the same folder of test engines.
    let ours = if keeper().is_some() { beside.and_then(Path::parent) == at.and_then(Path::parent) } else { beside == at };
    assert!(project.join(".git").is_dir() && ours, "{} isn't beside the engine's data", project.display());
    for key in ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "TEMP", "TMP"] {
        let at = PathBuf::from(env(key));
        assert!(at.starts_with(&out), "{key} isn't in the test's folder: {}", at.display());
    }
    out
}

type Work = std::pin::Pin<Box<dyn std::future::Future<Output = ()>>>;

/// What the window would run the engine's work on: kept until the app is mounted.
#[derive(Clone, Default)]
struct Tasks {
    early: Rc<RefCell<Vec<Work>>>,
    on: Rc<RefCell<Option<zgx::task::LocalSpawner>>>,
}

impl Tasks {
    fn run(&self, work: Work) {
        match &*self.on.borrow() {
            Some(on) => {
                if let Some(handle) = on.spawn_scoped(work) {
                    std::mem::forget(handle);
                }
            }
            None => self.early.borrow_mut().push(work),
        }
    }

    fn begin(&self, app: &TestApp) {
        *self.on.borrow_mut() = Some(app.executor.borrow().spawner());
        for work in self.early.take() {
            self.run(work);
        }
    }
}

/// The main window's host as `main.rs` makes it, without what needs the window itself.
fn host(runtime: &zgx::reactive::Runtime) -> ScriptHost {
    let entry = crate::ui_dir().join("app.luau");
    let host = crate::plugins::lend_design_system(
        ScriptHost::new(runtime, entry.clone()).app_id(crate::APP_ID).large_heap_goal(150).limits(crate::script_limits()),
        &entry,
    );
    zgx_run::install_fetcher(&host);
    host.window_size(runtime.signal(SIZE));
    host.shared("platform", std::env::consts::OS);
    host.shared("window", "main");
    host.shared("toast_floor", 16.);
    host.shared("selection", Value::Nil);
    host.shared("looks_up", false);
    for name in ["read_selection", "clear_selection", "copy_selection", "look_up_selection", "select_all", "appearance", "close"] {
        host.action(name, |_| {});
    }
    crate::math::install(&host);
    crate::mermaid::install(&host);
    crate::haptics::install(&host);
    crate::auth::register(&host);
    crate::agents::install(&host);
    crate::mcp::install(&host);
    crate::roster::install(&host);
    crate::team::install(&host);
    crate::integrations::install(&host);
    crate::acp_registry::register(&host);
    crate::github::register(&host);
    crate::boxes::install(&host);
    crate::cloud::register(&host);
    crate::usage::install(&host);
    crate::sessions::register(&host);
    crate::updates::install(&host);
    crate::projects::install(&host);
    crate::skill_sync::install(&host);
    crate::files::register(&host);
    crate::completion::install(&host);
    crate::tool_details::install(&host);
    crate::terminal::register(&host);
    crate::session_home::install(&host);
    crate::engine_update::register(&host);
    crate::chat::register(runtime, &host);
    crate::visuals::register(&host);
    crate::settings::register(&host);
    crate::fonts::install(&host);
    crate::links::install(&host);
    crate::autostart::install(&host);
    crate::themes::register(&host);
    crate::favicons::install(&host);
    crate::previews::install(&host);
    crate::device_ports::install(&host);
    crate::box_web::install(&host);
    host
}

struct Live {
    app: TestApp,
    out: PathBuf,
    opened: Rc<RefCell<Vec<String>>>,
    started: Instant,
    step: Cell<usize>,
    said: Vec<(String, Result<String, String>)>,
    /// The chats this run made. Others may be at work on the same engine, so nothing else is touched.
    mine: Vec<String>,
    shells: Vec<Child>,
    /// The one connection this run has. The app would dial again, and what it then sees is another engine's life.
    link: Option<engine::rpc::Rpc>,
}

impl Live {
    fn new(out: PathBuf) -> Self {
        let tasks = Tasks::default();
        let on = tasks.clone();
        engine::keep_without_window(move |work| on.run(work));
        let opened: Rc<RefCell<Vec<String>>> = Rc::default();
        let urls = opened.clone();
        let app = TestApp::with_desktop(move |runtime| {
            let host = host(runtime);
            host.action("open_url", move |url| urls.borrow_mut().push(crate::auth::text(&url)));
            host
        });
        tasks.begin(&app);
        let desktop = app.desktop.clone().map(|desktop| PlatformService(desktop));
        let platform = Rc::new(RefCell::new(desktop));
        crate::editor_menu::install(&app.host, app.ui.downgrade(), platform.clone());
        crate::images::install(&app.host, platform.clone());
        crate::pasted::install(&app.host, platform);
        app.ui.scene.borrow_mut().resize(SIZE.0, SIZE.1);
        Self { app, out, opened, started: Instant::now(), step: Cell::new(0), said: Vec::new(), mine: Vec::new(), shells: Vec::new(), link: None }
    }

    /// Panics once the connection the run began with has ended: what the app still shows proves nothing then.
    fn engine_is_there(&self) {
        if let Some(link) = &self.link {
            assert!(!link.is_closed(), "{LOST}");
        }
    }

    /// `seconds` of the app running, as long as they are.
    fn run(&mut self, seconds: f64) {
        let until = Instant::now() + Duration::from_secs_f64(seconds);
        while Instant::now() < until {
            self.engine_is_there();
            self.app.frame();
            std::thread::sleep(Duration::from_millis(12));
        }
    }

    fn until(&mut self, seconds: u64, what: &str, mut done: impl FnMut(&mut TestApp) -> bool) -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(seconds);
        loop {
            for _ in 0..6 {
                self.app.frame();
                std::thread::sleep(Duration::from_millis(12));
            }
            self.engine_is_there();
            if done(&mut self.app) {
                return Ok(());
            }
            if Instant::now() >= end {
                return Err(format!("{what}: not within {seconds} s"));
            }
        }
    }

    fn has(&mut self, words: &str) -> bool {
        self.app.texts().iter().any(|t| t.contains(words))
    }

    fn see(&mut self, seconds: u64, words: &str) -> Result<(), String> {
        self.until(seconds, &format!("“{words}”"), |app| app.texts().iter().any(|t| t.contains(words)))
    }

    fn press(&mut self, target: &str) -> Result<(), String> {
        self.until(10, target, |app| app.target(target).is_ok())?;
        self.app.click(target);
        self.run(0.5);
        Ok(())
    }

    /// What the engine answers, asked over the app's own connection.
    fn ask(&mut self, method: &'static str, params: Json) -> Result<Json, String> {
        let answer: Rc<RefCell<Option<Result<Json, String>>>> = Rc::default();
        let to = answer.clone();
        engine::get().spawn(async move {
            let said = engine::get().call(method, params).await;
            *to.borrow_mut() = Some(said);
        });
        self.until(90, method, |_| answer.borrow().is_some())?;
        answer.take().expect("an answer")
    }

    /// The first item a watch says.
    fn look(&mut self, method: &'static str, params: Json) -> Result<Json, String> {
        let first: Rc<RefCell<Option<Json>>> = Rc::default();
        let to = first.clone();
        let rpc = engine::get().current().ok_or("no engine")?;
        let _watch = rpc.watch(method, params, move |item| {
            to.borrow_mut().get_or_insert(item);
        });
        self.until(30, method, |_| first.borrow().is_some())?;
        Ok(first.take().expect("an item"))
    }

    /// What the app holds under `key`, as its screens read it.
    fn state(&self, key: &str) -> Json {
        let states = self.app.host.states();
        let own = format!("::{key}");
        states.iter().find(|(k, _)| k == key || k.ends_with(&own)).and_then(|(_, v)| serde_json::from_str(&v.to_json()).ok()).unwrap_or_default()
    }

    /// Sends the first message of a new chat, and writes the chat down as this run's from the moment it has an id.
    fn send_new(&mut self, words: &str) -> Result<String, String> {
        let before = self.state("chat.composer.here");
        send(self, words)?;
        for _ in 0..200 {
            let here = self.state("chat.composer.here");
            if here != before
                && let Some(id) = here.as_str().filter(|id| !id.is_empty())
            {
                self.mine.push(id.to_owned());
                return Ok(id.to_owned());
            }
            self.run(0.05);
        }
        Err("the new chat didn't open".into())
    }

    /// The Box of a chat, as the engine has it and not as the app shows it.
    fn box_of(&mut self, chat: &str) -> Result<Option<Json>, String> {
        let boxes = self.ask("ListBoxes", to_keeper(json!({})))?;
        Ok(boxes["boxes"].as_array().into_iter().flatten().find(|b| b["chatId"] == chat).cloned())
    }

    fn box_becomes(&mut self, chat: &str, state: Option<&str>, seconds: u64) -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(seconds);
        loop {
            let now = self.box_of(chat)?;
            if now.as_ref().and_then(|b| b["state"].as_str()) == state {
                return Ok(());
            }
            if Instant::now() >= end {
                return Err(format!("the Box isn't {state:?} within {seconds} s: {now:?}"));
            }
            self.run(0.5);
        }
    }

    /// Runs a command in a chat's Box, and only there.
    fn in_box(&mut self, chat: &str, command: &str) -> Result<String, String> {
        let device = self.box_of(chat)?.and_then(|b| b["deviceId"].as_str().map(str::to_owned)).ok_or("no Box")?;
        assert!(wavex_proto::is_sandbox_device(&device), "{device} is no Box");
        let guarded = format!("test \"$(uname -s)\" = Linux && test -d /home/wavex || exit 99\n{command}");
        let said = self.ask("RunCommand", json!({ "targetDeviceId": device, "chatId": chat, "command": guarded, "timeoutMs": 30000 }))?;
        if said["exitCode"] != 0 {
            return Err(format!("`{command}` in the Box: {said}"));
        }
        Ok(["stdout", "output"].iter().filter_map(|k| said[*k].as_str()).collect())
    }

    fn picture(&mut self, name: &str) -> String {
        let file = format!("{name}.png");
        if let Err(why) = crate::audit_shots::picture(&mut self.app, SIZE, 1.5, true, None, &self.out.join(&file)) {
            return format!("no picture: {why}");
        }
        file
    }

    fn tree(&mut self) -> String {
        use zgx_script::driver;
        let options = driver::TreeOptions { budget: 4000, ..Default::default() };
        let (lines, hidden) = driver::tree_lines(&self.app.ui, &self.app.handle, None, &options);
        driver::tree_lines_text(&lines, hidden)
    }

    fn step(&mut self, name: &str, work: impl FnOnce(&mut Self) -> Result<String, String>) -> bool {
        self.step.set(self.step.get() + 1);
        let name = format!("{:02}-{name}", self.step.get());
        let before = self.started.elapsed();
        let mut said = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.engine_is_there();
            let said = work(self);
            self.engine_is_there();
            said
        })).unwrap_or_else(|panic| {
            let why = panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()));
            Err(why.unwrap_or_else(|| "it panicked".into()))
        });
        if let Some(error) = self.app.error()
            && said.is_ok()
        {
            said = Err(format!("the interface failed: {error}"));
        }
        let took = (self.started.elapsed() - before).as_secs_f64();
        let picture = self.picture(&name);
        let tree = self.tree();
        let _ = std::fs::write(self.out.join(format!("{name}.txt")), tree);
        let states: String = self.app.host.states().iter().filter(|(key, _)| !key.starts_with("wavex.locale")).map(|(key, value)| format!("{key} = {}\n", value.to_json())).collect();
        let _ = std::fs::write(self.out.join(format!("{name}.states.txt")), states);
        match &said {
            Ok(more) => eprintln!("LIVE pass {name} ({took:.1} s) {picture} {more}"),
            Err(why) => eprintln!("LIVE FAIL {name} ({took:.1} s) {picture} {why}"),
        }
        let passed = said.is_ok();
        self.said.push((name, said));
        passed
    }

    /// Runs the newest command the interface gave a terminal, as the terminal's own process would be run.
    fn run_shell(&mut self, before: &[String]) -> Result<(), String> {
        let line = crate::terminal::all_issued().into_iter().find(|l| !before.contains(l)).ok_or("no command for a terminal")?;
        let words = words(&line);
        let at = words.iter().position(|w| w == "terminal-bridge").ok_or_else(|| format!("not the bridge: {line}"))?;
        let child = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
            .args(["boxes_live_tests::a_terminal_s_own_process", "--exact", "--ignored", "--nocapture"])
            .env("WAVEX_LIVE_BRIDGE", serde_json::to_string(&words[at + 1..]).unwrap())
            .stdin(Stdio::piped())
            .stdout(std::fs::File::create(self.out.join("terminal.txt")).map_err(|e| e.to_string())?)
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| e.to_string())?;
        self.shells.push(child);
        Ok(())
    }

    fn type_in_shell(&mut self, text: &str) -> Result<(), String> {
        let shell = self.shells.last_mut().and_then(|c| c.stdin.as_mut()).ok_or("no terminal")?;
        shell.write_all(text.as_bytes()).and_then(|()| shell.flush()).map_err(|e| e.to_string())
    }

    fn shell_text(&self) -> String {
        std::fs::read(self.out.join("terminal.txt")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
    }

    /// Deletes the chats this run made, and with them their Boxes.
    fn leave(&mut self) -> Result<(), String> {
        for mut shell in self.shells.drain(..) {
            let _ = shell.kill();
            let _ = shell.wait();
        }
        if self.link.as_ref().is_some_and(|link| link.is_closed()) {
            return Err(format!("{LOST}; the chats and Boxes of this run are still there"));
        }
        let mine = self.mine.clone();
        let rows = self.look("WatchChats", json!({}))?;
        for id in mine.iter().filter(|id| rows.as_array().into_iter().flatten().any(|c| c["id"] == id.as_str())) {
            eprintln!("LIVE cleanup: deleting {id}");
            self.ask("Mutate", json!({ "op": "deleteChat", "chatId": id }))?;
        }
        for _ in 0..60 {
            let boxes = self.ask("ListBoxes", to_keeper(json!({})))?;
            let left = boxes["boxes"].as_array().into_iter().flatten().filter(|b| mine.iter().any(|m| b["chatId"] == m.as_str())).count();
            if left == 0 {
                return Ok(());
            }
            self.run(1.);
        }
        Err("a Box of this run is still there".into())
    }
}

/// A command line's words, as Windows and a shell read the quoting `terminal.rs` writes.
fn words(line: &str) -> Vec<String> {
    let (mut words, mut word, mut quote) = (Vec::new(), String::new(), None);
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == ' ' => words.extend((!word.is_empty()).then(|| std::mem::take(&mut word))),
            _ => word.push(c),
        }
    }
    words.extend((!word.is_empty()).then_some(word));
    words
}

#[test]
fn a_command_line_is_read_as_it_was_quoted() {
    assert_eq!(words(r#""C:\a b\x.exe" terminal-bridge --open "e30=""#), [r"C:\a b\x.exe", "terminal-bridge", "--open", "e30="]);
}

/// Not a test of its own: what a terminal runs, started by the test below.
#[test]
#[ignore]
fn a_terminal_s_own_process() {
    let Ok(args) = std::env::var("WAVEX_LIVE_BRIDGE") else { return };
    let args: Vec<String> = serde_json::from_str(&args).expect("its arguments");
    std::process::exit(crate::terminal::bridge(&args));
}

fn a_picture(path: &Path) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, 320, 200);
    encoder.set_color(png::ColorType::Rgb);
    let pixels: Vec<u8> = (0..200u32).flat_map(|y| (0..320u32).flat_map(move |x| [(x / 2) as u8, (y + 40) as u8, 170])).collect();
    encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
}

/// The choice the chat's line under the composer offers as `row`.
fn pick_where(live: &mut Live, row: &str, option: &str) -> Result<(), String> {
    if live.app.find("role:menuitem \"Device\"").is_none() {
        live.press("role:button \"Branch\"")?;
    }
    live.press(&format!("role:menuitem \"{row}\""))?;
    live.press(&format!("role:option ~\"{option}\""))
}

/// The composer's words, then Enter.
fn send(live: &mut Live, words: &str) -> Result<(), String> {
    live.until(10, "the composer", |app| app.find("role:textbox \"Message\"").is_some())?;
    live.app.type_text("role:textbox \"Message\"", words);
    live.run(0.3);
    live.app.keys("enter");
    Ok(())
}

/// What the chat says of its Box until `words` show, each line once, with when it came.
fn lines_until(live: &mut Live, seconds: u64, words: &str, times: usize) -> Result<String, String> {
    const SAID: &[&str] = &["Box…", "Downloading", "Preparing the first", "Getting the agent ready", "didn't", "Didn't", "Waiting for", "minutes"];
    let begun = Instant::now();
    let mut seen: Vec<String> = Vec::new();
    let heard = live.until(seconds, &format!("“{words}” {times}×"), |app| {
        let texts = app.texts();
        for text in texts.iter().filter(|t| SAID.iter().any(|s| t.contains(s))) {
            if !seen.iter().any(|s| s.ends_with(text.as_str())) {
                seen.push(format!("{:.1} s {text}", begun.elapsed().as_secs_f64()));
            }
        }
        texts.iter().filter(|t| t.contains(words)).count() >= times
    });
    let lines = format!("[{}] after {:.1} s", seen.join(" | "), begun.elapsed().as_secs_f64());
    heard.map(|()| lines.clone()).map_err(|why| format!("{why}; {lines}"))
}

/// A chat's menu, from its row in the sidebar.
fn menu_of(live: &mut Live, chat: &str) -> Result<(), String> {
    let title = title_of(live, chat);
    let row = format!("#sidebar >> role:button ~\"{title}\"[1]");
    // A chat at work stands under Working, folded up, until its answer is done.
    live.until(90, &row, |app| app.target(&row).is_ok())?;
    // It slides to its place.
    live.run(1.5);
    let b = live.app.bounds(&row);
    let (x, y, button) = (b.x + 60., b.y + b.height / 2., PointerButton::Secondary);
    live.app.ui.dispatch_with_modifiers(InputEvent::PointerMove { x, y }, Modifiers::default());
    live.app.ui.dispatch_with_modifiers(InputEvent::PointerDown { x, y, button }, Modifiers::default());
    live.app.ui.dispatch_with_modifiers(InputEvent::PointerUp { x, y, button }, Modifiers::default());
    live.run(0.6);
    Ok(())
}

fn get(port: u64, host: &str) -> Result<String, String> {
    use std::io::Read;
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port as u16)).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(20)));
    write!(stream, "GET / HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n").map_err(|e| e.to_string())?;
    let mut page = String::new();
    stream.read_to_string(&mut page).map_err(|e| e.to_string())?;
    Ok(page)
}

/// The branches of the project on this computer.
fn branches(project: &Path) -> Result<Vec<String>, String> {
    let said = Command::new("git").arg("-C").arg(project).args(["branch", "--format=%(refname:short)"]).output().map_err(|e| e.to_string())?;
    if !said.status.success() {
        return Err(String::from_utf8_lossy(&said.stderr).into_owned());
    }
    Ok(String::from_utf8_lossy(&said.stdout).lines().map(str::to_owned).collect())
}

/// What a person sees of the newest toast.
fn toast(live: &mut Live, seconds: u64, good: &str, bad: &str) -> Result<String, String> {
    live.until(seconds, &format!("“{good}” or “{bad}”"), |app| app.texts().iter().any(|t| t.contains(good) || t.contains(bad)))?;
    let words = live.app.texts();
    let at = words.iter().position(|t| t.contains(good) || t.contains(bad)).unwrap_or_default();
    let said = words[at..].iter().take(2).cloned().collect::<Vec<_>>().join(": ");
    if said.contains(bad) { Err(said) } else { Ok(said) }
}

fn steps(live: &mut Live, out: &Path) {
    let (mut first, mut second) = (String::new(), String::new());
    live.step("project-and-box", |live| {
        // Another computer's project can be chosen once its place is.
        if keeper().is_none() {
            pick_where(live, "Project", "atlas")?;
        }
        pick_where(live, "Device", &format!("Box on {}", there()))?;
        if keeper().is_some() {
            pick_where(live, "Project", "atlas")?;
        }
        live.see(5, "Bring uncommitted changes")?;
        Ok(String::new())
    });
    live.step("agent", |live| {
        live.app.keys("escape");
        live.app.keys("escape");
        live.run(0.5);
        live.press("role:button \"Model\"")?;
        live.press("role:dialog >> role:button")?;
        live.press("role:tab \"Mock\"")?;
        live.press("role:option ~\"Mock 1\"")?;
        live.app.keys("escape");
        live.run(0.5);
        Ok(String::new())
    });
    live.step("starting", |live| {
        first = live.send_new("Hello from the app")?;
        live.run(1.5);
        Ok(live.app.texts().into_iter().filter(|t| t.contains("Box")).collect::<Vec<_>>().join(" | "))
    });
    live.step("answer", |live| lines_until(live, FIRST_START, ANSWER, 1));
    live.step("terminal", |live| {
        let before = crate::terminal::all_issued();
        live.press("#titlebar >> role:button \"Panel\"")?;
        live.press("#panel-open-terminal")?;
        live.until(10, "the terminal's command", |_| crate::terminal::all_issued().len() > before.len())?;
        live.run_shell(&before)?;
        live.run(6.);
        live.type_in_shell("uname -s; pwd; python3 -m http.server 5173\r")?;
        for _ in 0..40 {
            if live.shell_text().contains("Serving HTTP") {
                return Ok(live.shell_text().lines().rev().take(3).collect::<Vec<_>>().join(" / "));
            }
            live.run(0.5);
        }
        Err(format!("no server: {}", live.shell_text()))
    });
    live.step("preview", |live| {
        // Only the panel's first page asks for them.
        live.press("role:button \"New Tab\"")?;
        live.until(40, "a preview of port 5173", |app| app.host.states().iter().any(|(k, v)| k == "previews" && v.to_json().contains("5173")))?;
        Ok(live.app.host.states().iter().find(|(k, _)| k == "previews").map(|(_, v)| v.to_json()).unwrap_or_default())
    });
    live.step("preview-opens", |live| {
        let previews = live.state("previews");
        let found = previews["services"].as_array().into_iter().flatten().find(|s| s["port"] == 5173).cloned().ok_or("no preview")?;
        let url = found["url"].as_str().unwrap_or_default().to_owned();
        let (host, port) = url.trim_start_matches("http://").rsplit_once(':').ok_or_else(|| format!("no port in {url}"))?;
        if host == "localhost" {
            return Err(format!("{url} is this computer's own port"));
        }
        let page = get(port.parse().map_err(|_| format!("no port in {url}"))?, host)?;
        if !page.starts_with("HTTP/1.1 200") && !page.starts_with("HTTP/1.0 200") {
            return Err(format!("{url} answers {}", page.lines().next().unwrap_or_default()));
        }
        // The port's row stands in the panel's first page, and opens the address in a tab of the panel.
        live.see(15, "Ports")?;
        live.press("#panel-home-ports >> role:button ~\"Open\"[1]")?;
        live.run(1.);
        let shown = live.state("panel_sessions").to_string();
        if !shown.contains(host) {
            return Err(format!("no tab on {url}: {shown}"));
        }
        Ok(format!("{url} → {}", page.lines().last().unwrap_or_default()))
    });
    live.step("localhost", |live| {
        live.press("role:button \"New Tab\"")?;
        live.press("#panel-open-browser")?;
        live.until(15, "the address field", |app| app.target("role:combobox \"Address\"").is_ok())?;
        live.app.type_text("role:combobox \"Address\"", "localhost:5173");
        live.run(0.3);
        live.app.keys("enter");
        live.until(20, "the Box's port here", |app| app.host.states().iter().any(|(k, v)| k == "device_ports" && v.to_json().contains("open\"")))?;
        let ports = live.state("device_ports");
        let (key, said) = ports.as_object().and_then(|ports| ports.iter().next()).ok_or("no port")?;
        if !key.starts_with("sbx-") || !key.ends_with(":5173") {
            return Err(format!("not the Box's port: {ports}"));
        }
        let page = get(said["port"].as_u64().ok_or("no port here")?, "localhost")?;
        if !page.contains(" 200 ") {
            return Err(page);
        }
        Ok(format!("{ports} → {}", page.lines().last().unwrap_or_default()))
    });
    live.step("stop", |live| {
        menu_of(live, &first)?;
        live.press("role:menuitem \"Stop Box\"")?;
        live.see(90, "The Box is stopped. It starts when you send.")?;
        live.box_becomes(&first, Some("stopped"), 10)?;
        Ok(String::new())
    });
    live.step("stopped-terminal", |live| {
        let before = crate::terminal::all_issued().len();
        live.press("role:button \"New Tab\"")?;
        live.press("#panel-open-terminal")?;
        live.until(10, "the terminal says its Box is stopped", |app| app.find("#box-away").is_some())?;
        if crate::terminal::all_issued().len() != before {
            return Err("a command was made for a terminal in a stopped Box".into());
        }
        Ok(String::new())
    });
    live.step("wakes", |live| {
        send(live, "Are you back?")?;
        let lines = lines_until(live, 240, ANSWER, 2)?;
        live.box_becomes(&first, Some("running"), 5)?;
        Ok(lines)
    });
    live.step("copy", |live| {
        let project = PathBuf::from(env("WAVEX_LIVE_PROJECT"));
        let before = branches(&project)?;
        live.in_box(&first, "cd ~/atlas && echo one > from-the-app.txt && git add from-the-app.txt && git commit -qm 'From the app'")?;
        menu_of(live, &first)?;
        live.press(&format!("role:menuitem \"Copy to {}\"", there()))?;
        let said = toast(live, 90, &format!("Copied to {}", there()), &format!("Couldn't copy to {}", there()))?;
        let new: Vec<String> = branches(&project)?.into_iter().filter(|b| !before.contains(b)).collect();
        let Some(branch) = new.first() else { return Err(format!("no new branch in the project; {said}")) };
        let log = Command::new("git").arg("-C").arg(&project).args(["log", "-1", "--format=%s", branch]).output().map_err(|e| e.to_string())?;
        let log = String::from_utf8_lossy(&log.stdout).trim().to_owned();
        for branch in &new {
            let _ = Command::new("git").arg("-C").arg(&project).args(["branch", "-D", branch]).output();
        }
        if log != "From the app" {
            return Err(format!("{branch} ends in “{log}”; {said}"));
        }
        Ok(said)
    });
    live.step("action-added", |live| {
        live.press("role:button \"New Tab\"")?;
        live.press("role:button \"Add action\"")?;
        live.until(10, "the action's page", |app| app.find("role:textbox \"Command\"").is_some())?;
        live.app.type_text("role:textbox \"Name\"", ACTION);
        live.app.type_text("role:textbox \"Command\"", "echo ran on $(uname -s) >> ~/action-ran.txt");
        live.press("role:button \"Save action\"")?;
        live.until(20, "the action", |app| app.find(&format!("role:button \"Run {ACTION}\"")).is_some())?;
        Ok(String::new())
    });
    live.step("action-runs", |live| {
        let before = crate::terminal::all_issued().len();
        live.press(&format!("role:button \"Run {ACTION}\""))?;
        live.until(60, "the action's terminal", |_| crate::terminal::all_issued().len() > before)?;
        ran(live, &first, 1)
    });
    live.step("action-starts-the-box", |live| {
        menu_of(live, &first)?;
        live.press("role:menuitem \"Stop Box\"")?;
        live.box_becomes(&first, Some("stopped"), 90)?;
        live.press("role:button \"New Tab\"")?;
        let run = format!("role:button \"Run {ACTION}\"");
        live.until(20, &run, |app| app.target(&run).is_ok())?;
        let before = crate::terminal::all_issued().len();
        live.app.click(&run);
        live.see(5, "Starting the Box…")?;
        let waiting = live.picture("action-starting");
        // Once more from a new tab, while it is on its way.
        live.press("role:button \"New Tab\"")?;
        live.press(&run)?;
        live.until(150, "the action's terminal", |_| crate::terminal::all_issued().len() > before)?;
        live.box_becomes(&first, Some("running"), 10)?;
        ran(live, &first, 2).map(|said| format!("{said}; {waiting}"))
    });
    live.step("action-deleted", |live| {
        live.press("role:button \"New Tab\"")?;
        let row = format!("role:button \"Run {ACTION}\"");
        live.until(20, &row, |app| app.target(&row).is_ok())?;
        let b = live.app.bounds(&row);
        live.app.ui.dispatch_with_modifiers(InputEvent::PointerMove { x: b.x + 40., y: b.y + b.height / 2. }, Modifiers::default());
        live.run(0.5);
        live.press(&format!("role:button \"Edit {ACTION}\""))?;
        live.press("role:button \"Delete action\"")?;
        live.press("role:button \"Delete\"")?;
        live.until(20, "the action to go", |app| app.find(&row).is_none())?;
        Ok(String::new())
    });
    live.step("picture-chosen", |live| {
        let picture = out.join("from-the-person.png");
        a_picture(&picture);
        live.press("#sidebar-actions >> role:button \"New chat\"")?;
        live.run(1.);
        pick_where(live, "Device", &format!("Box on {}", there()))?;
        live.app.keys("escape");
        live.app.keys("escape");
        live.run(0.5);
        live.app.desktop.as_ref().ok_or("no desktop")?.pick([picture]);
        live.press("role:button \"Attach\"")?;
        live.run(1.);
        if live.state("chat.composer.cargo").as_array().is_none_or(|c| c.len() != 1) {
            return Err("the picture isn't in the composer".into());
        }
        Ok(String::new())
    });
    live.step("picture-sent", |live| {
        second = live.send_new("What is in this picture?")?;
        let lines = lines_until(live, 240, ANSWER, 1)?;
        let messages = live.state("chat.messages");
        let sent = messages.as_array().into_iter().flatten().find(|m| m["role"] == "user").cloned().ok_or("no message")?;
        if sent["waiting"] == "failed" || sent["attachments"].as_array().is_none_or(|a| a.is_empty()) {
            return Err(format!("the message went without its picture: {sent}"));
        }
        // The very bytes, in the Box.
        let size = std::fs::metadata(out.join("from-the-person.png")).map_err(|e| e.to_string())?.len();
        let there = live.in_box(&second, &format!("find / -xdev -type f -name '*.png' -size {size}c 2>/dev/null | head -3"))?;
        if there.trim().is_empty() {
            return Err(format!("no file of {size} bytes in the Box; {lines}"));
        }
        Ok(format!("{lines}; {}", there.trim()))
    });
    live.step("queued-picture", |live| {
        send(live, "/stream 25")?;
        live.run(2.);
        send(live, "Then look at this")?;
        live.see(10, "Then look at this")?;
        if live.app.target("role:button \"Open Queued\"").is_ok() {
            live.press("role:button \"Open Queued\"")?;
        }
        live.press("role:list \"Queued messages\" >> role:button \"Edit\"")?;
        live.app.desktop.as_ref().ok_or("no desktop")?.pick([out.join("from-the-person.png")]);
        live.press("role:button \"Attach\"")?;
        live.run(1.);
        live.press("role:button \"Save to queue\"")?;
        // The interface doesn't name a queued message's files, so the engine is asked.
        let mut path = None;
        for _ in 0..40 {
            let queue = live.look("WatchQueue", json!({ "chatId": second }))?;
            path = queue["items"].as_array().into_iter().flatten().filter_map(|q| q["attachments"].as_array()).flatten()
                .filter_map(Json::as_str).find(|p| p.contains("from-the-person")).map(str::to_owned);
            if path.is_some() {
                break;
            }
            live.run(0.5);
        }
        let path = path.ok_or("the queued message has no picture")?;
        let there = live.in_box(&second, &format!("stat -c %s '{path}'"))?;
        let size = std::fs::metadata(out.join("from-the-person.png")).map_err(|e| e.to_string())?.len();
        if there.trim() != size.to_string() {
            return Err(format!("{path} in the Box has {there} bytes and not {size}"));
        }
        Ok(path)
    });
    live.step("settings", |live| {
        live.press("#sidebar-settings")?;
        live.press("#settings-nav >> \"Boxes\"")?;
        if let Some((_, name)) = keeper() {
            live.press("#settings-page >> role:button \"Device\"")?;
            live.press(&format!("role:menuitem \"{name}\""))?;
        }
        let titles = ["Your Boxes".to_owned(), format!("Boxes on {}", there())];
        live.until(10, "the list of Boxes", |app| app.texts().iter().any(|t| titles.contains(t)))?;
        for title in [title_of(live, &first), title_of(live, &second)] {
            if live.app.target(&format!("#settings-page >> role:button \"Delete {title} and its Box\"")).is_err() {
                return Err(format!("“{title}” isn't listed"));
            }
        }
        Ok(String::new())
    });
    for (name, chat) in [("delete", &first), ("delete-picture", &second)] {
        live.step(name, |live| {
            if live.app.target("role:button \"Back to chats\"").is_ok() {
                live.press("role:button \"Back to chats\"")?;
            }
            menu_of(live, chat)?;
            live.press("role:menuitem \"Delete chat and Box…\"")?;
            live.see(5, &format!("Work in it that was neither pushed nor copied to {} is lost.", there()))?;
            live.press("role:dialog \"Delete chat and Box?\" >> role:button \"Delete\"")?;
            live.box_becomes(chat, None, 120)?;
            let rows = live.look("WatchChats", json!({}))?;
            if rows.as_array().into_iter().flatten().any(|c| c["id"] == chat.as_str()) {
                return Err("the chat is still there".into());
            }
            Ok(String::new())
        });
    }
}

/// How often the action ran in a chat's Box: `times`, and no more a moment later.
fn ran(live: &mut Live, chat: &str, times: usize) -> Result<String, String> {
    let mut said = String::new();
    for _ in 0..20 {
        said = live.in_box(chat, "cat ~/action-ran.txt 2>/dev/null || true")?;
        if said.lines().count() >= times {
            break;
        }
        live.run(0.5);
    }
    live.run(3.);
    said = live.in_box(chat, "cat ~/action-ran.txt 2>/dev/null || true").unwrap_or(said);
    let lines: Vec<_> = said.lines().map(str::trim).collect();
    if lines.len() != times || lines.iter().any(|l| *l != "ran on Linux") {
        return Err(format!("the action ran {} times and not {times}: {lines:?}", lines.len()));
    }
    Ok(lines.join(" / "))
}

/// What the sidebar calls a chat.
fn title_of(live: &Live, chat: &str) -> String {
    let now = live.state("sessions");
    let title = now["chats"].as_array().into_iter().flatten().find(|c| c["id"] == chat).and_then(|c| c["title"].as_str()).unwrap_or_default();
    if title.is_empty() { "New".into() } else { title.to_owned() }
}

#[test]
#[ignore = "needs a test engine that runs Boxes: WAVEX_ZGX_ENGINE_PORT, WAVEX_ZGX_ENGINE_DATA, WAVEX_LIVE_BOXES"]
fn a_person_works_in_a_box() {
    let out = own_folder();
    let mut live = Live::new(out.clone());
    live.until(20, "the engine", |_| engine::get().current().is_some()).unwrap();
    live.link = engine::get().current();
    let info = live.ask("EngineInfo", json!({})).unwrap();
    assert_eq!(info["workspaceScope"], "development", "only a test engine is used");

    live.step("start", |live| {
        live.run(3.);
        live.until(20, "the composer", |app| app.find("role:textbox \"Message\"").is_some())?;
        Ok(String::new())
    });
    steps(&mut live, &out);
    let left = live.leave();
    let failed: Vec<_> = live.said.iter().filter(|(_, said)| said.is_err()).collect();
    assert!(failed.is_empty(), "{failed:#?}");
    left.unwrap();
    live.engine_is_there();
}
