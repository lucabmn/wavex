#![allow(unexpected_cfgs)]


pub mod links;

use std::sync::Mutex;

const DISABLE_ENV: &str = "WAVEX_DISABLE_NOTIFICATIONS";

pub const AGENT_UPDATES_TARGET: &str = "__wavex_agent_updates__";

pub const LINK_PREFIX: &str = "wavex://notification/";

/// The link of a notification that belongs to no chat: it brings Wavex forward as it is.
pub const FRONT_LINK: &str = "wavex://open";

pub fn link(target: &str) -> String {
    format!("{LINK_PREFIX}{target}")
}

pub fn link_target(url: &str) -> Option<&str> {
    url.strip_prefix(LINK_PREFIX)
        .filter(|target| !target.is_empty())
}

type ClickHandler = Box<dyn Fn(String) + Send>;

static CLICK: Mutex<Option<ClickHandler>> = Mutex::new(None);

pub fn post(title: &str, body: &str, target: Option<&str>) {
    if std::env::var_os(DISABLE_ENV).is_some() {
        return;
    }
    post_impl(title, body, target);
}

pub fn on_click(handler: impl Fn(String) + Send + 'static) {
    *CLICK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(handler));
    #[cfg(target_os = "macos")]
    on_main(|| unsafe { macos::install_delegate() });
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn clicked(target: String) {
    if let Some(handler) = CLICK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
    {
        handler(target);
    }
}

pub fn set_app_bundle_id(id: &str) {
    #[cfg(target_os = "macos")]
    {
        let _ = macos::APP_BUNDLE_ID.set(id.replace('\0', ""));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = id;
}

pub fn bundle_id_of(app: &std::path::Path) -> Option<String> {
    let plist = std::fs::read_to_string(app.join("Contents").join("Info.plist")).ok()?;
    let key = plist.find("<key>CFBundleIdentifier</key>")?;
    let rest = &plist[key..];
    let start = rest.find("<string>")? + "<string>".len();
    let end = rest[start..].find("</string>")?;
    Some(rest[start..start + end].trim().to_owned()).filter(|id| !id.is_empty())
}

#[cfg(target_os = "macos")]
fn on_main(work: impl FnOnce() + Send + 'static) {
    use std::ffi::c_void;
    unsafe extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(
            queue: *const c_void,
            context: *mut c_void,
            work: extern "C" fn(*mut c_void),
        );
        fn pthread_main_np() -> i32;
    }
    extern "C" fn trampoline(context: *mut c_void) {
        let work = unsafe { Box::from_raw(context as *mut Box<dyn FnOnce() + Send>) };
        work();
    }
    if unsafe { pthread_main_np() } != 0 {
        work();
        return;
    }
    let boxed: Box<Box<dyn FnOnce() + Send>> = Box::new(Box::new(work));
    unsafe {
        dispatch_async_f(
            &raw const _dispatch_main_q,
            Box::into_raw(boxed) as *mut c_void,
            trampoline,
        );
    }
}

