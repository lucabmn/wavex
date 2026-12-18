use super::*;
use serde_json::json;
use wavex_proto::VaultProvider;

struct Fake;
#[async_trait::async_trait]
impl git::Login for Fake {
    async fn lookup(&self, host: &str) -> Option<(String, String)> {
        assert_eq!(host, "git.example");
        Some(("bot".into(), "test@only".into()))
    }
}

#[test]
fn no_provider_can_send_refresh_material() {
    for p in VaultProvider::ALL {
        let nested = json!({"access_token":"pass", "accessToken":"pass", "refresh_token":"forbidden", "refreshToken":"forbidden", "refresh":"forbidden"});
        let doc = json!({"tokens":nested, "claudeAiOauth":nested, "providers":{"meta":nested,"other":nested},
            "key":"pass","apiKey":"pass","access_token":"pass","access":"pass","windsurf_api_key":"pass",
            "refresh":"forbidden","refresh_token":"forbidden","refreshToken":"forbidden","id_token":"forbidden",
            "client_secret":"forbidden","settings":nested});
        let grant = grants::project(p, &doc);
        if p == VaultProvider::Github { assert!(grant.is_none()); continue; }
        let bytes = serde_json::to_string(&grant.unwrap()).unwrap();
        assert!(!bytes.contains("forbidden"), "{}",p.as_str());
        assert!(bytes.contains("pass"));
    }
}

#[test]
fn paths_cannot_escape() {
    for name in ["/tmp/foo", "C:/file", "a\\b", "../oops", "x/.git/config", "x//file", "./a"] {
        assert!(!seed::allowed(name));
    }
}

#[tokio::test]
async fn guest_process() {
    if std::env::var("BOX_FIXTURE").as_deref() != Ok("yes") { return; }
    let home = std::env::current_dir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let guest = GuestConnector(Arc::new(Guest {
        previews: PreviewService::new(home.join("preview"),"guest".into(),"guest".into()).unwrap(),
        target: home.join("project"), parent: Parent::new(), installing: Default::default(), home: home.clone(),
    }));
    std::fs::write(home.join("address"), listener.local_addr().unwrap().to_string()).unwrap();
    let _ = timeout(Duration::from_secs(240), serve(listener, [9;32], Arc::new(guest), CancellationToken::new())).await;
}

