use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{ChildStdin, ChildStdout, Command},
};
use wavex_proto::voice::VoiceRejection;
const MAX_FRAME: usize = 128 * 1024;

pub struct NativeHost {
    stop: tokio_util::sync::CancellationToken,
    input: ChildStdin,
    output: ChildStdout,
    device_selection: bool,
    claims_voice: bool,
}
impl Drop for NativeHost {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
impl NativeHost {
    fn command(path: &Path) -> Command {
        let mut cmd = Command::new(path);
        cmd.env_clear();
        for (k, v) in std::env::vars_os() {
            if matches!(
                k.to_string_lossy().to_ascii_uppercase().as_str(),
                "SYSTEMROOT"
                    | "WINDIR"
                    | "HOME"
                    | "USERPROFILE"
                    | "LOCALAPPDATA"
                    | "APPDATA"
                    | "TEMP"
                    | "TMP"
                    | "TMPDIR"
                    | "XDG_RUNTIME_DIR"
                    | "PULSE_SERVER"
                    | "PULSE_COOKIE"
                    | "PIPEWIRE_REMOTE"
                    | "DBUS_SESSION_BUS_ADDRESS"
                    | "HTTP_PROXY"
                    | "HTTPS_PROXY"
                    | "ALL_PROXY"
                    | "NO_PROXY"
                    | "SSL_CERT_FILE"
                    | "SSL_CERT_DIR"
                    | "REQUESTS_CA_BUNDLE"
                    | "CURL_CA_BUNDLE"
            ) {
                cmd.env(k, v);
            }
        }
        for k in [
            "GST_PLUGIN_PATH",
            "GST_PLUGIN_PATH_1_0",
            "GST_PLUGIN_SYSTEM_PATH",
            "GST_PLUGIN_SYSTEM_PATH_1_0",
        ] {
            cmd.env(k, "");
        }
        cmd.env(
            "GST_REGISTRY",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GST_REGISTRY_UPDATE", "no")
        .env("GST_REGISTRY_FORK", "no");
        #[cfg(target_os = "linux")]
        for directory in [
            "/usr/lib/x86_64-linux-gnu/alsa-lib",
            "/usr/lib/aarch64-linux-gnu/alsa-lib",
            "/usr/lib64/alsa-lib",
            "/usr/lib/alsa-lib",
        ] {
            if Path::new(directory).is_dir() {
                cmd.env("ALSA_PLUGIN_DIR", directory);
                break;
            }
        }
        cmd.current_dir(path.parent().unwrap())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        cmd
    }
    pub async fn open(
        path: &Path,
        stop: tokio_util::sync::CancellationToken,
    ) -> Result<Self, VoiceRejection> {
        let version = helper_version(path)?;
        let since = |minor| version.as_ref().is_some_and(|v| *v >= semver::Version::new(0, minor, 0));
        let (device_selection, claims_voice) = (since(161), since(178));
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            Self::command(path).arg("--build-commit").output(),
        )
        .await
        .map_err(|_| VoiceRejection::NativeRuntimeUnavailable)?
        .map_err(|_| VoiceRejection::NativeRuntimeUnavailable)?;
        let commit = std::str::from_utf8(&result.stdout)
            .ok()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 128)
            .filter(|_| result.status.success())
            .ok_or(VoiceRejection::NativeRuntimeUnavailable)?;
        let mut child = Self::command(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| VoiceRejection::NativeRuntimeUnavailable)?;
        let input = child.stdin.take().ok_or(VoiceRejection::Protocol)?;
        let output = child.stdout.take().ok_or(VoiceRejection::Protocol)?;
        let reaper_stop = stop.clone();
        tokio::spawn(async move {
            tokio::select! {biased;
                _=reaper_stop.cancelled()=>{let _=child.start_kill();let _=child.wait().await;},
                _=child.wait()=>{},
            }
        });
        let mut host = Self {
            stop: stop.clone(),
            input,
            output,
            device_selection,
            claims_voice,
        };
        let unavailable = |reason| match reason {
            VoiceRejection::Protocol => VoiceRejection::NativeRuntimeUnavailable,
            reason => reason,
        };
        host.expect(
            json!({"type":"hello","protocol":1,"buildCommit":commit}),
            "ready",
            30,
        )
        .await
        .map_err(unavailable)?;
        host.expect(json!({"type":"initializeRuntime"}), "runtimeReady", 30)
            .await
            .map_err(unavailable)?;
        Ok(host)
    }
    pub async fn exchange(
        &mut self,
        message: Value,
        seconds: u64,
    ) -> Result<Value, VoiceRejection> {
        if self.stop.is_cancelled() {
            return Err(VoiceRejection::Protocol);
        }
        struct ExchangeGuard(Option<tokio_util::sync::CancellationToken>);
        impl Drop for ExchangeGuard {
            fn drop(&mut self) {
                if let Some(stop) = &self.0 {
                    stop.cancel();
                }
            }
        }
        let mut guard = ExchangeGuard(Some(self.stop.clone()));
        let result = tokio::time::timeout(Duration::from_secs(seconds), async {
            let payload = serde_json::to_vec(&message).map_err(|_| VoiceRejection::Protocol)?;
            if payload.len() > MAX_FRAME {
                return Err(VoiceRejection::Overflow);
            }
            self.input
                .write_u32(payload.len() as u32)
                .await
                .map_err(|_| VoiceRejection::Protocol)?;
            self.input
                .write_all(&payload)
                .await
                .map_err(|_| VoiceRejection::Protocol)?;
            self.input
                .flush()
                .await
                .map_err(|_| VoiceRejection::Protocol)?;
            let length = self
                .output
                .read_u32()
                .await
                .map_err(|_| VoiceRejection::Protocol)? as usize;
            if length == 0 || length > MAX_FRAME {
                return Err(VoiceRejection::Overflow);
            }
            let mut payload = vec![0; length];
            self.output
                .read_exact(&mut payload)
                .await
                .map_err(|_| VoiceRejection::Protocol)?;
            serde_json::from_slice(&payload).map_err(|_| VoiceRejection::Protocol)
        })
        .await
        .map_err(|_| VoiceRejection::Protocol)?;
        if result.is_ok() {
            guard.0 = None;
        }
        result
    }
    pub async fn expect(
        &mut self,
        message: Value,
        expected: &str,
        seconds: u64,
    ) -> Result<(), VoiceRejection> {
        if self.exchange(message, seconds).await?["type"] != expected {
            self.stop.cancel();
            return Err(VoiceRejection::Protocol);
        }
        Ok(())
    }
    /// Gathers the helper's offer. Since 0.178 a helper offers nothing before it has claimed voice for its call,
    /// on the lock Codex's own calls claim, and quits at an offer asked for without it.
    pub async fn start_transport(&mut self) -> Result<String, VoiceRejection> {
        if self.claims_voice {
            let lock = voice_lock().ok_or(VoiceRejection::NativeRuntimeUnavailable)?;
            self.claim_voice(&lock, Duration::from_secs(5)).await?;
        }
        let offer = self.exchange(json!({"type":"startTransport"}), 20).await?;
        if offer["type"] != "offer" {
            return Err(VoiceRejection::Protocol);
        }
        offer["sdp"]
            .as_str()
            .filter(|sdp| !sdp.is_empty() && sdp.len() <= 64 * 1024)
            .map(str::to_owned)
            .ok_or(VoiceRejection::Protocol)
    }
    /// The helper answers once it has the lock: silence is another call holding it.
    async fn claim_voice(&mut self, lock: &Path, wait: Duration) -> Result<(), VoiceRejection> {
        let claim = json!({"type":"claimVoice","lockPath":wire_path(lock)});
        tokio::time::timeout(wait, self.expect(claim, "voiceClaimed", 60))
            .await
            .map_err(|_| VoiceRejection::Busy)?
    }
    pub async fn controls(&mut self, muted: bool) -> Result<(), VoiceRejection> {
        self.expect(json!({"type":"setAudioControls","controls":{"microphoneMuted":muted,"speakerSuppressed":false}}),"audioControlsApplied",5).await
    }
    pub async fn open_devices(&mut self) -> Result<(), VoiceRejection> {
        let mut message = json!({"type":"openDevices"});
        if self.device_selection {
            message["selection"] = json!({});
        }
        self.expect(message, "devicesOpened", 5).await
    }
    pub fn close(&self) {
        self.stop.cancel();
    }
    pub async fn levels(&mut self) -> Result<(u16, u16), VoiceRejection> {
        let v = self.exchange(json!({"type":"inspectAudio"}), 5).await?;
        if v["type"] != "audioState" {
            return Err(VoiceRejection::Protocol);
        }
        let mic = v["state"]["microphonePeak"]
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .ok_or(VoiceRejection::Protocol)?;
        let speaker = v["state"]["speakerPeak"]
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .ok_or(VoiceRejection::Protocol)?;
        Ok((mic, speaker))
    }
}

