use std::io::IsTerminal;

use wavex_engine::{AuthState, Engine, EngineConfig, InstanceLock, WorkspaceScope};

#[derive(Debug, PartialEq, Eq)]
struct AccountStatus {
    mode: &'static str,
    auth: String,
    healthy: bool,
}

fn account_status(scope: WorkspaceScope, auth: &AuthState) -> AccountStatus {
    match scope {
        WorkspaceScope::Local => match auth {
            AuthState::SignedOut => AccountStatus {
                mode: "local only",
                auth: "signed out (optional in local-only mode)".into(),
                healthy: true,
            },
            AuthState::NeedsOrganization { user } => AccountStatus {
                mode: "local only",
                auth: format!(
                    "signed in as {}; finish workspace setup to enable sync",
                    user.email
                ),
                healthy: true,
            },
            AuthState::SignedIn { user, .. } => AccountStatus {
                mode: "local only",
                auth: format!("signed in as {}; sync is ready after restart", user.email),
                healthy: true,
            },
        },
        WorkspaceScope::Development => AccountStatus {
            mode: "development",
            auth: "dev mode (bearer = user id)".into(),
            healthy: true,
        },
        WorkspaceScope::Synced => match auth {
            AuthState::SignedIn { user, org_id } => AccountStatus {
                mode: "synced",
                auth: format!(
                    "signed in as {}{}",
                    user.email,
                    org_id
                        .as_ref()
                        .map(|org| format!(" (workspace {org})"))
                        .unwrap_or_default()
                ),
                healthy: true,
            },
            AuthState::NeedsOrganization { user } => AccountStatus {
                mode: "synced",
                auth: format!(
                    "signed in as {} but no workspace selected — run `wavex login`",
                    user.email
                ),
                healthy: false,
            },
            AuthState::SignedOut => AccountStatus {
                mode: "synced",
                auth: "saved session is no longer valid — run `wavex login`".into(),
                healthy: false,
            },
        },
    }
}

pub async fn login(config: EngineConfig) -> anyhow::Result<()> {
    std::fs::create_dir_all(&config.data_dir)?;
    let _lock = engine_lock(&config, "sign in")?;
    let auth = Engine::build_auth(&config).await;
    if let Some(runner) = auth.runner_identity() {
        if let Some(team) = runner.team() {
            println!(
                "This computer belongs to the team {} ({}) and runs its agents — a team admin enrolled it; there is nothing to sign in to.",
                team.org(),
                runner.device_id()
            );
            return Ok(());
        }
        if runner.is_server() {
            println!(
                "This computer is one of your servers ({}) — it was added with a code; there is nothing to sign in to.",
                runner.device_id()
            );
            return Ok(());
        }
        println!(
            "This is a Cloud device ({}) — it authenticates with its enrolled key; there is nothing to sign in to.",
            runner.device_id()
        );
        return Ok(());
    }
    if !auth.workos_enabled() {
        println!("Auth is in dev mode (no WorkOS client id) — there is nothing to sign in to.");
        return Ok(());
    }
    if let AuthState::SignedIn { user, org_id } = auth.state() {
        println!(
            "Already signed in as {}{}.",
            user.email,
            org_id
                .map(|org| format!(" (workspace {org})"))
                .unwrap_or_default()
        );
        println!("Run `wavex logout` first to switch accounts.");
        println!("The next engine start will use the synced workspace.");
        return Ok(());
    }
    if !std::io::stdin().is_terminal() {
        anyhow::bail!("wavex login needs an interactive terminal");
    }
    wavex_engine::terminal_sign_in(&auth).await?;
    match auth.state() {
        AuthState::SignedIn { user, org_id } => {
            println!(
                "\nSigned in as {}{}.",
                user.email,
                org_id
                    .map(|org| format!(" (workspace {org})"))
                    .unwrap_or_default()
            );
            println!(
                "Sync is ready. Start or restart Wavex to open the synced workspace; existing local sessions will stay local."
            );
        }
        _ => println!("Sign-in did not complete."),
    }
    Ok(())
}

fn team_enrollment(code: &str, mut warnings: impl std::io::Write) -> std::io::Result<bool> {
    let team = wavex_engine::runner::is_team_enrollment(code);
    if team {
        writeln!(warnings, "Only enroll this computer for a team whose members trust each other. \
            Team agents use Codex or Muse. Reads are not isolated between members. \
            Agents may read local files, including device keys.")?;
    }
    Ok(team)
}

