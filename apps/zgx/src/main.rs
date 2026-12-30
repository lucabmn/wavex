#![cfg_attr(all(windows, feature = "beta"), windows_subsystem = "windows")]

mod about;
#[cfg(all(windows, feature = "beta"))]
mod windows_install;
mod acp_registry;
mod agents;
mod appshots;
mod auth;
mod autostart;
mod carried_settings;
mod chat;
mod box_web;
mod boxes;
mod cloud;
mod usage;
mod usage_hubs;
mod limits;
mod move_chat;
mod rewind;
mod goal;
mod compare;
mod dev;
mod dictation;
mod dock;
#[cfg(windows)]
mod dock_win32;
mod voice_call;
mod completion;
mod desktop_blur;
mod device_ports;
mod engine;
mod environment;
mod pr_guide;
mod engine_update;
mod editor_menu;
mod errors;
mod favicons;
mod files;
mod fonts;
mod github;
mod haptics;
mod heap;
mod images;
mod links;
mod pasted;
mod math;
mod mcp;
mod menu_bar;
mod mermaid;
mod plugins;
mod previews;
mod projects;
mod quit_prompt;
mod relaunch;
mod pr_care;
mod roster;
mod team;
mod integrations;
mod session_home;
mod sessions;
mod settings;
mod skill_sync;
#[cfg(target_os = "macos")]
mod system_sound;
mod terminal;
mod tool_details;
mod themes;
mod transparency;
mod tray;
mod visuals;
#[cfg(test)]
mod audit_shots;
#[cfg(test)]
mod menu_tests;
#[cfg(test)]
mod boxes_live_tests;
#[cfg(test)]
mod shell_tests;
#[cfg(test)]
mod label_fade_tests;
#[cfg(test)]
mod waiting_toast_tests;
#[cfg(test)]
mod split_tests;
#[cfg(test)]
mod route_motion_tests;
#[cfg(test)]
mod composer_metrics_tests;
#[cfg(test)]
mod composer_layout_tests;
#[cfg(test)]
mod composer_motion_tests;
#[cfg(test)]
mod hit_sweep_tests;
#[cfg(test)]
mod hit_tests;
#[cfg(test)]
mod shortcut_tests;
#[cfg(test)]
mod menu_bar_tests;
#[cfg(test)]
mod window_buttons_tests;
#[cfg(test)]
mod focus_tests;
#[cfg(test)]
mod palette_focus_tests;
#[cfg(test)]
mod popups_tests;
#[cfg(test)]
mod placement_tests;
#[cfg(test)]
mod gif_tests;
#[cfg(test)]
mod picture_aspect_tests;
#[cfg(test)]
mod chip_copy_tests;
#[cfg(test)]
mod composer_atoms_tests;
#[cfg(test)]
mod composer_mention_tests;
#[cfg(test)]
mod drop_tests;
#[cfg(test)]
mod picker_settle_tests;
#[cfg(test)]
mod fit_tests;
#[cfg(test)]
mod access_mode_tests;
#[cfg(test)]
mod onboarding_tests;
#[cfg(all(test, unix))]
mod slide_bench_tests;
#[cfg(all(test, unix))]
mod activity_cost_tests;
#[cfg(all(test, unix))]
mod scroll_script_tests;
#[cfg(test)]
mod transcript_scroll_tests;
#[cfg(test)]
mod transcript_paint_tests;
#[cfg(test)]
mod long_thread_tests;
#[cfg(test)]
mod editor_scroll_tests;
#[cfg(test)]
mod i18n_tests;
#[cfg(test)]
mod stage_tests;
#[cfg(test)]
mod button_sizes_tests;
mod updates;
#[cfg(test)]
mod visuals_tests;
#[cfg(test)]
mod usage_page_tests;

use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use zgx::{compose::component, platform::PlatformService, scene::Rect, widgets::Ui};
use zgx_desktop::{
    Application, FontData, Glass, GlassMaterial, Titlebar, WindowBounds, WindowContext,
    WindowOptions,
};
use zgx_script::{ScriptHost, Value};

const APP_ID: &str = if cfg!(feature = "beta") { "wavex" } else { "wavex-zgx" };

const ONBOARDING_SIZE: (f64, f64) = (800., 520.);

#[derive(Clone)]
enum Screen {
    Onboarding,
    Main,
    /// The dock with no window of the app's beside it: a start at sign-in with the dock on.
    Dock,
    Gallery,
    Fixture(String),
}

