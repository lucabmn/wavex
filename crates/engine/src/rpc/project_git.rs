//! Project operations run on the checkout owner. A reviewed copy sends one branch
//! with its history via the device link. Never relay Git diagnostics,
//! which may contain credentials, or ask the account vault for a token.
mod github;
pub(crate) mod transfer;
use super::{EngineRpc, RpcError, RpcReply, session_home_dir};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Action {
    Status,
    Fetch,
    Pull,
    Push,
    Clone,
    Export,
    BoxExport,
    Receive,
    ReadBlock,
    WriteBlock,
    CancelCopy,
    Import,
    Attach,
    Login,
    LoginStatus,
    Auth,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Request {
    target_device_id: String,
    action: Action,
    space: Option<String>,
    repository: Option<String>,
    path: Option<String>,
    origin: Option<String>,
    branch: Option<String>,
    head: Option<String>,
    flow: Option<String>,
    name: Option<String>,
    size: Option<u64>,
    offset: Option<u64>,
    data: Option<String>,
}

fn fail(message: &str) -> RpcError {
    RpcError::Failed(message.into())
}

// Deliberately narrow: no userinfo, local transports, URL parameters,
// remote helpers or shell syntax. SSH supports the conventional git user.
fn clone_name(url: &str) -> Option<&str> {
    let (host, path) = if let Some(https) = url.strip_prefix("https://") {
        https.split_once('/')?
    } else if let Some(ssh) = url.strip_prefix("ssh://git@") {
        ssh.split_once('/')?
    } else {
        url.strip_prefix("git@")?.split_once(':')?
    };
    if host.is_empty()
        || host.starts_with('-')
        || !host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
    {
        return None;
    }
    let path = path.trim_end_matches('/');
    if !path.contains('/')
        || !path.split('/').all(|s| {
            !s.is_empty()
                && s != "."
                && s != ".."
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        })
    {
        return None;
    }
    let name = path.rsplit('/').next()?;
    let name = name.strip_suffix(".git").unwrap_or(name);
    (!name.is_empty() && !name.starts_with('.') && !name.ends_with('.')).then_some(name)
}

fn quiet(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

async fn git(path: &Path, args: &[&str]) -> Result<String, RpcError> {
    let mut cmd = quiet("git");
    #[cfg(test)]
    cmd.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", path.join(".unused"))
        .env("HOME",path).env("XDG_CONFIG_HOME",path);
    if args.first() == Some(&"reset") {
        cmd.env("GIT_LFS_SKIP_SMUDGE", "1");
    }
    cmd.current_dir(path)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(args);
    let output = cmd
        .output()
        .await
        .map_err(|_| fail("Check that Git is installed and the folder exists on this computer."))?;
    if !output.status.success() {
        return Err(fail(match args.first().copied() {
            Some("clone") => {
                "Clone failed. Check access on the destination and choose an unused folder."
            }
            Some("fetch") => "Fetch failed. Check network, branch and Git access on this computer.",
            Some("push") => "Push rejected or failed. Fetch again and check branch permissions.",
            Some("merge") => {
                "Fast-forward blocked. Check local files and branch history on this computer."
            }
            _ => "Cannot read this Git checkout. Check the folder and Git permissions.",
        }));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_end_matches(['\r', '\n'])
        .to_owned())
}

struct Status {
    origin: Option<String>,
    branch: String,
    head: String,
    dirty: bool,
    tracking: bool,
    ahead: u64,
    behind: u64,
}

impl Status {
    async fn read(path: &Path) -> Result<Self, RpcError> {
        let out = git(
            path,
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "--ahead-behind",
                "--untracked-files=normal",
                "--ignore-submodules=none",
            ],
        )
        .await?;
        let header = |prefix: &str| {
            out.lines()
                .find_map(|line| line.strip_prefix(prefix))
                .unwrap_or("")
        };
        let branch = header("# branch.head ");
        let head = header("# branch.oid ");
        let counts = header("# branch.ab +")
            .split_once(" -")
            .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
        let origin = git(path, &["remote", "get-url", "--all", "origin"])
            .await
            .ok()
            .filter(|url| clone_name(url).is_some());
        // Require an exact same-name upstream on origin, including the actual
        // merge ref. A push URL override must not silently change the target.
        let tracking = counts.is_some()
            && branch != "(detached)"
            && !branch.is_empty()
            && header("# branch.upstream ") == format!("origin/{branch}")
            && origin.is_some()
            && git(path, &["remote", "get-url", "--push", "--all", "origin"])
                .await
                .ok()
                == origin
            && git(
                path,
                &[
                    "for-each-ref",
                    "--format=%(upstream:remotename) %(upstream:remoteref)",
                    &format!("refs/heads/{branch}"),
                ],
            )
            .await?
                == format!("origin refs/heads/{branch}");
        let (ahead, behind) = counts.unwrap_or_default();
        Ok(Self {
            origin,
            branch: branch.into(),
            head: head.into(),
            tracking,
            ahead,
            behind,
            dirty: out.lines().any(|line| !line.starts_with("# ")),
        })
    }

    fn verify(&self, req: &Request) -> Result<(), RpcError> {
        if !self.tracking
            || req.branch.as_deref() != Some(&self.branch)
            || req.head.as_deref() != Some(&self.head)
            || self.origin != req.origin
        {
            return Err(fail(
                "Refresh status and check the same-name upstream and push address on origin.",
            ));
        }
        if req.action != Action::Fetch && self.dirty {
            return Err(fail(
                "Commit or stash local changes on this computer first.",
            ));
        }
        Ok(())
    }
}

async fn sync(
    path: &Path,
    git_dir: &Path,
    req: &Request,
    before: Status,
) -> Result<Status, RpcError> {
    before.verify(req)?;
    let branch = &before.branch;
    let upstream = format!("refs/remotes/origin/{branch}");
    git(
        path,
        &[
            "fetch",
            "--no-tags",
            "--no-prune",
            "--no-prune-tags",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
            "--refmap=",
            "origin",
            &format!("refs/heads/{branch}:{upstream}"),
        ],
    )
    .await?;
    let current = Status::read(path).await?;
    if req.action == Action::Fetch {
        return Ok(current);
    }
    current.verify(req)?;
    if [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "rebase-apply",
        "rebase-merge",
        "sequencer",
        "BISECT_LOG",
    ]
    .iter()
    .any(|f| git_dir.join(f).exists())
    {
        return Err(fail(
            "Finish the Git operation in progress on this computer first.",
        ));
    }
    match req.action {
        Action::Pull if current.ahead == 0 => {
            git(
                path,
                &[
                    "merge",
                    "--ff-only",
                    "--no-autostash",
                    "--no-overwrite-ignore",
                    &upstream,
                ],
            )
            .await?;
        }
        Action::Push if current.behind == 0 => {
            // Pin the reviewed commit. Never force, publish tags or push submodules.
            git(
                path,
                &[
                    "push",
                    "--no-follow-tags",
                    "--recurse-submodules=no",
                    "origin",
                    &format!("{}:refs/heads/{branch}", current.head),
                ],
            )
            .await?;
        }
        _ => {
            return Err(fail(
                "Branch movement prevents this action. Refresh and review the history locally.",
            ));
        }
    }
    Status::read(path).await
}

async fn destination(req: &Request) -> Result<PathBuf, RpcError> {
    let input = req.path.as_deref().unwrap_or("").trim();
    let mut path = if input == "~" {
        session_home_dir().map_err(fail)?
    } else {
        PathBuf::from(input)
    };
    if !path.is_absolute() || !path.is_dir() {
        return Err(fail(
            "Choose an existing absolute folder on the destination computer.",
        ));
    }
    if req.action == Action::Import {
        return transfer::import(&path, req).await;
    }
    if req.action == Action::Clone {
        let origin = req.origin.as_deref().unwrap_or("");
        let name = clone_name(origin)
            .ok_or_else(|| fail("Use a credential-free HTTPS or Git SSH origin."))?;
        let target = path.join(name);
        if target.symlink_metadata().is_ok() {
            return Err(fail(
                "Destination already exists. Attach the checkout or choose another parent folder.",
            ));
        }
        git(
            &path,
            &["clone", "--no-recurse-submodules", "--", origin, name],
        )
        .await?;
        path = target;
    }
    Ok(path)
}

impl EngineRpc {
    pub(super) async fn project_git(&self, req: Request) -> Result<RpcReply, RpcError> {
        if req.target_device_id != self.workspace.device_id() || !wavex_rpc::caller().is_person() {
            return Err(fail("Choose one of your own computers."));
        }
        let seconds = match req.action {
            Action::Status | Action::Auth | Action::Login | Action::LoginStatus => 45,
            _ => 840,
        };
        let result =
            tokio::time::timeout(Duration::from_secs(seconds), self.project_git_inner(req))
                .await
                .map_err(|_| fail("Git took too long. Refresh before trying again."))??;
        RpcReply::value(&result)
    }

    async fn project_git_inner(&self, req: Request) -> Result<Value, RpcError> {
        match req.action {
            Action::Receive | Action::ReadBlock | Action::WriteBlock | Action::CancelCopy => {
                return transfer::block(&req);
            }
            Action::BoxExport => {
                let session = crate::runner::session()
                    .filter(|s| wavex_proto::is_sandbox_device(self.workspace.device_id())
                        && Some(s.chat_id.as_str()) == req.space.as_deref())
                    .ok_or_else(|| fail("This Box does not own the chat."))?;
                let path = Path::new(session.path.as_deref().ok_or_else(|| fail("The Box has no project."))?);
                let status = Status::read(path).await?;
                let mut req = req;
                req.branch = Some(status.branch.clone());
                req.head = Some(status.head.clone());
                req.origin = status.origin.clone();
                let mut result = transfer::export(path, &req, &status).await?;
                result["branch"] = json!(status.branch);
                result["head"] = json!(status.head);
                return Ok(result);
            }
            Action::Login => return github::start().await,
            Action::LoginStatus => return github::poll(req.flow.as_deref()).await,
            Action::Auth => return github::check().await,
            _ => {}
        }
        let here = self.workspace.device_id();
        let link = matches!(req.action, Action::Attach | Action::Clone | Action::Import);
        let source = self
            .workspace
            .space(req.space.as_deref().unwrap_or(""))
            .ok()
            .flatten()
            .ok_or_else(|| fail("Project unavailable here. Wait for workspace sync and retry."))?;
        let path = if link {
            if source.device_id == here
                || req.repository.is_none()
                || (req.action != Action::Import && req.repository != source.repository_id)
            {
                return Err(fail(
                    "Check the source project and wait for its Git identity to sync.",
                ));
            }
            destination(&req).await?
        } else {
            if source.device_id != here {
                return Err(fail("This project belongs to a different computer."));
            }
            PathBuf::from(&source.path)
        };
        let checkout = self
            .repos
            .checkout_identity(&path)
            .await
            .map_err(|_| fail("Choose an existing Git checkout on this computer."))?;
        if path.canonicalize().ok().as_ref() != Some(&checkout.root) {
            return Err(fail(
                "Choose the root of the Git checkout, not a subfolder.",
            ));
        }
        let repository = self
            .repos
            .repository_identity(&path)
            .await
            .map_err(|_| fail("Could not verify repository history."))?;
        // On shallow or unborn branches repository_identity can fall back
        // to an origin path. Never expose a query string through that path.
        if repository.contains(['?', '#', '@']) {
            return Err(fail(
                "Remove credentials and URL parameters from the Git remote first.",
            ));
        }
        if req.action != Action::Status && req.repository.as_deref() != Some(repository.as_str()) {
            return Err(fail(
                "Repository history differs. Nothing linked or synced. Check the folder or shallow clone.",
            ));
        }
        let mut status = Status::read(&path).await?;
        if req.action == Action::Export {
            return transfer::export(&path, &req, &status).await;
        }
        let id = if link {
            let spaces = self
                .workspace
                .read_spaces()
                .map_err(|_| fail("Workspace unavailable."))?;
            if let Some(existing) = spaces.iter().find(|s| {
                s.device_id == here
                    && (s.path == path.to_string_lossy()
                        || (s.checkout_id.as_deref() == Some(&checkout.id)
                            && s.repository_id.as_deref() == Some(&repository)))
            }) {
                existing.id.clone()
            } else {
                let id = uuid::Uuid::new_v4().to_string();
                self.workspace
                    .create_space(&id, here, &path.to_string_lossy(), source.name, true)
                    .map_err(|_| fail("Could not add project. Retry with Attach."))?;
                id
            }
        } else {
            if req.action != Action::Status {
                status = sync(&path, &checkout.git_dir, &req, status).await?;
            }
            source.id
        };
        let github = self.repos.github_repo(&path).await;
        let current = self
            .workspace
            .space(&id)
            .ok()
            .flatten()
            .filter(|space| space.device_id == here)
            .ok_or_else(|| fail("The project changed. Refresh and retry."))?;
        // Opening the dialog should not write a new sync record on every
        // computer if its checkout identity already matches.
        if !current.git_detected
            || current.checkout_id.as_deref() != Some(&checkout.id)
            || current.repository_id.as_deref() != Some(&repository)
            || current.github_repo != github
        {
            let saved = self
                .workspace
                .set_space_git(
                    &id,
                    true,
                    Some(&checkout.id),
                    Some(&repository),
                    github.as_deref(),
                )
                .map_err(|_| fail("Could not save project identity. Refresh and retry."))?;
            if !saved {
                return Err(fail("The project changed. Refresh and retry."));
            }
        }
        Ok(json!({
            "folder":path.file_name().and_then(|f| f.to_str()).filter(|s| transfer::valid_name(s)),
            "space":id, "path":path, "repository":repository, "origin":status.origin,
            "branch":status.branch, "head":status.head, "dirty":status.dirty,
            "tracking":status.tracking, "ahead":status.ahead, "behind":status.behind,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavex_rpc::{RpcService, methods};

    #[tokio::test]
    async fn two_devices_copy_the_reviewed_branch_without_an_origin_or_private_drafts() {
        use crate::EngineCore;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let engine = |dir: &str| {
            EngineCore::assemble_with_profile(
                crate::EngineProfile::local(&root.join(dir)).unwrap(),
                std::sync::Arc::new(crate::registry::HarnessRegistry::new()),
                wavex_proto::HarnessId::Codex,
                None,
            )
            .unwrap()
        };
        let a = engine("a");
        let b = engine("b");
        let source = root.join("source");
        std::fs::create_dir(&source).unwrap();
        git(&source, &["init", "--initial-branch=feature/example"])
            .await
            .unwrap();
        std::fs::write(source.join("note"), "committed").unwrap();
        // An incompressible file exercises multiple blocks and a short tail.
        let mut seed = 43_u32;
        let payload: Vec<u8> = (0..1_200_000)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed as u8
            })
            .collect();
        std::fs::write(source.join("sample.bin"), &payload).unwrap();
        git(&source, &["add", "note", "sample.bin"]).await.unwrap();
        git(
            &source,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                "example",
            ],
        )
        .await
        .unwrap();
        std::fs::write(source.join("note"), "draft").unwrap();
        std::fs::write(source.join(".env"), "private").unwrap();
        a.workspace
            .create_space(
                "sample",
                &a.device_id,
                source.to_str().unwrap(),
                Some("Sample".into()),
                true,
            )
            .unwrap();
        async fn run(core: &EngineCore, action: &str, mut req: Value) -> Result<Value, RpcError> {
            req["action"] = json!(action);
            req["targetDeviceId"] = json!(core.device_id);
            let RpcReply::Value(result) =
                core.rpc_service().handle(methods::PROJECT_GIT, req).await?
            else {
                panic!()
            };
            Ok(result)
        }
        let status = run(&a, "status", json!({"space":"sample"})).await.unwrap();
        assert_eq!(status["dirty"], true);
        b.workspace
            .import_space_row(&a.workspace.space("sample").unwrap().unwrap())
            .unwrap();
        let mut req = json!({"space":"sample","path":root,"name":"Target directory","head":status["head"],"branch":status["branch"],"repository":status["repository"]});
        let ready = run(&a, "export", req.clone()).await.unwrap();
        let receiver = run(&b, "receive", json!({"size":ready["size"]}))
            .await
            .unwrap();
        let mut offset = 0;
        assert!(ready["size"].as_u64().unwrap() > 1024 * 1024);
        let read = json!({"offset":0,"flow":ready["flow"]});
        assert!(
            wavex_rpc::with_caller(
                wavex_rpc::Caller::peer(Some("someone-else".into())),
                run(&a, "readBlock", read),
            )
            .await
            .is_err()
        );
        while offset < ready["size"].as_u64().unwrap() {
            let chunk = run(
                &a,
                "readBlock",
                json!({"offset":offset,"flow":ready["flow"]}),
            )
            .await
            .unwrap();
            let reply = run(
                &b,
                "writeBlock",
                json!({"offset":offset,"flow":receiver["flow"],"data":chunk["data"]}),
            )
            .await
            .unwrap();
            assert_eq!(reply["offset"], chunk["offset"]);
            offset = reply["offset"].as_u64().unwrap();
        }
        req["flow"] = receiver["flow"].clone();
        let copied = run(&b, "import", req.clone()).await.unwrap();
        assert_eq!(copied["repository"], status["repository"]);
        assert_eq!(copied["branch"], "feature/example");
        assert!(copied["origin"].is_null());
        let target = root.join("Target directory");
        assert_eq!(
            std::fs::read_to_string(target.join("note")).unwrap(),
            "committed"
        );
        assert!(std::fs::read(target.join("sample.bin")).unwrap() == payload);
        assert!(!target.join(".env").exists());
        let again = run(&b, "receive", json!({"size":3})).await.unwrap();
        run(
            &b,
            "writeBlock",
            json!({"flow":again["flow"], "offset":0,"data":"YWJj"}),
        )
        .await
        .unwrap();
        let mut duplicate = req.clone();
        duplicate["flow"] = again["flow"].clone();
        assert!(
            format!("{:?}", run(&b, "import", duplicate).await.unwrap_err())
                .contains("already exists")
        );
        assert_eq!(
            std::fs::read_to_string(target.join("note")).unwrap(),
            "committed"
        );
        assert!(run(&b, "import", req).await.is_err());
        a.sessions.shutdown().await;
        b.sessions.shutdown().await;
    }

    #[test]
    fn project_actions_route_between_personal_apps_only() {
        assert!(super::super::forwardable(methods::PROJECT_GIT));
        assert!(!wavex_rpc::agent_allowed(methods::PROJECT_GIT));
        assert!(!super::super::peer_gate::machine_passes(
            methods::PROJECT_GIT
        ));
        assert!(!super::super::peer_gate::passes(methods::PROJECT_GIT));
    }

    #[test]
    fn only_credential_free_network_origins_leave_the_owner() {
        for url in [
            "https://github.com/org/repo.git",
            "git@gitlab.com:org/team/repo.git",
            "ssh://git@example.com/org/repo",
        ] {
            assert_eq!(clone_name(url), Some("repo"));
        }
        for url in [
            "https://me:secret@example.com/o/r",
            "https://secret@example.com/o/r",
            "https://example.com/o/r?token=secret",
            "https://example.com/o/r#secret",
            "https://example.com/o/../r",
            "https://example.com/o/..git",
            "git@-oProxyCommand=x:o/r",
            "file:///tmp/x",
            "ext::foo",
            "--upload-pack=x",
            "https://example.com/o/r\nanother",
        ] {
            assert!(clone_name(url).is_none());
        }
    }

    #[test]
    fn changes_after_review_block_writes() {
        let mut req: Request = serde_json::from_value(json!({
            "targetDeviceId":"d", "action":"push","branch":"main","head":"abc","origin":"https://example.com/org/repo"
        })).unwrap();
        let mut status = Status {
            origin: req.origin.clone(),
            branch: "main".into(),
            head: "abc".into(),
            dirty: false,
            tracking: true,
            ahead: 1,
            behind: 0,
        };
        assert!(status.verify(&req).is_ok());
        status.dirty = true;
        assert!(status.verify(&req).is_err());
        req.action = Action::Fetch;
        assert!(status.verify(&req).is_ok());
        req.action = Action::Pull;
        assert!(status.verify(&req).is_err());
        status.dirty = false;
        status.head = "def".into();
        assert!(status.verify(&req).is_err());
        status.head = "abc".into();
        status.origin = None;
        assert!(status.verify(&req).is_err());
    }

    #[tokio::test]
    async fn attach_verifies_repository_and_reuses_space_across_three_computers() {
        let tmp = tempfile::tempdir().unwrap();
        let core = crate::EngineCore::assemble_with_profile(
            crate::EngineProfile::local(tmp.path()).unwrap(),
            std::sync::Arc::new(crate::registry::HarnessRegistry::new()),
            wavex_proto::HarnessId::Codex,
            None,
        )
        .unwrap();
        let rpc = core.rpc_service();
        let path = tmp.path().join("checkout");
        std::fs::create_dir(&path).unwrap();
        git(&path, &["init"]).await.unwrap();
        git(
            &path,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/example/demo.git",
            ],
        )
        .await
        .unwrap();
        let repository = core.repos.repository_identity(&path).await.unwrap();
        // Simulate the synchronized records owned by the other computers.
        for id in ["one", "two"] {
            core.workspace
                .create_cloud_space(id, &format!("cloud-{id}"), "/demo", None, "example/demo")
                .unwrap();
        }
        let params = json!({"action":"attach","targetDeviceId":core.device_id,"space":"one","path":path,"repository":repository});
        let mut wrong = params.clone();
        wrong["repository"] = json!("not-this-project");
        assert!(rpc.handle(methods::PROJECT_GIT, wrong).await.is_err());
        git(
            &path,
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/example/other.git",
            ],
        )
        .await
        .unwrap();
        assert!(
            rpc.handle(methods::PROJECT_GIT, params.clone())
                .await
                .is_err()
        );
        assert_eq!(core.workspace.read_spaces().unwrap().len(), 2);
        git(
            &path,
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/example/demo.git",
            ],
        )
        .await
        .unwrap();
        for _ in 0..2 {
            let RpcReply::Value(result) = rpc
                .handle(methods::PROJECT_GIT, params.clone())
                .await
                .unwrap()
            else {
                panic!()
            };
            assert_eq!(result["repository"], repository);
            assert_eq!(result["tracking"], false);
        }
        let spaces = core.workspace.read_spaces().unwrap();
        assert_eq!(spaces.len(), 3);
        assert!(
            spaces
                .iter()
                .all(|s| s.repository_id.as_ref() == Some(&repository))
        );
        core.sessions.shutdown().await;
    }
}
