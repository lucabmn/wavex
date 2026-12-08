// The voice agent: a spoken call with Codex's realtime model, which works across chats through the host engine's "Voice session" chat (crates/engine rpc/voice_chat.rs). This computer owns the audio, as a phone does (crates/mobile client_ffi/voice.rs): the installed Codex's helper opens the microphone and speaker (crates/voice-media), the engine negotiates (crates/voice-session), over a connection of the call's own so its heartbeat never waits on the window. ui/screens/shell/voice.luau draws it.
use async_trait::async_trait;
use futures::{StreamExt, stream::BoxStream};
use serde_json::{Value as Json, json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc as std_mpsc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;
use wavex_orb::{OrbAnimator, OrbSize, OrbState, engine::Frame};
use wavex_proto::voice::{
    VoiceEvent, VoicePhase, VoiceRejection, VoiceRole, VoiceWork,
    remote::{self as wire, methods},
};
use wavex_voice_session::{VoiceControlTransport, VoiceMediaEndpoint, VoiceView};
use zgx_desktop::WindowContext;
use zgx_script::{ScriptHost, Value};

use crate::engine::{self, rpc};
use crate::plugins::{json_value, value_json};

static SOUND_START: &[u8] = include_bytes!("../../../assets/sounds/voice-start.wav");
static SOUND_END: &[u8] = include_bytes!("../../../assets/sounds/voice-end.wav");

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("wavex-voice-call")
            .enable_all()
            .build()
            .expect("the voice call runtime")
    })
}

enum Slot {
    Call(oneshot::Sender<Result<Json, String>>),
    Stream {
        ready: Option<oneshot::Sender<Result<(), String>>>,
        items: mpsc::Sender<Json>,
    },
}
type Slots = Arc<Mutex<HashMap<u64, Slot>>>;

struct Link {
    out: Mutex<std_mpsc::Sender<String>>,
    slots: Slots,
    next: AtomicU64,
    closed: Arc<AtomicBool>,
}

fn route(slots: &Slots, mut frame: Json) {
    let Some(id) = frame.get("id").and_then(Json::as_u64) else {
        return;
    };
    let mut slots = slots.lock().unwrap();
    if let Some(error) = frame.get("err") {
        let message = error.as_str().unwrap_or("error").to_owned();
        match slots.remove(&id) {
            Some(Slot::Call(reply)) => drop(reply.send(Err(message))),
            Some(Slot::Stream {
                ready: Some(ready), ..
            }) => drop(ready.send(Err(message))),
            _ => {}
        }
    } else if frame.get("ok").is_some() {
        match slots.get_mut(&id) {
            Some(Slot::Call(_)) => {
                if let Some(Slot::Call(reply)) = slots.remove(&id) {
                    let _ = reply.send(Ok(frame["ok"].take()));
                }
            }
            Some(Slot::Stream { ready, .. }) => {
                if let Some(ready) = ready.take() {
                    let _ = ready.send(Ok(()));
                }
            }
            None => {}
        }
    } else if let Some(item) = frame.get_mut("item").map(Json::take) {
        let full = match slots.get_mut(&id) {
            Some(Slot::Stream { ready, items }) => {
                if let Some(ready) = ready.take() {
                    let _ = ready.send(Ok(()));
                }
                items.try_send(item).is_err()
            }
            _ => false,
        };
        if full {
            slots.remove(&id);
        }
    } else if frame.get("done").is_some()
        && let Some(Slot::Stream {
            ready: Some(ready), ..
        }) = slots.remove(&id)
    {
        let _ = ready.send(Ok(()));
    }
}

fn serve(mut socket: rpc::Socket, out: std_mpsc::Receiver<String>, slots: &Slots) {
    let _ = socket
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(15)));
    loop {
        loop {
            match out.try_recv() {
                Ok(text) => match socket.write(tungstenite::Message::text(text)) {
                    Ok(()) => {}
                    Err(error) if rpc::would_block(&error) => {}
                    Err(_) => return,
                },
                Err(std_mpsc::TryRecvError::Empty) => break,
                Err(std_mpsc::TryRecvError::Disconnected) => {
                    let _ = socket.close(None);
                    let _ = socket.flush();
                    return;
                }
            }
        }
        match socket.flush() {
            Ok(()) => {}
            Err(error) if rpc::would_block(&error) => {}
            Err(_) => return,
        }
        match socket.read() {
            Ok(tungstenite::Message::Text(text)) => {
                for line in text.as_str().lines().filter(|l| !l.trim().is_empty()) {
                    if let Ok(frame) = serde_json::from_str(line) {
                        route(slots, frame);
                    }
                }
            }
            Ok(tungstenite::Message::Close(_)) => return,
            Ok(_) => {}
            Err(error) if rpc::would_block(&error) => {}
            Err(_) => return,
        }
    }
}

