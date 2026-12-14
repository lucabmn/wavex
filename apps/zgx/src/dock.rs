//! The agent dock: a narrow window at the screen's edge with the person's
//! agents in it, how each is doing and what waits for the person, which
//! opens the app where a click says. Off until the person turns it on
//! (Settings → General): then there is no window and nothing runs for it.
//! While it is on, closing the main window leaves the app running behind the
//! dock, with an icon in the tray to open or quit it (`tray.rs`).
//!
//! The window is zgx's: transparent, frameless, over other windows. What zgx
//! can't say of a window yet is `dock_win32.rs` on Windows (no taskbar
//! button, no focus taken, a shape the pointer goes through); macOS has the
//! window without those, and Linux has no dock (zgx-asks/dock-window).
//!
//! Its host is a small one of its own, not the main window's: several of the
//! main window's modules keep one window's state per process, and the dock
//! is open beside it.

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

use zgx_desktop::{TaskSpawner, WindowBounds, WindowContext, WindowFactory, WindowHandle, WindowInfo, WindowLevel, WindowOptions};
use zgx_script::{ScriptHost, Shared, Value};

use crate::auth::text;
use crate::links::{self, Target};
use crate::tray::{self, Tray};

/// The window's title: what a screen reader says of it, and how the Windows
/// bridge finds it.
pub const TITLE: &str = "Wavex Dock";
pub(crate) const ENTRY: &str = "dock.luau";
/// The dock with made-up agents, for looking at it in a development build
/// (`wavex-zgx fixture=dock_fixture.luau`).
pub const FIXTURE: &str = "dock_fixture.luau";
/// The window before its content says how large it is.
const SIZE: (f64, f64) = (320., 480.);
/// How tall the content may be before the desktop's size is known, in points.
const ROOM: f64 = 640.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
}

impl Edge {
    fn name(self) -> &'static str {
        match self {
            Edge::Left => "left",
            Edge::Right => "right",
        }
    }
}

/// What the person chose for the dock: whether it shows, and where they left it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    pub edge: Edge,
    /// How far down its edge it stands: 0 at the top, 1 at the bottom.
    pub at: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self { on: false, edge: Edge::Right, at: 0.5 }
    }
}

impl Settings {
    /// What a file says; whatever it doesn't say, or says wrongly, is the default.
    fn read(text: &str) -> Self {
        let kept: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
        let default = Self::default();
        Self {
            on: kept["on"].as_bool().unwrap_or(default.on),
            edge: match kept["edge"].as_str() {
                Some("left") => Edge::Left,
                _ => default.edge,
            },
            at: kept["at"].as_f64().filter(|at| at.is_finite()).map_or(default.at, |at| at.clamp(0., 1.)),
        }
    }

    fn written(&self) -> String {
        serde_json::json!({ "on": self.on, "edge": self.edge.name(), "at": self.at }).to_string()
    }
}

fn settings_file() -> Option<PathBuf> {
    zgx_script::app_data_dir(crate::APP_ID).map(|dir| dir.join("dock.json"))
}

fn load() -> Settings {
    settings_file().and_then(|path| std::fs::read_to_string(path).ok()).map(|text| Settings::read(&text)).unwrap_or_default()
}

fn save(settings: &Settings) {
    let Some(path) = settings_file() else { return };
    let _ = path.parent().map(std::fs::create_dir_all);
    if let Err(error) = std::fs::write(&path, settings.written()) {
        eprintln!("wavex-zgx: dock: its place wasn't remembered: {error}");
    }
}

/// A rectangle in the desktop's pixels: left, top, right, bottom.
type Edges = (i32, i32, i32, i32);

/// Where a window of `size` stands in `work`: against its edge, `at` of the
/// way down the room that is left.
fn placed(work: Edges, size: (i32, i32), edge: Edge, at: f64) -> (i32, i32) {
    let x = match edge {
        Edge::Left => work.0,
        Edge::Right => work.2 - size.0,
    };
    let room = (work.3 - work.1 - size.1).max(0);
    (x, work.1 + (f64::from(room) * at.clamp(0., 1.)).round() as i32)
}

/// The edge and the height a window let go at `frame` belongs to.
fn dropped(work: Edges, frame: Edges) -> (Edge, f64) {
    let edge = if frame.0 + frame.2 < work.0 + work.2 { Edge::Left } else { Edge::Right };
    let room = (work.3 - work.1) - (frame.3 - frame.1);
    let at = if room > 0 { (f64::from(frame.1 - work.1) / f64::from(room)).clamp(0., 1.) } else { 0.5 };
    (edge, at)
}

/// A window dragged to `frame`, kept whole inside `work`.
#[cfg_attr(not(windows), allow(dead_code))]
fn kept_inside(work: Edges, frame: Edges) -> (i32, i32) {
    let (w, h) = (frame.2 - frame.0, frame.3 - frame.1);
    (frame.0.clamp(work.0, (work.2 - w).max(work.0)), frame.1.clamp(work.1, (work.3 - h).max(work.1)))
}

/// What the dock's content says of itself, in points: how many agents it
/// shows, how large it is, and which parts of it are there to be seen and
/// pressed (the rest of the window is air).
#[derive(Clone, Debug, Default, PartialEq)]
struct Layout {
    count: usize,
    size: (f64, f64),
    solid: Vec<[f64; 4]>,
}

impl Layout {
    fn read(said: &Value) -> Self {
        let number = |from: &Value, key: &str| from.field(key).and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(0.);
        Self {
            count: number(said, "count").max(0.) as usize,
            size: (number(said, "w"), number(said, "h")),
            solid: said
                .field("solid")
                .map(|rects| rects.list().iter().map(|r| [number(r, "x"), number(r, "y"), number(r, "w"), number(r, "h")]).collect())
                .unwrap_or_default(),
        }
    }

    fn shows(&self) -> bool {
        self.count > 0 && self.size.0 >= 1. && self.size.1 >= 1.
    }

