use super::*;

#[test]
fn deterministic_round_trip_and_skip_rules() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("demo");
    fs::create_dir_all(dir.join("sub")).unwrap();
    fs::write(dir.join("sub/run"), [0, 1, 2]).unwrap();
    fs::write(dir.join("SKILL.md"), "hello").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        fs::set_permissions(dir.join("sub/run"), fs::Permissions::from_mode(0o755)).unwrap();
        symlink(temp.path(), dir.join("cycle")).unwrap();
        assert_eq!(pack::read(&dir.join("cycle"), &[]).err(), Some("link"));
    }
    let a = pack::read(&dir, &[]).unwrap();
    for skip in [".git", "node_modules", "__pycache__", ".venv"] {
        fs::create_dir(dir.join(skip)).unwrap();
        fs::write(dir.join(skip).join("secret"), "never").unwrap();
    }
    for skip in [".env", ".env.local", ".DS_Store"] {
        fs::write(dir.join("sub").join(skip), "never").unwrap();
    }
    let b = pack::read(&dir, &[]).unwrap();
    assert_eq!(a.id, b.id);
    assert_eq!((b.size, b.files), (8, 2));
    let out = temp.path().join("out");
    let modes = pack::unpack(a.data.as_ref().unwrap(), &out, "out").unwrap();
    assert_eq!(pack::read(&out, &modes).unwrap().data, a.data);
    assert!(!pack::name(".system"));
    assert!(!pack::name("../evil"));
    assert!(!pack::name("C:evil"));
    let mut bad = a.data.unwrap();
    let at = bad.windows(7).position(|w| w == b"sub/run").unwrap();
    bad[at..at + 7].copy_from_slice(b"../evil");
    assert!(pack::unpack(&bad, &temp.path().join("bad"), "bad").is_err());
    assert!(!temp.path().join("evil").exists());
    fs::File::create(dir.join("big"))
        .unwrap()
        .set_len(pack::LIMIT as u64 + 1)
        .unwrap();
    assert_eq!(pack::read(&dir, &[]).err(), Some("tooLarge"));
    fs::remove_file(dir.join("big")).unwrap();
    for i in 0..pack::MAX_FILES {
        fs::write(dir.join(i.to_string()), "").unwrap();
    }
    assert_eq!(pack::read(&dir, &[]).err(), Some("tooManyFiles"));
    fs::remove_file(dir.join("0")).unwrap();
    fs::remove_file(dir.join("1")).unwrap();
    let full = pack::read(&dir, &[]).unwrap();
    assert_eq!(full.files, 2000);
    pack::unpack(
        full.data.as_ref().unwrap(),
        &temp.path().join("many"),
        "many",
    )
    .unwrap();
}

fn entry() -> Entry {
    Entry {
        key: "agents:test".into(),
        target: None,
        changed_at: 20,
        changed_on: "b".into(),
        current: Some(Version {
            id: "remote".into(),
            saved_at: 20,
            device: "b".into(),
            size: 1,
            files: 1,
            retired: None,
        }),
        versions: vec![],
    }
}

#[test]
fn conflicts_and_echo_suppression() {
    use Plan::*;
    let remote = entry();
    let base = Base {
        id: Some("old".into()),
        ..Default::default()
    };
    let decide = |local, time| plan(&base, local, time, Some(&remote), "a");
    assert_eq!(decide(Some("remote"), 30), Same);
    assert_eq!(decide(Some("old"), 30), Apply);
    assert_eq!(decide(Some("new"), 19), KeepThenApply);
    assert_eq!(decide(Some("new"), 21), Publish);
    assert_eq!(decide(None, 19), Apply);
    assert_eq!(decide(None, 21), Publish);
    assert_eq!(
        plan(&Base::default(), Some("first"), 19, Some(&remote), "a"),
        KeepThenApply
    );
    assert_eq!(plan(&Base::default(), None, 50, Some(&remote), "a"), Apply);
}

#[test]
fn deletion_and_restore_retain_the_replaced_copy() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().canonicalize().unwrap().join("guide.md");
    let trash = temp.path().join("trash");
    fs::write(&file, "first").unwrap();
    let pack = pack::read(&file, &[]).unwrap();
    let mut row = entry();
    let old = row.current.take();
    row.remember(old);
    assert_eq!(row.all().count(), 1);
    let roots = disk::Roots::new();
    disk::install(&roots, &file, &trash, Some(&pack.id), &[], None).unwrap();
    assert!(!file.exists());
    assert_eq!(fs::read_dir(&trash).unwrap().count(), 1);
    disk::install(&roots, &file, &trash, None, &[], pack.data).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "first");
    row.current = row.versions.pop();
    assert_eq!(row.id(), Some("remote"));
}

