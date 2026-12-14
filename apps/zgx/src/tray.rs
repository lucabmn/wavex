//! Wavex's icon in the system tray while the dock is on: what brings the app
//! back once its window is closed, and what quits it. Windows alone
//! (`Shell_NotifyIcon`, as zgx has no tray yet: zgx-asks/tray-icon); elsewhere
//! there is none, and the app's own menu and Dock icon do it.

/// What the tray says, in the person's language.
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub open: String,
    pub off: String,
    pub quit: String,
    pub tip: String,
}

impl Default for Words {
    fn default() -> Self {
        Self { open: "Open Wavex".into(), off: "Turn Off Dock".into(), quit: "Quit Wavex".into(), tip: "Wavex".into() }
    }
}

/// What the person chose from the tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chosen {
    Open,
    Off,
    Quit,
}

#[cfg(not(windows))]
pub struct Tray;

#[cfg(not(windows))]
impl Tray {
    pub fn show(_words: Words, _on: impl Fn(Chosen) + 'static) -> Option<Tray> {
        None
    }

    pub fn set_words(&self, _words: Words) {}
}

#[cfg(windows)]
pub use win32::Tray;

#[cfg(windows)]
mod win32 {
    use std::cell::RefCell;

    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NINF_KEY,
                NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, GWLP_USERDATA, GetCursorPos,
                GetWindowLongPtrW, IDI_APPLICATION, LoadIconW, MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassW,
                RegisterWindowMessageW, SetForegroundWindow, SetWindowLongPtrW, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
                TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CONTEXTMENU, WM_LBUTTONDBLCLK, WM_NULL, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
            },
        },
    };

    use super::{Chosen, Words};

    const CLASS: &str = "WavexTray";
    const ICON_ID: u32 = 1;
    /// What the icon tells its window about, with what happened in `lparam`.
    const TOLD: u32 = WM_APP + 1;
    const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
    const CHOICES: [Chosen; 3] = [Chosen::Open, Chosen::Off, Chosen::Quit];

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct State {
        words: RefCell<Words>,
        on: Box<dyn Fn(Chosen)>,
        /// Explorer's word that its taskbar is new (it restarted): the icon is put back.
        taskbar_created: u32,
    }

    /// The icon, there for as long as this is kept.
    pub struct Tray {
        hwnd: HWND,
        state: *mut State,
    }

    fn icon_data(hwnd: HWND, words: &Words) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: ICON_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: TOLD,
            ..Default::default()
        };
        unsafe {
            // The app's own icon (dist/windows/wavex.rc), else Windows' for any app.
            let own = LoadIconW(GetModuleHandleW(std::ptr::null()), ICON_ID as usize as *const u16);
            data.hIcon = if own.is_null() { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) } else { own };
        }
        for (to, from) in data.szTip.iter_mut().zip(words.tip.encode_utf16().take(127)) {
            *to = from;
        }
        data
    }

    fn add(hwnd: HWND, words: &Words) -> bool {
        let mut data = icon_data(hwnd, words);
        unsafe {
            if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                return false;
            }
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
        true
    }

    fn menu(hwnd: HWND, state: &State) -> Option<Chosen> {
        let words = state.words.borrow().clone();
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return None;
            }
            AppendMenuW(menu, MF_STRING, 1, wide(&words.open).as_ptr());
            AppendMenuW(menu, MF_STRING, 2, wide(&words.off).as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            AppendMenuW(menu, MF_STRING, 3, wide(&words.quit).as_ptr());
            let mut at = POINT::default();
            GetCursorPos(&mut at);
            // A menu of a window that isn't in front never closes on a click elsewhere.
            SetForegroundWindow(hwnd);
            let chosen =
                TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, at.x, at.y, 0, hwnd, std::ptr::null());
            PostMessageW(hwnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
            usize::try_from(chosen).ok().and_then(|n| n.checked_sub(1)).and_then(|n| CHOICES.get(n).copied())
        }
    }

    unsafe extern "system" fn told(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let state = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const State;
        if let Some(state) = unsafe { state.as_ref() } {
            if message == TOLD {
                // Version 4 puts what happened in the low word.
                let chosen = match (lparam as u32) & 0xffff {
                    NIN_SELECT | NIN_KEYSELECT | WM_LBUTTONDBLCLK => Some(Chosen::Open),
                    WM_CONTEXTMENU => menu(hwnd, state),
                    _ => None,
                };
                if let Some(chosen) = chosen {
                    (state.on)(chosen);
                }
                return 0;
            }
            if message == state.taskbar_created {
                add(hwnd, &state.words.borrow());
                return 0;
            }
        }
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    impl Tray {
        /// Puts the icon in the tray; `on` hears what the person chooses, on
        /// this thread. None when Windows refuses one.
        pub fn show(words: Words, on: impl Fn(Chosen) + 'static) -> Option<Tray> {
            unsafe {
                let instance = GetModuleHandleW(std::ptr::null());
                let class = wide(CLASS);
                // Registered twice, the second is refused and the first serves.
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(told), hInstance: instance, lpszClassName: class.as_ptr(), ..Default::default() });
                // A window of its own, never shown: a message-only one isn't told that the taskbar is new.
                let hwnd = CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    class.as_ptr(),
                    class.as_ptr(),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    instance,
                    std::ptr::null(),
                );
                if hwnd.is_null() {
                    return None;
                }
                let state = Box::into_raw(Box::new(State {
                    words: RefCell::new(words.clone()),
                    on: Box::new(on),
                    taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
                }));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
                let tray = Tray { hwnd, state };
                add(hwnd, &words).then_some(tray)
            }
        }

        pub fn set_words(&self, words: Words) {
            let state = unsafe { &*self.state };
            if *state.words.borrow() == words {
                return;
            }
            *state.words.borrow_mut() = words.clone();
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &icon_data(self.hwnd, &words)) };
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &icon_data(self.hwnd, &Words::default()));
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                DestroyWindow(self.hwnd);
                drop(Box::from_raw(self.state));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_has_words_before_the_interface_says_its_own() {
        let words = Words::default();
        for word in [&words.open, &words.off, &words.quit, &words.tip] {
            assert!(!word.is_empty());
        }
    }
}