    /// Its solid parts in pixels, at `scale` pixels a point.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn solid_pixels(&self, scale: f64) -> Vec<Edges> {
        let px = |points: f64| (points * scale).round() as i32;
        self.solid.iter().map(|[x, y, w, h]| (px(*x), px(*y), px(x + w), px(y + h))).collect()
    }
}

/// Where the dock sends the app: an agent's page, what needs the person, or
/// just to the front.
fn target_of(said: &Value) -> Option<Target> {
    if let Some(agent) = said.field("agent").map(text).filter(|id| !id.is_empty()) {
        return Some(Target::Agent(agent));
    }
    said.field("needs").is_some_and(Value::truthy).then_some(Target::NeedsYou)
}

fn words_of(said: &Value) -> tray::Words {
    let defaults = tray::Words::default();
    let word = |key: &str, default: String| said.field(key).map(text).filter(|word| !word.is_empty()).unwrap_or(default);
    tray::Words {
        open: word("open", defaults.open),
        off: word("off", defaults.off),
        quit: word("quit", defaults.quit),
        tip: word("tip", defaults.tip),
    }
}

struct Main {
    id: u64,
    window: WindowHandle,
    tasks: TaskSpawner,
}

/// The dock while it is open.
struct Open {
    window: WindowHandle,
    tasks: TaskSpawner,
    layout: RefCell<Layout>,
    /// The size the window was last given.
    sized: Cell<(f64, f64)>,
    shown: Cell<bool>,
    /// Whether the window exists for the system yet (zgx makes it after its
    /// content), and the display it is on.
    info: WindowInfo,
    /// The place and size last asked of zgx for it.
    asked: Cell<Option<((i32, i32), (u32, u32))>>,
    /// The pointer and the window's corner as a drag began.
    grab: Cell<Option<((i32, i32), (i32, i32))>>,
    tray: RefCell<Option<Tray>>,
    #[cfg(windows)]
    native: Cell<Option<crate::dock_win32::Native>>,
}

#[cfg(windows)]
impl Open {
    /// The window as Windows knows it, made a floating one the first time it is found.
    fn native(&self) -> Option<crate::dock_win32::Native> {
        if self.native.get().is_none()
            && let Some(found) = crate::dock_win32::Native::find(TITLE)
        {
            found.float();
            self.native.set(Some(found));
        }
        self.native.get()
    }
}

struct Dock {
    settings: Cell<Settings>,
    /// `dock`, as every window's scripts read it.
    shared: RefCell<Vec<Shared>>,
    /// The language the main window shows, for the dock to show too.
    locale: RefCell<String>,
    locale_shared: RefCell<Option<Shared>>,
    windows: RefCell<Option<WindowFactory>>,
    main: RefCell<Option<Main>>,
    next_main: Cell<u64>,
    open: RefCell<Option<Rc<Open>>>,
    opening: Cell<bool>,
    words: RefCell<tray::Words>,
    /// A development build showing the dock from a fixture: it opens no main window.
    preview: Cell<bool>,
}

thread_local! {
    static DOCK: Rc<Dock> = Rc::new(Dock::new(load()));
}

/// Whether this system has a dock. Linux has none: Wayland gives a window no
/// place of its own choosing.
const AVAILABLE: bool = cfg!(any(windows, target_os = "macos"));
/// Whether the window can be cut to its content, with room in it for what
/// shows beside an agent on hover. Without it the window is the strip alone.
const SHAPED: bool = cfg!(windows);

pub(crate) fn options() -> WindowOptions {
    WindowOptions {
        title: TITLE.into(),
        width: SIZE.0,
        height: SIZE.1,
        transparent: true,
        resizable: false,
        decorations: false,
        shadow: false,
        level: WindowLevel::AlwaysOnTop,
        // Shown once its content has said where its edges are.
        visible: false,
        ..Default::default()
    }
}

impl Dock {
    /// A dock with no window: one opens when it is on and the app has a window.
    fn new(settings: Settings) -> Self {
        Self {
            settings: Cell::new(settings),
            shared: RefCell::default(),
            locale: RefCell::new(String::new()),
            locale_shared: RefCell::default(),
            windows: RefCell::default(),
            main: RefCell::default(),
            next_main: Cell::new(0),
            open: RefCell::default(),
            opening: Cell::new(false),
            words: RefCell::new(tray::Words::default()),
            preview: Cell::new(false),
        }
    }

    /// Whether the dock's window opens with the app's.
    fn wanted(&self) -> bool {
        self.settings.get().on && AVAILABLE
    }

    fn value(&self) -> Value {
        let settings = self.settings.get();
        Value::record([
            ("on", Value::from(settings.on)),
            ("available", Value::from(AVAILABLE)),
            ("edge", Value::from(settings.edge.name())),
            ("shaped", Value::from(SHAPED)),
            ("room", Value::from(self.room())),
        ])
    }

    fn publish(&self) {
        let value = self.value();
        for shared in self.shared.borrow().iter() {
            shared.set(value.clone());
        }
    }

    /// How tall the dock may be, in points: the desktop's height without the taskbar.
    fn room(&self) -> f64 {
        #[cfg(windows)]
        if let Some(native) = self.open.borrow().as_ref().and_then(|open| open.native.get())
            && let Some(work) = native.work_area()
        {
            return f64::from(work.3 - work.1) / native.scale();
        }
        ROOM
    }

    fn main_window(&self) -> Option<WindowHandle> {
        self.main.borrow().as_ref().map(|main| main.window.clone()).filter(|window| !window.is_closed())
    }

    fn set(self: &Rc<Self>, on: bool) {
        let mut settings = self.settings.get();
        if settings.on == on || (on && !AVAILABLE) {
            return;
        }
        settings.on = on;
        self.settings.set(settings);
        save(&settings);
        self.publish();
        if !on {
            self.close();
        } else if self.opens_beside() {
            self.open(ENTRY);
        }
    }