#[cfg(target_os = "macos")]
fn post_impl(title: &str, body: &str, target: Option<&str>) {
    let (title, body, target) = (title.to_owned(), body.to_owned(), target.map(str::to_owned));
    on_main(move || {
        if unsafe { macos::post_user_notification(&title, &body, target.as_deref()) } {
            return;
        }
        tracing::warn!("no notification center for this process; posting through osascript");
        let script = format!(
            "display notification \"{}\" with title \"{}\"",
            applescript_escape(&body),
            applescript_escape(&title),
        );
        std::thread::spawn(move || {
            let result = std::process::Command::new("osascript")
                .args(["-e", &script])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            match result {
                Ok(status) if status.success() => {}
                Ok(status) => tracing::debug!(?status, "osascript notification failed"),
                Err(err) => tracing::debug!(error = %err, "osascript unavailable"),
            }
        });
    });
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{CStr, CString, c_char};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use objc::declare::ClassDecl;
    use objc::runtime::{BOOL, Class, Imp, Method, Object, Sel, YES};
    use objc::{class, msg_send, sel, sel_impl};

    pub(super) fn load_foundation() -> bool {
        static LOADED: OnceLock<bool> = OnceLock::new();
        *LOADED.get_or_init(|| {
            unsafe extern "C" {
                fn dlopen(path: *const c_char, mode: i32) -> *mut std::ffi::c_void;
            }
            const RTLD_LAZY: i32 = 0x1;
            const RTLD_GLOBAL: i32 = 0x8;
            let path = c"/System/Library/Frameworks/Foundation.framework/Foundation";
            !unsafe { dlopen(path.as_ptr(), RTLD_LAZY | RTLD_GLOBAL) }.is_null()
        })
    }

    const DEFAULT_BUNDLE_ID: &str = "codes.wavex.app";

    pub(super) static APP_BUNDLE_ID: OnceLock<String> = OnceLock::new();

    const TARGET_KEY: &CStr = c"chatId";

    fn app_bundle_id() -> CString {
        let id = APP_BUNDLE_ID
            .get()
            .map(String::as_str)
            .unwrap_or(DEFAULT_BUNDLE_ID);
        CString::new(id).unwrap_or_else(|_| CString::new(DEFAULT_BUNDLE_ID).unwrap())
    }

    unsafe fn ns_string(text: &CStr) -> *mut Object {
        unsafe { msg_send![class!(NSString), stringWithUTF8String: text.as_ptr()] }
    }

    unsafe fn center() -> *mut Object {
        if !load_foundation() {
            return std::ptr::null_mut();
        }
        let Some(center_class) = Class::get("NSUserNotificationCenter") else {
            return std::ptr::null_mut();
        };
        unsafe {
            if APP_BUNDLE_ID.get().is_some() {
                identity::adopt();
            }
            let mut center: *mut Object = msg_send![center_class, defaultUserNotificationCenter];
            if center.is_null() && identity::adopt() {
                center = msg_send![center_class, defaultUserNotificationCenter];
            }
            center
        }
    }

    pub(super) unsafe fn install_delegate() {
        unsafe {
            let center = center();
            if !center.is_null() {
                let _: () = msg_send![center, setDelegate: delegate()];
            }
        }
    }

    pub(super) unsafe fn post_user_notification(
        title: &str,
        body: &str,
        target: Option<&str>,
    ) -> bool {
        let (Ok(title), Ok(body), Ok(target)) = (
            CString::new(title.replace('\0', "")),
            CString::new(body.replace('\0', "")),
            target.map(CString::new).transpose(),
        ) else {
            return false;
        };
        unsafe {
            let center = center();
            if center.is_null() {
                return false;
            }
            let _: () = msg_send![center, setDelegate: delegate()];
            let note: *mut Object = msg_send![class!(NSUserNotification), new];
            let _: () = msg_send![note, setTitle: ns_string(&title)];
            let _: () = msg_send![note, setInformativeText: ns_string(&body)];
            if let Some(target) = target {
                tag_target(note, &target);
            }
            let _: () = msg_send![center, deliverNotification: note];
            let _: () = msg_send![note, release];
        }
        true
    }

    pub(super) unsafe fn tag_target(note: *mut Object, target: &CStr) {
        unsafe {
            let info: *mut Object = msg_send![
                class!(NSDictionary),
                dictionaryWithObject: ns_string(target)
                forKey: ns_string(TARGET_KEY)
            ];
            let _: () = msg_send![note, setUserInfo: info];
        }
    }

    extern "C" fn should_present(
        _this: &Object,
        _sel: Sel,
        _center: *mut Object,
        _notification: *mut Object,
    ) -> BOOL {
        YES
    }

    extern "C" fn did_activate(
        _this: &Object,
        _sel: Sel,
        _center: *mut Object,
        notification: *mut Object,
    ) {
        let target = unsafe {
            let info: *mut Object = msg_send![notification, userInfo];
            if info.is_null() {
                return;
            }
            let value: *mut Object = msg_send![info, objectForKey: ns_string(TARGET_KEY)];
            if value.is_null() {
                return;
            }
            let utf8: *const c_char = msg_send![value, UTF8String];
            if utf8.is_null() {
                return;
            }
            CStr::from_ptr(utf8).to_string_lossy().into_owned()
        };
        super::clicked(target);
    }

    pub(super) fn delegate() -> *mut Object {
        static DELEGATE: OnceLock<usize> = OnceLock::new();
        *DELEGATE.get_or_init(|| unsafe {
            let mut decl = ClassDecl::new("WavexNotifyDelegate", class!(NSObject))
                .expect("WavexNotifyDelegate registered twice");
            decl.add_method(
                sel!(userNotificationCenter:shouldPresentNotification:),
                should_present as extern "C" fn(&Object, Sel, *mut Object, *mut Object) -> BOOL,
            );
            decl.add_method(
                sel!(userNotificationCenter:didActivateNotification:),
                did_activate as extern "C" fn(&Object, Sel, *mut Object, *mut Object),
            );
            let class = decl.register();
            let instance: *mut Object = msg_send![class, new];
            instance as usize
        }) as *mut Object
    }

    mod identity {
        use super::*;

        unsafe extern "C" {
            fn class_getInstanceMethod(cls: *const Class, name: Sel) -> *mut Method;
            fn method_getImplementation(method: *const Method) -> Imp;
            fn method_setImplementation(method: *mut Method, imp: Imp) -> Imp;
        }

        static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

        extern "C" fn bundle_identifier_override(this: &Object, sel: Sel) -> *mut Object {
            unsafe {
                let main: *mut Object = msg_send![class!(NSBundle), mainBundle];
                if std::ptr::eq(this, main) {
                    return ns_string(&app_bundle_id());
                }
                match ORIGINAL.load(Ordering::Relaxed) {
                    0 => std::ptr::null_mut(),
                    imp => {
                        let original: extern "C" fn(&Object, Sel) -> *mut Object =
                            std::mem::transmute(imp);
                        original(this, sel)
                    }
                }
            }
        }

        pub(super) fn adopt() -> bool {
            static ADOPTED: OnceLock<bool> = OnceLock::new();
            *ADOPTED.get_or_init(|| unsafe {
                match Class::get("NSWorkspace") {
                    Some(workspace_class) => {
                        let workspace: *mut Object = msg_send![workspace_class, sharedWorkspace];
                        let url: *mut Object = msg_send![
                            workspace,
                            URLForApplicationWithBundleIdentifier: ns_string(&app_bundle_id())
                        ];
                        if url.is_null() {
                            return false;
                        }
                    }
                    None if APP_BUNDLE_ID.get().is_some() => {}
                    None => return false,
                }
                let method = class_getInstanceMethod(class!(NSBundle), sel!(bundleIdentifier));
                if method.is_null() {
                    return false;
                }
                ORIGINAL.store(method_getImplementation(method) as usize, Ordering::Relaxed);
                let replacement: extern "C" fn(&Object, Sel) -> *mut Object =
                    bundle_identifier_override;
                method_setImplementation(method, std::mem::transmute::<_, Imp>(replacement));
                true
            })
        }
    }
}

