use super::*;
use sha2::{Digest, Sha256};
use tokio::process::Command;

const VERSION: &str = "0.8.5";
const UNSUPPORTED: &str = "Boxes need a 64-bit Windows PC, a Mac with Apple silicon, or Linux.";
const DOWNLOAD: &str = "Wavex couldn't install the Box runtime.";
const INSPECT: &str = "Wavex couldn't check the local Boxes.";

fn release() -> Result<(&'static str, &'static str), String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok(("windows-x86_64.zip", "453730bfba43457fcc1b635a6c419078fe839d4175e8389bf79e53ea2ffd9922")),
        ("macos", "aarch64") => Ok(("darwin-aarch64.tar.gz", "5dc0644162ea8793f9e6e37c5162315d7b727f0adbf4019147f7734d191fdbe9")),
        ("linux", "x86_64") => Ok(("linux-x86_64.tar.gz", "2c1148cdc22d158a12e825fa597dda43234cce50d86134ed1f6d6ab23f630a2b")),
        ("linux", "aarch64") => Ok(("linux-aarch64.tar.gz", "ecdaee4176898c22770769d346ad8710eb9b0b68afd643df1bd6a29b1cea281d")),
        _ => Err(UNSUPPORTED.into()),
    }
}

fn quiet(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    cmd.kill_on_drop(true).stdin(std::process::Stdio::null());
    cmd
}

// Guest stderr and CLI diagnostics may echo paths, URLs or arbitrary guest data.
// Keep only known diagnostic words. Never forward the command line.
fn diagnostic(bytes: &[u8]) -> String {
    let mut result = String::new();
    let mut hidden = false;
    for word in String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).split_whitespace() {
        let lower = word.trim_matches([':', '.', ',', '(', ')']).to_ascii_lowercase();
        let safe = matches!(lower.as_str(),
            "error" | "warning" | "failed" | "failure" | "cannot" | "could" | "not" | "no" |
            "to" | "is" | "on" | "at" | "for" | "in" | "or" | "the" | "a" | "of" | "with" |
            "permission" | "access" | "denied" | "refused" | "invalid" | "missing" | "unsupported" |
            "connection" | "network" | "address" | "port" | "bind" | "already" | "use" | "busy" |
            "memory" | "disk" | "space" | "left" | "device" | "file" | "directory" | "found" |
            "image" | "pull" | "download" | "timeout" | "timed" | "out" | "available" | "unavailable" |
            "runtime" | "kvm" | "whp" | "hypervisor" | "virtualization" | "kernel" | "libkrunfw" |
            "sandbox" | "snapshot" | "checkpoint" | "exists" | "running" | "stopped" | "start" |
            "create" | "remove" | "restore" | "mount" | "configure" | "open" | "read" | "write" |
            "exit" | "code" | "status" | "process" | "command" | "msb");
        if hidden && !safe { continue; }
        hidden = !safe;
        let part = if safe { lower.as_str() } else { "[redacted]" };
        if result.len() + part.len() + 1 > 2048 { break; }
        if !result.is_empty() { result.push(' '); }
        result.push_str(part);
    }
    result
}

#[cfg(debug_assertions)]
fn dev_edge() -> Result<Option<(String, String)>, String> {
    let Ok(value) = std::env::var("WAVEX_BOX_DEV_EDGE") else { return Ok(None) };
    let invalid = "The Box development edge needs an HTTP or HTTPS origin.";
    let url = reqwest::Url::parse(&value).map_err(|_| invalid)?;
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty()
        || url.password().is_some() || url.query().is_some() || url.fragment().is_some() || url.path() != "/" {
        return Err(invalid.into());
    }
    let port = url.port_or_known_default().ok_or(invalid)?;
    let target = match url.host_str().ok_or(invalid)? {
        "host.microsandbox.internal" => "host",
        host if host.contains('.') && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b,b'.'|b'-')) => host,
        _ => return Err(invalid.into()),
    };
    Ok(Some((url.origin().ascii_serialization(), format!("allow@{target}:tcp:{port},allow@public,allow@dns"))))
}

pub(super) fn edge(origin: &str) -> Result<String, String> {
    #[cfg(debug_assertions)]
    if let Some((origin, _)) = dev_edge()? { return Ok(origin); }
    Ok(origin.into())
}

fn network() -> Result<String, String> {
    #[cfg(debug_assertions)]
    if let Some((_, policy)) = dev_edge()? { return Ok(policy); }
    Ok("allow@public,allow@dns".into())
}

fn template() -> String {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("WAVEX_BOX_DEV_ENGINE") {
        let stamp = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok());
        let hash = format!("{:x}", Sha256::digest(format!("{path:?}-{stamp:?}")));
        return format!("wavex-ubuntu2404-dev-v4-{}", &hash[..16]);
    }
    format!("wavex-ubuntu2404-v4-{}", env!("CARGO_PKG_VERSION").replace('.', "-"))
}

