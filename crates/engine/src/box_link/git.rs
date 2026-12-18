use super::*;
use std::{collections::BTreeMap, process::Stdio};
use tokio::process::Command;

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Settings {
    remotes: BTreeMap<String, String>,
    identity: BTreeMap<String, String>,
    credentials: Credentials,
    upstream: Option<(String, String)>,
    pub(super) defaults: BTreeMap<String, String>,
    #[serde(skip)]
    pub(super) missing: bool,
}

pub(super) fn command(path: &Path) -> Command {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    #[cfg(test)]
    cmd.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", path.join(".unused"))
        .env("HOME", path).env("XDG_CONFIG_HOME", path);
    cmd.current_dir(path).stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true)
        .env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1").env("GIT_LFS_SKIP_SMUDGE", "1")
        .args(["-c", "core.longpaths=true", "-c", "core.fsmonitor=false"]);
    cmd
}

pub(super) async fn output(cmd: &mut Command) -> anyhow::Result<Vec<u8>> {
    let out = cmd.output().await?;
    anyhow::ensure!(out.status.success(), "Git could not prepare the Box project.");
    Ok(out.stdout)
}

pub(super) async fn git(path: &Path, args: &[&str]) -> anyhow::Result<String> {
    Ok(String::from_utf8(output(command(path).args(args)).await?)?.trim_end_matches(['\r','\n']).into())
}

fn https(remote: &str) -> Option<(String, String)> {
    let ssh = remote.starts_with("ssh://");
    let raw = if let Some((host, path)) = remote.strip_prefix("git@").and_then(|s| s.split_once(':')) {
        format!("https://{host}/{path}")
    } else {
        remote.into()
    };
    let url = reqwest::Url::parse(&raw).ok()?;
    if !matches!(url.scheme(), "ssh" | "https") || url.path().len() < 2
        || url.query().is_some() || url.fragment().is_some() || raw.contains(['\\','\r','\n']) {
        return None;
    }
    let mut host = url.host_str()?.to_owned();
    if !ssh && let Some(port) = url.port() {
        host.push_str(&format!(":{port}"));
    }
    Some((host.clone(), format!("https://{host}{}",url.path())))
}

#[async_trait::async_trait]
pub(super) trait Login: Send + Sync {
    async fn lookup(&self, host: &str) -> Option<(String, String)>;
}

#[cfg(not(test))]
pub(super) struct SystemLogin;

#[cfg(not(test))]
#[async_trait::async_trait]
impl Login for SystemLogin {
    async fn lookup(&self, host: &str) -> Option<(String, String)> {
        let dir = tempfile::tempdir().ok()?;
        let mut cmd = command(dir.path());
        cmd.env("GCM_INTERACTIVE", "never").env("GCM_GUI_PROMPT", "0")
            .env("GIT_ASKPASS", "false").env("SSH_ASKPASS", "false")
            .env("GH_PROMPT_DISABLED", "1")
            .args(["-c", "credential.interactive=false", "credential", "fill"])
            .stdin(Stdio::piped()).stdout(Stdio::piped());
        let fill = async {
            let mut child = cmd.spawn().ok()?;
            child.stdin.take()?.write_all(format!("protocol=https\nhost={host}\n\n").as_bytes()).await.ok()?;
            let reply = child.wait_with_output().await.ok()?;
            if !reply.status.success() { return None; }
            let text = String::from_utf8(reply.stdout).ok()?;
            let field = |prefix| text.lines().find_map(|s| s.strip_prefix(prefix)).filter(|s| !s.is_empty()).map(str::to_owned);
            Some((field("username=")?, field("password=")?))
        };
        if let Ok(Some(pair)) = timeout(Duration::from_secs(8), fill).await {
            return Some(pair);
        }
        let mut gh = Command::new("gh");
        #[cfg(windows)]
        gh.creation_flags(0x08000000);
        gh.current_dir(dir.path()).kill_on_drop(true).stdin(Stdio::null()).stderr(Stdio::null())
            .env("GH_PROMPT_DISABLED", "1").args(["auth", "token", "--hostname", host]);
        let token = String::from_utf8(timeout(Duration::from_secs(5), output(&mut gh)).await.ok()?.ok()?).ok()?;
        (!token.trim().is_empty()).then(|| ("x-access-token".into(), token.trim().into()))
    }
}

