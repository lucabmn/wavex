#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;

use wavex_engine::{AgentAccounts, AgentAccountsConfig};
use wavex_proto::{AgentLoginStatus, HarnessId};

#[tokio::test]
async fn codex_login_resolves_override_and_adds_its_directory_to_child_path() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("custom-bin");
    std::fs::create_dir(&bin).unwrap();
    let exe = bin.join("custom-codex");
    std::fs::write(&exe, "#!/usr/bin/env codex-test-runtime\n").unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let runtime = bin.join("codex-test-runtime");
    std::fs::write(
        &runtime,
        "#!/bin/sh\n[ \"$2\" = login ] || exit 1\n[ -d \"$CODEX_HOME\" ] || exit 2\nprintf '%s\\n' 'https://auth.openai.com/authorize?test=resolver'\n",
    )
    .unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o755)).unwrap();

    unsafe {
        std::env::set_var("CODEX_EXECUTABLE", &exe);
        std::env::set_var("PATH", "/usr/bin:/bin");
        std::env::set_var("WAVEX_NO_LOGIN_SHELL", "1");
    }
    let accounts = AgentAccounts::new(AgentAccountsConfig::detect(dir.path()));
    let login = accounts.start_login(HarnessId::Codex).await.unwrap();
    assert_eq!(login.url, "https://auth.openai.com/authorize?test=resolver");
    accounts.cancel_login(&login.login_id);

    // Keep the environment override confined to this single test process.
    std::fs::write(
        &runtime,
        r#"#!/bin/sh
[ "$2" = login ] && [ "$3" = --device-auth ] && [ "$#" = 3 ] || exit 1
echo 'https://auth.openai.com/codex/device'
echo 'Enter this one-time code (expires in 15 minutes)'
echo 'ABCD-2345'
exec sleep 30
"#,
    )
    .unwrap();
    let remote = accounts.start_login_for(HarnessId::Codex, Some("desktop")).await.unwrap();
    assert_eq!(remote.url, "https://auth.openai.com/codex/device");
    assert_eq!(remote.callback_port, None);
    let poll = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            let poll = accounts.poll_login(&remote.login_id).await.unwrap();
            assert_eq!(poll.status, AgentLoginStatus::Pending);
            if poll.code.is_some() {
                break poll;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }).await.unwrap();
    assert_eq!(poll.code.as_deref(), Some("ABCD-2345"));
    assert_eq!(poll.callback_port, None);
    assert_eq!(poll.message, None);
    accounts.cancel_login(&remote.login_id);
}
