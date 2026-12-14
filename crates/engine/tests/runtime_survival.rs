use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;

use wavex_doc::{MessageStatus, SessionCommandPayload, SessionCommandStatus};
use wavex_engine::{EngineCore, HarnessRegistry};
use wavex_harness::{Harness, HarnessError, RunControls, TurnControl};
use wavex_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel,
    SessionStatus, SteeringMode,
};

const CHAT: &str = "chat-runtime-survival";

#[derive(Default)]
struct Ledger {
    spawns: AtomicUsize,
    kills: AtomicUsize,
    prompts: Mutex<Vec<(String, usize)>>,
    turn: Mutex<Option<TurnControl>>,
    reconfigured: Mutex<Vec<Option<String>>>,
    spawned_models: Mutex<Vec<Option<String>>>,
    release: tokio::sync::Notify,
}

struct ProcessHarness {
    ledger: Arc<Ledger>,
    adopts_config: bool,
    turn_boundary: bool,
}

fn done(status: DoneStatus) -> AgentEvent {
    AgentEvent::Done {
        status,
        result: None,
        error: None,
        session_id: Some("provider-session".into()),
    }
}

#[async_trait]
impl Harness for ProcessHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Process"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        if self.turn_boundary {
            SteeringMode::TurnBoundary
        } else {
            SteeringMode::StepBoundary
        }
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[ReasoningLevel::Medium, ReasoningLevel::High]
    }
    fn deterministic_turn_end(&self) -> bool {
        true
    }
    fn stops_turn_in_place(&self) -> bool {
        true
    }
    fn reconfigures_in_place(&self, live: &RunRequest, next: &RunRequest) -> bool {
        self.adopts_config && live.cwd == next.cwd
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        request: RunRequest,
        mut controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let ledger = self.ledger.clone();
        ledger.spawns.fetch_add(1, Ordering::SeqCst);
        ledger
            .spawned_models
            .lock()
            .unwrap()
            .push(request.model.clone());
        *ledger.turn.lock().unwrap() = Some(controls.turn.clone());
        let (tx, rx) = mpsc::channel::<Result<AgentEvent, HarnessError>>(64);
        tokio::spawn(async move {
            let turn = controls.turn.clone();
            let send = |event: AgentEvent| {
                let tx = tx.clone();
                async move { tx.send(Ok(event)).await.is_ok() }
            };
            let prompt = |text: &str, images: usize| {
                ledger
                    .prompts
                    .lock()
                    .unwrap()
                    .push((text.to_owned(), images));
                text.contains("hold")
            };
            let _ = send(AgentEvent::SessionStarted {
                harness: HarnessId::Mock,
                model: "process".into(),
                tools: vec![],
                cwd: request.cwd.clone(),
                session_id: "provider-session".into(),
                assistant_message_id: "a0".into(),
            })
            .await;
            let holding = prompt(&request.prompt, request.attachments.len());
            let _ = send(AgentEvent::TextDelta {
                text: format!("on it: {}", request.prompt),
            })
            .await;
            let mailbox_held = request.prompt.starts_with("hold mailbox:");
            let mut waiting = request.prompt.contains("wait");
            if !holding && !waiting && !send(done(DoneStatus::Completed)).await {
                return;
            }
            loop {
                tokio::select! {
                    biased;
                    _ = ledger.release.notified(), if waiting => {
                        waiting = false;
                        if !send(done(DoneStatus::Completed)).await {
                            return;
                        }
                    }
                    _ = controls.interrupt.cancelled() => {
                        ledger.kills.fetch_add(1, Ordering::SeqCst);
                        let _ = send(done(DoneStatus::Interrupted)).await;
                        return;
                    }
                    _ = turn.stop_requested() => {
                        if !send(done(DoneStatus::Interrupted)).await {
                            return;
                        }
                    }
                    steer = controls.steering.recv(), if !mailbox_held => {
                        let Some(steer) = steer else { return };
                        if steer.prompt.contains("vanish") {
                            return;
                        }
                        if let Some(config) = &steer.config {
                            ledger.reconfigured.lock().unwrap().push(config.model.clone());
                        }
                        let holding = prompt(&steer.prompt, steer.attachments.len());
                        let boundary = AgentEvent::Steered {
                            assistant_message_id: None,
                            next_assistant_message_id: None,
                        };
                        if !send(boundary).await
                            || !send(AgentEvent::TextDelta { text: format!("on it: {}", steer.prompt) }).await
                        {
                            return;
                        }
                        waiting = steer.prompt.contains("wait");
                        if !holding && !waiting && !send(done(DoneStatus::Completed)).await {
                            return;
                        }
                    }
                }
            }
        });
        Ok(
            futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|e| (e, rx)) })
                .boxed(),
        )
    }
}

struct Rig {
    core: EngineCore,
    ledger: Arc<Ledger>,
    _dir: tempfile::TempDir,
}

fn rig() -> Rig {
    rig_with(false)
}

fn rig_with(adopts_config: bool) -> Rig {
    rig_full(adopts_config, false)
}

