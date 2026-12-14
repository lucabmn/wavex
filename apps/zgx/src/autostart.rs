//! Whether Wavex starts when the person signs in to the computer, and the
//! start that makes: `wavex --background`, which opens no window of the
//! app's (main.rs). Routines run in the engine and fire only while it runs,
//! so a computer that was restarted needs Wavex started for them.
//!
//! Windows keeps the answer itself, per user: a value under
//! `HKCU\…\CurrentVersion\Run`, which the installer writes (its "Start Wavex
//! when I sign in" task) and Settings → General reads and writes. There is
//! no second note of it anywhere: the switch says what the entry says. A
//! start the person turned off in Task Manager's Startup apps stays in `Run`
//! and is marked beside it (`StartupApproved`), which is read as off too.
//!
//! Only the installed app gets a switch. macOS owns a bundled login item,
//! Linux uses a per-user XDG entry pointing at the current installation.

use std::path::Path;

#[cfg(any(test, all(feature = "beta", target_os = "linux")))]
mod xdg;
#[cfg(any(test, all(feature = "beta", target_os = "macos")))]
mod macos;

use zgx_script::{ScriptHost, Value};

/// The launch argument of a start at sign-in.
pub const FLAG: &str = "--background";

#[cfg(all(feature = "beta", not(test), target_os = "linux"))]
use xdg::{available, is_on, turn};
#[cfg(all(feature = "beta", not(test), target_os = "linux"))]
pub(crate) use xdg::start_engine;
#[cfg(all(feature = "beta", not(test), target_os = "macos"))]
use macos::{available, is_on, turn};

#[cfg(all(windows, feature = "beta", not(test)))]
fn installed_command() -> Option<String> {
    if !packaged(crate::dev::ON, crate::about::APP_VERSION) {
        return None;
    }
    // During an update the running executable can be in a temporary
    // directory. The updater knows the persistent installation's path.
    let wavex_update::InstallKind::WindowsPortable { directory } = wavex_update::detect_install() else {
        return None;
    };
    let exe = directory.join("wavex.exe");
    (exe.is_absolute() && exe.is_file() && exe.to_str().is_some()).then(|| command(&exe))
}

#[cfg(all(windows, feature = "beta", not(test)))]
fn available() -> bool {
    installed_command().is_some()
}

#[cfg(not(all(feature = "beta", not(test), any(windows, target_os = "linux", target_os = "macos"))))]
fn available() -> bool {
    false
}

#[cfg(any(test, all(feature = "beta", any(windows, target_os = "linux", target_os = "macos"))))]
fn packaged(debug: bool, version: &str) -> bool {
    !debug && !version.contains("-dev.")
}

/// A development binary must not become a login launcher, even when passed
/// an installed build's command line directly.
pub fn can_start() -> bool {
    available()
}

/// Whether a launch with `args` (the command line after the program) is the
/// start at sign-in: that argument alone. With anything beside it the launch
/// is the command line's to refuse.
pub fn asked(args: &[String]) -> bool {
    matches!(args, [only] if only == FLAG)
}

/// What the entry runs: this program, quoted, in the background.
#[cfg_attr(not(all(windows, feature = "beta")), allow(dead_code))]
pub fn command(exe: &Path) -> String {
    format!("\"{}\" {FLAG}", exe.display())
}

/// Where the answer is kept.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Debug)]
pub struct Entry {
    /// The key whose values Windows runs at sign-in.
    run: String,
    /// The key where Windows marks a start the person turned off.
    approved: String,
    name: String,
    /// A key that is gone at sign-out: a test's.
    volatile: bool,
}

impl Entry {
    /// The person's own, in their sign-in.
    #[cfg_attr(not(all(windows, feature = "beta")), allow(dead_code))]
    fn real() -> Self {
        Self {
            run: r"Software\Microsoft\Windows\CurrentVersion\Run".into(),
            approved: r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run".into(),
            name: "Wavex".into(),
            volatile: false,
        }
    }
}

/// Whether Windows says in `mark` (a `StartupApproved` value) that the person
/// turned the start off: its first byte is odd then.
#[cfg_attr(not(windows), allow(dead_code))]
fn turned_off(mark: &[u8]) -> bool {
    mark.first().is_some_and(|state| state & 1 == 1)
}

#[cfg(windows)]
#[cfg_attr(not(feature = "beta"), allow(dead_code))]
mod registry {
    use std::io;