/// The transport is up when the helper opens the microphone and speaker: a helper that then answers nonsense, or
/// quits (as it does where the system keeps the microphone from desktop apps, or no device is there), failed at the
/// audio, not at the connection.
fn devices_failed(reason: VoiceRejection) -> VoiceRejection {
    match reason {
        VoiceRejection::Protocol => VoiceRejection::DeviceUnavailable,
        reason => reason,
    }
}

/// The lock Codex holds for the length of a spoken call, on any of its terminals.
fn voice_lock() -> Option<PathBuf> {
    let named = |key: &str| std::env::var_os(key).map(PathBuf::from).filter(|dir| dir.is_absolute());
    let directory = if cfg!(windows) {
        named("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        named("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        named("XDG_RUNTIME_DIR")
            .or_else(|| named("XDG_DATA_HOME"))
            .or_else(|| named("HOME").map(|home| home.join(".local/share")))
    }?;
    Some(directory.join("com.openai.codex").join("voice.lock"))
}

/// A path as the helper reads one: an `OsString` in serde's own form, by its units.
fn wire_path(path: &Path) -> Value {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        json!({"Windows": path.as_os_str().encode_wide().collect::<Vec<u16>>()})
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        json!({"Unix": path.as_os_str().as_bytes()})
    }
}

