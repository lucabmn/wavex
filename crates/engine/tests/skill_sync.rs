//! Two isolated home directories, real RPC, registry sockets and HTTP transfers.
//! Each child gets its own environment so no test touches the developer's skills.
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    process::{Child, Command},
};
use wavex_engine::{EdgeConfig, EngineCore, HarnessRegistry};
use wavex_rpc::{RpcReply, RpcService, methods};
use wavex_sync::registry::mock_server::MockRegistryServer;

const KEY: &str = "agents:guide.md";
const FILE: &str = ".agents/skills/guide.md";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn device() {
    let Ok(url) = std::env::var("SKILL_TEST_EDGE") else {
        return;
    };
    let home = PathBuf::from(std::env::var_os("SKILL_TEST_HOME").unwrap());
    let core = EngineCore::assemble_with_identity(
        &home.join("data"),
        Arc::new(HarnessRegistry::new()),
        wavex_proto::HarnessId::Mock,
        Some(EdgeConfig::with_static_token(url, "test")),
        "org1",
        &std::env::var("SKILL_TEST_USER").unwrap(),
    )
    .unwrap();
    let rpc = core.rpc_service();
    let mut lines = std::io::stdin().lines();
    while let Some(Ok(line)) = lines.next() {
        if line == "stop" {
            break;
        }
        let params = serde_json::from_str(&line).unwrap();
        let RpcReply::Value(result) = rpc.handle(methods::SKILL_SYNC, params).await.unwrap() else {
            panic!()
        };
        println!("RESULT {result}");
        std::io::Write::flush(&mut std::io::stdout()).unwrap();
    }
    core.shutdown().await;
}

struct Device {
    child: Child,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
}
impl Device {
    fn start(home: &Path, url: &str, user: &str) -> Self {
        fs::create_dir_all(home.join(".agents/skills")).unwrap();
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        for key in [
            "CLAUDE_CONFIG_DIR",
            "GEMINI_HOME",
            "XDG_CONFIG_HOME",
            "PI_CODING_AGENT_DIR",
            "HERMES_HOME",
        ] {
            cmd.env_remove(key);
        }
        let mut child = cmd
            .args(["--exact", "device", "--nocapture"])
            .env("SKILL_TEST_EDGE", url)
            .env("SKILL_TEST_USER", user)
            .env("SKILL_TEST_HOME", home)
            .env("HOME", home)
            .env("USERPROFILE", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        Self { child, lines }
    }
    async fn call(&mut self, params: Value) -> Value {
        self.child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(format!("{params}\n").as_bytes())
            .await
            .unwrap();
        loop {
            let line = self
                .lines
                .next_line()
                .await
                .unwrap()
                .expect("engine exited");
            if let Some((_, data)) = line.split_once("RESULT ") {
                return serde_json::from_str(data).unwrap();
            }
        }
    }
    async fn sync(&mut self) -> Value {
        self.call(json!({"action":"syncNow"})).await
    }
    async fn stop(mut self) {
        self.child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(b"stop\n")
            .await
            .unwrap();
        assert!(self.child.wait().await.unwrap().success());
    }
}

type Blobs = Arc<tokio::sync::Mutex<HashMap<String, Vec<u8>>>>;

async fn serve(mut socket: TcpStream, registry: String, blobs: Blobs) -> std::io::Result<()> {
    let mut buf = [0; 4096];
    let n = socket.peek(&mut buf).await?;
    if buf[..n].starts_with(b"GET /registry/org1/ws") {
        let mut target = TcpStream::connect(registry).await?;
        tokio::io::copy_bidirectional(&mut socket, &mut target).await?;
        return Ok(());
    }
    let mut stream = BufReader::new(socket);
    let mut first = String::new();
    stream.read_line(&mut first).await?;
    let mut len = 0;
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line).await? == 0 || line == "\r\n" {
            break;
        }
        if let Some(s) = line.to_lowercase().strip_prefix("content-length: ") {
            len = s.trim().parse().unwrap();
        }
    }
    let mut buf = vec![0; len];
    stream.read_exact(&mut buf).await?;
    let path = first.split_whitespace().nth(1).unwrap_or("");
    let reply = if path.starts_with("/skills/blobs/") {
        if first.starts_with("PUT ") {
            blobs.lock().await.insert(path.to_owned(), buf);
            Some(vec![])
        } else {
            blobs.lock().await.get(path).cloned()
        }
    } else {
        None
    };
    let status = if reply.is_some() {
        "200 OK"
    } else {
        "404 Not Found"
    };
    let data = reply.unwrap_or_default();
    let mut socket = stream.into_inner();
    socket
        .write_all(
            format!(
                "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                data.len()
            )
            .as_bytes(),
        )
        .await?;
    socket.write_all(&data).await
}

