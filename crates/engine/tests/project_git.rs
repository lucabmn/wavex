use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use wavex_engine::{EngineCore, EngineProfile, HarnessRegistry};
use wavex_rpc::{RpcError, RpcReply, RpcService, methods};

fn engine(home: &Path) -> EngineCore {
    EngineCore::assemble_with_profile(
        EngineProfile::local(home).unwrap(),
        std::sync::Arc::new(HarnessRegistry::new()),
        wavex_proto::HarnessId::Codex,
        None,
    )
    .unwrap()
}

fn git(path: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .current_dir(path)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?} {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

async fn rpc(core: &EngineCore, action: &str, mut req: Value) -> Result<Value, RpcError> {
    req["targetDeviceId"] = json!(core.device_id);
    req["action"] = json!(action);
    let RpcReply::Value(result) = core.rpc_service().handle(methods::PROJECT_GIT, req).await?
    else {
        panic!()
    };
    Ok(result)
}

#[tokio::test]
async fn three_computers_share_commits_and_preserve_uncommitted_work() {
    // Limit SSH and Git configuration to the test process. Git still performs
    // real clones, pushes and fetches against a single disposable bare repo.
    if std::env::var_os("WAVEX_TEST_GIT_STORE").is_none() {
        let temp = tempfile::tempdir().unwrap();
        let server = temp.path();
        let script = server.join("transport.sh");
        fs::write(
            &script,
            r#"#!/bin/sh
case "$*" in
  *git-upload-pack*) exec git upload-pack "$WAVEX_TEST_GIT_STORE" ;;
  *git-receive-pack*) exec git receive-pack "$WAVEX_TEST_GIT_STORE" ;;
  *) exit 1 ;;
esac
"#,
        )
        .unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "three_computers_share_commits_and_preserve_uncommitted_work",
                "--nocapture",
            ])
            .env("GIT_CONFIG_GLOBAL", server.join("empty-config"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_COUNT", "0")
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .env("GIT_SSH_VARIANT", "simple")
            .env("GIT_ALLOW_PROTOCOL", "ssh")
            .env("GIT_SSH_COMMAND", r#"sh "$WAVEX_TEST_GIT_TRANSPORT""#)
            .env("WAVEX_TEST_GIT_TRANSPORT", script)
            .env("WAVEX_TEST_GIT_STORE", server.join("remote.git"))
            .output()
            .unwrap();
        assert!(
            output.status.success() && server.join("remote.git").is_dir(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    assert_eq!(std::env::var("GIT_SSH_VARIANT").as_deref(), Ok("simple"));
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let local = dir.join("main device");
    let remote = std::env::var("WAVEX_TEST_GIT_STORE").unwrap();
    let url = "git@wavex.invalid:test/demo.git";
    fs::create_dir(&local).unwrap();
    git(dir, &["init", "--bare", "--initial-branch=main", &remote]);
    git(&local, &["init", "--initial-branch=main"]);
    fs::write(local.join("file.txt"), "before").unwrap();
    git(&local, &["add", "file.txt"]);
    git(&local, &["commit", "-m", "first"]);
    git(&local, &["remote", "add", "origin", url]);
    git(&local, &["push", "--set-upstream", "origin", "main"]);
    let a = engine(&dir.join("a"));
    let b = engine(&dir.join("b"));
    let c = engine(&dir.join("c"));
    assert_ne!(a.device_id, b.device_id);
    assert_ne!(b.device_id, c.device_id);
    a.workspace
        .create_space(
            "demo",
            &a.device_id,
            local.to_str().unwrap(),
            Some("Demo".into()),
            true,
        )
        .unwrap();
    let first = rpc(&a, "status", json!({"space":"demo"})).await.unwrap();
    assert_eq!(first["tracking"], true);
    // Reproduce delivery of the project record to the two other computers.
    let row = a.workspace.space("demo").unwrap().unwrap();
    let mut peers = vec![];
    for (name, host) in [("second computer", &b), ("third computer", &c)] {
        let d = dir.join(name);
        fs::create_dir(&d).unwrap();
        host.workspace.import_space_row(&row).unwrap();
        let mut link = json!({
            "space": "demo",
            "repository": first["repository"],
            "origin": url,
            "path": d,
        });
        let checkout = rpc(host, "clone", link.clone()).await.unwrap();
        assert_eq!(checkout["head"], first["head"]);
        assert_eq!(checkout["tracking"], true);
        assert!(rpc(host, "clone", link.clone()).await.is_err());
        link["path"] = json!(d.join("demo"));
        let attached = rpc(host, "attach", link).await.unwrap();
        assert_eq!(attached["space"], checkout["space"]);
        a.workspace
            .import_space_row(
                &host
                    .workspace
                    .space(checkout["space"].as_str().unwrap())
                    .unwrap()
                    .unwrap(),
            )
            .unwrap();
        peers.push((host, checkout, d.join("demo").join("file.txt")));
    }
    assert_eq!(
        a.workspace
            .read_spaces()
            .unwrap()
            .iter()
            .filter(|s| s.repository_id == row.repository_id)
            .count(),
        3
    );
    fs::write(&peers[1].2, "private draft").unwrap();
    fs::write(local.join("file.txt"), "updated").unwrap();
    git(&local, &["commit", "-am", "next"]);
    assert!(rpc(&a, "push", first).await.is_err());
    let latest = rpc(&a, "status", json!({"space":"demo"})).await.unwrap();
    assert_eq!(latest["ahead"], 1);
    let pushed = rpc(&a, "push", latest).await.unwrap();
    assert_eq!(pushed["ahead"], 0);
    for (index, (host, checkout, file)) in peers.into_iter().enumerate() {
        let fetched = rpc(host, "fetch", checkout).await.unwrap();
        assert_eq!(fetched["behind"], 1);
        assert_eq!(fetched["dirty"], index == 1);
        if index == 1 {
            assert!(rpc(host, "pull", fetched.clone()).await.is_err());
            assert_eq!(fs::read_to_string(&file).unwrap(), "private draft");
            fs::write(&file, "before").unwrap();
        }
        let pulled = rpc(host, "pull", fetched).await.unwrap();
        assert_eq!(pulled["head"], pushed["head"]);
        assert_eq!(fs::read_to_string(file).unwrap(), "updated");
    }
    for host in [&a, &b, &c] {
        host.sessions.shutdown().await;
    }
}