#[tokio::test]
async fn project_between_processes() -> anyhow::Result<()> {
    use git::git;
    use std::fs;
    let temp = tempfile::tempdir()?;
    let home = temp.path().join("guest");
    let host = temp.path().join("host");
    let path = host.join("repo");
    fs::create_dir_all(&home)?;
    fs::create_dir_all(&path)?;
    fs::create_dir_all(host.join(".agents/skills/tool"))?;
    fs::write(host.join(".agents/skills/tool/SKILL.md"), "skill")?;
    git(&path, &["init", "-b", "main"] ).await?;
    git(&path, &["config","core.autocrlf","true"]).await?;
    git(&path, &["config","user.name","Test"]).await?;
    git(&path, &["config","user.email","test@example.invalid"]).await?;
    git(&path, &["remote","add","origin","git@git.example:org/project.git"]).await?;
    fs::write(path.join(".gitignore"), ".env\nnode_modules/\n")?;
    fs::write(path.join("Run.sh"), "one\r\n")?;
    fs::write(path.join("deleted"), "old")?;
    git(&path, &["add","."]).await?;
    git(&path, &["update-index","--chmod=+x","Run.sh"]).await?;
    git(&path, &["commit","-m","unpushed"]).await?;
    git(&path, &["update-ref","refs/remotes/origin/main","HEAD"]).await?;
    git(&path, &["symbolic-ref","refs/remotes/origin/HEAD","refs/remotes/origin/main"]).await?;
    git(&path, &["config","branch.main.remote","origin"]).await?;
    git(&path, &["config","branch.main.merge","refs/heads/main"]).await?;
    git(&path, &["commit","--allow-empty","-m","unpushed"]).await?;
    fs::remove_file(path.join("deleted"))?;
    fs::write(path.join("Run.sh"), "two\r\n")?;
    fs::write(path.join(".env"), "ENV=fixture")?;
    fs::create_dir(path.join("node_modules"))?;
    fs::write(path.join("node_modules/.env"), "ignored")?;
    fs::write(path.join("new"), vec![0; 200000])?;
    let long = PathBuf::from("a".repeat(90)).join("b".repeat(90)).join("c".repeat(90)).join("Case.rs");
    fs::create_dir_all(path.join(long.parent().unwrap()))?;
    fs::write(path.join(&long), "mixed case")?;
    let root = host.join(".agents/skills/tool");
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        let data = vec![b'x'; 14680];
        for i in 0..5000 { fs::write(root.join(format!("{i}.txt")), &data)?; }
        Ok(())
    }).await??;
    fs::create_dir_all(host.join(".claude/skills"))?;
    for (name,to) in [("tool",host.join(".agents/skills/tool")),("outside",path.clone())] {
        let alias = host.join(".claude/skills").join(name);
        #[cfg(windows)]
        junction::create(to,alias)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(to,alias)?;
    }
    let mut child = tokio::process::Command::new(std::env::current_exe()?)
        .args(["--exact","box_link::tests::guest_process","--nocapture"])
        .env("BOX_FIXTURE","yes").env("HOME",&home).env("USERPROFILE",&home)
        .current_dir(&home).kill_on_drop(true).spawn()?;
    let addr = timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(s) = fs::read_to_string(home.join("address")) && let Ok(a) = s.parse() { break a; }
            sleep(Duration::from_millis(50)).await;
        }
    }).await?;
    let stop = CancellationToken::new();
    let link = wire::dial(&BoxEndpoint::Tcp(addr), &[9;32], &stop).await?;
    let target = home.join("project");
    let options = BoxSeed { space_path:path.clone(), branch:None, carry_changes:true, carry_env:true,
        carry_logins:true, guest_path:target.to_string_lossy().into() };
    let mut broken = link.open("seed", false).await?;
    broken.write_u64(100).await?;
    broken.shutdown().await?;
    assert_eq!(broken.read_u8().await?, 0);
    let start = std::time::Instant::now();
    let result = seed::send(&link,&options,&host,Some(&Fake)).await?;
    eprintln!("Seed with 5000 files (73400000 bytes) took {:.2}s", start.elapsed().as_secs_f64());
    assert!(result.notice().unwrap().contains(".claude/skills/outside"));
    assert_eq!(fs::read_dir(home.join(".agents/skills/tool"))?.count(),5001);
    let alias = home.join(".claude/skills/tool");
    assert!(seed::link(&alias.symlink_metadata()?));
    assert_eq!(fs::read(alias.join("4999.txt"))?,vec![b'x';14680]);
    assert!(!home.join(".claude/skills/outside").exists());
    #[cfg(windows)]
    for link in [alias,host.join(".claude/skills/tool"),host.join(".claude/skills/outside")] {
        junction::delete(link)?;
    }
    assert_eq!(git(&target,&["config","branch.main.remote"]).await?, "origin");
    assert_eq!(git(&target,&["config","branch.main.merge"]).await?, "refs/heads/main");
    assert_eq!(git(&target,&["rev-parse","origin/main"]).await?,git(&path,&["rev-parse","HEAD~1"]).await?);
    assert_eq!(git(&target,&["log","-1","--format=%s"]).await?, "unpushed");
    assert_eq!(git(&target,&["remote","get-url","origin"]).await?, "https://git.example/org/project.git");
    assert_eq!(fs::read_to_string(target.join("Run.sh"))?, "two\n");
    assert!(git(&target,&["ls-files","-s","Run.sh"]).await?.starts_with("100755"));
    assert_eq!(fs::read(target.join("new"))?.len(),200000);
    assert_eq!(fs::read_to_string(target.join(&long))?, "mixed case");
    assert!(!target.join("deleted").exists());
    assert!(!target.join("node_modules").exists());
    assert_eq!(fs::read_to_string(target.join(".env"))?, "ENV=fixture");
    assert_eq!(fs::read_to_string(home.join(".agents/skills/tool/SKILL.md"))?, "skill");
    assert!(fs::read_to_string(home.join(".wavex-box-credentials"))?.contains("%40"));
    let worktree = home.join("child");
    git(&target,&["worktree","add","-b","child",worktree.to_str().unwrap(),"HEAD"]).await?;
    for (key,value) in [("user.name","Test"),("push.autoSetupRemote","true")] {
        let found = super::git::output(super::git::guest_command(&worktree,&home)
            .args(["config","--global",key])).await?;
        assert_eq!(String::from_utf8(found)?.trim(),value);
    }
    let mut helper = super::git::guest_command(&worktree,&home)
        .args(["credential","fill"])
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn()?;
    helper.stdin.take().unwrap().write_all(b"protocol=https\nhost=git.example\n\n").await?;
    let login = helper.wait_with_output().await?;
    assert!(login.status.success() && String::from_utf8(login.stdout)?.contains("password=test@only"));
    for password in ["test@only","guest-only"] {
        let mut approve = super::git::guest_command(&worktree,&home)
            .args(["credential","approve"]).stdin(std::process::Stdio::piped()).spawn()?;
        let input = format!("protocol=https\nhost=git.example\nusername=bot\npassword={password}\n\n");
        approve.stdin.take().unwrap().write_all(input.as_bytes()).await?;
        assert!(approve.wait().await?.success());
        let personal = fs::read_to_string(home.join(".git-credentials")).unwrap_or_default();
        assert_eq!(!personal.is_empty(),password == "guest-only");
    }
    fs::write(target.join("new"),"guest change")?;
    seed::send(&link,&options,Path::new(""),Some(&Fake)).await?;
    assert_eq!(fs::read_to_string(target.join("new"))?,"guest change");
    let original = git(&path, &["rev-parse","HEAD"]).await?;
    git(&target,&["add","new"]).await?;
    super::git::output(super::git::guest_command(&target,&home).args(["commit","-m","from box"])).await?;
    let head = git(&target, &["rev-parse","HEAD"]).await?;
    let bundle = home.join("back.bundle");
    use crate::rpc::project_git::transfer;
    transfer::bundle(&target,"main",&head,&bundle).await.unwrap();
    let result = transfer::install_branch(&path,&bundle,"main",&head).await.unwrap();
    assert_eq!(result["commits"],1);
    assert_eq!(git(&path, &["rev-parse","HEAD"]).await?, original);
    assert_eq!(git(&path, &["rev-parse",result["branch"].as_str().unwrap()]).await?, head);
    assert_eq!(fs::read(path.join("new"))?.len(),200000);
    stop.cancel();
    child.kill().await?;
    Ok(())
}