/// `wavex login --code`: adds this computer to the person's account as a
/// server, with the code Wavex showed them on a device that is signed in.
/// With what Wavex showed a team admin for a new device of the team, it
/// makes this computer that device instead.
pub async fn login_with_code(config: EngineConfig, code: &str) -> anyhow::Result<()> {
    std::fs::create_dir_all(&config.data_dir)?;
    let _lock = engine_lock(&config, "add this computer")?;
    let auth = Engine::build_auth(&config).await;
    if let Some(runner) = auth.runner_identity() {
        anyhow::bail!(
            "This computer is already enrolled as {}. Run `wavex logout` first to add it anew.",
            runner.device_id()
        );
    }
    if auth.workos_enabled()
        && let AuthState::SignedIn { user, .. } = auth.state()
    {
        anyhow::bail!(
            "Already signed in as {}. Run `wavex logout` first, then add this computer with the code.",
            user.email
        );
    }
    drop(auth);
    if team_enrollment(code, std::io::stderr())? {
        let device = wavex_engine::runner::enroll_team_device(&config.data_dir, &config.edge_url, code)
            .await
            .map_err(|err| anyhow::anyhow!("{err}"))?;
        let org = device.team().map(|team| team.org().to_owned()).unwrap_or_else(|| device.org_id().to_owned());
        println!("This computer now belongs to the team {org} ({}), and runs the team's agents.", device.device_id());
        println!("It is no longer anyone's own computer in Wavex: no person is signed in here, and the members of the team reach its agents from their own Wavex.");
        println!("Start or restart `wavex headless` to bring it online; it stays the team's device across restarts.");
        println!("Agents here use the logins found on this computer, so sign in the ones the team's agents run on (for example `codex login`).");
        println!("To take it out of the team, run `wavex logout` here and remove the device in Wavex.");
        return Ok(());
    }
    let server = wavex_engine::runner::claim_server(&config.data_dir, &config.edge_url, code)
        .await
        .map_err(|err| anyhow::anyhow!("{err}"))?;
    println!("Added this computer as your server ({}).", server.device_id());
    println!("Start or restart `wavex headless` to bring it online; it then shows up in Wavex under Agents, Devices.");
    println!("On your main computer, open Settings > Devices and choose Providers for this server to install agents and sign in.");
    Ok(())
}

pub async fn logout(config: EngineConfig) -> anyhow::Result<()> {
    std::fs::create_dir_all(&config.data_dir)?;
    let _lock = engine_lock(&config, "sign out")?;
    let auth = Engine::build_auth(&config).await;
    if let Some(runner) = auth.runner_identity().filter(|runner| runner.is_server()) {
        let id = runner.device_id().to_owned();
        let team = runner.team();
        drop(runner);
        drop(auth);
        if let Some(team) = team {
            let aside = wavex_engine::runner::forget_team_device(&config.data_dir, team.org())
                .map_err(|err| anyhow::anyhow!("{err}"))?;
            println!("This computer no longer belongs to the team {} ({id}) and runs none of its agents.", team.org());
            if let Some(aside) = aside {
                println!(
                    "What the team's agents kept here was put aside in {}: nobody who uses this computer next finds it, and it comes back when the computer is added to the same team again.",
                    aside.display()
                );
            }
            println!("A team admin removes it in Wavex too: until then its key would still be let in.");
            println!("The next engine start will use the local-only workspace.");
            return Ok(());
        }
        wavex_engine::runner::forget_server(&config.data_dir);
        println!("This computer is no longer your server ({id}).");
        println!("Remove it in Wavex too, under Agents, Devices: until then its key would still be let in.");
        println!("The next engine start will use the local-only workspace.");
        return Ok(());
    }
    if let Some(runner) = auth.runner_identity() {
        println!(
            "This is a Cloud device ({}) — it has no session to sign out of. Delete it from Settings → Cloud on another device instead.",
            runner.device_id()
        );
        return Ok(());
    }
    if !auth.workos_enabled() {
        auth.sign_out();
        println!("Auth is in dev mode — cleared any stale saved session.");
        println!("The next engine start will remain in development mode.");
        return Ok(());
    }
    match auth.state() {
        AuthState::SignedOut => {
            auth.sign_out();
            println!("No valid saved session; cleared any stale session file.");
        }
        state => {
            let email = state
                .user()
                .map(|u| u.email.clone())
                .unwrap_or_else(|| "<unknown>".into());
            auth.sign_out();
            println!(
                "Signed out {email} — removed {}.",
                config.data_dir.join("session.json").display()
            );
        }
    }
    println!("The next engine start will use the local-only workspace.");
    Ok(())
}

