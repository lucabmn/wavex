use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde::{Deserialize, Serialize};

use crate::EngineError;
use crate::http_error::describe_http_error;

pub const SESSION_FILE: &str = "cloud-session.json";

mod agent;
pub use agent::{AgentSession, agent_session, session_machine};
pub(crate) use agent::load_machine;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSession {
    pub account: String,
    pub chat_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

impl CloudSession {
    fn from_vars(var: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let get = |name: &str| {
            var(name)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        Some(Self {
            account: get("WAVEX_CLOUD_ACCOUNT")?,
            chat_id: get("WAVEX_CLOUD_CHAT")?,
            repo: get("WAVEX_CLOUD_REPO"),
            path: get("WAVEX_CLOUD_PATH"),
            branch: get("WAVEX_CLOUD_BRANCH"),
        })
    }

    pub fn resolve(data_dir: &Path) -> Option<Self> {
        Self::resolve_with(data_dir, |name| std::env::var(name).ok())
    }

    pub fn resolve_with(data_dir: &Path, var: impl Fn(&str) -> Option<String>) -> Option<Self> {
        if var("WAVEX_CLOUD_AGENT").is_some_and(|id| !id.is_empty()) {
            return None;
        }
        let file = data_dir.join(SESSION_FILE);
        if let Some(session) = Self::from_vars(var) {
            match serde_json::to_vec_pretty(&session) {
                Ok(bytes) => {
                    if let Err(err) = write_private_atomic(&file, &bytes) {
                        tracing::warn!(error = %err, "runner: could not persist the Cloud session");
                    }
                }
                Err(err) => {
                    tracing::warn!(error = %err, "runner: could not encode the Cloud session")
                }
            }
            return Some(session);
        }
        let raw = std::fs::read(&file).ok()?;
        serde_json::from_slice(&raw).ok()
    }

    pub fn session_branch(&self) -> String {
        let short: String = self
            .chat_id
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(12)
            .collect();
        format!("wavex/cloud-{short}")
    }

    pub fn github_repo(&self) -> Option<String> {
        github_full_name(self.repo.as_deref()?)
    }
}

pub fn github_full_name(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("http://github.com/"))
        .or_else(|| url.strip_prefix("git@github.com:"))
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))?;
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let (owner, name) = rest.split_once('/')?;
    let valid = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    (valid(owner) && valid(name)).then(|| format!("{owner}/{name}"))
}

static SESSION: std::sync::OnceLock<Option<CloudSession>> = std::sync::OnceLock::new();

pub fn session() -> Option<&'static CloudSession> {
    SESSION.get().and_then(Option::as_ref)
}

pub fn set_session(session: Option<CloudSession>) {
    let _ = SESSION.set(session);
}

pub async fn prepare_checkout(
    session: &CloudSession,
    credentials: Option<&crate::credentials::CredentialBroker>,
) -> Result<(), EngineError> {
    prepare_checkout_with(session, credentials, Duration::from_secs(2)).await
}

async fn prepare_checkout_with(
    session: &CloudSession,
    credentials: Option<&crate::credentials::CredentialBroker>,
    retry_base: Duration,
) -> Result<(), EngineError> {
    struct Finished;
    impl Drop for Finished {
        fn drop(&mut self) {
            finish_setup();
        }
    }
    let _finished = Finished;
    let (Some(repo), Some(path)) = (session.repo.as_deref(), session.path.as_deref()) else {
        return Ok(());
    };
    let path = Path::new(path);
    if path.join(".git").exists() {
        record_setup("wake", "Woke the machine".into());
        if let Some(version) = crate::wake_trace::updated_to() {
            record_setup("update", format!("Updated Wavex to {version}"));
        }
        return Ok(());
    }
    record_setup("start", "Started a machine".into());
    let full_name = github_full_name(repo).unwrap_or_else(|| repo.to_string());
    let clone_command = format!(
        "git clone --filter=blob:none{} {repo} {}",
        session
            .branch
            .as_deref()
            .map(|b| format!(" --branch {b}"))
            .unwrap_or_default(),
        path.display()
    );
    let clone_step = begin_step("clone", format!("Cloning {full_name}"), Some(clone_command));
    let clone_started = std::time::Instant::now();
    let no_credentials = match credentials {
        Some(broker) => broker.ensure_git_credentials().await.err(),
        None => None,
    };
    if let Some(parent) = path.parent() {
        if let Err(err) = std::fs::create_dir_all(parent) {
            finish_step(
                clone_step,
                format!("Couldn't clone {full_name}"),
                Some(err.to_string()),
                false,
            );
            return Err(err.into());
        }
    }
    let mut delay = retry_base;
    let mut last = String::new();
    for attempt in 1..=4 {
        let mut clone = tokio::process::Command::new("git");
        clone.args(["clone", "--filter=blob:none", "--progress"]);
        if let Some(branch) = session.branch.as_deref() {
            clone.args(["--branch", branch]);
        }
        clone.arg("--").arg(repo).arg(path);
        clone.env("GIT_TERMINAL_PROMPT", "0").kill_on_drop(true);
        match run_clone(clone, clone_step, &full_name).await {
            Ok(()) => {
                last.clear();
                break;
            }
            Err(error) => last = error,
        }
        let _ = std::fs::remove_dir_all(path);
        tracing::warn!(attempt, error = %last, "runner: cloning the session's repository failed");
        if attempt < 4 {
            tokio::time::sleep(delay).await;
            delay *= 2;
        }
    }
    if !last.is_empty() {
        let github = no_credentials
            .map(|reason| format!(" (no GitHub access: {reason})"))
            .unwrap_or_default();
        let message = format!("couldn't clone {repo}: {last}{github}");
        finish_step(
            clone_step,
            format!("Couldn't clone {full_name}"),
            Some(message.clone()),
            false,
        );
        return Err(EngineError::Other(message));
    }
    finish_step(
        clone_step,
        format!("Cloned {full_name}"),
        Some(format!("in {}", format_wait(clone_started.elapsed()))),
        true,
    );
    let branch = session.session_branch();
    let pushed = pushed_session_branch(path, &branch).await;
    let branch_step = begin_step(
        "branch",
        format!("Checking out {branch}"),
        Some(match &pushed {
            Some(pushed) => format!("git checkout -B {branch} {pushed}"),
            None => format!("git checkout -B {branch}"),
        }),
    );
    let checkout = tokio::process::Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["checkout", "-B", &branch])
        .args(pushed.as_deref())
        .kill_on_drop(true)
        .output()
        .await;
    match checkout {
        Ok(out) if out.status.success() => {
            finish_step(branch_step, format!("Checked out {branch}"), None, true);
        }
        failed => {
            let error = match failed {
                Ok(out) => String::from_utf8_lossy(&out.stderr).trim().to_string(),
                Err(err) => err.to_string(),
            };
            tracing::warn!(branch, error = %error,
                "runner: couldn't create the session branch; staying on the default branch");
            finish_step(
                branch_step,
                format!("Couldn't check out {branch}"),
                Some(error),
                false,
            );
        }
    }
    tracing::info!(repo, path = %path.display(), branch, "runner: session checkout ready");
    Ok(())
}

async fn pushed_session_branch(path: &Path, branch: &str) -> Option<String> {
    let remote = format!("origin/{branch}");
    let found = tokio::process::Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["rev-parse", "--verify", "--quiet"])
        .arg(format!("refs/remotes/{remote}"))
        .kill_on_drop(true)
        .output()
        .await;
    found
        .is_ok_and(|out| out.status.success())
        .then_some(remote)
}

async fn run_clone(
    mut clone: tokio::process::Command,
    index: usize,
    full_name: &str,
) -> Result<(), String> {
    use tokio::io::AsyncReadExt;
    let mut child = clone
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|err| err.to_string())?;
    let mut stderr = child.stderr.take().ok_or("git's output is unreadable")?;
    let mut said = String::new();
    let mut line = Vec::new();
    let mut shown: Option<(String, std::time::Instant)> = None;
    let mut chunk = [0u8; 4096];
    loop {
        let n = stderr.read(&mut chunk).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        for &byte in &chunk[..n] {
            if byte != b'\r' && byte != b'\n' {
                line.push(byte);
                continue;
            }
            let text = String::from_utf8_lossy(&line).trim().to_string();
            line.clear();
            match clone_progress(&text) {
                Some(progress) => {
                    let due = shown.as_ref().is_none_or(|(last, at)| {
                        *last != progress && at.elapsed() >= Duration::from_secs(1)
                    });
                    if due {
                        progress_step(index, format!("Cloning {full_name} — {progress}"));
                        shown = Some((progress, std::time::Instant::now()));
                    }
                }
                None if !text.is_empty() && !text.starts_with("remote:") => {
                    said.push_str(&text);
                    said.push('\n');
                }
                None => {}
            }
        }
    }
    said.push_str(String::from_utf8_lossy(&line).trim());
    match child.wait().await {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(match said.trim() {
            "" => format!("git exited with {status}"),
            said => said.to_string(),
        }),
        Err(err) => Err(err.to_string()),
    }
}