struct Never;

#[async_trait::async_trait]
impl grants::Source for Never {
    async fn active(&self) -> Vec<crate::credentials::Grant> {
        panic!("Disabled login sharing must not query any login source")
    }
}

#[tokio::test]
async fn reconnect_and_disabled_logins() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let make = |name: &str| PreviewService::new(dir.path().join(name), name.into(), name.into());
    let parent = Parent::new();
    let guest = Arc::new(GuestConnector(Arc::new(Guest {
        previews: make("guest")?, home: dir.path().into(), target: dir.path().join("project"),
        parent: parent.clone(), installing: Default::default(),
    })));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let links = Links { sessions: Default::default(), previews: make("host")?, source: Arc::new(Never),
        home: dir.path().into(), data: dir.path().into(), login: None };
    let stop = CancellationToken::new();
    let (result, first) = tokio::join!(
        links.attach("guest", BoxEndpoint::Tcp(addr),[3;32],false),
        async { wire::accept(listener.accept().await?.0,&[3;32],guest.clone(),stop.child_token()).await }
    );
    result.unwrap();
    let first = first?;
    let response = timeout(Duration::from_secs(2),parent.grant(VaultProvider::Claude)).await?;
    assert!(matches!(response, crate::credentials::GrantOutcome::NotConnected(_)));
    first.close();
    let second = timeout(Duration::from_secs(5), async {
        wire::accept(listener.accept().await?.0, &[3;32], guest, stop.child_token()).await
    }).await??;
    let link = timeout(Duration::from_secs(3), async {
        loop {
            if let Some(link) = links.sessions.lock().unwrap()["guest"].current.clone()
                && !link.is_closed() { break link; }
            sleep(Duration::from_millis(10)).await;
        }
    }).await?;
    // A dev server told to listen on localhost may take IPv6 alone.
    for address in ["127.0.0.1:0", "[::1]:0"] {
        let backend = TcpListener::bind(address).await?;
        let mut stream = link.open(&format!("tcp:{}",backend.local_addr()?.port()),false).await?;
        assert_eq!(links.active_connections("guest"),1);
        stream.write_all(b"ping").await?;
        let mut buf = [0;4];
        backend.accept().await?.0.read_exact(&mut buf).await?;
        assert_eq!(&buf,b"ping");
        drop(stream);
        timeout(Duration::from_secs(3), async {
            while links.active_connections("guest") > 0 { sleep(Duration::from_millis(10)).await; }
        }).await?;
    }
    links.detach("guest").await;
    timeout(Duration::from_secs(3), second.closed()).await?;
    assert_eq!(links.active_connections("guest"),0);
    Ok(())
}