#[cfg(unix)]
fn raise_open_files() {
    const WANTED: libc::rlim_t = 10_240;
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 || limit.rlim_cur >= WANTED {
            return;
        }
        limit.rlim_cur = WANTED.min(limit.rlim_max);
        if libc::setrlimit(libc::RLIMIT_NOFILE, &limit) != 0 {
            eprintln!("wavex-zgx: couldn't raise the open file limit: {}", std::io::Error::last_os_error());
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    zgx::profile::mark("desktop main");
    #[cfg(unix)]
    raise_open_files();
    let argv: Vec<String> = std::env::args().collect();
    if argv.get(1).map(String::as_str) == Some("terminal-bridge") {
        std::process::exit(terminal::bridge(&argv[2..]));
    }
    relaunch::remember();
    if std::env::var_os("ZGX_CHECK").is_none() {
        unsafe { std::env::set_var("ZGX_CHECK", "0") };
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DMABUF_RENDERER_FORCE_SHM").is_none() {
        unsafe { std::env::set_var("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1") };
    }
    let mut open_url = None;
    // The start at sign-in (autostart.rs): it opens no window of the app's.
    let background = autostart::asked(&argv[1..]);
    if background && !autostart::can_start() {
        return Err("--background requires an installed Wavex desktop app".into());
    }
    wavex_update::set_app_version(about::APP_VERSION);
    #[cfg(feature = "beta")]
    wavex_update::set_app_follows_channels();
    #[cfg(all(windows, feature = "beta"))]
    {
        windows_install::complete_if_needed(&argv)?;
        if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(wavex_update::windows::install_directory) {
            wavex_launch::set_full_app_engine(
                wavex_update::windows::version_files(&dir, about::APP_VERSION).join("engine").join("wavex.exe"),
            );
        }
    }
    if background {
        // What `wavex_cli::run` does ahead of a window, without its parser: the argument is this app's alone.
        #[cfg(windows)]
        wavex_update::windows::cleanup_previous_image();
        wavex_cli::init_logging(true, "headed", false);
        wavex_cli::long_running_setup();
    } else if cfg!(feature = "beta") || !dev_launch(&argv[1..]) {
        match wavex_cli::run(about::APP_VERSION, wavex_cli::Engines::Helper) {
            wavex_cli::Launch::Done(result) => {
                return result.map_err(Into::into);
            }
            wavex_cli::Launch::Window { open_url: url, safe_mode } => {
                open_url = url;
                if safe_mode {
                    plugins::ask_wavex_template();
                }
            }
            wavex_cli::Launch::Engine(_) => unreachable!("the helper runs the engine's commands"),
            #[cfg(target_os = "linux")]
            wavex_cli::Launch::Appshot => return Err("Appshots from the command line aren't in this app yet".into()),
        }
    }
    errors::init();
    let mut screen = Screen::Onboarding;
    let mut asked_for_setup = false;
    let mut inspect = false;
    for arg in std::env::args().skip(1).filter(|_| !cfg!(feature = "beta") && open_url.is_none() && !background) {
        match arg.as_str() {
            "onboarding" => {
                screen = Screen::Onboarding;
                asked_for_setup = true;
            }
            "main" => screen = Screen::Main,
            "gallery" => screen = Screen::Gallery,
            "--inspect" => inspect = true,
            "--wavex-template" | "--safe-mode" => plugins::ask_wavex_template(),
            other if other.starts_with("fixture=") && other.ends_with(".luau") => {
                screen = Screen::Fixture(other["fixture=".len()..].to_string());
            }
            other => {
                return Err(format!(
                    "unknown argument `{other}`: expected onboarding, main, gallery, --inspect, --safe-mode or --wavex-template"
                )
                .into());
            }
        }
    }
    inspect |= dev::inspect_asked();
    if inspect {
        if std::env::var_os("ZGX_LAYOUT_WARNINGS").is_none() {
            unsafe { std::env::set_var("ZGX_LAYOUT_WARNINGS", "1") };
        }
    }
    if background {
        match background_start(dock::kept_on(), onboarded()) {
            Background::Dock => screen = Screen::Dock,
            Background::EngineAlone => {
                // An XDG session may terminate children when its launcher exits.
                #[cfg(all(feature = "beta", target_os = "linux", not(test)))]
                autostart::start_engine()?;
                #[cfg(not(all(feature = "beta", target_os = "linux", not(test))))]
                engine::start_before_leaving();
                return Ok(());
            }
        }
    } else if matches!(screen, Screen::Onboarding) && !asked_for_setup {
        let session = auth::session_exists();
        match opening(session, session && finished_setup_before(), welcomed(), onboarded(), saw_the_news()) {
            Opening::Welcome => WELCOME.store(true, std::sync::atomic::Ordering::Relaxed),
            Opening::News => NEWS.store(true, std::sync::atomic::Ordering::Relaxed),
            Opening::Setup => {}
            Opening::Main => screen = Screen::Main,
        }
    }

    compile_ahead(&screen)?;
    zgx::profile::mark("compilation scheduled");
    if matches!(screen, Screen::Onboarding | Screen::Main | Screen::Dock) {
        engine::start_ahead();
    }

    let mut application = Application::new();
    for font in fonts() {
        application = application.font(font?);
    }
    if cfg!(feature = "beta") {
        application = application
            .application_id("codes.wavex.app")?
            .on_application_event(|event, _| match event {
                // A link from outside: a toast's click, a browser, a second launch with one.
                zgx_desktop::ApplicationEvent::OpenUrls(urls) => {
                    for url in urls {
                        links::arrived(&url);
                    }
                }
                // Wavex was started again while it runs: its icon was clicked.
                zgx_desktop::ApplicationEvent::Reopen => front(),
            });
    }
    links::take_banner_clicks();
    let options = match screen {
        Screen::Onboarding => onboarding_window(),
        Screen::Main => main_window(),
        Screen::Dock => dock::options(),
        // The dock's fixture is there for the dock it opens: its own window keeps no frame.
        Screen::Fixture(ref entry) if entry == dock::FIXTURE => WindowOptions { frame_autosave: None, ..gallery_window() },
        Screen::Gallery | Screen::Fixture(_) => gallery_window(),
    };
    application.window(options).run(move |cx| {
        match &screen {
            Screen::Onboarding => open_setup(cx, inspect),
            Screen::Main => open_main(cx, inspect),
            Screen::Dock => dock::open_alone(cx),
            Screen::Gallery => open(cx, "gallery.luau", inspect),
            Screen::Fixture(entry) => open(cx, entry, inspect),
        }
        if let Some(url) = &open_url {
            links::open(url);
        }
    })?;
    if !relaunch::asked() {
        quit_prompt::after_quit();
    }
    voice_call::quit();
    wavex_voice::release_models();
    about::install_on_quit();
    relaunch::after_quit();
    Ok(())
}

/// What a start at sign-in leaves running of the app itself. Neither is its main window.
#[derive(Debug, PartialEq, Eq)]
enum Background {
    /// The dock and the tray's icon, as after the main window was closed behind them.
    Dock,
    /// Nothing: the engine is started and this process ends.
    EngineAlone,
}

/// The dock is only ever alone once setup is done: before it, opening the app from the dock would open a main window
/// setup hasn't led to.
fn background_start(dock_on: bool, onboarded: bool) -> Background {
    if dock_on && onboarded { Background::Dock } else { Background::EngineAlone }
}

thread_local! {
    /// Setup's window while it is open: what a second launch brings forward, where the main window isn't open yet.
    static SETUP: RefCell<Option<zgx_desktop::WindowHandle>> = const { RefCell::new(None) };
}

fn open_setup(cx: &mut WindowContext, inspect: bool) {
    SETUP.with(|setup| *setup.borrow_mut() = Some(cx.window.clone()));
    open(cx, "app.luau", inspect);
}

/// Brings Wavex to the person: setup while it is under way, else the main window, opened again if it was closed
/// behind the dock.
fn front() {
    match SETUP.with(|setup| setup.borrow().clone()).filter(|window| !window.is_closed()) {
        Some(window) => {
            window.set_minimized(false);
            window.request_focus();
        }
        None => dock::show_main(None),
    }
}

fn dev_launch(args: &[String]) -> bool {
    args.iter().all(|arg| {
        matches!(arg.as_str(), "onboarding" | "main" | "gallery" | "--inspect" | "--wavex-template" | "--safe-mode")
            || (arg.starts_with("fixture=") && arg.ends_with(".luau"))
    })
}

fn compile_ahead(screen: &Screen) -> Result<(), &'static str> {
    let ui = find_ui()?;
    let ahead = |dir: &std::path::Path, entry: &str| {
        let ds = dir.join("ds");
        zgx_script::compile_ahead(&dir.join(entry), &[("ds", ds.as_path())]);
    };
    match screen {
        Screen::Onboarding => ahead(&ui, "app.luau"),
        Screen::Main => {
            let live = plugins::templates_root()
                .map(|root| root.join(plugins::live::LIVE))
                .filter(|live| live.join("app.luau").is_file());
            ahead(live.as_deref().unwrap_or(&ui), "app.luau");
        }
        Screen::Dock => ahead(&ui, dock::ENTRY),
        Screen::Gallery => ahead(&ui, "gallery.luau"),
        Screen::Fixture(entry) => ahead(&ui, entry),
    }
    Ok(())
}

