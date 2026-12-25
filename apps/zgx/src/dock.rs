//! The agent dock: a floating sidebar beside the screen's edge with the
//! person's agents in it, how each is doing, what waits for the person and
//! what the agents are at; a row opens that chat in the sidebar, or the app
//! where a click says. The person moves it, resizes it, folds it to a rail of
//! faces or turns it off from it, and all of that is kept in `dock.json`.
//! Off until the person turns it on (Settings → General): then there is no
//! window and nothing runs for it.
//! While it is on, closing the main window leaves the app running behind the
//! dock, with an icon in the tray to open or quit it (`tray.rs`).
//!
//! The window is zgx's: transparent, frameless, over other windows. What zgx
//! can't say of a window yet is `dock_win32.rs` on Windows (no taskbar
//! button, focus only for chat, a shape the pointer goes through); macOS has the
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

use zgx_desktop::{DisplayInfo, TaskSpawner, WindowBounds, WindowContext, WindowFactory, WindowHandle, WindowInfo, WindowLevel, WindowOptions};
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

/// What the person chose for the dock: whether it shows, where they left it,
/// whether it is folded to its rail, and how large they made the sidebar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// Follow the system's primary display, even when it changes.
    pub primary: bool,
    pub edge: Edge,
    /// How far down its edge it stands: 0 at the top, 1 at the bottom.
    pub at: f64,
    pub collapsed: bool,
    /// The sidebar's size in points; 0 for the content's own default.
    pub width: f64,
    pub height: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self { on: false, primary: false, edge: Edge::Right, at: 0.5, collapsed: false, width: 0., height: 0. }
    }
}

/// The sizes a sidebar may be kept at, in points: smaller than the content
/// allows is its smallest, larger than any screen is nonsense.
const WIDTHS: (f64, f64) = (200., 900.);
const HEIGHTS: (f64, f64) = (200., 4000.);

/// A size as kept: 0 (the default) for anything that isn't one.
fn size_kept(said: Option<f64>, (least, most): (f64, f64)) -> f64 {
    said.filter(|n| n.is_finite() && *n > 0.).map_or(0., |n| n.clamp(least, most).round())
}

impl Settings {
    /// What a file says; whatever it doesn't say, or says wrongly, is the default.
    fn read(text: &str) -> Self {
        let kept: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
        let default = Self::default();
        Self {
            on: kept["on"].as_bool().unwrap_or(default.on),
            primary: kept["primary"].as_bool().unwrap_or(default.primary),
            edge: match kept["edge"].as_str() {
                Some("left") => Edge::Left,
                _ => default.edge,
            },
            at: kept["at"].as_f64().filter(|at| at.is_finite()).map_or(default.at, |at| at.clamp(0., 1.)),
            collapsed: kept["collapsed"].as_bool().unwrap_or(default.collapsed),
            width: size_kept(kept["width"].as_f64(), WIDTHS),
            height: size_kept(kept["height"].as_f64(), HEIGHTS),
        }
    }

    fn written(&self) -> String {
        serde_json::json!({
            "on": self.on,
            "primary": self.primary,
            "edge": self.edge.name(),
            "at": self.at,
            "collapsed": self.collapsed,
            "width": self.width,
            "height": self.height,
        })
        .to_string()
    }
}

/// How far the pointer went from `from` to `to`, in points at `scale` pixels a point.
fn pulled(from: (i32, i32), to: (i32, i32), scale: f64) -> (f64, f64) {
    let scale = if scale.is_finite() && scale > 0. { scale } else { 1. };
    (f64::from(to.0 - from.0) / scale, f64::from(to.1 - from.1) / scale)
}

fn stretch_value(dx: f64, dy: f64, on: bool) -> Value {
    Value::record([("dx", Value::from(dx)), ("dy", Value::from(dy)), ("on", Value::from(on))])
}

fn settings_file() -> Option<PathBuf> {
    // Tests fold, resize and turn the dock off: none of that reaches the person's own dock.json.
    if cfg!(test) {
        return None;
    }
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

fn target_display(displays: &[DisplayInfo], current: Option<usize>, pinned: bool) -> Option<&DisplayInfo> {
    let here = current.and_then(|i| displays.get(i));
    let primary = displays.iter().find(|d| d.primary).or_else(|| displays.iter().find(|d| d.position == (0, 0)));
    if pinned { primary } else { here.or(primary) }
}

/// AppKit reports the usable frame in points from the lower left of the
/// primary screen. winit uses the upper left and the target display's scale.
#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
fn visible_frame(origin: Option<(i32, i32)>) -> Option<(Edges, f64)> {
    use core_graphics::geometry::CGRect;
    use objc::{class, msg_send, runtime::Object, sel, sel_impl};
    // Called on the AppKit thread as part of arranging the window.
    unsafe {
        let screens: *mut Object = msg_send![class!(NSScreen), screens];
        let count: usize = msg_send![screens, count];
        if count == 0 {
            return None;
        }
        let primary: *mut Object = msg_send![screens, objectAtIndex: 0usize];
        let main: CGRect = msg_send![primary, frame];
        // screens[0] owns the menu bar. mainScreen follows keyboard focus.
        for i in 0..count {
            let screen: *mut Object = msg_send![screens, objectAtIndex: i];
            let scale: f64 = msg_send![screen, backingScaleFactor];
            let px = |points: f64| (points * scale).round() as i32;
            let top = |r: CGRect| px(main.size.height - r.origin.y - r.size.height);
            let frame: CGRect = msg_send![screen, frame];
            if origin.is_none_or(|at| (px(frame.origin.x), top(frame)) == at) {
                let free: CGRect = msg_send![screen, visibleFrame];
                let work = (px(free.origin.x), top(free), px(free.origin.x + free.size.width), px(main.size.height - free.origin.y));
                return Some((work, scale));
            }
        }
    }
    None
}

/// A primary display change need not move or resize the window. Keep this
/// observer only for the lifetime of the dock, on AppKit's main queue.
#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
fn watch_screens(cx: &mut WindowContext) {
    use objc::{class, msg_send, runtime::Object, sel, sel_impl};
    let tasks = cx.tasks.clone();
    let changed = block::ConcreteBlock::new(move |_: *mut Object| {
        tasks.spawn(async { refresh_pin() });
    }).copy();
    unsafe {
        let center: *mut Object = msg_send![class!(NSNotificationCenter), defaultCenter];
        let queue: *mut Object = msg_send![class!(NSOperationQueue), mainQueue];
        let name: *mut Object = msg_send![class!(NSString), stringWithUTF8String: c"NSApplicationDidChangeScreenParametersNotification".as_ptr()];
        let any = std::ptr::null_mut::<Object>();
        let token: *mut Object = msg_send![center, addObserverForName: name object: any queue: queue usingBlock: &*changed];
        cx.on_closed(move || {
            let _: () = msg_send![center, removeObserver: token];
        });
    }
}

/// Only deltas are used. AppKit's global y axis points up, our y axis down.
#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
fn appkit_pointer() -> (i32, i32) {
    use core_graphics::geometry::CGPoint;
    use objc::{class, msg_send, sel, sel_impl};
    // Dock actions run on the AppKit thread.
    let p: CGPoint = unsafe { msg_send![class!(NSEvent), mouseLocation] };
    (p.x.round() as i32, (-p.y).round() as i32)
}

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

/// The edge and the height the strip let go at `frame` belongs to.
fn dropped(work: Edges, frame: Edges) -> (Edge, f64) {
    let edge = if frame.0 + frame.2 < work.0 + work.2 { Edge::Left } else { Edge::Right };
    let room = (work.3 - work.1) - (frame.3 - frame.1);
    let at = if room > 0 { (f64::from(frame.1 - work.1) / f64::from(room)).clamp(0., 1.) } else { 0.5 };
    (edge, at)
}

/// A window dragged to `frame`, kept whole inside `work`.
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
    anchor: [f64; 4],
    solid: Vec<[f64; 4]>,
}

