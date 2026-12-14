# Ask: a floating tool window (no taskbar button, never activated, cut to its content)

**Priority: medium.** A feature waits on it. Wavex 3.0 has an agent dock: a
narrow window at the screen's edge, over other apps' windows, with the
person's agents in it. A click on it must leave the app the person works in
in front. zgx gives the window (transparent, no frame, no shadow,
`WindowLevel::AlwaysOnTop`, hidden until its content is ready), and the
process stays alive on it after the main window closes. What is missing is
below; on Windows Wavex bridges all of it over the window's handle, on macOS
it has none of it.

**Today** (zgx `95e8d09e`, `crates/zgx-desktop`):

1. **No way to keep a window off the taskbar.** `WindowOptions` has no
   `skip_taskbar`; winit's `to_window_styles` always adds `WS_EX_APPWINDOW`.
   The dock gets a taskbar button and a place in Alt+Tab.
2. **No way to open a window that is never activated.** winit's
   `WindowAttributes::active` isn't reachable from `WindowOptions`, so
   `MARKER_ACTIVATE` is always set and every `set_visible(true)` is
   `ShowWindow(SW_SHOW)`: the window takes activation as it shows, and a click
   on it takes it again. `WS_EX_NOACTIVATE` set from outside doesn't help the
   first of these (`SW_SHOW` activates whatever the styles say), and doesn't
   last either: `apply_diff` writes `GWL_STYLE`/`GWL_EXSTYLE` anew on every
   flag change (shown, hidden, level).
3. **No native handle.** `WindowHandle` and `WindowContext` hand out nothing
   an app could pass to the platform (`HWND`, `NSWindow`), so the bridge finds
   its window by title among the thread's (`EnumThreadWindows`). And the
   window doesn't exist yet in the `open` callback: it has to wait for
   `window_info.ready`.
4. **Pointer pass-through is all or nothing.** `set_pointer_passthrough`
   covers the whole window. A window with content beside empty, transparent
   room (the dock's strip, and the card that shows beside an agent on hover)
   takes the clicks meant for whatever is under its empty part.
5. **A display's usable area isn't told.** `DisplayInfo` has `position` and
   `size`, not the area without the taskbar or the menu bar and Dock, so a
   window can't be put against the edge of what is free.
6. **Anchored panels don't show while the app is at the back.** A tooltip or
   hover card in a window of its own is held back while none of the app's
   windows is active, which a never-activated window always is. The dock
   draws its card inside its own window instead, which is why it needs 4.

**Repro** (Windows): `WindowOptions { transparent: true, decorations: false,
level: WindowLevel::AlwaysOnTop, visible: false, .. }` opened beside a main
window, then `set_visible(true)`. `GetWindowLongPtrW(GWL_EXSTYLE)` reads
`0x00240118`: `WS_EX_APPWINDOW` set, no `WS_EX_TOOLWINDOW`, no
`WS_EX_NOACTIVATE`; `GetGUIThreadInfo` names the new window as the thread's
active one.

**Ask:**

1. `WindowOptions::taskbar: bool` (default true): `WS_EX_TOOLWINDOW` without
   `WS_EX_APPWINDOW` on Windows, `_NET_WM_STATE_SKIP_TASKBAR` on X11; on macOS
   a window that isn't in the Window menu or Mission Control's row
   (`NSWindowCollectionBehavior` transient or stationary, `excludedFromWindowsMenu`).
2. `WindowOptions::activates: bool` (default true): `with_active(false)` and
   `WS_EX_NOACTIVATE` held through `apply_diff` on Windows; a non-activating
   `NSPanel` on macOS, as `popup_window.rs` already makes for popups.
3. A raw handle on `WindowHandle` or `WindowContext`
   (`raw_window_handle::HasWindowHandle`), valid once `window_info.ready`.
4. A hit region: `WindowHandle::set_hit_region(&[Rect])` in points (the
   pointer passes through everywhere else), or pass-through for whatever is
   fully transparent.
5. `DisplayInfo::usable: (position, size)`: `rcWork` on Windows,
   `NSScreen.visibleFrame` on macOS.
6. Anchored panels of a window that is never activated show on hover.

**Wavex meanwhile:** `apps/zgx/src/dock_win32.rs` (Windows only) finds the
window by its title once `ready`, holds `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`
in a subclass on `WM_STYLECHANGING`, answers `WM_MOUSEACTIVATE` with
`MA_NOACTIVATE`, refuses the window's activation in a thread-local `WH_CBT`
hook (`HCBT_ACTIVATE`), cuts the window to its content with `SetWindowRgn`,
and reads `rcWork` to place it. On macOS the dock is zgx's window as it is: a
strip with a Dock presence that takes focus on a click, no hover card, where
the system puts it. Linux has no dock. With 1 to 5 in zgx the bridge goes;
with 6 the card becomes a `ds` hover card and 4 isn't needed for it.

**Seen on:** zgx `95e8d09e` (Wavex's pin); Windows 11 26300. macOS and Linux
read from the source, not run.
