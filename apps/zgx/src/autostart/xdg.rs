use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

struct Entry {
    file: PathBuf,
    exe: PathBuf,
}

// Desktop Entry unescapes strings *before* parsing the quoted argument.
// A literal % is a doubled field code, even inside quotes.
fn exec(path: &Path) -> io::Result<String> {
    let bad_path = || io::Error::new(io::ErrorKind::InvalidInput, "invalid desktop entry path");
    let mut quoted = String::from("\"");
    for ch in path.to_str().ok_or_else(bad_path)?.chars() {
        match ch {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '$' | '`' => {
                quoted.push_str(r"\\");
                quoted.push(ch);
            }
            '%' => quoted.push_str("%%"),
            c if c.is_control() => return Err(bad_path()),
            _ => quoted.push(ch),
        }
    }
    Ok(format!("{quoted}\" {}", super::FLAG))
}

impl Entry {
    fn installed(home: &Path, config: Option<&Path>, running: &Path) -> Option<Self> {
        // current_exe resolves the installer's symlink. Keep the symlink in Exec,
        // so a channel change or self-update never requires rewriting the entry.
        let exe = home.join(".wavex/app/current/wavex");
        if !home.is_absolute() || fs::canonicalize(&exe).ok()? != fs::canonicalize(running).ok()? {
            return None;
        }
        exec(&exe).ok()?;
        let root = config.filter(|dir| dir.is_absolute()).map(Path::to_owned).unwrap_or_else(|| home.join(".config"));
        Some(Self { file: root.join("autostart/codes.wavex.app.desktop"), exe })
    }

    fn state(&self) -> io::Result<Option<bool>> {
        #[cfg(not(test))]
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        #[cfg(test)]
        let desktop = String::from("Test");
        self.state_in(&desktop)
    }