impl Link {
    fn open(port: u16, token: Option<String>) -> Arc<Self> {
        let (out, queued) = std_mpsc::channel();
        let slots = Slots::default();
        let closed = Arc::new(AtomicBool::new(false));
        let (thread_slots, thread_closed) = (slots.clone(), closed.clone());
        let spawned = std::thread::Builder::new()
            .name("wavex-voice-ipc".into())
            .spawn(move || {
                if let Ok(socket) = rpc::dial(port, token.as_deref()) {
                    serve(socket, queued, &thread_slots);
                }
                thread_closed.store(true, Ordering::Release);
                thread_slots.lock().unwrap().clear();
            });
        if spawned.is_err() {
            closed.store(true, Ordering::Release);
        }
        Arc::new(Self {
            out: Mutex::new(out),
            slots,
            next: AtomicU64::new(1),
            closed,
        })
    }

    fn post(&self, frame: Json) -> bool {
        self.out.lock().unwrap().send(frame.to_string()).is_ok()
    }

    fn send(&self, method: &str, params: Json, slot: Slot) -> Result<u64, VoiceRejection> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        {
            let mut slots = self.slots.lock().unwrap();
            if self.closed.load(Ordering::Acquire) {
                return Err(VoiceRejection::RemoteHost);
            }
            slots.insert(id, slot);
        }
        if !self.post(json!({ "id": id, "method": method, "params": params })) {
            self.slots.lock().unwrap().remove(&id);
            return Err(VoiceRejection::RemoteHost);
        }
        Ok(id)
    }

    async fn ask(&self, method: &str, params: Json, seconds: u64) -> Result<Json, VoiceRejection> {
        let (reply, answer) = oneshot::channel();
        let id = self.send(method, params, Slot::Call(reply))?;
        match tokio::time::timeout(Duration::from_secs(seconds), answer).await {
            Ok(Ok(Ok(value))) => Ok(value),
            Ok(Ok(Err(message))) => Err(rejection(&message)),
            Ok(Err(_)) => Err(VoiceRejection::RemoteHost),
            Err(_) => {
                self.slots.lock().unwrap().remove(&id);
                Err(VoiceRejection::Protocol)
            }
        }
    }
}

fn rejection(message: &str) -> VoiceRejection {
    wavex_voice_session::named_rejection(message).unwrap_or(
        if message.starts_with("unknown method") {
            VoiceRejection::Unsupported
        } else if message.contains("cannot reach device") || message.contains("offline") {
            VoiceRejection::RemoteHost
        } else {
            VoiceRejection::Protocol
        },
    )
}

struct Owned {
    link: Arc<Link>,
    id: u64,
    items: mpsc::Receiver<Json>,
}
impl Drop for Owned {
    fn drop(&mut self) {
        if self.link.slots.lock().unwrap().remove(&self.id).is_some() {
            self.link.post(json!({ "id": self.id, "cancel": true }));
        }
    }
}

struct Control {
    link: Arc<Link>,
    host: String,
}
#[async_trait]
impl VoiceControlTransport for Control {
    async fn call(&self, method: &str, payload: Json, seconds: u64) -> Result<Json, VoiceRejection> {
        let params = json!({ "targetDeviceId": self.host, "payload": payload });
        self.link.ask(method, params, seconds).await
    }
    async fn own(
        &self,
        lease: &wire::Lease,
    ) -> Result<BoxStream<'static, Result<VoiceEvent, VoiceRejection>>, VoiceRejection> {
        let (ready, readied) = oneshot::channel();
        let (items, heard) = mpsc::channel(256);
        let params = json!({ "targetDeviceId": self.host, "payload": lease });
        let slot = Slot::Stream {
            ready: Some(ready),
            items,
        };
        let id = self.link.send(methods::OWN_VOICE_V2, params, slot)?;
        let owned = Owned {
            link: self.link.clone(),
            id,
            items: heard,
        };
        match tokio::time::timeout(Duration::from_secs(8), readied).await {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(message))) => return Err(rejection(&message)),
            Ok(Err(_)) => return Err(VoiceRejection::RemoteHost),
            Err(_) => return Err(VoiceRejection::Protocol),
        }
        Ok(futures::stream::unfold(owned, |mut owned| async move {
            let item = owned.items.recv().await?;
            let event = serde_json::from_value(item).map_err(|_| VoiceRejection::Protocol);
            Some((event, owned))
        })
        .boxed())
    }
}