impl Layout {
    fn read(said: &Value) -> Self {
        let number = |from: &Value, key: &str| from.field(key).and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(0.);
        let rect = |r: &Value| [number(r, "x"), number(r, "y"), number(r, "w"), number(r, "h")];
        let size = (number(said, "w"), number(said, "h"));
        let anchor = said.field("anchor").map(rect)
            .filter(|&[x, y, w, h]| x >= 0. && y >= 0. && w > 0. && h > 0. && x + w <= size.0 && y + h <= size.1)
            .unwrap_or([0., 0., size.0, size.1]);
        Self {
            count: number(said, "count").max(0.) as usize,
            size,
            anchor,
            solid: said.field("solid").map(|rects| rects.list().iter().map(rect).collect()).unwrap_or_default(),
        }
    }

    fn shows(&self) -> bool {
        self.count > 0 && self.size.0 >= 1. && self.size.1 >= 1.
    }

    fn pixels(&self, scale: f64) -> Geometry {
        let px = |points: f64| (points * scale).round() as i32;
        let [x, y, w, h] = self.anchor;
        Geometry {
            size: (px(self.size.0).max(1), px(self.size.1).max(1)),
            anchor: (px(x), px(y), px(x + w), px(y + h)),
            scale,
        }
    }

    /// Its solid parts in pixels, at `scale` pixels a point.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn solid_pixels(&self, scale: f64) -> Vec<Edges> {
        let px = |points: f64| (points * scale).round() as i32;
        self.solid.iter().map(|[x, y, w, h]| (px(*x), px(*y), px(x + w), px(y + h))).collect()
    }
}

/// Window size and strip edges relative to its corner, in display pixels.
struct Geometry {
    size: (i32, i32),
    anchor: Edges,
    scale: f64,
}

impl Geometry {
    fn strip(&self, (x, y): (i32, i32)) -> Edges {
        let (l, t, r, b) = self.anchor;
        (x + l, y + t, x + r, y + b)
    }

    /// Pin the strip first, then keep the surrounding panel on screen.
    fn corner(&self, work: Edges, (left, top): (i32, i32)) -> (i32, i32) {
        let (x, y) = (left - self.anchor.0, top - self.anchor.1);
        kept_inside(work, (x, y, x + self.size.0, y + self.size.1))
    }

    fn place(&self, work: Edges, edge: Edge, at: f64) -> (i32, i32) {
        let (l, t, r, b) = self.anchor;
        self.corner(work, placed(work, (r - l, b - t), edge, at))
    }

    fn resize_at(&self, work: Edges, edge: Edge, top: i32) -> (i32, i32) {
        let (x, _) = self.place(work, edge, 0.);
        kept_inside(work, (x, top, x + self.size.0, top + self.size.1))
    }

    fn arranged(&self, work: Edges, settings: Settings, corner: Option<(i32, i32)>, dragging: bool, resizing: bool) -> (i32, i32) {
        match corner {
            Some((x, y)) if dragging => kept_inside(work, (x, y, x + self.size.0, y + self.size.1)),
            Some((_, top)) if resizing => self.resize_at(work, settings.edge, top),
            _ => self.place(work, settings.edge, settings.at),
        }
    }

    #[cfg(any(target_os = "macos", test))]
    fn dragged_by(&self, work: Edges, start: (i32, i32), delta: (f64, f64)) -> (i32, i32) {
        let (x, y) = start;
        self.corner(work, (x + (delta.0 * self.scale).round() as i32, y + (delta.1 * self.scale).round() as i32))
    }

    fn metrics(&self, work: Edges, corner: (i32, i32)) -> (f64, f64, f64) {
        let points = |px| f64::from(px) / self.scale;
        (points(work.3 - work.1), points(self.strip(corner).1 - work.1), points(work.2 - work.0))
    }
}

/// Where the dock sends the app: an agent's page, what needs the person, or
/// just to the front.
fn target_of(said: &Value) -> Option<Target> {
    if let Some(chat) = said.field("chat").map(text).filter(|id| !id.is_empty()) {
        return Some(Target::Chat(chat));
    }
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
    observed: Cell<Option<WindowBounds>>,
    /// The pointer and the strip's corner as a drag began.
    grab: Cell<Option<((i32, i32), (i32, i32))>>,
    /// The pointer as a resize grip was pressed, while it is held.
    #[cfg_attr(not(windows), allow(dead_code))]
    stretch_from: Cell<Option<(i32, i32)>>,
    /// `dock.stretch`: how far the pointer went since, for the content to size itself by.
    #[cfg_attr(not(windows), allow(dead_code))]
    stretch: Shared,
    /// Work area height, strip offset and work area width in points.
    metrics: Cell<(f64, f64, f64)>,
    tray: RefCell<Option<Tray>>,
    #[cfg(windows)]
    native: Cell<Option<crate::dock_win32::Native>>,
    #[cfg(windows)]
    active: Shared,
}