    use windows_sys::Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_OPTION_VOLATILE, REG_SZ,
            RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
        },
    };

    use super::Entry;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn failed(code: u32) -> io::Error {
        io::Error::from_raw_os_error(code as i32)
    }

    /// A key of the person's, closed when this goes.
    struct Key(HKEY);

    impl Drop for Key {
        fn drop(&mut self) {
            unsafe { RegCloseKey(self.0) };
        }
    }

    /// `path` as it is, or None where there is no such key.
    fn open(path: &str, access: u32) -> io::Result<Option<Key>> {
        let mut key: HKEY = std::ptr::null_mut();
        match unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(path).as_ptr(), 0, access, &mut key) } {
            ERROR_SUCCESS => Ok(Some(Key(key))),
            ERROR_FILE_NOT_FOUND => Ok(None),
            code => Err(failed(code)),
        }
    }

    /// The value's kind and bytes, or None where there is none.
    fn value(path: &str, name: &str) -> io::Result<Option<(u32, Vec<u8>)>> {
        let Some(key) = open(path, KEY_QUERY_VALUE)? else { return Ok(None) };
        let name = wide(name);
        let (mut kind, mut size) = (0u32, 0u32);
        match unsafe { RegQueryValueExW(key.0, name.as_ptr(), std::ptr::null(), &mut kind, std::ptr::null_mut(), &mut size) } {
            ERROR_SUCCESS => {}
            ERROR_FILE_NOT_FOUND => return Ok(None),
            code => return Err(failed(code)),
        }
        let mut bytes = vec![0u8; size as usize];
        match unsafe { RegQueryValueExW(key.0, name.as_ptr(), std::ptr::null(), &mut kind, bytes.as_mut_ptr(), &mut size) } {
            ERROR_SUCCESS => {
                bytes.truncate(size as usize);
                Ok(Some((kind, bytes)))
            }
            ERROR_FILE_NOT_FOUND => Ok(None),
            code => Err(failed(code)),
        }
    }

    fn text(bytes: &[u8]) -> Option<String> {
        if bytes.len() % 2 != 0 {
            return None;
        }
        let mut units: Vec<u16> = bytes.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        if units.last() == Some(&0) {
            units.pop();
        }
        String::from_utf16(&units).ok()
    }

    fn remove(path: &str, name: &str) -> io::Result<()> {
        let Some(key) = open(path, KEY_SET_VALUE)? else { return Ok(()) };
        match unsafe { RegDeleteValueW(key.0, wide(name).as_ptr()) } {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            code => Err(failed(code)),
        }
    }

    // Keep Settings independent of the OS calls so the command and both
    // directions of a switch can be exercised with in-memory values.
    pub(super) trait SignIn {
        fn run_value(&self) -> io::Result<Option<(u32, Vec<u8>)>>;
        fn disabled(&self) -> io::Result<bool>;
        fn set(&self, command: Option<&str>) -> io::Result<()>;

        fn active(&self, expected: &str) -> io::Result<bool> {
            Ok(self.owned(expected)? == Some(true) && !self.disabled()?)
        }

        fn change(&self, expected: &str, on: bool) -> io::Result<()> {
            match self.owned(expected)? {
                Some(false) => Err(io::Error::new(io::ErrorKind::AlreadyExists, "unrecognized sign-in entry")),
                None if !on => Ok(()),
                _ => self.set(on.then_some(expected)),
            }
        }

        // None means absent. Malformed or unrecognized values still occupy
        // the name. Only this installation's command belongs to Settings.
        fn owned(&self, expected: &str) -> io::Result<Option<bool>> {
            let Some((kind, bytes)) = self.run_value()? else { return Ok(None) };
            let ours = kind == REG_SZ && text(&bytes).is_some_and(|value| {
                value.ends_with(super::FLAG) && value.eq_ignore_ascii_case(expected)
            });
            Ok(Some(ours))
        }

        #[cfg(test)]
        fn command(&self) -> io::Result<Option<String>> {
            Ok(self.run_value()?
                .filter(|(kind, _)| *kind == REG_SZ || *kind == windows_sys::Win32::System::Registry::REG_EXPAND_SZ)
                .and_then(|(_, bytes)| text(&bytes))
                .filter(|command| !command.trim().is_empty()))
        }
    }

    impl SignIn for Entry {
        fn run_value(&self) -> io::Result<Option<(u32, Vec<u8>)>> {
            self::value(&self.run, &self.name)
        }

        fn disabled(&self) -> io::Result<bool> {
            Ok(self::value(&self.approved, &self.name)?.is_some_and(|(_, mark)| super::turned_off(&mark)))
        }

        /// Writes the entry to run `command`, or takes it away. Turned on, it
        /// is on in Windows' own list too: a mark that says off there goes.
        fn set(&self, command: Option<&str>) -> io::Result<()> {
            let Some(command) = command else {
                remove(&self.run, &self.name)?;
                // What Windows noted of an entry that is gone says nothing of the next one.
                return remove(&self.approved, &self.name);
            };
            let mut key: HKEY = std::ptr::null_mut();
            let made = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    wide(&self.run).as_ptr(),
                    0,
                    std::ptr::null(),
                    if self.volatile { REG_OPTION_VOLATILE } else { REG_OPTION_NON_VOLATILE },
                    KEY_SET_VALUE,
                    std::ptr::null(),
                    &mut key,
                    std::ptr::null_mut(),
                )
            };
            if made != ERROR_SUCCESS {
                return Err(failed(made));
            }
            let key = Key(key);
            let data: Vec<u8> = wide(command).into_iter().flat_map(u16::to_le_bytes).collect();
            let set = unsafe { RegSetValueExW(key.0, wide(&self.name).as_ptr(), 0, REG_SZ, data.as_ptr(), data.len() as u32) };
            if set != ERROR_SUCCESS {
                return Err(failed(set));
            }
            if self.disabled()? {
                remove(&self.approved, &self.name)?;
            }
            Ok(())
        }
    }
}

