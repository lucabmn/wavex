use super::*;
use std::fs;
use std::sync::Arc;
use wavex_rpc::RpcService;

fn git(dir: &Path, args: &[&str]) -> Vec<u8> {
    let output = std::process::Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.invalid",
            "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args).output().unwrap();
    assert!(output.status.success(), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
    output.stdout
}

fn repo(root: &Path) -> (PathBuf, PathBuf) {
    let a = root.join("source");
    let b = root.join("target");
    fs::create_dir(&a).unwrap();
    git(&a, &["init", "-b", "feature"]);
    for name in ["edit", "gone", "removed", "mode", "replaced", "cached"] {
        fs::write(a.join(name), "original").unwrap();
    }
    fs::write(a.join(".gitignore"), "private/\n").unwrap();
    git(&a, &["add", "."]);
    git(&a, &["commit", "-m", "shared"]);
    git(root, &["clone", "source", "target"]);
    fs::write(b.join("edit"), "leave this here").unwrap();
    fs::write(a.join("new"), "not pushed").unwrap();
    git(&a, &["add", "new"]);
    git(&a, &["commit", "-m", "local"]);
    fs::write(a.join("edit"), "staged").unwrap();
    git(&a, &["add", "edit"]);
    git(&a, &["rm", "removed", "replaced"]);
    git(&a, &["rm", "--cached", "cached"]);
    fs::write(a.join(".gitignore"), "private/\ncached\n").unwrap();
    fs::write(a.join("cached"), "ignored replacement").unwrap();
    fs::write(a.join("replaced"), "untracked after removal").unwrap();
    fs::write(a.join("edit"), "unstaged").unwrap();
    fs::remove_file(a.join("gone")).unwrap();
    fs::write(a.join("new file.bin"), [0u8, 255, 13, 10].repeat(14000)).unwrap();
    git(&a, &["update-index", "--chmod=+x", "mode"]);
    fs::create_dir(a.join("private")).unwrap();
    fs::write(a.join("private/ignored"), "stay").unwrap();
    fs::write(a.join(".env.local"), "stay").unwrap();
    (a,b)
}

fn profile(dir: &Path) -> crate::EngineProfile {
    crate::EngineProfile::development(dir, "test-org", "test-user")
}

fn engine(dir: &Path, name: &str) -> crate::EngineCore {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("device-id"), name).unwrap();
    let registry = crate::HarnessRegistry::new();
    // /stream holds the source turn open. A normal continuation on the
    // destination must finish successfully, not end with an unexpected EOF.
    registry.register(Arc::new(wavex_harness::mock::MockHarness { script: vec![
        wavex_proto::AgentEvent::TextDelta { text:"Continued".into() },
        wavex_proto::AgentEvent::Done {
            status:wavex_proto::DoneStatus::Completed, result:None, error:None, session_id:None,
        },
    ] }));
    crate::EngineCore::assemble_with_profile(profile(dir), Arc::new(registry), HarnessId::Mock, None).unwrap()
}

fn pair(dir: &Path, source: &Path) -> (crate::EngineCore, crate::EngineCore, EngineRpc) {
    let a = engine(&dir.join("first"), "first");
    let b = engine(&dir.join("second"), "second");
    for (local, remote) in [(&a,&b), (&b,&a)] {
        local.workspace.upsert_device_row(&remote.workspace.read_devices().unwrap()[0]);
    }
    a.workspace.create_chat("thread", None, Some("first"), None, Some(source.display().to_string())).unwrap();
    a.workspace.rename_chat("thread", "Keep this title").unwrap();
    b.workspace.import_chat_row(&a.workspace.chat("thread").unwrap().unwrap()).unwrap();
    let mut rpc = (*a.rpc_service()).clone();
    rpc.move_peer = Some(b.rpc_service());
    (a,b,rpc)
}

async fn call(rpc: &EngineRpc, method: &str, p: Value) -> Result<Value> {
    let RpcReply::Value(v) = rpc.handle(method, p).await? else { panic!("unexpected stream") };
    Ok(v)
}

fn params(folder: &Path) -> Value {
    json!({"chatId":"thread","toDeviceId":"second","folder":folder,"draft":{"text":"unfinished"}})
}