fn open(cx: &mut WindowContext, entry: &str, inspect: bool) {
    let host = script_host(cx, entry);
    plugins::dev_plugins(&host);
    let chrome = plugins::host_bar::dev_toasts(cx);
    let floor = chrome.is_some().then(|| host.shared("toast_floor", 16.));
    serve_with(cx, host, entry, inspect, chrome, menu_bar::Role::Bar);
    if let Some(floor) = floor {
        plugins::host_bar::follow(floor);
    }
}

thread_local! {
    static STARTUP_FRAMES: std::cell::OnceCell<zgx::frame::FrameClock> = const { std::cell::OnceCell::new() };
}

/// Publication can precede a long first layout. Allow one full frame, then
/// mark when the window is servicing its next refresh (ZGX_PROFILE only).
fn startup_frame(published: &'static str, ready: &'static str) {
    zgx::profile::mark(published);
    if let Some(frames) = STARTUP_FRAMES.with(|slot| slot.get().cloned()) {
        engine::get().spawn(async move {
            frames.next().await;
            frames.next().await;
            zgx::profile::mark(ready);
        });
    }
}

fn open_main(cx: &mut WindowContext, inspect: bool) {
    if zgx::profile::enabled() {
        STARTUP_FRAMES.with(|slot| { let _ = slot.set(cx.frames.clone()); });
    }
    if cfg!(feature = "beta") {
        let from = engine::data_dir().map(|dir| dir.join("ui-settings.json"));
        let state = zgx_script::app_data_dir(APP_ID).map(|dir| dir.join("script-state").join("app.luau"));
        carried_settings::carry(from.as_deref(), state.as_deref());
    }
    let live = plugins::prepare_live();
    zgx::profile::mark("templates laid");
    let host = script_host_at(cx, live, "app.luau");
    zgx::profile::mark("main host installed");
    host.shared("window", "main");
    dock::main_opened(cx, &host);
    plugins::install(cx, &host);
    let chrome = plugins::host_bar::view(cx, host.shared("wavex.locale", "en").signal());
    let floor = host.shared("toast_floor", 16.);
    let view = serve_with(cx, host, "app.luau", inspect, Some(chrome), menu_bar::Role::Bar);
    plugins::host_bar::follow(floor);
    plugins::set_view(view);
    heap::install(cx);
}

fn onboarded_marker() -> Option<PathBuf> {
    zgx_script::app_data_dir(APP_ID).map(|dir| dir.join("onboarded"))
}

fn onboarded() -> bool {
    onboarded_marker().is_some_and(|path| path.is_file()) || (cfg!(feature = "beta") && finished_in_wavex_app())
}

static WELCOME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn welcomed_marker() -> Option<PathBuf> {
    zgx_script::app_data_dir(APP_ID).map(|dir| dir.join("welcomed"))
}

fn welcomed() -> bool {
    welcomed_marker().is_some_and(|path| path.is_file())
}

/// Whether this window is setup's short pass through what 3.0 added, for
/// someone who finished setup before it.
static NEWS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Kept once setup has shown what 3.0 added, in a first setup or in the
/// short pass after it.
fn news_marker() -> Option<PathBuf> {
    zgx_script::app_data_dir(APP_ID).map(|dir| dir.join("news-3.0"))
}