/// The Codex release a helper is from; none for the first ones, which don't say.
fn helper_version(path: &Path) -> Result<Option<semver::Version>, VoiceRejection> {
    let root = path
        .parent()
        .and_then(Path::parent)
        .ok_or(VoiceRejection::NativeRuntimeUnavailable)?;
    let bytes = match std::fs::read(root.join("manifest.json")) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(VoiceRejection::NativeRuntimeUnavailable),
    };
    let manifest: Value =
        serde_json::from_slice(&bytes).map_err(|_| VoiceRejection::NativeRuntimeUnavailable)?;
    manifest["appVersion"]
        .as_str()
        .and_then(|v| semver::Version::parse(v).ok())
        .map(Some)
        .ok_or(VoiceRejection::Unsupported)
}

fn runtime_target() -> Result<&'static str, VoiceRejection> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok("aarch64-apple-darwin"),
        ("macos", "x86_64") => Ok("x86_64-apple-darwin"),
        ("linux", "x86_64") => Ok("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Ok("aarch64-unknown-linux-gnu"),
        ("windows", "x86_64") => Ok("x86_64-pc-windows-msvc"),
        ("windows", "aarch64") => Ok("aarch64-pc-windows-msvc"),
        _ => Err(VoiceRejection::Unsupported),
    }
}

const HELPER: &str = if cfg!(windows) {
    "bin/codex-voice-host.exe"
} else {
    "bin/codex-voice-host"
};

/// Where Codex's own installer keeps the release it runs: `$CODEX_HOME/packages/standalone/current`.
fn standalone_release() -> Option<PathBuf> {
    let home = std::env::var_os("CODEX_HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join(".codex"))
        })?;
    Some(home.join("packages/standalone/current"))
}

/// The package a Codex launcher belongs to. On Windows the installer's launcher
/// (`%LOCALAPPDATA%\Programs\OpenAI\Codex\bin\codex.exe`) can be a hard link
/// to the release's `bin\codex.exe`: no link to follow, and no package beside
/// it. The installer's current release is that package when its entry point is
/// the same program.
fn package_root(binary: &Path, standalone: Option<PathBuf>) -> Option<PathBuf> {
    let beside = binary.parent().and_then(Path::parent)?;
    if beside.join("codex-package.json").is_file() {
        return Some(beside.to_owned());
    }
    let release = standalone?.canonicalize().ok()?;
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(release.join("codex-package.json")).ok()?).ok()?;
    let expected = if cfg!(windows) { "bin/codex.exe" } else { "bin/codex" };
    if manifest["entrypoint"].as_str()? != expected {
        return None;
    }
    // A copy may have identical size and timestamps. Only a genuine hard
    // link (or a canonicalized symlink) identifies this exact package.
    same_file::is_same_file(release.join(expected), binary).ok()?.then_some(release)
}