    // None means absent. Never replace a symlink, another program or an action
    // that happens to have our Exec line outside the Desktop Entry section.
    fn state_in(&self, desktop: &str) -> io::Result<Option<bool>> {
        let foreign = || io::Error::new(io::ErrorKind::AlreadyExists, "unrecognized autostart entry");
        match fs::symlink_metadata(&self.file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
            Ok(meta) if !meta.is_file() => return Err(foreign()),
            Ok(_) => {}
        }
        let text = fs::read_to_string(&self.file)?;
        let expected = exec(&self.exe)?;
        let (mut section, mut ours, mut app, mut disabled) = (false, false, false, false);
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line == "[Desktop Entry]";
            } else if section && let Some((key, value)) = line.split_once('=') {
                let value = value.trim();
                match key.trim() {
                    "Type" => app = value == "Application",
                    "Exec" if value == expected => ours = true,
                    "Exec" => return Err(foreign()),
                    "Hidden" => disabled |= value.eq_ignore_ascii_case("true"),
                    "X-GNOME-Autostart-enabled" => disabled |= value.eq_ignore_ascii_case("false"),
                    "OnlyShowIn" | "NotShowIn" => {
                        let matches = desktop.split(':').filter(|d| !d.is_empty()).any(|d| value.split(';').any(|v| d == v));
                        disabled |= matches == (key.trim() == "NotShowIn");
                    }
                    _ => {}
                }
            }
        }
        if !ours || !app {
            return Err(foreign());
        }
        Ok(Some(!disabled))
    }

    fn on(&self) -> io::Result<bool> {
        match self.state() {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            state => state.map(|value| value == Some(true)),
        }
    }

    fn set(&self, on: bool) -> io::Result<()> {
        let state = self.state()?;
        if !on {
            return if state.is_some() { fs::remove_file(&self.file) } else { Ok(()) };
        }
        if state == Some(true) {
            return Ok(());
        }
        let contents = format!("[Desktop Entry]\nType=Application\nName=Wavex\nExec={}\n", exec(&self.exe)?);
        let dir = self.file.parent().unwrap();
        fs::create_dir_all(dir)?;
        let temp = dir.join(format!(".codes.wavex.app.{}.tmp", std::process::id()));
        let mut file = fs::File::create_new(&temp)?;
        let result = file.write_all(contents.as_bytes());
        drop(file);
        let result = result.and_then(|_| fs::rename(&temp, &self.file));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

#[cfg(not(test))]
fn entry() -> Option<Entry> {
    if !super::packaged(crate::dev::ON, crate::about::APP_VERSION) {
        return None;
    }
    let home = std::env::var_os("HOME")?;
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    Entry::installed(Path::new(&home), config.as_deref(), &std::env::current_exe().ok()?)
}

#[cfg(not(test))]
pub(super) fn available() -> bool {
    entry().is_some()
}

#[cfg(not(test))]
pub(super) fn is_on() -> bool {
    entry().is_some_and(|entry| entry.on().unwrap_or(false))
}

#[cfg(not(test))]
pub(super) fn turn(on: bool) -> Result<bool, String> {
    let entry = entry().ok_or("unavailable")?;
    entry.set(on).and_then(|_| entry.on()).map_err(|error| {
        eprintln!("wavex-zgx: autostart: {error}");
        "refused".to_owned()
    })
}

// A desktop session may run XDG entries in a systemd user unit which ends
// with its main process. Keep that PID by replacing the windowless launcher
// with the same managed engine the UI would start (wavex_launch::launch).
fn managed_engine(bin: &Path, app: &Path, data: &Path, port: u16, endpoint: &crate::auth::Endpoint) -> Command {
    let mut command = Command::new(bin);
    command
        .env(wavex_launch::MANAGED_ENV, "1")
        .env(wavex_launch::APP_ENV, app)
        .env("WAVEX_DATA_DIR", data)
        .env("WAVEX_IPC_PORT", port.to_string())
        .env("WAVEX_EDGE_URL", &endpoint.edge)
        .env("WAVEX_WORKOS_CLIENT_ID", &endpoint.client)
        .env_remove("WAVEX_EDGE_TOKEN");
    command
}

#[cfg(not(test))]
pub(crate) fn start_engine() -> io::Result<()> {
    use std::os::unix::process::CommandExt;

    let endpoint = crate::auth::endpoint();
    let config = crate::engine::manager::Config::from_env(&endpoint.edge, &endpoint.client, endpoint.port)
        .map_err(io::Error::other)?;
    if wavex_launch::data_dir_held(&config.data_dir) {
        return Ok(());
    }
    let bin = config.startable().ok_or_else(|| io::Error::other("missing Wavex engine"))?;
    let app = std::env::current_exe()?;
    Err(managed_engine(bin, &app, &config.data_dir, config.port, &endpoint).exec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_process_becomes_the_managed_engine_with_no_dock_or_window() {
        let endpoint = crate::auth::Endpoint { name: "test", edge: "mock".into(), client: "test".into(), port: 0 };
        let bin = Path::new("test root/wavex-engine");
        let app = Path::new("test root/wavex");
        let command = managed_engine(bin, app, Path::new("test data"), 1234, &endpoint);
        assert_eq!(command.get_program(), bin);
        assert_eq!(command.get_args().count(), 0);
        let vars: std::collections::HashMap<_, _> = command.get_envs().map(|(k, v)| (k.to_str().unwrap(), v.and_then(|s| s.to_str()))).collect();
        assert_eq!(vars["WAVEX_MANAGED_ENGINE"], Some("1"));
        assert_eq!(vars["WAVEX_APP"], app.to_str());
        assert_eq!(vars["WAVEX_DATA_DIR"], Some("test data"));
        assert_eq!(vars["WAVEX_IPC_PORT"], Some("1234"));
        assert_eq!(vars["WAVEX_EDGE_TOKEN"], None);
    }

    #[test]
    fn only_the_current_install_can_write_and_the_entry_follows_updates() {
        let home = tempfile::tempdir().unwrap();
        let exe = home.path().join(".wavex/app/current/wavex");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, "").unwrap();
        assert!(Entry::installed(home.path(), None, &home.path().join("target/wavex-zgx")).is_none());
        let entry = Entry::installed(home.path(), Some(Path::new("relative")), &exe).unwrap();
        assert_eq!(entry.file, home.path().join(".config/autostart/codes.wavex.app.desktop"));
        assert_eq!(entry.exe, exe);
        let config = home.path().join("custom config");
        let entry = Entry::installed(home.path(), Some(&config), &exe).unwrap();
        assert!(entry.file.starts_with(config));
        assert!(!entry.on().unwrap());
        assert!(!entry.file.exists());
        entry.set(true).unwrap();
        assert!(entry.on().unwrap());
        let data = fs::read_to_string(&entry.file).unwrap();
        assert!(data.contains("Type=Application\n") && data.contains(" --background\n"));
        assert!(data.contains("current"));
        entry.set(false).unwrap();
        entry.set(false).unwrap();
        assert!(!entry.file.exists());
    }

    #[test]
    fn exec_escapes_desktop_strings_arguments_and_field_codes() {
        let path = Path::new(r#"/tmp/ä "'$`\ %u &/wavex"#);
        assert_eq!(exec(path).unwrap(), r#""/tmp/ä \\"'\\$\\`\\\\ %%u &/wavex" --background"#);
        for path in ["/tmp/\nHidden=true", "/tmp/\r", "/tmp/\0bad"] {
            assert!(exec(Path::new(path)).is_err());
        }
    }

    #[test]
    fn external_disables_are_read_without_repairing_them() {
        let root = tempfile::tempdir().unwrap();
        let entry = Entry { file: root.path().join("item.desktop"), exe: "/app/current/wavex".into() };
        entry.set(true).unwrap();
        let data = fs::read_to_string(&entry.file).unwrap();
        for mark in ["Hidden=true", "X-GNOME-Autostart-enabled=false", "OnlyShowIn=Other;", "NotShowIn=Test;"] {
            let disabled = format!("{data}{mark}\n");
            fs::write(&entry.file, &disabled).unwrap();
            assert!(!entry.on().unwrap(), "{mark}");
            assert_eq!(fs::read_to_string(&entry.file).unwrap(), disabled);
            entry.set(true).unwrap();
            assert!(entry.on().unwrap());
        }
    }

    #[test]
    fn session_restrictions_use_the_current_desktops() {
        let root = tempfile::tempdir().unwrap();
        let entry = Entry { file: root.path().join("item.desktop"), exe: "/app/current/wavex".into() };
        entry.set(true).unwrap();
        let data = fs::read_to_string(&entry.file).unwrap();
        fs::write(&entry.file, format!("{data}OnlyShowIn=GNOME;KDE;\n")).unwrap();
        assert_eq!(entry.state_in("test:GNOME").unwrap(), Some(true));
        assert_eq!(entry.state_in("XFCE").unwrap(), Some(false));
        fs::write(&entry.file, format!("{data}NotShowIn=KDE;\n")).unwrap();
        assert_eq!(entry.state_in("test:KDE").unwrap(), Some(false));
        assert_eq!(entry.state_in("GNOME").unwrap(), Some(true));
    }

    #[test]
    fn never_clobber_a_different_entry_or_match_an_action() {
        let root = tempfile::tempdir().unwrap();
        let entry = Entry { file: root.path().join("item.desktop"), exe: "/app/current/wavex".into() };
        let other = "[Desktop Entry]\nType=Application\nExec=other\n[Desktop Action test]\nExec=\"/app/current/wavex\" --background\n";
        fs::write(&entry.file, other).unwrap();
        assert!(!entry.on().unwrap());
        assert!(entry.set(true).is_err());
        assert!(entry.set(false).is_err());
        assert_eq!(fs::read_to_string(&entry.file).unwrap(), other);
    }
}
