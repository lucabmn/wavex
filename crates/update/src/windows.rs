use std::io::Read;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail, ensure};
use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

const CONFIG: &str = "wavex-update.json";
const BACKUP: &str = "wavex.exe.old";
const INCOMING: &str = ".wavex-update-incoming.exe";
const VERSION_FILE: &str = "wavex-version";
/// The installer's `AppId` (`dist/windows/wavex.iss`): Inno Setup keeps what
/// Windows shows of the installation under it.
const INSTALLER_APP_ID: &str = "{42D40DA0-832C-4E90-9AA4-FE1FB6682BDF}";
/// The id this file named before, which the installer's own test named too:
/// an installer built while that held may have left its entry under it. It is
/// only ever read, and written where it is there and is this installation's.
const EARLIER_APP_ID: &str = "{AD5DEC34-E254-467B-8F24-8127EBAF4DA6}";
const BETA: &str = "beta";
const PACKAGE: &str = "package";
const COMPLETING: &str = ".wavex-completing.lock";

static PACKAGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_packaged() {
    PACKAGED.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn packaged() -> bool {
    PACKAGED.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn version_files(directory: &Path, version: &str) -> PathBuf {
    directory.join(BETA).join(version)
}

#[derive(serde::Deserialize)]
struct Config {
    releases_url: String,
}

pub(super) fn is_managed(exe: &Path) -> bool {
    exe.file_name().is_some_and(|name| name == "wavex.exe")
        && exe.parent().is_some_and(|dir| dir.join(CONFIG).is_file())
}

pub(super) fn managed_directory(exe: &Path) -> Option<PathBuf> {
    if is_managed(exe) {
        return exe.parent().map(Path::to_path_buf);
    }
    let engine = exe.parent()?;
    let folder = engine.parent()?.parent()?;
    if exe.file_name()? != "wavex.exe" || engine.file_name()? != "engine" || folder.file_name()? != BETA {
        return None;
    }
    let directory = folder.parent()?;
    is_managed(&directory.join("wavex.exe")).then(|| directory.to_path_buf())
}

pub(super) fn release_url() -> anyhow::Result<Option<String>> {
    let exe = match std::env::var_os(super::INSTALLED_AT_ENV) {
        Some(directory) => PathBuf::from(directory).join("wavex.exe"),
        None => match managed_directory(&std::env::current_exe()?) {
            Some(directory) => directory.join("wavex.exe"),
            None => return Ok(None),
        },
    };
    if !is_managed(&exe) {
        return Ok(None);
    }
    let config: Config = serde_json::from_slice(&std::fs::read(exe.with_file_name(CONFIG))?)
        .context("reading Windows update configuration")?;
    super::validate_release_override(&config.releases_url).map(Some)
}

pub fn artifact(version: &str) -> String {
    format!("wavex-{version}-windows-{}.exe", std::env::consts::ARCH)
}

fn package(version: &str) -> String {
    format!("wavex-{version}-windows-{}.zip", std::env::consts::ARCH)
}

fn valid_version(version: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let (core, beta) = match version.split_once("-beta.") {
        Some((core, beta)) => (core, Some(beta)),
        None => (version, None),
    };
    core.split('.').all(digits) && beta.is_none_or(digits)
}

fn expected_checksum<'a>(manifest: &'a super::Manifest, file: &str) -> anyhow::Result<&'a str> {
    let expected = manifest
        .files
        .get(file)
        .and_then(|meta| meta.sha256.as_deref())
        .context("Windows updates require a SHA-256 checksum")?;
    ensure!(
        expected.len() == 64 && expected.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid SHA-256 checksum"
    );
    Ok(expected)
}

async fn verify_staged_version(staged: &Path, version: &str) -> anyhow::Result<()> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        tokio::process::Command::new(staged)
            .arg("--version")
            .creation_flags(CREATE_NO_WINDOW)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .context("staged executable version check timed out")??;
    ensure!(
        output.status.success()
            && String::from_utf8_lossy(&output.stdout).trim() == format!("wavex {version}"),
        "staged executable has the wrong version or cannot run"
    );
    Ok(())
}