fn clone_progress(line: &str) -> Option<String> {
    let percent = |rest: &str| {
        rest.split_whitespace()
            .find(|word| word.ends_with('%'))
            .map(str::to_owned)
    };
    if let Some(rest) = line.strip_prefix("Receiving objects:") {
        let percent = percent(rest)?;
        let size = rest
            .split(", ")
            .nth(1)
            .and_then(|part| part.split(" | ").next())
            .map(str::trim)
            .filter(|size| size.ends_with("iB"));
        return Some(match size {
            Some(size) => format!("downloading, {percent} ({size})"),
            None => format!("downloading, {percent}"),
        });
    }
    if let Some(rest) = line.strip_prefix("Resolving deltas:") {
        return Some(format!("unpacking, {}", percent(rest)?));
    }
    if let Some(rest) = line.strip_prefix("Updating files:") {
        return Some(format!("writing files, {}", percent(rest)?));
    }
    None
}

fn progress_step(index: usize, name: String) {
    update_setup(|setup| {
        if let Some(step) = setup.steps.get_mut(index)
            && step.running
        {
            step.name = name;
        }
    });
}

struct SetupStep {
    step: &'static str,
    name: String,
    command: Option<String>,
    output: Option<String>,
    ok: bool,
    running: bool,
}

#[derive(Default)]
struct SetupState {
    active: bool,
    steps: Vec<SetupStep>,
    done: bool,
    shown: bool,
}

static SETUP: Mutex<SetupState> = Mutex::new(SetupState {
    active: false,
    steps: Vec::new(),
    done: false,
    shown: false,
});
static SETUP_CHANGED: std::sync::OnceLock<tokio::sync::watch::Sender<u64>> =
    std::sync::OnceLock::new();

fn setup_changed() -> &'static tokio::sync::watch::Sender<u64> {
    SETUP_CHANGED.get_or_init(|| tokio::sync::watch::channel(0).0)
}

fn update_setup<T>(change: impl FnOnce(&mut SetupState) -> T) -> T {
    let out = change(&mut SETUP.lock().unwrap_or_else(PoisonError::into_inner));
    setup_changed().send_modify(|n| *n = n.wrapping_add(1));
    out
}

pub fn begin_setup() {
    update_setup(|setup| {
        *setup = SetupState {
            active: true,
            ..SetupState::default()
        };
    });
}

fn begin_step(step: &'static str, name: String, command: Option<String>) -> usize {
    update_setup(|setup| {
        setup.steps.push(SetupStep {
            step,
            name,
            command,
            output: None,
            ok: true,
            running: true,
        });
        setup.steps.len() - 1
    })
}

fn finish_step(index: usize, name: String, output: Option<String>, ok: bool) {
    update_setup(|setup| {
        if let Some(step) = setup.steps.get_mut(index) {
            step.name = name;
            step.output = output;
            step.ok = ok;
            step.running = false;
        }
    });
}

fn record_setup(step: &'static str, name: String) {
    let index = begin_step(step, name.clone(), None);
    finish_step(index, name, None, true);
}

fn finish_setup() {
    update_setup(|setup| setup.done = true);
}

pub fn setup_pending() -> bool {
    let setup = SETUP.lock().unwrap_or_else(PoisonError::into_inner);
    setup.active && !setup.shown
}

pub fn watch_setup() -> tokio::sync::watch::Receiver<u64> {
    setup_changed().subscribe()
}

pub fn mark_setup_shown() {
    update_setup(|setup| setup.shown = true);
}

pub fn setup_snapshot(
    scope: &str,
    waited: Option<Duration>,
) -> (Vec<wavex_doc::MessagePart>, bool) {
    let setup = SETUP.lock().unwrap_or_else(PoisonError::into_inner);
    (setup_parts(scope, &setup.steps, waited), setup.done)
}

fn setup_parts(
    scope: &str,
    steps: &[SetupStep],
    waited: Option<Duration>,
) -> Vec<wavex_doc::MessagePart> {
    steps
        .iter()
        .map(|step| {
            let mut input = serde_json::json!({ wavex_proto::CLOUD_SETUP_KEY: step.step });
            if let Some(command) = &step.command {
                input["command"] = serde_json::Value::String(command.clone());
            }
            let output = match (step.step, waited) {
                ("start" | "wake", Some(waited)) => {
                    Some(format!("ready after {}", format_wait(waited)))
                }
                _ => step.output.clone(),
            };
            let slot = match step.step {
                "start" | "wake" => "machine",
                other => other,
            };
            wavex_doc::MessagePart::Tool {
                id: wavex_proto::cloud_setup_part_id(scope, slot),
                call: wavex_proto::ToolCall::Unknown {
                    name: step.name.clone(),
                    input: Some(input),
                },
                is_error: !step.ok,
                resolved: !step.running,
                output,
                diff: None,
                output_ref: None,
                output_bytes: None,
                diff_ref: None,
                diff_stats: None,
                subagent_ref: None,
                subagent_status: None,
                subagent_tail: None,
                preview_paths: Vec::new(),
                exit_code: None,
                output_truncated: false,
                output_lines: None,
                review: None,
                chats: Vec::new(),
                privacy_suppressed: false,
                execution_key: None,
            }
        })
        .collect()
}

fn format_wait(waited: Duration) -> String {
    let secs = waited.as_secs();
    if secs >= 60 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else {
        format!("{:.1}s", waited.as_secs_f64())
    }
}

pub const RUNNER_FILE: &str = "runner.json";
pub const RUNNER_KEY_FILE: &str = "runner-key";
pub const ENROLL_ENV: &str = "WAVEX_RUNNER_ENROLL";
pub const PLATFORM_ENV: &str = "WAVEX_DEVICE_PLATFORM";
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(60);
pub const CLOUD_BOOT_SETTLE: Duration = Duration::from_secs(120);
pub const HEARTBEAT_BUSY_INTERVAL: Duration = Duration::from_secs(15);
const HEARTBEAT_LOOK: Duration = Duration::from_secs(2);

const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
const ENROLL_RETRY_BASE: Duration = Duration::from_secs(1);
const ENROLL_RETRY_CAP: Duration = Duration::from_secs(60);
const TOKEN_DOMAIN: &str = "wavex-runner-token";
const GRANT_DOMAIN: &str = "wavex-vault-grant";

pub fn device_platform() -> String {
    if agent_session().is_some() {
        return wavex_proto::CLOUD_PLATFORM.to_owned();
    }
    platform_from(std::env::var(PLATFORM_ENV).ok())
}

fn platform_from(value: Option<String>) -> String {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| std::env::consts::OS.to_string())
}

pub fn is_cloud_platform() -> bool {
    device_platform() == wavex_proto::CLOUD_PLATFORM
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunnerConfig {
    pub org_id: String,
    pub user_id: String,
    pub device_id: String,
    pub edge_url: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct EnrollCode {
    pub org_id: String,
    pub user_id: String,
    pub device_id: String,
    code: String,
}

impl std::fmt::Debug for EnrollCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EnrollCode")
            .field("org_id", &self.org_id)
            .field("user_id", &self.user_id)
            .field("device_id", &self.device_id)
            .field("code", &"<redacted>")
            .finish()
    }
}

impl EnrollCode {
    pub fn parse(raw: &str) -> Result<Self, EngineError> {
        let mut parts = raw.trim().splitn(4, '.');
        let mut next = || parts.next().map(str::trim).filter(|s| !s.is_empty());
        match (next(), next(), next(), next()) {
            (Some(org_id), Some(user_id), Some(device_id), Some(code)) => Ok(Self {
                org_id: org_id.into(),
                user_id: user_id.into(),
                device_id: device_id.into(),
                code: code.into(),
            }),
            _ => Err(EngineError::Other(format!(
                "{ENROLL_ENV} must be {{orgId}}.{{userId}}.{{deviceId}}.{{code}}"
            ))),
        }
    }
}