async fn finished(engine: &EngineRpc) -> Row {
    let mut rx = engine.workspace.moves().watch("thread");
    tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let row = engine.workspace.moves().row("thread").unwrap();
            if matches!(row.phase, Phase::Away | Phase::Aborted) { return row; }
            rx.changed().await.unwrap();
        }
    }).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moves_index_worktree_binary_queue_and_history_without_touching_either_checkout() {
    let dir = tempfile::tempdir().unwrap();
    let (source, target) = repo(dir.path());
    let (a,b,rpc) = pair(dir.path(), &source);
    let params = params(&target);
    a.workspace.create_chat_with_parent("child", None, Some("first"), None, None, Some("thread".into())).unwrap();
    let child = a.workspace.chat("child").unwrap().unwrap();
    b.workspace.import_chat_row(&child).unwrap();
    let handle = a.doc_host.open_local("thread").unwrap();
    handle.doc().push_message(&wavex_doc::SessionMessageEntry {
        id:"one".into(), role:wavex_doc::MessageRole::User,
        parts:vec![wavex_doc::MessagePart::Text { id:"text".into(), text:"history".into() }],
        created_at:10, device_id:"first".into(),status:None,continuation_of:None,duration_ms:None,
    }).unwrap();
    let mut queued = wavex_doc::QueuedMessage::new("waiting", "still queued", "first");
    queued.delivery_gate = Some(wavex_doc::QueueDeliveryGate::ReviewRequired {
        previous_lease_id:"edit".into(), owner_device_id:"first".into(), since_ms:0, base_text_hash:"hash".into(),
    });
    rpc.uploads.commit_fetched("abcdefgh", "note.txt", b"queued attachment").unwrap();
    let reference = crate::uploads::pending_ref("abcdefgh", "note.txt");
    queued.attachments.push(reference.clone());
    rpc.uploads.commit_fetched("template", ".env.example", b"password: string").unwrap();
    queued.attachments.push(crate::uploads::pending_ref("template", ".env.example"));
    rpc.uploads.commit_fetched("keybytes", "private.pem", b"keep local").unwrap();
    queued.attachments.push(crate::uploads::pending_ref("keybytes", "private.pem"));
    handle.doc().push_queued(&queued).unwrap();
    let before = git(&source, &["status","--porcelain","-z"]);
    let theirs = git(&target, &["status","--porcelain","-z"]);
    let plan = call(&rpc, methods::PLAN_CHAT_MOVE, params.clone()).await.unwrap();
    assert_eq!(plan["blockers"],json!([]),"{plan}");
    assert_eq!(plan["changes"]["ahead"],1);
    assert!(plan["changes"]["skipped"].as_array().unwrap().iter().any(|s| s["why"]=="secret"));
    assert!(plan["changes"]["skipped"].as_array().unwrap().iter().any(|s| s["path"]=="private.pem"));
    assert!(b.workspace.moves().row("thread").is_none());
    assert_eq!(git(&source, &["status","--porcelain","-z"]),before);
    call(&rpc, methods::MOVE_CHAT, params.clone()).await.unwrap();
    assert!(call(&rpc, methods::MOVE_CHAT, params).await.is_err());
    let end = finished(&rpc).await;
    assert_eq!(end.phase, Phase::Away, "{end:?}");
    assert!(!a.workspace.is_host("thread") && b.workspace.is_host("thread"));
    let chat = b.workspace.chat("thread").unwrap().unwrap();
    assert_eq!(chat.title.as_deref(), Some("Keep this title"));
    let work = PathBuf::from(chat.cwd.unwrap());
    assert_eq!(git(&work, &["rev-parse","HEAD"]),git(&source, &["rev-parse","HEAD"]));
    assert_eq!(git(&work, &["symbolic-ref","HEAD"]),git(&source, &["symbolic-ref","HEAD"]));
    assert_eq!(git(&work, &["write-tree"]), git(&source, &["write-tree"]));
    assert_eq!(fs::read(work.join("edit")).unwrap(), b"unstaged");
    assert_eq!(fs::read(work.join("new file.bin")).unwrap(),fs::read(source.join("new file.bin")).unwrap());
    assert_eq!(fs::read(work.join("replaced")).unwrap(), b"untracked after removal");
    for p in ["removed","gone","private/ignored",".env.local","cached"] { assert!(!work.join(p).exists()); }
    assert_eq!(git(&source, &["status","--porcelain","-z"]),before);
    assert_eq!(git(&target, &["status","--porcelain","-z"]),theirs);
    assert_eq!(fs::read(target.join("edit")).unwrap(), b"leave this here");
    let h = b.doc_host.open_local("thread").unwrap();
    let history = h.doc().read_entries().unwrap();
    assert_eq!(history[0].id,"one");
    assert_eq!(history.len(), 2);
    let key = format!("move:second:{}", end.id);
    let devices = b.workspace.read_devices().unwrap();
    assert_eq!(history[1].id, key);
    assert!(matches!(history[1].parts.as_slice(),
        [wavex_doc::MessagePart::Switch { id, from, to, from_harness: None, to_harness: None }]
        if id == &key && from == &devices.iter().find(|d| d.id == "first").unwrap().name
            && to == &devices.iter().find(|d| d.id == "second").unwrap().name));
    assert!(!h.doc().provider_switched());
    assert_eq!(crate::doc_host::latest_switch(&history),None);
    assert_eq!(h.doc().read_queue().unwrap(), vec![queued]);
    let attachment = b.rpc_service().uploads.resolve_pending(&reference).unwrap();
    assert_eq!(fs::read(attachment).unwrap(), b"queued attachment");
    assert!(b.rpc_service().uploads.pending_target("template", ".env.example").is_file());
    assert!(!b.rpc_service().uploads.pending_target("keybytes", "private.pem").exists());
    assert!(h.move_held().iter().any(|id| id == "waiting"));
    assert_eq!(a.workspace.chat("child").unwrap().unwrap(), child);
    let linked = b.workspace.chat("child").unwrap().unwrap();
    assert_eq!(linked.parent_chat_id.as_deref(), Some("thread"));
    assert_eq!(linked.device_id,"first");
    assert!(a.workspace.is_host("child") && !b.workspace.is_host("child"));
    assert_eq!(b.workspace.moves().drafts.borrow()["thread"]["draft"]["text"],"unfinished");
}