async fn stage_package(
    base: &str,
    manifest: &super::Manifest,
    directory: &Path,
) -> anyhow::Result<PathBuf> {
    let file = package(&manifest.version);
    expected_checksum(manifest, &file)?;
    let temporary = tempfile::Builder::new()
        .prefix(".wavex-update-")
        .tempdir_in(directory)?;
    let archive = temporary.path().join(&file);
    super::download_release_file_from(base, manifest, &file, &archive).await?;
    let unpacked = temporary.path().join(PACKAGE);
    std::fs::create_dir(&unpacked)?;
    let system = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let output = tokio::process::Command::new(system.join(r"System32\tar.exe"))
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(&unpacked)
        .creation_flags(CREATE_NO_WINDOW)
        .kill_on_drop(true)
        .output()
        .await
        .context("unpacking the update")?;
    ensure!(
        output.status.success(),
        "unpacking the update failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    std::fs::remove_file(&archive)?;
    ensure!(
        files_complete(&version_files(&unpacked, &manifest.version)) || !unpacked.join(BETA).exists(),
        "the package has no {BETA}\\{}\\engine\\wavex.exe",
        manifest.version
    );
    let staged = temporary.path().join("wavex.exe");
    std::fs::rename(unpacked.join("wavex.exe"), &staged).context("the package has no wavex.exe")?;
    std::fs::write(temporary.path().join("sha256"), digest(&staged)?)?;
    std::fs::write(temporary.path().join("version"), &manifest.version)?;
    verify_staged_version(&staged, &manifest.version).await?;
    let _ = temporary.keep();
    Ok(staged)
}

fn install_version_files(staged: &Path, directory: &Path) -> anyhow::Result<()> {
    let incoming = staged.with_file_name(PACKAGE).join(BETA);
    if !incoming.is_dir() {
        return Ok(());
    }
    let installed = directory.join(BETA);
    std::fs::create_dir_all(&installed)?;
    for entry in std::fs::read_dir(&incoming)? {
        let entry = entry?;
        let target = installed.join(entry.file_name());
        if target.exists() {
            if files_complete(&target) {
                continue;
            }
            ensure!(remove_whole(&target), "{} is in use and incomplete", target.display());
        }
        std::fs::rename(entry.path(), &target)
            .with_context(|| format!("moving {} into place", target.display()))?;
    }
    Ok(())
}

fn files_complete(files: &Path) -> bool {
    files.join("engine").join("wavex.exe").is_file() && files.join("ui").join("app.luau").is_file()
}

fn remove_whole(dir: &Path) -> bool {
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name()) else {
        return false;
    };
    let aside = parent.join(format!(".{}.removing-{}", name.to_string_lossy(), std::process::id()));
    if std::fs::rename(dir, &aside).is_err() {
        return false;
    }
    let _ = std::fs::remove_dir_all(&aside);
    true
}

fn leave_github_feed(directory: &Path) {
    let config = directory.join(CONFIG);
    let on_github = std::fs::read(&config)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Config>(&bytes).ok())
        .is_some_and(|c| c.releases_url.trim().trim_end_matches('/') == GITHUB_LATEST);
    if !on_github {
        return;
    }
    let new = directory.join(format!(".{CONFIG}.new"));
    let json = serde_json::json!({ "releases_url": EDGE_FEED }).to_string();
    if std::fs::write(&new, json).and_then(|()| std::fs::rename(&new, &config)).is_err() {
        let _ = std::fs::remove_file(&new);
    }
}

fn remove_version_files(directory: &Path, keep: Option<&str>) {
    let installed = directory.join(BETA);
    let Ok(entries) = std::fs::read_dir(&installed) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            let _ = std::fs::remove_dir_all(entry.path());
        } else if keep.is_none_or(|keep| name != keep) {
            remove_whole(&entry.path());
        }
    }
    let _ = std::fs::remove_dir(&installed);
}