    /// Whether a dock that was just turned on opens now. It opens beside the main window: turned on in setup, it
    /// waits for the main window setup ends in, as a click in it would open that window over setup.
    fn opens_beside(&self) -> bool {
        self.main_window().is_some()
    }

    fn open(self: &Rc<Self>, entry: &'static str) {
        if self.open.borrow().is_some() || self.opening.replace(true) {
            return;
        }
        let Some(windows) = self.windows.borrow().clone() else {
            self.opening.set(false);
            return;
        };
        let me = Rc::downgrade(self);
        windows.open(options(), move |cx| {
            if let Some(dock) = me.upgrade() {
                dock.opening.set(false);
                dock.build(cx, entry);
            }
        });
    }

    fn close(self: &Rc<Self>) {
        let Some(open) = self.open.borrow_mut().take() else { return };
        // Without the dock the app is its window: with none open it would end here, unasked.
        if self.main_window().is_none() {
            self.show_main(None);
        }
        open.window.close();
    }

    fn build(self: &Rc<Self>, cx: &mut WindowContext, entry: &'static str) {
        let path = crate::ui_dir().join(entry);
        let host = crate::plugins::lend_design_system(
            ScriptHost::new(&cx.ui.runtime, path.clone()).app_id(crate::APP_ID).limits(crate::script_limits()),
            &path,
        );
        crate::errors::attach_host(&host, entry);
        host.window_size(cx.viewport.clone());
        host.shared("platform", std::env::consts::OS);
        host.shared("window", "dock");
        crate::transparency::install(cx, &host);
        crate::roster::install(&host);
        crate::integrations::install(&host);
        // What agents ask of this computer's MCP servers counts with what needs the person.
        crate::mcp::install(&host);
        crate::sessions::install(cx, &host);
        // The call button: the same call the main window's pages start and its card shows, which goes on here
        // when that window closes.
        crate::voice_call::install(cx, &host);

        let open = Rc::new(Open {
            window: cx.window.clone(),
            tasks: cx.tasks.clone(),
            layout: RefCell::default(),
            sized: Cell::new(SIZE),
            shown: Cell::new(false),
            info: cx.window_info.clone(),
            asked: Cell::new(None),
            grab: Cell::new(None),
            tray: RefCell::new(None),
            #[cfg(windows)]
            native: Cell::new(None),
        });
        *self.open.borrow_mut() = Some(open.clone());
        self.shared.borrow_mut().push(host.shared("dock", self.value()));
        *self.locale_shared.borrow_mut() = Some(host.shared("dock.locale", self.locale.borrow().as_str()));

        let (me, at) = (Rc::downgrade(self), Rc::downgrade(&open));
        host.action("dock.layout", move |said| {
            if let (Some(dock), Some(open)) = (me.upgrade(), at.upgrade()) {
                dock.laid_out(&open, Layout::read(&said));
            }
        });
        let me = Rc::downgrade(self);
        host.action("dock.open", move |said| {
            if let Some(dock) = me.upgrade() {
                dock.show_main(target_of(&said));
            }
        });
        let (me, at) = (Rc::downgrade(self), Rc::downgrade(&open));
        host.action("dock.drag", move |phase| {
            if let (Some(dock), Some(open)) = (me.upgrade(), at.upgrade()) {
                dock.dragged(&open, &text(&phase));
            }
        });
        let (me, at) = (Rc::downgrade(self), Rc::downgrade(&open));
        host.action("dock.words", move |said| {
            let words = words_of(&said);
            if let Some(open) = at.upgrade()
                && let Some(tray) = &*open.tray.borrow()
            {
                tray.set_words(words.clone());
            }
            if let Some(dock) = me.upgrade() {
                *dock.words.borrow_mut() = words;
            }
        });

        // The tray tells from inside its own window's messages: what it
        // asks for happens a turn later, when dropping the tray is safe.
        let (me, tasks) = (Rc::downgrade(self), cx.tasks.clone());
        *open.tray.borrow_mut() = Tray::show(self.words.borrow().clone(), move |chosen| {
            let me = me.clone();
            tasks.spawn(async move {
                if let Some(dock) = me.upgrade() {
                    dock.chosen(chosen);
                }
            });
        });

        // The window is arranged once it exists, and again whenever it was
        // sized or moved: its place follows its size.
        let (me, at, bounds, ready) =
            (Rc::downgrade(self), Rc::downgrade(&open), cx.window_info.bounds.clone(), cx.window_info.ready.clone());
        let follow = cx.ui.runtime.effect(move || {
            ready.get();
            bounds.get();
            if let (Some(dock), Some(open)) = (me.upgrade(), at.upgrade()) {
                dock.arrange(&open);
            }
        });

        crate::serve_sheet(cx, host, entry, false);
        self.publish();

        let me = Rc::downgrade(self);
        cx.on_closed(move || {
            drop(follow);
            let Some(dock) = me.upgrade() else { return };
            dock.open.borrow_mut().take();
            dock.locale_shared.borrow_mut().take();
            // The engine's connection ran on this window if the main one was closed over it.
            if let Some(main) = &*dock.main.borrow()
                && !main.window.is_closed()
            {
                crate::engine::keep_on(main.tasks.clone(), main.window.clone());
            }
        });
    }

    fn laid_out(&self, open: &Open, layout: Layout) {
        *open.layout.borrow_mut() = layout;
        self.arrange(open);
    }

    /// Sizes, cuts, places and shows the window as its content last said;
    /// hides it while there are no agents to show.
    fn arrange(&self, open: &Open) {
        let layout = open.layout.borrow().clone();
        if !layout.shows() {
            if open.shown.replace(false) {
                open.window.set_visible(false);
            }
            return;
        }
        // Shown before it floats, it would take the focus and a taskbar button.
        if !open.info.ready.with_untracked(|ready| *ready) {
            return;
        }
        #[cfg(windows)]
        if open.native().is_none() && !open.shown.get() {
            eprintln!("wavex-zgx: dock: its window wasn't found; it has a taskbar button and takes focus");
        }
        if open.sized.replace(layout.size) != layout.size {
            open.window.set_inner_size(layout.size.0, layout.size.1);
        }
        self.place(open);
        if !open.shown.replace(true) {
            open.window.set_visible(true);
        }
    }