#[cfg(all(windows, any(test, feature = "beta")))]
use registry::SignIn;

#[cfg(all(windows, feature = "beta", not(test)))]
fn is_on() -> bool {
    let Some(expected) = installed_command() else { return false };
    Entry::real().active(&expected).unwrap_or_else(|error| {
        eprintln!("wavex-zgx: autostart: the sign-in entry couldn't be read: {error}");
        false
    })
}

#[cfg(not(all(feature = "beta", not(test), any(windows, target_os = "linux", target_os = "macos"))))]
fn is_on() -> bool {
    false
}

/// Turns the start at sign-in on or off, and says how it stands afterwards.
#[cfg(all(windows, feature = "beta", not(test)))]
fn turn(on: bool) -> Result<bool, String> {
    let expected = installed_command().ok_or("unavailable")?;
    Entry::real().change(&expected, on).map_err(|error| {
        eprintln!("wavex-zgx: autostart: the sign-in entry couldn't be changed: {error}");
        "refused".to_owned()
    })?;
    Ok(is_on())
}

#[cfg(not(all(feature = "beta", not(test), any(windows, target_os = "linux", target_os = "macos"))))]
fn turn(_on: bool) -> Result<bool, String> {
    Err("unavailable".into())
}

/// Lets a window's scripts read whether Wavex starts at sign-in and change
/// it: `autostart` as the window opened, and the entry itself on each ask.
pub fn install(host: &ScriptHost) {
    host.shared("autostart", Value::record([("available", Value::from(available())), ("on", Value::from(is_on()))]));
    host.async_action("autostart.read", |_| {
        let on = is_on();
        async move { Ok(Value::from(on)) }
    });
    host.async_action("autostart.set", |on| {
        let now = turn(on.truthy()).map(Value::from);
        async move { now }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_at_sign_in_is_that_argument_alone() {
        let args = |list: &[&str]| list.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert!(asked(&args(&["--background"])));
        assert!(!asked(&args(&[])));
        assert!(!asked(&args(&["main"])));
        // With anything beside it, the command line decides: a link still opens its window.
        assert!(!asked(&args(&["--background", "wavex://open/chat/a?workspace=b"])));
        assert!(!asked(&args(&["--background", "--safe-mode"])));
        assert!(!asked(&args(&["--Background"])));
    }

    #[test]
    fn the_entry_runs_this_program_quoted_in_the_background() {
        let exe = Path::new(r"C:\Program Files\Wavex\wavex.exe");
        assert_eq!(command(exe), r#""C:\Program Files\Wavex\wavex.exe" --background"#);
    }

    #[test]
    fn windows_marks_a_start_the_person_turned_off_with_an_odd_byte() {
        assert!(!turned_off(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(!turned_off(&[6, 0, 0, 0]));
        assert!(turned_off(&[3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]));
        assert!(turned_off(&[7]));
        assert!(!turned_off(&[]));
    }

    #[test]
    fn debug_and_staging_packages_are_not_login_items() {
        assert!(packaged(false, "1.2.3"));
        assert!(packaged(false, "1.2.3-beta.1"));
        assert!(!packaged(true, "1.2.3"));
        assert!(!packaged(false, "1.2.3-dev.1"));
    }

    #[test]
    fn only_the_installed_app_writes_the_persons_sign_in() {
        // A test build is never the installed app: it has no switch and changes nothing.
        assert!(!available());
        assert!(!is_on());
        assert_eq!(turn(true), Err("unavailable".to_owned()));
    }

    /// Settings on the shell's fixture, whose stand-in for the host answers as the entry would (ui/settings_stub.luau):
    /// on a build that can start at sign-in, with the entry as `on` says, or on one that can't.
    fn settings_made(on: Option<bool>) -> zgx_script::testing::TestApp {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/hit_fixture.luau");
        let app = zgx_script::testing::TestApp::new(move |runtime: &zgx::reactive::Runtime| {
            let host = ScriptHost::new(runtime, path);
            if let Some(on) = on {
                host.shared("autostart", Value::record([("available", Value::from(true)), ("on", Value::from(on))]));
            }
            host
        });
        app.ui.scene.borrow_mut().resize(1240., 820.);
        app.frames(40);
        assert!(app.host.run_command("shell.settings"), "no shell.settings command");
        app.frames(40);
        app
    }

    /// What Settings asked of the host, as the fixture kept it.
    fn asked_of_the_host(app: &zgx_script::testing::TestApp) -> Vec<String> {
        app.host
            .states()
            .into_iter()
            .find(|(name, _)| name.ends_with("settings_stub_calls"))
            .map(|(_, calls)| calls.list().iter().map(crate::auth::text).collect())
            .unwrap_or_default()
    }

    const SWITCH: &str = "role:switch \"Start Wavex when you sign in\"";
    const ON: &str = "Wavex starts in the background when you sign in to this computer, so your routines run without you opening it.";
    const OFF: &str = "Routines run only while Wavex is running. After a restart they wait until you open it.";

    #[test]
    fn settings_says_how_the_entry_stands_and_changes_it() {
        let mut app = settings_made(Some(false));
        assert!(app.find(SWITCH).is_some(), "{}", app.tree());
        assert!(app.texts().iter().any(|t| t == OFF), "{:?}", app.texts());
        // The page asks the system how it stands when it is opened, and changes nothing by being opened.
        let asked = asked_of_the_host(&app);
        assert_eq!(asked.iter().filter(|call| *call == "autostart.read").count(), 1, "{asked:?}");
        assert!(!asked.iter().any(|call| call == "autostart.set"), "{asked:?}");

        app.click(SWITCH);
        app.frames(10);
        assert_eq!(asked_of_the_host(&app).iter().filter(|call| *call == "autostart.set").count(), 1);
        assert!(app.texts().iter().any(|t| t == ON), "{:?}", app.texts());
        app.click(SWITCH);
        app.frames(10);
        assert_eq!(asked_of_the_host(&app).iter().filter(|call| *call == "autostart.set").count(), 2);
        assert!(app.texts().iter().any(|t| t == OFF), "{:?}", app.texts());
        assert_eq!(app.error(), None);

        // What the installer turned on shows as on.
        let mut app = settings_made(Some(true));
        assert!(app.texts().iter().any(|t| t == ON), "{:?}", app.texts());
    }

    #[test]
    fn a_build_that_cant_start_at_sign_in_has_no_switch_for_it() {
        // For example, an unpackaged development build.
        let mut app = settings_made(None);
        assert!(app.find(SWITCH).is_none(), "{}", app.tree());
        assert!(!asked_of_the_host(&app).iter().any(|call| call.starts_with("autostart.")), "{:?}", asked_of_the_host(&app));
        assert!(app.find("role:switch \"Keep Wavex running after you quit\"").is_some(), "Settings didn't open: {}", app.tree());
    }

    #[cfg(windows)]
    mod ownership {
        use super::*;
        use std::{cell::RefCell, io};
        use windows_sys::Win32::System::Registry::{REG_DWORD, REG_SZ};

        const OURS: &str = r#""C:\Wavex\wavex.exe" --background"#;

        #[derive(Default)]
        struct Fake {
            run: Option<(u32, Vec<u8>)>,
            disabled: bool,
            writes: RefCell<Vec<Option<String>>>,
        }

        fn string(value: &str) -> (u32, Vec<u8>) {
            (REG_SZ, value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect())
        }

        impl SignIn for Fake {
            fn run_value(&self) -> io::Result<Option<(u32, Vec<u8>)>> { Ok(self.run.clone()) }
            fn disabled(&self) -> io::Result<bool> { Ok(self.disabled) }
            fn set(&self, command: Option<&str>) -> io::Result<()> {
                self.writes.borrow_mut().push(command.map(str::to_owned));
                Ok(())
            }
        }

        #[test]
        fn another_command_named_wavex_is_not_this_app() {
            for other in ["other.exe", r#""D:\Wavex\wavex.exe" --background"#, &format!("{OURS} --extra")] {
                let entry = Fake { run: Some(string(other)), ..Fake::default() };
                assert!(!entry.active(OURS).unwrap(), "{other}");
            }
        }

        #[test]
        fn neither_switch_direction_may_replace_a_foreign_value() {
            for value in [string("other.exe"), string(""), (REG_DWORD, vec![1, 0, 0, 0]), string(&format!("{OURS}\0other"))] {
                let entry = Fake { run: Some(value), disabled: true, ..Fake::default() };
                for on in [true, false] {
                    assert!(entry.change(OURS, on).is_err());
                    assert!(entry.writes.borrow().is_empty());
                }
            }
        }

        #[test]
        fn no_command_means_no_approval_to_remove_when_turning_off() {
            let entry = Fake { disabled: true, ..Fake::default() };
            entry.change(OURS, false).unwrap();
            assert!(entry.writes.borrow().is_empty());
        }

        #[test]
        fn explicit_changes_work_for_our_own_entry() {
            let empty = Fake::default();
            empty.change(OURS, true).unwrap();
            assert_eq!(*empty.writes.borrow(), [Some(OURS.to_owned())]);
            let mut entry = Fake { run: Some(string(OURS)), ..Fake::default() };
            assert!(entry.active(OURS).unwrap());
            entry.disabled = true;
            assert!(!entry.active(OURS).unwrap());
            assert!(entry.writes.borrow().is_empty());
            entry.change(OURS, true).unwrap();
            entry.change(OURS, false).unwrap();
            assert_eq!(*entry.writes.borrow(), [Some(OURS.to_owned()), None]);
        }
    }

    /// The registry, on keys of the test's own that are gone when it ends
    /// (and at sign-out, had it died first): never the person's sign-in.
    #[cfg(windows)]
    mod on_windows {
        use windows_sys::Win32::{
            Foundation::ERROR_SUCCESS,
            System::Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_ALL_ACCESS, REG_BINARY, REG_DWORD, REG_OPTION_VOLATILE, RegCloseKey, RegCreateKeyExW,
                RegDeleteTreeW, RegSetValueExW,
            },
        };

        use super::super::*;

        fn wide(text: &str) -> Vec<u16> {
            text.encode_utf16().chain(std::iter::once(0)).collect()
        }

        /// A key for one test, with what it leaves removed when this goes.
        struct Scratch {
            root: String,
        }

        impl Scratch {
            fn new(test: &str) -> Self {
                let root = format!(r"Software\WavexTests\autostart-{}-{test}", std::process::id());
                let scratch = Self { root };
                unsafe { RegCloseKey(scratch.make(&scratch.root)) };
                scratch
            }

            fn make(&self, path: &str) -> HKEY {
                let mut key: HKEY = std::ptr::null_mut();
                let made = unsafe {
                    RegCreateKeyExW(
                        HKEY_CURRENT_USER,
                        wide(path).as_ptr(),
                        0,
                        std::ptr::null(),
                        REG_OPTION_VOLATILE,
                        KEY_ALL_ACCESS,
                        std::ptr::null(),
                        &mut key,
                        std::ptr::null_mut(),
                    )
                };
                assert_eq!(made, ERROR_SUCCESS, "no test key at {path}");
                key
            }

            fn entry(&self) -> Entry {
                Entry { run: format!(r"{}\Run", self.root), approved: format!(r"{}\StartupApproved\Run", self.root), name: "Wavex".into(), volatile: true }
            }

            /// Writes a value of `kind` beside the entry's, as Windows or another program would.
            fn put(&self, path: &str, name: &str, kind: u32, data: &[u8]) {
                let key = self.make(path);
                let set = unsafe { RegSetValueExW(key, wide(name).as_ptr(), 0, kind, data.as_ptr(), data.len() as u32) };
                unsafe { RegCloseKey(key) };
                assert_eq!(set, ERROR_SUCCESS);
            }
        }

        impl Drop for Scratch {
            fn drop(&mut self) {
                unsafe {
                    RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.root).as_ptr());
                    // The folder the tests share goes with the last of them: it is deleted only while empty.
                    windows_sys::Win32::System::Registry::RegDeleteKeyW(HKEY_CURRENT_USER, wide(r"Software\WavexTests").as_ptr());
                }
            }
        }

        const COMMAND: &str = r#""C:\Program Files\Wavex\wavex.exe" --background"#;

        #[test]
        fn the_entry_is_read_written_and_taken_away() {
            let scratch = Scratch::new("written");
            let entry = scratch.entry();
            // Nothing there, not even the key: off, and turning it off again is no failure.
            assert_eq!(entry.command().unwrap(), None);
            assert!(!entry.active(COMMAND).unwrap());
            entry.set(None).unwrap();

            entry.set(Some(COMMAND)).unwrap();
            assert_eq!(entry.command().unwrap().as_deref(), Some(COMMAND));
            assert!(entry.active(COMMAND).unwrap());
            // Written again (the app moved), it is the one entry with the new command.
            let moved = r#""D:\Wavex\wavex.exe" --background"#;
            entry.set(Some(moved)).unwrap();
            assert_eq!(entry.command().unwrap().as_deref(), Some(moved));

            entry.set(None).unwrap();
            assert_eq!(entry.command().unwrap(), None);
            assert!(!entry.active(COMMAND).unwrap());
        }

        #[test]
        fn another_programs_entry_beside_it_is_left_alone() {
            let scratch = Scratch::new("beside");
            let entry = scratch.entry();
            let other: Vec<u8> = wide("other.exe").into_iter().flat_map(u16::to_le_bytes).collect();
            scratch.put(&entry.run, "Other", windows_sys::Win32::System::Registry::REG_SZ, &other);
            entry.set(Some(COMMAND)).unwrap();
            entry.set(None).unwrap();
            let beside = Entry { name: "Other".into(), ..entry.clone() };
            assert_eq!(beside.command().unwrap().as_deref(), Some("other.exe"));
        }

        #[test]
        fn a_start_turned_off_in_windows_own_list_is_off_and_turning_it_on_here_is_on_there() {
            let scratch = Scratch::new("approved");
            let entry = scratch.entry();
            entry.set(Some(COMMAND)).unwrap();
            // Windows' mark for an entry that runs.
            scratch.put(&entry.approved, &entry.name, REG_BINARY, &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            assert!(entry.active(COMMAND).unwrap());
            // The person turned it off in Task Manager: the entry stays and doesn't run.
            scratch.put(&entry.approved, &entry.name, REG_BINARY, &[3, 0, 0, 0, 9, 9, 9, 9, 9, 9, 9, 1]);
            assert_eq!(entry.command().unwrap().as_deref(), Some(COMMAND));
            assert!(!entry.active(COMMAND).unwrap());
            // Turned on in Wavex, it runs again.
            entry.set(Some(COMMAND)).unwrap();
            assert!(entry.active(COMMAND).unwrap());
            // And taken away, nothing of it is left to say anything of the next one.
            scratch.put(&entry.approved, &entry.name, REG_BINARY, &[3, 0, 0, 0]);
            entry.set(None).unwrap();
            entry.set(Some(COMMAND)).unwrap();
            assert!(entry.active(COMMAND).unwrap());
        }

        #[test]
        fn a_value_that_is_no_command_is_no_entry() {
            let scratch = Scratch::new("kinds");
            let entry = scratch.entry();
            scratch.put(&entry.run, &entry.name, REG_DWORD, &1u32.to_le_bytes());
            assert_eq!(entry.command().unwrap(), None);
            assert!(!entry.active(COMMAND).unwrap());
            let empty: Vec<u8> = wide("  ").into_iter().flat_map(u16::to_le_bytes).collect();
            scratch.put(&entry.run, &entry.name, windows_sys::Win32::System::Registry::REG_SZ, &empty);
            assert!(!entry.active(COMMAND).unwrap());
        }
    }
}