#[cfg(any(target_os = "macos", test))]
fn applescript_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\n', '\r'], " ")
}

#[cfg(target_os = "linux")]
fn post_impl(title: &str, body: &str, _target: Option<&str>) {
    let (title, body) = (title.to_string(), body.to_string());
    std::thread::spawn(move || {
        let result = std::process::Command::new("notify-send")
            .args(["--app-name=Wavex", "--", &title, &body])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        match result {
            Ok(status) if status.success() => {}
            Ok(status) => tracing::debug!(?status, "notify-send failed"),
            Err(err) => tracing::debug!(error = %err, "notify-send unavailable"),
        }
    });
}

#[cfg(windows)]
fn post_impl(title: &str, body: &str, target: Option<&str>) {
    let xml = toast_xml(title, body, target);
    // Off the caller: the first toast of a process loads the notification platform.
    std::thread::spawn(move || {
        if let Err(err) = windows_toast::show(windows_toast::APP_ID, &xml) {
            tracing::debug!(error = %err, "couldn't show a toast");
        }
    });
}

/// A toast as Windows reads it: the title, the text under it, and the link a click opens. The
/// click is a protocol launch, so it works from the notification centre too, after this process
/// has gone, with no activator registered; it opens whatever app answers `wavex://` (the
/// installer names Wavex). A toast that belongs to no chat opens `FRONT_LINK`: the app, as it is.
pub fn toast_xml(title: &str, body: &str, target: Option<&str>) -> String {
    let launch = match target {
        Some(target) => link(target),
        None => FRONT_LINK.to_owned(),
    };
    format!(
        "<toast activationType=\"protocol\" launch=\"{}\"><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        xml_escape(&launch),
        xml_escape(title),
        xml_escape(body),
    )
}