impl Runtime {
    fn runtime_dir(&self) -> PathBuf {
        self.root.join("runtime").join(VERSION)
    }

    fn binary(&self) -> PathBuf {
        self.runtime_dir().join("bin").join(if cfg!(windows) { "msb.exe" } else { "msb" })
    }

    pub fn available(&self) -> Result<(), String> {
        release()?;
        if cfg!(target_os = "linux") && !Path::new("/dev/kvm").exists() {
            return Err("Boxes need KVM, and it isn't available. Check that virtualization is on in the firmware settings.".into());
        }
        Ok(())
    }

    pub fn prepared(&self) -> bool {
        self.binary().is_file() && self.root.join(template()).is_file()
    }

    async fn download(&self) -> Result<(), String> {
        self.available()?;
        if self.binary().is_file() { return Ok(()); }
        let (file, hash) = release()?;
        let url = format!("https://github.com/superradcompany/microsandbox/releases/download/v{VERSION}/microsandbox-{file}");
        let bytes = reqwest::Client::new().get(url).timeout(Duration::from_secs(300))
            .send().await.and_then(reqwest::Response::error_for_status).map_err(|_| DOWNLOAD)?
            .bytes().await.map_err(|_| DOWNLOAD)?;
        if format!("{:x}", Sha256::digest(&bytes)) != hash {
            return Err("The Box runtime failed its integrity check.".into());
        }
        let parent = self.root.join("runtime");
        std::fs::create_dir_all(&parent).map_err(|_| DOWNLOAD)?;
        let tmp = tempfile::tempdir_in(&parent).map_err(|_| DOWNLOAD)?;
        let archive = tmp.path().join(file);
        std::fs::write(&archive, bytes).map_err(|_| DOWNLOAD)?;
        let out = tmp.path().join("out");
        std::fs::create_dir(&out).map_err(|_| DOWNLOAD)?;
        let tar = if cfg!(windows) {
            PathBuf::from(std::env::var_os("SystemRoot").ok_or(DOWNLOAD)?).join("System32").join("tar.exe")
        } else {
            PathBuf::from("/usr/bin/tar")
        };
        let status = quiet(&tar).arg("-xf").arg(archive).arg("-C").arg(&out)
            .output().await.map_err(|_| DOWNLOAD)?;
        if !status.status.success() { return Err(DOWNLOAD.into()); }
        for item in std::fs::read_dir(&out).map_err(|_| DOWNLOAD)?.flatten() {
            let name = item.file_name();
            let name = name.to_string_lossy();
            let folder = if name.starts_with("libkrunfw") { "lib" } else if name.starts_with("msb") { "bin" } else { continue };
            let dir = out.join(folder);
            std::fs::create_dir_all(&dir).map_err(|_| DOWNLOAD)?;
            std::fs::rename(item.path(), dir.join(name.as_ref())).map_err(|_| DOWNLOAD)?;
        }
        #[cfg(target_os = "macos")]
        for item in std::fs::read_dir(out.join("lib")).map_err(|_| DOWNLOAD)?.flatten() {
            if item.file_name().to_string_lossy().starts_with("libkrunfw.") {
                let _ = std::os::unix::fs::symlink(item.file_name(),out.join("lib/libkrunfw.dylib"));
            }
        }
        #[cfg(target_os = "linux")]
        for item in std::fs::read_dir(out.join("lib")).map_err(|_| DOWNLOAD)?.flatten() {
            let file = item.file_name();
            let name = file.to_string_lossy();
            if let Some(version) = name.strip_prefix("libkrunfw.so.") {
                let abi = version.split('.').next().unwrap_or_default();
                for alias in [format!("libkrunfw.so.{abi}"), "libkrunfw.so".into()] {
                    let _ = std::os::unix::fs::symlink(&file, out.join("lib").join(alias));
                }
            }
        }
        if !out.join("bin").join(self.binary().file_name().unwrap()).is_file() || !out.join("lib").is_dir() {
            return Err(DOWNLOAD.into());
        }
        std::fs::rename(out, self.runtime_dir()).map_err(|_| DOWNLOAD.to_owned())
    }