async fn wait_for(step: &str, mut condition: impl FnMut() -> bool) {
    for _ in 0..200 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("skill did not converge after {step}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn personal_devices() {
    tokio::time::timeout(Duration::from_secs(120), exercise())
        .await
        .unwrap();
}

async fn exercise() {
    let server = MockRegistryServer::start().await;
    let registry = server.url().trim_start_matches("ws://").to_owned();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let blobs = Blobs::default();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            tokio::spawn(serve(socket, registry.clone(), blobs.clone()));
        }
    });
    let temp = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    let canonical = temp.path().canonicalize().unwrap();
    #[cfg(windows)]
    let canonical = temp.path();
    let (a, b, t) = (
        canonical.join("a"),
        canonical.join("b"),
        canonical.join("team"),
    );
    let mut one = Device::start(&a, &url, "alice");
    let mut two = Device::start(&b, &url, "alice");
    let mut team = Device::start(&t, &url, "team-org1");
    assert_eq!(
        team.call(json!({"action":"status"})).await["reason"],
        "team"
    );
    fs::write(t.join(".agents/skills/team.md"), "private").unwrap();
    assert_eq!(one.sync().await["available"], true);
    assert_eq!(two.sync().await["available"], true);
    let read = |home: &Path| fs::read_to_string(home.join(FILE)).unwrap_or_default();
    let off = one
        .call(json!({"action":"setEnabled","enabled":false}))
        .await;
    assert_eq!(off["enabled"], false);
    fs::write(a.join(FILE), "paused").unwrap();
    one.sync().await;
    assert!(server.row("skills", KEY).is_none());
    fs::remove_file(a.join(FILE)).unwrap();
    one.call(json!({"action":"setEnabled","enabled":true}))
        .await;
    fs::write(a.join(FILE), "one").unwrap();
    wait_for("creation", || read(&b) == "one").await;
    fs::write(b.join(FILE), "two").unwrap();
    wait_for("edit", || read(&a) == "two").await;
    let before = one.call(json!({"action":"versions","key":KEY})).await;
    let version = &before["versions"][0]["id"];
    assert_eq!(before["versions"].as_array().unwrap().len(), 2);
    fs::remove_file(a.join(FILE)).unwrap();
    wait_for("delete", || !b.join(FILE).exists()).await;
    assert_eq!(two.sync().await["removed"][0]["key"], KEY);
    two.call(json!({"action":"restore","key":KEY,"version":version}))
        .await;
    wait_for("restore", || read(&a) == "two").await;
    two.stop().await;
    fs::write(b.join(FILE), "offline").unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    fs::write(a.join(FILE), "newest").unwrap();
    one.sync().await;
    wait_for("online edit", || {
        server
            .row("skills", KEY)
            .is_some_and(|r| r.fields["entry"]["current"]["size"] == 6)
    })
    .await;
    let mut two = Device::start(&b, &url, "alice");
    wait_for("offline conflict", || read(&b) == "newest").await;
    let history = two.call(json!({"action":"versions","key":KEY})).await;
    assert!(
        history["versions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["size"] == 7)
    );
    let local = two
        .call(json!({"action":"setLocalOnly","localOnly":true,"key":KEY}))
        .await;
    assert_eq!(local["skills"][0]["state"], "localOnly");
    fs::write(b.join(FILE), "local").unwrap();
    two.sync().await;
    fs::remove_file(a.join(FILE)).unwrap();
    one.sync().await;
    wait_for("local-only delete", || {
        server
            .row("skills", KEY)
            .is_some_and(|r| r.fields["entry"]["current"].is_null())
    })
    .await;
    assert_eq!(two.sync().await["skills"][0]["state"], "localOnly");
    assert_eq!(read(&b), "local");
    assert!(!t.join(FILE).exists());
    assert!(server.row("skills", "agents:team.md").is_none());
    // Reverse alphabetical dependency order and two hops. The other
    // device must wait for the real folder and must preserve both hops.
    let target = ".codex/skills/real";
    let mid = ".claude/skills/alias";
    let last = ".agents/skills/alias";
    let pause = |local| json!({"action":"setLocalOnly","key":"codex:real","localOnly":local});
    two.call(pause(true)).await;
    fs::create_dir_all(a.join(target)).unwrap();
    fs::write(a.join(target).join("SKILL.md"), "target body").unwrap();
    fs::create_dir_all(a.join(".claude/skills/synced/.bucket-a")).unwrap();
    fs::write(
        a.join(".claude/skills/synced/.bucket-a/SKILL.md"),
        "managed",
    )
    .unwrap();
    #[cfg(windows)]
    {
        junction::create(a.join(target), a.join(mid)).unwrap();
        junction::create(a.join(mid), a.join(last)).unwrap();
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../../.codex/skills/real", a.join(mid)).unwrap();
        std::os::unix::fs::symlink("../../.claude/skills/alias", a.join(last)).unwrap();
    }
    let status = one.sync().await;
    assert!(
        !status["skills"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["key"] == "claude:synced")
    );
    wait_for("link publish", || {
        server.row("skills", "agents:alias").is_some()
    })
    .await;
    let waiting = two.sync().await;
    let link_row = |status: &Value| {
        status["skills"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["key"] == "agents:alias")
            .cloned()
            .unwrap_or_default()
    };
    assert_eq!(link_row(&waiting)["detail"], "link", "{waiting}");
    assert!(fs::symlink_metadata(b.join(last)).is_err());
    let ready = two.call(pause(false)).await;
    assert_eq!(link_row(&ready)["state"], "synced", "{ready}");
    assert_eq!(
        fs::read_to_string(b.join(last).join("SKILL.md")).unwrap(),
        "target body"
    );
    let hop = fs::read_link(b.join(last)).unwrap();
    #[cfg(windows)]
    assert_eq!(dunce::simplified(&hop), dunce::simplified(&b.join(mid)));
    #[cfg(unix)]
    assert_eq!(hop, b.join(mid));
    assert!(server.row("skills", "claude:synced").is_none());
    let previous = server.row("skills", "agents:alias").unwrap().fields["entry"].clone();
    fs::remove_dir_all(a.join(target)).unwrap();
    one.sync().await;
    wait_for("target delete", || !b.join(target).exists()).await;
    assert_eq!(link_row(&two.sync().await)["state"], "waiting");
    assert_eq!(
        server.row("skills", "agents:alias").unwrap().fields["entry"],
        previous
    );
    let missing = a.join(".agents/skills/missing");
    #[cfg(windows)]
    junction::create(a.join(target), &missing).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(a.join(target), &missing).unwrap();
    let status = one.sync().await;
    assert!(
        status["skills"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["key"] == "agents:missing"
                && r["state"] == "skipped"
                && r["detail"] == "link")
    );
    assert!(server.row("skills", "agents:missing").is_none());
    one.stop().await;
    two.stop().await;
    team.stop().await;
}