    /// Cuts the window to its content, where it can be, and stands it
    /// against its edge where the person left it.
    fn place(&self, open: &Open) {
        #[cfg(windows)]
        if let Some(native) = open.native() {
            let layout = open.layout.borrow();
            native.shape(&layout.solid_pixels(native.scale()));
            if open.grab.get().is_some() {
                return;
            }
            if let (Some(frame), Some(work)) = (native.frame(), native.work_area()) {
                let settings = self.settings.get();
                let (x, y) = placed(work, (frame.2 - frame.0, frame.3 - frame.1), settings.edge, settings.at);
                if (x, y) != (frame.0, frame.1) {
                    native.move_to(x, y);
                }
            }
            return;
        }
        self.place_by_zgx(open);
    }

    /// The same through zgx alone, on the display the window is on: every
    /// system but Windows. zgx tells a display's whole area, not what its
    /// menu bar and Dock leave free (zgx-asks/dock-window).
    fn place_by_zgx(&self, open: &Open) {
        let info = &open.info;
        let displays = info.displays.with_untracked(Clone::clone);
        let on = info.current_display.with_untracked(|on| *on);
        let Some(display) = on.and_then(|on| displays.get(on)).or_else(|| displays.iter().find(|display| display.primary)) else {
            return;
        };
        let layout = open.layout.borrow();
        let pixels = |points: f64| (points * display.scale_factor).round().max(1.) as u32;
        let size = (pixels(layout.size.0), pixels(layout.size.1));
        let (left, top) = display.position;
        let work = (left, top, left + display.size.0 as i32, top + display.size.1 as i32);
        let settings = self.settings.get();
        let wanted = placed(work, (size.0 as i32, size.1 as i32), settings.edge, settings.at);
        // Asked once for each place: a system that stands the window elsewhere isn't argued with.
        if open.asked.replace(Some((wanted, size))) != Some((wanted, size)) {
            open.window.set_bounds(WindowBounds { position: Some(wanted), size });
        }
    }

    #[cfg(windows)]
    fn dragged(&self, open: &Open, phase: &str) {
        let Some(native) = open.native() else { return };
        let (Some(pointer), Some(frame), Some(work)) = (crate::dock_win32::pointer(), native.frame(), native.work_area()) else {
            return;
        };
        match phase {
            "start" => open.grab.set(Some((pointer, (frame.0, frame.1)))),
            "move" => {
                let Some((from, corner)) = open.grab.get() else { return };
                let (x, y) = (corner.0 + pointer.0 - from.0, corner.1 + pointer.1 - from.1);
                let (x, y) = kept_inside(work, (x, y, x + frame.2 - frame.0, y + frame.3 - frame.1));
                native.move_to(x, y);
            }
            _ => {
                if open.grab.take().is_none() {
                    return;
                }
                let mut settings = self.settings.get();
                (settings.edge, settings.at) = dropped(work, frame);
                self.settings.set(settings);
                save(&settings);
                // Its content turns to its new edge, then says where its parts are.
                self.publish();
                self.place(open);
            }
        }
    }

    #[cfg(not(windows))]
    fn dragged(&self, open: &Open, phase: &str) {
        let _ = (open, phase, dropped as fn(Edges, Edges) -> (Edge, f64));
    }

    fn chosen(self: &Rc<Self>, chosen: tray::Chosen) {
        match chosen {
            tray::Chosen::Open => self.show_main(None),
            tray::Chosen::Off => {
                self.set(false);
                // A previewed dock was never turned on.
                self.close();
            }
            tray::Chosen::Quit => {
                if let Some(windows) = self.windows.borrow().clone() {
                    windows.quit();
                }
            }
        }
    }

    /// Brings the app's window to the front, open again if it was closed,
    /// at `target` if there is one.
    fn show_main(self: &Rc<Self>, target: Option<Target>) {
        if self.preview.get() {
            eprintln!("wavex-zgx: dock: a preview opens no window; asked for {target:?}");
            return;
        }
        match self.main_window() {
            Some(window) => {
                window.set_minimized(false);
                window.request_focus();
            }
            None => {
                let Some(windows) = self.windows.borrow().clone() else { return };
                // A window opened for nowhere follows no link from before it.
                links::settle();
                windows.open(crate::main_window(), |cx| crate::open_main(cx, false));
            }
        }
        if let Some(target) = target {
            links::show(target);
        }
    }

    fn main_closed(self: &Rc<Self>, id: u64) {
        if self.main.borrow().as_ref().is_none_or(|main| main.id != id) {
            return;
        }
        self.main.borrow_mut().take();
        // The engine's connection ran on the window that just closed, unless the dock already kept it.
        if let Some(open) = &*self.open.borrow() {
            crate::engine::keep_on(open.tasks.clone(), open.window.clone());
        }
    }

    fn set_locale(&self, locale: String) {
        if locale.is_empty() || *self.locale.borrow() == locale {
            return;
        }
        if let Some(shared) = &*self.locale_shared.borrow() {
            shared.set(Value::from(locale.as_str()));
        }
        *self.locale.borrow_mut() = locale;
    }
}

