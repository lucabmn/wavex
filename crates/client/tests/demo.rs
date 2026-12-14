use std::sync::Arc;
use std::time::{Duration, Instant};

use wavex_client::events::NullListener;
use wavex_client::{
    ChatIndicator, Client, ClientConfig, Credentials, DemoFixture, DemoOptions, MessageRole,
    MessageStatus, SendOutcome, SendRequest, StreamSpeed, TranscriptScale,
};

fn demo(options: DemoOptions) -> (Client, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut config = ClientConfig::new("https://edge.invalid", dir.path());
    config.device_id = "ios-test".into();
    config.device_name = "Test iPhone".into();
    let client = Client::new(config, Credentials::Demo(options), Arc::new(NullListener)).unwrap();
    (client, dir)
}

fn fast() -> DemoOptions {
    DemoOptions {
        stream_speed: StreamSpeed::Fast,
        ..Default::default()
    }
}

fn wait_for(what: &str, timeout: Duration, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < timeout, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn ids(rows: &[Arc<wavex_client::SessionRow>]) -> Vec<&str> {
    rows.iter().map(|r| r.id.as_str()).collect()
}

#[test]
fn front_page_mirrors_the_desktop_sidebar() {
    let (client, _dir) = demo(fast());
    let ws = client.workspace();
    assert!(ws.synced && ws.pins_ready);
    assert_eq!(ids(&ws.front.pinned), ["chat-veil", "chat-picker"]);
    let sections: Vec<(&str, Vec<&str>)> = ws
        .front
        .sections
        .iter()
        .map(|s| (s.name.as_str(), ids(&s.sessions)))
        .collect();
    assert_eq!(
        sections,
        [
            ("P0", vec!["chat-tabs", "chat-errored"]),
            ("Mobile", vec!["chat-ios-scroll", "chat-ios-keyboard"]),
        ]
    );
    assert_eq!(
        ids(&ws.front.recent),
        [
            "chat-visuals",
            "chat-release",
            "chat-task-pricing",
            "chat-cjk",
            "chat-home",
            "chat-task-email",
            "chat-juno",
            "chat-task-certs",
            "chat-task-support",
            "chat-deploy",
            "chat-scout",
            "chat-task-changelog",
            "chat-quill",
            "chat-task-faq",
            "chat-otto",
            "chat-penny",
            "chat-blog"
        ],
        "the agents' chats are chats like any other, as in the desktop's sidebar"
    );
    assert_eq!(ids(&ws.archived), ["chat-oklch", "chat-presence"]);
    assert_eq!(
        ids(ws.children("chat-veil")),
        ["chat-side-easing", "chat-side"]
    );

    let veil = ws.session("chat-veil").unwrap();
    assert_eq!(veil.indicator, ChatIndicator::Working);
    assert!(veil.working_since_ms.is_some());
    assert!(veil.pinned);
    assert_eq!(veil.project.as_ref().unwrap().name, "wavex");
    assert_eq!(veil.device_name.as_deref(), Some("MacBook Pro"));
    assert!(veil.device_online);
    assert_eq!(veil.model_label.as_deref(), Some("Fable 5"));
    assert_eq!(veil.branch.as_deref(), Some("veil-fade"));
    assert_eq!(veil.time_label, "now");
    assert_eq!(
        ws.session("chat-picker").unwrap().indicator,
        ChatIndicator::AwaitingInput
    );
    assert_eq!(
        ws.session("chat-errored").unwrap().indicator,
        ChatIndicator::Errored
    );
    assert_eq!(
        ws.session("chat-tabs").unwrap().section_id.as_deref(),
        Some("section-p0")
    );

    let prs = &ws.pull_requests;
    assert_eq!(ids(&prs.open), ["chat-veil", "chat-ios-scroll"]);
    assert_eq!(ids(&prs.merged), ["chat-picker"]);
    assert_eq!(ids(&prs.closed), ["chat-tabs"]);

    let wavex = ws.project("space-wavex").unwrap();
    assert_eq!(wavex.indicator, ChatIndicator::AwaitingInput);
    assert!(wavex.unseen_count >= 2);
    let clone = ws.project("space-wavex-vps").unwrap();
    assert_eq!(clone.group_key, wavex.group_key);
    assert_eq!(clone.group_name, "wavex");
    assert_eq!(clone.color_index, wavex.color_index);
    let cjk = ws.session("chat-cjk").unwrap();
    assert_eq!(cjk.project.as_ref().unwrap().color_index, wavex.color_index);
    assert_ne!(ws.project("space-edge").unwrap().group_key, wavex.group_key);
    // An agent's chats run in no project, so they are all here too.
    assert_eq!(
        ids(&ws.projectless),
        [
            "chat-visuals",
            "chat-task-pricing",
            "chat-home",
            "chat-task-email",
            "chat-juno",
            "chat-task-certs",
            "chat-task-support",
            "chat-scout",
            "chat-task-changelog",
            "chat-quill",
            "chat-task-faq",
            "chat-otto",
            "chat-penny"
        ]
    );
    assert!(ws.devices.iter().any(|d| d.is_self && d.id == "ios-test"));
    assert!(!ws.device("dev-studio").unwrap().online);

    let hits = client.search("scroll", 5);
    assert_eq!(hits[0].session.id, "chat-ios-scroll");
}

#[test]
fn sidebar_writes_reorder_the_front_page() {
    let (client, _dir) = demo(fast());
    client.pin_session("chat-home").unwrap();
    assert_eq!(
        ids(&client.workspace().front.pinned),
        ["chat-veil", "chat-picker", "chat-home"]
    );
    client
        .move_pin("chat-home", None, Some("chat-veil".into()))
        .unwrap();
    assert_eq!(
        ids(&client.workspace().front.pinned),
        ["chat-home", "chat-veil", "chat-picker"]
    );
    client.unpin_session("chat-veil").unwrap();
    let section = client.create_section("Later").unwrap();
    client
        .assign_section("chat-deploy", Some(section.clone()))
        .unwrap();
    let ws = client.workspace();
    let later = ws.front.sections.iter().find(|s| s.id == section).unwrap();
    assert_eq!(ids(&later.sessions), ["chat-deploy"]);
    assert!(!ids(&ws.front.recent).contains(&"chat-deploy"));
    let members = |client: &Client| {
        let ws = client.workspace();
        ids(&ws
            .front
            .sections
            .iter()
            .find(|s| s.id == section)
            .unwrap()
            .sessions)
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>()
    };
    client
        .place_session(
            "chat-home",
            Some(section.clone()),
            None,
            Some("chat-deploy".into()),
        )
        .unwrap();
    assert_eq!(members(&client), ["chat-home", "chat-deploy"]);
    assert!(!ids(&client.workspace().front.pinned).contains(&"chat-home"));
    client
        .place_session(
            "chat-home",
            Some(section.clone()),
            Some("chat-deploy".into()),
            None,
        )
        .unwrap();
    assert_eq!(members(&client), ["chat-deploy", "chat-home"]);
    client
        .pin_session_at("chat-home", None, Some("chat-picker".into()))
        .unwrap();
    assert_eq!(
        ids(&client.workspace().front.pinned),
        ["chat-home", "chat-picker"]
    );
    assert_eq!(members(&client), ["chat-deploy"]);
    client.set_section_collapsed(&section, true).unwrap();
    client.rename_section(&section, "Someday").unwrap();
    let ws = client.workspace();
    let later = ws.front.sections.iter().find(|s| s.id == section).unwrap();
    assert!(later.collapsed);
    assert_eq!(later.name, "Someday");
    client.delete_section(&section).unwrap();
    assert!(ids(&client.workspace().front.recent).contains(&"chat-deploy"));

    client.archive_session("chat-cjk").unwrap();
    assert!(ids(&client.workspace().archived).contains(&"chat-cjk"));
    client.unarchive_session("chat-cjk").unwrap();
    client.rename_session("chat-cjk", "Renamed").unwrap();
    assert_eq!(
        client.workspace().session("chat-cjk").unwrap().title,
        "Renamed"
    );
    assert!(client.workspace().session("chat-tabs").unwrap().unseen);
    client.mark_seen("chat-tabs");
    assert!(!client.workspace().session("chat-tabs").unwrap().unseen);
    client.delete_session("chat-blog").unwrap();
    assert!(client.workspace().session("chat-blog").is_none());
}

#[test]
fn send_streams_a_reply_and_adopts_the_echo() {
    let (client, _dir) = demo(fast());
    let session = client.open_session("chat-home").unwrap();
    session.set_view_attached(true);
    let before = session.snapshot();
    assert!(before.hydrated);
    assert_eq!(before.transcript_len, 2);
    let first_message = before.entries[0].message.clone();

    let outcome = session
        .send(SendRequest::text("Explain the pipeline"))
        .unwrap();
    let SendOutcome::Started { message_id } = outcome else {
        panic!("idle chat starts a turn: {outcome:?}");
    };
    let echo = session.snapshot();
    assert_eq!(echo.pending.len(), 1);
    assert_eq!(echo.pending[0].message_id, message_id);
    assert!(echo.entry(&message_id).unwrap().echo.is_some());
    assert!(
        !echo.working,
        "a pending send is not confirmed host activity"
    );

    let (tx, rx) = std::sync::mpsc::channel();
    let _watch = session.watch(move |snap| {
        let _ = tx.send(snap.revision);
    });
    assert!(
        rx.recv_timeout(Duration::from_secs(1)).is_ok(),
        "watch delivers the current snapshot"
    );
    wait_for("adoption", Duration::from_secs(5), || {
        session
            .snapshot()
            .entry(&message_id)
            .is_some_and(|e| e.echo.is_none())
    });
    wait_for("reply completes", Duration::from_secs(20), || {
        let snap = session.snapshot();
        let last = snap.transcript().last().unwrap();
        last.message.role == MessageRole::Assistant
            && last.message.status == Some(MessageStatus::Complete)
            && !snap.working
    });
    let after = session.snapshot();
    assert!(rx.try_iter().count() > 0, "watch follows the stream");
    assert!(after.pending.is_empty());
    assert_eq!(after.transcript_len, 4);
    assert!(Arc::ptr_eq(&after.entries[0].message, &first_message));
    let reply = after.transcript().last().unwrap();
    assert!(reply.message.parts.len() >= 4, "reasoning + text + tools");
    wait_for("row idle", Duration::from_secs(5), || {
        client.workspace().session("chat-home").unwrap().indicator == ChatIndicator::Idle
    });
    let row = client.workspace().session("chat-home").unwrap().clone();
    assert_eq!(row.preview.as_deref(), Some("| Stage | Per token |"));
}

#[test]
fn sends_while_working_park_on_the_queue_and_drain() {
    let (client, _dir) = demo(fast());
    let session = client.open_session("chat-deploy").unwrap();
    session.send(SendRequest::text("first")).unwrap();
    wait_for("working", Duration::from_secs(5), || {
        session.composer().live.indicator == ChatIndicator::Working && session.snapshot().streaming
    });
    let outcome = session.send(SendRequest::text("second")).unwrap();
    let SendOutcome::Queued { queue_id } = outcome else {
        panic!("busy chat queues: {outcome:?}");
    };
    assert_eq!(session.composer().queue.len(), 1);
    assert_eq!(session.composer().queue[0].id, queue_id);
    assert!(session.composer().queue[0].from_this_device);
    wait_for("queue drains into a turn", Duration::from_secs(30), || {
        session.composer().queue.is_empty() && session.snapshot().entry(&queue_id).is_some()
    });
    wait_for("idle", Duration::from_secs(30), || {
        !session.snapshot().working
    });
}

#[test]
fn questions_answer_through_respond_input() {
    let (client, _dir) = demo(fast());
    let session = client.open_session("chat-deploy").unwrap();
    session
        .send(SendRequest::text("please ?ask first"))
        .unwrap();
    wait_for("question", Duration::from_secs(10), || {
        session.composer().open_input.is_some()
    });
    wait_for("awaiting input", Duration::from_secs(5), || {
        client.workspace().session("chat-deploy").unwrap().indicator == ChatIndicator::AwaitingInput
    });
    let input = session.composer().open_input.clone().unwrap();
    session
        .respond_input(
            &input.request_id,
            vec![wavex_proto_answer(&input.questions[0].id, "iOS only")],
        )
        .unwrap();
    wait_for("answered", Duration::from_secs(10), || {
        session.composer().open_input.is_none() && !session.snapshot().working
    });
    let last = session.snapshot().transcript().last().unwrap().clone();
    assert!(format!("{:?}", last.message.parts).contains("iOS only"));
}

fn wavex_proto_answer(question_id: &str, label: &str) -> wavex_client::UserInputAnswer {
    wavex_client::UserInputAnswer {
        question_id: question_id.into(),
        labels: vec![label.into()],
    }
}

#[test]
fn interrupt_aborts_the_live_turn() {
    let (client, _dir) = demo(DemoOptions {
        stream_speed: StreamSpeed::Realistic,
        ..Default::default()
    });
    let session = client.open_session("chat-deploy").unwrap();
    session.send(SendRequest::text("long one")).unwrap();
    wait_for("streaming", Duration::from_secs(5), || {
        session.snapshot().streaming
    });
    session.interrupt().unwrap();
    wait_for("aborted", Duration::from_secs(5), || {
        let snap = session.snapshot();
        snap.transcript().last().unwrap().message.status == Some(MessageStatus::Aborted)
            && !snap.working
    });
}

#[test]
fn opening_the_live_chat_finishes_its_stream() {
    let (client, _dir) = demo(fast());
    let session = client.open_session("chat-veil").unwrap();
    assert!(session.snapshot().streaming);
    wait_for("veil completes", Duration::from_secs(20), || {
        !session.snapshot().streaming && !session.snapshot().working
    });
}

#[test]
fn synthetic_transcripts_scale() {
    let (client, _dir) = demo(DemoOptions {
        transcript_scale: TranscriptScale::Huge,
        ..fast()
    });
    let session = client.open_session("chat-veil").unwrap();
    assert_eq!(session.snapshot().transcript_len, 1200);
}

#[test]
fn empty_fixtures() {
    let (client, _dir) = demo(DemoOptions {
        fixture: DemoFixture::NoProjects,
        ..fast()
    });
    let ws = client.workspace();
    assert!(ws.projects.is_empty() && ws.front.recent.is_empty());
    assert!(ws.devices.iter().any(|d| d.is_execution_host));
    let (client, _dir) = demo(DemoOptions {
        fixture: DemoFixture::IosOnly,
        ..fast()
    });
    assert!(client.workspace().execution_devices().is_empty());
}

#[test]
fn new_sessions_are_born_on_chat2() {
    let (client, _dir) = demo(fast());
    let id = client
        .create_session(wavex_client::NewSession {
            target: wavex_client::SessionTarget::Project {
                space_id: "space-edge".into(),
            },
            config: None,
            branch: None,
            cwd: None,
            title: None,
        })
        .unwrap();
    let row = client.workspace().session(&id).unwrap().clone();
    assert_eq!(row.room_gen, 2);
    assert_eq!(row.title, "New session");
    assert_eq!(client.workspace().front.recent[0].id, id);
    let session = client.open_session(&id).unwrap();
    assert_eq!(session.snapshot().transcript_len, 0);
    session
        .send(SendRequest::text("Deploy the landing page"))
        .unwrap();
    wait_for(
        "titled from the first prompt",
        Duration::from_secs(5),
        || client.workspace().session(&id).unwrap().title == "Deploy the landing page",
    );
}

#[test]
fn warm_sessions_are_capped_and_preload_follows_the_front_page() {
    let (client, _dir) = demo(fast());
    client.preload_sessions();
    let open = client.open_session_ids();
    assert_eq!(open.len(), wavex_client::PRELOAD_CAP);
    for id in ["chat-veil", "chat-picker", "chat-tabs", "chat-errored"] {
        assert!(open.iter().any(|o| o == id), "{id} preloaded");
    }
    let attached = client.open_session("chat-home").unwrap();
    attached.set_view_attached(true);
    for id in [
        "chat-cjk",
        "chat-deploy",
        "chat-blog",
        "chat-ios-scroll",
        "chat-ios-keyboard",
    ] {
        client.open_session(id).unwrap();
        client.close_session(id);
    }
    let open = client.open_session_ids();
    assert!(open.len() <= wavex_client::WARM_SESSION_CAP + 2, "{open:?}");
    assert!(
        open.iter().any(|o| o == "chat-home"),
        "attached sessions stay"
    );
    assert!(
        open.iter().any(|o| o == "chat-veil"),
        "streaming sessions stay"
    );
}

#[test]
fn offline_sends_queue_durably_and_deliver_on_recovery() {
    let (client, _dir) = demo(fast());
    let session = client.open_session("chat-deploy").unwrap();
    client.set_network_online(false);
    wait_for("graced offline", Duration::from_secs(8), || {
        client.connectivity().state == wavex_client::ConnectivityState::Offline
    });
    let SendOutcome::Started { message_id } =
        session.send(SendRequest::text("while offline")).unwrap()
    else {
        panic!("idle chat starts a turn");
    };
    std::thread::sleep(Duration::from_millis(400));
    let composer = session.composer();
    assert_eq!(composer.send_state, Some(wavex_client::SendState::Queued));
    assert!(composer.delivery_degraded);
    assert_eq!(
        client
            .workspace()
            .session("chat-deploy")
            .unwrap()
            .send_state,
        Some(wavex_client::SendState::Queued)
    );
    assert!(
        session
            .snapshot()
            .entry(&message_id)
            .unwrap()
            .echo
            .is_some()
    );
    client.set_network_online(true);
    wait_for("delivered after recovery", Duration::from_secs(5), || {
        session
            .snapshot()
            .entry(&message_id)
            .is_some_and(|e| e.echo.is_none())
    });
    wait_for("send state clears", Duration::from_secs(5), || {
        session.composer().send_state.is_none()
    });
}

#[test]
fn idle_chat_send_completes_and_stops_working() {
    let (client, _dir) = demo(fast());
    let session = client.open_session("chat-deploy").unwrap();
    session.set_view_attached(true);
    assert!(!session.snapshot().working);
    session
        .send(SendRequest::text(
            "Summarize the launch post in three bullets.",
        ))
        .unwrap();
    wait_for("reply streams", Duration::from_secs(5), || {
        session.snapshot().streaming
    });
    wait_for(
        "turn completes, working clears",
        Duration::from_secs(15),
        || {
            let snap = session.snapshot();
            let composer = session.composer();
            !snap.working
                && !snap.streaming
                && !composer.live.turn_running
                && !composer.live.can_interrupt
                && snap.transcript().last().unwrap().message.status == Some(MessageStatus::Complete)
        },
    );
    wait_for("row idle", Duration::from_secs(5), || {
        client.workspace().session("chat-deploy").unwrap().indicator == ChatIndicator::Idle
    });
}

#[test]
fn steering_while_busy_sends_a_steer_not_a_queue_row() {
    let (client, _dir) = demo(DemoOptions::default());
    let session = client.open_session("chat-home").unwrap();
    let host = session.composer().host.device_id.clone();
    wavex_client::runtime::shared().block_on(client.list_harnesses(&host));
    session.send(SendRequest::text("first")).unwrap();
    wait_for("turn running and steerable", Duration::from_secs(5), || {
        let composer = session.composer();
        composer.live.turn_running && composer.host.capabilities.mid_turn_steering == Some(true)
    });
    let outcome = session
        .send(SendRequest {
            busy: wavex_client::BusyPolicy::Steer,
            ..SendRequest::text("also this")
        })
        .unwrap();
    assert!(
        matches!(outcome, SendOutcome::Steered { .. }),
        "steer, not queue: {outcome:?}"
    );
    assert!(session.composer().queue.is_empty());
}

#[test]
fn queueing_while_busy_at_realistic_speed() {
    let (client, _dir) = demo(DemoOptions::default());
    let session = client.open_session("chat-home").unwrap();
    session.send(SendRequest::text("first")).unwrap();
    wait_for("turn running", Duration::from_secs(5), || {
        session.composer().live.turn_running
    });
    let SendOutcome::Queued { queue_id } = session.send(SendRequest::text("second")).unwrap()
    else {
        panic!("a running turn parks the send on the queue");
    };
    assert_eq!(session.composer().queue.len(), 1);
    wait_for("queued row delivered", Duration::from_secs(60), || {
        session.composer().queue.is_empty() && session.snapshot().entry(&queue_id).is_some()
    });
    wait_for("idle again", Duration::from_secs(60), || {
        !session.snapshot().working && !session.composer().live.turn_running
    });
}

#[test]
fn sends_to_an_offline_host_park_as_queued_not_working() {
    let (client, _dir) = demo(fast());
    let session = client.open_session("chat-blog").unwrap();
    assert!(!session.composer().host.online);
    let SendOutcome::Started { message_id } =
        session.send(SendRequest::text("Pick a tone ?ask")).unwrap()
    else {
        panic!("idle chat starts a turn");
    };
    std::thread::sleep(Duration::from_millis(400));
    let snap = session.snapshot();
    let composer = session.composer();
    assert_eq!(snap.pending[0].message_id, message_id);
    assert_eq!(snap.pending[0].state, wavex_client::SendState::Queued);
    assert!(!snap.working, "a parked send is not a running turn");
    assert!(!composer.live.turn_running && !composer.live.can_interrupt);
    assert!(composer.delivery_degraded);
    let row = client.workspace().session("chat-blog").unwrap().clone();
    assert_eq!(row.send_state, Some(wavex_client::SendState::Queued));
    assert_eq!(row.host_indicator, ChatIndicator::Idle);
}

#[test]
fn provider_switch_needs_a_host_that_switches() {
    let (client, _dir) = demo(fast());
    let switched = |chat: &str| {
        let mut config = client
            .session_config(chat)
            .expect("demo chats have a config");
        use wavex_proto::HarnessId;
        config.harness = if config.harness == HarnessId::Codex {
            HarnessId::ClaudeCode
        } else {
            HarnessId::Codex
        };
        config.model = None;
        (client.set_session_config(chat, &config), config.harness)
    };
    let (result, harness) = switched("chat-veil");
    result.expect("a host that switches takes the change");
    assert_eq!(client.session_config("chat-veil").unwrap().harness, harness);
    let before = client.session_config("chat-blog").unwrap();
    let (result, _) = switched("chat-blog");
    let error = result.expect_err("an older host refuses").to_string();
    assert!(error.contains("newer Wavex"), "{error}");
    assert_eq!(client.session_config("chat-blog").unwrap(), before);
    let mut model = before.clone();
    model.model = Some("another-model".into());
    client.set_session_config("chat-blog", &model).unwrap();
}

#[test]
fn activity_sleep_wake_and_stop_waiting() {
    let (client, _dir) = demo(fast());
    let ws = client.workspace();
    let keyboard = ws.session("chat-ios-keyboard").unwrap();
    assert_eq!(keyboard.indicator, ChatIndicator::Waiting);
    assert!(keyboard.waits_on_process);
    let blog = ws.session("chat-blog").unwrap();
    let now = chrono::Utc::now().timestamp_millis();
    let until = blog.sleep_until_ms.expect("the demo's sleeper");
    assert!(until > now && blog.woke_at_ms.is_none());
    let scroll = ws.session("chat-ios-scroll").unwrap();
    assert!(scroll.sleep_until_ms.is_none());
    assert!(scroll.woke_at_ms.is_some_and(|at| at < now), "its time came");
    assert!(ws.session("chat-deploy").unwrap().sleep_until_ms.is_none());
    assert!(!ws.session("chat-veil").unwrap().waits_on_process);

    let later = now + 3_600_000;
    client.sleep_session("chat-deploy", Some(later)).unwrap();
    let row = client.workspace().session("chat-deploy").unwrap().clone();
    assert_eq!(row.sleep_until_ms, Some(later));
    assert!(row.revision != ws.session("chat-deploy").unwrap().revision);
    client.sleep_session("chat-deploy", None).unwrap();
    let row = client.workspace().session("chat-deploy").unwrap().clone();
    assert!(row.sleep_until_ms.is_none() && row.woke_at_ms.is_none());
    assert!(client.sleep_session("no-such-chat", Some(later)).is_err());

    client.mark_seen("chat-ios-scroll");
    wait_for("woke settles once seen", Duration::from_secs(5), || {
        client.workspace().session("chat-ios-scroll").unwrap().woke_at_ms.is_none()
    });

    let stopped = wavex_client::runtime::shared().block_on(client.stop_waiting("chat-ios-keyboard")).unwrap();
    assert!(stopped);
    wait_for("the wait ends", Duration::from_secs(5), || {
        let row = client.workspace().session("chat-ios-keyboard").unwrap().clone();
        row.indicator != ChatIndicator::Waiting && !row.waits_on_process
    });
    let again = wavex_client::runtime::shared().block_on(client.stop_waiting("chat-ios-keyboard")).unwrap();
    assert!(!again, "nothing left to stop");
}

#[test]
fn delegation_lists_its_children_as_subagents_and_answers_them_in_their_own_chats() {
    let (client, _dir) = demo(fast());
    let ws = client.workspace();
    let parent = ws.session("chat-release").unwrap().clone();
    assert!(parent.child_asks);
    assert_eq!(parent.indicator, ChatIndicator::AwaitingInput);
    assert_eq!(parent.waiting_on.len(), 3, "{:?}", parent.waiting_on);
    assert!(parent.waiting_on[0].starts_with("Codex · "), "another device, named: {:?}", parent.waiting_on);
    assert!(parent.waiting_on.iter().any(|w| w.ends_with("Draft the release notes")));
    let children = ws.children("chat-release");
    assert_eq!(children.len(), 4);
    assert!(children.iter().all(|c| c.delegated));
    assert!(ws.children("chat-veil").iter().all(|c| !c.delegated));
    assert!(!ws.front.recent.iter().any(|r| r.id.starts_with("chat-release-")));

    let session = client.open_session("chat-release").unwrap();
    let subagents = session.subagents();
    let listed: Vec<(&str, bool)> = subagents
        .iter()
        .filter_map(|s| match &s.origin {
            wavex_client::SubagentOrigin::Delegated { chat_id, asks, .. } => Some((chat_id.as_str(), *asks)),
            wavex_client::SubagentOrigin::Native => None,
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("chat-release-audit", true),
            ("chat-release-notes", false),
            ("chat-release-branch", true),
            ("chat-release-bench", false),
        ]
    );
    assert!(matches!(&subagents[0].origin, wavex_client::SubagentOrigin::Delegated { device_name: Some(_), .. }));
    assert_eq!(subagents[3].state, wavex_client::SubagentState::Done);

    let child = client.open_session("chat-release-audit").unwrap();
    wait_for("the child's ask", Duration::from_secs(10), || child.composer().open_input.is_some());
    let input = child.composer().open_input.clone().unwrap();
    assert!(wavex_proto::is_approval(&input.questions));
    child
        .respond_input(&input.request_id, vec![wavex_proto_answer(&input.questions[0].id, "Yes")])
        .unwrap();
    wait_for("answered", Duration::from_secs(10), || child.composer().open_input.is_none());
    let child = client.open_session("chat-release-branch").unwrap();
    wait_for("the question", Duration::from_secs(10), || child.composer().open_input.is_some());
    let input = child.composer().open_input.clone().unwrap();
    assert!(!wavex_proto::is_approval(&input.questions));
    assert_eq!(input.questions[0].options, ["main", "release/0.3", "next"]);

    assert!(session.composer().live.can_interrupt);
}

const TEAM: &str = "org-harbor";
const TEAM_USABLE: &str = "team-marlow";
const TEAM_SEEN: &str = "team-pike";
const TEAM_CHAT: &str = "team-chat-notes";
const TEAM_STARTED_CHAT: &str = "team-chat-changes";
/// An agent whose machine never said it is there.
const TEAM_AWAY: &str = "team-sable";
/// An agent the person keeps, put away, with the chat it was left with.
const TEAM_SHELVED: &str = "team-finch";
const TEAM_SHELVED_CHAT: &str = "team-chat-handbook";

fn ask<T>(ask: impl std::future::Future<Output = T>) -> T {
    wavex_client::runtime::shared().block_on(ask)
}

#[test]
fn the_demo_has_a_team_beside_the_persons_own_account() {
    use wavex_client::{TeamAccess, TeamChatReadOnly, TeamReach, TeamRight};

    let (client, _dir) = demo(fast());
    let teams = client.teams();
    assert_eq!(teams.teams.len(), 1);
    let team = client.team(TEAM).expect("the demo's team");
    assert_eq!(team.name.as_deref(), Some("Harbor Studio"));
    assert_eq!(team.access, TeamAccess::Member);
    assert!(team.synced);
    let rights: Vec<(&str, TeamRight)> = team.agents.iter().map(|a| (a.id.as_str(), a.right)).collect();
    assert_eq!(
        rights,
        [
            (TEAM_USABLE, TeamRight::Use),
            (TEAM_SEEN, TeamRight::See),
            (TEAM_AWAY, TeamRight::Use),
            (TEAM_SHELVED, TeamRight::Manage)
        ]
    );

    // One to use, whose machine is there, with an app it was given since
    // the person said yes.
    let usable = team.agent(TEAM_USABLE).unwrap();
    assert!(usable.can_chat && usable.consented);
    assert!(!usable.can_call && !usable.archived && !usable.home_missing);
    assert_eq!(usable.reach, TeamReach::Reachable);
    assert!(usable.integrations_known);
    assert_eq!(usable.integrations, ["github", "linear", "notion"]);
    assert_eq!(usable.consented_apps, ["github", "linear"]);
    assert_eq!(usable.unconsented_apps, ["notion"]);
    let chats: Vec<(&str, Option<TeamChatReadOnly>)> =
        usable.chats.iter().map(|c| (c.id.as_str(), c.read_only_reason)).collect();
    assert_eq!(chats, [(TEAM_CHAT, None), (TEAM_STARTED_CHAT, Some(TeamChatReadOnly::StartedByAgent))]);
    assert!(!usable.chats[0].read_only && usable.chats[1].read_only);
    assert_eq!(usable.chats[1].thread_id, TEAM_CHAT);
    assert_eq!(usable.chats[0].member_name.as_deref(), Some("Robin Vale"));
    let seen = team.agent(TEAM_SEEN).unwrap();
    assert!(!seen.can_chat && !seen.consented && seen.chats.is_empty());
    assert!(seen.consented_apps.is_empty() && seen.unconsented_apps.is_empty());

    // One whose machine was not heard: said so, and still theirs to write to.
    let away = team.agent(TEAM_AWAY).unwrap();
    assert_eq!(away.reach, TeamReach::Unreachable);
    assert_eq!(away.status, wavex_client::workspace::AgentStatus::Offline);
    assert!(away.can_chat && !away.archived);

    // One that was put away, kept by the person: there to read, not to use.
    let shelved = team.agent(TEAM_SHELVED).unwrap();
    assert!(shelved.archived && !shelved.can_chat && !shelved.consented);
    let kept: Vec<(&str, Option<TeamChatReadOnly>)> =
        shelved.chats.iter().map(|c| (c.id.as_str(), c.read_only_reason)).collect();
    assert_eq!(kept, [(TEAM_SHELVED_CHAT, Some(TeamChatReadOnly::AgentArchived))]);

    // Beside the account, never in it.
    let ws = client.workspace();
    assert!(ws.session(TEAM_CHAT).is_none() && ws.session(TEAM_STARTED_CHAT).is_none());
    assert!(ws.agents.agent(TEAM_USABLE).is_none() && ws.agents.agent(TEAM_SEEN).is_none());
    assert!(ws.device("tdev-harbor-1").is_none());
    assert!(client.search("Release notes for 3.0", 20).iter().all(|hit| hit.session.id != TEAM_CHAT));

    // The smaller fixtures have no team.
    let (bare, _dir) = demo(DemoOptions {
        fixture: DemoFixture::NoProjects,
        ..fast()
    });
    assert!(bare.teams().teams.is_empty());
}

#[test]
fn a_demo_team_chat_takes_a_message_and_the_one_the_agent_started_does_not() {
    let (client, _dir) = demo(fast());
    let session = client.open_session(TEAM_CHAT).unwrap();
    session.set_view_attached(true);
    assert!(!session.snapshot().transcript().is_empty(), "the chat opens with what was said in it");
    let SendOutcome::Started { message_id } = session.send(SendRequest::text("Shorter, please.")).unwrap() else {
        panic!("an idle chat starts a turn");
    };
    wait_for("the agent's reply", Duration::from_secs(15), || {
        let snap = session.snapshot();
        let composer = session.composer();
        !snap.working
            && !snap.streaming
            && !composer.live.turn_running
            && snap.entry(&message_id).is_some_and(|e| e.echo.is_none())
            && snap.transcript().last().unwrap().message.status == Some(MessageStatus::Complete)
            && snap.transcript().last().unwrap().message.role == MessageRole::Assistant
    });
    wait_for("the team's row idle", Duration::from_secs(5), || {
        client.team(TEAM).unwrap().chat(TEAM_CHAT).is_some_and(|c| c.indicator == ChatIndicator::Idle)
    });
    // What its host said of the chat went to the team, not to the account.
    assert!(client.workspace().session(TEAM_CHAT).is_none());

    let started = client.open_session(TEAM_STARTED_CHAT).unwrap();
    assert!(!started.snapshot().transcript().is_empty());
    assert!(matches!(
        started.send(SendRequest::text("And me?")),
        Err(wavex_client::ClientError::ReadOnly { why: wavex_client::TeamChatReadOnly::StartedByAgent, .. })
    ));
    // Nothing else is written into it either.
    for refused in [started.interrupt(), started.respond_input("request-1", Vec::new())] {
        assert!(matches!(&refused, Err(wavex_client::ClientError::ReadOnly { .. })), "{refused:?}");
    }

    // The chat of an agent that was put away opens to be read, and no more.
    let shelved = client.open_session(TEAM_SHELVED_CHAT).unwrap();
    assert!(!shelved.snapshot().transcript().is_empty());
    assert!(matches!(
        shelved.send(SendRequest::text("Still there?")),
        Err(wavex_client::ClientError::ReadOnly { why: wavex_client::TeamChatReadOnly::AgentArchived, .. })
    ));
}

#[test]
fn a_demo_member_starts_names_and_consents_as_the_team_allows() {
    use wavex_client::{TeamError, TeamRefusal};

    let (client, _dir) = demo(fast());
    let chat_id = ask(client.start_team_chat(TEAM, TEAM_USABLE, Some("Changelog wording"))).unwrap();
    let shown = client.team(TEAM).unwrap().chat(&chat_id).cloned().expect("the new chat");
    assert_eq!(shown.title, "Changelog wording");
    assert!(!shown.read_only);
    assert_eq!(shown.member_name.as_deref(), Some("Robin Vale"));
    assert!(client.workspace().session(&chat_id).is_none());

    ask(client.rename_team_chat(TEAM, &chat_id, "Changelog, final")).unwrap();
    ask(client.archive_team_chat(TEAM, &chat_id, true)).unwrap();
    let shown = client.team(TEAM).unwrap().chat(&chat_id).cloned().unwrap();
    assert!(shown.archived && shown.title == "Changelog, final");
    client.mark_team_chat_seen(TEAM, TEAM_STARTED_CHAT).unwrap();

    // A yes for the one app that was shown adds to what was said before.
    ask(client.consent_to_team_apps(TEAM, TEAM_USABLE, &["notion".into()])).unwrap();
    let usable = client.team(TEAM).unwrap().agent(TEAM_USABLE).cloned().unwrap();
    assert_eq!(usable.consented_apps, ["github", "linear", "notion"]);
    assert!(usable.unconsented_apps.is_empty());
    ask(client.set_team_consent(TEAM, TEAM_USABLE, false)).unwrap();
    let usable = client.team(TEAM).unwrap().agent(TEAM_USABLE).cloned().unwrap();
    assert!(!usable.consented && usable.consented_apps.is_empty());
    assert_eq!(usable.unconsented_apps, ["github", "linear", "notion"]);
    ask(client.set_team_consent(TEAM, TEAM_USABLE, true)).unwrap();
    let usable = client.team(TEAM).unwrap().agent(TEAM_USABLE).cloned().unwrap();
    assert!(usable.consented && usable.unconsented_apps.is_empty());

    // Nothing is started with an agent that was put away, and no yes is
    // given for it.
    let refused = ask(client.start_team_chat(TEAM, TEAM_SHELVED, None));
    assert!(matches!(&refused, Err(TeamError::Refused { what: TeamRefusal::AgentArchived, .. })), "{refused:?}");
    let refused = ask(client.set_team_consent(TEAM, TEAM_SHELVED, true));
    assert!(matches!(&refused, Err(TeamError::Rejected { .. })), "{refused:?}");

    let refused = ask(client.start_team_chat(TEAM, TEAM_SEEN, None));
    assert!(matches!(&refused, Err(TeamError::Refused { what: TeamRefusal::NotGranted, .. })), "{refused:?}");
    let refused = ask(client.rename_team_chat(TEAM, TEAM_STARTED_CHAT, "Mine"));
    assert!(matches!(&refused, Err(TeamError::Refused { what: TeamRefusal::StartedChat, .. })), "{refused:?}");
    let refused = ask(client.set_team_consent(TEAM, TEAM_SEEN, true));
    assert!(
        matches!(&refused, Err(TeamError::Rejected { what: Some(TeamRefusal::NotGranted), .. })),
        "{refused:?}"
    );
    assert!(client.team(TEAM).unwrap().agent(TEAM_SEEN).unwrap().chats.is_empty());
}

#[test]
fn the_demo_archives_an_agents_main_chat_and_continues_in_a_new_one() {
    use wavex_client::{AgentDraft, AgentPlace, AgentsError};
    let (client, _dir) = demo(fast());
    let run = |id: &str| wavex_client::runtime::shared().block_on(client.archive_and_continue_main_chat(id));
    let draft = AgentDraft {
        name: "Ledger".into(),
        home_device_id: Some("dev-mac".into()),
        place: AgentPlace::Host,
        ..AgentDraft::default()
    };
    let id = client.save_agent(None, &draft).unwrap();
    let old = client.workspace().agents.agent(&id).and_then(|agent| agent.main_chat_id.clone()).unwrap();

    let done = run(&id).unwrap();
    assert_eq!((done.agent_id.as_str(), done.previous_chat_id.as_str()), (id.as_str(), old.as_str()));
    assert_ne!(done.main_chat_id, old);
    let ws = client.workspace();
    assert_eq!(ws.agents.agent(&id).and_then(|agent| agent.main_chat_id.clone()), Some(done.main_chat_id.clone()));
    assert!(ws.session(&old).is_some_and(|row| row.archived), "the old one is archived and still there");
    assert!(ws.session(&done.main_chat_id).is_some_and(|row| !row.archived && row.title == "Ledger"));
    assert!(client.open_session(&done.main_chat_id).is_ok(), "the app opens it next");

    // An agent put away carries on in nothing new, in its home's words.
    client.set_agent_archived(&id, true).unwrap();
    assert_eq!(
        run(&id),
        Err(AgentsError::Refused {
            reason: "Ledger is archived: bring it back before it carries on in a new main chat".into()
        })
    );
    assert_eq!(run("nobody"), Err(AgentsError::NotFound("nobody".into())));
}

#[test]
fn the_demo_takes_every_change_to_agents_and_machines() {
    use wavex_client::{
        AgentDraft, AgentGroupDraft, AgentPlace, AgentsError, IntegrationState, NeedsYouKind, RequestStatus,
        SandboxAction, SandboxRunState, TaskLane,
    };
    fn run<T>(future: impl std::future::Future<Output = T>) -> T {
        wavex_client::runtime::shared().block_on(future)
    }
    let (client, _dir) = demo(fast());

    // Agents, groups and tasks, where the demo's computers run them.
    let homes = client.agent_homes();
    let mac = homes.iter().find(|home| home.device_id == "dev-mac").unwrap();
    assert!(mac.runs_agents && mac.runs_sandboxes && mac.online);
    let studio = homes.iter().find(|home| home.device_id == "dev-studio").unwrap();
    assert!(!studio.runs_agents && !studio.online);
    let draft = AgentDraft {
        name: "Ledger".into(),
        home_device_id: Some("dev-mac".into()),
        place: AgentPlace::Host,
        ..AgentDraft::default()
    };
    let id = client.save_agent(None, &draft).unwrap();
    let agent = client.workspace().agents.agent(&id).cloned().unwrap();
    assert!(agent.main_chat_id.is_some());
    let in_sandbox = AgentDraft { name: "Boxed".into(), place: AgentPlace::Sandbox, ..draft.clone() };
    let boxed = client.save_agent(None, &in_sandbox).unwrap();
    let boxed = client.workspace().agents.agent(&boxed).cloned().unwrap();
    assert_eq!(boxed.sandbox.as_ref().map(|s| s.keeper_device_id.as_str()), Some("dev-mac"));
    assert!(boxed.main_chat_id.is_none(), "its machine makes it");
    let away = AgentDraft { home_device_id: Some("dev-studio".into()), ..draft.clone() };
    assert!(matches!(client.save_agent(None, &away), Err(AgentsError::Unsupported { .. })));
    let quill = client.workspace().agents.agent("quill").cloned().unwrap();
    assert_eq!(quill.sandbox.as_ref().and_then(|s| s.device_id.as_deref()), Some("sbx-quill"));
    let group = client.save_agent_group(None, &AgentGroupDraft { name: "Books".into(), ..Default::default() }).unwrap();
    client.save_agent(Some(&id), &AgentDraft { group_id: Some(group.clone()), ..draft }).unwrap();
    let task = client.create_agent_task(&id, Some("Close March")).unwrap();
    client.set_task_lane(&task, Some(TaskLane::Doing), None).unwrap();
    client.set_agent_archived(&id, true).unwrap();
    client.set_agent_archived(&id, false).unwrap();
    client.delete_agent_group(&group).unwrap();
    client.delete_agent(&id).unwrap();

    // Integrations: a sign-in started is done by the time it is asked after.
    let view = run(client.refresh_integrations()).unwrap();
    let outlook = view.apps.iter().find(|app| app.id == "outlook").unwrap();
    assert_eq!(outlook.state, IntegrationState::Connected);
    let url = run(client.connect_integration("sharepoint")).unwrap();
    assert!(url.starts_with("https://"));
    wait_for("the sign-in", Duration::from_secs(5), || {
        let view = client.integrations();
        view.connecting.is_none()
            && view.apps.iter().any(|app| app.id == "sharepoint" && app.state == IntegrationState::Connected)
    });
    run(client.disconnect_integration("ca_outlook")).unwrap();
    assert!(client.integrations().apps.iter().any(|app| app.id == "outlook" && app.state == IntegrationState::NotConnected));

    // Sandboxes and servers.
    let kept = run(client.list_sandboxes("dev-mac")).unwrap();
    assert_eq!(kept.sandboxes[0].device_id, "sbx-quill");
    let stopped = run(client.sandbox_action("dev-mac", "sbx-quill", SandboxAction::Stop)).unwrap();
    assert_eq!(stopped.state, SandboxRunState::Stopped);
    assert!(matches!(run(client.list_sandboxes("dev-vps")), Err(AgentsError::Unsupported { .. })));
    assert!(matches!(run(client.list_sandboxes("dev-studio")), Err(AgentsError::Unsupported { .. })));
    let servers = run(client.list_servers()).unwrap();
    let build_box = servers.iter().find(|server| server.device_id == "srv-4f7k2m").unwrap();
    assert!(build_box.online && build_box.agent_ids.contains(&"otto".to_owned()));
    let added = run(client.add_server(Some("lab"))).unwrap();
    assert!(!added.server.enrolled && added.code.len() == 9);
    run(client.remove_server(&added.server.device_id)).unwrap();
    assert_eq!(run(client.list_servers()).unwrap().len(), servers.len());

    // What Scout asked of the MacBook's MCP servers, answered there.
    let asked = client.workspace().needs_you.items.iter().find(|item| item.kind == NeedsYouKind::McpRequest).cloned();
    let asked = asked.expect("the demo's MCP request");
    assert_eq!(asked.agent_id.as_deref(), Some("scout"));
    let outcome = run(client.answer_mcp_request("dev-mac", "req-sentry", true)).unwrap();
    assert_eq!(outcome.status, RequestStatus::Approved);
    assert!(!client.workspace().needs_you.items.iter().any(|item| item.kind == NeedsYouKind::McpRequest));
    let mcp = run(client.list_mcp_servers("dev-mac")).unwrap();
    assert!(mcp.iter().any(|server| server.id == "sentry"));
}