#[tokio::test]
async fn refuses_old_target_agents_and_forged_peer_commands() {
    let dir = tempfile::tempdir().unwrap();
    let (a,b,rpc) = pair(dir.path(), dir.path());
    let mut old = b.workspace.read_devices().unwrap().into_iter().find(|d| d.id == "second").unwrap();
    old.capabilities.clear();
    a.workspace.upsert_device_row(&old);
    let p = params(dir.path());
    let plan = call(&rpc, methods::PLAN_CHAT_MOVE,p.clone()).await.unwrap();
    assert_eq!(plan["blockers"], json!(["oldWavex"]));
    assert!(call(&rpc, PEER, p.clone()).await.is_err());
    for caller in [Caller::Agent { chat:Some("thread".into()) },
        Caller::Peer { device:Some("second".into()), user:Some("someone-else".into()), runner:false }] {
        assert!(wavex_rpc::with_caller(caller, call(&rpc, methods::MOVE_CHAT, p.clone())).await.is_err());
    }
    assert!(a.workspace.is_host("thread") && !b.workspace.is_host("thread"));
}

#[test]
fn only_untracked_keys_stay_behind_even_with_a_sensitive_commit_and_index() {
    let dir = tempfile::tempdir().unwrap();
    let (a,b) = repo(dir.path());
    fs::write(a.join("tracked.key"),"-----BEGIN PRIVATE KEY-----\nfixture").unwrap();
    fs::write(a.join("credentials.rs"),"let api_key = config.api_key;").unwrap();
    git(&a,&["add","tracked.key","credentials.rs"]);
    git(&a,&["commit","-m","fixture"]);
    fs::write(a.join("tracked.key"),"-----BEGIN RSA PRIVATE KEY-----\nstaged").unwrap();
    git(&a,&["add","tracked.key"]);
    fs::write(a.join("tracked.key"),"-----BEGIN PRIVATE KEY-----\nworking").unwrap();
    fs::write(a.join("credentials.rs"),"password: string").unwrap();
    for file in ["secret_store.go","password-reset.tsx",".env.example",".env.sample",".env.template"] {
        fs::write(a.join(file),"password: string\nlet api_key = config.api_key;").unwrap();
    }
    fs::write(a.join("notes"), "-----BEGIN OPENSSH PRIVATE KEY-----\nfixture").unwrap();
    fs::write(a.join(".npmrc"),"private").unwrap();
    fs::write(a.join("local.settings"),"copied").unwrap();
    fs::write(a.join(".git/wavex-private-files"),r#"["local.settings"]"#).unwrap();
    let mut scan = tree::scan(&a,true).unwrap();
    let base = tree::base(&mut scan,&tree::tips(&b).unwrap()).unwrap();
    for left in ["notes","local.settings"] {
        assert!(scan.changes.skipped.iter().any(|s| s.path == left && s.why == "secret"),"{left}");
    }
    let bytes = tree::pack(scan,base.as_deref(),b"{}").unwrap();
    let stage = dir.path().join("stage");
    fs::create_dir(&stage).unwrap();
    git(&stage,&["clone","--bare","../target","base.git"]);
    fs::write(stage.join("incoming"), bytes).unwrap();
    let (work,_,_) = tree::unpack(&stage,None,"").unwrap();
    assert_eq!(git(&work,&["write-tree"]), git(&a,&["write-tree"]));
    for name in ["tracked.key","credentials.rs","secret_store.go","password-reset.tsx",
                 ".env.example",".env.sample",".env.template"] {
        assert_eq!(fs::read(work.join(name)).unwrap(),fs::read(a.join(name)).unwrap(),"{name}");
    }
    for name in ["notes",".npmrc",".env.local"] { assert!(!work.join(name).exists()); }
}

#[test]
fn key_detection_uses_exact_names_and_token_shapes() {
    for name in [".env",".env.production",".npmrc",".netrc",".git-credentials","id_rsa","id_ed25519",
        "kubeconfig","nested/.ssh/config",".aws/config",".gnupg/files",".kube/data","a.pem","b.key",
        "c.p12","d.pfx","e.jks","f.keystore","g.kdbx"] {
        assert!(tree::secret(name),"{name}");
    }
    for name in [".env.example",".env.sample",".env.template","credentials.rs","secret_store.go",
        "password-reset.tsx","app.env","auth.json","id_rsa.pub"] {
        assert!(!tree::secret(name),"{name}");
    }
    for prefix in ["ghp_","github_pat_","sk_live_","sk-live-","xoxb-"] {
        assert!(tree::sensitive(format!("auth {prefix}fixture").as_bytes()));
    }
    for n in [15,16,17] {
        assert_eq!(tree::sensitive(format!("AKIA{}", "Z".repeat(n)).as_bytes()), n==16);
    }
    assert!(!tree::sensitive(b"password: string\nlet api_key = config.api_key;\nAKIA\nPRIVATE KEY-----"));
}

struct Cut {
    peer: Arc<EngineRpc>,
    after: &'static str,
}

#[async_trait::async_trait]
impl RpcService for Cut {
    async fn handle(&self, method: &str, mut p: Value) -> Result<RpcReply,RpcError> {
        let cut = p["step"] == self.after;
        let edit = self.after == "edit" && p["step"] == "apply";
        if self.after == "corrupt" && p["step"] == "chunk" {
            let mut s = p["data"].as_str().unwrap().to_owned();
            let b = if s.starts_with('A') { "B" } else { "A" };
            s.replace_range(..1, b);
            p["data"] = s.into();
        }
        let reply = self.peer.handle(method,p).await?;
        if edit {
            let source = self.peer.workspace.chat("thread").unwrap().unwrap().cwd.unwrap();
            fs::write(Path::new(&source).join("edit"), b"newer save").unwrap();
        }
        if cut { return Err(RpcError::Transport("disconnected".into())); }
        Ok(reply)
    }
}

fn sending_row(p: &Request) -> Row {
    Row {
        id:uuid::Uuid::new_v4().to_string(), phase:Phase::Outgoing, peer:"second".into(),
        status:Progress { chat_id:"thread".into(),to_device_id:"second".into(),sent:0,total:0,
            state:"preparing".into(),detail:None,reasons:vec![],error:None,started_at:1 },
        automation:None, resume_turn:false, unavailable_model:None, draft:None, location:None, origin:None, folder:p.folder.clone(), stage:None, relative:String::new(),checksum:String::new(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cuts_and_both_restarts_replay_only_the_durable_decision() {
    for cut in ["inspect","begin","manifest","chunk","corrupt","apply","edit","decision","commit"] {
        let dir = tempfile::tempdir().unwrap();
        let (source,target) = repo(dir.path());
        let p: Request = serde_json::from_value(params(&target)).unwrap();
        let committed = matches!(cut, "decision" | "commit");
        let before;
        {
            let (a,b,mut rpc) = pair(dir.path(),&source);
            a.sessions.goals().unwrap().seed_move_goal("thread", "");
            let link = serde_json::from_value(json!({
                "pr":{"repo":"test/project","number":42,"state":"closed"},"care":"on","wakes":3
            })).unwrap();
            a.sessions.care().unwrap().install_move("thread", Some(link), "source").unwrap();
            before = automation(&a);
            assert_eq!(before["goal"]["paused"], "person");
            assert_eq!(before["prCare"]["wakes"], 3);
            waiting(&a);
            a.workspace.persist_move().unwrap();
            b.workspace.persist_move().unwrap();
            let mut row = sending_row(&p);
            a.workspace.moves().begin(row.clone()).unwrap();
            rpc.move_peer = Some(Arc::new(Cut { peer:b.rpc_service(), after:cut }));
            let result = rpc.prepare_move(&p,&mut row).await;
            assert_eq!(result.is_ok(),committed,"{cut}: {result:?}");
            if cut == "edit" { assert_eq!(result.unwrap_err().to_string(), "source changed"); }
            assert!(automation(&b).as_object().unwrap().is_empty(), "{cut}");
            assert_eq!(a.agent_accounts.limit("thread").is_none(), committed, "{cut}");
            if committed {
                assert_eq!(automation(&a), json!({}));
                let prepared = b.workspace.moves().row("thread").unwrap();
                assert_eq!(serde_json::to_value(prepared.automation).unwrap(), before);
            } else {
                assert_eq!(automation(&a), before);
            }
            if cut == "commit" {
                assert!(rpc.deliver_once(&row).await.is_err());
                assert!(b.workspace.is_host("thread"));
            }
            assert_eq!(a.workspace.is_host("thread"),!committed,"{cut}");
            assert!(!(a.workspace.is_host("thread") && b.workspace.is_host("thread")));
            // Drop both engines without draining the move outbox or calling shutdown.
        }
        let a = engine(&dir.path().join("first"),"first");
        let b = engine(&dir.path().join("second"),"second");
        let mut rpc = (*a.rpc_service()).clone();
        rpc.move_peer = Some(b.rpc_service());
        let pending = a.workspace.moves().pending().pop().unwrap();
        assert_eq!(pending.phase,if committed { Phase::Committed } else { Phase::Aborting });
        if cut == "commit" {
            // B committed and moved on while the receipt for A was lost.
            assert!(a.workspace.request_transaction(|doc|
                doc.move_chat("thread","second","third","elsewhere","main","other")).unwrap());
            rpc.move_peer = Some(Arc::new(Cut { peer:b.rpc_service(), after:"commit" }));
            assert!(rpc.deliver_once(&pending).await.is_err());
            assert_eq!(a.workspace.moves().row("thread").unwrap().phase,Phase::Committed);
            rpc.move_peer = Some(b.rpc_service());
        }
        rpc.deliver_once(&pending).await.unwrap();
        if cut == "commit" {
            assert_eq!(a.workspace.moves().row("thread").unwrap().phase,Phase::Away);
            assert_eq!(a.workspace.chat("thread").unwrap().unwrap().device_id,"third");
        }
        assert_eq!(a.workspace.is_host("thread"),!committed,"{cut}");
        assert_eq!(b.workspace.is_host("thread"),committed,"{cut}");
        let (owner, other) = if committed { (&b, &a) } else { (&a, &b) };
        assert_eq!(automation(owner), before, "{cut}");
        assert_eq!(automation(other), json!({}), "{cut}");
        assert_eq!(a.agent_accounts.limit("thread").is_none(), committed, "{cut}");
        assert!(b.agent_accounts.limit("thread").is_none());
        let handle = b.doc_host.open_local("thread").unwrap();
        let marker = format!("move:second:{}", pending.id);
        let history = handle.doc().read_entries().unwrap();
        assert_eq!(history.iter().filter(|e| e.id == marker).count(), usize::from(committed), "{cut}");
        if !committed && let Some(r) = b.workspace.moves().row("thread") {
            assert_eq!(r.phase,Phase::Discarded);
            assert!(!b.rpc_service().stage(&r).unwrap().exists());
        }
        let expected = if cut == "edit" { "newer save" } else { "unstaged" };
        assert_eq!(fs::read(source.join("edit")).unwrap(),expected.as_bytes());
        assert_eq!(fs::read(target.join("edit")).unwrap(),b"leave this here");
    }
}

#[tokio::test]
async fn cancel_and_commit_compete_for_one_durable_transition() {
    let dir = tempfile::tempdir().unwrap();
    let (a,b,rpc) = pair(dir.path(),dir.path());
    let p: Request = serde_json::from_value(params(dir.path())).unwrap();
    let mut row = sending_row(&p);
    a.workspace.moves().begin(row.clone()).unwrap();
    assert!(a.workspace.moves().begin(sending_row(&p)).is_err());
    let edit = json!({"chatId":"thread","messageId":"one","files":"keep","text":"edited"});
    let plan = call(&rpc, methods::PLAN_CHAT_REWIND, edit.clone()).await.unwrap();
    assert!(plan["blockers"].as_array().unwrap().contains(&json!("moving")));
    for method in [methods::REWIND_CHAT, methods::UNDO_CHAT_REWIND] {
        assert!(call(&rpc, method, edit.clone()).await.unwrap_err().to_string().contains("moving"));
    }
    let mut delayed = row.clone();
    delayed.peer = "first".into();
    delayed.phase = Phase::Receiving;
    b.rpc_service().receive_move("first".into(), json!({
        "step":"abort", "chat":"thread", "id":row.id,
    })).await.unwrap();
    assert!(b.workspace.moves().begin(delayed).is_err());
    call(&rpc,methods::CANCEL_CHAT_MOVE,json!({"chatId":"thread"})).await.unwrap();
    row.phase = Phase::Committed;
    assert!(a.workspace.moves().replace(row,Phase::Outgoing).is_err());
    assert!(a.workspace.is_host("thread") && !b.workspace.is_host("thread"));
}

#[test]
fn unrelated_histories_and_an_unmerged_index_are_conflicts() {
    let dir = tempfile::tempdir().unwrap();
    let (a,b) = repo(dir.path());
    let mut scan = tree::scan(&a,true).unwrap();
    let err = tree::base(&mut scan,&["1".repeat(40)]).unwrap_err();
    assert_eq!(Reason::classify(&err).code,Code::NoCommonCommit);
    git(&a,&["update-index","--assume-unchanged","edit"]);
    let problem = Reason::classify(&tree::scan(&a,true).err().unwrap());
    assert_eq!(problem.code, Code::UnsupportedFile);
    assert_eq!(problem.path.as_deref(), Some("edit"));
    git(&a,&["update-index","--no-assume-unchanged","edit"]);
    git(&a,&["add","-N","new file.bin"]);
    assert!(tree::scan(&a,true).is_err());
    git(&b,&["checkout","-b","other"]);
    git(&b,&["commit","-am","first"]);
    git(&b,&["checkout","feature"]);
    fs::write(b.join("edit"),"second").unwrap();
    git(&b,&["commit","-am","second"]);
    let status = std::process::Command::new("git").args(["-c","user.name=Test","-c","user.email=test@example.invalid",
        "merge","--no-commit","other"]).current_dir(&b).output().unwrap();
    assert!(!status.status.success());
    let problem = Reason::classify(&tree::scan(&b,true).err().unwrap());
    assert_eq!(problem.code, Code::Unmerged);
    assert_eq!(problem.path.as_deref(), Some("edit"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_turn_requires_confirmation_then_continues_from_history_with_changes_left_behind() {
    let dir = tempfile::tempdir().unwrap();
    let (source,target) = repo(dir.path());
    let (a,b,rpc) = pair(dir.path(),&source);
    b.workspace.create_space("local", "second", target.to_str().unwrap(), None, true).unwrap();
    fs::create_dir(target.join("private")).unwrap();
    fs::write(target.join("private/local"), "from target").unwrap();
    let prep = b.doc_host.preparation().unwrap();
    prep.envs.set("local", serde_json::from_value(json!({
        "copy":["private/local"], "waitForReady":false
    })).unwrap()).unwrap();
    waiting(&b);
    a.sessions.goals().unwrap().seed_move_goal("thread", "");
    let request = a.doc_host.request_from_chat_row("thread","/stream 180").unwrap();
    a.sessions.dispatch("thread", HarnessId::Mock, request, Some("started".into())).await.unwrap();
    let mut p = params(&target);
    p["takeChanges"] = false.into();
    let plan = call(&rpc,methods::PLAN_CHAT_MOVE,p.clone()).await.unwrap();
    assert_eq!(plan["busy"],true,"{plan}");
    assert!(plan["warnings"].as_array().unwrap().iter().any(|w| w == "turnStops"));
    assert!(call(&rpc,methods::MOVE_CHAT,p.clone()).await.is_err());
    assert!(a.sessions.turn_in_flight("thread"));
    p["confirmTurnStop"] = true.into();
    call(&rpc,methods::MOVE_CHAT,p).await.unwrap();
    let row = finished(&rpc).await;
    assert_eq!(row.phase,Phase::Away,"{row:?}");
    assert!(!a.sessions.has_run("thread"));
    let work = PathBuf::from(b.workspace.chat("thread").unwrap().unwrap().cwd.unwrap());
    // With this computer's own settings: line endings are checked out by them.
    let status = std::process::Command::new("git").args(["status","--porcelain"]).current_dir(&work).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&status.stdout),"");
    assert_eq!(git(&work,&["rev-parse","HEAD"]),git(&source,&["rev-parse","HEAD"]));
    assert_eq!(fs::read(source.join("edit")).unwrap(),b"unstaged");
    let handle = b.doc_host.open_local("thread").unwrap();
    let prompt = format!("move-{}",row.id);
    tokio::time::timeout(Duration::from_secs(30),async {
        while !handle.doc().read_entries().unwrap().iter().any(|m| m.id == prompt) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }).await.expect("the interrupted turn continues once");
    assert!(!a.sessions.goals().unwrap().has_goal("thread"));
    let goal = b.sessions.goals().unwrap().moved_goal_view("thread");
    assert_eq!(goal["spent"]["turns"], 4, "the interruption must not cost a fifth turn: {goal}");
    assert!(goal["pausedBy"].is_null(), "{goal}");
    assert!(!prep.envs.blocked("thread"));
    assert_eq!(fs::read(work.join("private/local")).unwrap(), b"from target");
    assert!(b.agent_accounts.limit("thread").is_none());
    assert_eq!(handle.doc().read_entries().unwrap().iter().filter(|m| m.id == prompt).count(),1);
    let request = a.doc_host.request_from_chat_row("thread","should not run").unwrap();
    assert!(a.sessions.dispatch("thread", HarnessId::Mock, request, None).await.is_err());
}

#[tokio::test]
async fn plan_reports_git_reasons_and_paths_without_changing_blockers() {
    let dir = tempfile::tempdir().unwrap();
    let (source,target) = repo(dir.path());
    let (_a,_b,rpc) = pair(dir.path(),&source);
    let params = params(&target);
    let check = |reason: Value| {
        let p = params.clone();
        let rpc = &rpc;
        async move {
            let plan = call(rpc,methods::PLAN_CHAT_MOVE,p).await.unwrap();
            assert_eq!(plan["blockers"],json!(["conflict"]),"{plan}");
            assert_eq!(plan["reasons"],json!([reason]),"{plan}");
        }
    };
    fs::write(source.join(".git/CHERRY_PICK_HEAD"),git(&source,&["rev-parse","HEAD"])).unwrap();
    check(json!({"code":"gitOperation"})).await;
    fs::remove_file(source.join(".git/CHERRY_PICK_HEAD")).unwrap();
    git(&source,&["checkout","--detach"]);
    check(json!({"code":"detachedHead"})).await;
    git(&source,&["checkout","feature"]);
    fs::File::create(source.join("edit")).unwrap().set_len(17 << 20).unwrap();
    check(json!({"code":"tooLarge","path":"edit"})).await;
    let head = String::from_utf8(git(&source,&["rev-parse","HEAD"])).unwrap();
    git(&source,&["update-index","--add","--cacheinfo","160000",head.trim(),"linked"]);
    check(json!({"code":"submodule","path":"linked"})).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changed_source_is_reported_in_failed_detail_and_keeps_ownership() {
    let dir = tempfile::tempdir().unwrap();
    let (source,target) = repo(dir.path());
    let (a,b,mut rpc) = pair(dir.path(),&source);
    rpc.move_peer = Some(Arc::new(Cut { peer:b.rpc_service(), after:"edit" }));
    call(&rpc,methods::MOVE_CHAT,params(&target)).await.unwrap();
    let row = finished(&rpc).await;
    assert_eq!(row.phase,Phase::Aborted);
    assert_eq!(row.status.error.as_deref(),Some("conflict"));
    let detail: Value = serde_json::from_str(row.status.detail.as_deref().unwrap()).unwrap();
    assert_eq!(detail["reasons"],json!([{"code":"sourceChanged"}]));
    assert_eq!(row.status.reasons[0].code, Code::SourceChanged);
    assert!(a.workspace.is_host("thread") && !b.workspace.is_host("thread"));
}

#[test]
fn failure_codes_survive_peer_errors_without_disclosing_git_stderr() {
    for code in [Code::CloneFailed,Code::TooLarge,Code::NoSpace,Code::SourceChanged,Code::Other] {
        let err = anyhow::Error::from(failed(code.file("path")));
        let reason = Reason::classify(&err);
        assert_eq!(reason.code,code);
        assert_eq!(reason.path.as_deref(),Some("path"));
    }
    let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
    assert_eq!(Reason::classify(&full.into()).code,Code::NoSpace);
    assert_eq!(Reason::classify(&anyhow::anyhow!("unknown")).code,Code::Other);
}

#[tokio::test]
async fn a_damaged_database_is_kept_aside_and_only_disables_moves_for_this_boot() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("first");
    // Model a cold start. A live SQLite handle from an earlier engine
    // in the same runtime prevents renaming the file on Windows.
    let store = profile(&data).store_root().to_path_buf();
    fs::create_dir_all(&store).unwrap();
    let path = store.join("chat-moves.sqlite3");
    fs::write(&path,b"broken database fixture").unwrap();
    {
        let (a,_b,rpc) = pair(dir.path(),dir.path());
        assert!(!a.workspace.moves().available("thread"));
        assert!(a.workspace.is_host("thread"));
        let plan = call(&rpc,methods::PLAN_CHAT_MOVE,params(dir.path())).await.unwrap();
        assert_eq!(plan["blockers"],json!(["conflict"]));
        assert!(call(&rpc,methods::MOVE_CHAT,params(dir.path())).await.is_err());
        let backup = fs::read_dir(&store).unwrap().flatten().find(|f|
            f.file_name().to_string_lossy().starts_with("chat-moves.sqlite3.damaged-")).unwrap();
        assert_eq!(fs::read(backup.path()).unwrap(), b"broken database fixture");
    }
    let again = engine(&data,"first");
    assert!(again.workspace.moves().available("thread"));
}

#[tokio::test]
async fn one_unknown_phase_preserves_other_decisions_and_respects_the_registry_host() {
    let dir = tempfile::tempdir().unwrap();
    let p: Request = serde_json::from_value(params(dir.path())).unwrap();
    let path = {
        let (a,_b,_rpc) = pair(dir.path(),dir.path());
        a.workspace.create_chat("elsewhere",None,Some("second"),None,None).unwrap();
        a.workspace.persist_move().unwrap();
        a.doc_host.store().path().parent().unwrap().join("chat-moves.sqlite3")
    };
    {
        let db = rusqlite::Connection::open(&path).unwrap();
        for chat in ["elsewhere","thread","untouched"] {
            let mut row = sending_row(&p);
            row.status.chat_id = chat.into();
            row.phase = Phase::Away;
            let mut value = serde_json::to_value(row).unwrap();
            if chat != "untouched" { value["phase"] = "FutureVersion".into(); }
            db.execute("INSERT INTO moves(chat,body) VALUES(?1,?2)",
                rusqlite::params![chat,serde_json::to_vec(&value).unwrap()]).unwrap();
        }
    }
    let a = engine(&dir.path().join("first"),"first");
    let book = a.workspace.moves();
    assert!(!book.available("elsewhere") && !book.available("thread"));
    assert!(book.available("untouched") && book.available("another"));
    assert_eq!(book.row("untouched").unwrap().phase,Phase::Away);
    assert!(book.begin(sending_row(&p)).is_err());
    assert!(a.workspace.is_host("thread"));
    assert!(!a.workspace.is_host("elsewhere"));
    let request = a.doc_host.request_from_chat_row("elsewhere","must not run").unwrap();
    assert!(a.sessions.dispatch("elsewhere",HarnessId::Mock,request,None).await.is_err());
    assert!(book.reject("another",&uuid::Uuid::new_v4().to_string(),"second").is_ok());
}

#[tokio::test]
async fn only_live_or_waiting_children_prevent_a_parent_move() {
    use wavex_proto::SessionStatus;
    let dir = tempfile::tempdir().unwrap();
    let (a,_b,rpc) = pair(dir.path(),dir.path());
    a.workspace.create_chat_with_parent("child",None,Some("first"),None,None,Some("thread".into())).unwrap();
    for (status, blocked) in [(SessionStatus::Working,true),(SessionStatus::AwaitingInput,true),
                              (SessionStatus::Errored,false),(SessionStatus::Idle,false)] {
        let session = wavex_proto::Session {
            chat_id:"child".into(),device_id:"first".into(),status,started_at:None,
            updated_at:chrono::Utc::now(),running_subagents:0,background_tasks:vec![],
            last_completed_turn:None,last_turn_outcome:None,terminal_activity:None,
            waiting:None,blocked_on_wait:false,
        };
        a.workspace.request_transaction(|doc| doc.upsert_session(&session)).unwrap();
        if blocked {
            let plan = call(&rpc,methods::PLAN_CHAT_MOVE,params(dir.path())).await.unwrap();
            assert_eq!(plan["blockers"],json!(["childChats"]),"{plan}");
        } else {
            assert!(rpc.personal("thread","first").is_ok());
        }
    }
}

fn automation(core: &crate::EngineCore) -> Value {
    serde_json::to_value(Automation {
        goal: core.sessions.goals().unwrap().export_move("thread").unwrap(),
        pr_care: core.sessions.care().unwrap().export_move("thread"),
    }).unwrap()
}

fn waiting(core: &crate::EngineCore) {
    let until = crate::now_ms() + 3_600_000;
    core.agent_accounts.publish_limit(&crate::agent_accounts::limits::Pending {
        view: wavex_proto::ChatLimit {
            chat_id:"thread".into(), harness: HarnessId::Mock, account_id:"local".into(),
            account_label:"Local".into(), resets_at:Some(until), next:None, unsent:false,
            state:wavex_proto::LimitState::Waiting, wait_until:Some(until),
        },
        message:"message".into(), model:None, token:"local".into(), tried:vec![],
    }).unwrap();
}

#[tokio::test]
async fn undecided_candidates_conflict_and_checks_and_helpers_require_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let (source, target) = repo(dir.path());
    let (a, _b, rpc) = pair(dir.path(), &source);
    let goals = a.sessions.goals().unwrap();
    goals.seed_candidate("thread", false);
    let plan = call(&rpc, methods::PLAN_CHAT_MOVE, params(&target)).await.unwrap();
    assert_eq!(plan["blockers"], json!(["conflict"]));
    assert_eq!(plan["reasons"], json!([{"code":"comparison"}]));
    goals.seed_candidate("thread", true);
    for kind in ["check", "helper"] {
        goals.seed_move_goal("thread", kind);
        let plan = call(&rpc, methods::PLAN_CHAT_MOVE, params(&target)).await.unwrap();
        assert_eq!(plan["blockers"], json!([]), "{plan}");
        assert_eq!(plan["busy"], true, "{kind}");
        assert!(goals.export_move("thread").is_err());
    }
}

#[test]
fn legacy_snapshot_has_no_automation() {
    let snapshot: Snapshot = serde_json::from_value(json!({"doc":"","held":[],"files":{}})).unwrap();
    assert_eq!(serde_json::to_value(snapshot.automation).unwrap(), json!({}));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moved_edit_preserves_only_the_current_provider_generation_and_leaves_file_history_home() {
    let dir = tempfile::tempdir().unwrap();
    let (source, target) = repo(dir.path());
    let (a, b, rpc) = pair(dir.path(), &source);
    let handle = a.doc_host.open_local("thread").unwrap();
    handle.write_user_message("before", "original", 1).unwrap();
    let doc = handle.doc();
    let mark = |id: &str| wavex_doc::ProviderSessionMark {
        session_id: id.into(), cwd: source.display().to_string(), seen: None,
    };
    doc.set_provider_session("codex", &mark("old")).unwrap();
    let before = doc.read_entries_whole().unwrap();
    let mut after = before.clone();
    after[0].id = "edited".into();
    doc.rewind(&before, 0, &after, None, "cut").unwrap();
    doc.set_provider_session("mock", &mark("new")).unwrap();
    call(&rpc, methods::MOVE_CHAT, params(&target)).await.unwrap();
    let end = finished(&rpc).await;
    assert_eq!(end.phase, Phase::Away, "{end:?}");
    let h = b.doc_host.open_local("thread").unwrap();
    assert_eq!(h.doc().rewind_id().as_deref(), Some("cut"));
    assert!(h.doc().provider_session("codex").is_none());
    assert_eq!(h.doc().provider_session("mock").unwrap().session_id, "new");
    let edit = json!({"chatId":"thread","messageId":"edited","earlierChatId":"archive"});
    let target_rpc = b.rpc_service();
    let plan = call(&target_rpc, methods::PLAN_CHAT_REWIND, edit.clone()).await.unwrap();
    assert_eq!(plan["files"]["state"], "unavailable", "{plan}");
    let error = call(&target_rpc, methods::UNDO_CHAT_REWIND, edit).await.unwrap_err();
    assert!(error.to_string().contains("previous device"), "{error}");
    a.shutdown().await;
    b.shutdown().await;
}