/// Lets a window's scripts read whether the dock is on and turn it on or
/// off: every window that could show Settings.
pub fn install(cx: &mut WindowContext, host: &ScriptHost) {
    let dock = DOCK.with(Rc::clone);
    dock.windows.borrow_mut().get_or_insert_with(|| cx.windows.clone());
    dock.shared.borrow_mut().push(host.shared("dock", dock.value()));
    let me = dock.clone();
    host.action("dock.set", move |on| me.set(on.truthy()));
    if crate::dev::ON {
        host.shared("dock.previewable", true);
        // The dock from its fixture, in a real window, with no engine and
        // nothing turned on: for looking at it while working on it.
        let me = dock.clone();
        host.action("dock.preview", move |_| {
            me.preview.set(true);
            me.open(FIXTURE);
        });
    }
}

/// Whether the dock is on, on a system that has one.
pub fn kept_on() -> bool {
    DOCK.with(|dock| dock.wanted())
}

/// The dock as the app's first and only window: a start at sign-in with the dock on (main.rs). The app is then as it
/// is once the main window was closed behind the dock: the tray's icon opens that window, and the engine's connection
/// runs here until it does.
pub fn open_alone(cx: &mut WindowContext) {
    let dock = DOCK.with(Rc::clone);
    dock.windows.borrow_mut().get_or_insert_with(|| cx.windows.clone());
    dock.build(cx, ENTRY);
    crate::engine::keep_on(cx.tasks.clone(), cx.window.clone());
}

/// Brings the app's main window to the front, opened again if it was closed, at `target` if there is one: for a
/// launch while Wavex runs, and a link from outside.
pub fn show_main(target: Option<Target>) {
    DOCK.with(Rc::clone).show_main(target);
}