fn encode(value: &str) -> String {
    value.bytes().map(|b| if b.is_ascii_alphanumeric() {
        (b as char).to_string()
    } else {
        format!("%{b:02X}")
    }).collect()
}

pub(super) type Hosts = std::collections::BTreeSet<String>;
pub(super) type Credentials = BTreeMap<String, String>;

pub(super) async fn lookup(hosts: &Hosts, login: &dyn Login) -> Credentials {
    let mut credentials = Credentials::new();
    for host in hosts {
        if https(&format!("https://{host}/repo")).is_some_and(|(h,_)| h == *host)
            && let Some((user, pass)) = login.lookup(host).await {
            credentials.insert(host.clone(), format!("https://{}:{}@{host}", encode(&user), encode(&pass)));
        }
    }
    credentials
}

pub(super) fn guest_command(path: &Path, home: &Path) -> Command {
    let mut cmd = command(path);
    cmd.env("HOME", home).env("XDG_CONFIG_HOME", home.join(".config"))
        .env("GIT_CONFIG_GLOBAL", home.join(".gitconfig"));
    cmd
}

fn hash(line: &str) -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(line.as_bytes()))
}

pub(super) fn update(home: &Path, credentials: Credentials) -> anyhow::Result<()> {
    let store = home.join(".wavex-box-credentials");
    let managed = home.join(".wavex-box-managed");
    let previous: Hosts = match std::fs::read(&managed) {
        Ok(data) => serde_json::from_slice(&data)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Hosts::new(),
        Err(e) => return Err(e.into()),
    };
    let contents = match std::fs::read_to_string(&store) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let mut lines = String::new();
    for line in contents.lines().filter(|s| !previous.contains(&hash(s))) {
        lines.push_str(line);
        lines.push('\n');
    }
    let mut next = Hosts::new();
    for (host, line) in credentials {
        anyhow::ensure!(!line.contains(['\n','\r']) && line.starts_with("https://")
            && line.ends_with(&format!("@{host}")), "Invalid Git login.");
        if lines.lines().any(|s| s.ends_with(&format!("@{host}"))) { continue; }
        next.insert(hash(&line));
        lines.push_str(&line);
        lines.push('\n');
    }
    crate::runner::write_private_atomic(&store, lines.as_bytes())?;
    crate::runner::write_private_atomic(&managed, &serde_json::to_vec(&next)?)?;
    Ok(())
}

pub(super) const GIT_INTERVAL: Duration = Duration::from_secs(30 * 60);

pub(super) async fn refresh(mux: &Mux, hosts: &Hosts, login: Option<&dyn Login>, due: &mut tokio::time::Instant) -> anyhow::Result<()> {
    let Some(login) = login.filter(|_| !hosts.is_empty()) else {
        return std::future::pending().await;
    };
    loop {
        tokio::time::sleep_until(*due).await;
        *due = tokio::time::Instant::now() + GIT_INTERVAL;
        let credentials = lookup(hosts, login).await;
        let mut stream = mux.open("grants:git",false).await?;
        write_bytes(&mut stream, &serde_json::to_vec(&credentials)?).await?;
        stream.shutdown().await?;
        anyhow::ensure!(timeout(Duration::from_secs(10), stream.read_u8()).await?? == 1, "The Box rejected its Git sign-in.");
    }
}

// Git approves every successful push with every helper. Do not copy the
// parent's expiring password into the guest's persistent personal store.
const PERSONAL_HELPER: &str = r#"!f() {
    if test "$1" != store; then git credential-store "$1"; return; fi
    request=$(cat)
    managed=$(printf '%s\n\n' "$request" | git credential-store --file="$HOME/.wavex-box-credentials" get)
    if test -n "$managed"; then
        password=$(printf '%s\n' "$managed" | sed -n 's/^password=//p')
        case "