pub async fn status(config: EngineConfig) -> anyhow::Result<()> {
    let auth = Engine::build_auth(&config).await;
    let next_scope = Engine::initial_workspace_scope(&auth);
    let scope = live_engine_scope(config.ipc_port, &config.data_dir)
        .await
        .unwrap_or(next_scope);
    let account = account_status(scope, &auth.state());
    println!("Data dir: {}", config.data_dir.display());
    println!("Edge:     {}", config.edge_url);
    if let Some(runner) = auth.runner_identity() {
        println!(
            "Runner:   {} {} (org {}, user {})",
            if runner.team().is_some() {
                "team device"
            } else if runner.is_server() {
                "server"
            } else {
                "Cloud device"
            },
            runner.device_id(),
            runner.org_id(),
            runner.user_id()
        );
    }
    println!("Mode:     {}", account.mode);
    println!("Auth:     {}", account.auth);
    match InstanceLock::holder(&config.data_dir) {
        Some(pid) => println!("Engine:   running (pid {pid})"),
        None => println!("Engine:   not running"),
    }
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], config.ipc_port));
    let ipc = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(500));
    println!(
        "IPC:      {} 127.0.0.1:{}",
        if ipc.is_ok() {
            "listening on"
        } else {
            "not listening on"
        },
        config.ipc_port
    );
    if !account.healthy {
        std::process::exit(1);
    }
    Ok(())
}

async fn live_engine_scope(ipc_port: u16, data_dir: &std::path::Path) -> Option<WorkspaceScope> {
    let client = wavex_rpc::connect_ipc(ipc_port, Some(data_dir))
        .await
        .ok()?;
    let value = client
        .call(wavex_rpc::methods::ENGINE_INFO, serde_json::json!({}))
        .await
        .ok()?;
    serde_json::from_value::<wavex_engine::EngineInfo>(value)
        .ok()
        .map(|info| info.workspace_scope)
}

fn engine_lock(config: &EngineConfig, verb: &str) -> anyhow::Result<InstanceLock> {
    InstanceLock::acquire(&config.data_dir).map_err(|err| {
        anyhow::anyhow!(
            "{err}\nCannot {verb} while an engine is running — stop it first \
             (`wavex daemon stop`, or quit the Wavex app), or use the running UI instead."
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavex_engine::{AuthUser, HarnessId};

    fn config(data_dir: &std::path::Path) -> EngineConfig {
        EngineConfig {
            data_dir: data_dir.to_path_buf(),
            edge_url: "http://127.0.0.1:1".into(),
            edge_token: None,
            ipc_port: 0,
            default_harness: HarnessId::Mock,
            org_id: None,
            workos_client_id: Some("client_test".into()),
        }
    }

    #[test]
    fn policy_only_team_enrollment_warns_before_claiming_the_code() {
        let mut warnings = Vec::new();
        assert!(!team_enrollment("ABCD-EFGH", &mut warnings).unwrap());
        assert!(warnings.is_empty());
        assert!(team_enrollment("org1.team-org1.tdev-box.secret-code", &mut warnings).unwrap());
        let warning = String::from_utf8(warnings).unwrap();
        for words in ["trust each other", "Codex or Muse", "Reads are not isolated", "local files", "device keys"] {
            assert!(warning.contains(words), "{words}");
        }
        assert!(!warning.contains("secret-code"));
    }

    #[test]
    fn signed_out_local_status_is_healthy() {
        let status = account_status(WorkspaceScope::Local, &AuthState::SignedOut);
        assert_eq!(status.mode, "local only");
        assert_eq!(status.auth, "signed out (optional in local-only mode)");
        assert!(status.healthy);
    }

    #[test]
    fn synced_status_still_requires_a_complete_account() {
        let user = AuthUser {
            id: "user-1".into(),
            email: "user@example.com".into(),
            name: None,
        };
        assert!(
            !account_status(
                WorkspaceScope::Synced,
                &AuthState::NeedsOrganization { user: user.clone() },
            )
            .healthy
        );
        assert!(
            account_status(
                WorkspaceScope::Synced,
                &AuthState::SignedIn {
                    user,
                    org_id: Some("org-1".into()),
                },
            )
            .healthy
        );
    }

    #[cfg(unix)]
    #[test]
    fn login_and_logout_lock_out_a_running_engine() {
        let dir = tempfile::tempdir().unwrap();
        let config = config(dir.path());
        let _engine = InstanceLock::acquire(dir.path()).unwrap();

        for verb in ["sign in", "sign out"] {
            let error = engine_lock(&config, verb).unwrap_err().to_string();
            assert!(error.contains("while an engine is running"));
            assert!(error.contains("stop it first"));
        }
    }

    #[tokio::test]
    async fn logout_makes_the_next_engine_start_local() {
        let dir = tempfile::tempdir().unwrap();
        let config = config(dir.path());
        let session = dir.path().join("session.json");
        std::fs::write(
            &session,
            r#"{"refreshToken":"refresh-1","user":{"id":"user-1","email":"user@example.com"},"orgId":"org-1"}"#,
        )
        .unwrap();
        let before = Engine::build_auth(&config).await;
        assert_eq!(
            Engine::initial_workspace_scope(&before),
            WorkspaceScope::Synced
        );

        logout(config.clone()).await.unwrap();

        assert!(!session.exists());
        let after = Engine::build_auth(&config).await;
        assert_eq!(
            Engine::initial_workspace_scope(&after),
            WorkspaceScope::Local
        );
    }
}