fn codex_on_path() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("CODEX_EXECUTABLE").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(named));
    }
    let name = if cfg!(windows) { "codex.exe" } else { "codex" };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

async fn media(link: &Link) -> Result<wavex_voice_media::DesktopMedia, VoiceRejection> {
    if std::env::var_os("WAVEX_VOICE_MEDIA_DIR").is_some() {
        return wavex_voice_media::DesktopMedia::for_codex(None);
    }
    let codex = match link.ask(methods::VOICE_CLIENT_CODEX_V2, json!({}), 30).await {
        Ok(answer) => answer["executable"].as_str().map(PathBuf::from),
        Err(_) => None,
    }
    .or_else(codex_on_path);
    wavex_voice_media::DesktopMedia::for_codex(codex.as_deref())
}

fn config() -> wavex_proto::ChatConfig {
    wavex_proto::ChatConfig {
        harness: wavex_proto::HarnessId::Codex,
        model: None,
        reasoning: None,
        model_options: Default::default(),
        sandbox: wavex_proto::SandboxLevel::WorkspaceWrite,
        access: Default::default(),
        plan: false,
    }
}

fn ended(reason: VoiceRejection) -> &'static str {
    use VoiceRejection::*;
    match reason {
        MicrophonePermissionDenied => "microphoneDenied",
        DeviceUnavailable | MicrophoneMetadataMissing => "audioUnavailable",
        NativeRuntimeUnavailable => "runtimeMissing",
        ChatgptRequired => "signInRequired",
        IncludedUsageUnavailable | CreditExclusionUnverified => "usageUnavailable",
        Busy => "busy",
        RemoteHost => "hostUnavailable",
        Disabled | Unsupported | WrongHarness | AudioFormatUnverified | DuplexUnverified => {
            "hostIncompatible"
        }
        InvalidLease | StaleGeneration | Overflow | Protocol => "connectionLost",
    }
}