pub fn installed_helper(codex_executable: &Path) -> Result<PathBuf, VoiceRejection> {
    let binary = codex_executable
        .canonicalize()
        .map_err(|_| VoiceRejection::NativeRuntimeUnavailable)?;
    let root = package_root(&binary, standalone_release())
        .ok_or(VoiceRejection::NativeRuntimeUnavailable)?;
    let root = root.as_path();
    let manifest: Value = std::fs::read(root.join("codex-package.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or(VoiceRejection::NativeRuntimeUnavailable)?;
    let version = manifest["version"]
        .as_str()
        .and_then(|v| semver::Version::parse(v).ok())
        .ok_or(VoiceRejection::Unsupported)?;
    if manifest["layoutVersion"] != 1 || version < semver::Version::new(0, 159, 0) {
        return Err(VoiceRejection::Unsupported);
    }
    let path = root.join("codex-resources/voice").join(HELPER);
    if path.canonicalize().ok().as_ref() != Some(&path) || !path.is_file() {
        return Err(VoiceRejection::NativeRuntimeUnavailable);
    }
    Ok(path)
}

pub fn media_helper(codex_executable: Option<&Path>) -> Result<PathBuf, VoiceRejection> {
    if let Some(path) = std::env::var_os("WAVEX_VOICE_MEDIA_DIR") {
        return verify_runtime(Path::new(&path));
    }
    installed_helper(codex_executable.ok_or(VoiceRejection::NativeRuntimeUnavailable)?)
}

pub const BUILD_COMMIT: &str = "a956835d020762cb2b570053af06f643a11c0ecc";

pub fn verify_runtime(root: &Path) -> Result<std::path::PathBuf, VoiceRejection> {
    use sha2::{Digest, Sha256};
    let reject = || VoiceRejection::NativeRuntimeUnavailable;
    if root.file_name() != Some("voice".as_ref())
        || root.parent().and_then(Path::file_name) != Some("codex-resources".as_ref())
    {
        return Err(reject());
    }
    let manifest: Value = serde_json::from_slice(
        &std::fs::read(root.join("wavex-runtime.json")).map_err(|_| reject())?,
    )
    .map_err(|_| reject())?;
    if manifest["buildCommit"] != BUILD_COMMIT
        || manifest["protocol"] != 1
        || manifest["target"] != runtime_target()?
    {
        return Err(VoiceRejection::Unsupported);
    }
    let files = manifest["sha256"].as_object().ok_or_else(reject)?;
    if !files.contains_key(HELPER)
        || !files.contains_key("runtime.json")
        || !files.contains_key("NOTICE.md")
    {
        return Err(reject());
    }
    for (name, digest) in files {
        let path = Path::new(name);
        if path
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(reject());
        }
        let bytes = std::fs::read(root.join(path)).map_err(|_| reject())?;
        if digest.as_str() != Some(format!("{:x}", Sha256::digest(&bytes)).as_str()) {
            return Err(reject());
        }
    }
    Ok(root.join(HELPER))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn codex_package(root: &Path, version: &str, helper: bool) -> PathBuf {
        let codex = root.join(if cfg!(windows) {
            "bin/codex.exe"
        } else {
            "bin/codex"
        });
        std::fs::create_dir_all(codex.parent().unwrap()).unwrap();
        std::fs::write(&codex, "").unwrap();
        std::fs::write(
            root.join("codex-package.json"),
            json!({"layoutVersion":1,"version":version}).to_string(),
        )
        .unwrap();
        if helper {
            let path = root.join("codex-resources/voice").join(HELPER);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        codex
    }

    #[test]
    fn helper_is_resolved_from_the_installed_codex_package() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("release");
        let codex = codex_package(&root, "0.160.0", true);
        assert_eq!(
            installed_helper(&codex).unwrap(),
            root.join("codex-resources/voice").join(HELPER)
        );
        codex_package(&root, "0.158.9", true);
        assert_eq!(
            installed_helper(&codex).unwrap_err(),
            VoiceRejection::Unsupported
        );
        let npm = temp.path().join("npm");
        let codex = codex_package(&npm, "0.160.0", false);
        assert_eq!(
            installed_helper(&codex).unwrap_err(),
            VoiceRejection::NativeRuntimeUnavailable
        );
        std::fs::remove_file(npm.join("codex-package.json")).unwrap();
        assert_eq!(
            installed_helper(&codex).unwrap_err(),
            VoiceRejection::NativeRuntimeUnavailable
        );
    }

    #[tokio::test]
    #[ignore = "requires a projected runtime in WAVEX_VOICE_MEDIA_DIR"]
    async fn packaged_native_runtime_initializes_without_audio_devices() {
        let path = media_helper(None).unwrap();
        let host = NativeHost::open(&path, Default::default()).await.unwrap();
        host.close();
    }

    #[test]
    fn runtime_rejects_missing_tampered_misplaced_and_incompatible_resources() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("Resources/codex-resources/voice");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(verify_runtime(&dir).is_err());
        let mut hashes = serde_json::Map::new();
        for name in [HELPER, "runtime.json", "NOTICE.md"] {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, name).unwrap();
            hashes.insert(
                name.into(),
                json!(format!("{:x}", Sha256::digest(name.as_bytes()))),
            );
        }
        let mut manifest = json!({"protocol":1,"buildCommit":BUILD_COMMIT,"target":runtime_target().unwrap(),"sha256":hashes});
        let save = |m: &Value| {
            std::fs::write(
                dir.join("wavex-runtime.json"),
                serde_json::to_vec(m).unwrap(),
            )
            .unwrap()
        };
        save(&manifest);
        assert_eq!(verify_runtime(&dir).unwrap(), dir.join(HELPER));
        let elsewhere = temp.path().join("Resources/voice");
        std::fs::rename(temp.path().join("Resources/codex-resources"), &elsewhere).unwrap();
        assert!(verify_runtime(&elsewhere.join("voice")).is_err());
        std::fs::rename(&elsewhere, temp.path().join("Resources/codex-resources")).unwrap();
        std::fs::write(dir.join("runtime.json"), "tampered").unwrap();
        assert!(verify_runtime(&dir).is_err());
        std::fs::write(dir.join("runtime.json"), "runtime.json").unwrap();
        manifest["protocol"] = json!(2);
        save(&manifest);
        assert_eq!(
            verify_runtime(&dir).unwrap_err(),
            VoiceRejection::Unsupported
        );
        manifest["protocol"] = json!(1);
        manifest["target"] = json!("incompatible-platform");
        save(&manifest);
        assert_eq!(
            verify_runtime(&dir).unwrap_err(),
            VoiceRejection::Unsupported
        );
        manifest["target"] = json!(runtime_target().unwrap());
        manifest["sha256"].as_object_mut().unwrap().remove(HELPER);
        save(&manifest);
        assert!(verify_runtime(&dir).is_err());
        manifest["sha256"][HELPER] = json!(format!("{:x}", Sha256::digest(HELPER.as_bytes())));
        manifest["sha256"]["../escape"] = json!("digest");
        save(&manifest);
        assert!(verify_runtime(&dir).is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn desktop_media_opens_default_devices_with_old_and_new_helpers() {
        use std::os::unix::fs::PermissionsExt;
        use wavex_voice_session::VoiceMediaEndpoint;

        for version in [None, Some("0.159.0"), Some("0.160.0"), Some("0.161.0"), Some("0.177.3"), Some("0.178.0")] {
            let dir = tempfile::tempdir().unwrap();
            let codex = codex_package(dir.path(), version.unwrap_or("0.160.0"), true);
            let helper = installed_helper(&codex).unwrap();
            std::fs::write(
                &helper,
                include_bytes!("../../harness/tests/fixtures/fake-codex-voice-host.py"),
            )
            .unwrap();
            std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
            if let Some(version) = version {
                std::fs::write(
                    helper
                        .parent()
                        .unwrap()
                        .parent()
                        .unwrap()
                        .join("manifest.json"),
                    json!({"appVersion":version}).to_string(),
                )
                .unwrap();
            }
            let media = DesktopMedia {
                path: helper,
                host: Default::default(),
                stop: Default::default(),
            };
            media.prepare().await.unwrap();
            media.offer().await.unwrap();
            media
                .apply_answer(
                    wavex_proto::voice::remote::Sdp::new("fixture-answer".into()).unwrap(),
                )
                .await
                .unwrap();
            media.set_muted(true).await.unwrap();
            assert_eq!(media.levels().await.unwrap(), (1024, 0));
            media.stop.cancel();
        }
    }

    #[test]
    fn a_launcher_hard_linked_to_the_installers_release_finds_its_helper() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        // The installer's release, as `~/.codex/packages/standalone/current` names it.
        let release = base.join("releases/0.177.3-x86_64-pc-windows-msvc");
        let codex = codex_package(&release, "0.177.3", true);
        std::fs::write(&codex, "the codex program").unwrap();
        let mut manifest: Value =
            serde_json::from_slice(&std::fs::read(release.join("codex-package.json")).unwrap()).unwrap();
        manifest["entrypoint"] = json!(if cfg!(windows) { "bin/codex.exe" } else { "bin/codex" });
        std::fs::write(release.join("codex-package.json"), manifest.to_string()).unwrap();
        // The launcher on PATH: a hard link in a folder with no package beside it.
        let launcher = base.join("Programs/OpenAI/Codex/bin").join(codex.file_name().unwrap());
        std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        std::fs::hard_link(&codex, &launcher).unwrap();
        let launcher = launcher.canonicalize().unwrap();
        assert_eq!(package_root(&launcher, Some(release.clone())), Some(release.canonicalize().unwrap()));
        // No release, or a release running some other program: nothing is borrowed.
        assert_eq!(package_root(&launcher, None), None);
        assert_eq!(package_root(&launcher, Some(base.join("missing"))), None);
        let other = base.join("Programs/Other/bin").join(codex.file_name().unwrap());
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&other, "another program").unwrap();
        assert_eq!(package_root(&other.canonicalize().unwrap(), Some(release.clone())), None);
        // A launcher inside its own package keeps it.
        assert_eq!(package_root(&codex.canonicalize().unwrap(), None), Some(release.canonicalize().unwrap()));
    }

    #[test]
    fn the_lock_is_named_as_codex_names_it() {
        assert!(voice_lock().unwrap().ends_with("com.openai.codex/voice.lock"));
        #[cfg(windows)]
        assert_eq!(wire_path(Path::new("C:\\ä")), json!({"Windows":[67, 58, 92, 228]}));
        #[cfg(unix)]
        assert_eq!(wire_path(Path::new("/ä")), json!({"Unix":[47, 195, 164]}));
    }

    fn installed_launcher() -> PathBuf {
        std::env::var_os("CODEX_EXECUTABLE").map(PathBuf::from).unwrap_or_else(|| {
            let name = if cfg!(windows) { "codex.exe" } else { "codex" };
            std::env::split_paths(&std::env::var_os("PATH").unwrap())
                .map(|dir| dir.join(name))
                .find(|path| path.is_file())
                .expect("a codex launcher on PATH")
        })
    }

    /// The Codex this computer has installed, through the launcher on PATH: `cargo test -p wavex-voice-media -- --ignored installed_codex`.
    #[tokio::test]
    #[ignore = "initializes the installed Codex voice host without opening audio devices"]
    async fn installed_codex_launcher_resolves_its_voice_helper() {
        let helper = installed_helper(&installed_launcher()).unwrap();
        assert!(helper.is_file(), "{}", helper.display());
        let host = NativeHost::open(&helper, Default::default()).await.unwrap();
        host.close();
    }

    /// As far as a call gets before the provider: the offer, and one call at a time.
    #[tokio::test]
    #[ignore = "gathers an offer from the installed Codex voice host without opening audio devices"]
    async fn installed_codex_voice_host_offers_a_call_and_one_at_a_time() {
        let helper = installed_helper(&installed_launcher()).unwrap();
        let mut first = NativeHost::open(&helper, Default::default()).await.unwrap();
        assert!(first.start_transport().await.unwrap().starts_with("v=0"));
        if !first.claims_voice {
            return;
        }
        let mut second = NativeHost::open(&helper, Default::default()).await.unwrap();
        assert_eq!(second.start_transport().await, Err(VoiceRejection::Busy));
        first.close();
        let mut third = NativeHost::open(&helper, Default::default()).await.unwrap();
        assert!(third.start_transport().await.unwrap().starts_with("v=0"));
        third.close();
    }

    #[test]
    fn devices_that_fail_to_open_are_an_audio_failure_not_a_lost_connection() {
        assert_eq!(devices_failed(VoiceRejection::Protocol), VoiceRejection::DeviceUnavailable);
        assert_eq!(devices_failed(VoiceRejection::Overflow), VoiceRejection::Overflow);
        assert_eq!(
            devices_failed(VoiceRejection::MicrophonePermissionDenied),
            VoiceRejection::MicrophonePermissionDenied
        );
    }

    #[test]
    fn malformed_helper_metadata_is_not_treated_as_a_legacy_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let codex = codex_package(dir.path(), "0.161.0", true);
        let helper = installed_helper(&codex).unwrap();
        let manifest = helper
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("manifest.json");
        for contents in ["{", "{}", r#"{"appVersion":"invalid"}"#] {
            std::fs::write(&manifest, contents).unwrap();
            assert!(helper_version(&helper).is_err());
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn helper_that_cannot_start_its_runtime_is_a_runtime_failure() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let helper = dir.path().join("codex-voice-host");
        std::fs::write(
            &helper,
            "#!/usr/bin/env python3\nimport json,struct,sys\n\
             if sys.argv[1:]==['--build-commit']: print('commit'); sys.exit(0)\n\
             n=struct.unpack('>I',sys.stdin.buffer.read(4))[0]; sys.stdin.buffer.read(n)\n\
             b=json.dumps({'type':'ready'}).encode()\n\
             sys.stdout.buffer.write(struct.pack('>I',len(b))+b); sys.stdout.flush()\n\
             sys.stdin.buffer.read(4); sys.exit(23)\n",
        )
        .unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        let result = NativeHost::open(&helper, Default::default()).await;
        assert_eq!(result.err(), Some(VoiceRejection::NativeRuntimeUnavailable));
    }
}

