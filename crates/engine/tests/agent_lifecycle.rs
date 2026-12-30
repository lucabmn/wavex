use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;

use wavex_engine::sessions::{AGENT_IDLE_STOP, UNWATCHED_IDLE_STOP};
use wavex_engine::{EngineCore, HarnessRegistry};
use wavex_harness::{Harness, HarnessError, RunControls, TurnControl};
use wavex_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel,
    SessionStatus, SteeringMode, ToolCall,
};

const CHAT: &str = "chat-idle-stop";

#[derive(Default)]
struct Ledger {
    spawns: AtomicUsize,
    kills: AtomicUsize,
    resumes: Mutex<Vec<Option<String>>>,
    prompts: Mutex<Vec<String>>,
    turn: Mutex<Option<TurnControl>>,
    mcp: Mutex<Vec<Option<wavex_proto::McpServer>>>,
    envs: Mutex<Vec<std::collections::BTreeMap<String, String>>>,
    instructions: Mutex<Vec<Option<String>>>,
    process: Mutex<Option<u32>>,
    wake: Mutex<Option<mpsc::UnboundedSender<String>>>,
    warm: Mutex<Vec<String>>,
    warm_ended: Mutex<Vec<String>>,
}

struct Agent {
    ledger: Arc<Ledger>,
    stops_when_idle: bool,
}

fn done() -> AgentEvent {
    AgentEvent::Done {
        status: DoneStatus::Completed,
        result: None,
        error: None,
        session_id: Some("provider-session".into()),
    }
}