#[test]
fn team_cloud_and_sandbox_targets_are_never_personal() {
    for prefix in [
        wavex_proto::CLOUD_DEVICE_PREFIX,
        wavex_proto::TEAM_DEVICE_PREFIX,
        wavex_proto::SERVER_DEVICE_PREFIX,
        wavex_proto::SANDBOX_DEVICE_PREFIX,
    ] {
        assert!(!personal(&format!("{prefix}test")));
    }
    assert!(personal("my-laptop"));
    assert!(!wavex_rpc::agent_allowed(wavex_rpc::methods::SKILL_SYNC));
}

#[test]
fn local_only_is_per_device_and_survives_restart() {
    let mut state = State::default();
    state.local.insert("agents:test".into());
    let saved: State = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    assert!(saved.local.contains("agents:test"));
    assert!(!State::default().local.contains("agents:test"));
}

#[test]
fn metadata_cache_skips_contents_until_metadata_changes_and_rechecks_recent_files() {
    use std::time::{Duration, SystemTime};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("demo");
    fs::create_dir(&dir).unwrap();
    let f = dir.join("file");
    let touch = |time| {
        fs::File::options()
            .write(true)
            .open(&f)
            .unwrap()
            .set_modified(time)
            .unwrap()
    };
    let old = SystemTime::now() - Duration::from_secs(60);
    fs::write(&f, "aaaa").unwrap();
    touch(old);
    let mut cache = None;
    let first = pack::scan(&dir, &[], &mut cache).unwrap();
    let second = pack::scan(&dir, &[], &mut cache).unwrap();
    assert!(first.data.is_some() && second.data.is_none());
    assert_eq!(first.id, second.id);
    // Two same-size writes in one coarse timestamp tick.
    let now = SystemTime::now();
    fs::write(&f, "bbbb").unwrap();
    touch(now);
    let b = pack::scan(&dir, &[], &mut cache).unwrap();
    fs::write(&f, "cccc").unwrap();
    touch(now);
    let c = pack::scan(&dir, &[], &mut cache).unwrap();
    assert_ne!(b.id, c.id);
    assert!(c.data.is_some());
    touch(old);
    let again = pack::scan(&dir, &[], &mut cache).unwrap();
    assert_eq!(again.id, c.id);
    assert!(again.data.is_some());
    fs::rename(&f, dir.join("renamed")).unwrap();
    let renamed = pack::scan(&dir, &[], &mut cache).unwrap();
    assert_ne!(renamed.id, c.id);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.join("renamed"), fs::Permissions::from_mode(0o755)).unwrap();
        let executable = pack::scan(&dir, &[], &mut cache).unwrap();
        assert_ne!(renamed.id, executable.id);
        let out = temp.path().join("out");
        pack::unpack(&executable.data.unwrap(), &out, "out").unwrap();
        assert_ne!(
            fs::metadata(out.join("renamed"))
                .unwrap()
                .permissions()
                .mode()
                & 0o111,
            0
        );
    }
}

fn root_fixture(temp: &tempfile::TempDir) -> disk::Roots {
    #[cfg(unix)]
    let home = temp.path().canonicalize().unwrap();
    #[cfg(windows)]
    let home = temp.path();
    ["agents", "claude", "codex"]
        .into_iter()
        .map(|name| {
            let dir = home.join(format!(".{name}")).join("skills");
            fs::create_dir_all(&dir).unwrap();
            (name.to_owned(), dir)
        })
        .collect()
}

#[test]
fn managed_claude_tree_is_invisible_to_discovery_watchers_and_links() {
    let temp = tempfile::tempdir().unwrap();
    let roots = root_fixture(&temp);
    let claude = &roots["claude"];
    let bucket = claude.join("synced/.bucket-a/SKILL.md");
    fs::create_dir_all(bucket.parent().unwrap()).unwrap();
    fs::write(&bucket, "ignored").unwrap();
    fs::create_dir(roots["agents"].join("synced")).unwrap();
    let keys = disk::keys(&roots).0;
    assert_eq!(keys, BTreeSet::from(["agents:synced".to_owned()]));
    assert!(!disk::relevant(
        "claude",
        claude,
        &[bucket.clone(), claude.join("synced/.staging")]
    ));
    assert!(disk::relevant(
        "claude",
        claude,
        &[bucket, claude.join("other")]
    ));
    assert!(disk::key(&roots, "claude:synced").is_none());
}

