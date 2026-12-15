//! GitHub CLI owns the device grant, token storage and credential helper.
//! The initiating settings call gets just a short-lived user code once.
//! Nothing from stdout, arbitrary URLs or diagnostics may cross the RPC.
use super::{RpcError, fail, quiet, session_home_dir};
use serde_json::{Value, json};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::Mutex;
use wavex_rpc::Caller;

const EXPIRED: &str = "GitHub sign-in expired or was declined. Start again.";
const TTL: Duration = Duration::from_secs(600);

// gh configures the OS user's Git settings. Serialize sign-ins across all
// engine connections, including a reconnect to the same personal computer.
struct Pending {
    id: String,
    caller: Caller,
    task: tokio::task::JoinHandle<Result<(), RpcError>>,
}

static LOGIN: Mutex<Option<Pending>> = Mutex::const_new(None);

fn gh() -> Result<Command, RpcError> {
    let mut cmd = quiet("gh");
    cmd.current_dir(session_home_dir().map_err(fail)?)
        .stdout(Stdio::null())
        .env("NO_COLOR", "1")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1");
    for name in [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
        "GITHUB_ENTERPRISE_TOKEN",
        "GH_DEBUG",
        "GH_FORCE_TTY",
        "CLICOLOR_FORCE",
        "GH_HOST",
    ] {
        cmd.env_remove(name);
    }
    Ok(cmd)
}

async fn signed_in() -> Result<bool, RpcError> {
    Ok(gh()?
        .args(["auth", "status", "--hostname", "github.com"])
        .status()
        .await
        .map_err(|_| fail("Install GitHub CLI (gh) on the destination computer first."))?
        .success())
}

pub(super) async fn check() -> Result<Value, RpcError> {
    Ok(json!({"signedIn":signed_in().await?}))
}

fn user_code(line: &str) -> Option<&str> {
    let code = line
        .trim_end_matches(['\r', '\n'])
        .strip_prefix("! First copy your one-time code: ")?;
    (code.len() == 9
        && code.bytes().enumerate().all(|(i, c)| {
            if i == 4 {
                c == b'-'
            } else {
                c.is_ascii_uppercase() || c.is_ascii_digit()
            }
        }))
    .then_some(code)
}

async fn read_code(reader: &mut (impl AsyncRead + Unpin)) -> Result<String, RpcError> {
    let mut lines = BufReader::new(reader.take(8192)).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if let Some(code) = user_code(&line) {
            return Ok(code.into());
        }
    }
    Err(fail(
        "GitHub did not issue a device code. Check gh and network access on the destination.",
    ))
}

async fn bounded(operation: impl Future<Output = Result<(), RpcError>>) -> Result<(), RpcError> {
    tokio::time::timeout(TTL, operation)
        .await
        .map_err(|_| fail(EXPIRED))?
}

pub(super) async fn start() -> Result<Value, RpcError> {
    let mut slot = LOGIN
        .try_lock()
        .map_err(|_| fail("GitHub sign-in is starting."))?;
    let caller = wavex_rpc::caller();
    if let Some(previous) = slot.as_ref().filter(|p| !p.task.is_finished()) {
        if previous.caller != caller {
            return Err(fail(
                "Another computer is already signing in. Try again later.",
            ));
        }
        // A new explicit start supersedes a dialog that was closed.
        previous.task.abort();
    }
    let mut child = gh()?
        .args([
            "auth",
            "login",
            "--hostname",
            "github.com",
            "--web",
            "--git-protocol",
            "https",
        ])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| fail("Install GitHub CLI (gh) on the destination computer first."))?;
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(b"\n").await;
    }
    let mut stderr = child.stderr.take().ok_or_else(|| fail(EXPIRED))?;
    let code = read_code(&mut stderr).await?;
    let task = tokio::spawn(bounded(async move {
        let drain = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
        if drain.is_err() || !child.wait().await.is_ok_and(|s| s.success()) || !signed_in().await? {
            return Err(fail(EXPIRED));
        }
        if !gh()?
            .args(["auth", "setup-git", "--hostname", "github.com"])
            .status()
            .await
            .is_ok_and(|s| s.success())
        {
            return Err(fail(
                "Signed in, but gh could not configure Git on this computer.",
            ));
        }
        Ok(())
    }));
    let id = uuid::Uuid::new_v4().to_string();
    *slot = Some(Pending {
        id: id.clone(),
        caller,
        task,
    });
    Ok(json!({"code":code, "flow":id}))
}

pub(super) async fn poll(flow: Option<&str>) -> Result<Value, RpcError> {
    let mut slot = LOGIN.lock().await;
    let pending = slot
        .as_ref()
        .filter(|p| Some(p.id.as_str()) == flow && p.caller == wavex_rpc::caller())
        .ok_or_else(|| fail(EXPIRED))?;
    if !pending.task.is_finished() {
        return Ok(json!({"pending":true}));
    }
    let finished = slot.take().ok_or_else(|| fail(EXPIRED))?;
    finished.task.await.map_err(|_| fail(EXPIRED))??;
    Ok(json!({"signedIn":true}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn login_expires_without_a_browser_response() {
        let start = tokio::time::Instant::now();
        let err = bounded(std::future::pending()).await.unwrap_err();
        assert!(err.to_string().contains(EXPIRED));
        assert_eq!(start.elapsed(), TTL);
    }

    #[tokio::test]
    async fn only_the_gh_device_code_is_accepted() {
        let mut raw = b"example ignored\n! First copy your one-time code: A123-BCDE\r\nhttps://untrusted.invalid/\n".as_slice();
        assert_eq!(read_code(&mut raw).await.unwrap(), "A123-BCDE");
        for bad in [
            "abcd-EFGH",
            "AAAA-BCDE more",
            "AAAA-BCDE\nsecret",
            "AAAA-BCDE1",
            "AAAA-BC_D",
            "AAAA BCDE",
            "AAAA-BCD",
        ] {
            assert!(user_code(&format!("! First copy your one-time code: {bad}")).is_none());
        }
        let mut raw =
            b"trace: ! First copy your one-time code: A123-BCDE\ntoken: not-a-code\n".as_slice();
        let err = read_code(&mut raw).await.unwrap_err();
        assert!(!err.to_string().contains("not-a-code"));
    }

    #[tokio::test]
    async fn only_the_initiator_can_poll_and_success_is_consumed() {
        let task = tokio::spawn(async { Ok(()) });
        while !task.is_finished() {
            tokio::task::yield_now().await;
        }
        *LOGIN.lock().await = Some(Pending {
            id: "flow".into(),
            caller: Caller::Local,
            task,
        });
        assert!(poll(None).await.is_err());
        assert!(
            wavex_rpc::with_caller(Caller::peer(Some("other".into())), poll(Some("flow")))
                .await
                .is_err()
        );
        assert_eq!(poll(Some("flow")).await.unwrap(), json!({"signedIn":true}));
        assert!(poll(Some("flow")).await.is_err());
    }
}