    async fn msb(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        let home = self.root.join("msb");
        std::fs::create_dir_all(&home).map_err(|_| INSPECT)?;
        let mut cmd = quiet(&self.binary());
        cmd.env("MSB_HOME", &home).env("LD_LIBRARY_PATH", self.runtime_dir().join("lib"))
            .env("DYLD_LIBRARY_PATH", self.runtime_dir().join("lib")).args(args);
        let result = tokio::time::timeout(Duration::from_secs(900), cmd.output()).await
            .map_err(|_| "The local Box took too long to respond.")?
            .map_err(|_| "The Box runtime couldn't start.")?;
        if !result.status.success() {
            tracing::warn!(operation = args[0], status = %result.status, stderr = %diagnostic(&result.stderr), "Box runtime command failed");
            return Err(match args[0] {
                "create" => "Wavex couldn't create the Box. Check virtualization, memory and disk space.",
                "exec" => "A setup command failed in the Box.",
                "copy" => "Wavex couldn't copy a file to the Box.",
                "snap" => "Wavex couldn't access the template snapshot.",
                "stop" => "The Box couldn't stop.",
                "rm" => "The Box couldn't be removed.",
                "start" => "The Box couldn't start.",
                _ => INSPECT,
            }.into());
        }
        Ok(result.stdout)
    }

    async fn machines(&self) -> Result<Vec<Value>, String> {
        serde_json::from_slice(&self.msb(&["ls","--format","json"]).await?).map_err(|_| INSPECT.into())
    }

    pub async fn local_running(&self, id: &str) -> Result<bool, String> {
        Ok(self.machines().await?.iter().any(|m| m["name"] == id && m["status"] == "Running"))
    }

    async fn copy(&self, id: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
        let temp = tempfile::tempdir_in(&self.root).map_err(|_| SAVE)?;
        let path = temp.path().join("input");
        private(&path, bytes)?;
        self.msb(&["copy", path.to_str().ok_or(SAVE)?, &format!("{id}:{name}")]).await?;
        Ok(())
    }