/// The main window opened: the dock opens with it when it is on, shows its
/// language, and takes over what the app runs on when the window closes.
pub fn main_opened(cx: &mut WindowContext, host: &ScriptHost) {
    let dock = DOCK.with(Rc::clone);
    let id = dock.next_main.get();
    dock.next_main.set(id + 1);
    *dock.main.borrow_mut() = Some(Main { id, window: cx.window.clone(), tasks: cx.tasks.clone() });

    let (me, locale) = (Rc::downgrade(&dock), host.shared("wavex.locale", "en").signal());
    let follow = cx.ui.runtime.effect(move || {
        let now = locale.get();
        if let Some(dock) = me.upgrade() {
            dock.set_locale(text(&now));
        }
    });
    let me = Rc::downgrade(&dock);
    cx.on_closed(move || {
        drop(follow);
        if let Some(dock) = me.upgrade() {
            dock.main_closed(id);
        }
    });
    if dock.wanted() {
        dock.open(ENTRY);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn the_dock_is_off_until_the_person_turns_it_on() {
        assert_eq!(Settings::default(), Settings { on: false, edge: Edge::Right, at: 0.5 });
        assert_eq!(Settings::read(""), Settings::default());
        assert_eq!(Settings::read("not json"), Settings::default());
        assert_eq!(Settings::read(r#"{"on":"yes","edge":7,"at":"low"}"#), Settings::default());
    }

    #[test]
    fn where_the_dock_was_left_is_kept() {
        let left = Settings { on: true, edge: Edge::Left, at: 0.25 };
        assert_eq!(Settings::read(&left.written()), left);
        let right = Settings { on: false, edge: Edge::Right, at: 1. };
        assert_eq!(Settings::read(&right.written()), right);
        // A place outside the edge is the nearest one on it.
        assert_eq!(Settings::read(r#"{"on":true,"at":7}"#).at, 1.);
        assert_eq!(Settings::read(r#"{"on":true,"at":-2}"#).at, 0.);
    }

    #[test]
    fn the_dock_stands_against_its_edge_as_far_down_as_it_was_left() {
        // A 1920 by 1040 work area beside a second display to the left.
        let work = (-1920, 0, 0, 1040);
        assert_eq!(placed(work, (320, 400), Edge::Right, 0.5), (-320, 320));
        assert_eq!(placed(work, (320, 400), Edge::Left, 0.), (-1920, 0));
        assert_eq!(placed(work, (320, 400), Edge::Right, 1.), (-320, 640));
        // Taller than the room there is, it starts at the top.
        assert_eq!(placed(work, (320, 2000), Edge::Right, 0.5), (-320, 0));
    }

    #[test]
    fn a_dock_let_go_belongs_to_the_nearer_edge_at_its_height() {
        let work = (0, 0, 1920, 1040);
        assert_eq!(dropped(work, (100, 320, 420, 720)), (Edge::Left, 0.5));
        assert_eq!(dropped(work, (1500, 0, 1820, 400)), (Edge::Right, 0.));
        assert_eq!(dropped(work, (1500, 640, 1820, 1040)), (Edge::Right, 1.));
        // And where it is put back is where it was let go, against that edge.
        let (edge, at) = dropped(work, (1500, 200, 1820, 600));
        assert_eq!(placed(work, (320, 400), edge, at), (1600, 200));
        assert_eq!(kept_inside(work, (1800, -50, 2120, 350)), (1600, 0));
    }

    #[test]
    fn the_content_says_what_of_the_window_is_there() {
        let said = Value::from_json(r#"{"count":3,"w":320,"h":212,"solid":[{"x":260,"y":0,"w":60,"h":212},{"x":0,"y":40,"w":252,"h":64}]}"#)
            .expect("a table");
        let layout = Layout::read(&said);
        assert!(layout.shows());
        assert_eq!(layout.size, (320., 212.));
        assert_eq!(layout.solid_pixels(1.5), vec![(390, 0, 480, 318), (0, 60, 378, 156)]);
        // No agents, nothing to show.
        assert!(!Layout::read(&Value::from_json(r#"{"count":0,"w":320,"h":212}"#).expect("a table")).shows());
        assert!(!Layout::read(&Value::Nil).shows());
    }

    #[test]
    fn a_click_says_where_the_app_opens() {
        let agent = Value::from_json(r#"{"agent":"scout"}"#).expect("a table");
        assert_eq!(target_of(&agent), Some(Target::Agent("scout".into())));
        let needs = Value::from_json(r#"{"needs":true}"#).expect("a table");
        assert_eq!(target_of(&needs), Some(Target::NeedsYou));
        assert_eq!(target_of(&Value::Nil), None);
    }

    #[test]
    fn the_tray_takes_the_words_the_interface_gives_it() {
        let said = Value::from_json(r#"{"open":"打开 Wavex","quit":""}"#).expect("a table");
        let words = words_of(&said);
        assert_eq!(words.open, "打开 Wavex");
        assert_eq!(words.quit, tray::Words::default().quit, "an empty word is no word");
        assert_eq!(words.off, tray::Words::default().off);
    }

    #[test]
    fn the_dock_window_floats_bare_over_the_others_and_starts_hidden() {
        let options = options();
        assert!(options.transparent && !options.decorations && !options.shadow && !options.resizable);
        assert_eq!(options.level, WindowLevel::AlwaysOnTop);
        assert!(!options.visible, "shown once its content says where its edges are");
        assert_eq!(options.frame_autosave, None, "its place is kept in dock.json, not by the system");
    }

    #[test]
    fn a_dock_that_is_off_has_no_window() {
        let dock = Rc::new(Dock::new(Settings::default()));
        assert!(!dock.wanted(), "off until the person turns it on");
        assert!(!dock.value().field("on").is_some_and(Value::truthy));
        // Turned off again, or told to close, it asks for nothing.
        dock.set(false);
        dock.close();
        assert!(dock.open.borrow().is_none() && !dock.opening.get());
        // And one that is on waits for a window of the app's to open beside.
        let on = Rc::new(Dock::new(Settings { on: true, ..Settings::default() }));
        assert_eq!(on.wanted(), AVAILABLE);
        on.open(ENTRY);
        assert!(on.open.borrow().is_none() && !on.opening.get(), "no window without the app");
    }

    #[test]
    fn a_dock_turned_on_in_setup_waits_for_the_main_window() {
        // No main window is open: this is setup's window asking.
        let dock = Rc::new(Dock::new(Settings::default()));
        assert!(!dock.opens_beside());
        assert!(dock.main_window().is_none());
    }

    /// Settings on the shell's fixture, on a system with or without a dock.
    fn settings_made(available: bool) -> zgx_script::testing::TestApp {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/hit_fixture.luau");
        let app = zgx_script::testing::TestApp::new(move |runtime: &zgx::reactive::Runtime| {
            let host = ScriptHost::new(runtime, path);
            host.shared("dock", Value::record([("on", Value::from(false)), ("available", Value::from(available))]));
            host
        });
        app.ui.scene.borrow_mut().resize(1240., 820.);
        app.frames(40);
        assert!(app.host.run_command("shell.settings"), "no shell.settings command");
        app.frames(40);
        app
    }

    /// What Settings asked of the host, as its fixture's stand-in for the host kept it (ui/settings_stub.luau).
    fn asked_of_the_host(app: &zgx_script::testing::TestApp) -> Vec<String> {
        app.host
            .states()
            .into_iter()
            .find(|(name, _)| name.ends_with("settings_stub_calls"))
            .map(|(_, calls)| calls.list().iter().map(text).collect())
            .unwrap_or_default()
    }

    #[test]
    fn settings_turns_the_dock_on_where_there_is_one() {
        let switch = "role:switch \"Show the agent dock\"";
        let mut app = settings_made(true);
        assert!(app.find(switch).is_some(), "{}", app.tree());
        assert!(app.texts().iter().any(|t| t.starts_with("Your agents at the edge of the screen")), "{:?}", app.texts());
        assert!(!asked_of_the_host(&app).iter().any(|call| call == "dock.set"));
        app.click(switch);
        app.frames(6);
        assert_eq!(asked_of_the_host(&app).iter().filter(|call| *call == "dock.set").count(), 1, "{:?}", asked_of_the_host(&app));
        // A system without a dock has no switch for one.
        let mut app = settings_made(false);
        assert!(app.find(switch).is_none(), "{}", app.tree());
        assert!(app.find("role:switch \"Keep Wavex running after you quit\"").is_some(), "Settings didn't open: {}", app.tree());
    }

    pub(crate) type Told = Rc<RefCell<Vec<(String, serde_json::Value)>>>;

    /// The dock's content on its fixture, in a window as wide as the dock's,
    /// with whatever it tells its window kept in `told`, and a stand-in for
    /// the app's call.
    fn dock_made(told: &Told, shaped: bool) -> zgx_script::testing::TestApp {
        // The app's call, standing in: it keeps what it was asked and refuses a call to nobody it knows.
        let asked = told.clone();
        dock_with(told, shaped, move |host| {
            let asked = asked.clone();
            host.async_action("voice.call", move |said| {
                let said = crate::plugins::value_json(&said);
                let reply = if said["host"] == "gone" { Err("offline".to_owned()) } else { Ok(Value::Nil) };
                asked.borrow_mut().push(("voice.call".to_owned(), said));
                async move { reply }
            });
        })
    }

    /// The same, with the call `wire` gives its host (`voice_call.rs` tests the app's own through it).
    pub(crate) fn dock_with(told: &Told, shaped: bool, wire: impl Fn(&ScriptHost) + 'static) -> zgx_script::testing::TestApp {
        use zgx_script::testing::TestApp;

        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui").join(FIXTURE);
        let told = told.clone();
        let app = TestApp::new(move |runtime: &zgx::reactive::Runtime| {
            let host = crate::plugins::lend_design_system(ScriptHost::new(runtime, path.clone()), &path);
            host.shared("zgx.window.size", zgx_script::window_size_value(308., 400.));
            host.shared(
                "dock",
                Value::record([
                    ("on", Value::from(true)),
                    ("available", Value::from(true)),
                    ("edge", Value::from("right")),
                    ("shaped", Value::from(shaped)),
                    ("room", Value::from(640.)),
                ]),
            );
            for name in ["dock.layout", "dock.open", "dock.drag", "dock.words"] {
                let told = told.clone();
                host.action(name, move |said| told.borrow_mut().push((name.to_owned(), crate::plugins::value_json(&said))));
            }
            wire(&host);
            host
        });
        assert_eq!(app.error(), None);
        app.ui.scene.borrow_mut().resize(308., 400.);
        app.frames(20);
        app
    }

    /// What the content last told its window under `name`.
    fn last(told: &Told, name: &str) -> serde_json::Value {
        told.borrow().iter().rev().find(|(said, _)| said == name).map(|(_, with)| with.clone()).unwrap_or_default()
    }

    /// What the scripts were warned about in the dock's own files.
    fn warned(app: &zgx_script::testing::TestApp) -> Vec<String> {
        app.host
            .warnings()
            .into_iter()
            .filter(|w| w.contains("design lint") || w.contains("dock") || w.contains("view.luau"))
            .collect()
    }

    #[test]
    fn the_dock_agrees_with_the_engine_when_two_devices_each_chose_a_chief() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        let roster = app.host.shared("roster", Value::Nil);
        let mut agents = crate::plugins::value_json(&roster.signal().get());
        // The registry lists agents oldest first. Like chief_of, choose the first live chief.
        agents["agents"][0]["chief"] = serde_json::json!(true);
        roster.set(crate::plugins::json_value(&agents));
        app.frames(20);
        app.click("#dock-call");
        app.frames(10);
        assert_eq!(last(&told, "voice.call")["agent"], "scout");
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_dock_skips_a_chief_whose_cloud_machine_is_still_pending() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        let roster = app.host.shared("roster", Value::Nil);
        let mut agents = crate::plugins::value_json(&roster.signal().get());
        let chief = agents["agents"].as_array_mut().unwrap().iter_mut().find(|a| a["chief"] == true).unwrap();
        chief["place"] = serde_json::json!("cloud");
        roster.set(crate::plugins::json_value(&agents));
        app.frames(20);
        app.click("#dock-call");
        app.frames(10);
        assert_eq!(last(&told, "voice.call")["agent"], "scout");
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_dock_tells_the_app_the_device_and_voice_settings_keep_until_a_main_window_has() {
        // No main window told the app yet: what Settings last kept is the dock's to say, once there is something to say.
        let told = Told::default();
        let said = told.clone();
        let app = dock_with(&told, true, move |host| {
            let said = said.clone();
            host.action("voice.prefs", move |with| said.borrow_mut().push(("voice.prefs".to_owned(), crate::plugins::value_json(&with))));
        });
        assert_eq!(last(&told, "voice.prefs"), serde_json::Value::Null, "nothing kept, nothing told");
        app.host.set_state("settings_voice_host", Value::from("mac")).expect("the kept device");
        app.host.set_state("settings_voice_style", Value::from("cedar")).expect("the kept voice");
        app.frames(10);
        assert_eq!(app.error(), None);
        assert_eq!(last(&told, "voice.prefs"), serde_json::json!({ "host": "mac", "voice": "cedar" }));
        assert_eq!(warned(&app), Vec::<String>::new());

        // The app was told by a main window: its word counts, and the dock says nothing over it.
        let told = Told::default();
        let said = told.clone();
        let app = dock_with(&told, true, move |host| {
            host.shared("voice_prefs", Value::record([("host", Value::from("box")), ("voice", Value::from("marin"))]));
            let said = said.clone();
            host.action("voice.prefs", move |with| said.borrow_mut().push(("voice.prefs".to_owned(), crate::plugins::value_json(&with))));
        });
        app.host.set_state("settings_voice_host", Value::from("mac")).expect("the kept device");
        app.frames(10);
        assert_eq!(last(&told, "voice.prefs"), serde_json::Value::Null);
    }

    #[test]
    fn the_dock_shows_the_agents_in_use_chief_first_with_how_each_is_doing() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        // The chief is listed third and stands first; the one put away isn't there.
        let rows = ["role:button \"Ada, Working\"", "role:button \"Scout, Needs you\"", "role:button \"Otto, Something went wrong\""];
        let tops: Vec<f32> = rows
            .iter()
            .map(|row| {
                assert!(app.find(row).is_some(), "{row}: {}", app.tree());
                app.bounds(row).y
            })
            .collect();
        assert!(tops[0] < tops[1] && tops[1] < tops[2], "{tops:?}");
        assert!(!app.tree().contains("Retired"), "{}", app.tree());
        // An agent on a computer that is off is dimmed, whatever its task says.
        assert!(app.opacity(rows[2]) < 0.6 && app.opacity(rows[0]) > 0.99);
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_dock_counts_what_needs_the_person_and_drops_the_count_when_nothing_does() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        // One chat stopped on the person, one that went wrong.
        assert!(app.find("#dock-needs").is_some(), "{}", app.tree());
        assert!(app.find("role:button \"2 things need you\"").is_some(), "{}", app.tree());
        let (count, first) = (app.bounds("#dock-needs").y, app.bounds("role:button \"Ada, Working\"").y);
        assert!(count < first, "the count stands over the agents");
        app.host.run_command("dock_fixture.calm");
        app.frames(10);
        assert!(app.find("#dock-needs").is_none(), "{}", app.tree());
        assert!(app.find("role:button \"Scout, Idle\"").is_some(), "{}", app.tree());
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn a_click_in_the_dock_tells_the_app_where_to_open() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        app.click("role:button \"Scout, Needs you\"");
        app.frames(4);
        assert_eq!(target_of(&crate::plugins::json_value(&last(&told, "dock.open"))), Some(Target::Agent("scout".into())));
        app.click("#dock-needs");
        app.frames(4);
        assert_eq!(target_of(&crate::plugins::json_value(&last(&told, "dock.open"))), Some(Target::NeedsYou));
        assert_eq!(told.borrow().iter().filter(|(said, _)| said == "dock.open").count(), 2);
    }

    #[test]
    fn the_dock_tells_its_window_how_large_it_is_and_what_of_it_is_there() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        let layout = Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout")));
        assert!(layout.shows());
        assert_eq!(layout.count, 3);
        // A grip, the count, three agents, the call button and a foot, with room beside them for the card.
        assert_eq!(layout.size, (308., 246.));
        assert_eq!(layout.solid, vec![[248., 0., 52., 246.]], "the strip alone, against the right edge");
        let strip = app.bounds("#dock-strip");
        assert_eq!((strip.x, strip.y, strip.width, strip.height), (248., 0., 52., 246.));

        // At the other edge the strip is on the left and the card's room on its right.
        app.host.run_command("dock_fixture.left");
        app.frames(10);
        let layout = Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout")));
        assert_eq!(layout.solid, vec![[8., 0., 52., 246.]]);

        // Where the window can't be cut to its content, it is the strip alone.
        app.host.run_command("dock_fixture.whole");
        app.frames(10);
        let layout = Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout")));
        assert_eq!(layout.size, (60., 246.));
        assert_eq!(layout.solid, vec![[0., 0., 52., 246.]]);
        app.hover("role:button \"Scout, Needs you\"");
        app.frames(6);
        assert!(app.find("#dock-card").is_none(), "no room for a card: {}", app.tree());

        // Without agents there is nothing to show: the window stays hidden.
        app.host.run_command("dock_fixture.none");
        app.frames(10);
        let layout = Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout")));
        assert_eq!(layout.count, 0);
        assert!(!layout.shows());
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_pointer_on_an_agent_shows_who_it_is_and_what_it_is_doing() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        assert!(app.find("#dock-card").is_none(), "{}", app.tree());
        app.hover("role:button \"Scout, Needs you\"");
        app.frames(6);
        assert!(app.shown("#dock-card"), "{}", app.tree());
        let said = app.texts();
        assert!(said.iter().any(|t| t == "Scout"), "{said:?}");
        assert!(said.iter().any(|t| t == "Needs you: Read the Q3 report"), "{said:?}");
        // The card is part of what the window is cut to, level with its row, beside the strip.
        let layout = Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout")));
        assert_eq!(layout.solid.len(), 2, "{layout:?}");
        let (card, row) = (app.bounds("#dock-card"), app.bounds("role:button \"Scout, Needs you\""));
        assert_eq!(layout.solid[1], [f64::from(card.x), f64::from(card.y), 240., 72.]);
        assert!(card.x + card.width <= 248. && card.y <= row.y && row.y + row.height <= card.y + card.height, "{card:?} {row:?}");

        // On the count it says how much waits.
        app.hover("#dock-needs");
        app.frames(6);
        let said = app.texts();
        assert!(said.iter().any(|t| t == "2 things are waiting for you"), "{said:?}");
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_dock_gives_the_tray_its_words() {
        let told = Told::default();
        let _app = dock_made(&told, true);
        let words = words_of(&crate::plugins::json_value(&last(&told, "dock.words")));
        assert_eq!((words.open.as_str(), words.off.as_str(), words.quit.as_str()), ("Open Wavex", "Turn Off Dock", "Quit Wavex"));
    }

    #[test]
    fn the_dock_calls_the_chief_from_its_strip_and_ends_the_call_there() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        // The button takes a row of its own under the agents, and names who it reaches. It is there whether or not
        // the app's own window is open beside the dock: the call is the app's (`voice_call.rs`).
        assert_eq!(Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout"))).size, (308., 246.));
        assert!(app.find("role:button \"Call Ada\"").is_some(), "{}", app.tree());
        let (call, lowest) = (app.bounds("#dock-call"), app.bounds("role:button \"Otto, Something went wrong\""));
        assert!(call.y >= lowest.y + lowest.height, "{call:?} {lowest:?}");
        let strip = app.bounds("#dock-strip");
        assert!(call.y + call.height <= strip.y + strip.height, "inside the strip: {call:?} {strip:?}");

        // A click calls, by the request the agents pages make, without the window having the keyboard.
        assert!(told.borrow().iter().all(|(said, _)| said != "voice.call"));
        app.click("#dock-call");
        app.frames(6);
        let asked = last(&told, "voice.call");
        assert_eq!((asked["op"].as_str(), asked["agent"].as_str(), asked["host"].as_str()), (Some("start"), Some("ada"), Some("mac")), "{asked}");
        // The pointer on it says who and what, in the card beside the strip.
        app.hover("#dock-call");
        app.frames(6);
        assert!(app.shown("#dock-card"), "{}", app.tree());
        let said = app.texts();
        assert!(said.iter().any(|t| t == "Ada") && said.iter().any(|t| t == "Start a call"), "{said:?}");
        let layout = Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout")));
        let card = app.bounds("#dock-card");
        assert_eq!(layout.solid.get(1), Some(&[f64::from(card.x), f64::from(card.y), 240., 72.]), "{layout:?}");

        // While the call is on, the button says so and how it stands, and a click ends it.
        app.host.run_command("dock_fixture.in_call");
        app.frames(10);
        assert!(app.find("role:button \"End the call with Ada\"").is_some(), "{}", app.tree());
        assert!(app.texts().iter().any(|t| t == "Speaking"), "{:?}", app.texts());
        app.click("#dock-call");
        app.frames(6);
        assert_eq!(last(&told, "voice.call"), serde_json::json!({ "op": "stop" }));
        app.host.run_command("dock_fixture.call_over");
        app.frames(10);
        assert!(app.find("role:button \"Call Ada\"").is_some(), "{}", app.tree());

        // Nobody who could be called, no button: the same as an agent's own page goes by.
        app.host.run_command("dock_fixture.nobody_to_call");
        app.frames(10);
        assert!(app.find("#dock-call").is_none(), "{}", app.tree());
        assert_eq!(Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout"))).size, (308., 202.));
        assert_eq!(app.error(), None);
        assert_eq!(warned(&app), Vec::<String>::new());
    }
}