fn rig_full(adopts_config: bool, turn_boundary: bool) -> Rig {
    rig_at(tempfile::tempdir().unwrap(), adopts_config, turn_boundary)
}

fn rig_at(dir: tempfile::TempDir, adopts_config: bool, turn_boundary: bool) -> Rig {
    let ledger = Arc::new(Ledger::default());
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(ProcessHarness {
        ledger: ledger.clone(),
        adopts_config,
        turn_boundary,
    }));
    let core = EngineCore::assemble(dir.path(), Arc::new(registry), HarnessId::Mock, None)
        .expect("engine core assembles");
    Rig {
        core,
        ledger,
        _dir: dir,
    }
}

fn request(prompt: &str) -> RunRequest {
    RunRequest {
        mcp: None,
        env: Default::default(),
        prompt: prompt.into(),
        harness: Some(HarnessId::Mock),
        model: Some("process-1".into()),
        reasoning: Some(ReasoningLevel::High),
        model_options: serde_json::Map::from_iter([("fastMode".into(), serde_json::json!(true))]),
        cwd: "/tmp".into(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: false,
        access: Default::default(),
        plan: false,
        code_mode: false,
        wavex_mcp_only: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
        extra_mcp: Vec::new(),
        system_instructions: None,
        disable_native_subagents: false,
    }
}

fn status(core: &EngineCore) -> Option<SessionStatus> {
    core.sessions.session_status(CHAT).map(|s| s.status)
}

async fn wait_for(mut predicate: impl FnMut() -> bool, what: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn settle(rig: &Rig, prompts: usize) {
    wait_for(
        || {
            status(&rig.core) == Some(SessionStatus::Idle)
                && rig.ledger.prompts.lock().unwrap().len() >= prompts
        },
        "the turn to park",
    )
    .await;
}

#[tokio::test]
async fn sends_with_images_or_respelled_options_join_the_live_runtime() {
    let rig = rig();
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, request("launch the scouts"), None)
        .await
        .unwrap();
    settle(&rig, 1).await;

    let mut follow_up = request("what is in this screenshot?");
    follow_up.model_options =
        serde_json::Map::from_iter([("fastMode".into(), serde_json::json!("true"))]);
    follow_up.sandbox = SandboxLevel::WorkspaceWrite;
    follow_up.attachments = vec!["/tmp/shot.png".into()];
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, follow_up, None)
        .await
        .unwrap();
    settle(&rig, 2).await;

    rig.core
        .doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Run {
                request: request("and one more"),
                message_id: "m-3".into(),
            },
        )
        .unwrap();
    settle(&rig, 3).await;

    assert_eq!(rig.ledger.spawns.load(Ordering::SeqCst), 1, "one process");
    assert_eq!(rig.ledger.kills.load(Ordering::SeqCst), 0);
    assert_eq!(
        rig.ledger.prompts.lock().unwrap()[1],
        ("what is in this screenshot?".to_string(), 1),
        "the image rode the mailbox"
    );

    let mut other_model = request("switch models");
    other_model.model = Some("process-2".into());
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, other_model, None)
        .await
        .unwrap();
    settle(&rig, 4).await;
    assert_eq!(rig.ledger.spawns.load(Ordering::SeqCst), 2);
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn a_model_switch_is_adopted_by_the_live_runtime() {
    let rig = rig_with(true);
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, request("launch the scouts"), None)
        .await
        .unwrap();
    settle(&rig, 1).await;

    let mut other_model = request("switch models");
    other_model.model = Some("process-2".into());
    other_model.reasoning = Some(ReasoningLevel::Medium);
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, other_model, None)
        .await
        .unwrap();
    settle(&rig, 2).await;

    let mut again = request("still on the new model");
    again.model = Some("process-2".into());
    again.reasoning = Some(ReasoningLevel::Medium);
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, again, None)
        .await
        .unwrap();
    settle(&rig, 3).await;

    assert_eq!(rig.ledger.spawns.load(Ordering::SeqCst), 1, "one process");
    assert_eq!(rig.ledger.kills.load(Ordering::SeqCst), 0);
    assert_eq!(
        *rig.ledger.reconfigured.lock().unwrap(),
        vec![Some("process-2".to_string())]
    );

    let mut elsewhere = request("over there");
    elsewhere.cwd = "/var".into();
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, elsewhere, None)
        .await
        .unwrap();
    settle(&rig, 4).await;
    assert_eq!(rig.ledger.spawns.load(Ordering::SeqCst), 2);
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn a_message_orphaned_by_a_dying_runtime_replays_as_sent() {
    let rig = rig_with(true);
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, request("hold: working"), None)
        .await
        .unwrap();
    wait_for(
        || rig.ledger.prompts.lock().unwrap().len() == 1,
        "the agent to be running the turn",
    )
    .await;

    let mut sent = request("vanish: what is in this screenshot?");
    sent.model = Some("process-2".into());
    sent.attachments = vec!["/tmp/shot.png".into()];
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, sent, Some("m-orphan".into()))
        .await
        .unwrap();
    settle(&rig, 2).await;

    assert_eq!(
        rig.ledger.spawns.load(Ordering::SeqCst),
        2,
        "a fresh runtime"
    );
    assert_eq!(
        rig.ledger.prompts.lock().unwrap()[1],
        ("vanish: what is in this screenshot?".to_string(), 1),
        "the image survived the replay"
    );
    assert_eq!(
        rig.ledger.spawned_models.lock().unwrap()[1].as_deref(),
        Some("process-2"),
        "the configuration it was sent with"
    );
    let entries = rig
        .core
        .doc_host
        .open(CHAT)
        .unwrap()
        .doc()
        .read_entries()
        .unwrap();
    let orphan: Vec<_> = entries
        .iter()
        .filter(|e| e.role == wavex_doc::MessageRole::User && e.id != entries[0].id)
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(orphan, ["m-orphan"], "one entry, under its own id");
    rig.core.sessions.shutdown().await;
}