#[cfg(windows)]
impl Open {
    /// The window as Windows knows it, made a floating one the first time it is found.
    fn native(&self) -> Option<crate::dock_win32::Native> {
        if self.native.get().is_none()
            && let Some(found) = crate::dock_win32::Native::find(TITLE)
        {
            let (tasks, active) = (self.tasks.clone(), self.active.clone());
            let display_tasks = tasks.clone();
            found.float(
                move |on| {
                    // Leave the native message before running any Luau effects.
                    let active = active.clone();
                    tasks.spawn(async move {
                        active.set(Value::from(on));
                        refresh_pin();
                    });
                },
                move || display_tasks.spawn(async { refresh_pin() }),
            );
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

#[cfg(any(windows, target_os = "macos"))]
fn refresh_pin() {
    DOCK.with(|dock| {
        let current = dock.open.borrow().clone();
        if dock.settings.get().primary
            && let Some(open) = current
        {
            // Screen changes can precede zgx's next bounds snapshot.
            #[cfg(target_os = "macos")]
            if open.grab.get().is_none() && open.stretch_from.get().is_none() {
                open.asked.set(None);
            }
            dock.arrange(&open);
        }
    });
}

/// Whether this system has a dock. Linux has none: Wayland gives a window no
/// place of its own choosing.
const AVAILABLE: bool = cfg!(any(windows, target_os = "macos"));
/// Whether the window can be cut to its content, with room in it for what
/// shows beside an agent on hover. Without it the window is the strip alone.
const SHAPED: bool = cfg!(windows);

/// The transcript reads these even when it has no open session yet.
fn install_transcript(host: &ScriptHost) {
    zgx_run::install_fetcher(host);
    crate::math::install(host);
    crate::mermaid::install(host);
    crate::tool_details::install(host);
}

pub(crate) fn options() -> WindowOptions {
    WindowOptions {
        title: TITLE.into(),
        display: DOCK.with(|dock| dock.settings.get().primary.then_some(zgx_desktop::DisplaySelector::Primary)),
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
        let (room, top, across) = self.open.borrow().as_ref().map_or((ROOM, 0., 0.), |open| open.metrics.get());
        Value::record([
            ("on", Value::from(settings.on)),
            ("primary", Value::from(settings.primary)),
            ("available", Value::from(AVAILABLE)),
            ("edge", Value::from(settings.edge.name())),
            ("shaped", Value::from(SHAPED)),
            ("resizable", Value::from(AVAILABLE)),
            ("room", Value::from(room)),
            ("across", Value::from(across)),
            ("top", Value::from(top)),
            ("collapsed", Value::from(settings.collapsed)),
            ("width", Value::from(settings.width)),
            ("height", Value::from(settings.height)),
        ])
    }

    fn install_pin(self: &Rc<Self>, host: &ScriptHost) {
        let me = Rc::downgrade(self);
        host.action("dock.primary", move |on| {
            if let Some(dock) = me.upgrade() {
                dock.pin(on.truthy());
            }
        });
    }

    fn pin(&self, primary: bool) {
        let mut settings = self.settings.get();
        if settings.primary == primary {
            return;
        }
        settings.primary = primary;
        self.settings.set(settings);
        save(&settings);
        let current = self.open.borrow().clone();
        if let Some(open) = current {
            open.asked.set(None);
            self.arrange(&open);
        }
        self.publish();
    }

    /// The person folded the sidebar to its rail, or unfolded it: kept for the next start.
    fn fold(&self, collapsed: bool) {
        let mut settings = self.settings.get();
        if settings.collapsed == collapsed {
            return;
        }
        settings.collapsed = collapsed;
        self.settings.set(settings);
        save(&settings);
        self.publish();
    }

    /// The person let go of a resize grip at this size, in points: kept for the next start.
    fn sized(&self, said: &Value) {
        let number = |key: &str| said.field(key).and_then(Value::as_f64);
        let mut settings = self.settings.get();
        let (width, height) = (size_kept(number("w"), WIDTHS), size_kept(number("h"), HEIGHTS));
        if (width, height) == (0., 0.) || (settings.width, settings.height) == (width, height) {
            return;
        }
        (settings.width, settings.height) = (width, height);
        self.settings.set(settings);
        save(&settings);
        self.publish();
    }

    fn publish(&self) {
        let value = self.value();
        for shared in self.shared.borrow().iter() {
            shared.set(value.clone());
        }
    }

    fn measured(&self, open: &Open, metrics: (f64, f64, f64)) {
        if open.metrics.replace(metrics) != metrics {
            self.publish();
        }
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
        // serve_sheet installs images, clipboard and previews for this window.
        install_transcript(&host);
        crate::chat::install(cx, &host);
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
            observed: Cell::new(None),
            grab: Cell::new(None),
            stretch_from: Cell::new(None),
            stretch: host.shared("dock.stretch", stretch_value(0., 0., false)),
            metrics: Cell::new((ROOM, 0., 0.)),
            tray: RefCell::new(None),
            #[cfg(windows)]
            native: Cell::new(None),
            #[cfg(windows)]
            active: host.shared("dock.active", false),
        });
        *self.open.borrow_mut() = Some(open.clone());
        self.shared.borrow_mut().push(host.shared("dock", self.value()));
        self.install_pin(&host);
        *self.locale_shared.borrow_mut() = Some(host.shared("dock.locale", self.locale.borrow().as_str()));

        // The native window starts hidden. Track actual focus, including
        // activation of a pinned panel by a subsequent click.
        #[cfg(target_os = "macos")]
        watch_screens(cx);
        #[cfg(not(windows))]
        let activity = {
            cx.ui.set_window_active(false);
            let active = cx.ui.observe_window_active();
            let state = host.shared("dock.active", false);
            cx.ui.runtime.effect(move || {
                state.set(Value::from(active.get()));
                #[cfg(target_os = "macos")]
                refresh_pin();
            })
        };
        let at = Rc::downgrade(&open);
        host.action("dock.focus", move |on| {
            let Some(open) = at.upgrade() else { return };
            #[cfg(windows)]
            if let Some(native) = open.native() {
                native.focus(on.truthy());
                return;
            }
            if on.truthy() {
                open.window.request_focus();
            }
        });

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
        host.action("dock.resize", move |phase| {
            if let (Some(dock), Some(open)) = (me.upgrade(), at.upgrade()) {
                dock.stretched(&open, &text(&phase));
            }
        });
        let me = Rc::downgrade(self);
        host.action("dock.size", move |said| {
            if let Some(dock) = me.upgrade() {
                dock.sized(&said);
            }
        });
        let me = Rc::downgrade(self);
        host.action("dock.collapse", move |on| {
            if let Some(dock) = me.upgrade() {
                dock.fold(on.truthy());
            }
        });
        // Turned off from the sidebar itself: as from the tray, a turn later, as it closes the window this runs in.
        let (me, tasks) = (Rc::downgrade(self), cx.tasks.clone());
        host.action("dock.off", move |_| {
            let me = me.clone();
            tasks.spawn(async move {
                if let Some(dock) = me.upgrade() {
                    dock.chosen(tray::Chosen::Off);
                }
            });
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
        let (me, at, info) = (Rc::downgrade(self), Rc::downgrade(&open), cx.window_info.clone());
        let follow = cx.ui.runtime.effect(move || {
            info.ready.get();
            info.bounds.get();
            info.current_display.get();
            info.displays.get();
            if let (Some(dock), Some(open)) = (me.upgrade(), at.upgrade()) {
                dock.arrange(&open);
            }
        });

        crate::serve_sheet(cx, host, entry, false);
        self.publish();

        let me = Rc::downgrade(self);
        cx.on_closed(move || {
            #[cfg(not(windows))]
            drop(activity);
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
                open.asked.set(None);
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
        // A pinned Windows dock moves and resizes in one native operation.
        // A queued logical resize could otherwise use the old monitor's DPI.
        #[cfg(windows)]
        let native_size = self.settings.get().primary && open.native().is_some();
        #[cfg(not(windows))]
        let native_size = false;
        if open.sized.replace(layout.size) != layout.size && !native_size {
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
            let settings = self.settings.get();
            if let (Some(frame), Some((work, scale))) = (native.frame(), native.display(settings.primary)) {
                let geometry = open.layout.borrow().pixels(scale);
                let corner = (frame.0, frame.1);
                let (x, y) = geometry.arranged(work, settings, Some(corner), open.grab.get().is_some(), open.stretch_from.get().is_some());
                if settings.primary && ((x, y) != corner || geometry.size != (frame.2 - frame.0, frame.3 - frame.1)) {
                    native.set_frame((x, y), geometry.size);
                } else if (x, y) != corner {
                    native.move_to(x, y);
                }
                native.shape(&open.layout.borrow().solid_pixels(scale));
                self.measured(open, geometry.metrics(work, (x, y)));
                return;
            }
        }
        self.place_by_zgx(open);
    }

    fn display_geometry(&self, open: &Open) -> Option<(Geometry, Edges)> {
        let info = &open.info;
        let displays = info.displays.with_untracked(Clone::clone);
        let on = info.current_display.with_untracked(|on| *on);
        let pinned = self.settings.get().primary;
        let display = target_display(&displays, on, pinned);
        #[cfg(target_os = "macos")]
        if let Some((work, scale)) = visible_frame(if pinned { None } else { Some(display?.position) }) {
            return Some((open.layout.borrow().pixels(scale), work));
        }
        let display = display?;
        let geometry = open.layout.borrow().pixels(display.scale_factor);
        let (left, top) = display.position;
        let work = (left, top, left + display.size.0 as i32, top + display.size.1 as i32);
        Some((geometry, work))
    }

    fn place_by_zgx(&self, open: &Open) {
        let Some((geometry, work)) = self.display_geometry(open) else { return };
        let settings = self.settings.get();
        let corner = open.asked.get().map(|(corner, _)| corner);
        let wanted = geometry.arranged(work, settings, corner, open.grab.get().is_some(), open.stretch_from.get().is_some());
        self.set_corner(open, &geometry, work, wanted);
    }

    fn set_corner(&self, open: &Open, geometry: &Geometry, work: Edges, wanted: (i32, i32)) {
        let size = (geometry.size.0 as u32, geometry.size.1 as u32);
        // A system move may leave our last request unchanged. Reassert a pin
        // once per observed change, without spinning on a rejected request.
        let actual = open.info.bounds.with_untracked(|bounds| *bounds);
        let moved = open.observed.replace(Some(actual)) != Some(actual);
        let changed = open.asked.replace(Some((wanted, size))) != Some((wanted, size));
        if changed || (self.settings.get().primary && moved && (actual.position != Some(wanted) || actual.size != size)) {
            #[cfg(target_os = "macos")]
            let wanted = {
                // winit converts the origin to points using the window's
                // current scale before moving it to the target display.
                let on = open.info.current_display.with_untracked(|on| *on);
                let scale = open.info.displays.with_untracked(|ds| on.and_then(|i| ds.get(i)).map(|d| d.scale_factor));
                let ratio = scale.unwrap_or(geometry.scale) / geometry.scale;
                ((wanted.0 as f64 * ratio).round() as i32, (wanted.1 as f64 * ratio).round() as i32)
            };
            open.window.set_bounds(WindowBounds { position: Some(wanted), size });
        }
        self.measured(open, geometry.metrics(work, wanted));
    }

    #[cfg(windows)]
    fn dragged(&self, open: &Open, phase: &str) {
        let Some(native) = open.native() else { return };
        let display = native.display(self.settings.get().primary);
        let (Some(pointer), Some(frame), Some((work, scale))) = (crate::dock_win32::pointer(), native.frame(), display) else {
            return;
        };
        let geometry = open.layout.borrow().pixels(scale);
        let strip = geometry.strip((frame.0, frame.1));
        match phase {
            "start" => open.grab.set(Some((pointer, (strip.0, strip.1)))),
            "move" => {
                let Some((from, corner)) = open.grab.get() else { return };
                let (x, y) = (corner.0 + pointer.0 - from.0, corner.1 + pointer.1 - from.1);
                let (x, y) = geometry.corner(work, (x, y));
                native.move_to(x, y);
                self.measured(open, geometry.metrics(work, (x, y)));
            }
            _ => {
                if open.grab.take().is_none() {
                    return;
                }
                let mut settings = self.settings.get();
                (settings.edge, settings.at) = dropped(work, strip);
                self.settings.set(settings);
                save(&settings);
                // Its content turns to its new edge, then says where its parts are.
                self.publish();
                self.place(open);
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn dragged(&self, open: &Open, phase: &str) {
        if phase != "start" && phase != "move" {
            if open.grab.take().is_some() {
                self.finish_gesture(open, true);
            }
            return;
        }
        let Some((geometry, work)) = self.display_geometry(open) else { return };
        let pointer = appkit_pointer();
        if phase == "start" {
            let Some((corner, _)) = open.asked.get() else { return };
            let strip = geometry.strip(corner);
            open.grab.set(Some((pointer, (strip.0, strip.1))));
        } else if let Some((from, start)) = open.grab.get() {
            let wanted = geometry.dragged_by(work, start, pulled(from, pointer, 1.));
            self.set_corner(open, &geometry, work, wanted);
        }
    }

    #[cfg(target_os = "macos")]
    fn finish_gesture(&self, open: &Open, choose_edge: bool) {
        let Some((geometry, work)) = self.display_geometry(open) else { return };
        let Some((corner, _)) = open.asked.get() else { return };
        let (edge, at) = dropped(work, geometry.strip(corner));
        let mut settings = self.settings.get();
        if choose_edge {
            settings.edge = edge;
        }
        settings.at = at;
        self.settings.set(settings);
        save(&settings);
        self.publish();
        self.place(open);
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    fn dragged(&self, open: &Open, phase: &str) {
        let _ = (open, phase, dropped as fn(Edges, Edges) -> (Edge, f64));
    }

    /// A resize grip held: how far the pointer went is the content's to size the sidebar by. Let go, the sidebar
    /// stays where its top was: that height down its edge is kept.
    #[cfg(windows)]
    fn stretched(&self, open: &Open, phase: &str) {
        let Some(native) = open.native() else { return };
        let Some(pointer) = crate::dock_win32::pointer() else { return };
        match phase {
            "start" => {
                open.stretch_from.set(Some(pointer));
                open.stretch.set(stretch_value(0., 0., true));
            }
            "move" => {
                let Some(from) = open.stretch_from.get() else { return };
                let Some((_, scale)) = native.display(self.settings.get().primary) else { return };
                let (dx, dy) = pulled(from, pointer, scale);
                open.stretch.set(stretch_value(dx, dy, true));
            }
            _ => {
                if open.stretch_from.take().is_none() {
                    return;
                }
                open.stretch.set(stretch_value(0., 0., false));
                if let (Some(frame), Some((work, _))) = (native.frame(), native.display(self.settings.get().primary)) {
                    let mut settings = self.settings.get();
                    settings.at = dropped(work, frame).1;
                    self.settings.set(settings);
                    save(&settings);
                    self.publish();
                    self.place(open);
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn stretched(&self, open: &Open, phase: &str) {
        match phase {
            "start" => {
                open.stretch_from.set(Some(appkit_pointer()));
                open.stretch.set(stretch_value(0., 0., true));
            }
            "move" => {
                let Some(from) = open.stretch_from.get() else { return };
                let (dx, dy) = pulled(from, appkit_pointer(), 1.);
                open.stretch.set(stretch_value(dx, dy, true));
            }
            _ => {
                if open.stretch_from.take().is_some() {
                    open.stretch.set(stretch_value(0., 0., false));
                    self.finish_gesture(open, false);
                }
            }
        }
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    fn stretched(&self, open: &Open, phase: &str) {
        let _ = (open, phase, pulled as fn((i32, i32), (i32, i32), f64) -> (f64, f64));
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
    dock.install_pin(host);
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
        assert_eq!(Settings::default(), Settings { on: false, edge: Edge::Right, at: 0.5, ..Settings::default() });
        assert_eq!(Settings::read(""), Settings::default());
        assert_eq!(Settings::read("not json"), Settings::default());
        assert_eq!(Settings::read(r#"{"on":"yes","edge":7,"at":"low"}"#), Settings::default());
    }

    #[test]
    fn primary_pin_is_opt_in_and_survives_folding_resizing_and_turning_off() {
        assert!(!Settings::read(r#"{"on":true}"#).primary);
        assert!(!Settings::read(r#"{"primary":"true"}"#).primary);
        let dock = Rc::new(Dock::new(Settings { on: true, edge: Edge::Left, at: 0.25, ..Settings::default() }));
        dock.pin(true);
        assert!(dock.value().field("primary").is_some_and(Value::truthy));
        dock.fold(true);
        dock.sized(&Value::from_json(r#"{"w":380,"h":540}"#).unwrap());
        dock.set(false);
        let kept = Settings::read(&dock.settings.get().written());
        assert_eq!(kept, Settings { on: false, primary: true, edge: Edge::Left, at: 0.25, collapsed: true, width: 380., height: 540. });
        dock.pin(false);
        assert!(!Settings::read(&dock.settings.get().written()).primary);
    }

    #[test]
    fn pinned_display_ignores_focus_and_tracks_the_system_primary_after_a_change() {
        let screen = |index, primary, position, scale_factor| DisplayInfo {
            index, primary, position, scale_factor, size: (1920, 1080), name: None, refresh_rate_hz: None,
        };
        let mut displays = [screen(0, false, (-1920, 0), 1.), screen(1, true, (0, 0), 1.5)];
        for current in [Some(0), Some(1), None, Some(99)] {
            assert_eq!(target_display(&displays, current, true), Some(&displays[1]));
        }
        assert_eq!(target_display(&displays, Some(0), false), Some(&displays[0]));
        displays[0] = screen(0, true, (0, 0), 2.);
        displays[1] = screen(1, false, (1920, 0), 1.5);
        assert_eq!(target_display(&displays, Some(1), true), Some(&displays[0]));
        displays[0].primary = false;
        assert_eq!(target_display(&displays, Some(1), true), Some(&displays[0]));
        assert!(target_display(&[], Some(0), true).is_none());
    }

    #[test]
    fn a_pinned_dock_stays_inside_the_target_work_area_during_drag_and_resize() {
        let settings = Settings { primary: true, at: 0.25, ..Settings::default() };
        let work = (0, 40, 1920, 1040);
        let shape = Layout { size: (320., 400.), anchor: [0., 0., 320., 400.], ..Layout::default() }.pixels(1.5);
        let other = Some((-1500, 1100));
        assert_eq!(shape.arranged(work, settings, other, false, false), (1440, 140));
        assert_eq!(shape.arranged(work, settings, other, true, false), (0, 440));
        assert_eq!(shape.arranged(work, settings, other, false, true), (1440, 440));
        assert_eq!(shape.arranged(work, settings, Some((2500, -80)), true, false), (1440, 40));
    }

    #[test]
    fn where_the_dock_was_left_is_kept() {
        let left = Settings { on: true, edge: Edge::Left, at: 0.25, ..Settings::default() };
        assert_eq!(Settings::read(&left.written()), left);
        let right = Settings { on: false, edge: Edge::Right, at: 1., ..Settings::default() };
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
    fn a_panel_grows_around_the_strip_at_either_edge() {
        let work = (-1600, 40, 0, 1040);
        let alone = Layout::read(&Value::from_json(r#"{"w":60,"h":200}"#).unwrap()).pixels(1.);
        for (edge, x) in [(Edge::Left, 0.), (Edge::Right, 388.)] {
            let layout = Layout::read(&crate::plugins::json_value(&serde_json::json!({
                "count": 2, "w": 448, "h": 560,
                "anchor": { "x": x, "y": 180, "w": 60, "h": 200 }
            })));
            assert_eq!(layout.anchor, [x, 180., 60., 200.]);
            let panel = layout.pixels(1.);
            let corner = panel.place(work, edge, 0.5);
            assert_eq!(panel.strip(corner), alone.strip(alone.place(work, edge, 0.5)));
            assert_eq!(panel.metrics(work, corner), (1000., 400., 1600.));
            assert_eq!(panel.place(work, edge, 0.).1, 40);
            assert_eq!(panel.place(work, edge, 1.).1, 480);
        }
    }

    #[test]
    fn dragging_and_dropping_use_the_strip_center_and_height_in_display_pixels() {
        let work = (100, -1500, 2500, 0);
        let panel = Layout { size: (448., 560.), anchor: [388., 100., 60., 200.], ..Layout::default() }.pixels(1.5);
        let dragged = panel.corner(work, (1400, -1200));
        // The window's centre is left of the middle, its strip is on the right.
        assert!(dragged.0 + panel.size.0 / 2 < 1300);
        let (edge, at) = dropped(work, panel.strip(dragged));
        assert_eq!((edge, at), (Edge::Right, 0.25));
        assert_eq!(panel.metrics(work, dragged), (1000., 200., 1600.));
        assert_eq!(panel.place(work, edge, at), (1828, -1350));
        assert_eq!(panel.corner(work, (0, -1600)), (100, -1500));
        assert_eq!(panel.corner(work, (2600, 200)), (1828, -840));
    }

    #[test]
    fn the_dock_transcript_knows_the_chat_reply_and_tool_actions() {
        let app = zgx_script::testing::TestApp::new(|runtime| {
            let host = ScriptHost::inline(runtime, "dock-chat.luau", r#"
                ui.call_sync("chat.reply_blocks", "")
                ui.call_sync("chat.reply_run", {})
                ui.call_sync("chat.reply_run_of", {})
                for _, name in {"chat.tool_output", "chat.tool_blob"} do
                    ui.call(name, {}):after(function() end, function(err) ui.invoke("failure", err) end)
                end
                return ui.text("dock")
            "#);
            install_transcript(&host);
            // TestApp has no desktop WindowContext. Install the same reply
            // functions as chat::install without opening an engine connection.
            crate::chat::reply_functions(&host);
            host.action("failure", |err| assert!(matches!(text(&err).as_str(), "failed" | "no ref")));
            host
        });
        app.frames(5);
        assert_eq!(app.error(), None);
    }

    #[test]
    fn the_content_says_what_of_the_window_is_there() {
        let said = Value::from_json(r#"{"count":3,"w":320,"h":212,"solid":[{"x":260,"y":0,"w":60,"h":212},{"x":0,"y":40,"w":252,"h":64}]}"#)
            .expect("a table");
        let layout = Layout::read(&said);
        assert!(layout.shows());
        assert_eq!(layout.size, (320., 212.));
        assert_eq!(layout.anchor, [0., 0., 320., 212.]);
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
        let pin = "role:switch \"Pin the dock to the primary display\"";
        let mut app = settings_made(true);
        assert!(app.find(switch).is_some(), "{}", app.tree());
        assert!(app.texts().iter().any(|t| t.starts_with("Show progress and questions in a floating sidebar")), "{:?}", app.texts());
        assert!(!asked_of_the_host(&app).iter().any(|call| call == "dock.set"));
        assert!(app.find(pin).is_some(), "{}", app.tree());
        app.click(pin);
        app.frames(6);
        assert_eq!(asked_of_the_host(&app).iter().filter(|call| *call == "dock.primary").count(), 1);
        app.click(switch);
        app.frames(6);
        assert_eq!(asked_of_the_host(&app).iter().filter(|call| *call == "dock.set").count(), 1, "{:?}", asked_of_the_host(&app));
        // A system without a dock has no switch for one.
        let mut app = settings_made(false);
        assert!(app.find(switch).is_none(), "{}", app.tree());
        assert!(app.find(pin).is_none());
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
            host.shared("zgx.window.size", zgx_script::window_size_value(484., 640.));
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
            for name in [
                "dock.layout",
                "dock.open",
                "dock.drag",
                "dock.words",
                "dock.focus",
                "dock.resize",
                "dock.size",
                "dock.collapse",
                "dock.primary",
                "dock.off",
                "chat.open",
                "sessions.seen",
            ] {
                let told = told.clone();
                host.action(name, move |said| told.borrow_mut().push((name.to_owned(), crate::plugins::value_json(&said))));
            }
            wire(&host);
            host
        });
        assert_eq!(app.error(), None);
        app.ui.scene.borrow_mut().resize(484., 640.);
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
    fn the_dock_lists_the_agents_in_use_chief_first_in_the_sidebars_rows() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        // The chief is listed third and stands first; the one put away isn't there.
        let rows = ["#agent-row-ada", "#agent-row-scout", "#agent-row-otto"];
        let tops: Vec<f32> = rows
            .iter()
            .map(|row| {
                assert!(app.find(row).is_some(), "{row}: {}", app.tree());
                app.bounds(row).y
            })
            .collect();
        assert!(tops[0] < tops[1] && tops[1] < tops[2], "{tops:?}");
        assert!(!app.tree().contains("Retired"), "{}", app.tree());
        // Each says how it is doing, in the words its seat in the office has, and what it is at.
        assert!(app.find("role:button \"Scout, Research, Needs you\"").is_some(), "{}", app.tree());
        assert!(app.find("#dock-agent-scout >> \"Needs you\"").is_some(), "{}", app.tree());
        assert!(app.texts().iter().any(|t| t == "Working: Write the notes"), "{:?}", app.texts());
        // An agent on a computer that is off is dimmed, but not while something of its waits for the person.
        assert!(app.opacity("#dock-agent-otto") > 0.99 && app.opacity("#dock-agent-ada") > 0.99);
        app.host.run_command("dock_fixture.calm");
        app.frames(20);
        assert!(app.opacity("#dock-agent-otto") < 0.6 && app.opacity("#dock-agent-ada") > 0.99);
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn what_waits_stands_under_its_agent_and_goes_when_nothing_waits() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        // One chat stopped on the person, one that went wrong: each under its agent, once, and no list of its own beside them.
        assert!(app.find("role:button \"2 things need you\"").is_some(), "{}", app.tree());
        assert!(app.find("#dock-inbox").is_none() && app.find("#dock-tasks").is_none(), "{}", app.tree());
        for (agent, task, words) in [
            ("#agent-row-scout", "#dock-task-t-report", "Read the Q3 report"),
            ("#agent-row-otto", "#dock-task-t-release", "Cut the release"),
        ] {
            assert_eq!(app.texts().iter().filter(|t| t.contains(words)).count(), 1, "{:?}", app.texts());
            // Its sign and its title in one line, under the agent's name.
            let (row, title) = (app.bounds(task), app.bounds(&format!("{task} >> role:button >> \"{words}\"")));
            let over = app.bounds(agent);
            assert!(row.y >= over.y + over.height && row.y < over.y + over.height + 8., "{row:?} under {over:?}");
            assert!(title.x >= row.x + 40. && title.y >= row.y && title.y + title.height <= row.y + row.height, "{title:?} in {row:?}");
        }
        assert!(app.bounds("#dock-task-t-report").y < app.bounds("#agent-row-otto").y, "a task stands with its own agent");
        // Its button opens the inbox in the main window.
        app.click("#dock-needs");
        app.frames(4);
        assert_eq!(target_of(&crate::plugins::json_value(&last(&told, "dock.open"))), Some(Target::NeedsYou));
        app.host.run_command("dock_fixture.calm");
        app.frames(10);
        assert!(app.find("#dock-task-t-report").is_none() && app.find("#dock-task-t-release").is_none(), "{}", app.tree());
        assert!(app.find("#dock-needs").is_none(), "{}", app.tree());
        assert!(app.find("role:button \"Scout, Research, Idle\"").is_some(), "{}", app.tree());
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn a_row_opens_its_chat_in_the_sidebar_and_back_goes_to_the_list() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        app.click("#agent-row-scout");
        app.frames(20);
        assert_eq!(last(&told, "dock.focus"), true);
        assert_eq!(last(&told, "chat.open"), "scout-main");
        assert_eq!(last(&told, "sessions.seen"), "scout-main");
        assert!(last(&told, "dock.open").is_null());
        // The chat takes the sidebar's place: no strip beside it, nothing to pin.
        assert!(app.find("#dock-list").is_none() && app.find("#dock-panel-pin").is_none(), "{}", app.tree());
        let layout = Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout")));
        assert_eq!(layout.solid, vec![[0., 0., layout.size.0, layout.size.1]]);
        // The main window, at this chat; the sidebar stays at it.
        app.click("#dock-panel-main");
        app.frames(10);
        assert_eq!(target_of(&crate::plugins::json_value(&last(&told, "dock.open"))), Some(Target::Chat("scout-main".into())));
        assert_eq!(last(&told, "dock.focus"), true);
        // Back to the list, and the keyboard goes back to where it was.
        app.click("#dock-panel-back");
        app.frames(10);
        assert_eq!(last(&told, "dock.focus"), false);
        assert!(app.find("#dock-list").is_some(), "{}", app.tree());

        // A task that waits opens that task's chat, not its agent's own.
        app.click("#dock-task-t-release");
        app.frames(20);
        assert_eq!(last(&told, "chat.open"), "t-release");
        assert_eq!(app.error(), None);
    }

    #[test]
    fn losing_activation_keeps_the_chat_open_in_the_sidebar() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        let active = app.host.shared("dock.active", false);
        assert!(app.host.run_command("dock_fixture.open"));
        app.frames(8);
        assert_eq!(last(&told, "dock.focus"), true);
        active.set(Value::Bool(true));
        app.frames(4);
        active.set(Value::Bool(false));
        app.frames(8);
        assert_eq!(last(&told, "dock.focus"), true, "the chat stays, ready to be written in again");
        assert!(app.find("#dock-panel-head").is_some(), "{}", app.tree());
        assert_eq!(app.error(), None);
    }

    #[test]
    fn the_sidebar_tells_its_window_how_large_it_is() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        let layout = Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout")));
        assert!(layout.shows());
        assert_eq!(layout.count, 3);
        // 320 by 560 with 10 of air all round, all of it the window's.
        assert_eq!(layout.size, (340., 580.));
        assert_eq!(layout.solid, vec![[0., 0., 340., 580.]]);
        assert_eq!(layout.anchor, layout.solid[0]);
        let panel = app.bounds("#dock-panel");
        assert_eq!((panel.x, panel.y, panel.width, panel.height), (10., 10., 320., 560.));

        // As small as the person made it, but never smaller than its rows need.
        app.host.run_command("dock_fixture.small");
        app.frames(10);
        let layout = Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout")));
        assert_eq!(layout.size, (268., 280.));
        assert!(app.find("#agent-row-ada").is_some(), "{}", app.tree());

        // Without agents there is nothing to show: the window stays hidden.
        app.host.run_command("dock_fixture.none");
        app.frames(10);
        let layout = Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout")));
        assert_eq!(layout.count, 0);
        assert!(!layout.shows());
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_sidebar_folds_to_a_rail_and_unfolds_at_an_agents_chat() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        app.click("#dock-collapse");
        app.frames(10);
        assert_eq!(last(&told, "dock.collapse"), true);
        let layout = Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout")));
        // The rail: its head, the inbox, three faces and the call, 44 each, with 10 of air all round.
        assert_eq!(layout.size, (76., 292.));
        assert!(app.find("#dock-list").is_none(), "{}", app.tree());
        assert!(app.find("role:button \"Scout, Needs you\"").is_some(), "{}", app.tree());
        assert!(app.find("#dock-needs").is_some() && app.find("#dock-call").is_some(), "{}", app.tree());
        // A face unfolds it at that agent's chat.
        app.click("role:button \"Scout, Needs you\"");
        app.frames(20);
        assert_eq!(last(&told, "dock.collapse"), false);
        assert_eq!(last(&told, "chat.open"), "scout-main");
        assert!(app.find("#dock-panel-head").is_some(), "{}", app.tree());
        assert_eq!(Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout"))).size, (340., 580.));

        // Folded as the window remembers it, from the start.
        let told = Told::default();
        let mut app = dock_made(&told, true);
        app.host.run_command("dock_fixture.collapsed");
        app.frames(10);
        assert_eq!(Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout"))).size.0, 76.);
        app.click("#dock-expand");
        app.frames(10);
        assert_eq!(last(&told, "dock.collapse"), false);
        assert!(app.find("#dock-list").is_some(), "{}", app.tree());
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn a_grip_resizes_the_sidebar_by_how_far_the_window_says_the_pointer_went() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        let stretch = app.host.shared("dock.stretch", Value::Nil);
        // At the right edge the inner side is the left: 80 to the left is 80 wider. (The corner, which TestApp's drag
        // can take hold of: it presses 12 in, past a side grip's 6.)
        stretch.set(stretch_value(-80., 0., true));
        app.drag("#dock-resize-xy", "#dock-resize-xy");
        app.frames(10);
        let phases: Vec<serde_json::Value> = told.borrow().iter().filter(|(n, _)| n == "dock.resize").map(|(_, w)| w.clone()).collect();
        assert_eq!(phases.first(), Some(&serde_json::json!("start")), "{phases:?}");
        assert_eq!(phases.last(), Some(&serde_json::json!("end")), "{phases:?}");
        let size = last(&told, "dock.size");
        assert_eq!((size["w"].as_f64(), size["h"].as_f64()), (Some(400.), Some(560.)), "{size}");
        assert_eq!(Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout"))).size, (420., 580.));

        // Far the other way it is as narrow as it may be; down the foot it grows taller, inside the screen.
        stretch.set(stretch_value(500., 0., true));
        app.drag("#dock-resize-xy", "#dock-resize-xy");
        app.frames(10);
        assert_eq!(last(&told, "dock.size")["w"].as_f64(), Some(248.));
        stretch.set(stretch_value(0., 400., true));
        app.drag("#dock-resize-y", "#dock-resize-y");
        app.frames(10);
        assert_eq!(Layout::read(&crate::plugins::json_value(&last(&told, "dock.layout"))).size, (268., 640.));

        // Where the window can't be resized by its content there are no grips.
        app.host.run_command("dock_fixture.whole");
        app.frames(10);
        assert!(app.find("#dock-resize-x").is_none() && app.find("#dock-resize-xy").is_none(), "{}", app.tree());
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_dock_pins_and_unpins_from_its_header() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        app.click("#dock-pin-primary");
        app.frames(4);
        assert_eq!(last(&told, "dock.primary"), true);
        app.host.run_command("dock_fixture.primary");
        app.frames(4);
        app.click("#dock-unpin-primary");
        app.frames(4);
        assert_eq!(last(&told, "dock.primary"), false);
        assert_eq!(app.error(), None);
    }

    #[test]
    fn the_sidebar_turns_itself_off_and_opens_wavex() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        app.click("#dock-open-main");
        app.frames(4);
        assert_eq!(target_of(&crate::plugins::json_value(&last(&told, "dock.open"))), None);
        assert!(told.borrow().iter().all(|(n, _)| n != "dock.off"));
        app.click("#dock-off");
        app.frames(4);
        assert_eq!(told.borrow().iter().filter(|(n, _)| n == "dock.off").count(), 1);
        assert_eq!(app.error(), None);
    }

    #[test]
    fn folding_resizing_and_turning_off_are_kept_for_the_next_start() {
        let kept = Settings { on: true, primary: true, edge: Edge::Left, at: 0.25, collapsed: true, width: 360., height: 480. };
        assert_eq!(Settings::read(&kept.written()), kept);
        // A file from before the sidebar is the sidebar at its default size, unfolded.
        let old = Settings::read(r#"{"on":true,"edge":"right","at":0.5}"#);
        assert_eq!((old.collapsed, old.width, old.height), (false, 0., 0.));
        // Sizes that aren't ones are the default; ones out of reason are the nearest that is.
        let odd = Settings::read(r#"{"width":-3,"height":"tall"}"#);
        assert_eq!((odd.width, odd.height), (0., 0.));
        let huge = Settings::read(r#"{"width":1e9,"height":12}"#);
        assert_eq!((huge.width, huge.height), (WIDTHS.1, HEIGHTS.0));

        // What the content says is kept, and published back to it.
        let dock = Rc::new(Dock::new(Settings { on: true, ..Settings::default() }));
        dock.fold(true);
        assert!(dock.settings.get().collapsed);
        assert!(dock.value().field("collapsed").is_some_and(Value::truthy));
        dock.sized(&Value::from_json(r#"{"w":300.4,"h":500}"#).unwrap());
        assert_eq!((dock.settings.get().width, dock.settings.get().height), (300., 500.));
        assert_eq!(dock.value().field("width").and_then(Value::as_f64), Some(300.));
        // Nothing said, nothing changed.
        dock.sized(&Value::Nil);
        assert_eq!(dock.settings.get().width, 300.);
        // Turned off, it is off at the next start too; the size and fold stay for when it is turned on again.
        dock.set(false);
        assert!(!dock.settings.get().on && dock.settings.get().collapsed && dock.settings.get().width == 300.);
    }

    #[test]
    fn resize_and_drag_respect_retina_scaling_and_the_menu_bar() {
        let work = (-2400, 60, 0, 1800);
        let geometry = Geometry { size: (680, 1160), anchor: (0, 0, 680, 1160), scale: 2. };
        assert_eq!(geometry.resize_at(work, Edge::Right, 120), (-680, 120));
        assert_eq!(geometry.resize_at(work, Edge::Left, 900), (-2400, 640));
        assert_eq!(geometry.dragged_by(work, (-680, 120), (-100., 40.)), (-880, 200));
        assert_eq!(geometry.dragged_by(work, (-680, 120), (-1200., -200.)), (-2400, 60));
    }

    #[test]
    fn unshaped_desktop_can_resize_the_panel() {
        let told = Told::default();
        let mut app = dock_made(&told, false);
        app.host.run_command("dock_fixture.mac");
        app.frames(10);
        let stretch = app.host.shared("dock.stretch", Value::Nil);
        stretch.set(stretch_value(-54., -60., true));
        app.drag("#dock-resize-xy", "#dock-resize-xy");
        app.frames(10);
        let size = last(&told, "dock.size");
        assert_eq!((size["w"].as_f64(), size["h"].as_f64()), (Some(374.), Some(500.)), "{size}");
    }

    #[test]
    fn the_pointer_is_measured_in_points_on_the_display_it_is_on() {
        assert_eq!(pulled((100, 100), (40, 250), 1.5), (-40., 100.));
        assert_eq!(pulled((0, 0), (10, 10), 0.), (10., 10.), "no scale is one pixel a point");
        let s = stretch_value(-4., 2., true);
        assert_eq!(s.field("dx").and_then(Value::as_f64), Some(-4.));
        assert!(s.field("on").is_some_and(Value::truthy));
    }


    #[test]
    fn the_dock_gives_the_tray_its_words() {
        let told = Told::default();
        let _app = dock_made(&told, true);
        let words = words_of(&crate::plugins::json_value(&last(&told, "dock.words")));
        assert_eq!((words.open.as_str(), words.off.as_str(), words.quit.as_str()), ("Open Wavex", "Turn Off Dock", "Quit Wavex"));
    }

    #[test]
    fn the_dock_calls_the_chief_from_its_foot_and_ends_the_call_there() {
        let told = Told::default();
        let mut app = dock_made(&told, true);
        // The call is the sidebar's foot, under every agent, and names who it reaches. It is there whether or not
        // the app's own window is open beside the dock: the call is the app's (`voice_call.rs`).
        assert!(app.find("role:button \"Call Ada\"").is_some(), "{}", app.tree());
        let (call, lowest, panel) = (app.bounds("#dock-call"), app.bounds("#agent-row-otto"), app.bounds("#dock-panel"));
        assert!(call.y >= lowest.y + lowest.height, "{call:?} {lowest:?}");
        assert!(call.y + call.height <= panel.y + panel.height, "inside the sidebar: {call:?} {panel:?}");
        // One line: its sign beside its words, all of it inside the button.
        assert_eq!(call.height, 40., "{call:?}");
        let words = app.bounds("#dock-call >> \"Call Ada\"");
        assert!(words.x >= call.x + 24. && words.y >= call.y && words.y + words.height <= call.y + call.height, "{words:?} in {call:?}");

        // A click calls, by the request the agents pages make, without the window having the keyboard.
        assert!(told.borrow().iter().all(|(said, _)| said != "voice.call"));
        app.click("#dock-call");
        app.frames(6);
        let asked = last(&told, "voice.call");
        assert_eq!((asked["op"].as_str(), asked["agent"].as_str(), asked["host"].as_str()), (Some("start"), Some("ada"), Some("mac")), "{asked}");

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
        assert_eq!(app.error(), None);
        assert_eq!(warned(&app), Vec::<String>::new());
    }
}
