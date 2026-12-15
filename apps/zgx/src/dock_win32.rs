//! What the dock's window needs on Windows and zgx can't say of a window yet
//! (zgx-asks/dock-window): no taskbar button, no focus taken by the strip or
//! by being shown, a shape the pointer goes through outside of, and where it
//! stands on the desktop. zgx hands out no window handle either, so the
//! window is found by its title among this thread's.
//!
//! winit writes a window's styles anew whenever one of its own flags changes
//! (shown, hidden, its level), so the styles are held where Windows asks
//! before it changes them, not set once. And it shows a window with
//! `SW_SHOW`, which activates it whatever its styles say: that is refused
//! where Windows asks before it activates one of this thread's windows.

use windows_sys::core::BOOL;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, RGN_OR,
        MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint, SetWindowRgn,
    },
    System::Threading::GetCurrentThreadId,
    UI::{
        HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
        Input::KeyboardAndMouse::{GetActiveWindow, SetActiveWindow, SetFocus},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            CallNextHookEx, EnumThreadWindows, GWL_EXSTYLE, GWL_STYLE, GetCursorPos, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
            HCBT_ACTIVATE, HHOOK, MA_NOACTIVATE, STYLESTRUCT, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
            SetWindowsHookExW, UnhookWindowsHookEx, WH_CBT, WM_MOUSEACTIVATE, WM_NCDESTROY, WM_STYLECHANGING, WS_EX_APPWINDOW,
            GetForegroundWindow, IsWindowVisible, SetForegroundWindow, WM_ACTIVATE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
            WM_DISPLAYCHANGE, WM_DPICHANGED, WM_SETTINGCHANGE,
        },
    },
};

const SUBCLASS_ID: usize = 0x7776_646b; // "wvdk"

/// The styles a floating window keeps, of the extended ones Windows is about
/// to give it. Even while typing, it stays out of the taskbar and Alt+Tab.
fn floating_styles(asked: u32, typing: bool) -> u32 {
    let tool = (asked | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
    if typing { tool & !WS_EX_NOACTIVATE } else { tool | WS_EX_NOACTIVATE }
}

/// The dock's window, as Windows knows it.
#[derive(Clone, Copy)]
pub struct Native(HWND);

/// A rectangle in the desktop's pixels: left, top, right, bottom.
pub type Edges = (i32, i32, i32, i32);

struct Wanted {
    title: Vec<u16>,
    found: HWND,
}

unsafe extern "system" fn by_title(hwnd: HWND, wanted: LPARAM) -> BOOL {
    let wanted = unsafe { &mut *(wanted as *mut Wanted) };
    let mut title = [0u16; 64];
    let len = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) }.max(0) as usize;
    if title[..len] == wanted.title[..] {
        wanted.found = hwnd;
        return 0;
    }
    1
}