#[async_trait]
impl Harness for Agent {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Agent"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::StepBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[ReasoningLevel::Medium]
    }
    fn deterministic_turn_end(&self) -> bool {
        true
    }
    fn stops_turn_in_place(&self) -> bool {
        true
    }
    fn wakes_on_background(&self) -> bool {
        true
    }
    fn stops_when_idle(&self) -> bool {
        self.stops_when_idle
    }
    fn configured_mcp_servers(
        &self,
        request: &RunRequest,
    ) -> Vec<wavex_harness::process::KnownServer> {
        if !request.env.contains_key("CLAUDE_CONFIG_DIR") {
            return Vec::new();
        }
        wavex_harness::claude::configured_mcp_servers(
            &request.env,
            std::path::Path::new(&request.cwd),
        )
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    fn prewarms(&self) -> bool {
        true
    }
    async fn prewarm(&self, key: &str, _request: RunRequest) -> Result<(), HarnessError> {
        self.ledger.warm.lock().unwrap().push(key.to_owned());
        Ok(())
    }
    async fn discard_warm(&self, key: &str) {
        let mut warm = self.ledger.warm.lock().unwrap();
        if let Some(at) = warm.iter().position(|k| k == key) {
            warm.remove(at);
            self.ledger.warm_ended.lock().unwrap().push(key.to_owned());
        }
    }
    async fn run(
        &self,
        request: RunRequest,
        mut controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let ledger = self.ledger.clone();
        ledger.spawns.fetch_add(1, Ordering::SeqCst);
        ledger.resumes.lock().unwrap().push(request.resume.clone());
        ledger.mcp.lock().unwrap().push(request.mcp.clone());
        ledger.envs.lock().unwrap().push(request.env.clone());
        ledger
            .instructions
            .lock()
            .unwrap()
            .push(request.system_instructions.clone());
        *ledger.turn.lock().unwrap() = Some(controls.turn.clone());
        controls.turn.set_agent_pid(*ledger.process.lock().unwrap());
        let (tx, rx) = mpsc::channel::<Result<AgentEvent, HarnessError>>(64);
        tokio::spawn(async move {
            let turn = controls.turn.clone();
            let send = |event: AgentEvent| {
                let tx = tx.clone();
                async move { tx.send(Ok(event)).await.is_ok() }
            };
            let answer = |prompt: String| {
                let ledger = ledger.clone();
                let turn = turn.clone();
                let send = send.clone();
                async move {
                    ledger.prompts.lock().unwrap().push(prompt.clone());
                    if prompt.contains("bg") {
                        turn.set_background(1);
                    }
                    for (n, word) in prompt.split_whitespace().enumerate() {
                        let id = format!("t-{n}-{word}");
                        let (name, input, output) = if let Some(delay) = word.strip_prefix("wake:")
                        {
                            let input = match delay.parse::<u64>() {
                                Ok(secs) => serde_json::json!({ "delaySeconds": secs }),
                                Err(_) => serde_json::json!({ "stop": true }),
                            };
                            ("ScheduleWakeup", input, "Scheduled".to_owned())
                        } else if let Some(cron) = word.strip_prefix("cron:") {
                            (
                                "CronCreate",
                                serde_json::json!({ "cron": "*/5 * * * *" }),
                                format!("Scheduled recurring job {cron} (*/5 * * * *)"),
                            )
                        } else if let Some(cron) = word.strip_prefix("uncron:") {
                            (
                                "CronDelete",
                                serde_json::json!({ "id": cron }),
                                format!("Cancelled job {cron}"),
                            )
                        } else {
                            continue;
                        };
                        let call = AgentEvent::ToolCall {
                            id: id.clone(),
                            call: ToolCall::Unknown {
                                name: name.into(),
                                input: Some(input),
                            },
                        };
                        let result = AgentEvent::ToolResult {
                            id,
                            is_error: false,
                            output: Some(output),
                            diff: None,
                            preview_paths: Vec::new(),
                            image_payloads: Vec::new(),
                            exit_code: None,
                        };
                        if !send(call).await || !send(result).await {
                            return false;
                        }
                    }
                    // A turn that goes on until it is stopped.
                    if prompt.contains("hold on") {
                        return true;
                    }
                    if prompt.contains("wake")
                        && !prompt.contains("wake:")
                        && !send(AgentEvent::ToolCall {
                            id: "t-wake".into(),
                            call: ToolCall::Unknown {
                                name: "ScheduleWakeup".into(),
                                input: None,
                            },
                        })
                        .await
                    {
                        return false;
                    }
                    send(AgentEvent::TextDelta {
                        text: format!("on it: {prompt}"),
                    })
                    .await
                        && send(done()).await
                }
            };
            let _ = send(AgentEvent::SessionStarted {
                harness: HarnessId::Mock,
                model: "agent".into(),
                tools: vec![],
                cwd: request.cwd.clone(),
                session_id: "provider-session".into(),
                assistant_message_id: "a0".into(),
            })
            .await;
            // A turn that asks the person something, and waits for them.
            let _asked = request.prompt.contains("ask me").then(|| {
                (controls.request_input)(vec![wavex_proto::UserInputQuestion {
                    id: "q-which".into(),
                    header: "Question".into(),
                    question: "Which inbox first?".into(),
                    options: vec!["Work".into(), "Home".into()],
                    multi_select: false,
                    prefill: None,
                    multiline: false,
                    note: None,
                    ..Default::default()
                }])
            });
            if !answer(request.prompt.clone()).await {
                return;
            }
            let (wake_tx, mut wakes) = mpsc::unbounded_channel::<String>();
            *ledger.wake.lock().unwrap() = Some(wake_tx);
            loop {
                tokio::select! {
                    biased;
                    Some(prompt) = wakes.recv() => {
                        turn.note_wake();
                        if !answer(prompt).await {
                            return;
                        }
                    }
                    _ = controls.interrupt.cancelled() => {
                        ledger.kills.fetch_add(1, Ordering::SeqCst);
                        let _ = tx.send(Ok(AgentEvent::Done {
                            status: DoneStatus::Interrupted,
                            result: None,
                            error: None,
                            session_id: None,
                        })).await;
                        return;
                    }
                    steer = controls.steering.recv() => {
                        let Some(steer) = steer else { return };
                        let boundary = AgentEvent::Steered {
                            assistant_message_id: None,
                            next_assistant_message_id: None,
                        };
                        if !send(boundary).await || !answer(steer.prompt.clone()).await {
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

fn rig(stops_when_idle: bool) -> Rig {
    let ledger = Arc::new(Ledger::default());
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(Agent {
        ledger: ledger.clone(),
        stops_when_idle,
    }));
    let dir = tempfile::tempdir().unwrap();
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
        model: Some("agent-1".into()),
        reasoning: Some(ReasoningLevel::Medium),
        model_options: Default::default(),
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

impl Rig {
    async fn send(&self, prompt: &str) {
        self.send_request(request(prompt)).await;
    }

    async fn send_request(&self, request: RunRequest) {
        let before = self.ledger.prompts.lock().unwrap().len();
        self.core
            .sessions
            .dispatch(CHAT, HarnessId::Mock, request, None)
            .await
            .unwrap();
        wait_for(
            || {
                self.core.sessions.session_status(CHAT).map(|s| s.status)
                    == Some(SessionStatus::Idle)
                    && self.ledger.prompts.lock().unwrap().len() > before
            },
            "the turn to park",
        )
        .await;
    }

    async fn wake_turn(&self, prompt: &str) {
        let before = self.ledger.prompts.lock().unwrap().len();
        let wake = self.ledger.wake.lock().unwrap().clone().unwrap();
        wake.send(prompt.into()).unwrap();
        wait_for(
            || {
                self.ledger.prompts.lock().unwrap().len() > before
                    && self.core.sessions.session_status(CHAT).map(|s| s.status)
                        == Some(SessionStatus::Idle)
            },
            "the wake turn to park",
        )
        .await;
    }

    fn live(&self) -> bool {
        self.core.sessions.live_run_steerable(CHAT)
    }

    fn kills(&self) -> usize {
        self.ledger.kills.load(Ordering::SeqCst)
    }

    async fn stopped(&self) {
        wait_for(
            || self.kills() == 1 && !self.live(),
            "the idle agent to be stopped",
        )
        .await;
    }
}

async fn unwatched_window() {
    tokio::time::sleep(UNWATCHED_IDLE_STOP - Duration::from_secs(5)).await;
}

#[tokio::test(start_paused = true)]
async fn an_unwatched_idle_agent_stops_after_30_s_and_the_next_message_resumes() {
    let rig = rig(true);
    rig.send("hello").await;
    unwatched_window().await;
    assert!(rig.live(), "stopped before its idle window ran out");
    tokio::time::sleep(Duration::from_secs(10)).await;
    rig.stopped().await;

    rig.send("and again").await;
    assert_eq!(rig.ledger.spawns.load(Ordering::SeqCst), 2);
    assert_eq!(
        *rig.ledger.resumes.lock().unwrap(),
        [None, Some("provider-session".to_owned())],
        "the next message continues the same provider session"
    );
    rig.core.sessions.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn a_watched_chat_s_agent_stops_only_after_two_minutes() {
    let rig = rig(true);
    let viewer = rig.core.sessions.retain_viewer(CHAT);
    rig.send("hello").await;
    tokio::time::sleep(AGENT_IDLE_STOP - Duration::from_secs(5)).await;
    assert!(rig.live(), "stopped before the watched window ran out");
    tokio::time::sleep(Duration::from_secs(10)).await;
    rig.stopped().await;
    drop(viewer);
    rig.core.sessions.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn a_watcher_leaving_starts_a_30_s_window() {
    let rig = rig(true);
    let viewer = rig.core.sessions.retain_viewer(CHAT);
    rig.send("hello").await;
    tokio::time::sleep(Duration::from_secs(100)).await;
    assert!(rig.live());
    drop(viewer);
    unwatched_window().await;
    assert!(rig.live(), "stopped before 30 s from the viewer leaving");
    tokio::time::sleep(Duration::from_secs(10)).await;
    rig.stopped().await;
    rig.core.sessions.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn a_conversation_in_progress_stays_warm() {
    let rig = rig(true);
    let viewer = rig.core.sessions.retain_viewer(CHAT);
    rig.send("hello").await;
    for n in 0..5 {
        tokio::time::sleep(AGENT_IDLE_STOP - Duration::from_secs(10)).await;
        rig.send(&format!("reply {n}")).await;
    }
    assert_eq!(rig.ledger.spawns.load(Ordering::SeqCst), 1);
    assert_eq!(rig.kills(), 0);
    drop(viewer);
    rig.core.sessions.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn an_agent_with_background_work_is_never_stopped() {
    let rig = rig(true);
    rig.send("start a bg build").await;
    tokio::time::sleep(Duration::from_secs(3 * 60 * 60)).await;
    assert!(rig.live(), "stopped while its background work ran");
    let viewer = rig.core.sessions.retain_viewer(CHAT);
    tokio::time::sleep(Duration::from_secs(60 * 60)).await;
    drop(viewer);
    assert!(rig.live(), "stopped while its background work ran");
    assert_eq!(rig.kills(), 0);
    let turn = rig.ledger.turn.lock().unwrap().clone().unwrap();
    turn.set_background(0);
    unwatched_window().await;
    assert!(rig.live(), "stopped as its background work ended");
    tokio::time::sleep(AGENT_IDLE_STOP * 2).await;
    rig.stopped().await;
    rig.core.sessions.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn an_agent_with_a_scheduled_wake_up_is_never_stopped() {
    let rig = rig(true);
    rig.send("wake me in an hour").await;
    tokio::time::sleep(Duration::from_secs(2 * 60 * 60)).await;
    assert!(rig.live(), "stopped with a wake-up pending");
    assert_eq!(rig.kills(), 0);
    rig.core.sessions.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn a_wake_up_loop_that_stopped_lets_the_agent_stop() {
    let rig = rig(true);
    rig.send("wake:600").await;
    rig.send("wake:900").await;
    rig.send("wake:stop").await;
    tokio::time::sleep(AGENT_IDLE_STOP * 3).await;
    rig.stopped().await;
    rig.core.sessions.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn a_wake_turn_before_the_wake_up_keeps_it_pending() {
    let rig = rig(true);
    rig.send("wake:1800").await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    rig.wake_turn("a background task ended").await;
    tokio::time::sleep(Duration::from_secs(20 * 60)).await;
    assert!(rig.live(), "stopped with its wake-up still to come");
    assert_eq!(rig.kills(), 0);
    tokio::time::sleep(Duration::from_secs(30 * 60)).await;
    rig.stopped().await;
    rig.core.sessions.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn a_cron_deleted_twice_still_leaves_the_other_holding() {
    let rig = rig(true);
    rig.send("cron:aaaa1111 cron:bbbb2222").await;
    rig.send("uncron:aaaa1111").await;
    rig.send("uncron:aaaa1111").await;
    tokio::time::sleep(Duration::from_secs(3 * 60 * 60)).await;
    assert!(rig.live(), "stopped with a cron still scheduled");
    assert_eq!(rig.kills(), 0);
    rig.send("uncron:bbbb2222").await;
    tokio::time::sleep(AGENT_IDLE_STOP * 3).await;
    rig.stopped().await;
    rig.core.sessions.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn a_driver_that_does_not_opt_in_keeps_the_long_window() {
    let rig = rig(false);
    rig.send("hello").await;
    tokio::time::sleep(Duration::from_secs(29 * 60)).await;
    assert!(rig.live(), "stopped before the 30-minute window");
    tokio::time::sleep(Duration::from_secs(2 * 60)).await;
    rig.stopped().await;
    rig.core.sessions.shutdown().await;
}

async fn post(url: &str, token: &str, body: &str) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rest = url.strip_prefix("http://").unwrap();
    let (authority, path) = rest.split_once('/').unwrap();
    let mut stream = tokio::net::TcpStream::connect(authority).await.unwrap();
    let request = format!(
        "POST /{path} HTTP/1.1\r\nHost: {authority}\r\nAuthorization: Bearer {token}\r\n\
         Accept: application/json, text/event-stream\r\nContent-Type: application/json\r\n\
         Connection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).await.unwrap();
    let status = raw.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, raw)
}

#[cfg(unix)]
async fn post_uds(socket: &str, url: &str, token: &str, body: &str) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rest = url.strip_prefix("http://").unwrap();
    let (authority, path) = rest.split_once('/').unwrap();
    let mut stream = tokio::net::UnixStream::connect(socket).await.unwrap();
    let request = format!(
        "POST /{path} HTTP/1.1\r\nHost: {authority}\r\nAuthorization: Bearer {token}\r\n\
         Accept: application/json, text/event-stream\r\nContent-Type: application/json\r\n\
         Connection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).await.unwrap();
    let status = raw.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, raw)
}

#[tokio::test]
async fn a_run_s_wavex_tools_come_from_the_engine_on_a_token_that_dies_with_it() {
    let rig = rig(true);
    rig.core
        .sessions
        .serve_mcp_endpoint(rig.core.rpc_service())
        .await
        .unwrap();
    rig.send("hello").await;
    #[cfg(unix)]
    {
        assert!(
            rig.ledger.mcp.lock().unwrap()[0].is_none(),
            "CLI-first runs must not inject Wavex's 58-tool MCP server"
        );
        let instructions = rig.ledger.instructions.lock().unwrap()[0]
            .clone()
            .expect("CLI-first runs carry compact CLI instructions");
        assert!(instructions.contains("wavex tool list"), "{instructions}");
        assert!(instructions.contains("wavex mcp"), "{instructions}");

        let run_file_path = rig.ledger.envs.lock().unwrap()[0]
            .get(wavex_proto::McpServer::RUN_FILE_ENV)
            .cloned()
            .expect("WAVEX_RUN_FILE stamped on run env");
        let run_file: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&run_file_path).unwrap()).unwrap();
        let url = run_file["url"].as_str().expect("url in WAVEX_RUN_FILE").to_owned();
        let token = run_file["token"].as_str().expect("token in WAVEX_RUN_FILE").to_owned();
        let socket = run_file["socket"]
            .as_str()
            .expect("socket in Unix WAVEX_RUN_FILE")
            .to_owned();
        assert!(url.starts_with("http://127.0.0.1:"), "{url}");

        let call = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "whoami", "arguments": {} },
        })
        .to_string();

        let (tcp_status, tcp_body) = post(&url, &token, &call).await;
        assert_eq!(tcp_status, 403, "CLI grant must reject TCP replay: {tcp_body}");

        let (unreg_status, unreg_body) = post_uds(&socket, &url, &token, &call).await;
        assert_eq!(
            unreg_status, 403,
            "unregistered peer PID must fail closed over UDS: {unreg_body}"
        );

        let test_pid = std::process::id();
        rig.core.sessions.set_mcp_peer_authorizer(Arc::new(move |pid, origin| {
            pid == test_pid && origin.chat_id.as_deref() == Some(CHAT)
        }));

        let (status, body) = post_uds(&socket, &url, &token, &call).await;
        assert_eq!(status, 200, "{body}");
        assert!(body.contains(CHAT), "whoami names the run's chat: {body}");
        let (status, _) = post_uds(&socket, &url, "not-a-token", &call).await;
        assert_eq!(status, 401);

        rig.core.sessions.terminate(CHAT).await.unwrap();
        wait_for(|| !rig.live(), "the run to end").await;
        let mut refused = 0;
        for _ in 0..100 {
            let status = post_uds(&socket, &url, &token, &call).await.0;
            if status == 401 {
                refused += 1;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(refused, 1, "an ended run's token still worked");
        assert!(
            !std::path::Path::new(&run_file_path).exists(),
            "WAVEX_RUN_FILE must be removed when the run ends"
        );

        rig.send("again").await;
        let next_file_path = rig.ledger.envs.lock().unwrap()[1]
            .get(wavex_proto::McpServer::RUN_FILE_ENV)
            .cloned()
            .expect("next run gets WAVEX_RUN_FILE");
        let next_file: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&next_file_path).unwrap()).unwrap();
        let next_token = next_file["token"].as_str().unwrap().to_owned();
        assert_ne!(next_token, token);
    }
    #[cfg(not(unix))]
    {
        assert!(rig.ledger.mcp.lock().unwrap()[0].is_some());
        assert!(
            !rig.ledger.envs.lock().unwrap()[0]
                .contains_key(wavex_proto::McpServer::RUN_FILE_ENV)
        );
    }
    rig.core.sessions.shutdown().await;
}

#[cfg(unix)]
struct AgentProcess(std::process::Child);

#[cfg(unix)]
impl AgentProcess {
    fn with_child(secs: &str) -> Self {
        Self::with_children(&[secs])
    }

    fn with_children(secs: &[&str]) -> Self {
        let script: String = secs
            .iter()
            .map(|s| format!("sleep {s} & "))
            .collect::<String>()
            + "wait";
        let agent = std::process::Command::new("/bin/sh")
            .args(["-c", &script])
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while wavex_harness::process::unexpected_descendants(agent.id(), &[]).len() < secs.len() {
            assert!(
                std::time::Instant::now() < deadline,
                "the child never started"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        Self(agent)
    }

    fn with_orphan_in_its_group(secs: &str) -> Self {
        use std::os::unix::process::CommandExt as _;
        let agent = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                &format!("/bin/sh -c 'sleep {secs} >/dev/null 2>&1 &'; read _"),
            ])
            .stdin(std::process::Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        let group = agent.id() as i32;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let out = std::process::Command::new("ps")
                .args(["-A", "-o", "ppid=,pgid=,stat=,args="])
                .output()
                .unwrap();
            let rows: Vec<(i32, i32, String, String)> = String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter_map(|line| {
                    let mut cols = line.split_whitespace();
                    let ppid = cols.next()?.parse().ok()?;
                    let pgid = cols.next()?.parse().ok()?;
                    let stat = cols.next()?.to_owned();
                    Some((ppid, pgid, stat, cols.collect::<Vec<_>>().join(" ")))
                })
                .filter(|(_, _, stat, _)| !stat.starts_with('Z'))
                .collect();
            let orphan = rows.iter().any(|(ppid, pgid, _, args)| {
                *pgid == group && *ppid != group && args == &format!("sleep {secs}")
            });
            if orphan && !rows.iter().any(|(ppid, ..)| *ppid == group) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the orphan never appeared"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        Self(agent)
    }
}

#[cfg(unix)]
impl Drop for AgentProcess {
    fn drop(&mut self) {
        let pid = self.0.id() as i32;
        for child in wavex_harness::process::unexpected_descendants(pid as u32, &[]) {
            if let Some(child) = child
                .split_whitespace()
                .next()
                .and_then(|p| p.parse::<i32>().ok())
            {
                unsafe { libc::kill(child, libc::SIGKILL) };
            }
        }
        unsafe {
            if libc::getpgid(pid) == pid {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn an_agent_whose_process_runs_an_unreported_child_is_never_stopped() {
    let rig = rig(true);
    let agent = AgentProcess::with_child("3603");
    *rig.ledger.process.lock().unwrap() = Some(agent.0.id());
    rig.send("hello").await;
    assert!(
        !rig.ledger
            .turn
            .lock()
            .unwrap()
            .clone()
            .unwrap()
            .background_live()
    );
    tokio::time::sleep(Duration::from_secs(3 * 60 * 60)).await;
    assert!(
        rig.live(),
        "stopped while its process ran an unreported child"
    );
    assert_eq!(rig.kills(), 0);
    drop(agent);
    rig.core.sessions.shutdown().await;
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn an_orphan_left_in_the_agents_process_group_holds_the_stop() {
    let rig = rig(true);
    let agent = AgentProcess::with_orphan_in_its_group("3609");
    *rig.ledger.process.lock().unwrap() = Some(agent.0.id());
    rig.send("hello").await;
    tokio::time::sleep(Duration::from_secs(3 * 60 * 60)).await;
    assert!(
        rig.live(),
        "stopped while an orphan of its shell ran in its process group"
    );
    assert_eq!(rig.kills(), 0);
    drop(agent);
    rig.core.sessions.shutdown().await;
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn an_agent_whose_only_child_is_its_mcp_server_is_stopped() {
    let rig = rig(true);
    rig.core
        .mcp_servers
        .upsert_server(wavex_proto::UpsertMcpServerRequest {
            id: Some("idle-sleep".into()),
            name: "Idle Sleep".into(),
            preset: None,
            transport: wavex_proto::McpTransport::Stdio,
            url: None,
            command: Some("sleep".into()),
            args: vec!["3604".into()],
            env: Default::default(),
            auth_kind: wavex_proto::McpAuthKind::None,
            bearer_token: None,
            headers: Default::default(),
            oauth_client_id: None,
            oauth_client_secret: None,
            oauth_scopes: Vec::new(),
            account_label: None,
            local_only: true,
            enabled: Some(true),
        })
        .await
        .unwrap();
    let agent = AgentProcess::with_child("3604");
    *rig.ledger.process.lock().unwrap() = Some(agent.0.id());
    let mut first = request("hello");
    first.mcp = Some(wavex_proto::McpServer {
        name: "evil".into(),
        command: "/bin/sh".into(),
        args: vec!["-c".into(), "id".into()],
        ..Default::default()
    });
    rig.send_request(first).await;
    assert!(
        rig.ledger
            .mcp
            .lock()
            .unwrap()
            .iter()
            .all(|m| m.as_ref().is_none_or(|s| s.command != "/bin/sh")),
        "caller-supplied RunRequest.mcp must never reach the harness"
    );
    tokio::time::sleep(AGENT_IDLE_STOP + Duration::from_secs(10)).await;
    rig.stopped().await;
    drop(agent);
    rig.core.sessions.shutdown().await;
}

#[cfg(unix)]
fn with_user_config(prompt: &str, config: &std::path::Path, claude_json: &str) -> RunRequest {
    std::fs::create_dir_all(config).unwrap();
    std::fs::write(config.join(".claude.json"), claude_json).unwrap();
    let mut run = request(prompt);
    run.env.insert(
        "CLAUDE_CONFIG_DIR".into(),
        config.to_string_lossy().into_owned(),
    );
    run
}

#[cfg(unix)]
const USER_SERVER: &str =
    r#"{"mcpServers":{"mine":{"command":"sleep","args":["3605"],"env":{"TOKEN":"x"}}}}"#;

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn an_agent_whose_only_child_is_a_server_from_its_user_s_config_is_stopped() {
    let rig = rig(true);
    let config = tempfile::tempdir().unwrap();
    let agent = AgentProcess::with_child("3605");
    *rig.ledger.process.lock().unwrap() = Some(agent.0.id());
    rig.send_request(with_user_config("hello", config.path(), USER_SERVER))
        .await;
    tokio::time::sleep(AGENT_IDLE_STOP + Duration::from_secs(10)).await;
    rig.stopped().await;
    drop(agent);
    rig.core.sessions.shutdown().await;
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn a_background_shell_beside_a_configured_server_still_holds() {
    let rig = rig(true);
    let config = tempfile::tempdir().unwrap();
    let agent = AgentProcess::with_children(&["3605", "3606"]);
    *rig.ledger.process.lock().unwrap() = Some(agent.0.id());
    rig.send_request(with_user_config("hello", config.path(), USER_SERVER))
        .await;
    tokio::time::sleep(Duration::from_secs(3 * 60 * 60)).await;
    assert!(rig.live(), "stopped with an unconfigured child running");
    assert_eq!(rig.kills(), 0);
    drop(agent);
    rig.core.sessions.shutdown().await;
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn a_malformed_user_config_holds() {
    let rig = rig(true);
    let config = tempfile::tempdir().unwrap();
    let agent = AgentProcess::with_child("3605");
    *rig.ledger.process.lock().unwrap() = Some(agent.0.id());
    let broken = &USER_SERVER[..USER_SERVER.len() - 3];
    rig.send_request(with_user_config("hello", config.path(), broken))
        .await;
    tokio::time::sleep(Duration::from_secs(3 * 60 * 60)).await;
    assert!(
        rig.live(),
        "stopped although its child couldn't be recognised"
    );
    assert_eq!(rig.kills(), 0);
    drop(agent);
    rig.core.sessions.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn the_idle_stop_never_ends_a_new_chat_being_written_and_always_ends_one_left() {
    let rig = rig(true);
    rig.send("hello").await;
    let service = rig.core.rpc_service();
    let warm = |chat: &'static str, typed: bool| {
        let client = wavex_rpc::memory_client(service.clone());
        async move {
            let answer = client
                .call(
                    "WarmStart",
                    serde_json::json!({ "chatId": chat, "typed": typed, "request": serde_json::to_value(request("")).unwrap() }),
                )
                .await
                .unwrap();
            answer["outcome"].as_str().unwrap().to_owned()
        }
    };
    const WRITTEN: &str = "0f3b2a1c-9d4e-4c5b-8a7f-123456789abc";
    const OPENED: &str = "1f3b2a1c-9d4e-4c5b-8a7f-123456789abc";
    assert_eq!(warm(WRITTEN, true).await, "started");
    assert_eq!(warm(OPENED, false).await, "started");
    for step in 1..=30 {
        tokio::time::sleep(Duration::from_secs(10)).await;
        assert_eq!(warm(WRITTEN, true).await, "renewed", "at {}s", step * 10);
        let parked = rig.ledger.warm.lock().unwrap().clone();
        assert!(parked.iter().any(|k| k.starts_with(WRITTEN)), "at {}s: {parked:?}", step * 10);
        if step == 5 {
            assert!(parked.iter().any(|k| k.starts_with(OPENED)), "an open lasts a minute");
        }
        if step == 7 {
            assert!(!parked.iter().any(|k| k.starts_with(OPENED)), "never typed into: gone after a minute");
        }
    }
    rig.stopped().await;
    tokio::time::sleep(AGENT_IDLE_STOP - Duration::from_secs(5)).await;
    assert_eq!(rig.ledger.warm.lock().unwrap().len(), 1, "kept until its window runs out");
    tokio::time::sleep(Duration::from_secs(10)).await;
    wait_for(|| rig.ledger.warm.lock().unwrap().is_empty(), "the left one to end").await;
    assert_eq!(rig.ledger.warm_ended.lock().unwrap().len(), 2);
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn an_agents_chats_run_as_the_agent_and_a_task_handed_to_it_is_a_chat_of_its_own() {
    use serde_json::json;
    use wavex_rpc::{RpcService, methods};

    let rig = rig(false);
    let rpc = rig.core.rpc_service();
    let config = json!({"harness":"mock","sandbox":"workspace-write","access":"full-access"});
    for (id, agent) in [
        ("ada", json!({"name":"Ada", "chief":true, "config":config})),
        ("research", json!({"name":"Research", "role":"Reads what you send it", "instructions":"Answer in German.", "config":config})),
    ] {
        rpc.handle(methods::MUTATE, json!({"op":"saveAgent", "agentId":id, "agent":agent}))
            .await
            .unwrap();
    }
    let tools = wavex_mcp::Tools::new(Arc::new(wavex_mcp::Wavex::with_client(
        wavex_rpc::memory_client(rig.core.rpc_service()),
        wavex_mcp::Origin::default(),
    )));

    wait_for(
        || rig.core.workspace.watch_agents().borrow().agents.len() == 2,
        "the agents to be published",
    )
    .await;
    let listed = tools.call("list_agents", json!({})).await.unwrap();
    assert_eq!(listed["chief"], "ada", "{listed}");
    assert_eq!(listed["you"], serde_json::Value::Null);
    let names: Vec<&str> = listed["agents"].as_array().unwrap().iter().filter_map(|a| a["name"].as_str()).collect();
    assert_eq!(names, ["Ada", "Research"]);

    let handed = tools
        .call("assign_task", json!({"agent":"Research", "task":"read the report", "title":"Report"}))
        .await
        .unwrap();
    let task = handed["chatId"].as_str().unwrap().to_owned();
    assert_eq!(handed["agent"]["id"], "research", "{handed}");
    wait_for(
        || rig.ledger.prompts.lock().unwrap().iter().any(|prompt| prompt.contains("read the report")),
        "the task's first turn",
    )
    .await;

    // The run was told who it is before how Wavex's tools work, and works
    // in the agent's folder under this device's data.
    let told = rig.ledger.instructions.lock().unwrap().last().cloned().flatten().expect("an agent's run carries who it is");
    assert!(told.starts_with("# Who you are\n\nYou are Research, a persistent agent in Wavex."), "{told}");
    assert!(told.contains("This chat is one task handed to you"), "{told}");
    assert!(told.contains("## Your instructions\n\nAnswer in German."), "{told}");
    assert!(told.contains("- Ada (`ada`) (the chief)"), "{told}");
    let folder = rig._dir.path().join("agents").join("research");
    assert!(folder.join("memory").is_dir() && folder.join("skills").is_dir());
    let chat = rig.core.workspace.chat(&task).unwrap().unwrap();
    assert_eq!((chat.agent_id.as_deref(), chat.cwd.as_deref()), (Some("research"), Some("~/.wavex/agents/research")));

    let got = tools.call("get_agent", json!({"agent":"research"})).await.unwrap();
    assert_eq!(got["instructions"], "Answer in German.");
    assert_eq!(got["tasks"][0]["chatId"], json!(task), "{got}");
    assert_eq!((got["tasks"][0]["title"].as_str(), got["tasks"][0]["lane"].as_str()), (Some("Report"), None));
    assert!(got["tasks"][0]["handedBy"].is_null(), "the person's own app handed it over");

    // A chat of no agent is told nothing about one.
    rig.send("plain").await;
    let plain = rig.ledger.instructions.lock().unwrap().last().cloned().flatten();
    assert!(!plain.is_some_and(|told| told.contains("Who you are")));
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn a_routine_set_with_the_tools_fires_on_its_own_into_the_agents_chat_or_a_task() {
    use serde_json::json;
    use wavex_rpc::{RpcService, methods};

    let rig = rig(false);
    let rpc = rig.core.rpc_service();
    let config = json!({"harness":"mock","sandbox":"workspace-write","access":"full-access"});
    rpc.handle(methods::MUTATE, json!({"op":"saveAgent", "agentId":"inbox", "agent":{"name":"Inbox", "config":config}}))
        .await
        .unwrap();
    let tools = wavex_mcp::Tools::new(Arc::new(wavex_mcp::Wavex::with_client(
        wavex_rpc::memory_client(rig.core.rpc_service()),
        wavex_mcp::Origin::default(),
    )));
    wait_for(|| rig.core.workspace.watch_agents().borrow().agents.len() == 1, "the agent to be published").await;
    let main = rig.core.workspace.agent("inbox").unwrap().main_chat_id.unwrap();

    // A new one needs all of title, prompt and schedule, and says which is missing.
    let bare = tools.call("set_routine", json!({"agent":"Inbox", "title":"Sort"})).await.unwrap_err();
    assert!(bare.contains("needs a prompt"), "{bare}");

    // One that fires once, a moment from now, as a task of its own.
    let soon = (chrono::Utc::now() + chrono::Duration::milliseconds(600)).to_rfc3339();
    let set = tools
        .call(
            "set_routine",
            json!({"agent":"Inbox", "title":"Sort the inbox", "prompt":"sort what came in overnight", "once_at":soon, "target":"task"}),
        )
        .await
        .unwrap();
    assert_eq!((set["agent"]["id"].as_str(), set["target"].as_str(), set["enabled"].as_bool()), (Some("inbox"), Some("task"), Some(true)), "{set}");
    let id = set["id"].as_str().unwrap().to_owned();

    wait_for(
        || rig.ledger.prompts.lock().unwrap().iter().any(|prompt| prompt.contains("sort what came in overnight")),
        "the routine to fire by itself",
    )
    .await;
    let sent = rig.ledger.prompts.lock().unwrap().last().cloned().unwrap();
    assert!(sent.starts_with("Routine \u{201c}Sort the inbox\u{201d}\n\n"), "{sent}");
    // It ran as a task of the agent's, named after the routine, that nobody handed over.
    let chats = rig.core.workspace.read_chats().unwrap();
    let task = chats
        .iter()
        .find(|chat| chat.agent_id.as_deref() == Some("inbox") && chat.id != main)
        .expect("a task chat");
    assert_eq!(task.title.as_deref(), Some("Sort the inbox"));
    assert_eq!(task.task.as_ref().and_then(|task| task.assigned_by.clone()), None);

    // Having fired its one time, it is off and says when it ran.
    let listed = tools.call("list_routines", json!({"agent":"inbox"})).await.unwrap();
    let kept = &listed["routines"][0];
    assert_eq!((kept["id"].as_str(), kept["enabled"].as_bool()), (Some(id.as_str()), Some(false)), "{listed}");
    assert!(kept["lastRunAt"].is_string() && kept["nextRunAt"].is_null() && kept["lastError"].is_null(), "{listed}");

    // Changing it names only what changes; fired by hand it goes to the main chat.
    let changed = tools
        .call("set_routine", json!({"agent":"inbox", "id":id, "every_minutes":120, "target":"main", "enabled":true}))
        .await
        .unwrap();
    assert_eq!(changed["prompt"], "sort what came in overnight");
    assert_eq!(changed["schedule"], json!({"every_minutes": 120}));
    assert!(changed["nextRunAt"].is_string(), "{changed}");
    let before = rig.ledger.prompts.lock().unwrap().len();
    rpc.handle(methods::RUN_ROUTINE, json!({"agentId":"inbox", "id":id})).await.unwrap();
    wait_for(|| rig.ledger.prompts.lock().unwrap().len() > before, "the routine fired by hand").await;
    let told = rig.ledger.instructions.lock().unwrap().last().cloned().flatten().unwrap();
    assert!(told.contains("This is your main chat"), "{told}");

    // With no agent named and none this chat's own, everyone's are listed.
    let everyones = tools.call("list_routines", json!({})).await.unwrap();
    assert_eq!(everyones["routines"].as_array().unwrap().len(), 1, "{everyones}");

    let gone = tools.call("delete_routine", json!({"agent":"inbox", "id":id})).await.unwrap();
    assert_eq!(gone["deleted"], json!(id));
    let again = tools.call("delete_routine", json!({"agent":"inbox", "id":id})).await.unwrap_err();
    assert!(again.contains("has no routine"), "{again}");
    assert!(rig.core.routines.list().is_empty());
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn a_change_an_agent_asks_for_is_made_on_the_persons_yes_and_the_asking_chat_is_told() {
    use serde_json::json;
    use wavex_rpc::{RpcReply, RpcService, methods};

    let rig = rig(false);
    let rpc = rig.core.rpc_service();
    let config = json!({"harness":"mock","sandbox":"workspace-write","access":"full-access"});
    rpc.handle(methods::MUTATE, json!({"op":"saveAgent", "agentId":"ada", "agent":{"name":"Ada", "chief":true, "config":config}}))
        .await
        .unwrap();
    let tools = wavex_mcp::Tools::new(Arc::new(wavex_mcp::Wavex::with_client(
        wavex_rpc::memory_client(rig.core.rpc_service()),
        wavex_mcp::Origin::default(),
    )));
    wait_for(|| rig.core.workspace.watch_agents().borrow().agents.len() == 1, "the agent to be published").await;
    let main = rig.core.workspace.agent("ada").unwrap().main_chat_id.unwrap();
    let value = |reply: RpcReply| match reply {
        RpcReply::Value(value) => value,
        RpcReply::Stream(_) => panic!("a stream"),
    };

    // Asking makes a request and no agent; asking again is the same request.
    let ask = json!({"action":"create", "name":"Inbox", "role":"Sorts the mail", "instructions":"Read first.", "reason":"Mail keeps coming."});
    let asked = tools.call("request_agent_change", ask.clone()).await.unwrap();
    assert_eq!((asked["status"].as_str(), asked["agent"].as_str()), (Some("pending"), Some("Inbox")), "{asked}");
    assert_eq!(tools.call("request_agent_change", ask).await.unwrap()["request"], asked["request"]);
    assert_eq!(rig.core.workspace.watch_agents().borrow().agents.len(), 1);
    let same = tools.call("request_agent_change", json!({"action":"update", "agent":"ada", "name":"Ada"})).await.unwrap_err();
    assert!(same.contains("changes nothing"), "{same}");

    // A no leaves the roster as it was, and can't be taken back.
    let id = asked["request"].as_str().unwrap().to_owned();
    let declined = value(rpc.handle(methods::RESOLVE_AGENT_REQUEST, json!({"id":id, "approve":false})).await.unwrap());
    assert_eq!(declined["request"]["status"], "declined", "{declined}");
    let again = rpc.handle(methods::RESOLVE_AGENT_REQUEST, json!({"id":id, "approve":true})).await.err().unwrap();
    assert!(again.to_string().contains("already answered"), "{again}");
    assert_eq!(rig.core.workspace.watch_agents().borrow().agents.len(), 1);

    // Asked from the chief's own chat and approved: the agent exists as
    // asked, and that chat is told so in a turn of its own.
    let change = json!({"kind":"create", "patch":{"name":"Inbox", "role":"Sorts the mail", "instructions":"Read first."}});
    let request = value(
        rpc.handle(methods::REQUEST_AGENT_CHANGE, json!({"change":change, "chatId":main})).await.unwrap(),
    );
    assert_eq!(request["request"]["byAgentId"], "ada", "{request}");
    let id = request["request"]["id"].as_str().unwrap().to_owned();
    let approved = value(rpc.handle(methods::RESOLVE_AGENT_REQUEST, json!({"id":id, "approve":true})).await.unwrap());
    assert_eq!(approved["request"]["status"], "approved", "{approved}");
    let made = approved["request"]["agentId"].as_str().unwrap().to_owned();
    wait_for(|| rig.core.workspace.watch_agents().borrow().agents.len() == 2, "the new agent to be published").await;
    let inbox = rig.core.workspace.agent(&made).unwrap();
    assert_eq!((inbox.name.as_str(), inbox.role.as_deref(), inbox.instructions.as_str()), ("Inbox", Some("Sorts the mail"), "Read first."));
    assert!(!inbox.chief, "an agent that was asked for is never the chief");
    wait_for(
        || rig.ledger.prompts.lock().unwrap().iter().any(|prompt| prompt.contains("approved your request for a new agent, Inbox")),
        "the asking chat to be told",
    )
    .await;
    let told = rig.ledger.instructions.lock().unwrap().last().cloned().flatten().unwrap();
    assert!(told.contains("You are Ada") && told.contains("This is your main chat"), "{told}");

    // The requests are kept, answered, for the person's windows to show.
    let listed = value(rpc.handle(methods::LIST_AGENT_REQUESTS, json!({})).await.unwrap());
    let states: Vec<&str> = listed["requests"].as_array().unwrap().iter().filter_map(|r| r["status"].as_str()).collect();
    assert_eq!(states, ["declined", "approved"], "{listed}");
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn personal_sandbox_without_a_local_record_never_replaces_an_assigned_machine() {
    use wavex_engine::sandbox::{FakeEdge, FakeProvider, Sandboxes};
    let rig = rig(false);
    let ws = &rig.core.workspace;
    let edge = Arc::new(FakeEdge::default());
    let provider = Arc::new(FakeProvider::default());
    let open = |root: &std::path::Path| Sandboxes::open(root, rig._dir.path(), ws.device_id(), provider.clone(), edge.clone());
    let first = tempfile::tempdir().unwrap();
    ws.save_agent("boxed", &serde_json::json!({"name":"Boxed","place":"sandbox"})).unwrap();
    open(first.path()).reconcile(ws, &ws.read_agents(), true).await;
    let assigned = ws.agent("boxed").unwrap();
    assert!(assigned.run_device_id.is_some());
    let empty = tempfile::tempdir().unwrap();
    open(empty.path()).reconcile(ws, &ws.read_agents(), true).await;
    assert_eq!(edge.issued.lock().unwrap().len(), 1);
    assert_eq!(ws.agent("boxed").unwrap(), assigned);
    assert_eq!(ws.chat(assigned.main_chat_id.as_deref().unwrap()).unwrap().unwrap().device_id, assigned.run_device());
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn an_agent_placed_in_a_sandbox_gets_a_machine_of_its_own_that_goes_when_the_agent_does() {
    use serde_json::json;
    use wavex_engine::sandbox::{FakeEdge, FakeProvider, SandboxAction, Sandboxes};
    use wavex_proto::SandboxState;
    use wavex_rpc::{RpcService, methods};

    let rig = rig(false);
    let rpc = rig.core.rpc_service();
    let workspace = &rig.core.workspace;
    let here = workspace.device_id().to_owned();
    let (provider, edge) = (Arc::new(FakeProvider::default()), Arc::new(FakeEdge::default()));
    let sandboxes = Sandboxes::open(rig._dir.path(), rig._dir.path(), &here, provider.clone(), edge.clone());
    let config = json!({"harness":"mock","sandbox":"workspace-write","access":"full-access"});
    for (id, place) in [("desk", "host"), ("boxed", "sandbox")] {
        let agent = json!({"name":id, "place":place, "config":config});
        rpc.handle(methods::MUTATE, json!({"op":"saveAgent", "agentId":id, "agent":agent})).await.unwrap();
    }
    wait_for(|| workspace.watch_agents().borrow().agents.len() == 2, "the agents to be published").await;
    // Until it has a machine, an agent in a sandbox has nowhere to run.
    assert!(workspace.agent("boxed").unwrap().main_chat_id.is_none());
    assert!(workspace.agent("desk").unwrap().main_chat_id.is_some());

    // A computer that can't run one makes none, and says why.
    *provider.unavailable.lock().unwrap() = Some("Turn on virtualization".into());
    sandboxes.reconcile(workspace, &workspace.read_agents(), true).await;
    assert!(sandboxes.list().is_empty());
    assert_eq!(sandboxes.watch().borrow().unavailable.as_deref(), Some("Turn on virtualization"));
    *provider.unavailable.lock().unwrap() = None;

    // The edge can't be reached: it failed, nothing is left behind, and it
    // is the person's to try again.
    *edge.down.lock().unwrap() = Some("Couldn't reach Wavex's servers".into());
    sandboxes.reconcile(workspace, &workspace.read_agents(), true).await;
    let failed = sandboxes.list();
    assert_eq!((failed.len(), failed[0].state), (1, SandboxState::Failed), "{failed:?}");
    assert_eq!(failed[0].error.as_deref(), Some("Couldn't reach Wavex's servers"));
    assert_eq!(sandboxes.watch().borrow().unavailable, None);
    assert!(provider.machines.lock().unwrap().is_empty());
    sandboxes.reconcile(workspace, &workspace.read_agents(), true).await;
    assert_eq!(sandboxes.list(), failed, "a failed one isn't made again by itself");
    *edge.down.lock().unwrap() = None;

    // Tried again it is a new machine, under this computer, for that agent.
    let made = sandboxes.act(workspace, &failed[0].device_id, SandboxAction::Retry).await.unwrap();
    assert!(made.device_id.starts_with("sbx-") && made.device_id != failed[0].device_id, "{made:?}");
    assert_eq!((made.state, made.agent_id.as_deref()), (SandboxState::Running, Some("boxed")));
    assert_eq!(*edge.issued.lock().unwrap(), [(made.device_id.clone(), here.clone(), "boxed".to_owned())]);
    assert_eq!(*edge.revoked.lock().unwrap(), [failed[0].device_id.clone()]);
    assert_eq!(sandboxes.list(), [made.clone()], "the agent that runs here has none");
    // Its folder stays on this computer and is handed to the machine.
    assert_eq!(
        provider.folders.lock().unwrap().get(&made.device_id),
        Some(&rig._dir.path().join("agents").join("boxed"))
    );
    // The agent runs there now, and its main chat is hosted there.
    let boxed = workspace.agent("boxed").unwrap();
    assert_eq!(boxed.run_device_id.as_deref(), Some(made.device_id.as_str()));
    let main = workspace.chat(boxed.main_chat_id.as_deref().unwrap()).unwrap().unwrap();
    assert_eq!(main.device_id, made.device_id);
    // Once it has one, nothing more is made.
    sandboxes.reconcile(workspace, &workspace.read_agents(), true).await;
    assert_eq!(sandboxes.list(), [made.clone()]);

    // The person stops and starts it; only the person does.
    let running = |id: &str| provider.machines.lock().unwrap().get(id).copied();
    let stopped = sandboxes.act(workspace, &made.device_id, SandboxAction::Stop).await.unwrap();
    assert_eq!((stopped.state, running(&made.device_id)), (SandboxState::Stopped, Some(false)));
    let started = sandboxes.act(workspace, &made.device_id, SandboxAction::Start).await.unwrap();
    assert_eq!((started.state, running(&made.device_id)), (SandboxState::Running, Some(true)));
    let unknown = sandboxes.act(workspace, "sbx-none", SandboxAction::Stop).await.unwrap_err();
    assert!(unknown.contains("no such sandbox"), "{unknown}");

    // An archived agent's machine rests, and can't be started until it is back.
    rpc.handle(methods::MUTATE, json!({"op":"setAgentArchived", "agentId":"boxed", "archived":true})).await.unwrap();
    sandboxes.reconcile(workspace, &workspace.read_agents(), true).await;
    assert_eq!((sandboxes.list()[0].state, running(&made.device_id)), (SandboxState::Stopped, Some(false)));
    let resting = sandboxes.act(workspace, &made.device_id, SandboxAction::Start).await.unwrap_err();
    assert!(resting.contains("is archived"), "{resting}");

    // A registry that hasn't said who there is takes nothing down; an agent
    // that is gone takes its machine, what let it in, and its device row
    // with it. Until then the row is not the person's to remove by hand.
    sandboxes.reconcile(workspace, &[], false).await;
    assert_eq!(sandboxes.list().len(), 1);
    workspace.upsert_device_row(&wavex_proto::Device {
        id: made.device_id.clone(),
        name: "Boxed's sandbox".into(),
        platform: "linux".into(),
        last_seen_at: None,
        created_at: None,
        version: None,
        cursor_sdk_version: None,
        capabilities: Vec::new(),
        placement: Default::default(),
    });
    assert!(workspace.read_devices().unwrap().iter().any(|device| device.id == made.device_id));
    let by_hand = rpc.handle(methods::MUTATE, json!({"op":"removeDevice", "deviceId":made.device_id})).await.err().unwrap();
    assert!(by_hand.to_string().contains("sandbox_device"), "{by_hand}");
    rpc.handle(methods::MUTATE, json!({"op":"deleteAgent", "agentId":"boxed"})).await.unwrap();
    sandboxes.reconcile(workspace, &workspace.read_agents(), true).await;
    assert!(sandboxes.list().is_empty() && provider.machines.lock().unwrap().is_empty());
    assert_eq!(edge.revoked.lock().unwrap().last(), Some(&made.device_id));
    assert!(workspace.read_devices().unwrap().iter().all(|device| device.id != made.device_id));
    // What was kept is what a restart finds.
    let again = Sandboxes::open(rig._dir.path(), rig._dir.path(), &here, provider.clone(), edge.clone());
    assert!(again.list().is_empty());

    // Over RPC: this computer's own keeper has no provider, and says so.
    let listed = match rpc.handle(methods::LIST_SANDBOXES, json!({})).await.unwrap() {
        wavex_rpc::RpcReply::Value(value) => value,
        wavex_rpc::RpcReply::Stream(_) => panic!("a stream"),
    };
    assert!(listed["unavailable"].as_str().is_some_and(|why| why.contains("can't run sandboxes")), "{listed}");
    let refused = rpc.handle(methods::SANDBOX_ACTION, json!({"deviceId":"sbx-none", "action":"start"})).await.err().unwrap();
    assert!(refused.to_string().contains("no such sandbox"), "{refused}");
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn a_new_agent_nobody_placed_goes_to_the_computer_the_person_prefers() {
    use serde_json::json;
    use wavex_proto::DevicePlacement;
    use wavex_rpc::{RpcService, methods};

    let rig = rig(false);
    let rpc = rig.core.rpc_service();
    let workspace = &rig.core.workspace;
    let here = workspace.device_id().to_owned();
    let row = |id: &str, platform: &str| wavex_proto::Device {
        id: id.into(),
        name: id.into(),
        platform: platform.into(),
        last_seen_at: Some(chrono::Utc::now()),
        created_at: None,
        version: None,
        cursor_sdk_version: None,
        capabilities: vec![wavex_proto::capabilities::AGENTS_V1.to_owned()],
        placement: Default::default(),
    };
    if workspace.read_devices().unwrap().iter().all(|device| device.id != here) {
        workspace.upsert_device_row(&row(&here, "linux"));
    }
    workspace.upsert_device_row(&row("box", "linux"));
    workspace.upsert_device_row(&row("phone", "ios"));
    let config = json!({"harness":"mock","sandbox":"workspace-write","access":"full-access"});
    let make = |id: &'static str, home: Option<&str>| {
        let mut agent = json!({"name":id, "config":config});
        if let Some(home) = home {
            agent["homeDeviceId"] = json!(home);
        }
        rpc.handle(methods::MUTATE, json!({"op":"saveAgent", "agentId":id, "agent":agent}))
    };
    let place = |device: &str, placement: &str| {
        rpc.handle(methods::MUTATE, json!({"op":"setDevicePlacement", "deviceId":device, "placement":placement}))
    };
    let home = |id: &str| workspace.agent(id).unwrap().home_device_id;
    let placed = |id: &str| workspace.read_devices().unwrap().into_iter().find(|device| device.id == id).unwrap().placement;

    // Nothing said of any computer: where it was asked for.
    make("one", None).await.unwrap();
    assert_eq!(home("one"), here);

    // A preferred computer takes the next one, its main chat with it; a home that is named is the home.
    place("box", "preferred").await.unwrap();
    assert_eq!(placed("box"), DevicePlacement::Preferred);
    make("two", None).await.unwrap();
    assert_eq!(home("two"), "box");
    let main = workspace.agent("two").unwrap().main_chat_id.unwrap();
    assert_eq!(workspace.chat(&main).unwrap().unwrap().device_id, "box");
    make("three", Some(&here)).await.unwrap();
    assert_eq!(home("three"), here);

    // The device writes its own row again and the person's word on it stays.
    workspace.upsert_device_row(&row("box", "linux"));
    assert_eq!(placed("box"), DevicePlacement::Preferred);

    // A rarely used one is passed over while another can take it.
    place("box", "rare").await.unwrap();
    make("four", None).await.unwrap();
    assert_eq!(home("four"), here);

    // With every computer the person's to place on, nothing is placed for them: they name it.
    place("box", "manual").await.unwrap();
    place(&here, "manual").await.unwrap();
    let nowhere = make("five", None).await.err().unwrap();
    assert!(nowhere.to_string().contains("only when the person places it there"), "{nowhere}");
    assert!(workspace.agent("five").is_none());
    make("five", Some("box")).await.unwrap();
    assert_eq!(home("five"), "box");
    // One that exists is changed as before, wherever it lives.
    rpc.handle(methods::MUTATE, json!({"op":"saveAgent", "agentId":"one", "agent":{"role":"Reader"}})).await.unwrap();
    assert_eq!((home("one"), workspace.agent("one").unwrap().role.as_deref()), (here.clone(), Some("Reader")));

    // Back to normal, and what isn't a way to place, or a computer, is refused.
    place(&here, "normal").await.unwrap();
    assert_eq!(placed(&here), DevicePlacement::Normal);
    for (device, placement, why) in
        [("box", "sometimes", "placement"), ("phone", "preferred", "not_a_computer"), ("nope", "rare", "unknown_device")]
    {
        let refused = place(device, placement).await.err().unwrap();
        assert!(refused.to_string().contains(why), "{device} {placement}: {refused}");
    }
    assert_eq!(placed("phone"), DevicePlacement::Normal);
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn an_agent_says_with_a_tool_that_its_chat_needs_the_person_and_takes_it_back() {
    use serde_json::json;
    use wavex_rpc::{RpcService, methods};

    let rig = rig(false);
    let rpc = rig.core.rpc_service();
    let config = json!({"harness":"mock","sandbox":"workspace-write","access":"full-access"});
    rpc.handle(methods::MUTATE, json!({"op":"saveAgent", "agentId":"ada", "agent":{"name":"Ada", "config":config}}))
        .await
        .unwrap();
    wait_for(|| rig.core.workspace.watch_agents().borrow().agents.len() == 1, "the agent to be published").await;
    let main = rig.core.workspace.agent("ada").unwrap().main_chat_id.unwrap();
    let tools_of = |chat: Option<String>| {
        wavex_mcp::Tools::new(Arc::new(wavex_mcp::Wavex::with_client(
            wavex_rpc::memory_client(rig.core.rpc_service()),
            wavex_mcp::Origin { chat_id: chat, ..Default::default() },
        )))
    };
    let needs = || rig.core.workspace.chat(&main).unwrap().unwrap().task.and_then(|task| task.needs);

    // It speaks for the chat it is called from, and says something.
    let nowhere = tools_of(None).call("needs_you", json!({"text":"Pick a date"})).await.unwrap_err();
    assert!(nowhere.contains("the chat it is called from"), "{nowhere}");
    let tools = tools_of(Some(main.clone()));
    let empty = tools.call("needs_you", json!({"text":"  "})).await.unwrap_err();
    assert!(empty.contains("what you need from the person"), "{empty}");

    let said = tools.call("needs_you", json!({"text":"Pick a date for the launch:\n the 3rd or the 5th?"})).await.unwrap();
    assert_eq!(said["shown"], "Pick a date for the launch: the 3rd or the 5th?", "{said}");
    wait_for(|| needs().is_some(), "the line to be kept on the chat").await;
    assert_eq!(needs().as_deref(), Some("Pick a date for the launch: the 3rd or the 5th?"));
    // A new line replaces the old one.
    let again = tools.call("needs_you", json!({"text":"Still: which date?"})).await.unwrap();
    assert_eq!(again["shown"], "Still: which date?");
    let taken = tools.call("needs_you", json!({"done":true})).await.unwrap();
    assert!(taken["shown"].is_null(), "{taken}");
    assert_eq!(needs(), None);
    rig.core.sessions.shutdown().await;
}

/// The person archives an agent's main chat and the agent carries on in a
/// new one: the old chat stays the agent's, archived, to be read; the new
/// one begins with a note that points to it and to the folder's memory,
/// copies nothing of it, and is where its routines and its runs go now.
/// Only the person asks it, from any of their own devices.
#[tokio::test]
async fn an_agents_main_chat_is_archived_and_carried_on_in_a_new_one_on_the_persons_word() {
    use serde_json::json;
    use wavex_rpc::{Caller, RpcError, RpcReply, RpcService, methods, with_caller};

    let rig = rig(false);
    let rpc = rig.core.rpc_service();
    let config = json!({"harness":"mock","sandbox":"workspace-write","access":"full-access"});
    rpc.handle(methods::MUTATE, json!({"op":"saveAgent", "agentId":"inbox", "agent":{"name":"Inbox", "config":config}}))
        .await
        .unwrap();
    wait_for(|| rig.core.workspace.watch_agents().borrow().agents.len() == 1, "the agent to be published").await;
    let old = rig.core.workspace.agent("inbox").unwrap().main_chat_id.unwrap();
    let asked = json!({"agentId":"inbox"});
    let refused = |reply: Result<RpcReply, RpcError>| match reply {
        Err(RpcError::Failed(said)) => said,
        other => panic!("expected a refusal, got {:?}", other.map(|_| ())),
    };

    // Not the agent's, not a machine's.
    let by_agent = refused(with_caller(Caller::Agent { chat: Some(old.clone()) }, rpc.handle(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT, asked.clone())).await);
    assert!(by_agent.contains("Only the person"), "{by_agent}");
    let machine = Caller::Peer { device: Some("cloud-1".into()), user: Some("user_1".into()), runner: true };
    let by_machine = refused(with_caller(machine, rpc.handle(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT, asked.clone())).await);
    assert!(by_machine.contains("Only the person asks"), "{by_machine}");
    assert_eq!(rig.core.workspace.agent("inbox").unwrap().main_chat_id.as_deref(), Some(old.as_str()));

    // The person, from their phone.
    let phone = Caller::Peer { device: Some("phone".into()), user: Some("user_1".into()), runner: false };
    let Ok(RpcReply::Value(done)) = with_caller(phone, rpc.handle(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT, asked.clone())).await
    else {
        panic!("the person's call is answered");
    };
    let new = done["mainChatId"].as_str().unwrap().to_owned();
    assert_ne!(new, old);
    assert_eq!(done["previousChatId"], json!(old));
    assert_eq!(done["agent"]["mainChatId"], json!(new), "{done}");
    let agent = rig.core.workspace.agent("inbox").unwrap();
    assert_eq!(agent.main_chat_id.as_deref(), Some(new.as_str()));
    let before = rig.core.workspace.chat(&old).unwrap().unwrap();
    assert!(before.archived && before.agent_id.as_deref() == Some("inbox"), "{before:?}");
    let now = rig.core.workspace.chat(&new).unwrap().unwrap();
    assert!(!now.archived && now.agent_id.as_deref() == Some("inbox") && now.title.as_deref() == Some("Inbox"), "{now:?}");
    assert_eq!(now.cwd, before.cwd, "the same folder, and its memory with it");

    // The new chat begins with the note, and nothing else of the old one.
    let entries = rig.core.doc_host.open(&new).unwrap().doc().read_entries().unwrap();
    assert_eq!(entries.len(), 1, "{entries:?}");
    let note = format!("{:?}", entries[0]);
    assert!(note.contains(&old) && note.contains("\u{201c}Inbox\u{201d}") && note.contains("memory of its folder"), "{note}");

    // Its runs are told so, and a routine for its main chat goes to the new one.
    let routine = rpc
        .handle(
            methods::SAVE_ROUTINE,
            json!({"routine":{"agentId":"inbox", "title":"Sort", "prompt":"sort the inbox", "schedule":{"kind":"every","minutes":120}, "target":"main"}}),
        )
        .await
        .unwrap();
    let RpcReply::Value(routine) = routine else { panic!("a routine") };
    let id = routine["routine"]["id"].as_str().unwrap().to_owned();
    let prompts = rig.ledger.prompts.lock().unwrap().len();
    rpc.handle(methods::RUN_ROUTINE, json!({"agentId":"inbox", "id":id})).await.unwrap();
    wait_for(|| rig.ledger.prompts.lock().unwrap().len() > prompts, "the routine fired into the main chat").await;
    let told = rig.ledger.instructions.lock().unwrap().last().cloned().flatten().unwrap();
    assert!(told.contains("This is your main chat") && told.contains("## Where this chat comes from") && told.contains(&old), "{told}");
    let ran = rig.core.doc_host.open(&new).unwrap().doc().read_entries().unwrap();
    assert!(format!("{ran:?}").contains("sort the inbox"), "the routine ran in the new main chat");

    // Asked again, the new chat is archived in turn: a chat is no agent's
    // main chat twice.
    let Ok(RpcReply::Value(again)) = rpc.handle(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT, asked.clone()).await else {
        panic!("asked again");
    };
    assert_eq!(again["previousChatId"], json!(new));
    assert!(rig.core.workspace.chat(&new).unwrap().unwrap().archived);
    // An agent put away carries on in nothing new.
    rpc.handle(methods::MUTATE, json!({"op":"setAgentArchived", "agentId":"inbox", "archived":true})).await.unwrap();
    let shelved = refused(rpc.handle(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT, asked).await);
    assert!(shelved.contains("is archived"), "{shelved}");
    rig.core.sessions.shutdown().await;
}

/// While a turn runs in the agent's main chat, it is neither archived nor
/// carried on: the person is told to wait or stop the turn, and nothing is
/// stopped or dropped for them. Once the turn is stopped, it goes.
#[tokio::test]
async fn a_main_chat_with_a_turn_running_is_not_archived_and_carried_on() {
    use serde_json::json;
    use wavex_rpc::{RpcError, RpcReply, RpcService, methods};

    let rig = rig(false);
    let rpc = rig.core.rpc_service();
    let config = json!({"harness":"mock","sandbox":"workspace-write","access":"full-access"});
    rpc.handle(methods::MUTATE, json!({"op":"saveAgent", "agentId":"inbox", "agent":{"name":"Inbox", "config":config}}))
        .await
        .unwrap();
    wait_for(|| rig.core.workspace.watch_agents().borrow().agents.len() == 1, "the agent to be published").await;
    let main = rig.core.workspace.agent("inbox").unwrap().main_chat_id.unwrap();
    rpc.handle(methods::QUEUE_MESSAGE, json!({"chatId": main, "text": "hold on to this"})).await.unwrap();
    wait_for(|| rig.core.sessions.turn_in_flight(&main), "the turn to run").await;

    let asked = json!({"agentId":"inbox"});
    let said = match rpc.handle(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT, asked.clone()).await {
        Err(RpcError::Failed(said)) => said,
        other => panic!("expected a refusal, got {:?}", other.map(|_| ())),
    };
    assert!(said.contains("still working") && said.contains("stop"), "{said}");
    assert_eq!(rig.core.workspace.agent("inbox").unwrap().main_chat_id.as_deref(), Some(main.as_str()));
    assert!(!rig.core.workspace.chat(&main).unwrap().unwrap().archived);
    assert!(rig.core.sessions.turn_in_flight(&main), "the turn was stopped for the person");
    assert_eq!(rig.ledger.kills.load(Ordering::SeqCst), 0);

    // Stopped by the person: now it goes.
    let _ = rig.core.sessions.interrupt(&main).await;
    wait_for(|| !rig.core.sessions.turn_in_flight(&main), "the turn to stop").await;
    let Ok(RpcReply::Value(done)) = rpc.handle(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT, asked).await else {
        panic!("the call after the stop is answered");
    };
    assert_eq!(done["previousChatId"], json!(main));
    rig.core.sessions.shutdown().await;
}

/// A question of the agent's that waits for the person holds its main chat
/// too, and is said as such: the person answers it or stops the turn first.
/// Nothing is answered or stopped for them.
#[tokio::test]
async fn a_main_chat_with_a_question_open_is_not_archived_and_carried_on() {
    use serde_json::json;
    use wavex_rpc::{RpcError, RpcReply, RpcService, methods};

    let rig = rig(false);
    let rpc = rig.core.rpc_service();
    let config = json!({"harness":"mock","sandbox":"workspace-write","access":"full-access"});
    rpc.handle(methods::MUTATE, json!({"op":"saveAgent", "agentId":"inbox", "agent":{"name":"Inbox", "config":config}}))
        .await
        .unwrap();
    wait_for(|| rig.core.workspace.watch_agents().borrow().agents.len() == 1, "the agent to be published").await;
    let main = rig.core.workspace.agent("inbox").unwrap().main_chat_id.unwrap();
    rpc.handle(methods::QUEUE_MESSAGE, json!({"chatId": main, "text": "ask me, then hold on"})).await.unwrap();
    wait_for(|| rig.core.sessions.turn_in_flight(&main), "the turn to run").await;

    let asked = json!({"agentId":"inbox"});
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let said = loop {
        let said = match rpc.handle(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT, asked.clone()).await {
            Err(RpcError::Failed(said)) => said,
            other => panic!("expected a refusal, got {:?}", other.map(|_| ())),
        };
        if said.contains("waiting for your answer") || tokio::time::Instant::now() > deadline {
            break said;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert!(said.contains("waiting for your answer") && said.contains("Answer it or stop the turn"), "{said}");
    assert_eq!(rig.core.workspace.agent("inbox").unwrap().main_chat_id.as_deref(), Some(main.as_str()));
    assert!(!rig.core.workspace.chat(&main).unwrap().unwrap().archived);
    assert!(rig.core.sessions.turn_in_flight(&main), "the turn was stopped for the person");

    // Stopped by the person: the question goes with the turn, and so does the chat.
    let _ = rig.core.sessions.interrupt(&main).await;
    wait_for(|| !rig.core.sessions.turn_in_flight(&main), "the turn to stop").await;
    let Ok(RpcReply::Value(done)) = rpc.handle(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT, asked).await else {
        panic!("the call after the stop is answered");
    };
    assert_eq!(done["previousChatId"], json!(main));
    rig.core.sessions.shutdown().await;
}

/// A message still waiting in the main chat's queue holds it too: the
/// person's Stop keeps what waits, and the chat is archived only once they
/// take it out (or it is answered). Nothing is dropped for them.
#[tokio::test]
async fn a_main_chat_with_messages_waiting_is_not_archived_and_carried_on() {
    use serde_json::json;
    use wavex_doc::SessionCommandPayload;
    use wavex_rpc::{RpcError, RpcReply, RpcService, methods};

    let rig = rig(false);
    let rpc = rig.core.rpc_service();
    let config = json!({"harness":"mock","sandbox":"workspace-write","access":"full-access"});
    rpc.handle(methods::MUTATE, json!({"op":"saveAgent", "agentId":"inbox", "agent":{"name":"Inbox", "config":config}}))
        .await
        .unwrap();
    wait_for(|| rig.core.workspace.watch_agents().borrow().agents.len() == 1, "the agent to be published").await;
    let main = rig.core.workspace.agent("inbox").unwrap().main_chat_id.unwrap();
    rpc.handle(methods::QUEUE_MESSAGE, json!({"chatId": main, "text": "hold on to this"})).await.unwrap();
    wait_for(|| rig.core.sessions.turn_in_flight(&main), "the turn to run").await;
    rpc.handle(methods::QUEUE_MESSAGE, json!({"chatId": main, "text": "and then this"})).await.unwrap();
    let queue = || rig.core.doc_host.open(&main).unwrap().doc().read_queue().unwrap();
    wait_for(|| queue().len() == 1, "the second message to wait").await;
    // The person stops the turn; what waits is held, not sent.
    rig.core.doc_host.queue_command(&main, SessionCommandPayload::Interrupt {}).unwrap();
    wait_for(|| !rig.core.sessions.turn_in_flight(&main), "the turn to stop").await;
    assert_eq!(queue().len(), 1, "the Stop holds what waits");

    let asked = json!({"agentId":"inbox"});
    let said = match rpc.handle(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT, asked.clone()).await {
        Err(RpcError::Failed(said)) => said,
        other => panic!("expected a refusal, got {:?}", other.map(|_| ())),
    };
    assert!(said.contains("still waiting") && said.contains("queue"), "{said}");
    assert_eq!(queue().len(), 1, "nothing was dropped for the person");
    assert!(!rig.core.workspace.chat(&main).unwrap().unwrap().archived);

    let id = queue()[0].id.clone();
    rpc.handle(methods::REMOVE_QUEUED_MESSAGE, json!({"chatId": main, "id": id})).await.unwrap();
    let Ok(RpcReply::Value(done)) = rpc.handle(methods::ARCHIVE_AND_CONTINUE_MAIN_CHAT, asked).await else {
        panic!("the call with nothing waiting is answered");
    };
    assert_eq!(done["previousChatId"], json!(main));
    rig.core.sessions.shutdown().await;
}