pub async fn stage(
    edge_url: &str,
    manifest: &super::Manifest,
    directory: &Path,
) -> anyhow::Result<PathBuf> {
    ensure!(
        valid_version(&manifest.version),
        "invalid Windows release version"
    );
    if manifest.channel == super::Channel::Beta
        || packaged()
        || version_files(directory, super::app_version()).is_dir()
    {
        let base = manifest.channel.base(&super::release_base(edge_url)?);
        return stage_package(&base, manifest, directory).await;
    }
    let file = artifact(&manifest.version);
    let expected = expected_checksum(manifest, &file)?;
    let temporary = tempfile::Builder::new()
        .prefix(".wavex-update-")
        .tempdir_in(directory)?;
    let staged = temporary.path().join("wavex.exe");
    super::download_release_file(edge_url, manifest, &file, &staged).await?;
    std::fs::write(temporary.path().join("sha256"), expected)?;
    std::fs::write(temporary.path().join("version"), &manifest.version)?;
    verify(&staged)?;
    verify_staged_version(&staged, &manifest.version).await?;
    let _ = temporary.keep();
    Ok(staged)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Completion {
    Complete,
    Installed,
    Updated(String),
}

pub fn incomplete_install(exe: &Path, version: &str) -> Option<PathBuf> {
    let directory = install_directory(exe)?;
    (is_managed(&directory.join("wavex.exe"))
        && !files_complete(&version_files(&directory, version)))
    .then_some(directory)
}

pub fn install_directory(exe: &Path) -> Option<PathBuf> {
    match std::env::var_os(super::INSTALLED_AT_ENV) {
        Some(directory) => Some(PathBuf::from(directory)),
        None => exe.parent().map(Path::to_path_buf),
    }
}

pub async fn complete_install(
    edge_url: &str,
    directory: &Path,
    version: &str,
) -> anyhow::Result<Completion> {
    ensure!(valid_version(version), "invalid Windows release version");
    let _lock = lock_completion(directory).await?;
    if files_complete(&version_files(directory, version)) {
        return Ok(Completion::Complete);
    }
    tracing::info!(version, "completing the install: this version's files aren't here");
    if let Ok(exe) = std::env::current_exe()
        && files_complete(&version_files(&exe.with_file_name(PACKAGE), version))
    {
        install_version_files(&exe, directory)?;
        return Ok(Completion::Installed);
    }
    match pinned_release(edge_url, version).await {
        Some((base, manifest)) => match stage_package(&base, &manifest, directory).await {
            Ok(staged) => {
                let result = install_version_files(&staged, directory);
                if let Some(stage) = staged.parent() {
                    let _ = std::fs::remove_dir_all(stage);
                }
                result?;
                return Ok(Completion::Installed);
            }
            Err(err) => tracing::warn!(error = %format!("{err:#}"), "this version's own package didn't install; trying the latest"),
        },
        None => tracing::info!(version, "the feed keeps no package of this version apart; trying the latest"),
    }
    let manifest = super::fetch_latest_on(edge_url, super::Channel::of_version(version))
        .await
        .with_context(|| {
            format!("reading the release feed (neither this version's own manifest nor the latest one could be read)")
        })?;
    let latest = manifest.version.trim().to_owned();
    if latest != version && !super::version_newer(&latest, version) {
        bail!("the release feed offers Wavex {latest}, which is older than this Wavex {version}");
    }
    let base = manifest.channel.base(&super::release_base(edge_url)?);
    let staged = stage_package(&base, &manifest, directory).await?;
    let installed = directory.join("wavex.exe");
    let is_installed = std::env::current_exe()
        .and_then(|exe| Ok(exe.canonicalize()? == installed.canonicalize()?))
        .unwrap_or(false);
    if latest != version && !is_installed {
        if let Some(stage) = staged.parent() {
            let _ = std::fs::remove_dir_all(stage);
        }
        bail!("the release feed has moved on to Wavex {latest}; this Wavex {version} can't be completed from it");
    }
    if latest == version {
        let result = install_version_files(&staged, directory);
        if let Some(stage) = staged.parent() {
            let _ = std::fs::remove_dir_all(stage);
        }
        result?;
        return Ok(Completion::Installed);
    }
    apply_locked(&staged, directory, false)?;
    Ok(Completion::Updated(latest))
}

const GITHUB_LATEST: &str = "https://github.com/lucabmn/wavex/releases/latest/download";
const EDGE_FEED: &str = "https://wavex.codes/releases";

async fn pinned_release(edge_url: &str, version: &str) -> Option<(String, super::Manifest)> {
    let channel = super::Channel::of_version(version);
    let feed = super::release_base(edge_url).ok()?;
    let (base, manifest_url) = match feed.strip_suffix("/releases/latest/download") {
        Some(repository) if channel == super::Channel::Stable => {
            let base = format!("{repository}/releases/download/v{version}");
            let url = format!("{base}/manifest.json");
            (base, url)
        }
        _ => {
            let base = channel.base(&feed);
            let url = format!("{base}/manifest-{version}.json");
            (base, url)
        }
    };
    let client = super::http_client().ok()?;
    let response = super::fetch_release_metadata(&client, &manifest_url).await.ok()?;
    if !response.status.is_success() {
        return None;
    }
    let mut manifest: super::Manifest = serde_json::from_slice(&response.body).ok()?;
    if manifest.version.trim() != version {
        return None;
    }
    manifest.channel = channel;
    Some((base, manifest))
}

fn try_lock_completion(directory: &Path) -> Option<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(directory.join(COMPLETING))
        .ok()
}

fn lock_completion_blocking(directory: &Path, wait: std::time::Duration) -> anyhow::Result<std::fs::File> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        if let Some(file) = try_lock_completion(directory) {
            return Ok(file);
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "another start of Wavex is completing this installation; try again in a moment"
        );
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

async fn lock_completion(directory: &Path) -> anyhow::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    let path = directory.join(COMPLETING);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);
    loop {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(&path)
        {
            Ok(file) => return Ok(file),
            Err(err) if err.raw_os_error() == Some(32) && std::time::Instant::now() < deadline => {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }
            Err(err) => return Err(err).with_context(|| format!("locking {}", path.display())),
        }
    }
}

fn verify(staged: &Path) -> anyhow::Result<()> {
    let expected = std::fs::read_to_string(staged.with_file_name("sha256"))?;
    verify_digest(staged, expected.trim())
}

fn verify_digest(path: &Path, expected: &str) -> anyhow::Result<()> {
    ensure!(
        digest(path)?.eq_ignore_ascii_case(expected),
        "staged update checksum mismatch"
    );
    Ok(())
}

fn digest(path: &Path) -> anyhow::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn apply(staged: &Path, directory: &Path, relaunch: bool) -> anyhow::Result<()> {
    let _lock = lock_completion_blocking(directory, std::time::Duration::from_secs(30))?;
    apply_locked(staged, directory, relaunch)
}