/// Text made safe for XML, in an element or an attribute. What XML 1.0 forbids outright (the
/// control characters) is dropped: one of them makes Windows refuse the whole toast.
fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' | '\t' => out.push(c),
            '\r' => {}
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(windows)]
mod windows_toast {
    use std::sync::OnceLock;

    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPEN_CREATE_OPTIONS,
        REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegOpenKeyExW,
        RegSetValueExW,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    /// Who the toasts are from. Windows shows a toast only for an identity it knows, and an app
    /// that isn't packaged is known by this id: on a Start-menu shortcut, or under `REGISTERED`.
    pub(super) const APP_ID: &str = "codes.wavex.app";

    const NAME: &str = "Wavex";

    /// Where an unpackaged app says who it is, per user. The installer writes it, with Wavex's
    /// icon, and puts the same id on the Start-menu shortcut (dist/windows/wavex.iss); a build
    /// that was never installed writes it here, with the name alone.
    const REGISTERED: &str = "Software\\Classes\\AppUserModelId\\codes.wavex.app";

    pub(super) fn show(app_id: &str, xml: &str) -> windows::core::Result<()> {
        if app_id == APP_ID {
            static KNOWN: OnceLock<()> = OnceLock::new();
            KNOWN.get_or_init(|| {
                register_at(REGISTERED, REG_OPTION_NON_VOLATILE);
            });
        }
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))?.Show(&toast)
    }

    /// Makes the id known with its name at `path`, unless something (the installer) already did:
    /// what it wrote, an icon with it, stays as it is, whatever it says. True if this wrote it.
    fn register_at(path: &str, options: REG_OPEN_CREATE_OPTIONS) -> bool {
        let path = HSTRING::from(path);
        let mut key = HKEY::default();
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, &path, None, KEY_READ, &mut key) == ERROR_SUCCESS {
                let _ = RegCloseKey(key);
                return false;
            }
            let made = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &path,
                None,
                PCWSTR::null(),
                options,
                KEY_WRITE,
                None,
                &mut key,
                None,
            );
            if made != ERROR_SUCCESS {
                tracing::debug!(error = made.0, "couldn't register the app for toasts");
                return false;
            }
            let name: Vec<u8> = NAME
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect();
            let _ = RegSetValueExW(key, w!("DisplayName"), None, REG_SZ, Some(&name));
            let _ = RegCloseKey(key);
        }
        true
    }

    /// The registration, on a key of the test's own that is gone when it ends (and at sign-out,
    /// had it died first): never the id Windows knows Wavex by.
    #[cfg(test)]
    mod registration {
        use windows::Win32::Foundation::ERROR_SUCCESS;
        use windows::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_ALL_ACCESS, REG_OPTION_VOLATILE, REG_SZ, REG_VALUE_TYPE,
            RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW, RegOpenKeyExW,
            RegQueryValueExW, RegSetValueExW,
        };
        use windows::core::{HSTRING, PCWSTR};

        use super::register_at;

        struct Scratch(String);

        impl Scratch {
            fn new(test: &str) -> Self {
                Self(format!(
                    "Software\\WavexTests\\notify-{}-{test}",
                    std::process::id()
                ))
            }

            fn id(&self) -> String {
                format!("{}\\AppUserModelId\\codes.wavex.app", self.0)
            }

            fn key(&self, create: bool) -> Option<HKEY> {
                let (path, mut key) = (HSTRING::from(self.id()), HKEY::default());
                let found = unsafe {
                    if create {
                        RegCreateKeyExW(
                            HKEY_CURRENT_USER,
                            &path,
                            None,
                            PCWSTR::null(),
                            REG_OPTION_VOLATILE,
                            KEY_ALL_ACCESS,
                            None,
                            &mut key,
                            None,
                        )
                    } else {
                        RegOpenKeyExW(HKEY_CURRENT_USER, &path, None, KEY_ALL_ACCESS, &mut key)
                    }
                };
                (found == ERROR_SUCCESS).then_some(key)
            }

            fn put(&self, name: &str, text: &str) {
                let key = self.key(true).expect("a test key");
                let data: Vec<u8> = text
                    .encode_utf16()
                    .chain([0])
                    .flat_map(u16::to_le_bytes)
                    .collect();
                let set =
                    unsafe { RegSetValueExW(key, &HSTRING::from(name), None, REG_SZ, Some(&data)) };
                unsafe {
                    let _ = RegCloseKey(key);
                }
                assert_eq!(set, ERROR_SUCCESS);
            }

            fn get(&self, name: &str) -> Option<String> {
                let key = self.key(false)?;
                let mut bytes = vec![0u8; 1024];
                let (mut size, mut kind) = (bytes.len() as u32, REG_VALUE_TYPE::default());
                let read = unsafe {
                    RegQueryValueExW(
                        key,
                        &HSTRING::from(name),
                        None,
                        Some(&mut kind),
                        Some(bytes.as_mut_ptr()),
                        Some(&mut size),
                    )
                };
                unsafe {
                    let _ = RegCloseKey(key);
                }
                (read == ERROR_SUCCESS && kind == REG_SZ).then(|| {
                    let units: Vec<u16> = bytes[..size as usize]
                        .chunks_exact(2)
                        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                        .collect();
                    String::from_utf16_lossy(&units)
                        .trim_end_matches('\0')
                        .to_owned()
                })
            }
        }

        impl Drop for Scratch {
            fn drop(&mut self) {
                unsafe {
                    let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(self.0.as_str()));
                    let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(self.0.as_str()));
                    // The folder the tests share goes with the last of them: only an empty key is deleted.
                    let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from("Software\\WavexTests"));
                }
            }
        }

        #[test]
        fn a_build_that_was_never_installed_makes_itself_known_by_name() {
            let scratch = Scratch::new("fallback");
            assert!(register_at(&scratch.id(), REG_OPTION_VOLATILE));
            assert_eq!(scratch.get("DisplayName").as_deref(), Some("Wavex"));
            assert_eq!(scratch.get("IconUri"), None);
            // Asked again, it is already known.
            assert!(!register_at(&scratch.id(), REG_OPTION_VOLATILE));
        }

        #[test]
        fn what_the_installer_wrote_is_left_as_it_is() {
            let scratch = Scratch::new("installed");
            scratch.put("DisplayName", "Wavex");
            scratch.put("IconUri", "C:\\Program Files\\Wavex\\wavex.png");
            assert!(!register_at(&scratch.id(), REG_OPTION_VOLATILE));
            assert_eq!(scratch.get("DisplayName").as_deref(), Some("Wavex"));
            assert_eq!(
                scratch.get("IconUri").as_deref(),
                Some("C:\\Program Files\\Wavex\\wavex.png")
            );
            // Even a key that says less than this would: it is the installer's to say.
            let bare = Scratch::new("bare");
            let key = bare.key(true).expect("a test key");
            unsafe {
                let _ = RegCloseKey(key);
            }
            assert!(!register_at(&bare.id(), REG_OPTION_VOLATILE));
            assert_eq!(bare.get("DisplayName"), None);
        }
    }

    /// One real toast, by hand: `WAVEX_TOAST_AS` names an identity Windows already knows, so the
    /// run writes nothing to the registry.
    #[cfg(test)]
    #[test]
    #[ignore = "shows a real notification"]
    fn a_toast_shows() {
        let as_id = std::env::var("WAVEX_TOAST_AS").unwrap_or_else(|_| APP_ID.to_owned());
        let xml = super::toast_xml("Wavex", "A test notification from the build.", None);
        show(&as_id, &xml).unwrap();
        // The platform takes the toast over a moment after `Show` returns.
        std::thread::sleep(std::time::Duration::from_secs(2));
        let kept = ToastNotificationManager::History()
            .and_then(|history| history.GetHistoryWithId(&HSTRING::from(as_id.as_str())))
            .and_then(|toasts| toasts.Size());
        println!("toasts of `{as_id}` in the notification centre: {kept:?}");
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn post_impl(_title: &str, _body: &str, _target: Option<&str>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applescript_escaping() {
        assert_eq!(applescript_escape("plain"), "plain");
        assert_eq!(
            applescript_escape(r#"say "hi" \ bye"#),
            r#"say \"hi\" \\ bye"#
        );
        assert_eq!(applescript_escape("two\nlines\r\n"), "two lines  ");
    }

    #[test]
    fn a_toast_carries_its_words_and_the_link_a_click_opens() {
        assert_eq!(
            toast_xml("Scout", "Needs your answer", Some("chat-1")),
            "<toast activationType=\"protocol\" launch=\"wavex://notification/chat-1\"><visual>\
             <binding template=\"ToastGeneric\"><text>Scout</text><text>Needs your answer</text>\
             </binding></visual></toast>"
        );
        // One that belongs to no chat still brings Wavex forward.
        assert!(
            toast_xml("Wavex", "Done", None)
                .starts_with("<toast activationType=\"protocol\" launch=\"wavex://open\"><visual>")
        );
        assert!(
            toast_xml("Wavex", "x", Some(AGENT_UPDATES_TARGET))
                .contains("launch=\"wavex://notification/__wavex_agent_updates__\"")
        );
    }

    #[test]
    fn a_toast_escapes_what_a_chat_can_say() {
        let xml = toast_xml("a <b> & \"c\"", "it's\r\ntwo\u{0}\u{1b}[0m", Some("x\"><y a=\""));
        assert!(xml.contains("<text>a &lt;b&gt; &amp; &quot;c&quot;</text>"));
        assert!(xml.contains("<text>it&apos;s\ntwo[0m</text>"));
        assert!(xml.contains("launch=\"wavex://notification/x&quot;&gt;&lt;y a=&quot;\""));
        assert_eq!(xml.matches("<text>").count(), 2);
    }

    #[test]
    fn links_round_trip_their_target() {
        assert_eq!(link("chat-1"), "wavex://notification/chat-1");
        assert_eq!(link_target(&link("chat-1")), Some("chat-1"));
        assert_eq!(link_target(LINK_PREFIX), None);
        assert_eq!(link_target("wavex://chat/x"), None);
        // The link that goes nowhere names no chat, and isn't taken for a chat's copied link.
        assert_eq!(link_target(FRONT_LINK), None);
        assert!(links::parse_conversation_link(FRONT_LINK).is_err());
    }

    #[test]
    fn reads_the_bundle_id_from_an_app_plist() {
        let dir = std::env::temp_dir().join(format!("wavex-notify-{}", std::process::id()));
        let contents = dir.join("Wavex Dev.app").join("Contents");
        std::fs::create_dir_all(&contents).unwrap();
        std::fs::write(
            contents.join("Info.plist"),
            "<dict>\n<key>CFBundleName</key>\n<string>Wavex Dev</string>\n\
             <key>CFBundleIdentifier</key>\n    <string>codes.wavex.app.dev</string>\n</dict>",
        )
        .unwrap();
        assert_eq!(
            bundle_id_of(&dir.join("Wavex Dev.app")).as_deref(),
            Some("codes.wavex.app.dev")
        );
        assert_eq!(bundle_id_of(&dir.join("Missing.app")), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn clicked_banner_reports_its_target() {
        use objc::runtime::Object;
        use objc::{class, msg_send, sel, sel_impl};
        use std::sync::{Arc, Mutex};

        let clicked = Arc::new(Mutex::new(Vec::new()));
        let sink = clicked.clone();
        *CLICK.lock().unwrap() = Some(Box::new(move |target| sink.lock().unwrap().push(target)));
        assert!(macos::load_foundation());
        unsafe {
            let delegate = macos::delegate();
            let note: *mut Object = msg_send![class!(NSUserNotification), new];
            macos::tag_target(note, c"chat-42");
            let center: *mut Object = std::ptr::null_mut();
            let _: () =
                msg_send![delegate, userNotificationCenter: center didActivateNotification: note];
            let bare: *mut Object = msg_send![class!(NSUserNotification), new];
            let _: () =
                msg_send![delegate, userNotificationCenter: center didActivateNotification: bare];
            let _: () = msg_send![note, release];
            let _: () = msg_send![bare, release];
        }
        assert_eq!(*clicked.lock().unwrap(), vec!["chat-42".to_string()]);
    }
}