fn record_pings(rig: &Rig) -> (Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let pings = Arc::new(Mutex::new(Vec::<String>::new()));
    let sessions = rig.core.sessions.clone();
    let seen = pings.clone();
    let task = tokio::spawn(async move {
        loop {
            if let Some(ping) = sessions
                .session_status(CHAT)
                .and_then(|s| s.last_completed_turn)
            {
                let mut seen = seen.lock().unwrap();
                if seen.last() != Some(&ping) {
                    seen.push(ping);
                }
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    });
    (pings, task)
}

fn queued(rig: &Rig) -> Vec<String> {
    rig.core
        .doc_host
        .open(CHAT)
        .unwrap()
        .watch_queue()
        .borrow()
        .iter()
        .map(|row| row.text.clone())
        .collect()
}

#[tokio::test]
async fn a_send_held_for_the_turn_end_runs_as_sent_without_a_ping() {
    let rig = rig_full(true, true);
    let (pings, recorder) = record_pings(&rig);
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, request("wait: first"), None)
        .await
        .unwrap();
    wait_for(
        || rig.ledger.prompts.lock().unwrap().len() == 1,
        "the first turn to run",
    )
    .await;
    let mut sent = request("second");
    sent.model = Some("process-2".into());
    sent.attachments = vec!["/tmp/shot.png".into()];
    rig.core
        .doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Run {
                request: sent,
                message_id: "m-held".into(),
            },
        )
        .unwrap();
    wait_for(|| queued(&rig) == ["second"], "the send to be held").await;

    rig.ledger.release.notify_one();
    settle(&rig, 2).await;
    wait_for(
        || {
            rig.core
                .sessions
                .session_status(CHAT)
                .and_then(|s| s.last_completed_turn)
                .is_some()
        },
        "the held send's reply to complete",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    recorder.abort();
    assert_eq!(
        rig.ledger.prompts.lock().unwrap()[1],
        ("second".to_string(), 1),
        "the held send kept its image"
    );
    assert_eq!(
        *rig.ledger.reconfigured.lock().unwrap(),
        vec![Some("process-2".to_string())],
        "the held send ran on the model it was sent with"
    );
    assert_eq!(rig.ledger.spawns.load(Ordering::SeqCst), 1);
    let last_reply = rig
        .core
        .doc_host
        .open(CHAT)
        .unwrap()
        .doc()
        .read_entries()
        .unwrap()
        .last()
        .map(|e| e.id.clone())
        .unwrap();
    assert_eq!(
        *pings.lock().unwrap(),
        vec![last_reply],
        "only the held send's reply pings: the handover to it is not a completion"
    );
    rig.core.sessions.shutdown().await;
}

async fn start_held_turn(rig: &Rig, prompt: &str) {
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, request(prompt), None)
        .await
        .unwrap();
    wait_for_first_turn(rig).await;
}

async fn wait_for_first_turn(rig: &Rig) {
    let handle = rig.core.doc_host.open(CHAT).unwrap();
    wait_for(
        || {
            rig.ledger.prompts.lock().unwrap().len() == 1
                && handle.doc().read_entries().unwrap().last()
                    .is_some_and(|e| e.status == Some(MessageStatus::Streaming))
        },
        "the first turn to stream",
    )
    .await;
}

async fn stop_running_turn(rig: &Rig) {
    let handle = rig.core.doc_host.open(CHAT).unwrap();
    let target = handle.doc().read_entries().unwrap().last().unwrap().id.clone();
    let id = rig
        .core
        .doc_host
        .queue_command(CHAT, SessionCommandPayload::Interrupt {})
        .unwrap();
    let stop = || {
        handle
            .doc()
            .read_commands()
            .unwrap()
            .into_iter()
            .find(|c| c.id == id)
            .unwrap()
    };
    wait_for(
        || stop().status != SessionCommandStatus::Pending,
        "the Stop command to resolve",
    )
    .await;
    let stop = stop();
    assert_eq!(stop.based_on.unwrap().turn_id, Some(target));
    assert_eq!(stop.status, SessionCommandStatus::Applied);
    assert!(stop.resolution.is_none());
    assert_eq!(rig.ledger.kills.load(Ordering::SeqCst), 1);
    assert!(!rig.core.sessions.has_run(CHAT));
    let session = rig.core.sessions.session_status(CHAT).unwrap();
    assert_eq!(session.status, SessionStatus::Idle);
    assert_eq!(
        session.last_turn_outcome.map(|o| o.status),
        Some(DoneStatus::Interrupted)
    );
}