fn saw_the_news() -> bool {
    news_marker().is_some_and(|path| path.is_file())
}

fn finished_setup_before() -> bool {
    onboarded_marker().is_some_and(|path| path.is_file()) || finished_in_wavex_app()
}

#[derive(Debug, PartialEq, Eq)]
enum Opening {
    Welcome,
    News,
    Setup,
    Main,
}

fn opening(session: bool, finished_before: bool, welcomed: bool, onboarded: bool, saw_the_news: bool) -> Opening {
    if session && welcome_due(finished_before, welcomed) {
        Opening::Welcome
    } else if onboarded && !saw_the_news {
        // The welcome goes through what is new as well, so the two never follow each other.
        Opening::News
    } else if onboarded {
        Opening::Main
    } else {
        Opening::Setup
    }
}

fn welcome_due(finished_before: bool, welcomed: bool) -> bool {
    finished_before && !welcomed
}

fn finished_in_wavex_app() -> bool {
    engine::data_dir()
        .and_then(|dir| std::fs::read(dir.join("ui-settings.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|settings| settings["onboardingCompleted"].as_bool() == Some(true))
}

const LOAD_BUDGET: Duration = Duration::from_secs(5);

fn script_limits() -> zgx_script::Limits {
    zgx_script::Limits { load: LOAD_BUDGET, ..Default::default() }
}

fn script_host(cx: &mut WindowContext, entry: &str) -> ScriptHost {
    script_host_at(cx, ui_dir().join(entry), entry)
}

fn script_host_at(cx: &mut WindowContext, path: PathBuf, entry: &str) -> ScriptHost {
    let lent = path.clone();
    let host = plugins::lend_design_system(
        ScriptHost::new(&cx.ui.runtime, path).app_id(APP_ID).large_heap_goal(150).limits(script_limits()),
        &lent,
    );
    errors::attach_host(&host, entry);
    zgx_run::install_fetcher(&host);
    host.window_chrome(
        cx.window_info.titlebar_area.clone(),
        cx.window_info.controls.clone(),
    );
    host.window_zoom(&cx.ui);
    host.window_size(cx.viewport.clone());
    {
        let transition = cx.full_screen_transition.clone();
        host.window_full_screen(cx.window_info.fullscreen.clone(), move || {
            transition.get().map(|transition| match transition {
                zgx_desktop::FullScreenTransition::Entering(duration) => (true, duration.as_secs_f64()),
                zgx_desktop::FullScreenTransition::Leaving(duration) => (false, duration.as_secs_f64()),
            })
        });
    }
    host.shared("platform", std::env::consts::OS);
    if let Ok(step) = std::env::var("WAVEX_ZGX_STEP") {
        host.shared("onboarding.start", step.as_str());
    }
    if WELCOME.load(std::sync::atomic::Ordering::Relaxed) {
        host.shared("onboarding.welcome", true);
    }
    if NEWS.load(std::sync::atomic::Ordering::Relaxed) {
        host.shared("onboarding.news", true);
    }
    if std::env::var_os("WAVEX_ZGX_REPLAY").is_some() {
        host.shared("onboarding.replay", true);
    }
    if std::env::var("WAVEX_ZGX_TRACE_TRANSCRIPT").is_ok_and(|v| v == "1") {
        host.shared("trace.transcript", true);
    }
    desktop_blur::install(cx, &host);
    let window = cx.window.clone();
    host.action("close", move |_| window.close());
    let window = cx.window.clone();
    host.action("window.full_screen", move |on| window.set_fullscreen(matches!(on, Value::Bool(true))));
    let windows = cx.windows.clone();
    host.action("app.relaunch", move |_| relaunch::ask(|| windows.quit()));
    let (window, windows) = (cx.window.clone(), cx.windows.clone());
    let left = std::cell::Cell::new(false);
    host.action("app.open_main", move |_| {
        if left.replace(true) {
            return;
        }
        WELCOME.store(false, std::sync::atomic::Ordering::Relaxed);
        NEWS.store(false, std::sync::atomic::Ordering::Relaxed);
        if let Some(path) = news_marker() {
            let _ = path.parent().map(std::fs::create_dir_all);
            if let Err(error) = std::fs::write(&path, b"") {
                eprintln!("wavex-zgx: what is new wasn't remembered as seen: {error}");
            }
        }
        if let Some(path) = onboarded_marker() {
            let _ = path.parent().map(std::fs::create_dir_all);
            if let Err(error) = std::fs::write(&path, b"") {
                eprintln!("wavex-zgx: setup's end wasn't remembered: {error}");
            }
        }
        if let Some(path) = welcomed_marker() {
            let _ = path.parent().map(std::fs::create_dir_all);
            if let Err(error) = std::fs::write(&path, b"") {
                eprintln!("wavex-zgx: the welcome wasn't remembered: {error}");
            }
        }
        windows.open(main_window(), move |cx| open_main(cx, false));
        window.close();
    });
    let (window, windows) = (cx.window.clone(), cx.windows.clone());
    let left = std::cell::Cell::new(false);
    host.action("app.onboard", move |_| {
        if left.replace(true) {
            return;
        }
        WELCOME.store(false, std::sync::atomic::Ordering::Relaxed);
        NEWS.store(false, std::sync::atomic::Ordering::Relaxed);
        windows.open(onboarding_window(), move |cx| open_setup(cx, false));
        window.close();
    });
    host.action("open_url", |url| {
        if plugins::preview::current().is_some() {
            plugins::host_bar::links_need_keeping();
            return;
        }
        if let Value::Str(url) = url
            && (url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:"))
            && !url.chars().any(char::is_control)
            && let Err(error) = open::that_detached(&*url)
        {
            eprintln!("wavex-zgx: the browser didn't open: {error}");
        }
    });
    let selection = host.shared("selection", Value::Nil);
    let ui = cx.ui.downgrade();
    host.action("read_selection", move |_| {
        if let Some(ui) = ui.upgrade() {
            selection.set(selected(&ui));
        }
    });
    let ui = cx.ui.downgrade();
    host.action("clear_selection", move |_| {
        if let Some(ui) = ui.upgrade() {
            ui.clear_text_selection();
        }
    });
    let window = cx.window.clone();
    host.action("appearance", move |value| {
        set_appearance(
            &window,
            match value {
                Value::Bool(dark) => Some(dark),
                _ => None,
            },
        )
    });
    transparency::install(cx, &host);
    math::install(&host);
    mermaid::install(&host);
    haptics::install(&host);
    auth::install(cx, &host);
    agents::install(&host);
    mcp::install(&host);
    roster::install(&host);
    pr_care::install(&host);
    team::install(&host);
    integrations::install(&host);
    acp_registry::install(cx, &host);
    github::install(cx, &host);
    boxes::install(&host);
    cloud::install(cx, &host);
    usage::install(&host);
    usage_hubs::install(&host);
    limits::install(&host);
    move_chat::install(&host);
    rewind::install(&host);
    goal::install(&host);
    compare::install(&host);
    sessions::install(cx, &host);
    updates::install(&host);
    projects::install(&host);
    skill_sync::install(&host);
    files::install(cx, &host);
    completion::install(&host);
    tool_details::install(&host);
    appshots::install(cx, &host);
    terminal::install(cx, &host);
    session_home::install(&host);
    environment::install(&host);
    pr_guide::install(&host);
    engine_update::install(cx, &host);
    chat::install(cx, &host);
    dictation::install(cx, &host);
    voice_call::install(cx, &host);
    visuals::install(cx, &host);
    settings::install(cx, &host);
    fonts::install(&host);
    about::install(cx, &host);
    links::install(&host);
    autostart::install(&host);
    themes::install(cx, &host);
    dock::install(cx, &host);
    host
}

fn selected(ui: &Ui) -> Value {
    if !ui.has_text_selection() {
        return Value::Nil;
    }
    let text = ui.selected_text();
    let mut lines: Vec<Rect> = Vec::new();
    if let Some((anchor, focus)) = ui.text_selection() {
        let scene = ui.scene.borrow();
        for node in [anchor.node, focus.node] {
            if !scene.contains(node) {
                continue;
            }
            let at = scene.bounds(node);
            if let Some(highlight) = scene.text_highlight(node) {
                lines.extend(highlight.rects.iter().map(|r| Rect {
                    x: at.x + r.x,
                    y: at.y + r.y,
                    ..*r
                }));
            }
        }
    }
    let line = |r: &Rect| {
        let n = |v: f32| Value::from(f64::from(v));
        Value::record([
            ("x", n(r.x)),
            ("y", n(r.y)),
            ("w", n(r.width)),
            ("h", n(r.height)),
        ])
    };
    let mut fields = vec![("text", Value::from(text.as_str()))];
    if let Some(top) = lines.iter().min_by(|a, b| a.y.total_cmp(&b.y)) {
        fields.push(("top", line(top)));
    }
    if let Some(bottom) = lines.iter().max_by(|a, b| a.y.total_cmp(&b.y)) {
        fields.push(("bottom", line(bottom)));
    }
    Value::record(fields)
}

#[cfg(target_os = "macos")]
fn set_appearance(_window: &zgx_desktop::WindowHandle, dark: Option<bool>) {
    use objc2::{class, msg_send, runtime::AnyObject};
    use objc2_foundation::NSString;
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let appearance: *mut AnyObject = match dark {
            Some(dark) => {
                let name = NSString::from_str(if dark {
                    "NSAppearanceNameDarkAqua"
                } else {
                    "NSAppearanceNameAqua"
                });
                msg_send![class!(NSAppearance), appearanceNamed: &*name]
            }
            None => std::ptr::null_mut(),
        };
        let _: () = msg_send![app, setAppearance: appearance];
    }
}

#[cfg(not(target_os = "macos"))]
fn set_appearance(window: &zgx_desktop::WindowHandle, dark: Option<bool>) {
    use zgx::theme::Appearance;
    window.set_theme(dark.map(|dark| if dark { Appearance::Dark } else { Appearance::Light }));
}

fn selection_platform(cx: &mut WindowContext, host: &ScriptHost) -> Rc<RefCell<Option<PlatformService>>> {
    let platform: Rc<RefCell<Option<PlatformService>>> = Rc::default();
    let (ui, service) = (cx.ui.downgrade(), platform.clone());
    host.action("copy_selection", move |_| {
        if let (Some(ui), Some(service)) = (ui.upgrade(), &*service.borrow()) {
            service.0.set_clipboard_rich_text(ui.selected_text(), ui.selected_html());
        }
    });
    let (ui, service) = (cx.ui.downgrade(), platform.clone());
    host.action("look_up_selection", move |_| {
        if let (Some(ui), Some(service)) = (ui.upgrade(), &*service.borrow()) {
            ui.look_up_selection(service);
        }
    });
    let ui = cx.ui.downgrade();
    host.action("select_all", move |_| {
        if let Some(ui) = ui.upgrade()
            && let Some((anchor, _)) = ui.text_selection()
        {
            ui.select_all_text(anchor.node);
        }
    });
    platform
}

fn serve_sheet(cx: &mut WindowContext, host: ScriptHost, entry: &str, inspect: bool) -> zgx::compose::ViewHandle {
    serve_with(cx, host, entry, inspect, None, menu_bar::Role::Sheet)
}

fn serve_with(
    cx: &mut WindowContext,
    host: ScriptHost,
    entry: &str,
    inspect: bool,
    chrome: Option<zgx::compose::View>,
    role: menu_bar::Role,
) -> zgx::compose::ViewHandle {
    zgx::profile::mark("loading scripts");
    let _ = host.reload();
    cx.tasks.spawn(host.watch(Duration::from_millis(250)));
    if zgx::profile::enabled() {
        let (compiled, _, _, hits, _) = zgx_script::compile_ahead_counts();
        zgx::profile::mark(&format!("scripts loaded ({compiled} precompiled, {hits} hits)"));
    }
    if inspect {
        zgx_script::inspect::prepare();
    }
    #[cfg(target_os = "macos")]
    cx.ui.input.set_drag_threshold(6.);
    let platform = selection_platform(cx, &host);
    editor_menu::install(&host, cx.ui.downgrade(), platform.clone());
    images::install(&host, platform.clone());
    pasted::install(&host, platform.clone());
    favicons::install(&host);
    previews::install(&host);
    device_ports::install(&host);
    box_web::install(&host);
    let looks_up = host.shared("looks_up", false);
    let view = host.view();
    let handle = cx.render(component(move |cx| {
        let found = cx.try_service::<PlatformService>().map(|p| (*p).clone());
        looks_up.set(Value::from(found.as_ref().is_some_and(|p| p.0.looks_up())));
        *platform.borrow_mut() = found;
        match chrome {
            Some(chrome) => plugins::host_bar::compose(chrome, view),
            None => view,
        }
    }));
    let devtools = if inspect {
        let session = zgx_script::inspect::Session::new(
            &cx.ui,
            handle.clone(),
            &host,
            Some(cx.inspector.clone()),
        );
        let tasks = cx.tasks.clone();
        match zgx_script::inspect::serve(session, entry, move |task| tasks.spawn(task)) {
            Ok(server) => {
                eprintln!("wavex-zgx: devtools for {entry} at {}", server.path().display());
                Some(server)
            }
            Err(error) => {
                eprintln!("wavex-zgx: devtools: {error}");
                None
            }
        }
    } else {
        None
    };
    let commands = serve_commands(cx, &host, role);
    let reloading: Rc<RefCell<Option<ScriptHost>>> = Rc::new(RefCell::new(Some(host.clone())));
    let (slot, tasks) = (reloading.clone(), cx.tasks.clone());
    host.action("app.reload_interface", move |_| {
        let slot = slot.clone();
        tasks.spawn(async move {
            let host = slot.borrow().clone();
            if let Some(host) = host
                && let Err(error) = host.reload()
            {
                eprintln!("wavex-zgx: reload interface: {error}");
            }
        });
    });
    let (slot, tasks) = (reloading.clone(), cx.tasks.clone());
    host.action("app.run_menu_command", move |id| {
        let Value::Str(id) = id else { return };
        let slot = slot.clone();
        tasks.spawn(async move {
            let host = slot.borrow().clone();
            if let Some(host) = host {
                run_menu_command(&host, &id);
            }
        });
    });
    let corner = cfg!(windows).then(|| {
        let info = &cx.window_info;
        let (radius, fullscreen, bounds) = (info.corner_radius.clone(), info.fullscreen.clone(), info.bounds.clone());
        let told = host.shared("window.corner_radius", Value::Nil);
        cx.ui.runtime.effect(move || {
            let square = fullscreen.get() || bounds.with(fills_work_area);
            told.set(Value::from(if square { 0. } else { radius.get() }));
        })
    });
    let keep = RefCell::new(Some((host, devtools, commands, corner)));
    cx.on_closed(move || {
        reloading.borrow_mut().take();
        if let Some((host, devtools, commands, corner)) = keep.borrow_mut().take() {
            host.shared("app.closing", Value::Bool(false))
                .set(Value::Bool(true));
            host.save();
            drop(devtools);
            drop(commands);
            drop(corner);
        }
    });
    handle
}

#[cfg(windows)]
fn fills_work_area(bounds: &zgx_desktop::WindowBounds) -> bool {
    use windows_sys::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
    };
    let Some((x, y)) = bounds.position else { return false };
    let (w, h) = (bounds.size.0 as i32, bounds.size.1 as i32);
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let found = unsafe { GetMonitorInfoW(MonitorFromPoint(POINT { x: x + w / 2, y: y + h / 2 }, MONITOR_DEFAULTTONEAREST), &mut info) } != 0;
    let work = info.rcWork;
    found && ((work.right - work.left) - w).abs() <= 1 && ((work.bottom - work.top) - h).abs() <= 1
}
#[cfg(not(windows))]
fn fills_work_area(_bounds: &zgx_desktop::WindowBounds) -> bool {
    false
}

fn serve_commands(cx: &mut WindowContext, host: &ScriptHost, role: menu_bar::Role) -> (menu_bar::Served, Option<zgx::reactive::Effect>) {
    let preview = cx.ui.runtime.signal(plugins::preview::current());
    let heard = preview.clone();
    plugins::preview::on_change(move |now| {
        heard.set(now.cloned());
    });
    let listing = (role == menu_bar::Role::Bar).then(|| {
        let listed = host.shared("app.menu_commands", Value::List(Rc::from([])));
        let (commands, reserved, from, preview) = (host.commands(), host.reserved_keys(), host.clone(), preview.clone());
        cx.ui.runtime.effect(move || {
            let commands = commands.get();
            let reserved = reserved.get();
            let bar = preview.with(|preview| menu_bar::Bar::of(&commands, &reserved, &from.dropped_shortcuts(), preview.as_ref()));
            listed.set(palette_commands(&bar.menus, &commands));
        })
    });
    let served = menu_bar::of(&cx.windows).serve(&cx.ui.runtime, host, preview, role);
    let run = host.clone();
    cx.on_menu_action(move |action| {
        if action.0.starts_with(menu_bar::HOST_COMMANDS) {
            plugins::host_command(&action.0);
            return;
        }
        if role == menu_bar::Role::Sheet {
            return;
        }
        if !run.run_command(&action.0) {
            eprintln!("wavex-zgx: menus: {} chosen, but no command of this window runs it", action.0);
        }
    });
    (served, listing)
}

fn palette_commands(bar: &[zgx_desktop::AppMenu], all: &[zgx_script::Command]) -> Value {
    fn walk(menu: &str, entries: &[zgx_desktop::AppMenuEntry], all: &[zgx_script::Command], out: &mut Vec<Value>) {
        for entry in entries {
            match entry {
                zgx_desktop::AppMenuEntry::Item { label, action, accelerator, .. } if action.0 != plugins::KEEP_TEMPLATE => {
                    let key = accelerator.as_ref().and_then(|_| match all.iter().find(|c| c.id == action.0) {
                        Some(command) => command.key.clone(),
                        None => (action.0 == plugins::USE_WAVEX_TEMPLATE).then(|| menu_bar::DEFAULT_INTERFACE_KEY.to_string()),
                    });
                    let mut fields = vec![("id", Value::from(action.0.as_str())), ("title", Value::from(label.as_str())), ("menu", Value::from(menu))];
                    if let Some(key) = key {
                        fields.push(("key", Value::from(key.as_str())));
                    }
                    out.push(Value::record(fields));
                }
                zgx_desktop::AppMenuEntry::Submenu(sub) => walk(&sub.label, &sub.entries, all, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for menu in bar {
        walk(&menu.label, &menu.entries, all, &mut out);
    }
    Value::List(out.into())
}

fn run_menu_command(host: &ScriptHost, id: &str) {
    if id.starts_with(menu_bar::HOST_COMMANDS) {
        if id == plugins::USE_WAVEX_TEMPLATE {
            plugins::host_command(id);
        }
        return;
    }
    if id.contains('/') && plugins::preview::current().is_some() {
        eprintln!("wavex-zgx: {id} waits until the template in preview is kept");
        return;
    }
    host.run_command(id);
}

fn wavex_glass() -> Glass {
    Glass::new(GlassMaterial::UnderWindowBackground).plain()
}

fn wavex_window(width: f64, height: f64) -> WindowOptions {
    WindowOptions {
        title: "Wavex".into(),
        width,
        height,
        decorations: cfg!(target_os = "macos"),
        titlebar: Titlebar::Inset,
        // Glass implies a transparent surface, which rules out zgx's 1x raster.
        glass: (!zgx_gpu::software_only()).then(wavex_glass),
        caption_height: Some(38.),
        ..Default::default()
    }
}

fn onboarding_window() -> WindowOptions {
    WindowOptions {
        resizable: false,
        ..wavex_window(ONBOARDING_SIZE.0, ONBOARDING_SIZE.1)
    }
}

fn main_window() -> WindowOptions {
    placed(WindowOptions {
        min_size: Some((760., 500.)),
        frame_autosave: Some("wavex-zgx-main".into()),
        ..wavex_window(1240., 820.)
    })
}

fn placed(mut options: WindowOptions) -> WindowOptions {
    let Some(frame) = std::env::var("WAVEX_ZGX_FRAME").ok() else {
        return options;
    };
    let n: Vec<f64> = frame.split(',').filter_map(|v| v.trim().parse().ok()).collect();
    if let [x, y, w, h, scale] = n[..] {
        options.width = w / scale.max(1.);
        options.height = h / scale.max(1.);
        options.frame_autosave = None;
        options.bounds = Some(WindowBounds {
            position: Some((x as i32, y as i32)),
            size: (w as u32, h as u32),
        });
    }
    options
}

fn gallery_window() -> WindowOptions {
    WindowOptions {
        min_size: Some((900., 560.)),
        frame_autosave: Some("wavex-zgx-gallery".into()),
        ..wavex_window(1240., 820.)
    }
}

fn ui_dir() -> PathBuf {
    find_ui().expect("The UI was checked at startup")
}

fn find_ui() -> Result<PathBuf, &'static str> {
    if let Some(dir) = dev::smoke_switch("WAVEX_ZGX_UI") {
        return Ok(PathBuf::from(dir));
    }
    #[cfg(any(test, not(feature = "beta")))]
    let checkout = Some(env!("CARGO_MANIFEST_DIR"));
    #[cfg(all(feature = "beta", not(test)))]
    let checkout = None;
    ui_from(bundled_ui(), checkout)
}

fn ui_from(bundle: Option<PathBuf>, checkout: Option<&str>) -> Result<PathBuf, &'static str> {
    bundle
        .or_else(|| checkout.map(|dir| PathBuf::from(dir).join("ui")))
        .ok_or("Wavex could not find its bundled interface (ui/app.luau).")
}

fn bundled_ui() -> Option<PathBuf> {
    static BUNDLED: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    BUNDLED
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let dir = exe.parent()?;
            let ui = if cfg!(target_os = "macos") {
                dir.parent()?.join("Resources").join("ui")
            } else if cfg!(windows) {
                windows_version_files(dir)?.join("ui")
            } else {
                dir.join("ui")
            };
            ui.join("app.luau").is_file().then_some(ui)
        })
        .clone()
}

fn windows_version_files(dir: &std::path::Path) -> Option<PathBuf> {
    #[cfg(windows)]
    return Some(wavex_update::windows::version_files(dir, about::APP_VERSION));
    #[cfg(not(windows))]
    {
        let _ = dir;
        None
    }
}

fn fonts() -> impl Iterator<Item = Result<FontData, Box<dyn std::error::Error>>> {
    [
        &include_bytes!("../fonts/Geist.ttf")[..],
        include_bytes!("../fonts/Geist-Italic.ttf"),
        include_bytes!("../fonts/Geist-Medium.ttf"),
        include_bytes!("../fonts/Geist-SemiBold.ttf"),
        include_bytes!("../fonts/Geist-Bold.ttf"),
        include_bytes!("../fonts/GeistMono.ttf"),
        include_bytes!("../fonts/GeistMono-Medium.ttf"),
        include_bytes!("../fonts/InstrumentSerif-Regular.ttf"),
        include_bytes!("../fonts/InstrumentSerif-Italic.ttf"),
    ]
    .into_iter()
    .map(|bytes| FontData::new(Arc::<[u8]>::from(bytes)).map_err(Into::into))
}

#[cfg(test)]
mod ui_path_tests {
    use super::{PathBuf, ui_from};

    #[test]
    fn a_packaged_app_requires_its_own_ui() {
        assert!(ui_from(None, None).is_err());
        let bundle = PathBuf::from("bundle").join("ui");
        assert_eq!(ui_from(Some(bundle.clone()), None).unwrap(), bundle);
    }

    #[test]
    fn the_checkout_is_only_used_when_no_bundle_was_found() {
        let bundle = PathBuf::from("bundle").join("ui");
        assert_eq!(ui_from(Some(bundle.clone()), Some("checkout")).unwrap(), bundle);
        assert_eq!(ui_from(None, Some("checkout")).unwrap(), PathBuf::from("checkout").join("ui"));
    }
}

#[cfg(test)]
mod glass_tests {
    #[test]
    fn software_windows_allow_the_raster() {
        let options = super::wavex_window(1240., 820.);
        assert_eq!(options.is_transparent(), !zgx_gpu::software_only());
        assert_eq!(options.renderer, None);
    }

    #[test]
    fn the_window_s_glass_is_plain_everywhere() {
        let glass = super::wavex_glass();
        assert_eq!(glass.material, super::GlassMaterial::UnderWindowBackground);
        assert!(glass.plain);
    }
}

#[cfg(test)]
mod background_tests {
    use super::{Background, background_start};

    #[test]
    fn a_start_at_sign_in_opens_no_main_window() {
        // Every outcome there is: the dock alone, or nothing of the app's at all.
        assert_eq!(background_start(false, true), Background::EngineAlone);
        assert_eq!(background_start(false, false), Background::EngineAlone);
        assert_eq!(background_start(true, true), Background::Dock);
        // The dock turned on in a setup that was never finished: it waits for setup.
        assert_eq!(background_start(true, false), Background::EngineAlone);
    }

    #[test]
    fn the_dock_alone_is_the_docks_window_and_not_the_apps() {
        let (dock, main) = (crate::dock::options(), super::main_window());
        assert_eq!(dock.title, crate::dock::TITLE);
        assert_ne!(dock.title, main.title);
        assert!(!dock.visible && !dock.decorations, "nothing shows until there are agents to show");
        assert!(main.frame_autosave.is_some() && dock.frame_autosave.is_none());
    }

    #[test]
    fn the_command_line_knows_no_background_argument_of_its_own() {
        // main.rs takes the argument before the command line's parser sees it. Should the parser learn one of that
        // name, the two must be made one.
        let parsed = wavex_cli::command("0.0.0").try_get_matches_from(["wavex", crate::autostart::FLAG]);
        assert!(parsed.is_err(), "wavex_cli takes --background now: let it tell main.rs instead of main.rs asking first");
    }
}

#[cfg(test)]
mod welcome_tests {
    #[test]
    fn the_welcome_is_for_who_had_finished_setup_and_only_once() {
        assert!(super::welcome_due(true, false));
        assert!(!super::welcome_due(true, true));
        assert!(!super::welcome_due(false, false));
    }

    #[test]
    fn setup_finished_without_an_account_opens_the_main_window() {
        use super::{Opening, opening};
        assert_eq!(opening(false, false, false, true, true), Opening::Main);
        assert_eq!(opening(false, false, false, false, true), Opening::Setup);
        assert_eq!(opening(true, false, false, true, true), Opening::Main);
        assert_eq!(opening(true, false, false, false, true), Opening::Setup);
        assert_eq!(opening(true, true, false, true, true), Opening::Welcome);
        assert_eq!(opening(true, true, true, true, true), Opening::Main);
    }

    #[test]
    fn what_3_0_added_is_shown_once_to_who_finished_setup_before_it() {
        use super::{Opening, opening};
        // Signed in or not: setup was finished, and its new steps weren't seen.
        assert_eq!(opening(true, true, true, true, false), Opening::News);
        assert_eq!(opening(false, false, false, true, false), Opening::News);
        assert_eq!(opening(true, true, true, true, true), Opening::Main);
        // A first setup has the new steps in it, and the welcome goes through them too.
        assert_eq!(opening(true, false, false, false, false), Opening::Setup);
        assert_eq!(opening(false, false, false, false, false), Opening::Setup);
        assert_eq!(opening(true, true, false, true, false), Opening::Welcome);
    }
}