pub struct RunnerIdentity {
    config: RunnerConfig,
    key: Ed25519KeyPair,
    last_ts: Mutex<i64>,
    grant_lock: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for RunnerIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunnerIdentity")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenRequest {
    pub org_id: String,
    pub user_id: String,
    pub device_id: String,
    pub ts: i64,
    pub sig: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrantRequest {
    pub supports_claude_base_url: bool,
    pub provider: String,
    pub device_id: String,
    pub ts: i64,
    pub sig: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub force_refresh: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
}

impl RunnerIdentity {
    pub fn load(data_dir: &Path) -> Result<Option<Self>, EngineError> {
        let path = data_dir.join(RUNNER_FILE);
        let raw = match std::fs::read(&path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let config: RunnerConfig = serde_json::from_slice(&raw).map_err(|err| {
            EngineError::Other(format!("invalid runner identity {}: {err}", path.display()))
        })?;
        let key_path = data_dir.join(RUNNER_KEY_FILE);
        let pkcs8 = std::fs::read(&key_path).map_err(|err| {
            EngineError::Other(format!(
                "runner key {} is unreadable ({err}); this Cloud device must be re-provisioned",
                key_path.display()
            ))
        })?;
        Self::from_parts(config, &pkcs8).map(Some)
    }

    fn from_parts(config: RunnerConfig, pkcs8: &[u8]) -> Result<Self, EngineError> {
        let key = Ed25519KeyPair::from_pkcs8(pkcs8)
            .map_err(|err| EngineError::Other(format!("invalid runner key: {err}")))?;
        Ok(Self {
            config,
            key,
            last_ts: Mutex::new(0),
            grant_lock: tokio::sync::Mutex::new(()),
        })
    }

    #[cfg(test)]
    pub(crate) fn generate_for_test(
        org_id: &str,
        user_id: &str,
        device_id: &str,
        edge_url: &str,
    ) -> Self {
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        Self::from_parts(
            RunnerConfig {
                org_id: org_id.into(),
                user_id: user_id.into(),
                device_id: device_id.into(),
                edge_url: edge_url.into(),
            },
            pkcs8.as_ref(),
        )
        .unwrap()
    }

    pub fn config(&self) -> &RunnerConfig {
        &self.config
    }

    pub fn org_id(&self) -> &str {
        &self.config.org_id
    }

    pub fn user_id(&self) -> &str {
        &self.config.user_id
    }

    pub fn device_id(&self) -> &str {
        &self.config.device_id
    }

    /// A person's server or a team's device: a computer of its own, with
    /// none of what a Cloud machine is handed or reports.
    pub fn is_server(&self) -> bool {
        wavex_proto::is_enrolled_computer(&self.config.device_id)
    }

    /// The team this computer was enrolled for, when it is a team's device
    /// and not a person's (see `crate::team_device`).
    pub fn team(&self) -> Option<crate::team_device::TeamDevice> {
        crate::team_device::TeamDevice::of(&self.config.device_id, &self.config.org_id, &self.config.user_id)
    }

    pub fn edge_url(&self) -> &str {
        self.config.edge_url.trim_end_matches('/')
    }

    pub fn public_key(&self) -> String {
        B64URL.encode(self.key.public_key().as_ref())
    }

    pub async fn lock_grant(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.grant_lock.lock().await
    }

    pub fn next_ts(&self) -> i64 {
        self.next_ts_at(crate::now_ms())
    }

    pub(crate) fn next_ts_at(&self, now: i64) -> i64 {
        let mut last = self.last_ts.lock().unwrap_or_else(PoisonError::into_inner);
        let ts = now.max(*last + 1);
        *last = ts;
        ts
    }

    pub fn sign(&self, message: &str) -> String {
        B64URL.encode(self.key.sign(message.as_bytes()).as_ref())
    }

    pub fn token_message(org_id: &str, user_id: &str, device_id: &str, ts: i64) -> String {
        format!("{TOKEN_DOMAIN}\n{org_id}\n{user_id}\n{device_id}\n{ts}")
    }

    pub fn grant_message(user_id: &str, device_id: &str, provider: &str, ts: i64) -> String {
        format!("{GRANT_DOMAIN}\n{user_id}\n{device_id}\n{provider}\n{ts}")
    }

    pub fn token_request(&self) -> TokenRequest {
        let ts = self.next_ts();
        let message = Self::token_message(self.org_id(), self.user_id(), self.device_id(), ts);
        TokenRequest {
            org_id: self.org_id().into(),
            user_id: self.user_id().into(),
            device_id: self.device_id().into(),
            ts,
            sig: self.sign(&message),
        }
    }

    pub fn grant_request(&self, provider: &str, repo: Option<&str>) -> GrantRequest {
        self.grant_request_with_refresh(provider, repo, false, None)
    }

    pub fn grant_request_with_refresh(
        &self,
        provider: &str,
        repo: Option<&str>,
        force_refresh: bool,
        expected_slot: Option<&str>,
    ) -> GrantRequest {
        let ts = self.next_ts();
        let subject = match (force_refresh, expected_slot) {
            (true, Some(slot)) => format!("{provider}:refresh:{slot}"),
            (true, None) => format!("{provider}:refresh"),
            (false, Some(slot)) => format!("{provider}:slot:{slot}"),
            (false, None) => provider.to_owned(),
        };
        let message = Self::grant_message(self.user_id(), self.device_id(), &subject, ts);
        GrantRequest {
            supports_claude_base_url: true,
            provider: provider.into(),
            device_id: self.device_id().into(),
            ts,
            sig: self.sign(&message),
            repo: repo.map(str::to_owned),
            force_refresh: force_refresh.then_some(true),
            slot: expected_slot.map(str::to_owned),
        }
    }

    pub fn grants_request(&self, providers: &[&str]) -> GrantsRequest {
        let mut providers: Vec<String> = providers.iter().map(|p| (*p).to_owned()).collect();
        providers.sort();
        providers.dedup();
        let ts = self.next_ts();
        let message =
            Self::grant_message(self.user_id(), self.device_id(), &providers.join(","), ts);
        GrantsRequest {
            supports_claude_base_url: true,
            providers,
            device_id: self.device_id().into(),
            ts,
            sig: self.sign(&message),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrantsRequest {
    pub supports_claude_base_url: bool,
    pub providers: Vec<String>,
    pub device_id: String,
    pub ts: i64,
    pub sig: String,
}

pub(crate) fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .user_agent(concat!("wavex/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

pub async fn bootstrap(
    data_dir: &Path,
    edge_url: &str,
) -> Result<Option<RunnerIdentity>, EngineError> {
    let enroll = std::env::var(ENROLL_ENV)
        .ok()
        .filter(|value| !value.trim().is_empty());
    bootstrap_with(
        data_dir,
        edge_url,
        enroll.as_deref(),
        &http_client(),
        &crate::credentials::BrokerConfig::detect(data_dir),
    )
    .await
}

pub async fn bootstrap_with(
    data_dir: &Path,
    edge_url: &str,
    enroll: Option<&str>,
    http: &reqwest::Client,
    credentials: &crate::credentials::BrokerConfig,
) -> Result<Option<RunnerIdentity>, EngineError> {
    let persisted = RunnerIdentity::load(data_dir);
    let code = match enroll.map(EnrollCode::parse) {
        None => None,
        Some(Ok(code)) => Some(code),
        Some(Err(err)) if matches!(persisted, Ok(Some(_))) => {
            tracing::warn!(error = %err, "runner: ignoring a malformed {ENROLL_ENV}");
            None
        }
        Some(Err(err)) => return Err(err),
    };
    match (persisted, code) {
        (Ok(Some(identity)), Some(code)) if identity.device_id() == code.device_id => {
            tracing::info!(device = %identity.device_id(),
                "runner: already enrolled as this device; ignoring {ENROLL_ENV}");
            ensure_device_id(data_dir, identity.device_id())?;
            Ok(Some(identity))
        }
        (Ok(Some(identity)), None) => {
            ensure_device_id(data_dir, identity.device_id())?;
            Ok(Some(identity))
        }
        (Ok(None), None) => Ok(None),
        (Err(err), None) => Err(err),
        (persisted, Some(code)) => {
            if let Ok(Some(old)) = &persisted
                && (wavex_proto::is_cloud_agent_device(old.device_id())
                    || wavex_proto::is_cloud_agent_device(&code.device_id))
            {
                return Err(EngineError::Other("A Cloud agent can't reuse another machine's volume".into()));
            }
            // A team's device never starts from a data folder that is a
            // person's: see `crate::team_device`. A device of the same
            // team enrolled anew keeps what its agents kept.
            if let Some(team) = crate::team_device::TeamDevice::of(&code.device_id, &code.org_id, &code.user_id) {
                let the_teams_already = matches!(&persisted, Ok(Some(old)) if old.team().as_ref() == Some(&team));
                crate::team_device::refuse_somebody_elses(data_dir, team.org(), the_teams_already)?;
                crate::team_device::bring_team_folders_back(data_dir, team.org());
            }
            if let Ok(Some(old)) = &persisted {
                tracing::warn!(previous = %old.device_id(), device = %code.device_id,
                    "runner: this disk carries another Cloud device's identity; \
                     discarding it and enrolling as the new device");
            }
            discard_identity(data_dir, credentials);
            enroll_with_retry(data_dir, edge_url, &code, http)
                .await
                .map(Some)
        }
    }
}

/// What the edge answers a server's short code with.
#[derive(Debug, Deserialize)]
struct Claimed {
    enroll: String,
}

/// How long a server waits on the edge while it is being added.
const CLAIM_LIMIT: Duration = Duration::from_secs(45);

/// Adds this computer to a person's account as their server: trades the
/// short `code` they were shown in Wavex for an enrollment and enrolls with
/// a key made here (`wavex login --code`). The next engine start runs as
/// that server. A computer that is already someone's device is left as it
/// is.
pub async fn claim_server(data_dir: &Path, edge_url: &str, code: &str) -> Result<RunnerIdentity, EngineError> {
    claim_server_with(data_dir, edge_url, code, &http_client()).await
}

pub async fn claim_server_with(
    data_dir: &Path,
    edge_url: &str,
    code: &str,
    http: &reqwest::Client,
) -> Result<RunnerIdentity, EngineError> {
    if let Some(identity) = RunnerIdentity::load(data_dir)? {
        return Err(EngineError::Other(format!(
            "this computer is already enrolled as {}; run `wavex logout` first to add it anew",
            identity.device_id()
        )));
    }
    let edge = edge_url.trim_end_matches('/');
    let res = http
        .post(format!("{edge}/runner/claim"))
        .json(&serde_json::json!({ "code": code.trim() }))
        .send()
        .await
        .map_err(|err| EngineError::Other(format!("couldn't reach {edge}: {}", describe_http_error(err))))?;
    if !res.status().is_success() {
        let status = res.status().as_u16();
        let body = EdgeErrorBody::read(res).await;
        return Err(EngineError::Other(if body.message.is_empty() {
            format!("the code was refused ({status}): {}", body.describe())
        } else {
            body.message
        }));
    }
    let claimed: Claimed = res
        .json()
        .await
        .map_err(|err| EngineError::Other(format!("unreadable answer to the code: {err}")))?;
    let enroll = EnrollCode::parse(&claimed.enroll)?;
    if !enroll.device_id.starts_with(wavex_proto::SERVER_DEVICE_PREFIX) {
        return Err(EngineError::Other("the code is not for a server".into()));
    }
    std::fs::create_dir_all(data_dir)?;
    match tokio::time::timeout(CLAIM_LIMIT, enroll_with_retry(data_dir, edge, &enroll, http)).await {
        Ok(enrolled) => enrolled,
        Err(_) => {
            // The key made for it is no one's now; the computer's own id stays.
            let _ = std::fs::remove_file(data_dir.join(RUNNER_KEY_FILE));
            Err(EngineError::Other(format!(
                "couldn't finish with {edge} in time; the code is spent, so remove this server in Wavex and add it again"
            )))
        }
    }
}

/// Whether `raw` reads as what the edge hands a team admin for a new
/// device of the team (`{org}.team-{org}.tdev-….{code}`), and not as the
/// short code of a person's server.
pub fn is_team_enrollment(raw: &str) -> bool {
    EnrollCode::parse(raw).is_ok_and(|enroll| {
        crate::team_device::TeamDevice::of(&enroll.device_id, &enroll.org_id, &enroll.user_id).is_some()
    })
}

/// Makes this computer a device of the team `enroll` was issued for (`wavex
/// login --code` with what Wavex showed a team admin): enrolls with a key
/// made here. The next engine start, and every one after it, runs as that
/// device. A computer that is already someone's device is left as it is.
pub async fn enroll_team_device(data_dir: &Path, edge_url: &str, enroll: &str) -> Result<RunnerIdentity, EngineError> {
    enroll_team_device_with(data_dir, edge_url, enroll, &http_client()).await
}

pub async fn enroll_team_device_with(
    data_dir: &Path,
    edge_url: &str,
    enroll: &str,
    http: &reqwest::Client,
) -> Result<RunnerIdentity, EngineError> {
    if let Some(identity) = RunnerIdentity::load(data_dir)? {
        return Err(EngineError::Other(format!(
            "this computer is already enrolled as {}; run `wavex logout` first to add it anew",
            identity.device_id()
        )));
    }
    let enroll = EnrollCode::parse(enroll)?;
    let Some(team) = crate::team_device::TeamDevice::of(&enroll.device_id, &enroll.org_id, &enroll.user_id) else {
        return Err(EngineError::Other("that enrollment is not for a team's device".into()));
    };
    // Before anything is asked of the edge or written here: a data folder
    // that is a person's stays theirs, and the enrollment stays unused.
    crate::team_device::refuse_somebody_elses(data_dir, team.org(), false)?;
    std::fs::create_dir_all(data_dir)?;
    let edge = edge_url.trim_end_matches('/');
    let enrolled = match tokio::time::timeout(CLAIM_LIMIT, enroll_with_retry(data_dir, edge, &enroll, http)).await {
        Ok(enrolled) => enrolled,
        Err(_) => Err(EngineError::Other(format!(
            "couldn't finish with {edge} in time; an enrollment is good once and for a few minutes, so remove this device in Wavex and add it again"
        ))),
    };
    if enrolled.is_err() {
        // The key made for it is no one's now; the computer's own id stays.
        let _ = std::fs::remove_file(data_dir.join(RUNNER_KEY_FILE));
    } else {
        // What the team's agents kept here when it was the team's before.
        crate::team_device::bring_team_folders_back(data_dir, team.org());
    }
    enrolled
}

/// Takes this computer out of the team `org`: what `wavex logout` does on
/// a team's device. The folders the team's agents kept are put aside first
/// (see `crate::team_device`), and the computer stays the team's when that
/// fails, so that nobody who uses it next finds them under an agent of
/// their own. Returns where they went, when there were any.
pub fn forget_team_device(data_dir: &Path, org: &str) -> Result<Option<std::path::PathBuf>, EngineError> {
    let aside = crate::team_device::put_team_folders_aside(data_dir, org).map_err(|error| {
        EngineError::Other(format!(
            "the folders of the team's agents couldn't be put aside ({error}), so this computer was left as the \
             team's device. Close what has a file open under {} and run `wavex logout` again",
            data_dir.join(wavex_proto::AGENT_WORKSPACES_DIR).display()
        ))
    })?;
    forget_server(data_dir);
    Ok(aside)
}

/// Takes this computer's enrollment as a server away from it: what `wavex
/// logout` does there. Its key goes on being good at the edge until the
/// person removes the server in Wavex. The logins found on the computer are
/// its own and stay.
pub fn forget_server(data_dir: &Path) {
    for name in [RUNNER_FILE, RUNNER_KEY_FILE, "device-id"] {
        match std::fs::remove_file(data_dir.join(name)) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => tracing::warn!(file = name, error = %err, "runner: forgetting this server failed"),
        }
    }
}

fn discard_identity(data_dir: &Path, credentials: &crate::credentials::BrokerConfig) {
    for name in [RUNNER_FILE, RUNNER_KEY_FILE, SESSION_FILE] {
        match std::fs::remove_file(data_dir.join(name)) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => tracing::warn!(file = name, error = %err, "runner: discard failed"),
        }
    }
    crate::credentials::discard_managed_credentials(credentials);
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct EdgeErrorBody {
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub message: String,
}

impl EdgeErrorBody {
    pub(crate) async fn read(res: reqwest::Response) -> Self {
        res.json::<Self>().await.unwrap_or_default()
    }

    pub(crate) fn describe(&self) -> String {
        match (self.error.is_empty(), self.message.is_empty()) {
            (true, true) => "no detail".into(),
            (false, true) => self.error.clone(),
            (true, false) => self.message.clone(),
            (false, false) => format!("{}: {}", self.error, self.message),
        }
    }
}

async fn enroll_with_retry(
    data_dir: &Path,
    edge_url: &str,
    code: &EnrollCode,
    http: &reqwest::Client,
) -> Result<RunnerIdentity, EngineError> {
    std::fs::create_dir_all(data_dir)?;
    let pkcs8 = generate_key(data_dir)?;
    let key = Ed25519KeyPair::from_pkcs8(&pkcs8)
        .map_err(|err| EngineError::Other(format!("invalid runner key: {err}")))?;
    let edge = edge_url.trim_end_matches('/');
    let url = format!("{edge}/runner/enroll");
    let body = serde_json::json!({
        "orgId": code.org_id,
        "userId": code.user_id,
        "deviceId": code.device_id,
        "code": code.code,
        "publicKey": B64URL.encode(key.public_key().as_ref()),
    });
    tracing::info!(device = %code.device_id, org = %code.org_id, %edge, "runner: enrolling this Cloud device");
    let mut delay = ENROLL_RETRY_BASE;
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        match http.post(&url).json(&body).send().await {
            Ok(res) if res.status().is_success() => break,
            Ok(res) => {
                let status = res.status().as_u16();
                let detail = EdgeErrorBody::read(res).await.describe();
                if (400..500).contains(&status) && !matches!(status, 408 | 429) {
                    tracing::error!(
                        status,
                        %detail,
                        device = %code.device_id,
                        "runner: enrollment REJECTED by the edge — the one-time code is invalid, \
                         expired or already used. Re-provision this Cloud device (Settings → Cloud)."
                    );
                    return Err(EngineError::Other(format!(
                        "runner enrollment rejected by the edge ({status}): {detail}"
                    )));
                }
                tracing::warn!(status, %detail, attempt, retry_s = delay.as_secs(),
                    "runner: enrollment failed; retrying");
            }
            Err(err) => {
                tracing::warn!(error = %describe_http_error(err), attempt, retry_s = delay.as_secs(),
                    "runner: edge unreachable during enrollment; retrying");
            }
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(ENROLL_RETRY_CAP);
    }
    let config = RunnerConfig {
        org_id: code.org_id.clone(),
        user_id: code.user_id.clone(),
        device_id: code.device_id.clone(),
        edge_url: edge.to_string(),
    };
    let bytes = serde_json::to_vec_pretty(&config)
        .map_err(|err| EngineError::Other(format!("serialize runner identity: {err}")))?;
    write_private_atomic(&data_dir.join(RUNNER_FILE), &bytes)?;
    ensure_device_id(data_dir, &config.device_id)?;
    tracing::info!(device = %config.device_id, "runner: enrolled");
    RunnerIdentity::from_parts(config, &pkcs8)
}

fn generate_key(data_dir: &Path) -> Result<Vec<u8>, EngineError> {
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng)
        .map_err(|err| EngineError::Other(format!("generate runner key: {err}")))?;
    write_private_atomic(&data_dir.join(RUNNER_KEY_FILE), pkcs8.as_ref())?;
    Ok(pkcs8.as_ref().to_vec())
}

fn ensure_device_id(data_dir: &Path, device_id: &str) -> Result<(), EngineError> {
    let path = data_dir.join("device-id");
    match std::fs::read_to_string(&path) {
        Ok(current) if current.trim() == device_id => return Ok(()),
        Ok(current) if !current.trim().is_empty() => tracing::warn!(
            previous = %current.trim(),
            device = %device_id,
            "runner: replacing the local device id with the enrolled Cloud device id"
        ),
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    write_atomic(&path, device_id.as_bytes(), None)
}

pub(crate) fn write_private_atomic(path: &Path, bytes: &[u8]) -> Result<(), EngineError> {
    write_atomic(path, bytes, Some(0o600))
}

fn write_atomic(path: &Path, bytes: &[u8], mode: Option<u32>) -> Result<(), EngineError> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let temp: PathBuf = dir.join(format!(
        ".{name}.tmp-{}-{}",
        std::process::id(),
        crate::new_id()
    ));
    let result = (|| -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if let Some(mode) = mode {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(mode);
        }
        #[cfg(not(unix))]
        let _ = mode;
        let mut file = options.open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result.map_err(Into::into)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HeartbeatBody {
    active_runs: usize,
    clients: usize,
    background_runs: usize,
    waiting_runs: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    disk_used_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    disk_total_bytes: Option<u64>,
    every_secs: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    store_recovered_at: Option<i64>,
}

static STORE_RECOVERED_AT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

pub fn note_store_recovered(at_ms: i64) {
    STORE_RECOVERED_AT.store(at_ms, std::sync::atomic::Ordering::SeqCst);
}

fn store_recovered_at() -> Option<i64> {
    Some(STORE_RECOVERED_AT.load(std::sync::atomic::Ordering::SeqCst)).filter(|at| *at > 0)
}

#[derive(Debug, Default, Deserialize)]
struct HeartbeatReply {
    #[serde(default, rename = "diskCapacityGiB")]
    disk_capacity_gib: Option<f64>,
}

pub type DiskReader = Arc<dyn Fn() -> Option<crate::cloud_disk::DiskUsage> + Send + Sync>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunCounts {
    pub active: usize,
    pub waiting: usize,
    pub background: usize,
}

impl RunCounts {
    pub fn working(&self) -> bool {
        self.active > self.waiting || self.background > 0
    }
}

fn beat_due(last: Option<(Duration, bool)>, working: bool, idle: Duration, busy: Duration) -> bool {
    match last {
        None => true,
        Some((since, was_working)) => {
            was_working != working || since >= if working { busy } else { idle }
        }
    }
}

pub type ActiveRuns = Arc<dyn Fn() -> RunCounts + Send + Sync>;

#[derive(Clone, Default)]
pub struct RelayActivity {
    served: Arc<std::sync::atomic::AtomicUsize>,
}

impl RelayActivity {
    pub fn wrap(&self, inner: Arc<dyn wavex_rpc::RpcService>) -> Arc<dyn wavex_rpc::RpcService> {
        Arc::new(CountingService {
            inner,
            activity: self.clone(),
        })
    }

    fn note(&self) {
        self.served
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn take(&self) -> usize {
        self.served.swap(0, std::sync::atomic::Ordering::Relaxed)
    }

    fn restore(&self, count: usize) {
        self.served
            .fetch_add(count, std::sync::atomic::Ordering::Relaxed);
    }
}

struct CountingService {
    inner: Arc<dyn wavex_rpc::RpcService>,
    activity: RelayActivity,
}

#[async_trait::async_trait]
impl wavex_rpc::RpcService for CountingService {
    async fn handle(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<wavex_rpc::RpcReply, wavex_rpc::RpcError> {
        if !wavex_rpc::is_liveness_probe(method, &params) && !passive(method) {
            self.activity.note();
        }
        self.inner.handle(method, params).await
    }
}

pub fn passive(method: &str) -> bool {
    const LOOKS: &[&str] = &[
        "List",
        "Watch",
        "Get",
        "Search",
        "Read",
        "Probe",
        "Sync",
        "Engine",
        "Local",
        "Fetch",
        "Resolve",
        "Warm",
        "Check",
        "Subscribe",
        "Auth",
        "Release",
        "Focus",
        "UpdateStatus",
    ];
    LOOKS.iter().any(|prefix| method.starts_with(prefix))
        || method == wavex_rpc::methods::SET_VIEWPORT_FOCUS
}

pub fn spawn_heartbeat(
    edge_url: &str,
    tokens: Arc<dyn wavex_rpc::TokenSource>,
    active_runs: ActiveRuns,
    disk: DiskReader,
    activity: RelayActivity,
    every: Duration,
    busy_every: Duration,
) -> tokio::task::JoinHandle<()> {
    let url = format!("{}/runner/heartbeat", edge_url.trim_end_matches('/'));
    let look = HEARTBEAT_LOOK.min(busy_every).min(every);
    tokio::spawn(async move {
        let http = http_client();
        let mut last: Option<(tokio::time::Instant, bool)> = None;
        loop {
            let runs = active_runs();
            let working = runs.working();
            let since = last.map(|(at, was)| (at.elapsed(), was));
            if !beat_due(since, working, every, busy_every) {
                tokio::time::sleep(look).await;
                continue;
            }
            last = Some((tokio::time::Instant::now(), working));
            let token = match tokens.token().await {
                Ok(token) => token,
                Err(err) => {
                    tracing::debug!(error = %err, "runner: heartbeat skipped (no token)");
                    continue;
                }
            };
            let cadence = if working { busy_every } else { every };
            let usage = disk();
            let body = HeartbeatBody {
                disk_used_bytes: usage.map(|usage| usage.used_bytes),
                disk_total_bytes: usage.map(|usage| usage.total_bytes),
                active_runs: runs.active,
                clients: activity.take(),
                background_runs: runs.background,
                waiting_runs: runs.waiting,
                every_secs: cadence.as_secs().max(1),
                store_recovered_at: store_recovered_at(),
            };
            match http.post(&url).bearer_auth(token).json(&body).send().await {
                Ok(res) if res.status().is_success() => {
                    if let Ok(reply) = res.json::<HeartbeatReply>().await
                        && let Some(capacity) = reply.disk_capacity_gib
                    {
                        crate::cloud_disk::set_capacity_gib(capacity);
                    }
                    tracing::debug!(
                        active_runs = body.active_runs,
                        clients = body.clients,
                        background_runs = body.background_runs,
                        waiting_runs = body.waiting_runs,
                        "runner: heartbeat"
                    );
                }
                Ok(res) => {
                    activity.restore(body.clients);
                    let status = res.status().as_u16();
                    let detail = EdgeErrorBody::read(res).await.describe();
                    tracing::warn!(status, %detail, "runner: heartbeat rejected");
                }
                Err(err) => {
                    activity.restore(body.clients);
                    tracing::debug!(error = %describe_http_error(err), "runner: heartbeat failed");
                }
            }
        }
    })
}

pub struct CloudRunner {
    broker: crate::credentials::CredentialBroker,
    activity: RelayActivity,
    heartbeat: tokio::task::JoinHandle<()>,
}

impl CloudRunner {
    pub fn new(
        broker: crate::credentials::CredentialBroker,
        activity: RelayActivity,
        heartbeat: tokio::task::JoinHandle<()>,
    ) -> Self {
        Self {
            broker,
            activity,
            heartbeat,
        }
    }

    pub fn broker(&self) -> &crate::credentials::CredentialBroker {
        &self.broker
    }

    pub fn activity(&self) -> &RelayActivity {
        &self.activity
    }
}

impl Drop for CloudRunner {
    fn drop(&mut self) {
        self.heartbeat.abort();
        self.broker.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beats_fast_while_work_runs_and_at_once_when_it_starts_or_stops() {
        let (idle, busy) = (Duration::from_secs(60), Duration::from_secs(15));
        let after = |secs, was| Some((Duration::from_secs(secs), was));
        assert!(beat_due(None, false, idle, busy), "the first beat");
        assert!(!beat_due(after(14, true), true, idle, busy));
        assert!(beat_due(after(15, true), true, idle, busy), "busy cadence");
        assert!(!beat_due(after(59, false), false, idle, busy));
        assert!(beat_due(after(60, false), false, idle, busy), "idle cadence");
        assert!(beat_due(after(1, false), true, idle, busy), "a turn started");
        assert!(beat_due(after(1, true), false, idle, busy), "it ended");
    }

    #[test]
    fn a_turn_parked_on_a_question_isnt_work_but_background_work_is() {
        let counts = |active, waiting, background| RunCounts {
            active,
            waiting,
            background,
        };
        assert!(!counts(0, 0, 0).working());
        assert!(counts(1, 0, 0).working());
        assert!(!counts(1, 1, 0).working());
        assert!(counts(2, 1, 0).working());
        assert!(counts(0, 0, 1).working());
    }

    /// An edge that knows one server code, and hears what it is sent.
    async fn code_edge() -> (String, Arc<Mutex<Vec<(String, serde_json::Value)>>>) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let heard: Arc<Mutex<Vec<(String, serde_json::Value)>>> = Arc::default();
        let log = heard.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { return };
                let log = log.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    loop {
                        let head_end = loop {
                            if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                break at + 4;
                            }
                            let mut chunk = vec![0; 1 << 16];
                            match socket.read(&mut chunk).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                            }
                        };
                        let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                        let target = head.split_whitespace().nth(1).unwrap_or_default().to_owned();
                        let len: usize = head
                            .lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0)))
                            .unwrap_or(0);
                        while buf.len() < head_end + len {
                            let mut chunk = vec![0; 1 << 16];
                            match socket.read(&mut chunk).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                            }
                        }
                        let body: serde_json::Value = serde_json::from_slice(&buf[head_end..head_end + len]).unwrap_or_default();
                        buf.drain(..head_end + len);
                        let (status, answer) = match (target.as_str(), body["code"].as_str().unwrap_or_default()) {
                            ("/runner/claim", "ABCD-EFGH") => ("200 OK", serde_json::json!({ "enroll": "org1.user_1.srv-box.long-code", "deviceId": "srv-box" })),
                            ("/runner/claim", "CLOU-DBOX") => ("200 OK", serde_json::json!({ "enroll": "org1.user_1.cloud-box.long-code" })),
                            ("/runner/claim", _) => ("404 Not Found", serde_json::json!({ "error": "unknown_code", "message": "That code isn't known, or it has run out." })),
                            ("/runner/enroll", "long-code") => ("200 OK", serde_json::json!({ "ok": true })),
                            _ => ("403 Forbidden", serde_json::json!({ "error": "bad_code" })),
                        };
                        log.lock().unwrap().push((target, body));
                        let answer = answer.to_string();
                        let _ = socket
                            .write_all(format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{answer}", answer.len()).as_bytes())
                            .await;
                    }
                });
            }
        });
        (url, heard)
    }

    #[tokio::test]
    async fn a_server_trades_its_short_code_for_an_enrollment_and_gives_it_up_again() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        std::fs::write(data.join("device-id"), "desk-before").unwrap();
        let (edge, heard) = code_edge().await;
        let http = reqwest::Client::new();
        let kept = |name: &str| std::fs::read_to_string(data.join(name)).ok();

        // A code the edge doesn't know: its words, and nothing of this computer changes.
        let unknown = claim_server_with(data, &edge, "ZZZZ-ZZZZ", &http).await.unwrap_err().to_string();
        assert!(unknown.contains("isn't known"), "{unknown}");
        // Nor for a code that would make it something other than a server.
        let other = claim_server_with(data, &edge, "CLOU-DBOX", &http).await.unwrap_err().to_string();
        assert!(other.contains("not for a server"), "{other}");
        assert!(RunnerIdentity::load(data).unwrap().is_none());
        assert_eq!((kept(RUNNER_FILE), kept("device-id").as_deref()), (None, Some("desk-before")));

        // The code as the person typed it; the key is made here and only its public half leaves.
        let server = claim_server_with(data, &format!("{edge}/"), " ABCD-EFGH\n", &http).await.unwrap();
        assert!(server.is_server());
        assert_eq!((server.org_id(), server.user_id(), server.device_id(), server.edge_url()), ("org1", "user_1", "srv-box", edge.as_str()));
        {
            let heard = heard.lock().unwrap();
            let (path, sent) = heard.last().unwrap();
            assert_eq!(path, "/runner/enroll");
            assert_eq!(
                (sent["orgId"].as_str(), sent["userId"].as_str(), sent["deviceId"].as_str(), sent["publicKey"].as_str()),
                (Some("org1"), Some("user_1"), Some("srv-box"), Some(server.public_key().as_str()))
            );
            assert!(heard.iter().any(|(path, sent)| path == "/runner/claim" && sent["code"] == "ABCD-EFGH"), "{heard:?}");
        }
        // What the next start finds: this server, under its own id.
        let again = RunnerIdentity::load(data).unwrap().unwrap();
        assert_eq!((again.device_id(), again.public_key()), ("srv-box", server.public_key()));
        assert_eq!(kept("device-id").as_deref(), Some("srv-box"));

        // Enrolled, it is not added a second time.
        let twice = claim_server_with(data, &edge, "ABCD-EFGH", &http).await.unwrap_err().to_string();
        assert!(twice.contains("already enrolled as srv-box"), "{twice}");

        // Giving it up leaves a computer that is nobody's server and takes a new id.
        forget_server(data);
        assert!(RunnerIdentity::load(data).unwrap().is_none());
        assert_eq!((kept(RUNNER_FILE), kept(RUNNER_KEY_FILE), kept("device-id")), (None, None, None));
    }

    #[tokio::test]
    async fn a_computer_enrolls_as_a_teams_device_with_what_a_team_admin_was_shown() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        std::fs::write(data.join("device-id"), "desk-before").unwrap();
        let (edge, heard) = code_edge().await;
        let http = reqwest::Client::new();
        let kept = |name: &str| std::fs::read_to_string(data.join(name)).ok();
        let line = "org1.team-org1.tdev-box.long-code";

        // Only what a team admin was shown is one: a person's server's
        // enrollment, a short code and a team's of another organization aren't.
        assert!(is_team_enrollment(line) && is_team_enrollment(&format!(" {line}\n")));
        for other in ["org1.user_1.srv-box.long-code", "org1.user_1.tdev-box.long-code", "org1.team-org2.tdev-box.long-code", "org1.team-org1.srv-box.long-code", "ABCD-EFGH", ""] {
            assert!(!is_team_enrollment(other), "{other}");
        }
        let other = enroll_team_device_with(data, &edge, "org1.user_1.srv-box.long-code", &http).await.unwrap_err().to_string();
        assert!(other.contains("not for a team's device"), "{other}");
        // An enrollment the edge no longer takes: nothing of this computer changes.
        let stale = enroll_team_device_with(data, &edge, "org1.team-org1.tdev-box.used-up", &http).await;
        assert!(stale.is_err());
        assert!(RunnerIdentity::load(data).unwrap().is_none());
        assert_eq!((kept(RUNNER_FILE), kept(RUNNER_KEY_FILE), kept("device-id").as_deref()), (None, None, Some("desk-before")));

        // The key is made here and only its public half leaves; nobody signs in.
        let device = enroll_team_device_with(data, &format!("{edge}/"), &format!(" {line}\n"), &http).await.unwrap();
        assert_eq!(device.team().map(|team| team.org().to_owned()).as_deref(), Some("org1"));
        assert_eq!((device.org_id(), device.user_id(), device.device_id(), device.edge_url()), ("org1", "team-org1", "tdev-box", edge.as_str()));
        {
            let heard = heard.lock().unwrap();
            let (path, sent) = heard.last().unwrap();
            assert_eq!(path, "/runner/enroll");
            assert_eq!(
                (sent["orgId"].as_str(), sent["userId"].as_str(), sent["deviceId"].as_str(), sent["publicKey"].as_str()),
                (Some("org1"), Some("team-org1"), Some("tdev-box"), Some(device.public_key().as_str()))
            );
            assert!(heard.iter().all(|(path, _)| path != "/runner/claim"), "{heard:?}");
        }
        // What the next start finds: the team's device, under the id the team gave it.
        let again = RunnerIdentity::load(data).unwrap().unwrap();
        assert_eq!((again.device_id(), again.public_key(), again.team()), ("tdev-box", device.public_key(), device.team()));
        assert_eq!(kept("device-id").as_deref(), Some("tdev-box"));
        // Like a person's server it is a computer of its own, and no Cloud machine.
        assert!(again.is_server());

        // Enrolled, it is not added a second time.
        let twice = enroll_team_device_with(data, &edge, line, &http).await.unwrap_err().to_string();
        assert!(twice.contains("already enrolled as tdev-box"), "{twice}");

        // Leaving the team leaves a computer that is nobody's and takes a
        // new id. What the team's agents kept is put aside, whole.
        let notes = data.join("agents").join("research").join("memory").join("MEMORY.md");
        std::fs::create_dir_all(notes.parent().unwrap()).unwrap();
        std::fs::write(&notes, "The team's notes.").unwrap();
        let aside = forget_team_device(data, "org1").unwrap().expect("the team's folders");
        assert!(RunnerIdentity::load(data).unwrap().is_none());
        assert_eq!((kept(RUNNER_FILE), kept(RUNNER_KEY_FILE), kept("device-id")), (None, None, None));
        assert!(!data.join("agents").join("research").exists());
        assert_eq!(std::fs::read_to_string(aside.join("research").join("memory").join("MEMORY.md")).unwrap(), "The team's notes.");

        // The same team's again, it has them back.
        heard.lock().unwrap().clear();
        enroll_team_device_with(data, &edge, line, &http).await.unwrap();
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "The team's notes.");
        assert!(!aside.exists());
    }

    #[tokio::test]
    async fn a_computer_with_a_persons_wavex_on_it_is_not_made_a_teams_device() {
        let (edge, heard) = code_edge().await;
        let http = reqwest::Client::new();
        let line = "org1.team-org1.tdev-box.long-code";

        // Somebody is signed in; somebody was, and their chats are here;
        // somebody's agents keep their files here.
        let signed_in = tempfile::tempdir().unwrap();
        std::fs::write(signed_in.path().join("session.json"), "{}").unwrap();
        let was = tempfile::tempdir().unwrap();
        let theirs = crate::EngineProfile::synced(was.path(), "org1", "user_1");
        std::fs::create_dir_all(theirs.store_root()).unwrap();
        std::fs::write(theirs.store_root().join("docs.sqlite3"), b"a person's").unwrap();
        let agents = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(agents.path().join("agents").join("research").join("memory")).unwrap();

        for (dir, found) in [
            (&signed_in, "somebody is signed in to Wavex here"),
            (&was, "holds the chats of an account that was signed in here"),
            (&agents, "holds the folders somebody's agents keep their files in"),
        ] {
            let data = dir.path();
            std::fs::write(data.join("device-id"), "desk-before").unwrap();
            let refused = enroll_team_device_with(data, &edge, line, &http).await.unwrap_err().to_string();
            assert!(refused.contains(found) && refused.contains("WAVEX_DATA_DIR"), "{refused}");
            // The computer is whose it was, under the id it had.
            assert!(RunnerIdentity::load(data).unwrap().is_none());
            assert!(!data.join(RUNNER_FILE).exists() && !data.join(RUNNER_KEY_FILE).exists());
            assert_eq!(std::fs::read_to_string(data.join("device-id")).unwrap(), "desk-before");

            // Started headless with the same enrollment, it is refused too.
            let credentials = crate::credentials::BrokerConfig::detect(data);
            let started = bootstrap_with(data, &edge, Some(line), &http, &credentials).await.unwrap_err().to_string();
            assert!(started.contains(found), "{started}");
            assert!(!data.join(RUNNER_FILE).exists());
            assert_eq!(std::fs::read_to_string(data.join("device-id")).unwrap(), "desk-before");
        }
        assert!(signed_in.path().join("session.json").exists());
        assert_eq!(std::fs::read(theirs.store_root().join("docs.sqlite3")).unwrap(), b"a person's");
        assert!(agents.path().join("agents").join("research").join("memory").is_dir());
        // The enrollment was never spent: the edge heard nothing of it.
        assert!(heard.lock().unwrap().is_empty(), "{:?}", heard.lock().unwrap());
    }

    fn session_vars(name: &str) -> Option<String> {
        match name {
            "WAVEX_CLOUD_ACCOUNT" => Some("cloud-acct".into()),
            "WAVEX_CLOUD_CHAT" => Some("0123456789abcdef".into()),
            "WAVEX_CLOUD_REPO" => Some("https://github.com/acme/app.git".into()),
            "WAVEX_CLOUD_PATH" => Some("/home/user/app".into()),
            "WAVEX_CLOUD_BRANCH" => Some("main".into()),
            _ => None,
        }
    }

    #[test]
    fn a_session_resolves_from_env_and_survives_a_restart_without_it() {
        let dir = tempfile::tempdir().unwrap();
        let session = CloudSession::resolve_with(dir.path(), session_vars).unwrap();
        assert_eq!(session.chat_id, "0123456789abcdef");
        assert_eq!(session.session_branch(), "wavex/cloud-0123456789ab");
        assert_eq!(
            CloudSession::resolve_with(dir.path(), |_| None),
            Some(session)
        );
        let laptop = tempfile::tempdir().unwrap();
        assert_eq!(CloudSession::resolve_with(laptop.path(), |_| None), None);
        assert_eq!(
            CloudSession::resolve_with(laptop.path(), |name| (name == "WAVEX_CLOUD_CHAT")
                .then(|| "c".into())),
            None
        );
    }

    #[test]
    fn a_clone_says_how_far_it_has_got() {
        assert_eq!(
            clone_progress("Receiving objects:  45% (2061/4580), 51.00 MiB | 210.00 KiB/s").as_deref(),
            Some("downloading, 45% (51.00 MiB)")
        );
        assert_eq!(
            clone_progress("Receiving objects: 100% (4580/4580), 74.20 MiB | 1.10 MiB/s, done.").as_deref(),
            Some("downloading, 100% (74.20 MiB)")
        );
        assert_eq!(clone_progress("Receiving objects:   3% (12/400)").as_deref(), Some("downloading, 3%"));
        assert_eq!(clone_progress("Resolving deltas:  60% (300/500)").as_deref(), Some("unpacking, 60%"));
        assert_eq!(clone_progress("Updating files:  10% (5/50)").as_deref(), Some("writing files, 10%"));
        for other in ["Cloning into '/home/user/petalwick'...", "remote: Enumerating objects: 4580, done.", "fatal: repository not found", ""] {
            assert_eq!(clone_progress(other), None, "{other}");
        }
    }

    #[test]
    fn setup_steps_become_cloud_tool_chips() {
        let step = |step, name: &str, command: Option<&str>, output: Option<&str>, ok, running| {
            SetupStep {
                step,
                name: name.into(),
                command: command.map(str::to_string),
                output: output.map(str::to_string),
                ok,
                running,
            }
        };
        let steps = vec![
            step("start", "Started a machine", None, None, true, false),
            step(
                "clone",
                "Cloned acme/app",
                Some("git clone https://github.com/acme/app.git /home/user/app"),
                Some("in 3.2s"),
                true,
                false,
            ),
            step(
                "branch",
                "Couldn't check out wavex/cloud-x",
                Some("git checkout -B wavex/cloud-x"),
                Some("fatal: nope"),
                false,
                false,
            ),
            step(
                "branch",
                "Checking out wavex/cloud-y",
                None,
                None,
                true,
                true,
            ),
        ];
        let parts = setup_parts("m1", &steps, Some(Duration::from_secs(72)));
        let summary: Vec<(String, String, Option<String>, bool, bool, Option<String>)> = parts
            .iter()
            .map(|part| match part {
                wavex_doc::MessagePart::Tool {
                    id,
                    call,
                    output,
                    is_error,
                    resolved,
                    ..
                } => {
                    let wavex_proto::ToolCall::Unknown { name, .. } = call else {
                        panic!("{call:?}")
                    };
                    (
                        id.clone(),
                        name.clone(),
                        wavex_proto::cloud_setup_step(call).map(str::to_string),
                        *is_error,
                        *resolved,
                        output.clone(),
                    )
                }
                other => panic!("{other:?}"),
            })
            .collect();
        let row = |id: &str, name: &str, step: &str, error, resolved, output: Option<&str>| {
            (
                id.to_string(),
                name.to_string(),
                Some(step.to_string()),
                error,
                resolved,
                output.map(str::to_string),
            )
        };
        assert_eq!(
            summary,
            [
                row(
                    "m1.cloud-machine",
                    "Started a machine",
                    "start",
                    false,
                    true,
                    Some("ready after 1m 12s")
                ),
                row(
                    "m1.cloud-clone",
                    "Cloned acme/app",
                    "clone",
                    false,
                    true,
                    Some("in 3.2s")
                ),
                row(
                    "m1.cloud-branch",
                    "Couldn't check out wavex/cloud-x",
                    "branch",
                    true,
                    true,
                    Some("fatal: nope")
                ),
                row(
                    "m1.cloud-branch",
                    "Checking out wavex/cloud-y",
                    "branch",
                    false,
                    false,
                    None
                ),
            ]
        );
        assert_eq!(format_wait(Duration::from_millis(4_200)), "4.2s");
    }

    #[test]
    fn github_grants_name_the_session_repository_as_owner_slash_name() {
        let dir = tempfile::tempdir().unwrap();
        let session = CloudSession::resolve_with(dir.path(), session_vars).unwrap();
        assert_eq!(session.github_repo().as_deref(), Some("acme/app"));
        for (url, want) in [
            (
                "https://github.com/octocat/Hello-World",
                Some("octocat/Hello-World"),
            ),
            (
                "https://github.com/octocat/app.js.git/",
                Some("octocat/app.js"),
            ),
            (
                "git@github.com:acme-inc/repo_1.git",
                Some("acme-inc/repo_1"),
            ),
            ("ssh://git@github.com/acme/app.git", Some("acme/app")),
            ("https://gitlab.com/acme/app.git", None),
            ("https://github.com/acme", None),
            ("https://github.com/acme/app/tree/main", None),
            ("https://github.com.evil.example/acme/app", None),
        ] {
            assert_eq!(github_full_name(url).as_deref(), want, "{url}");
        }
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[tokio::test]
    async fn the_checkout_clones_once_on_the_session_branch() {
        let dir = tempfile::tempdir().unwrap();
        let origin = dir.path().join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        git(&origin, &["init", "-q", "-b", "main"]);
        git(
            &origin,
            &[
                "-c",
                "user.email=t@t",
                "-c",
                "user.name=t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "init",
            ],
        );
        let path = dir.path().join("work").join("app");
        let session = CloudSession {
            account: "cloud-acct".into(),
            chat_id: "abcdef0123".into(),
            repo: Some(origin.to_string_lossy().into_owned()),
            path: Some(path.to_string_lossy().into_owned()),
            branch: Some("main".into()),
        };
        prepare_checkout(&session, None).await.unwrap();
        let head = std::process::Command::new("git")
            .arg("-C")
            .arg(&path)
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&head.stdout).trim(),
            "wavex/cloud-abcdef0123"
        );
        std::fs::write(path.join("notes.txt"), "work in progress").unwrap();
        prepare_checkout(&session, None).await.unwrap();
        assert_eq!(
            std::fs::read_to_string(path.join("notes.txt")).unwrap(),
            "work in progress"
        );
        assert_eq!(pushed_session_branch(&path, "wavex/cloud-abcdef0123").await, None);
        git(&origin, &["branch", "wavex/cloud-abcdef0123"]);
        git(&path, &["fetch", "-q", "origin"]);
        assert_eq!(
            pushed_session_branch(&path, "wavex/cloud-abcdef0123")
                .await
                .as_deref(),
            Some("origin/wavex/cloud-abcdef0123")
        );
        let broken = CloudSession {
            repo: Some(dir.path().join("missing").to_string_lossy().into_owned()),
            path: Some(dir.path().join("other").to_string_lossy().into_owned()),
            branch: None,
            ..session
        };
        let err = prepare_checkout_with(&broken, None, Duration::from_millis(1))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("couldn't clone"), "{err}");
        assert!(!dir.path().join("other").exists());
        let (parts, done) = setup_snapshot("m", None);
        assert!(done);
        let steps: Vec<(String, bool, bool)> = parts
            .iter()
            .map(|part| match part {
                wavex_doc::MessagePart::Tool {
                    call: wavex_proto::ToolCall::Unknown { name, .. },
                    is_error,
                    resolved,
                    ..
                } => (name.clone(), *is_error, *resolved),
                other => panic!("{other:?}"),
            })
            .collect();
        let step = |name: &str, error| (name.to_string(), error, true);
        let origin_name = origin.to_string_lossy();
        assert_eq!(
            steps,
            [
                step("Started a machine", false),
                step(&format!("Cloned {origin_name}"), false),
                step("Checked out wavex/cloud-abcdef0123", false),
                step("Woke the machine", false),
                step("Started a machine", false),
                step(
                    &format!(
                        "Couldn't clone {}",
                        dir.path().join("missing").to_string_lossy()
                    ),
                    true
                ),
            ]
        );
    }

    fn identity(dir: &Path) -> RunnerIdentity {
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        std::fs::write(dir.join(RUNNER_KEY_FILE), pkcs8.as_ref()).unwrap();
        let config = RunnerConfig {
            org_id: "org_1".into(),
            user_id: "user_1".into(),
            device_id: "cloud-1".into(),
            edge_url: "https://edge.example/".into(),
        };
        std::fs::write(dir.join(RUNNER_FILE), serde_json::to_vec(&config).unwrap()).unwrap();
        RunnerIdentity::load(dir).unwrap().unwrap()
    }

    #[test]
    fn enroll_code_parses_four_parts_and_redacts_the_code() {
        let code = EnrollCode::parse(" org_1.user_1.cloud-abc.c0de-_x ").unwrap();
        assert_eq!(code.org_id, "org_1");
        assert_eq!(code.user_id, "user_1");
        assert_eq!(code.device_id, "cloud-abc");
        assert_eq!(code.code, "c0de-_x");
        assert!(!format!("{code:?}").contains("c0de"));
        for bad in ["", "a.b.c", "a..c.d", "a.b.c."] {
            assert!(EnrollCode::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn ts_is_strictly_increasing_even_when_the_clock_repeats_or_rewinds() {
        let dir = tempfile::tempdir().unwrap();
        let id = identity(dir.path());
        assert_eq!(id.next_ts_at(1_000), 1_000);
        assert_eq!(id.next_ts_at(1_000), 1_001);
        assert_eq!(id.next_ts_at(500), 1_002);
        assert_eq!(id.next_ts_at(5_000), 5_000);
        let a = id.next_ts();
        let b = id.next_ts();
        assert!(b > a);
    }

    #[test]
    fn token_and_grant_signatures_verify_with_the_published_key() {
        use ring::signature::{ED25519, UnparsedPublicKey};
        let dir = tempfile::tempdir().unwrap();
        let id = identity(dir.path());
        assert_eq!(id.edge_url(), "https://edge.example");
        let public = B64URL.decode(id.public_key()).unwrap();
        assert_eq!(public.len(), 32);
        let key = UnparsedPublicKey::new(&ED25519, public);

        let token = id.token_request();
        let message = format!("wavex-runner-token\norg_1\nuser_1\ncloud-1\n{}", token.ts);
        key.verify(message.as_bytes(), &B64URL.decode(&token.sig).unwrap())
            .expect("token signature verifies");

        let grant = id.grant_request("codex", None);
        assert!(grant.ts > token.ts);
        let message = format!("wavex-vault-grant\nuser_1\ncloud-1\ncodex\n{}", grant.ts);
        key.verify(message.as_bytes(), &B64URL.decode(&grant.sig).unwrap())
            .expect("grant signature verifies");
        let forged = format!("wavex-runner-token\nuser_1\ncloud-1\ncodex\n{}", grant.ts);
        assert!(
            key.verify(forged.as_bytes(), &B64URL.decode(&grant.sig).unwrap())
                .is_err()
        );

        let refresh_slot = id.grant_request_with_refresh("antigravity", None, true, Some("slot-a"));
        assert_eq!(refresh_slot.force_refresh, Some(true));
        assert_eq!(refresh_slot.slot.as_deref(), Some("slot-a"));
        let msg_slot = format!(
            "wavex-vault-grant\nuser_1\ncloud-1\nantigravity:refresh:slot-a\n{}",
            refresh_slot.ts
        );
        key.verify(
            msg_slot.as_bytes(),
            &B64URL.decode(&refresh_slot.sig).unwrap(),
        )
        .expect("slot-bound forced refresh signature verifies");
        let msg_no_slot = format!(
            "wavex-vault-grant\nuser_1\ncloud-1\nantigravity:refresh\n{}",
            refresh_slot.ts
        );
        assert!(
            key.verify(
                msg_no_slot.as_bytes(),
                &B64URL.decode(&refresh_slot.sig).unwrap()
            )
            .is_err()
        );
    }

    #[test]
    fn only_doing_something_keeps_a_cloud_machine_awake() {
        use wavex_rpc::methods;
        for method in [
            methods::LIST_REFS,
            methods::WATCH_DOC_MESSAGES,
            methods::WATCH_WORKSPACE_GIT_STATUS,
            methods::READ_WORKSPACE_FILE,
            methods::SEARCH_WORKSPACE_FILES,
            methods::GET_CHECKOUT_DIFF,
            methods::LIST_MODELS,
            methods::SUBSCRIBE_TERMINAL,
            methods::FETCH_TOOL_BLOB,
            methods::SET_VIEWPORT_FOCUS,
            methods::ENGINE_INFO,
        ] {
            assert!(passive(method), "{method} only looks");
        }
        for method in [
            methods::QUEUE_MESSAGE,
            methods::QUEUE_COMMAND,
            methods::SEND_QUEUED_MESSAGE_NOW,
            methods::MUTATE,
            methods::WRITE_TERMINAL,
            methods::OPEN_TERMINAL,
            methods::WRITE_WORKSPACE_FILE,
            methods::RUN_PROJECT_ACTION,
            methods::SWITCH_REF,
            methods::UPLOAD_CHUNK,
        ] {
            assert!(!passive(method), "{method} is someone doing something");
        }
    }

    #[test]
    fn platform_override_is_trimmed_and_falls_back_to_the_os() {
        assert_eq!(platform_from(Some(" cloud ".into())), "cloud");
        assert_eq!(platform_from(Some("  ".into())), std::env::consts::OS);
        assert_eq!(platform_from(None), std::env::consts::OS);
    }

    #[test]
    fn a_runner_json_without_a_usable_key_is_an_error_not_a_fallback() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(RUNNER_FILE),
            r#"{"orgId":"o","userId":"u","deviceId":"d","edgeUrl":"http://e"}"#,
        )
        .unwrap();
        assert!(RunnerIdentity::load(dir.path()).is_err());
        let empty = tempfile::tempdir().unwrap();
        assert!(RunnerIdentity::load(empty.path()).unwrap().is_none());
    }
}

pub(crate) async fn prepare_box_checkout(session: &CloudSession, terminals: &crate::Terminals) -> Result<(), EngineError> {
    let path = Path::new(session.path.as_deref().ok_or_else(|| EngineError::Other("The Box has no project.".into()))?);
    while !path.join(".git/wavex-box-seeded").is_file() {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let setup = Path::new("/run/wavex-box-setup");
    let done = path.join(".git/wavex-box-setup-started");
    if setup.is_file() && !done.exists() {
        let action: wavex_proto::ProjectAction = serde_json::from_slice(&std::fs::read(setup)?)
            .map_err(|_| EngineError::Other("The project setup action is invalid.".into()))?;
        crate::project_actions::launch_project_setup_action(terminals,&action,path,path,120,32)?;
        write_private_atomic(&done,b"1")?;
    }
    Ok(())
}