#[tokio::test]
async fn stop_cancels_sends_held_for_the_stopped_turn() {
    let rig = rig_full(false, true);
    start_held_turn(&rig, "wait: first").await;
    rig.core
        .doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Run {
                request: request("held before the stop"),
                message_id: "m-held".into(),
            },
        )
        .unwrap();
    wait_for(
        || queued(&rig) == ["held before the stop"],
        "the send to be held",
    )
    .await;
    let handle = rig.core.doc_host.open(CHAT).unwrap();
    let held = handle.doc().read_queue().unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].id, "m-held");
    stop_running_turn(&rig).await;

    // The paused message stays visible under its original ID, outside the transcript.
    rig.core.doc_host.drain_queue(&handle).await;
    assert_eq!(queued(&rig), ["held before the stop"]);
    assert_eq!(rig.ledger.prompts.lock().unwrap().len(), 1);
    assert!(!handle.doc().read_entries().unwrap().iter().any(|e| e.id == "m-held"));
    assert_eq!(handle.doc().read_queue().unwrap(), held);
    assert_eq!(*handle.watch_queue().borrow(), held);

    rig.core
        .doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Run {
                request: request("after the stop"),
                message_id: "m-after".into(),
            },
        )
        .unwrap();
    wait_for(
        || {
            rig.ledger
                .prompts
                .lock()
                .unwrap()
                .iter()
                .any(|(p, _)| p == "after the stop")
        },
        "the next message to run",
    )
    .await;
    settle(&rig, 2).await;
    rig.core.doc_host.drain_queue(&handle).await;

    assert_eq!(handle.doc().read_queue().unwrap(), held);
    assert_eq!(*handle.watch_queue().borrow(), held);
    assert!(!handle.doc().read_entries().unwrap().iter().any(|e| e.id == "m-held"));
    assert_eq!(rig.ledger.spawns.load(Ordering::SeqCst), 2);
    assert_eq!(
        *rig.ledger.prompts.lock().unwrap(),
        vec![("wait: first".into(), 0), ("after the stop".into(), 0)]
    );
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn only_messages_queued_after_stop_run_automatically() {
    use wavex_engine::doc_host::{
        BeginQueueEditOutcome, FinishQueueEditAction, FinishQueueEditOutcome,
    };

    let rig = rig_full(false, true);
    let host = &rig.core.doc_host;
    let handle = host.open(CHAT).unwrap();
    start_held_turn(&rig, "wait: first").await;
    let first = host.queue_message(CHAT, "first draft", vec![]).unwrap();
    let second = host.queue_message(CHAT, "second draft", vec![]).unwrap();
    stop_running_turn(&rig).await;

    let BeginQueueEditOutcome::Acquired { lease_id, base_text_hash, .. } = host
        .begin_queued_message_edit(CHAT, &first, "phone", "editor")
        .await
        .unwrap()
    else {
        panic!("expected an edit lease");
    };
    let fresh = host.queue_message(CHAT, "new message", vec![]).unwrap();
    host.drain_queue(&handle).await;
    assert_eq!(queued(&rig), ["first draft", "second draft", "new message"]);
    assert!(host.send_queued_now(CHAT, &first).await.is_err());
    let edited = host
        .finish_queued_message_edit(
            CHAT,
            &first,
            &lease_id,
            FinishQueueEditAction::Commit,
            Some("edited draft"),
            Some(&base_text_hash),
        )
        .await
        .unwrap();
    assert!(matches!(edited, FinishQueueEditOutcome::Committed));
    host.drain_queue(&handle).await;
    assert_eq!(queued(&rig), ["edited draft", "second draft"]);
    settle(&rig, 2).await;
    assert_eq!(rig.ledger.prompts.lock().unwrap()[1].0, "new message");
    assert!(handle.doc().read_entries().unwrap().iter().any(|e| e.id == fresh));

    assert!(host.remove_queued_message(CHAT, &second).await.unwrap());
    assert_eq!(queued(&rig), ["edited draft"]);
    assert!(host.send_queued_now(CHAT, &first).await.unwrap());
    settle(&rig, 3).await;
    host.drain_queue(&handle).await;
    assert_eq!(rig.ledger.prompts.lock().unwrap()[2].0, "edited draft");
    assert!(handle.doc().read_entries().unwrap().iter().any(|e| e.id == first));
    assert!(queued(&rig).is_empty());
    assert_eq!(rig.ledger.prompts.lock().unwrap().len(), 3);
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn a_personal_stop_survives_restart_and_a_new_run_until_an_explicit_queue_send() {
    let before = rig_full(false, true);
    start_held_turn(&before, "wait: first").await;
    let host = &before.core.doc_host;
    let discard = host.queue_message(CHAT, "discard", vec![]).unwrap();
    let selected = host.queue_message(CHAT, "send now", vec![]).unwrap();
    let last = host.queue_message(CHAT, "last", vec![]).unwrap();
    stop_running_turn(&before).await;
    // Keep other handles live until the host evicts this one from its cache.
    let old = Arc::downgrade(&host.open(CHAT).unwrap());
    wait_for(|| old.strong_count() == 1, "the host to release the stopped turn").await;
    let others: Vec<_> = (0..13)
        .map(|i| host.open(&format!("other-{i}")).unwrap())
        .collect();
    assert!(old.upgrade().is_none());
    drop(others);
    assert_eq!(queued(&before), ["discard", "send now", "last"]);
    before.core.shutdown().await;
    drop(before.core);

    let after = rig_at(before._dir, false, true);
    let host = &after.core.doc_host;
    let handle = host.open(CHAT).unwrap();
    assert_eq!(queued(&after), ["discard", "send now", "last"]);
    assert!(host.remove_queued_message(CHAT, &discard).await.unwrap());
    host.queue_command(
        CHAT,
        SessionCommandPayload::Run {
            request: request("fresh run"),
            message_id: "m-fresh".into(),
        },
    )
    .unwrap();
    settle(&after, 1).await;
    host.drain_queue(&handle).await;
    assert_eq!(queued(&after), ["send now", "last"]);
    assert_eq!(*after.ledger.prompts.lock().unwrap(), vec![("fresh run".into(), 0)]);

    assert!(host.send_queued_now(CHAT, &selected).await.unwrap());
    settle(&after, 3).await;
    assert!(queued(&after).is_empty());
    assert_eq!(
        *after.ledger.prompts.lock().unwrap(),
        vec![("fresh run".into(), 0), ("send now".into(), 0), ("last".into(), 0)]
    );
    let entries = handle.doc().read_entries().unwrap();
    assert!(!entries.iter().any(|e| e.id == discard));
    assert!(entries.iter().any(|e| e.id == selected));
    assert!(entries.iter().any(|e| e.id == last));
    let records = after._dir.path().join("orgs/dev-org/dev-user/stopped-queues");
    assert!(std::fs::read_dir(records).unwrap().next().is_none());
    after.core.shutdown().await;
}

#[tokio::test]
async fn an_unreadable_stop_record_keeps_the_recovered_queue_held() {
    let before = rig_full(false, true);
    start_held_turn(&before, "wait: first").await;
    let id = before.core.doc_host.queue_message(CHAT, "draft", vec![]).unwrap();
    stop_running_turn(&before).await;
    before.core.shutdown().await;
    drop(before.core);
    let records = before._dir.path().join("orgs/dev-org/dev-user/stopped-queues");
    let file = std::fs::read_dir(records).unwrap().next().unwrap().unwrap().path();
    std::fs::write(&file, b"[").unwrap();

    let after = rig_at(before._dir, false, true);
    let host = &after.core.doc_host;
    let handle = host.open(CHAT).unwrap();
    host.queue_command(
        CHAT,
        SessionCommandPayload::Run {
            request: request("fresh run"),
            message_id: "m-fresh".into(),
        },
    )
    .unwrap();
    settle(&after, 1).await;
    host.drain_queue(&handle).await;
    assert_eq!(queued(&after), ["draft"]);
    assert!(host.remove_queued_message(CHAT, &id).await.unwrap());
    assert!(!file.exists());
    after.core.shutdown().await;
}

async fn stop_with_pending_attachment() -> (Rig, String) {
    let rig = rig_full(false, true);
    let host = &rig.core.doc_host;
    start_held_turn(&rig, "wait: first").await;
    let mut late = request("late draft");
    late.attachments.push("pending://late/notes.txt".into());
    let send = host
        .queue_command(
            CHAT,
            SessionCommandPayload::Run {
                request: late,
                message_id: "m-late".into(),
            },
        )
        .unwrap();
    stop_running_turn(&rig).await;
    assert!(queued(&rig).is_empty());
    (rig, send)
}

async fn land_stopped_attachment(rig: &Rig, send: &str) {
    let host = &rig.core.doc_host;
    let handle = host.open(CHAT).unwrap();
    assert!(handle.doc().read_commands().unwrap().iter().any(|c| {
        c.id == send && c.status == SessionCommandStatus::Pending
    }));
    rig.core.uploads.append("late", "YWJj", Some(0)).unwrap();
    rig.core.uploads.commit("late", "notes.txt").unwrap();
    host.drain_commands(&handle).await;
    let commands = handle.doc().read_commands().unwrap();
    let sent = commands.iter().find(|c| c.id == send).unwrap();
    assert_eq!(sent.status, SessionCommandStatus::Applied);
    assert!(!rig.core.sessions.has_run(CHAT), "unexpected run after upload: {sent:?}");
    assert_eq!(
        sent.resolution.as_deref(),
        Some("cancelled by the Stop sent after it")
    );
    assert_eq!(queued(rig), ["late draft"]);
    assert_eq!(handle.doc().read_queue().unwrap()[0].id, "m-late");
}

#[tokio::test]
async fn a_stop_survives_restart_before_attachment_bytes_arrive() {
    let (before, send) = stop_with_pending_attachment().await;
    before.core.shutdown().await;
    drop(before.core);
    let after = rig_at(before._dir, false, true);
    land_stopped_attachment(&after, &send).await;
    let host = &after.core.doc_host;
    let handle = host.open(CHAT).unwrap();
    host.drain_queue(&handle).await;
    assert!(!after.core.sessions.has_run(CHAT));
    assert_eq!(after.ledger.spawns.load(Ordering::SeqCst), 0);
    host.queue_command(
        CHAT,
        SessionCommandPayload::Run {
            request: request("fresh run"),
            message_id: "m-fresh".into(),
        },
    )
    .unwrap();
    settle(&after, 1).await;
    host.drain_queue(&handle).await;
    assert_eq!(queued(&after), ["late draft"]);
    assert_eq!(*after.ledger.prompts.lock().unwrap(), vec![("fresh run".into(), 0)]);
    after.core.shutdown().await;
}

#[tokio::test]
async fn a_late_attachment_stays_held_but_does_not_block_new_messages() {
    let (rig, send) = stop_with_pending_attachment().await;
    land_stopped_attachment(&rig, &send).await;
    let host = &rig.core.doc_host;
    let handle = host.open(CHAT).unwrap();
    host.queue_message(CHAT, "new message", vec![]).unwrap();
    host.drain_queue(&handle).await;
    assert_eq!(queued(&rig), ["late draft"]);
    settle(&rig, 2).await;
    host.drain_queue(&handle).await;
    assert_eq!(rig.ledger.prompts.lock().unwrap().len(), 2);
    assert_eq!(rig.ledger.prompts.lock().unwrap()[1].0, "new message");
    assert_eq!(queued(&rig), ["late draft"]);
    rig.core.shutdown().await;
}

#[tokio::test]
async fn a_late_attachment_can_be_sent_explicitly_to_a_fresh_runtime() {
    let (rig, send) = stop_with_pending_attachment().await;
    land_stopped_attachment(&rig, &send).await;
    let host = &rig.core.doc_host;
    assert!(host.send_queued_now(CHAT, "m-late").await.unwrap());
    assert!(rig.core.sessions.has_run(CHAT));
    settle(&rig, 2).await;
    let prompts = rig.ledger.prompts.lock().unwrap().clone();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].0.starts_with("late draft"));
    assert_eq!(prompts[1].1, 1);
    assert!(queued(&rig).is_empty());
    rig.core.shutdown().await;
}