    async fn install_engine(&self, name: &str) -> Result<(), String> {
        #[cfg(debug_assertions)]
        if let Some(path) = std::env::var_os("WAVEX_BOX_DEV_ENGINE") {
            let path = std::fs::canonicalize(path).map_err(|_| "The development engine archive is missing.")?;
            let path = path.to_str().ok_or("The development engine path is invalid.")?;
            let path = path.strip_prefix(r"\\?\").unwrap_or(path);
            let app = "/home/wavex/.wavex/app/current";
            self.msb(&["copy", path, &format!("{name}:/root/box/dev.tar.gz")]).await?;
            self.msb(&["exec", name, "--", "mkdir", "-p", app]).await?;
            self.msb(&["exec", name, "--", "tar", "xzf", "/root/box/dev.tar.gz", "--strip-components=1", "-C", app]).await?;
            self.msb(&["exec", name, "--", "rm", "/root/box/dev.tar.gz"]).await?;
            self.msb(&["exec", name, "--", "test", "-x", &format!("{app}/wavex-engine")]).await?;
            self.msb(&["exec", name, "--", &format!("{app}/wavex"), "--version"]).await?;
            return Ok(());
        }
        self.msb(&["exec", name, "--", "sh", "/tmp/install", &edge(&self.edge)?, env!("CARGO_PKG_VERSION")]).await?;
        Ok(())
    }

    pub async fn prepare(&self, progress: &(dyn Fn(BoxStep) + Sync)) -> Result<(), String> {
        let _one = self.build.lock().await;
        progress(BoxStep::Runtime);
        self.download().await?;
        progress(BoxStep::Template);
        let group = template();
        let groups: Vec<Value> = serde_json::from_slice(&self.msb(&["snap","ls","--format","json"]).await?).map_err(|_| INSPECT)?;
        let name = format!("{group}-base");
        self.local_delete(&name).await?;
        if !groups.iter().any(|g| g["name"] == group) {
            self.memory(4096)?;
            let cpu = cpu_limit().min(4).to_string();
            let policy = network()?;
            let result = async {
                self.msb(&["create","ubuntu:24.04","--name",&name,"-c",&cpu,"-m","4G","--root-disk","40G",
                    "--mount-owned","/var/lib/docker:kind=disk,size=20G",
                    "--net-default-egress","deny","--net-rule",&policy,"-q"]).await?;
                for (file, script) in scripts() {
                    self.copy(&name, file, script.as_bytes()).await?;
                }
                self.msb(&["exec",&name,"--","sh","/tmp/prepare"]).await?;
                self.msb(&["exec",&name,"--","install","-m","600","/tmp/supervise.py","/root/box/supervise.py"]).await?;
                self.install_engine(&name).await?;
                self.msb(&["stop",&name]).await?;
                self.msb(&["snap","create",&group,"--sandbox",&name,"--name","v1","-q"]).await?;
                Ok::<_, String>(())
            }.await;
            self.local_delete(&name).await?;
            result?;
        }
        private(&self.root.join(&group), b"ready")?;
        for old in groups.iter().filter_map(|g| g["name"].as_str())
            .filter(|n| n.starts_with("wavex-ubuntu2404-") && *n != group && !n.contains(['/', '\\'])) {
            if self.msb(&["snap","rm",old,"--all"]).await.is_ok() {
                let _ = std::fs::remove_file(self.root.join(old));
            }
        }
        Ok(())
    }

    pub async fn local_create(&self, id: &str, port: u16, agent: Option<(&Path, &str)>) -> Result<(), String> {
        let settings = self.settings();
        self.memory(settings.memory_mb)?;
        let mut args = vec!["create","--from-snapshot"];
        let group = template();
        let cpus = settings.cpus.to_string();
        let memory = format!("{}M",settings.memory_mb);
        let publish = format!("127.0.0.1:{port}:{PORT}");
        args.extend([&group,"--name",id,"-c",&cpus,"-m",&memory,"-p",&publish,"-q"]);
        let policy = network()?;
        args.extend(["--net-default-egress", "deny", "--net-rule", &policy]);
        let mount;
        if let Some((folder, agent)) = agent {
            mount = format!("{}:/home/wavex/.wavex/{}/{agent}:uid=1000,gid=1000",folder.to_str().ok_or(SAVE)?,wavex_proto::AGENT_WORKSPACES_DIR);
            args.extend(["-v",&mount]);
        }
        self.msb(&args).await?;
        Ok(())
    }

    pub(super) async fn local_install_session(&self, id: &str, session: &[u8], key: &[u8]) -> Result<(), String> {
        self.copy(id,"/root/box/session",session).await?;
        self.copy(id,"/root/box/link",key).await
    }

    pub(super) async fn local_exists(&self, id: &str) -> Result<bool, String> {
        Ok(self.machines().await?.iter().any(|m| m["name"] == id))
    }

    pub(super) async fn local_provisioned(&self, id: &str) -> Result<bool, String> {
        if !self.local_exists(id).await? { return Ok(false); }
        self.local_boot(id).await?;
        let reply = self.msb(&["exec", id, "--", "python3", "-c", ENROLLMENT, "installed"]).await?;
        match String::from_utf8_lossy(&reply).trim() {
            "True" => Ok(true),
            "False" => Ok(false),
            _ => Err(ENROLLMENT_CHECK.into()),
        }
    }

    pub(super) async fn local_enrollment(&self, id: &str) -> Result<u64, String> {
        let reply = self.msb(&["exec", id, "--", "python3", "-c", ENROLLMENT, "print"]).await?;
        let status = String::from_utf8_lossy(&reply).trim().parse().map_err(|_| ENROLLMENT_CHECK)?;
        if status != 0 && enrollment_error(status).is_none() { return Err(ENROLLMENT_CHECK.into()); }
        Ok(status)
    }

    pub(super) async fn local_retry(&self, id: &str, edge: &dyn SandboxEdge, parent: &str) -> Result<(), String> {
        self.local_boot(id).await?;
        if self.local_enrollment(id).await? != 0 {
            let code = edge.issue(id, parent, "").await?;
            self.copy(id, "/root/box/renew", code.as_bytes()).await?;
            self.msb(&["exec", id, "--", "python3", "-c", ENROLLMENT, "renew"]).await?;
        }
        self.local_launch(id).await
    }

    async fn local_boot(&self, id: &str) -> Result<(), String> {
        if !self.local_running(id).await? {
            self.memory(self.settings().memory_mb)?;
            self.msb(&["start",id]).await?;
        }
        Ok(())
    }

    pub async fn local_start(&self, id: &str) -> Result<(), String> {
        self.local_boot(id).await?;
        self.local_launch(id).await
    }

    async fn local_launch(&self, id: &str) -> Result<(), String> {
        self.msb(&["exec","-d",id,"--","python3","/root/box/supervise.py"]).await?;
        Ok(())
    }

    pub async fn quiesce(&self, id: &str) -> bool {
        self.msb(&["exec", id, "--", "python3", "/root/box/supervise.py", "--quiesce"]).await.is_ok()
    }

    pub async fn local_stop(&self, id: &str) -> Result<(), String> {
        if self.local_running(id).await? { self.msb(&["stop",id]).await?; }
        Ok(())
    }

    pub async fn local_delete(&self, id: &str) -> Result<(), String> {
        if self.binary().exists() && self.local_exists(id).await? {
            self.msb(&["rm","-f",id]).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn boxes_diagnostics_omit_untrusted_text_and_stay_under_two_kib() {
        let diagnostic = super::diagnostic("Error: permission denied https://example.invalid/path cbk_fixture password=?\n".repeat(300).as_bytes());
        assert!(diagnostic.starts_with("error permission denied [redacted]"));
        assert!(!diagnostic.contains("fixture") && !diagnostic.contains("password") && !diagnostic.contains("example"));
        assert!(diagnostic.len() <= 2048);
    }
}