#[test]
fn link_replacement_removal_and_pruning_leave_the_target_intact() {
    let temp = tempfile::tempdir().unwrap();
    let roots = root_fixture(&temp);
    let trash = temp.path().join("trash");
    let target = roots["agents"].join("real");
    fs::create_dir(&target).unwrap();
    let file = target.join("SKILL.md");
    fs::write(&file, "target").unwrap();
    let link = roots["claude"].join("alias");
    let pack = b"WSL1agents:real".to_vec();
    let install = |before: Option<&str>, data| {
        disk::install(&roots, &link, &trash, before, &[], data).unwrap()
    };
    install(None, Some(pack.clone()));
    let snapshot = disk::inspect(&roots, &link, &[], &mut None)
        .unwrap()
        .unwrap();
    assert_eq!(snapshot.data.as_ref().unwrap(), &pack);
    assert_eq!(snapshot.target.as_deref(), Some("agents:real"));
    assert_eq!(fs::read_to_string(link.join("SKILL.md")).unwrap(), "target");
    let folder = temp.path().join("folder");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("SKILL.md"), "replacement").unwrap();
    let real = pack::read(&folder, &[]).unwrap();
    install(Some(&snapshot.id), real.data);
    assert_eq!(
        fs::read_to_string(link.join("SKILL.md")).unwrap(),
        "replacement"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "target");
    install(Some(&real.id), Some(pack));
    install(Some(&snapshot.id), None);
    assert!(fs::symlink_metadata(&link).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "target");
    let bins: Vec<_> = fs::read_dir(&trash).unwrap().flatten().collect();
    assert_eq!(bins.len(), 3);
    for (n, item) in bins.into_iter().enumerate() {
        fs::rename(item.path(), trash.join(format!("1-{n}"))).unwrap();
    }
    disk::prune(&trash);
    assert_eq!(fs::read_dir(&trash).unwrap().count(), 0);
    assert_eq!(fs::read_to_string(file).unwrap(), "target");
}

#[test]
fn reject_invalid_and_missing_targets_before_replacing_a_skill() {
    let temp = tempfile::tempdir().unwrap();
    let roots = root_fixture(&temp);
    let trash = temp.path().join("trash");
    let path = roots["claude"].join("demo");
    fs::create_dir(&path).unwrap();
    let id = pack::read(&path, &[]).unwrap().id;
    for key in [
        "unknown:x",
        "agents:../x",
        "agents:.system",
        "agents:/absolute",
        "agents:x:y",
        "claude:synced",
        "claude:demo",
        "agents:missing",
    ] {
        let err = disk::install(
            &roots,
            &path,
            &trash,
            Some(&id),
            &[],
            Some(format!("WSL1{key}").into_bytes()),
        )
        .unwrap_err();
        if key == "agents:missing" {
            assert_eq!(err.to_string(), "link");
        }
        assert!(!pack::link(&fs::symlink_metadata(&path).unwrap()));
        assert!(!trash.exists());
    }
    let external = roots["codex"].join("external");
    let outside = temp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &external).unwrap();
    #[cfg(windows)]
    junction::create(&outside, &external).unwrap();
    assert_eq!(
        disk::inspect(&roots, &external, &[], &mut None).err(),
        Some("link")
    );
    assert!(links::resolve(&roots, &path, "codex:external").is_err());
}

#[cfg(unix)]
#[test]
fn relative_symlinks_keep_one_hop_even_when_their_target_disappears() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let roots = root_fixture(&temp);
    let target = roots["agents"].join("demo");
    fs::create_dir(&target).unwrap();
    let mid = roots["claude"].join("demo");
    let link = roots["codex"].join("demo");
    symlink("../../.agents/skills/demo", &mid).unwrap();
    symlink("../../.claude/skills/demo", &link).unwrap();
    assert_eq!(links::hop(&roots, &link).unwrap(), "claude:demo");
    let before = links::hop(&roots, &mid).unwrap();
    fs::remove_dir(target).unwrap();
    assert_eq!(links::hop(&roots, &mid).unwrap(), before);
    assert_eq!(links::resolve(&roots, &link, "claude:demo").unwrap(), None);
}

#[cfg(windows)]
#[test]
fn junction_targets_match_verbatim_and_case_insensitive_roots() {
    let temp = tempfile::tempdir().unwrap();
    let roots = root_fixture(&temp);
    let target = roots["agents"].join("ActualCase");
    fs::create_dir(&target).unwrap();
    let link = roots["claude"].join("alias");
    junction::create(
        target
            .canonicalize()
            .unwrap()
            .to_str()
            .unwrap()
            .to_uppercase(),
        &link,
    )
    .unwrap();
    assert_eq!(
        links::hop(&roots, &link).as_deref(),
        Some("agents:ActualCase")
    );
}
