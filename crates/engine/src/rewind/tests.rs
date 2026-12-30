use super::*;
use wavex_rpc::{Caller, RpcService, with_caller};

fn fixture() -> (tempfile::TempDir, crate::EngineCore, Service, Arc<ChatDocHandle>) {
    let tmp = tempfile::tempdir().unwrap();
    let core = crate::EngineCore::assemble_with_profile(
        crate::EngineProfile::local(tmp.path()).unwrap(),
        Arc::new(crate::registry::HarnessRegistry::new()),
        wavex_proto::HarnessId::Codex,
        None,
    )
    .unwrap();
    let here = core.workspace.device_id();
    core.workspace
        .create_chat("chat", None, Some(here), None, Some(tmp.path().to_string_lossy().to_string()))
        .unwrap();
    let service = Service {
        docs: core.doc_host.clone(),
        sessions: core.sessions.clone(),
        workspace: core.workspace.clone(),
    };
    let handle = service.docs.open("chat").unwrap();
    handle.write_user_message("first", "first", 1).unwrap();
    handle.write_user_message("last", "last", 2).unwrap();
    (tmp, core, service, handle)
}

fn edit() -> Value {
    json!({"chatId":"chat","messageId":"last","text":"edited","files":"keep"})
}

#[tokio::test]
async fn rewind_keeps_queue_child_and_archive_then_undo() {
    let (_tmp, core, s, h) = fixture();
    let here = core.workspace.device_id();
    core.workspace
        .create_chat_with_parent("child", None, Some(here), None, None, Some("chat".into()))
        .unwrap();
    core.doc_host.pause_all_queues();
    let q = core.doc_host.queue_message_with_behavior("chat", "wait", vec![], true).unwrap();
    let plan = s.handle(methods::PLAN_CHAT_REWIND, edit()).await.unwrap();
    assert_eq!(plan["children"], 1);
    assert_eq!(plan["session"], "text");
    assert_eq!(plan["messages"], 1);
    let response = s.handle(methods::REWIND_CHAT, edit()).await.unwrap();
    let archive = response["earlierChatId"].as_str().unwrap();
    assert!(s.workspace.chat(archive).unwrap().unwrap().archived);
    assert!(!s.workspace.chat("child").unwrap().unwrap().archived);
    assert_eq!(read(&s.docs.open(archive).unwrap()).unwrap()[1].id, "last");
    assert!(read(&h).unwrap()[1].id.starts_with("rewind-"));
    s.docs.drain_queue(&h).await;
    assert_eq!(h.doc().read_queue().unwrap()[0].id, q);
    let undo = json!({"chatId":"chat","earlierChatId":archive});
    s.handle(methods::UNDO_CHAT_REWIND, undo.clone()).await.unwrap();
    assert_eq!(read(&h).unwrap()[1].id, "last");
    assert!(s.handle(methods::UNDO_CHAT_REWIND, undo).await.is_err());
    assert!(s.workspace.chat(archive).unwrap().unwrap().archived);
}

#[tokio::test]
async fn rewind_refuses_agents_and_late_undo_and_invalidates_wakes() {
    let (_tmp, core, s, h) = fixture();
    let rpc = core.rpc_service();
    for method in [methods::PLAN_CHAT_REWIND, methods::REWIND_CHAT, methods::UNDO_CHAT_REWIND] {
        assert!(!wavex_rpc::agent_allowed(method));
        for caller in [
            Caller::Agent { chat: Some("chat".into()) },
            Caller::peer(None),
            Caller::Peer { device: None, user: Some("guest".into()), runner: false },
            Caller::Peer { device: None, user: Some(core.workspace.owner().to_owned()), runner: true },
        ] {
            assert!(with_caller(caller, rpc.handle(method, edit())).await.is_err());
        }
    }
    let generation = s.docs.rewinds().generation("chat");
    let r = s.handle(methods::REWIND_CHAT, edit()).await.unwrap();
    assert!(s.docs.deliver_wake("chat", "old", "stale", generation).await.is_err());
    h.write_user_message("next", "another", now()).unwrap();
    let undo = json!({"chatId":"chat","earlierChatId":r["earlierChatId"]});
    assert!(s.handle(methods::UNDO_CHAT_REWIND, undo).await.is_err());
    assert_eq!(read(&h).unwrap().last().unwrap().id, "next");
}

#[tokio::test]
async fn rewind_does_not_cut_until_running_turn_has_stopped() {
    let (_tmp, _core, s, h) = fixture();
    s.sessions.seed_status("chat", wavex_proto::SessionStatus::Working);
    let plan = s.handle(methods::PLAN_CHAT_REWIND, edit()).await.unwrap();
    assert_eq!(plan["running"], true);
    assert!(s.handle(methods::REWIND_CHAT, edit()).await.is_err());
    assert_eq!(read(&h).unwrap().len(), 2);
}