#[tokio::test]
async fn a_message_the_stop_cancelled_never_reaches_a_fresh_runtime() {
    let rig = rig();
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, request("hold: working"), None)
        .await
        .unwrap();
    wait_for(
        || rig.ledger.prompts.lock().unwrap().len() == 1,
        "the agent to be running the turn",
    )
    .await;
    rig.core
        .sessions
        .cancel_sent_messages(CHAT, vec!["m-late".into()]);
    rig.core.sessions.interrupt(CHAT).await.unwrap();
    rig.core
        .sessions
        .dispatch(
            CHAT,
            HarnessId::Mock,
            request("hold: sent before the stop"),
            Some("m-late".into()),
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        rig.ledger.spawns.load(Ordering::SeqCst),
        1,
        "no fresh runtime"
    );
    assert_eq!(status(&rig.core), Some(SessionStatus::Idle));
    rig.core
        .sessions
        .dispatch(
            CHAT,
            HarnessId::Mock,
            request("after the stop"),
            Some("m-next".into()),
        )
        .await
        .unwrap();
    settle(&rig, 2).await;
    assert_eq!(rig.ledger.prompts.lock().unwrap()[1].0, "after the stop");
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn send_now_keeps_the_runtime_and_stop_tears_it_down() {
    let rig = rig();
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, request("hold: build it"), None)
        .await
        .unwrap();
    wait_for(
        || rig.ledger.turn.lock().unwrap().is_some(),
        "the runtime to start",
    )
    .await;
    let turn = rig.ledger.turn.lock().unwrap().clone().unwrap();
    turn.set_background(1);
    wait_for(
        || status(&rig.core) == Some(SessionStatus::Working),
        "the turn to run",
    )
    .await;

    assert!(rig.core.sessions.stop_turn(CHAT).await.unwrap());
    assert_eq!(status(&rig.core), Some(SessionStatus::Idle));
    let doc = rig.core.doc_host.open(CHAT).unwrap();
    assert!(
        doc.doc()
            .read_entries()
            .unwrap()
            .iter()
            .any(|entry| entry.status == Some(MessageStatus::Aborted)),
        "the replaced turn reads as stopped"
    );
    assert_eq!(rig.ledger.kills.load(Ordering::SeqCst), 0, "no teardown");
    assert!(
        !rig.core.sessions.stop_turn(CHAT).await.unwrap(),
        "a parked runtime has no turn to stop"
    );
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, request("hold: again"), None)
        .await
        .unwrap();
    wait_for(
        || {
            status(&rig.core) == Some(SessionStatus::Working)
                && rig.ledger.prompts.lock().unwrap().len() == 2
        },
        "the second turn to run",
    )
    .await;
    assert_eq!(rig.ledger.spawns.load(Ordering::SeqCst), 1, "one process");
    assert!(turn.background_live());

    rig.core
        .doc_host
        .queue_command(CHAT, SessionCommandPayload::Interrupt {})
        .unwrap();
    wait_for(
        || status(&rig.core) == Some(SessionStatus::Idle),
        "stop to settle",
    )
    .await;
    wait_for(
        || rig.ledger.kills.load(Ordering::SeqCst) == 1,
        "the runtime to be torn down",
    )
    .await;
    assert!(!rig.core.sessions.live_run_steerable(CHAT));

    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, request("status?"), None)
        .await
        .unwrap();
    settle(&rig, 3).await;
    assert_eq!(rig.ledger.spawns.load(Ordering::SeqCst), 2);
    rig.core.sessions.shutdown().await;
}