unsafe extern "system" fn held(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, id: usize, _data: usize) -> LRESULT {
    match message {
        WM_STYLECHANGING if wparam as i32 == GWL_EXSTYLE => {
            let styles = unsafe { &mut *(lparam as *mut STYLESTRUCT) };
            styles.styleNew = floating_styles(styles.styleNew, TYPING.get());
        }
        // A click on it leaves the window the person works in active.
        WM_MOUSEACTIVATE if !TYPING.get() => return MA_NOACTIVATE as LRESULT,
        // A pinned panel can take focus again after a click elsewhere.
        WM_MOUSEACTIVATE => remember_foreground(hwnd),
        // winit also requires non-client activation for its focus event.
        // A frameless tool window can be active without that event.
        WM_ACTIVATE => {
            ACTIVE.with_borrow(|callback| {
                if let Some(tell) = callback {
                    tell(wparam & 0xffff != 0);
                }
            });
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
            DISPLAY.with_borrow(|callback| {
                if let Some(tell) = callback {
                    tell();
                }
            });
        }
        WM_NCDESTROY => {
            unsafe { RemoveWindowSubclass(hwnd, Some(held), id) };
            unwatch(hwnd);
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

thread_local! {
    /// The floating window of this thread, and the hook that keeps it from being activated.
    static WATCHED: std::cell::Cell<(HWND, HHOOK)> = const { std::cell::Cell::new((std::ptr::null_mut(), std::ptr::null_mut())) };
    static TYPING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static PREVIOUS: std::cell::Cell<HWND> = const { std::cell::Cell::new(std::ptr::null_mut()) };
    static ACTIVE: std::cell::RefCell<Option<Box<dyn Fn(bool)>>> = const { std::cell::RefCell::new(None) };
    static DISPLAY: std::cell::RefCell<Option<Box<dyn Fn()>>> = const { std::cell::RefCell::new(None) };
}

fn remember_foreground(window: HWND) {
    let mut previous = unsafe { GetForegroundWindow() };
    if previous.is_null() {
        previous = unsafe { GetActiveWindow() };
    }
    if previous != window && !previous.is_null() {
        PREVIOUS.set(previous);
    }
}

/// Windows asks here before it activates a window of this thread, however
/// that came about. Only the open chat may be activated.
unsafe extern "system" fn refused(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let (window, hook) = WATCHED.with(std::cell::Cell::get);
    if code == HCBT_ACTIVATE as i32 && !window.is_null() && wparam as HWND == window && !TYPING.get() {
        return 1;
    }
    unsafe { CallNextHookEx(hook, code, wparam, lparam) }
}

fn watch(window: HWND) {
    let (_, old) = WATCHED.with(std::cell::Cell::get);
    if !old.is_null() {
        unsafe { UnhookWindowsHookEx(old) };
    }
    // This thread's windows alone: nothing of another program is hooked.
    let hook = unsafe { SetWindowsHookExW(WH_CBT, Some(refused), std::ptr::null_mut(), GetCurrentThreadId()) };
    WATCHED.with(|watched| watched.set((window, hook)));
}

fn unwatch(window: HWND) {
    let (watched, hook) = WATCHED.with(std::cell::Cell::get);
    if watched == window {
        ACTIVE.take();
        DISPLAY.take();
        if !hook.is_null() {
            unsafe { UnhookWindowsHookEx(hook) };
        }
        WATCHED.with(|watched| watched.set((std::ptr::null_mut(), std::ptr::null_mut())));
    }
}

impl Native {
    /// This thread's top-level window titled `title`, hidden or shown.
    pub fn find(title: &str) -> Option<Native> {
        let mut wanted = Wanted { title: title.encode_utf16().collect(), found: std::ptr::null_mut() };
        unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(by_title), &mut wanted as *mut Wanted as LPARAM) };
        (!wanted.found.is_null()).then_some(Native(wanted.found))
    }

    /// Makes it a floating window from now on. Called while it is hidden: a
    /// window shown with a taskbar button keeps it until it is shown again.
    pub fn float(&self, active: impl Fn(bool) + 'static, display: impl Fn() + 'static) {
        ACTIVE.set(Some(Box::new(active)));
        DISPLAY.set(Some(Box::new(display)));
        TYPING.set(false);
        PREVIOUS.set(std::ptr::null_mut());
        unsafe {
            SetWindowSubclass(self.0, Some(held), SUBCLASS_ID, 0);
            let now = GetWindowLongPtrW(self.0, GWL_EXSTYLE);
            SetWindowLongPtrW(self.0, GWL_EXSTYLE, floating_styles(now as u32, false) as isize);
        }
        watch(self.0);
    }

    fn allow_activation(&self, on: bool) {
        TYPING.set(on);
        unsafe {
            let now = GetWindowLongPtrW(self.0, GWL_EXSTYLE);
            SetWindowLongPtrW(self.0, GWL_EXSTYLE, floating_styles(now as u32, on) as isize);
        }
    }

    pub fn focus(&self, on: bool) {
        if on {
            remember_foreground(self.0);
        }
        self.allow_activation(on);
        unsafe {
            if on {
                SetForegroundWindow(self.0);
                // There may be no system foreground (e.g. a locked desktop).
                // In that case select the keyboard target in our queue too.
                if GetForegroundWindow().is_null() {
                    SetActiveWindow(self.0);
                }
                if GetActiveWindow() == self.0 {
                    SetFocus(self.0);
                }
            } else {
                let previous = PREVIOUS.replace(std::ptr::null_mut());
                // Closing on blur must never undo a click in another app.
                let foreground = GetForegroundWindow();
                if foreground.is_null() && GetActiveWindow() == self.0 {
                    SetActiveWindow(previous);
                } else if foreground == self.0
                    && (previous.is_null() || IsWindowVisible(previous) == 0 || SetForegroundWindow(previous) == 0)
                {
                    SetActiveWindow(std::ptr::null_mut());
                }
            }
        }
    }

    /// Its style and extended style, as they stand.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn styles(&self) -> (u32, u32) {
        unsafe { (GetWindowLongPtrW(self.0, GWL_STYLE) as u32, GetWindowLongPtrW(self.0, GWL_EXSTYLE) as u32) }
    }

    /// How many pixels a point is on the display it is on.
    pub fn scale(&self) -> f64 {
        match unsafe { GetDpiForWindow(self.0) } {
            0 => 1.,
            dpi => f64::from(dpi) / 96.,
        }
    }

    /// Where it is on the desktop.
    pub fn frame(&self) -> Option<Edges> {
        let mut rect = RECT::default();
        (unsafe { GetWindowRect(self.0, &mut rect) } != 0).then_some((rect.left, rect.top, rect.right, rect.bottom))
    }

    /// The desktop origin always belongs to the primary monitor. Read both
    /// work area and DPI there before moving a window from another display.
    pub fn display(&self, primary: bool) -> Option<(Edges, f64)> {
        let monitor = if primary {
            unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) }
        } else {
            unsafe { MonitorFromWindow(self.0, MONITOR_DEFAULTTONEAREST) }
        };
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
            return None;
        }
        let (mut x, mut y) = (0, 0);
        let scale = if primary && unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) } == 0 && x > 0 {
            f64::from(x) / 96.
        } else {
            self.scale()
        };
        let work = info.rcWork;
        Some(((work.left, work.top, work.right, work.bottom), scale))
    }

    pub fn set_frame(&self, (x, y): (i32, i32), (w, h): (i32, i32)) {
        unsafe { SetWindowPos(self.0, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
    }

    /// Moves its top left corner there, as it is: no focus, no change of order.
    pub fn move_to(&self, x: i32, y: i32) {
        unsafe { SetWindowPos(self.0, std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
    }

    /// Cuts it to `solid` (rectangles in its own pixels): it draws nothing
    /// outside them, and a click there goes to the window behind. None of
    /// them leaves nothing of it on the screen.
    pub fn shape(&self, solid: &[Edges]) {
        unsafe {
            let whole = CreateRectRgn(0, 0, 0, 0);
            for &(left, top, right, bottom) in solid {
                let part = CreateRectRgn(left, top, right, bottom);
                CombineRgn(whole, whole, part, RGN_OR);
                DeleteObject(part);
            }
            // The window owns the region from here, unless it wasn't taken.
            if SetWindowRgn(self.0, whole, 1) == 0 {
                DeleteObject(whole);
            }
        }
    }
}

/// Where the pointer is on the desktop.
pub fn pointer() -> Option<(i32, i32)> {
    let mut at = POINT::default();
    (unsafe { GetCursorPos(&mut at) } != 0).then_some((at.x, at.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_floating_window_stays_a_tool_window_while_typing() {
        // What winit gives an undecorated window: on the taskbar, topmost.
        const WS_EX_TOPMOST: u32 = 0x0000_0008;
        let kept = floating_styles(WS_EX_APPWINDOW | WS_EX_TOPMOST, false);
        assert_eq!(kept & WS_EX_APPWINDOW, 0, "a taskbar button");
        assert_eq!(kept & WS_EX_TOOLWINDOW, WS_EX_TOOLWINDOW);
        assert_eq!(kept & WS_EX_NOACTIVATE, WS_EX_NOACTIVATE);
        assert_eq!(kept & WS_EX_TOPMOST, WS_EX_TOPMOST, "what else it was given stays");
        assert_eq!(floating_styles(kept, false), kept);
        assert_eq!(floating_styles(kept, true), WS_EX_TOOLWINDOW | WS_EX_TOPMOST);
    }

    #[test]
    fn a_floated_window_keeps_its_styles_whatever_is_written_over_them() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, SetActiveWindow};
        use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, SendMessageW, WS_POPUP};
        let class: Vec<u16> = "STATIC".encode_utf16().chain([0]).collect();
        // Never shown: a window to ask Windows about, nothing on the screen.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_APPWINDOW,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP,
                0,
                0,
                10,
                10,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!window.is_null());
        let native = Native(window);
        let changes = std::rc::Rc::new(std::cell::Cell::new(0));
        let heard = changes.clone();
        native.float(|_| {}, move || heard.set(heard.get() + 1));
        unsafe {
            SendMessageW(window, WM_DISPLAYCHANGE, 0, 0);
            SendMessageW(window, WM_SETTINGCHANGE, 0, 0);
        }
        assert_eq!(changes.get(), 2);
        // What winit does on every show and hide: its own styles, written over ours.
        unsafe { SetWindowLongPtrW(window, GWL_EXSTYLE, WS_EX_APPWINDOW as isize) };
        let held = WS_EX_APPWINDOW | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        assert_eq!(native.styles().1 & held, WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE);
        // And a click on it is told not to make it the active window.
        assert_eq!(unsafe { SendMessageW(window, WM_MOUSEACTIVATE, 0, 0) }, MA_NOACTIVATE as isize);
        // Nor does asking Windows outright: the window stays out of this thread's active place.
        unsafe { SetActiveWindow(window) };
        assert_ne!(unsafe { GetActiveWindow() }, window);
        native.allow_activation(true);
        unsafe { SetWindowLongPtrW(window, GWL_EXSTYLE, (WS_EX_APPWINDOW | WS_EX_NOACTIVATE) as isize) };
        assert_eq!(native.styles().1 & held, WS_EX_TOOLWINDOW);
        assert_ne!(unsafe { SendMessageW(window, WM_MOUSEACTIVATE, 0, 0) }, MA_NOACTIVATE as isize);
        native.allow_activation(false);
        assert_eq!(native.styles().1 & held, WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE);
        unsafe { DestroyWindow(window) };
        assert!(WATCHED.with(std::cell::Cell::get).1.is_null(), "its hook goes with it");
    }
}
