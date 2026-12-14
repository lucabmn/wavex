# Ask: an icon in the system tray, with a menu

**Priority: medium.** A feature waits on it. With Wavex's agent dock on, the
app stays running after its main window is closed; the person needs
somewhere to open it again or quit it. On Windows that is an icon in the
notification area with a menu (Open Wavex, Turn Off Dock, Quit Wavex).

**Today.** zgx has no tray or status item (`crates/zgx-desktop` has
`notify.rs`, the badge and the app menu, nothing for `Shell_NotifyIcon` or
`NSStatusItem`). An app left with no ordinary window has, on Windows, no
place the person can reach it from.

**Ask:** a tray icon an app makes and drops:

1. `WindowFactory::tray(TrayOptions { icon, tooltip, menu }) -> TrayHandle`,
   with the menu as the app menu's items are built (a title and a command
   each, separators), so its words follow the language, and `set_menu`,
   `set_tooltip`; dropped, the icon goes.
2. A click on the icon as an application event (to open the app).
3. Windows: `Shell_NotifyIconW` version 4, put back on `TaskbarCreated`;
   macOS: `NSStatusItem`; Linux: StatusNotifierItem where the desktop has one,
   and a capability that says where it doesn't.

**Wavex meanwhile:** `apps/zgx/src/tray.rs`, Windows only: a hidden window
of its own on the app's thread, `Shell_NotifyIconW`, `TrackPopupMenu`, the
words handed over from the dock's Luau (`dock.words`) so they are translated.
On macOS there is no icon: the app's Dock icon and menu bar open and quit it.

**Seen on:** zgx `95e8d09e` (Wavex's pin); Windows 11 26300.