pub struct DesktopMedia {
    path: std::path::PathBuf,
    host: tokio::sync::Mutex<Option<NativeHost>>,
    stop: tokio_util::sync::CancellationToken,
}
impl DesktopMedia {
    pub fn for_codex(codex_executable: Option<&Path>) -> Result<Self, VoiceRejection> {
        Ok(Self {
            path: media_helper(codex_executable)?,
            host: Default::default(),
            stop: Default::default(),
        })
    }
}
#[async_trait::async_trait]
impl wavex_voice_session::VoiceMediaEndpoint for DesktopMedia {
    async fn prepare(&self) -> Result<(), VoiceRejection> {
        let host = NativeHost::open(&self.path, self.stop.clone()).await?;
        if self.stop.is_cancelled() {
            return Err(VoiceRejection::InvalidLease);
        }
        *self.host.lock().await = Some(host);
        Ok(())
    }
    async fn offer(&self) -> Result<wavex_proto::voice::remote::Sdp, VoiceRejection> {
        let mut state = self.host.lock().await;
        let host = state.as_mut().ok_or(VoiceRejection::InvalidLease)?;
        wavex_proto::voice::remote::Sdp::new(host.start_transport().await?)
    }
    async fn apply_answer(
        &self,
        answer: wavex_proto::voice::remote::Sdp,
    ) -> Result<(), VoiceRejection> {
        let mut state = self.host.lock().await;
        let host = state.as_mut().ok_or(VoiceRejection::InvalidLease)?;
        host.expect(
            json!({"type":"applyAnswer","sdp":answer.expose()}),
            "transportReady",
            20,
        )
        .await?;
        host.open_devices().await.map_err(devices_failed)?;
        host.expect(json!({"type":"setAudioControls","controls":{"microphoneMuted":true,"speakerSuppressed":true}}),"audioControlsApplied",5).await
    }
    async fn set_muted(&self, muted: bool) -> Result<(), VoiceRejection> {
        self.host
            .lock()
            .await
            .as_mut()
            .ok_or(VoiceRejection::InvalidLease)?
            .controls(muted)
            .await
    }
    async fn levels(&self) -> Result<(u16, u16), VoiceRejection> {
        self.host
            .lock()
            .await
            .as_mut()
            .ok_or(VoiceRejection::InvalidLease)?
            .levels()
            .await
    }
    fn close(&self) {
        self.stop.cancel();
    }
}
impl Drop for DesktopMedia {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