fn send_held_prompt(rig: &Rig) {
    rig.core
        .doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Run {
                request: request("hold: the essay"),
                message_id: "m-1".into(),
            },
        )
        .unwrap();
}

#[tokio::test]
async fn a_stop_right_after_send_stops_that_turn() {
    let rig = rig();
    // Keep the process from starting until the two commands have settled.
    let lease = rig.core.registry.update_lease(HarnessId::Mock).await;
    send_held_prompt(&rig);
    rig.core
        .doc_host
        .queue_command(CHAT, SessionCommandPayload::Interrupt {})
        .unwrap();
    let handle = rig.core.doc_host.open(CHAT).unwrap();
    wait_for(
        || {
            let commands = handle.doc().read_commands().unwrap();
            commands.len() == 2 && commands.iter().all(|c| c.status != SessionCommandStatus::Pending)
        },
        "both commands to resolve",
    )
    .await;
    for command in handle.doc().read_commands().unwrap() {
        assert_eq!(command.status, SessionCommandStatus::Applied);
        assert!(command.resolution.is_none());
    }
    assert!(!rig.core.sessions.has_run(CHAT));
    drop(lease);
    let session = rig.core.sessions.session_status(CHAT).unwrap();
    assert_eq!(session.status, SessionStatus::Idle);
    assert_eq!(
        session.last_turn_outcome.map(|o| o.status),
        Some(DoneStatus::Interrupted)
    );
    assert_eq!(rig.ledger.spawns.load(Ordering::SeqCst), 0);
    assert_eq!(rig.ledger.kills.load(Ordering::SeqCst), 0);
    assert!(rig.ledger.prompts.lock().unwrap().is_empty());
    assert!(queued(&rig).is_empty());
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn a_stop_after_the_first_prompt_tears_down_the_runtime() {
    let rig = rig();
    send_held_prompt(&rig);
    wait_for_first_turn(&rig).await;
    stop_running_turn(&rig).await;
    assert_eq!(rig.ledger.spawns.load(Ordering::SeqCst), 1);
    assert_eq!(rig.ledger.prompts.lock().unwrap().len(), 1);
    assert_eq!(rig.ledger.prompts.lock().unwrap()[0].0, "hold: the essay");
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn a_send_right_after_stop_runs_in_a_fresh_runtime() {
    let rig = rig();
    start_held_turn(&rig, "hold: working").await;
    let stop = rig
        .core
        .doc_host
        .queue_command(CHAT, SessionCommandPayload::Interrupt {})
        .unwrap();
    rig.core
        .doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Run {
                request: request("after the stop"),
                message_id: "m-2".into(),
            },
        )
        .unwrap();
    wait_for(
        || {
            rig.ledger
                .prompts
                .lock()
                .unwrap()
                .iter()
                .any(|(p, _)| p == "after the stop")
        },
        "the message sent after Stop to run",
    )
    .await;
    settle(&rig, 2).await;
    let handle = rig.core.doc_host.open(CHAT).unwrap();
    let commands = handle.doc().read_commands().unwrap();
    let stopped = commands.iter().find(|c| c.id == stop).unwrap();
    assert_eq!(stopped.status, SessionCommandStatus::Applied);
    assert_eq!(rig.ledger.kills.load(Ordering::SeqCst), 1);
    assert_eq!(
        rig.ledger.spawns.load(Ordering::SeqCst),
        2,
        "a fresh runtime"
    );
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn a_send_accepted_by_a_stopping_runtime_is_redispatched() {
    let rig = rig();
    rig.core
        .sessions
        .dispatch(CHAT, HarnessId::Mock, request("hold: working"), None)
        .await
        .unwrap();
    wait_for(
        || rig.ledger.prompts.lock().unwrap().len() == 1,
        "the agent to be running the turn",
    )
    .await;
    let (stop, send) = tokio::join!(
        rig.core.sessions.interrupt(CHAT),
        rig.core
            .sessions
            .dispatch(CHAT, HarnessId::Mock, request("racing the stop"), None)
    );
    stop.unwrap();
    send.unwrap();
    wait_for(
        || {
            rig.ledger
                .prompts
                .lock()
                .unwrap()
                .iter()
                .filter(|(p, _)| p == "racing the stop")
                .count()
                >= 1
                && status(&rig.core) == Some(SessionStatus::Idle)
        },
        "the racing message to run",
    )
    .await;
    assert_eq!(
        rig.ledger.kills.load(Ordering::SeqCst),
        1,
        "the Stop tore it down"
    );
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn a_steer_sent_before_stop_is_cancelled_with_it() {
    let rig = rig();
    start_held_turn(&rig, "hold mailbox: working").await;
    let steer = rig
        .core
        .doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Run {
                request: request("hold: steer before stop"),
                message_id: "m-steer".into(),
            },
        )
        .unwrap();
    // Deliver the prompt first. The Stop still names the previous entry.
    let handle = rig.core.doc_host.open(CHAT).unwrap();
    let previous = handle.doc().read_entries().unwrap().last().unwrap().id.clone();
    let stale = rig
        .core
        .doc_host
        .queue_command(CHAT, SessionCommandPayload::Interrupt {})
        .unwrap();
    rig.core.doc_host.drain_commands(&handle).await;
    let commands = handle.doc().read_commands().unwrap();
    let sent = commands.iter().find(|c| c.id == steer).unwrap();
    assert_eq!(sent.status, SessionCommandStatus::Applied);
    assert!(sent.resolution.is_none());
    assert_eq!(handle.doc().read_entries().unwrap().last().unwrap().id, "m-steer");
    let stale = commands.iter().find(|c| c.id == stale).unwrap();
    assert_eq!(stale.based_on.as_ref().unwrap().turn_id.as_ref(), Some(&previous));
    assert_eq!(stale.status, SessionCommandStatus::Superseded);
    assert_eq!(rig.ledger.kills.load(Ordering::SeqCst), 0);
    assert_eq!(status(&rig.core), Some(SessionStatus::Working));

    // Now target the current entry while the steer is still in the mailbox.
    stop_running_turn(&rig).await;
    rig.core.doc_host.drain_queue(&handle).await;
    assert!(queued(&rig).is_empty());
    assert_eq!(rig.ledger.prompts.lock().unwrap().len(), 1);
    assert_eq!(
        rig.ledger.spawns.load(Ordering::SeqCst),
        1,
        "nothing re-ran"
    );
    assert_eq!(status(&rig.core), Some(SessionStatus::Idle));
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn stop_ends_a_parked_runtime_holding_background_work() {
    let rig = rig();
    rig.core
        .sessions
        .dispatch(
            CHAT,
            HarnessId::Mock,
            request("launch a background scout"),
            None,
        )
        .await
        .unwrap();
    settle(&rig, 1).await;
    rig.core
        .doc_host
        .queue_command(CHAT, SessionCommandPayload::Interrupt {})
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(rig.ledger.kills.load(Ordering::SeqCst), 0);

    let turn = rig.ledger.turn.lock().unwrap().clone().unwrap();
    turn.set_background(1);
    rig.core
        .doc_host
        .queue_command(CHAT, SessionCommandPayload::Interrupt {})
        .unwrap();
    wait_for(
        || rig.ledger.kills.load(Ordering::SeqCst) == 1,
        "the Stop to end the background work",
    )
    .await;
    assert!(!rig.core.sessions.live_run_steerable(CHAT));
    rig.core.sessions.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn the_idle_reaper_spares_a_runtime_holding_background_work() {
    let rig = rig();
    rig.core
        .sessions
        .dispatch(
            CHAT,
            HarnessId::Mock,
            request("launch a background scout"),
            None,
        )
        .await
        .unwrap();
    settle(&rig, 1).await;
    let turn = rig.ledger.turn.lock().unwrap().clone().unwrap();
    turn.set_background(1);

    tokio::time::sleep(Duration::from_secs(3 * 60 * 60 + 20 * 60)).await;
    assert!(
        rig.core.sessions.live_run_steerable(CHAT),
        "the reaper killed a runtime holding live background work"
    );
    assert_eq!(rig.ledger.kills.load(Ordering::SeqCst), 0);

    turn.set_background(0);
    tokio::time::sleep(Duration::from_secs(29 * 60)).await;
    assert!(
        rig.core.sessions.live_run_steerable(CHAT),
        "the reaper killed the runtime as its background work ended"
    );
    tokio::time::sleep(Duration::from_secs(2 * 60 * 60)).await;
    wait_for(
        || rig.ledger.kills.load(Ordering::SeqCst) == 1,
        "the idle runtime to be reaped",
    )
    .await;
    rig.core.sessions.shutdown().await;
}