$request
" in *"
password=$password
"*) return 0;; esac
    fi
    printf '%s\n\n' "$request" | git credential-store store
}; f"#;

impl Settings {
    pub(super) fn hosts(&self) -> Hosts {
        self.remotes.values().filter_map(|url| https(url).map(|p| p.0)).collect()
    }

    pub(super) async fn collect(path: &Path, branch: &str, login: Option<&dyn Login>) -> anyhow::Result<Self> {
        let mut settings = Self::default();
        for key in ["user.name", "user.email"] {
            if let Ok(value) = git(path, &["config", "--get", key]).await {
                settings.identity.insert(key.into(), value);
            }
        }
        for name in git(path, &["remote"]).await?.lines() {
            if !valid_remote(name) { continue; }
            let url = git(path, &["remote", "get-url", name]).await?;
            let Some((_, remote)) = https(&url) else { continue };
            settings.remotes.insert(name.into(), remote);
            let prefix = format!("refs/remotes/{name}/");
            let default = git(path, &["symbolic-ref", &format!("{prefix}HEAD")]).await
                .unwrap_or_else(|_| format!("{prefix}main"));
            if default.starts_with(&prefix) && let Ok(oid) = git(path, &["rev-parse","--verify",&default]).await {
                settings.defaults.insert(default, oid);
            }
        }
        if let (Ok(remote),Ok(merge)) = (
            git(path, &["config","--get",&format!("branch.{branch}.remote")]).await,
            git(path, &["config","--get",&format!("branch.{branch}.merge")]).await
        ) && settings.remotes.contains_key(&remote) && merge.starts_with("refs/heads/") {
            settings.upstream = Some((remote,merge));
        }
        if let Some(login) = login {
            let hosts = settings.hosts();
            settings.credentials = lookup(&hosts,login).await;
            settings.missing = settings.credentials.len() != hosts.len();
        }
        Ok(settings)
    }

    pub(super) async fn install(&self, path: &Path, home: &Path, branch: &str) -> anyhow::Result<()> {
        git(path, &["remote", "remove", "origin"]).await?;
        for key in ["user.name", "user.email"] {
            if let Some(value) = self.identity.get(key) {
                output(guest_command(home,home).args(["config","--global",key,value])).await?;
            }
        }
        output(guest_command(home,home).args(["config","--global","push.autoSetupRemote","true"])).await?;
        for (name, remote) in &self.remotes {
            let (_, url) = https(remote).ok_or_else(|| anyhow::anyhow!("Invalid remote."))?;
            anyhow::ensure!(valid_remote(name) && &url == remote, "Invalid remote.");
            git(path, &["remote", "add", name, &url]).await?;
        }
        if let Some((remote,merge)) = &self.upstream {
            anyhow::ensure!(self.remotes.contains_key(remote) && merge.starts_with("refs/heads/"), "Invalid upstream.");
            for (key,value) in [("remote",remote), ("merge",merge)] {
                git(path,&["config","--local",&format!("branch.{branch}.{key}"),value]).await?;
            }
        }
        for (reference, head) in &self.defaults {
            anyhow::ensure!(reference.starts_with("refs/remotes/") && head.bytes().all(|c| c.is_ascii_hexdigit()), "Invalid remote branch.");
            git(path,&["update-ref",reference,head]).await?;
        }
        if !self.remotes.is_empty() {
            // Personal Git sign-ins take precedence and are saved separately.
            for args in [
                vec!["config","--global","--replace-all","credential.helper",""],
                vec!["config","--global","--add","credential.helper",PERSONAL_HELPER],
                vec!["config","--global","--add","credential.helper",
                    r#"!f() { if test "$1" = get; then git credential-store --file="$HOME/.wavex-box-credentials" get; fi; }; f"#],
            ] {
                output(guest_command(home,home).args(args)).await?;
            }
            let home = home.to_owned();
            let credentials = self.credentials.clone();
            tokio::task::spawn_blocking(move || update(&home, credentials)).await??;
        }
        Ok(())
    }
}

fn valid_remote(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('-')
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}