#[test]
fn symlink_ancestor_cannot_supply_a_seed_file() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let alias = dir.path().join("child");
    #[cfg(windows)]
    junction::create(outside.path(),&alias).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(),&alias).unwrap();
    assert!(seed::checked(dir.path(),"child/.env").is_err());
    #[cfg(windows)]
    junction::delete(&alias).unwrap();
}

#[tokio::test]
async fn detach_cancels_pending_start() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let links = Links {
        sessions: Default::default(), source: Arc::new(Never), home: dir.path().into(),
        data: dir.path().into(), login: None,
        previews: PreviewService::new(dir.path().join("host"),"host".into(),"host".into())?,
    };
    let (result,_) = timeout(Duration::from_secs(3),async {
        tokio::join!(links.attach("pending", BoxEndpoint::Tcp(listener.local_addr().unwrap()), [2;32],false), async {
            let _pending = listener.accept().await.unwrap();
            links.detach("pending").await;
        })
    }).await?;
    assert!(result.is_err());
    assert!(links.sessions.lock().unwrap().is_empty());
    Ok(())
}

#[tokio::test]
async fn proven_parent_replaces_sleeping_link_and_updates_managed_git_login() -> anyhow::Result<()> {
    use std::fs;
    let temp = tempfile::tempdir()?;
    let home = temp.path().join("guest");
    let store = home.join(".wavex-box-credentials");
    let data = temp.path().join("boxes");
    let hosts = data.join("sbx-test/git-hosts");
    fs::create_dir_all(hosts.parent().unwrap())?;
    fs::write(hosts,br#"["git.example"]"#)?;
    git::update(&home,[("git.example".into(),"https://bot:old@git.example".into())].into())?;
    let personal = "https://guest:local@other.example\n";
    fs::write(&store, fs::read_to_string(&store)? + personal)?;
    let make = |name: &str| PreviewService::new(temp.path().join(name),name.into(),name.into());
    let guest = GuestConnector(Arc::new(Guest {
        previews:make("guest-preview")?, home:home.clone(), target:home.join("project"),
        parent:Parent::new(), installing:Default::default(),
    }));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let stop = CancellationToken::new();
    tokio::spawn(serve(listener,[5;32],Arc::new(guest),stop.clone()));
    let old = wire::dial(&BoxEndpoint::Tcp(addr),&[5;32],&stop).await?;
    let mut health = old.open("health",false).await?;
    assert_eq!(health.read_u8().await?,1);
    let links = Links {
        sessions:Default::default(), previews:make("host")?, data, home:temp.path().into(),
        login:Some(Arc::new(Fake)), source:Arc::new(grants::Empty),
    };
    links.attach("sbx-test",BoxEndpoint::Tcp(addr),[5;32],true).await.unwrap();
    timeout(Duration::from_secs(5), old.closed()).await?;
    timeout(Duration::from_secs(5),async {
        while !fs::read_to_string(&store).unwrap_or_default().contains("%40") {
            sleep(Duration::from_millis(10)).await;
        }
    }).await?;
    links.detach("sbx-test").await;
    stop.cancel();
    let contents = fs::read_to_string(&store)?;
    assert!(!contents.contains(":old@") && contents.contains(personal));
    Ok(())
}