#[tokio::test]
async fn rewind_recovers_before_archive_after_archive_after_files_and_after_commit() {
    for stage in 0..=4 {
        let (tmp, _core, s, h) = fixture();
        let root = tmp.path().join("repo");
        fs::create_dir(&root).unwrap();
        let change = files::example_change(&root);
        let entries = read(&h).unwrap();
        let store = s.docs.rewinds();
        let intent = Intent {
            token: id(),
            chat: "chat".into(),
            archive: id(),
            start: 1,
            edited: id(),
            undo: false,
            changes: vec![change],
            children: vec![],
            queued: vec![],
        };
        save(&store.path("chat", "pending"), &intent).unwrap();
        if stage >= 1 {
            s.archive(s.chat("chat").unwrap(), &intent.archive, &entries).unwrap();
        }
        if stage >= 2 {
            s.apply(&intent).unwrap();
        }
        if stage >= 3 {
            h.doc().rewind(&entries, 1, &[], None, &intent.token).unwrap();
        }
        if stage >= 4 {
            s.docs.persist_fork(&h).unwrap();
        }
        s.recover();
        s.recover();
        assert_eq!(read(&h).unwrap().len(), if stage < 3 { 2 } else { 1 });
        assert_eq!(root.join("added").exists(), stage < 3);
        assert_eq!(s.workspace.chat(&intent.archive).unwrap().is_some(), stage >= 3);
        assert!(!store.path("chat", "pending").exists());
    }
}

#[tokio::test]
async fn unreadable_rewind_record_is_nonfatal() {
    let (_tmp, _core, s, h) = fixture();
    let store = s.docs.rewinds();
    fs::create_dir_all(&store.dir).unwrap();
    fs::write(store.path("chat", "pending"), b"broken").unwrap();
    s.recover();
    assert_eq!(read(&h).unwrap().len(), 2);
}

#[tokio::test]
async fn rewind_keeps_attachments_unless_the_person_replaces_them() {
    let (_tmp, _core, s, h) = fixture();
    let mut entry = read(&h).unwrap().pop().unwrap();
    entry.parts = vec![MessagePart::Text {
        id: "text".into(),
        text: crate::doc_host::queued_message_prompt("old", &["image.png".into()]),
    }];
    for (params, count) in [(edit(), 1), (json!({"text":"edited","attachments":[]}), 0)] {
        let (_, cmd) = s.replacement(&h, &entry, "chat", &params, "edited").unwrap();
        let SessionCommandPayload::Run { request, .. } = cmd.payload else { panic!() };
        assert_eq!(request.attachments.len(), count);
        assert_eq!(request.prompt.contains("image.png"), count == 1);
        assert!(request.resume.is_none());
    }
}

#[tokio::test]
async fn rewind_restart_reopens_durable_decision_and_undo_record() {
    for committed in [false, true] {
        let (tmp, core, s, h) = fixture();
        let root = tmp.path().join("repo");
        fs::create_dir(&root).unwrap();
        let intent = Intent {
            token: id(),
            chat: "chat".into(),
            archive: id(),
            start: 1,
            edited: id(),
            undo: false,
            changes: vec![files::example_change(&root)],
            children: vec![],
            queued: vec![],
        };
        let entries = read(&h).unwrap();
        s.docs.persist_fork(&h).unwrap();
        save(&s.docs.rewinds().path("chat", "pending"), &intent).unwrap();
        s.archive(s.chat("chat").unwrap(), &intent.archive, &entries).unwrap();
        s.apply(&intent).unwrap();
        if committed {
            let (entry, _) = s.replacement(&h, &entries[1], "chat", &edit(), &intent.edited).unwrap();
            h.doc().rewind(&entries, 1, &[entry], None, &intent.token).unwrap();
            s.docs.persist_fork(&h).unwrap();
        }
        core.shutdown().await;
        drop((h, s, core));
        let next = crate::EngineCore::assemble_with_profile(
            crate::EngineProfile::local(tmp.path()).unwrap(),
            Arc::new(crate::registry::HarnessRegistry::new()),
            wavex_proto::HarnessId::Codex,
            None,
        )
        .unwrap();
        let s = Service {
            docs: next.doc_host.clone(),
            sessions: next.sessions.clone(),
            workspace: next.workspace.clone(),
        };
        let h = s.docs.open("chat").unwrap();
        assert_eq!(root.join("added").exists(), !committed);
        assert!(!s.docs.rewinds().path("chat", "pending").exists());
        if committed {
            assert_eq!(read(&h).unwrap()[1].id, intent.edited);
            s.handle(methods::UNDO_CHAT_REWIND, json!({"chatId":"chat","earlierChatId":intent.archive}))
                .await
                .unwrap();
            assert!(root.join("added").exists());
        }
        assert_eq!(read(&h).unwrap(), entries);
        next.shutdown().await;
    }
}