fn apply_locked(staged: &Path, directory: &Path, relaunch: bool) -> anyhow::Result<()> {
    let installed = directory.join("wavex.exe");
    ensure!(
        std::env::current_exe()?.canonicalize()? == installed.canonicalize()?,
        "update must run from its installation"
    );
    verify(staged)?;
    recover_from_backup(&installed)?;
    let version = std::fs::read_to_string(staged.with_file_name("version")).ok();
    let version = version.as_deref().map(str::trim);
    install_version_files(staged, directory)?;
    swap_into_place(staged, &installed)?;
    let packaged_update = staged.with_file_name(PACKAGE).join(BETA).is_dir();
    remove_version_files(directory, version.filter(|_| packaged_update));
    if let Some(version) = version {
        refresh_installer_version(directory, version);
        let _ = std::fs::write(directory.join(VERSION_FILE), version);
    }
    if relaunch {
        std::process::Command::new(&installed)
            .args(["--wait-for-exit", &std::process::id().to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .context("relaunching updated application")?;
    }
    let _ = std::fs::remove_file(staged);
    let _ = std::fs::remove_file(staged.with_file_name("sha256"));
    let _ = std::fs::remove_file(staged.with_file_name("version"));
    let _ = std::fs::remove_dir_all(staged.with_file_name(PACKAGE));
    if let Some(parent) = staged.parent() {
        let _ = std::fs::remove_dir(parent);
    }
    Ok(())
}

pub(super) fn commit_trial(incoming: &Path, directory: &Path, version: &str) -> anyhow::Result<()> {
    let installed = directory.join("wavex.exe");
    recover_from_backup(&installed)?;
    let backup = directory.join(BACKUP);
    clear_backup(&backup).context("clearing the earlier backup")?;
    rename_patiently(&installed, &backup).context("moving the old executable aside")?;
    if let Err(err) = rename_patiently(incoming, &installed) {
        rename_patiently(&backup, &installed)
            .context("restoring the previous executable after a failed update")?;
        return Err(err).context("installing the updated executable");
    }
    refresh_installer_version(directory, version);
    std::fs::write(directory.join(VERSION_FILE), version).context("recording the installed version")?;
    Ok(())
}

/// How long a rename waits for whoever holds the file: a virus scanner reading
/// a new executable, or a process on its way out.
const HELD_FILE_PATIENCE: std::time::Duration =
    std::time::Duration::from_millis(if cfg!(test) { 600 } else { 10_000 });

fn rename_patiently(from: &Path, to: &Path) -> std::io::Result<()> {
    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION,
    };
    let deadline = std::time::Instant::now() + HELD_FILE_PATIENCE;
    loop {
        match std::fs::rename(from, to) {
            Err(err)
                if matches!(
                    err.raw_os_error().map(|code| code as u32),
                    Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
                ) && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

/// Makes way for a new backup. The earlier one can still be running, since a
/// helper started before the last update outlives it: Windows won't delete or
/// replace a running image, but it can be renamed. [`remove_backups`] sweeps
/// up what this leaves.
fn clear_backup(backup: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(backup) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => rename_patiently(
            backup,
            &backup.with_file_name(format!("{BACKUP}.{}", super::now_ms())),
        ),
    }
}

fn remove_backups(directory: &Path) {
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(BACKUP) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn recover_from_backup(installed: &Path) -> anyhow::Result<()> {
    let Some(directory) = installed.parent() else {
        return Ok(());
    };
    let backup = directory.join(BACKUP);
    if !backup.exists() {
        return Ok(());
    }
    if installed.exists() {
        let _ = std::fs::remove_file(&backup);
        return Ok(());
    }
    std::fs::rename(&backup, installed)
        .context("restoring the installation from its pre-update backup")
}

fn swap_into_place(staged: &Path, installed: &Path) -> anyhow::Result<()> {
    let directory = installed
        .parent()
        .context("installation has no parent directory")?;
    let backup = directory.join(BACKUP);
    let incoming = directory.join(INCOMING);
    let expected = std::fs::read_to_string(staged.with_file_name("sha256"))
        .context("reading the staged checksum")?;
    let expected = expected.trim().to_owned();

    if let Err(err) = std::fs::copy(staged, &incoming)
        .and_then(|_| verify_digest(&incoming, &expected).map_err(std::io::Error::other))
    {
        let _ = std::fs::remove_file(&incoming);
        return Err(err).context("copying the staged update into the installation directory");
    }

    if let Err(err) =
        clear_backup(&backup).and_then(|()| rename_patiently(installed, &backup))
    {
        let _ = std::fs::remove_file(&incoming);
        return Err(err).context("moving the running executable aside for replacement");
    }
    if let Err(err) = rename_patiently(&incoming, installed) {
        rename_patiently(&backup, installed)
            .context("restoring the previous executable after a failed update")?;
        return Err(err).context("installing the updated executable");
    }
    Ok(())
}

pub(super) fn installed_version(directory: &Path) -> Option<String> {
    std::fs::read_to_string(directory.join(VERSION_FILE))
        .ok()
        .map(|version| version.trim().to_owned())
        .filter(|version| !version.is_empty())
}

pub fn wait_for_exit(pid: u32) -> anyhow::Result<()> {
    ensure!(pid != std::process::id(), "cannot wait for own process");
    let result = wait_for_exit_impl(pid);
    let _ = remove_own_backup();
    result
}

fn wait_for_exit_impl(pid: u32) -> anyhow::Result<()> {
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if raw.is_null() {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            return Ok(());
        }
        return Err(error).context("opening previous instance");
    }
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    if unsafe { WaitForSingleObject(process.as_raw_handle(), 60000) } != WAIT_OBJECT_0 {
        bail!("previous instance did not exit within 60 seconds");
    }
    Ok(())
}

pub fn cleanup_previous_image() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if is_managed(&exe) {
        let _ = remove_own_backup();
        let Some(_lock) = exe.parent().and_then(try_lock_completion) else {
            return;
        };
        if let Some(directory) = exe.parent() {
            let own = super::app_version();
            let beta = super::Channel::of_version(own) == super::Channel::Beta;
            remove_version_files(directory, (beta || packaged()).then_some(own));
            if packaged() {
                leave_github_feed(directory);
            }
        }
    }
}

fn uninstall_key(app_id: &str) -> String {
    format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{app_id}_is1")
}

fn refresh_installer_version(directory: &Path, version: &str) {
    for app_id in [INSTALLER_APP_ID, EARLIER_APP_ID] {
        refresh_installer_version_at(&uninstall_key(app_id), directory, version);
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn refresh_installer_version_at(subkey: &str, directory: &Path, version: &str) {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey,
        RegOpenKeyExW, RegSetValueExW,
    };
    let path = wide(subkey);
    let mut key: HKEY = std::ptr::null_mut();
    let opened = unsafe {
        RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_QUERY_VALUE | KEY_SET_VALUE, &mut key)
    };
    if opened != ERROR_SUCCESS {
        return;
    }
    let location = read_string(key, "InstallLocation");
    if !installer_owns(location.as_deref(), directory) {
        tracing::info!(
            directory = %directory.display(),
            installer = location.as_deref().unwrap_or(""),
            "not the installer's installation; its DisplayVersion is left as it is"
        );
        unsafe { RegCloseKey(key) };
        return;
    }
    let name = wide("DisplayVersion");
    let data = wide(version);
    let status = unsafe {
        RegSetValueExW(
            key,
            name.as_ptr(),
            0,
            REG_SZ,
            data.as_ptr().cast(),
            (data.len() * std::mem::size_of::<u16>()) as u32,
        )
    };
    unsafe { RegCloseKey(key) };
    if status != ERROR_SUCCESS {
        tracing::warn!(status, "could not update the installer's DisplayVersion");
    }
}

fn read_string(key: windows_sys::Win32::System::Registry::HKEY, name: &str) -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};
    let name = wide(name);
    let mut bytes: u32 = 0;
    let sized = unsafe {
        RegGetValueW(key, std::ptr::null(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &mut bytes)
    };
    if sized != ERROR_SUCCESS || bytes == 0 {
        return None;
    }
    let mut buffer = vec![0u16; (bytes as usize).div_ceil(2)];
    let read = unsafe {
        RegGetValueW(key, std::ptr::null(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buffer.as_mut_ptr().cast(), &mut bytes)
    };
    if read != ERROR_SUCCESS {
        return None;
    }
    let end = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..end]))
}