fn orb_name(state: OrbState) -> &'static str {
    match state {
        OrbState::Connecting => "connecting",
        OrbState::Listening => "listening",
        OrbState::Composing => "speaking",
        OrbState::Working => "working",
        OrbState::Solving => "awaiting",
        _ => "muted",
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

struct Board {
    state: Json,
    orb: OrbState,
    microphone: f32,
    speaker: f32,
    over: Option<Option<VoiceRejection>>,
}
impl Default for Board {
    fn default() -> Self {
        Self {
            state: json!({ "phase": "idle" }),
            orb: OrbState::Breathing,
            microphone: 0.0,
            speaker: 0.0,
            over: None,
        }
    }
}

fn shown(view: &VoiceView, since: Option<u64>) -> Json {
    json!({
        "phase": match view.phase {
            VoicePhase::Active => "active",
            VoicePhase::Stopping | VoicePhase::Closed | VoicePhase::Failed => "ending",
            VoicePhase::Checking | VoicePhase::Starting => "connecting",
        },
        "orb": orb_name(view.orb_state()),
        "work": match view.work() {
            VoiceWork::Idle => "idle",
            VoiceWork::Working => "working",
            VoiceWork::AwaitingInput => "awaiting",
        },
        "muted": view.muted(),
        "speaking": view.playing(),
        "caption": view.caption(),
        "speaker": view.caption_role().map(|role| match role {
            VoiceRole::User => "user",
            VoiceRole::Assistant => "assistant",
        }),
        "chat": view.chat_id(),
        "since": since,
    })
}

async fn present(
    board: Arc<Mutex<Board>>,
    wake: zgx::task::LatestSender<()>,
    mut events: mpsc::Receiver<VoiceEvent>,
    muted: watch::Receiver<bool>,
) {
    let mut view = VoiceView::new();
    let mut since = None;
    let mut muted = Some(muted);
    let mut last = Json::Null;
    loop {
        let state = shown(&view, since);
        {
            let mut board = board.lock().unwrap();
            board.orb = view.orb_state();
            board.microphone = view.microphone_level();
            board.speaker = view.speaker_level();
            if state != last {
                board.state.clone_from(&state);
            }
        }
        if state != last {
            last = state;
            wake.send(());
        }
        tokio::select! {
            event = events.recv() => match event {
                Some(event) => {
                    view.reduce(event, Instant::now());
                    if since.is_none() && view.phase == VoicePhase::Active {
                        since = Some(now_ms());
                    }
                }
                None => return,
            },
            changed = async { muted.as_mut().unwrap().changed().await }, if muted.is_some() => match changed {
                Ok(()) => {
                    let value = *muted.as_mut().unwrap().borrow_and_update();
                    view.set_muted(value);
                }
                Err(_) => muted = None,
            },
        }
    }
}

struct Live {
    cancel: CancellationToken,
    muted: watch::Sender<bool>,
}

struct Orb {
    animator: OrbAnimator,
    frame: Frame,
    state: OrbState,
}

struct Calls {
    board: Arc<Mutex<Board>>,
    live: RefCell<Option<Live>>,
    shared: RefCell<Vec<zgx_script::Shared>>,
    wake: RefCell<Option<zgx::task::LatestSender<()>>>,
    serial: Cell<u64>,
    last: RefCell<Json>,
    orbs: RefCell<HashMap<&'static str, Orb>>,
    was_active: Cell<bool>,
}

thread_local! {
    static CALLS: Rc<Calls> = Rc::new(Calls {
        board: Arc::default(),
        live: RefCell::default(),
        shared: RefCell::default(),
        wake: RefCell::default(),
        serial: Cell::new(0),
        last: RefCell::new(json!({ "phase": "idle" })),
        orbs: RefCell::default(),
        was_active: Cell::new(false),
    });
}

fn sound(data: &'static [u8]) {
    let _ = std::thread::Builder::new()
        .name("wavex-voice-sound".into())
        .spawn(move || crate::settings::play(data));
}

impl Calls {
    fn publish(&self) {
        let (mut state, over) = {
            let mut board = self.board.lock().unwrap();
            (board.state.clone(), board.over.take())
        };
        if let Some(reason) = over {
            self.live.borrow_mut().take();
            *self.board.lock().unwrap() = Board::default();
            state = json!({ "phase": "idle", "ended": reason.map(ended) });
            if self.was_active.replace(false) {
                sound(SOUND_END);
            }
        } else if self.live.borrow().is_none() {
            return;
        } else if state["phase"] == "active" && !self.was_active.replace(true) {
            sound(SOUND_START);
        }
        state["serial"] = json!(self.serial.get());
        if *self.last.borrow() == state {
            return;
        }
        let value = json_value(&state);
        *self.last.borrow_mut() = state;
        for shared in self.shared.borrow().iter() {
            shared.set(value.clone());
        }
    }

    fn end(&self, reason: Option<VoiceRejection>) {
        self.board.lock().unwrap().over = Some(reason);
        self.publish();
    }

    async fn start(&self, args: &Json) -> Result<(), String> {
        if self.live.borrow().is_some() {
            return Ok(());
        }
        let wake = self.wake.borrow().clone().ok_or("The window closed")?;
        let (port, data_dir) = engine::get().ipc_endpoint().ok_or("offline")?;
        self.serial.set(self.serial.get() + 1);
        let cancel = CancellationToken::new();
        let (muted, muted_now) = watch::channel(false);
        *self.live.borrow_mut() = Some(Live {
            cancel: cancel.clone(),
            muted,
        });
        self.was_active.set(false);
        {
            let mut board = self.board.lock().unwrap();
            *board = Board::default();
            board.orb = OrbState::Connecting;
            board.state = shown(&VoiceView::new(), None);
        }
        self.publish();
        let denied = crate::dictation::microphone_denied().await;
        if cancel.is_cancelled() || denied {
            self.end(denied.then_some(VoiceRejection::MicrophonePermissionDenied));
            return Ok(());
        }
        let host = args["host"].as_str().filter(|h| !h.is_empty()).map(str::to_owned);
        let voice = args["voice"].as_str().filter(|v| !v.is_empty()).map(str::to_owned);
        let token = rpc::read_token(&data_dir);
        let board = self.board.clone();
        runtime().spawn(async move {
            let link = Link::open(port, token);
            let (events, heard) = mpsc::channel(32);
            let presenter = tokio::spawn(present(board.clone(), wake.clone(), heard, muted_now.clone()));
            let call = async {
                let host = match host {
                    Some(host) => host,
                    None => link.ask("EngineInfo", json!({}), 8).await?["deviceId"]
                        .as_str()
                        .ok_or(VoiceRejection::RemoteHost)?
                        .to_owned(),
                };
                let media: Arc<dyn VoiceMediaEndpoint> = Arc::new(media(&link).await?);
                let control = Arc::new(Control {
                    link: link.clone(),
                    host,
                });
                wavex_voice_session::run(control, media, config(), voice, cancel.clone(), events, muted_now).await
            };
            let result = tokio::select! { biased;
                _ = cancel.cancelled() => Ok(()),
                result = call => result,
            };
            let _ = presenter.await;
            board.lock().unwrap().over = Some(result.err());
            wake.send(());
        });
        Ok(())
    }

    fn stop(&self) {
        if let Some(live) = &*self.live.borrow() {
            live.cancel.cancel();
        }
    }

    fn mute(&self, muted: bool) {
        if let Some(live) = &*self.live.borrow()
            && !live.cancel.is_cancelled()
        {
            live.muted.send_replace(muted);
        }
    }

    fn orb(&self, preset: &str) -> Value {
        let (key, size) = match preset {
            "inline" => ("inline", OrbSize::Inline),
            "avatar" => ("avatar", OrbSize::Avatar),
            "large" => ("large", OrbSize::Large),
            _ => ("hero", OrbSize::Hero),
        };
        let (state, microphone, speaker) = {
            let board = self.board.lock().unwrap();
            (board.orb, board.microphone, board.speaker)
        };
        let mut orbs = self.orbs.borrow_mut();
        let orb = orbs.entry(key).or_insert_with(|| Orb {
            animator: OrbAnimator::new(state, size).with_transition(Duration::from_millis(300)),
            frame: Frame::new(),
            state,
        });
        if orb.state != state {
            orb.state = state;
            orb.animator.set_state(state, &orb.frame);
        }
        let now = Instant::now();
        orb.animator.set_audio_levels(microphone, speaker, now);
        orb.animator.tick(now, true, false);
        orb.animator.draw(&mut orb.frame);
        const FAINT: f32 = 0.02;
        let smallest = orb.animator.r_min();
        let number = |n: f32| Value::Num(f64::from(n));
        let mut lines = Vec::with_capacity(orb.frame.lines.len() * 7);
        for l in orb.frame.lines.iter().filter(|l| l.a >= FAINT) {
            lines.extend([l.x1, l.y1, l.x2, l.y2, l.w, l.white, l.a].map(number));
        }
        let mut dots = Vec::with_capacity(orb.frame.dots.len() * 5);
        for d in orb.frame.dots.iter().filter(|d| d.a >= FAINT) {
            dots.extend([d.x, d.y, d.r.max(smallest), d.white, d.a].map(number));
        }
        Value::record([
            ("size", number(orb.animator.pixels())),
            ("lines", Value::List(lines.into())),
            ("dots", Value::List(dots.into())),
        ])
    }
}

pub fn install(cx: &mut WindowContext, host: &ScriptHost) {
    let calls = CALLS.with(Rc::clone);
    let shared = host.shared("voice_call", json_value(&calls.last.borrow()));
    calls.shared.borrow_mut().push(shared);
    if calls.wake.borrow().is_none() {
        let (wake, mut work) = zgx::task::latest::<()>();
        *calls.wake.borrow_mut() = Some(wake);
        let pump = calls.clone();
        cx.tasks.spawn(async move {
            while work.recv().await.is_some() {
                pump.publish();
            }
        });
    }
    let me = calls.clone();
    host.async_action("voice.call", move |asked: Value| {
        let me = me.clone();
        async move {
            let args = value_json(&asked);
            match args["op"].as_str() {
                Some("start") => me.start(&args).await?,
                Some("stop") => me.stop(),
                Some("mute") => me.mute(args["muted"].as_bool().unwrap_or(false)),
                Some("transcript") => crate::sessions::show_voice_chat(args["chat"].as_str().unwrap_or_default()),
                _ => return Err("Unknown voice operation".to_string()),
            }
            Ok(Value::Nil)
        }
    });
    host.function("voice.orb", move |asked: Value| {
        calls.orb(value_json(&asked)["preset"].as_str().unwrap_or("hero"))
    });
}

pub fn quit() {
    let calls = CALLS.with(Rc::clone);
    if calls.live.borrow().is_none() {
        return;
    }
    calls.stop();
    let until = Instant::now() + Duration::from_millis(1500);
    while calls.board.lock().unwrap().over.is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(150));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots() -> Slots {
        Slots::default()
    }

    #[test]
    fn a_reply_settles_its_call_and_an_error_says_which_refusal() {
        let slots = slots();
        let (ok, mut answered) = oneshot::channel();
        let (err, mut refused) = oneshot::channel();
        slots.lock().unwrap().insert(1, Slot::Call(ok));
        slots.lock().unwrap().insert(2, Slot::Call(err));
        route(&slots, json!({ "id": 1, "ok": { "sequence": 4 } }));
        route(&slots, json!({ "id": 2, "err": "voice unavailable: Busy" }));
        assert_eq!(answered.try_recv().unwrap().unwrap()["sequence"], 4);
        assert_eq!(rejection(&refused.try_recv().unwrap().unwrap_err()), VoiceRejection::Busy);
        assert!(slots.lock().unwrap().is_empty());
        assert_eq!(rejection("unknown method: VoiceCapabilitiesV2"), VoiceRejection::Unsupported);
        assert_eq!(
            rejection("cannot reach device d: remote routing unavailable (offline)"),
            VoiceRejection::RemoteHost
        );
        assert_eq!(rejection("anything else"), VoiceRejection::Protocol);
    }

    #[test]
    fn an_owned_stream_is_ready_at_its_first_frame_and_ends_when_it_overflows() {
        let slots = slots();
        let (ready, mut readied) = oneshot::channel();
        let (items, mut heard) = mpsc::channel(1);
        let slot = Slot::Stream {
            ready: Some(ready),
            items,
        };
        slots.lock().unwrap().insert(7, slot);
        route(&slots, json!({ "id": 7, "ok": null }));
        assert!(readied.try_recv().unwrap().is_ok());
        route(&slots, json!({ "id": 7, "item": { "type": "closed" } }));
        assert_eq!(heard.try_recv().unwrap()["type"], "closed");
        route(&slots, json!({ "id": 7, "item": 1 }));
        route(&slots, json!({ "id": 7, "item": 2 }));
        assert!(slots.lock().unwrap().is_empty(), "a reader that fell behind loses the stream");
        assert_eq!(heard.try_recv().unwrap(), 1);
        assert!(heard.try_recv().is_err());
    }

    #[test]
    fn every_end_has_words_and_a_missing_helper_is_named_as_such() {
        assert_eq!(ended(VoiceRejection::NativeRuntimeUnavailable), "runtimeMissing");
        assert_eq!(ended(VoiceRejection::MicrophonePermissionDenied), "microphoneDenied");
        assert_eq!(ended(VoiceRejection::ChatgptRequired), "signInRequired");
        assert_eq!(ended(VoiceRejection::Protocol), "connectionLost");
    }

    #[test]
    fn the_view_says_who_spoke_and_when_the_call_became_live() {
        let mut view = VoiceView::new();
        assert_eq!(shown(&view, None)["phase"], "connecting");
        assert_eq!(shown(&view, None)["orb"], "connecting");
        view.reduce(
            VoiceEvent::Snapshot {
                snapshot: wavex_proto::voice::VoiceSnapshot {
                    session_id: "s".into(),
                    chat_id: "voice-orchestrator-1".into(),
                    generation: 1,
                    phase: VoicePhase::Active,
                    muted: false,
                    playing: false,
                    work: VoiceWork::AwaitingInput,
                    reason: None,
                    voice: None,
                    voices: vec![],
                },
            },
            Instant::now(),
        );
        let state = shown(&view, Some(12));
        assert_eq!(state["phase"], "active");
        assert_eq!(state["orb"], "awaiting");
        assert_eq!(state["work"], "awaiting");
        assert_eq!(state["chat"], "voice-orchestrator-1");
        assert_eq!(state["since"], 12);
        view.set_muted(true);
        assert_eq!(shown(&view, Some(12))["muted"], true);
    }

    #[test]
    fn every_orb_draws_finite_shapes() {
        let calls = CALLS.with(Rc::clone);
        for (preset, size) in [("inline", 20.0), ("avatar", 64.0), ("large", 96.0), ("hero", 128.0)] {
            let frame = value_json(&calls.orb(preset));
            assert_eq!(frame["size"], size);
            let dots = frame["dots"].as_array().unwrap();
            assert!(!dots.is_empty(), "{preset}");
            assert_eq!(dots.len() % 5, 0);
            assert_eq!(frame["lines"].as_array().unwrap().len() % 7, 0);
        }
    }
}