fn installer_owns(location: Option<&str>, directory: &Path) -> bool {
    let Some(location) = location.map(str::trim).filter(|l| !l.is_empty()) else {
        return false;
    };
    let spelt = |path: &Path| {
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let text = path.to_string_lossy().replace('/', "\\");
        let text = text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned();
        text.trim_end_matches('\\').to_lowercase()
    };
    spelt(Path::new(location)) == spelt(directory)
}

fn remove_own_backup() -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let Some(directory) = exe.parent() else {
        return Ok(());
    };
    remove_backups(directory);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoDeleteHandle(*mut core::ffi::c_void);
    impl NoDeleteHandle {
        fn open(path: &Path) -> Self {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Foundation::GENERIC_READ;
            use windows_sys::Win32::Storage::FileSystem::{
                CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
            };
            let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
            wide.push(0);
            let raw = unsafe {
                CreateFileW(
                    wide.as_ptr(),
                    GENERIC_READ,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            assert!(
                raw != -1isize as _,
                "CreateFileW failed: {}",
                std::io::Error::last_os_error()
            );
            Self(raw)
        }
    }
    impl Drop for NoDeleteHandle {
        fn drop(&mut self) {
            use windows_sys::Win32::Foundation::CloseHandle;
            unsafe { CloseHandle(self.0) };
        }
    }

    fn staged_with(dir: &Path, bytes: &[u8]) -> PathBuf {
        let staged = dir.join("wavex.exe");
        std::fs::write(&staged, bytes).unwrap();
        std::fs::write(dir.join("sha256"), format!("{:x}", Sha256::digest(bytes))).unwrap();
        staged
    }

    #[test]
    fn only_the_installers_own_folder_is_its_installation() {
        let install = tempfile::tempdir().unwrap();
        let dir = install.path();
        let text = dir.to_string_lossy().into_owned();
        assert!(installer_owns(Some(&format!("{text}\\")), dir));
        assert!(installer_owns(Some(&text.to_uppercase()), dir));
        assert!(installer_owns(Some(&text.replace('\\', "/")), dir));
        assert!(installer_owns(Some(&format!("  {text}  ")), dir));
        let other = tempfile::tempdir().unwrap();
        assert!(!installer_owns(Some(&other.path().to_string_lossy()), dir));
        let inner = dir.join("beta");
        std::fs::create_dir(&inner).unwrap();
        assert!(!installer_owns(Some(&text), &inner));
        assert!(!installer_owns(None, dir));
        assert!(!installer_owns(Some(""), dir));
    }

    #[test]
    fn a_copy_elsewhere_leaves_the_installers_version_alone() {
        use windows_sys::Win32::Foundation::ERROR_SUCCESS;
        use windows_sys::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_ALL_ACCESS, REG_OPTION_VOLATILE, REG_SZ, RegCloseKey,
            RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegSetValueExW,
        };
        let subkey = format!(r"Software\wavex-test-uninstall-{}", std::process::id());
        let path = wide(&subkey);
        let mut key: HKEY = std::ptr::null_mut();
        let made = unsafe {
            RegCreateKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, std::ptr::null(), REG_OPTION_VOLATILE, KEY_ALL_ACCESS, std::ptr::null(), &mut key, std::ptr::null_mut())
        };
        assert_eq!(made, ERROR_SUCCESS);
        let set = |name: &str, value: &str| {
            let (name, data) = (wide(name), wide(value));
            let status = unsafe { RegSetValueExW(key, name.as_ptr(), 0, REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) };
            assert_eq!(status, ERROR_SUCCESS);
        };
        let installed = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        set("InstallLocation", &format!("{}\\", installed.path().display()));
        set("DisplayVersion", "0.2.139-beta.6");

        refresh_installer_version_at(&subkey, elsewhere.path(), "0.2.140");
        assert_eq!(read_string(key, "DisplayVersion").as_deref(), Some("0.2.139-beta.6"));

        refresh_installer_version_at(&subkey, installed.path(), "0.2.140");
        assert_eq!(read_string(key, "DisplayVersion").as_deref(), Some("0.2.140"));

        let name = wide("InstallLocation");
        assert_eq!(unsafe { RegDeleteValueW(key, name.as_ptr()) }, ERROR_SUCCESS);
        refresh_installer_version_at(&subkey, installed.path(), "0.2.141");
        assert_eq!(read_string(key, "DisplayVersion").as_deref(), Some("0.2.140"));

        unsafe {
            RegCloseKey(key);
            RegDeleteTreeW(HKEY_CURRENT_USER, path.as_ptr());
        }
    }

    #[test]
    fn the_installers_entry_is_named_as_the_setup_script_names_it() {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dist/windows/wavex.iss");
        let text = std::fs::read_to_string(&script).unwrap_or_else(|e| panic!("{}: {e}", script.display()));
        let ids: Vec<&str> = text.lines().filter_map(|line| line.trim().strip_prefix("AppId=")).collect();
        assert_eq!(ids.len(), 1, "one AppId in {}", script.display());
        // Inno Setup writes a literal brace twice.
        let app_id = ids[0].trim().replacen("{{", "{", 1);
        assert_eq!(app_id, INSTALLER_APP_ID, "the installer's AppId and the entry a self-update refreshes");
        assert_eq!(
            uninstall_key(INSTALLER_APP_ID),
            format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{app_id}_is1")
        );
        assert_ne!(EARLIER_APP_ID, INSTALLER_APP_ID);
    }

    #[test]
    fn an_entry_that_is_not_there_is_not_made() {
        use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
        use windows_sys::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, RegOpenKeyExW};
        let subkey = format!(r"Software\wavex-test-uninstall-absent-{}", std::process::id());
        let install = tempfile::tempdir().unwrap();
        refresh_installer_version_at(&subkey, install.path(), "0.2.140");
        let path = wide(&subkey);
        let mut key: HKEY = std::ptr::null_mut();
        let opened = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_QUERY_VALUE, &mut key) };
        assert_eq!(opened, ERROR_FILE_NOT_FOUND);
    }

    #[test]
    fn portable_install_requires_explicit_configuration() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("wavex.exe");
        assert!(!is_managed(&exe));
        std::fs::write(dir.path().join(CONFIG), "{}").unwrap();
        assert!(is_managed(&exe));
        assert!(!is_managed(&dir.path().join("another.exe")));
    }

    #[test]
    fn a_beta_s_version_names_files_and_nothing_else_does() {
        assert!(valid_version("0.2.137"));
        assert!(valid_version("0.2.137-beta.1"));
        for bad in ["", "0.2.", "0.2.137-beta.", "0.2.137-rc.1", r"..\..\evil", "0.2.137-beta.1/x"] {
            assert!(!valid_version(bad), "{bad}");
        }
    }

    #[test]
    fn a_beta_s_files_go_in_by_version_and_old_ones_leave() {
        let install = tempfile::tempdir().unwrap();
        let old = install.path().join(BETA).join("0.2.137-beta.1");
        std::fs::create_dir_all(old.join("ui")).unwrap();
        let stage = tempfile::tempdir().unwrap();
        let staged = stage.path().join("wavex.exe");
        let incoming = stage.path().join(PACKAGE).join(BETA).join("0.2.137-beta.2");
        std::fs::create_dir_all(incoming.join("ui")).unwrap();
        std::fs::write(incoming.join("ui").join("app.luau"), "").unwrap();
        install_version_files(&staged, install.path()).unwrap();
        let new = install.path().join(BETA).join("0.2.137-beta.2");
        assert!(new.join("ui").join("app.luau").is_file());
        assert!(old.is_dir(), "the running version's stays until the next launch");
        remove_version_files(install.path(), Some("0.2.137-beta.2"));
        assert!(!old.exists());
        assert!(new.is_dir());
        let plain = tempfile::tempdir().unwrap();
        install_version_files(&plain.path().join("wavex.exe"), install.path()).unwrap();
        remove_version_files(install.path(), None);
        assert!(!install.path().join(BETA).exists());
    }

    #[test]
    fn a_stable_release_s_files_replace_a_beta_s() {
        let install = tempfile::tempdir().unwrap();
        let beta = version_files(install.path(), "0.2.139-beta.6");
        std::fs::create_dir_all(beta.join("ui")).unwrap();
        let stage = tempfile::tempdir().unwrap();
        let staged = stage.path().join("wavex.exe");
        let incoming = stage.path().join(PACKAGE).join(BETA).join("0.2.139");
        std::fs::create_dir_all(incoming.join("engine")).unwrap();
        std::fs::create_dir_all(incoming.join("ui")).unwrap();
        std::fs::write(incoming.join("engine").join("wavex.exe"), "").unwrap();
        std::fs::write(incoming.join("ui").join("app.luau"), "").unwrap();
        install_version_files(&staged, install.path()).unwrap();
        let stable = version_files(install.path(), "0.2.139");
        assert!(files_complete(&stable));
        remove_version_files(install.path(), Some("0.2.139"));
        assert!(!beta.exists());
        assert!(stable.is_dir());
        let leftover = install.path().join(BETA).join(".0.2.138.removing-1");
        std::fs::create_dir_all(&leftover).unwrap();
        remove_version_files(install.path(), Some("0.2.139"));
        assert!(!leftover.exists());
    }

    #[test]
    fn a_version_in_use_is_kept_whole() {
        let install = tempfile::tempdir().unwrap();
        let running = version_files(install.path(), "0.2.140");
        std::fs::create_dir_all(running.join("engine")).unwrap();
        std::fs::create_dir_all(running.join("ui")).unwrap();
        std::fs::write(running.join("ui").join("app.luau"), "").unwrap();
        let engine = running.join("engine").join("wavex.exe");
        std::fs::write(&engine, "").unwrap();
        let lock = NoDeleteHandle::open(&engine);
        remove_version_files(install.path(), Some("0.2.139"));
        assert!(running.join("ui").join("app.luau").is_file(), "its scripts stay");
        drop(lock);
        remove_version_files(install.path(), Some("0.2.139"));
        assert!(!running.exists());
    }

    #[test]
    fn only_the_old_app_s_github_feed_moves_to_the_edge() {
        let install = tempfile::tempdir().unwrap();
        let config = install.path().join(CONFIG);
        std::fs::write(&config, format!(r#"{{"releases_url":"{GITHUB_LATEST}/"}}"#)).unwrap();
        leave_github_feed(install.path());
        assert!(std::fs::read_to_string(&config).unwrap().contains(EDGE_FEED));
        std::fs::write(&config, r#"{"releases_url":"https://example.com/feed"}"#).unwrap();
        leave_github_feed(install.path());
        assert!(std::fs::read_to_string(&config).unwrap().contains("example.com"));
    }

    #[test]
    fn only_a_managed_install_without_its_files_is_incomplete() {
        let install = tempfile::tempdir().unwrap();
        let exe = install.path().join("wavex.exe");
        assert_eq!(incomplete_install(&exe, "0.2.139"), None);
        std::fs::write(install.path().join(CONFIG), "{}").unwrap();
        assert_eq!(incomplete_install(&exe, "0.2.139").as_deref(), Some(install.path()));
        let files = version_files(install.path(), "0.2.139");
        std::fs::create_dir_all(files.join("ui")).unwrap();
        assert!(incomplete_install(&exe, "0.2.139").is_some());
        std::fs::create_dir_all(files.join("engine")).unwrap();
        std::fs::write(files.join("engine").join("wavex.exe"), "").unwrap();
        assert!(incomplete_install(&exe, "0.2.139").is_some());
        std::fs::write(files.join("ui").join("app.luau"), "").unwrap();
        assert_eq!(incomplete_install(&exe, "0.2.139"), None);
        assert!(incomplete_install(&exe, "0.2.140").is_some());
    }

    #[test]
    fn changed_staging_file_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("wavex.exe");
        std::fs::write(&exe, b"original").unwrap();
        std::fs::write(
            dir.path().join("sha256"),
            format!("{:x}", Sha256::digest(b"original")),
        )
        .unwrap();
        verify(&exe).unwrap();
        std::fs::write(&exe, b"changed").unwrap();
        assert!(verify(&exe).is_err());
    }

    #[test]
    fn failed_swap_after_old_image_moved_restores_the_installation() {
        let install = tempfile::tempdir().unwrap();
        let installed = install.path().join("wavex.exe");
        std::fs::write(&installed, b"old image").unwrap();
        let stage = tempfile::tempdir().unwrap();
        let staged = staged_with(stage.path(), b"new image");

        let incoming = install.path().join(INCOMING);
        std::fs::write(&incoming, b"placeholder").unwrap();
        let lock = NoDeleteHandle::open(&incoming);

        let error = swap_into_place(&staged, &installed).unwrap_err();
        drop(lock);
        assert!(
            error
                .to_string()
                .contains("installing the updated executable"),
            "unexpected error: {error:#}"
        );
        assert_eq!(std::fs::read(&installed).unwrap(), b"old image");
        assert!(!install.path().join(BACKUP).exists());

        swap_into_place(&staged, &installed).unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"new image");
        assert!(!incoming.exists());
        assert!(install.path().join(BACKUP).exists());
    }

    #[test]
    fn a_trial_is_saved_while_the_last_backup_still_runs() {
        let install = tempfile::tempdir().unwrap();
        let installed = install.path().join("wavex.exe");
        let backup = install.path().join(BACKUP);
        let incoming = install.path().join("incoming.exe");
        let ping = Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32/PING.EXE");
        std::fs::copy(ping, &backup).unwrap();
        let mut still_running = std::process::Command::new(&backup)
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::fs::write(&installed, b"old image").unwrap();
        std::fs::write(&incoming, b"new image").unwrap();
        assert!(std::fs::remove_file(&backup).is_err(), "the earlier backup is in use");

        let saved = commit_trial(&incoming, install.path(), "9.9.9");
        let ran_throughout = still_running.try_wait().unwrap().is_none();
        still_running.kill().unwrap();
        still_running.wait().unwrap();
        saved.unwrap();
        assert!(ran_throughout);
        assert_eq!(std::fs::read(&installed).unwrap(), b"new image");
        assert_eq!(std::fs::read(&backup).unwrap(), b"old image");

        remove_backups(install.path());
        let left: Vec<_> = std::fs::read_dir(install.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(BACKUP))
            .collect();
        assert_eq!(left, [] as [String; 0]);
    }

    #[test]
    fn a_trial_waits_for_a_scanner_to_let_go_of_the_executable() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let install = tempfile::tempdir().unwrap();
        let installed = install.path().join("wavex.exe");
        let incoming = install.path().join("incoming.exe");
        std::fs::write(&installed, b"old image").unwrap();
        std::fs::write(&incoming, b"new image").unwrap();
        let scanner =
            std::fs::OpenOptions::new().read(true).share_mode(1).open(&installed).unwrap();
        assert!(std::fs::rename(&installed, install.path().join("elsewhere")).is_err());
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            drop(scanner);
        });
        commit_trial(&incoming, install.path(), "9.9.9").unwrap();
        release.join().unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"new image");
    }

    #[test]
    fn corrupt_copy_is_rejected_before_the_installation_moves() {
        let install = tempfile::tempdir().unwrap();
        let installed = install.path().join("wavex.exe");
        std::fs::write(&installed, b"old image").unwrap();
        let stage = tempfile::tempdir().unwrap();
        let staged = staged_with(stage.path(), b"new image");
        std::fs::write(&staged, b"tampered").unwrap();

        let error = swap_into_place(&staged, &installed).unwrap_err();
        assert!(
            error.to_string().contains("copying the staged update"),
            "unexpected error: {error:#}"
        );
        assert_eq!(std::fs::read(&installed).unwrap(), b"old image");
        assert!(!install.path().join(BACKUP).exists());
    }

    #[test]
    fn backup_recovers_a_missing_installation_and_clears_when_intact() {
        let install = tempfile::tempdir().unwrap();
        let installed = install.path().join("wavex.exe");
        let backup = install.path().join(BACKUP);
        std::fs::write(&backup, b"survivor").unwrap();

        recover_from_backup(&installed).unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"survivor");
        assert!(!backup.exists());

        std::fs::write(&backup, b"stale").unwrap();
        recover_from_backup(&installed).unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"survivor");
        assert!(!backup.exists());
    }

    #[tokio::test]
    async fn missing_checksum_is_rejected_before_download() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = super::super::Manifest {
            version: "1.2.3".into(),
            ..Default::default()
        };
        assert!(
            stage("http://127.0.0.1:1", &manifest, dir.path())
                .await
                .unwrap_err()
                .to_string()
                .contains("checksum")
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn corrupt_download_preserves_install_and_removes_staging() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut request = [0u8; 4096];
            let _ = socket.read(&mut request).unwrap();
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\ncorrupt",
                )
                .unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let installed = dir.path().join("wavex.exe");
        std::fs::write(&installed, b"existing installation").unwrap();
        let manifest = super::super::Manifest {
            version: "1.2.3".into(),
            files: [(
                artifact("1.2.3"),
                super::super::FileMeta {
                    sha256: Some(format!("{:x}", Sha256::digest(b"expected"))),
                },
            )]
            .into(),
            ..Default::default()
        };
        let error = stage(&base, &manifest, dir.path()).await.unwrap_err();
        server.join().unwrap();
        assert!(error.to_string().contains("checksum mismatch"));
        assert_eq!(std::fs::read(&installed).unwrap(), b"existing installation");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
