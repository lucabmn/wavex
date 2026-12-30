// The voice agent: a spoken call with Codex's realtime model, which works across chats through the host engine's "Voice session" chat (crates/engine rpc/voice_chat.rs). A call can name who answers: one of the person's agents, whose voice it then is. One call at a time: asking for somebody else hangs up and dials again. This computer owns the audio, as a phone does (crates/mobile client_ffi/voice.rs): the installed Codex's helper opens the microphone and speaker (crates/voice-media), the engine negotiates (crates/voice-session), over a connection of the call's own so its heartbeat never waits on the window. ui/screens/shell/voice.luau draws it.
//
// The call is the app's, not a window's: it runs on threads of its own, and every window that shows it (the main one, the dock) reads the same state. What it says is published on the interface's thread by a pump, which runs on the tasks of one of those windows (zgx has no tasks but a window's) and moves to another as its window closes. So a call goes on behind the dock when the main window closes, and is ended from there.
use async_trait::async_trait;
use futures::{
    StreamExt,
    future::LocalBoxFuture,
    stream::BoxStream,
};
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
use wavex_voice_session::{Call, VoiceControlTransport, VoiceMediaEndpoint, VoiceView};
use zgx_desktop::WindowContext;
use zgx_script::{ScriptHost, Shared, Value};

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
    /// The call named somebody and the voice device's Wavex is too old to say who answers.
    update_host: AtomicBool,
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
            update_host: AtomicBool::new(false),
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
            Ok(Ok(Err(message))) => {
                if message.contains(wire::UPDATE_HOST) {
                    self.update_host.store(true, Ordering::Release);
                }
                Err(rejection(&message))
            }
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

/// Who a page asks to call: one agent, or one chat. Neither is the host's own choice.
fn target_of(args: &Json) -> Option<wire::Target> {
    let named = |key: &str| args[key].as_str().filter(|id| !id.is_empty()).map(str::to_owned);
    named("agent").map(wire::Target::AgentId).or_else(|| named("chat").map(wire::Target::ChatId))
}

/// How often, and how far apart, a call dialled right after another asks again for the host's one line.
const REDIAL_TRIES: u32 = 8;
const REDIAL_WAIT: Duration = Duration::from_millis(400);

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
        // Whoever was named is archived, gone, or has no conversation to hand to.
        Disabled => "calleeUnavailable",
        Unsupported | WrongHarness | AudioFormatUnverified | DuplexUnverified => "hostIncompatible",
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
    /// The agent the call is with: who was asked for at first, then who the host says answers.
    agent: Option<String>,
    /// The call is held in the agent's (or the person's) own chat, not through a chat of its own.
    direct: bool,
    /// The call is over, and why in the page's words; `Some(None)` is one hung up here.
    over: Option<Option<&'static str>>,
}
impl Default for Board {
    fn default() -> Self {
        Self {
            state: json!({ "phase": "idle" }),
            orb: OrbState::Breathing,
            microphone: 0.0,
            speaker: 0.0,
            agent: None,
            direct: false,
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

/// Told whenever a call's board changed, from whichever thread: the pump publishes it then. It is the app's and
/// outlives every window, so a call placed from one window is heard by whichever window pumps now.
#[derive(Clone)]
struct Bell(Arc<watch::Sender<u64>>);

impl Bell {
    fn new() -> Self {
        Self(Arc::new(watch::channel(0).0))
    }

    fn ring(&self) {
        self.0.send_modify(|rung| *rung = rung.wrapping_add(1));
    }

    /// A listener of its own for a pump, which hears first whatever rang while no window pumped.
    fn heard(&self) -> watch::Receiver<u64> {
        let mut heard = self.0.subscribe();
        heard.mark_changed();
        heard
    }
}

async fn present(
    board: Arc<Mutex<Board>>,
    bell: Bell,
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
            bell.ring();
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
    target: Option<wire::Target>,
}

struct Orb {
    animator: OrbAnimator,
    frame: Frame,
    state: OrbState,
}

/// A call as it is handed to what carries it: who it is with, how it is hung up and muted, and the board it writes on.
struct Placed {
    host: Option<String>,
    voice: Option<String>,
    target: Option<wire::Target>,
    /// Dialled right after another call was hung up for it: the host's one line may still be held.
    redial: bool,
    cancel: CancellationToken,
    muted: watch::Receiver<bool>,
    board: Arc<Mutex<Board>>,
    bell: Bell,
}

/// What calls are placed over: the engine and this computer's audio in the app, a stand-in in a test.
trait Exchange {
    /// Whether a call can be placed now; the engine's word for why not.
    fn open(&self) -> Result<(), String>;
    /// Whether the microphone is refused to the app, asking the person where the system asks.
    fn microphone_denied(&self) -> LocalBoxFuture<'static, bool>;
    /// Carries the call off the interface's thread until it is hung up or fails, then writes how it ended on its
    /// board and rings.
    fn carry(&self, call: Placed);
}

/// The call's own connection to this computer's engine, and the installed Codex's audio.
struct OverEngine;

impl Exchange for OverEngine {
    fn open(&self) -> Result<(), String> {
        engine::get().ipc_endpoint().map(drop).ok_or_else(|| "offline".to_owned())
    }

    fn microphone_denied(&self) -> LocalBoxFuture<'static, bool> {
        Box::pin(crate::dictation::microphone_denied())
    }

    fn carry(&self, call: Placed) {
        let Some((port, data_dir)) = engine::get().ipc_endpoint() else {
            call.board.lock().unwrap().over = Some(Some(ended(VoiceRejection::RemoteHost)));
            call.bell.ring();
            return;
        };
        let token = rpc::read_token(&data_dir);
        runtime().spawn(carry(call, port, token));
    }
}

async fn carry(call: Placed, port: u16, token: Option<String>) {
    let Placed { host, voice, target, redial, cancel, muted: muted_now, board, bell } = call;
    let link = Link::open(port, token);
    let (events, heard) = mpsc::channel(32);
    let presenter = tokio::spawn(present(board.clone(), bell.clone(), heard, muted_now.clone()));
    let call = {
        let (link, board, bell, cancel) = (link.clone(), board.clone(), bell.clone(), cancel.clone());
        async move {
            // This computer's engine says whether it takes a call for somebody; it asks an older voice device the old way itself.
            let info = link.ask("EngineInfo", json!({}), 8).await?;
            let host = match host {
                Some(host) => host,
                None => info["deviceId"].as_str().ok_or(VoiceRejection::RemoteHost)?.to_owned(),
            };
            let targets = info["capabilities"]
                .as_array()
                .is_some_and(|all| all.iter().any(|c| c == wire::TARGET_CAPABILITY));
            if target.is_some() && !targets {
                link.update_host.store(true, Ordering::Release);
            }
            let control = Arc::new(Control {
                link: link.clone(),
                host,
            });
            let mut tries = 0;
            loop {
                let media: Arc<dyn VoiceMediaEndpoint> = Arc::new(media(&link).await?);
                let (answered, who) = oneshot::channel::<wire::TargetPrepared>();
                let (seen, told) = (board.clone(), bell.clone());
                tokio::spawn(async move {
                    if let Ok(who) = who.await {
                        {
                            let mut board = seen.lock().unwrap();
                            board.agent = who.agent_id;
                            board.direct = who.direct;
                        }
                        told.ring();
                    }
                });
                let placed = Call {
                    config: config(),
                    voice: voice.clone(),
                    target: target.clone(),
                    targets,
                    answered: Some(answered),
                };
                let result = wavex_voice_session::run_call(
                    control.clone(),
                    media,
                    placed,
                    cancel.clone(),
                    events.clone(),
                    muted_now.clone(),
                )
                .await;
                // The call just hung up for this one may still hold the host's one line.
                if result == Err(VoiceRejection::Busy) && redial && tries < REDIAL_TRIES {
                    tries += 1;
                    tokio::time::sleep(REDIAL_WAIT).await;
                    continue;
                }
                break result;
            }
        }
    };
    let result = tokio::select! { biased;
        _ = cancel.cancelled() => Ok(()),
        result = call => result,
    };
    let _ = presenter.await;
    let over = result.err().map(|reason| {
        eprintln!("wavex-zgx: voice: the call ended: {reason:?}");
        if reason == VoiceRejection::Unsupported && link.update_host.load(Ordering::Acquire) {
            "updateHost"
        } else {
            ended(reason)
        }
    });
    board.lock().unwrap().over = Some(over);
    bell.ring();
}

/// A call between its first word on the board and its hand-over to what carries it. The window placing it may close
/// while the microphone is asked for: the call is over then, not left connecting for good.
struct Placing {
    board: Arc<Mutex<Board>>,
    bell: Bell,
    handed: bool,
}

impl Drop for Placing {
    fn drop(&mut self) {
        if !self.handed {
            self.board.lock().unwrap().over.get_or_insert(None);
            self.bell.ring();
        }
    }
}

type Work = std::pin::Pin<Box<dyn std::future::Future<Output = ()>>>;

/// A window the call shows in: the call's state and the voice Settings chose, as its scripts read them, and the
/// window's tasks, which end with it.
struct Seat {
    id: u64,
    state: Shared,
    prefs: Shared,
    spawn: Rc<dyn Fn(Work)>,
}

struct Calls {
    board: Arc<Mutex<Board>>,
    live: RefCell<Option<Live>>,
    exchange: Box<dyn Exchange>,
    /// The windows that are open, in the order they opened.
    seats: RefCell<Vec<Seat>>,
    next_seat: Cell<u64>,
    /// The window whose tasks pump; none while no window shows the call.
    pump: Cell<Option<u64>>,
    bell: Bell,
    /// The voice device and the voice the main window's Settings chose: the dock keeps no settings of its own.
    prefs: RefCell<Json>,
    serial: Cell<u64>,
    last: RefCell<Json>,
    orbs: RefCell<HashMap<&'static str, Orb>>,
    was_active: Cell<bool>,
    /// The call to place once the one being hung up for it has let go.
    redial: RefCell<Option<Json>>,
}

thread_local! {
    static CALLS: Rc<Calls> = Rc::new(Calls::new(Box::new(OverEngine)));
}

fn sound(data: &'static [u8]) {
    let _ = std::thread::Builder::new()
        .name("wavex-voice-sound".into())
        .spawn(move || crate::settings::play(data));
}

impl Calls {
    fn new(exchange: Box<dyn Exchange>) -> Self {
        Self {
            board: Arc::default(),
            live: RefCell::default(),
            exchange,
            seats: RefCell::default(),
            next_seat: Cell::new(0),
            pump: Cell::new(None),
            bell: Bell::new(),
            prefs: RefCell::new(json!({ "host": "", "voice": "" })),
            serial: Cell::new(0),
            last: RefCell::new(json!({ "phase": "idle" })),
            orbs: RefCell::default(),
            was_active: Cell::new(false),
            redial: RefCell::default(),
        }
    }

    /// A window opened: it reads the call's state from now on, and pumps if no window does.
    fn seat(self: &Rc<Self>, host: &ScriptHost, spawn: Rc<dyn Fn(Work)>) -> u64 {
        let id = self.next_seat.get();
        self.next_seat.set(id + 1);
        let seat = Seat {
            id,
            state: host.shared("voice_call", json_value(&self.last.borrow())),
            prefs: host.shared("voice_prefs", json_value(&self.prefs.borrow())),
            spawn,
        };
        self.seats.borrow_mut().push(seat);
        if self.pump.get().is_none() {
            self.pump_on(id);
        }
        id
    }

    /// The window `id` closed: it is told nothing more, and if the pump ran on its tasks, which end with it, a
    /// window that is still open takes the pump over. This is that window's last word, before its tasks go: nothing
    /// waits for them to have gone.
    fn left(self: &Rc<Self>, id: u64) {
        let gone: Vec<Seat> = {
            let mut seats = self.seats.borrow_mut();
            let (gone, open): (Vec<Seat>, Vec<Seat>) = seats.drain(..).partition(|seat| seat.id == id);
            *seats = open;
            gone
        };
        drop(gone);
        if self.pump.get() != Some(id) {
            return;
        }
        self.pump.set(None);
        let next = self.seats.borrow().first().map(|seat| seat.id);
        if let Some(next) = next {
            self.pump_on(next);
        }
    }

    /// Pumps on the tasks of the window `id`: whatever the call says is published from there, and the call waiting
    /// for the line is placed from there. A pump that is no longer the one stops at its next turn; one whose window
    /// closed is never turned again.
    fn pump_on(self: &Rc<Self>, id: u64) {
        let Some(spawn) = self.seats.borrow().iter().find(|seat| seat.id == id).map(|seat| seat.spawn.clone()) else {
            return;
        };
        self.pump.set(Some(id));
        let (me, mut heard) = (self.clone(), self.bell.heard());
        spawn(Box::pin(async move {
            while heard.changed().await.is_ok() && me.pump.get() == Some(id) {
                me.publish();
                me.dial_next().await;
            }
        }));
    }

    /// What the main window's Settings chose, for every window to call with.
    fn choose(&self, said: &Json) {
        let word = |key: &str| said[key].as_str().unwrap_or_default().to_owned();
        let prefs = json!({ "host": word("host"), "voice": word("voice") });
        if *self.prefs.borrow() == prefs {
            return;
        }
        let value = json_value(&prefs);
        *self.prefs.borrow_mut() = prefs;
        for seat in self.seats.borrow().iter() {
            seat.prefs.set(value.clone());
        }
    }

    fn publish(&self) {
        let (mut state, over, agent, direct) = {
            let mut board = self.board.lock().unwrap();
            (board.state.clone(), board.over.take(), board.agent.clone(), board.direct)
        };
        if let Some(reason) = over {
            self.live.borrow_mut().take();
            *self.board.lock().unwrap() = Board::default();
            if self.was_active.replace(false) {
                sound(SOUND_END);
            }
            // Hung up for the next call: the page goes from one to the other, with no idle between.
            if self.redial.borrow().is_some() {
                return;
            }
            state = json!({ "phase": "idle", "ended": reason });
        } else if self.live.borrow().is_none() {
            return;
        } else {
            if state["phase"] == "active" && !self.was_active.replace(true) {
                sound(SOUND_START);
            }
            state["agent"] = json!(agent);
            state["direct"] = json!(direct);
        }
        state["serial"] = json!(self.serial.get());
        if *self.last.borrow() == state {
            return;
        }
        let value = json_value(&state);
        *self.last.borrow_mut() = state;
        for seat in self.seats.borrow().iter() {
            seat.state.set(value.clone());
        }
    }

    fn end(&self, reason: Option<VoiceRejection>) {
        self.board.lock().unwrap().over = Some(reason.map(ended));
        self.publish();
    }

    async fn start(&self, args: &Json) -> Result<(), String> {
        let same = self.live.borrow().as_ref().map(|live| live.target == target_of(args));
        match same {
            Some(true) => Ok(()),
            // One call at a time: asking for somebody else hangs up, and the pump dials once the line is free.
            Some(false) => {
                *self.redial.borrow_mut() = Some(args.clone());
                self.hang_up();
                Ok(())
            }
            None => self.dial(args, false).await,
        }
    }

    /// Places the call waiting for the line, if the line is free now.
    async fn dial_next(&self) {
        if self.live.borrow().is_some() {
            return;
        }
        let Some(args) = self.redial.borrow_mut().take() else {
            return;
        };
        if self.dial(&args, true).await.is_err() {
            self.end(Some(VoiceRejection::RemoteHost));
        }
    }

    async fn dial(&self, args: &Json, redial: bool) -> Result<(), String> {
        let target = target_of(args);
        self.exchange.open()?;
        self.serial.set(self.serial.get() + 1);
        let cancel = CancellationToken::new();
        let (muted, muted_now) = watch::channel(false);
        *self.live.borrow_mut() = Some(Live {
            cancel: cancel.clone(),
            muted,
            target: target.clone(),
        });
        self.was_active.set(false);
        {
            let mut board = self.board.lock().unwrap();
            *board = Board::default();
            board.orb = OrbState::Connecting;
            board.state = shown(&VoiceView::new(), None);
            if let Some(wire::Target::AgentId(id)) = &target {
                board.agent = Some(id.clone());
            }
        }
        self.publish();
        let mut placing = Placing {
            board: self.board.clone(),
            bell: self.bell.clone(),
            handed: false,
        };
        let denied = self.exchange.microphone_denied().await;
        placing.handed = true;
        if cancel.is_cancelled() || denied {
            self.end(denied.then_some(VoiceRejection::MicrophonePermissionDenied));
            return Ok(());
        }
        let word = |key: &str| args[key].as_str().filter(|word| !word.is_empty()).map(str::to_owned);
        self.exchange.carry(Placed {
            host: word("host"),
            voice: word("voice"),
            target,
            redial,
            cancel,
            muted: muted_now,
            board: self.board.clone(),
            bell: self.bell.clone(),
        });
        Ok(())
    }

    fn stop(&self) {
        self.redial.borrow_mut().take();
        self.hang_up();
    }

    fn hang_up(&self) {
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

/// What a window's scripts ask of the call and read of it; the window's `spawn` runs the pump while it is the one
/// that pumps. Says which seat the window took, for `Calls::left` when it closes.
fn attach(calls: &Rc<Calls>, host: &ScriptHost, spawn: Rc<dyn Fn(Work)>) -> u64 {
    let id = calls.seat(host, spawn);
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
    let me = calls.clone();
    host.action("voice.prefs", move |said: Value| me.choose(&value_json(&said)));
    let me = calls.clone();
    host.function("voice.orb", move |asked: Value| {
        me.orb(value_json(&asked)["preset"].as_str().unwrap_or("hero"))
    });
    id
}

/// Every window that shows the call or starts one: the main window, and the dock.
pub fn install(cx: &mut WindowContext, host: &ScriptHost) {
    let calls = CALLS.with(Rc::clone);
    let tasks = cx.tasks.clone();
    let id = attach(&calls, host, Rc::new(move |work| tasks.spawn(work)));
    cx.on_closed(move || calls.left(id));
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
    fn a_page_names_one_agent_or_one_chat_or_leaves_it_to_the_host() {
        assert_eq!(target_of(&json!({ "op": "start" })), None);
        assert_eq!(target_of(&json!({ "agent": "", "chat": "" })), None);
        assert_eq!(target_of(&json!({ "agent": "ada" })), Some(wire::Target::AgentId("ada".into())));
        assert_eq!(target_of(&json!({ "chat": "c1" })), Some(wire::Target::ChatId("c1".into())));
        assert_eq!(target_of(&json!({ "agent": "ada", "chat": "c1" })), Some(wire::Target::AgentId("ada".into())));
        assert_eq!(serde_json::to_value(target_of(&json!({ "agent": "ada" }))).unwrap(), json!({ "agentId": "ada" }));
    }

    fn live(calls: &Calls, target: Json) -> CancellationToken {
        let cancel = CancellationToken::new();
        let (muted, _) = watch::channel(false);
        *calls.live.borrow_mut() = Some(Live {
            cancel: cancel.clone(),
            muted,
            target: target_of(&target),
        });
        let mut board = calls.board.lock().unwrap();
        *board = Board::default();
        board.state = shown(&VoiceView::new(), None);
        board.agent = target["agent"].as_str().map(str::to_owned);
        cancel
    }

    #[test]
    fn a_calls_state_says_who_it_is_with_and_an_old_voice_device_what_to_do() {
        let calls = CALLS.with(Rc::clone);
        live(&calls, json!({ "agent": "ada" }));
        calls.publish();
        assert_eq!(calls.last.borrow()["phase"], "connecting");
        assert_eq!((calls.last.borrow()["agent"].clone(), calls.last.borrow()["direct"].clone()), (json!("ada"), json!(false)));
        // The host says who answers: a call that named nobody hears its chief, in the chief's own chat.
        {
            let mut board = calls.board.lock().unwrap();
            board.agent = Some("chief".into());
            board.direct = true;
        }
        calls.publish();
        assert_eq!((calls.last.borrow()["agent"].clone(), calls.last.borrow()["direct"].clone()), (json!("chief"), json!(true)));
        calls.board.lock().unwrap().over = Some(Some("updateHost"));
        calls.publish();
        assert_eq!(*calls.last.borrow(), json!({ "phase": "idle", "ended": "updateHost", "serial": 0 }));
        assert!(calls.live.borrow().is_none() && calls.board.lock().unwrap().agent.is_none());
        assert_eq!(ended(VoiceRejection::Disabled), "calleeUnavailable");
        assert_eq!(ended(VoiceRejection::Unsupported), "hostIncompatible");
    }

    #[test]
    fn calling_somebody_else_hangs_up_and_dials_again_without_an_idle_between() {
        let calls = CALLS.with(Rc::clone);
        let cancel = live(&calls, json!({ "agent": "ada" }));
        calls.publish();
        let before = calls.last.borrow().clone();
        // The same call again changes nothing.
        futures::executor::block_on(calls.start(&json!({ "op": "start", "agent": "ada" }))).unwrap();
        assert!(!cancel.is_cancelled() && calls.redial.borrow().is_none());
        // Somebody else: this call is hung up, and theirs waits for the line.
        futures::executor::block_on(calls.start(&json!({ "op": "start", "agent": "bo" }))).unwrap();
        assert!(cancel.is_cancelled());
        assert_eq!(calls.redial.borrow().as_ref().map(|args| args["agent"].clone()), Some(json!("bo")));
        // The old call ends: nothing idle is shown while the next is still to be dialled.
        calls.board.lock().unwrap().over = Some(None);
        calls.publish();
        assert!(calls.live.borrow().is_none());
        assert_eq!(*calls.last.borrow(), before);
        // Hanging up in between calls nobody.
        calls.stop();
        assert!(calls.redial.borrow().is_none());
    }

    #[test]
    fn every_end_has_words_and_a_missing_helper_is_named_as_such() {
        assert_eq!(ended(VoiceRejection::NativeRuntimeUnavailable), "runtimeMissing");
        assert_eq!(ended(VoiceRejection::MicrophonePermissionDenied), "microphoneDenied");
        assert_eq!(ended(VoiceRejection::ChatgptRequired), "signInRequired");
        assert_eq!(ended(VoiceRejection::Protocol), "connectionLost");
    }

    /// The agents pages with a team in them, the call's state as a page reads it, and what the pages ask the call for.
    fn pages(asked: Rc<RefCell<Vec<Json>>>) -> (zgx_script::testing::TestApp, zgx_script::Shared) {
        let state = Rc::new(RefCell::new(None));
        let kept = state.clone();
        let app = pages_with(move |host| {
            *kept.borrow_mut() = Some(host.shared("voice_call", json_value(&json!({ "phase": "idle" }))));
            let asked = asked.clone();
            host.async_action("voice.call", move |args| {
                asked.borrow_mut().push(value_json(&args));
                async move { Ok(Value::Nil) }
            });
        });
        let state = state.borrow_mut().take().expect("the pages were made");
        (app, state)
    }

    /// The agents pages with a team in them, and the call `wire` gives their host.
    fn pages_with(wire: impl Fn(&ScriptHost) + 'static) -> zgx_script::testing::TestApp {
        use zgx_script::testing::TestApp;

        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/agents_page_fixture.luau");
        let made = move |runtime: &zgx::reactive::Runtime| {
            let host = crate::plugins::lend_design_system(ScriptHost::new(runtime, path.clone()), &path);
            host.shared("zgx.window.size", zgx_script::window_size_value(1400., 1000.));
            wire(&host);
            // What the pages ask of the roster while they are drawn: nothing, here.
            for (name, reply) in [
                ("roster.servers", json!([])),
                ("roster.device_stats", json!({})),
                ("integrations.list", json!({ "available": false, "apps": [] })),
            ] {
                host.async_action(name, move |_| {
                    let reply = json_value(&reply);
                    async move { Ok(reply) }
                });
            }
            host.action("roster.watch_routines", |_| {});
            host
        };
        let app = TestApp::new(made);
        assert_eq!(app.error(), None);
        app.ui.scene.borrow_mut().resize(1400., 1000.);
        app.frames(20);
        app
    }

    /// What stands in for the engine and the audio: it keeps the calls handed to it, for a test to say how each goes.
    struct Line {
        placed: Rc<RefCell<Vec<Placed>>>,
        /// The person is still being asked for the microphone, and never answers.
        asking: Rc<Cell<bool>>,
    }

    impl Exchange for Line {
        fn open(&self) -> Result<(), String> {
            Ok(())
        }

        fn microphone_denied(&self) -> LocalBoxFuture<'static, bool> {
            if self.asking.get() { Box::pin(futures::future::pending()) } else { Box::pin(async { false }) }
        }

        fn carry(&self, call: Placed) {
            self.placed.borrow_mut().push(call);
        }
    }

    type PlacedCalls = Rc<RefCell<Vec<Placed>>>;

    /// The app's call over a stand-in line, the calls that line was handed, and whether the microphone is still asked for.
    fn calls() -> (Rc<Calls>, PlacedCalls, Rc<Cell<bool>>) {
        let (placed, asking) = (PlacedCalls::default(), Rc::new(Cell::new(false)));
        let line = Line {
            placed: placed.clone(),
            asking: asking.clone(),
        };
        (Rc::new(Calls::new(Box::new(line))), placed, asking)
    }

    /// The line says the call is live, with the orb as given.
    fn goes(placed: &PlacedCalls, nth: usize, orb: &str) {
        let call = &placed.borrow()[nth];
        call.board.lock().unwrap().state = json!({ "phase": "active", "orb": orb, "work": "idle", "muted": false });
        call.bell.ring();
    }

    /// The line says the call is over: hung up, or why it failed.
    fn ends(placed: &PlacedCalls, nth: usize, why: Option<&'static str>) {
        let call = &placed.borrow()[nth];
        call.board.lock().unwrap().over = Some(why);
        call.bell.ring();
    }

    /// A window as zgx keeps one: its interface, its seat at the app's call, and tasks of its own, which a test turns
    /// and which end with the window.
    struct Window {
        app: zgx_script::testing::TestApp,
        seat: u64,
        tasks: futures::executor::LocalPool,
    }

    impl Window {
        /// Seats the window `made` makes at `calls`, with the app's own `voice.call` for its scripts.
        fn open(calls: &Rc<Calls>, made: impl FnOnce(Box<dyn Fn(&ScriptHost)>) -> zgx_script::testing::TestApp) -> Self {
            use futures::task::LocalSpawnExt;

            let tasks = futures::executor::LocalPool::new();
            let (spawner, seat, calls) = (tasks.spawner(), Rc::new(Cell::new(None)), calls.clone());
            let taken = seat.clone();
            let app = made(Box::new(move |host| {
                let spawner = spawner.clone();
                let spawn: Rc<dyn Fn(Work)> = Rc::new(move |work| spawner.spawn_local(work).expect("the window is open"));
                taken.set(Some(attach(&calls, host, spawn)));
            }));
            let mut window = Self {
                app,
                seat: seat.get().expect("the window took a seat"),
                tasks,
            };
            window.turn();
            window
        }

        fn main(calls: &Rc<Calls>) -> Self {
            let window = Self::open(calls, |wire| pages_with(move |host| wire(host)));
            window.app.host.run_command("agents_page.team");
            window.app.host.run_command("agents_page.use_office");
            window.app.host.run_command("agents_page.open");
            window.app.frames(30);
            assert_eq!(window.app.error(), None);
            window
        }

        fn dock(calls: &Rc<Calls>) -> Self {
            let told = crate::dock::tests::Told::default();
            Self::open(calls, |wire| crate::dock::tests::dock_with(&told, true, move |host| wire(host)))
        }

        /// A turn of the window's loop: its tasks, then its interface.
        fn turn(&mut self) {
            self.tasks.run_until_stalled();
            self.app.frames(10);
            self.tasks.run_until_stalled();
            self.app.frames(10);
        }

        /// Closes it as zgx does: the window says so first, then its tasks and its interface go.
        fn close(self, calls: &Rc<Calls>) {
            calls.left(self.seat);
            drop(self.tasks);
            drop(self.app);
        }
    }

    fn with(call: &Placed) -> Option<wire::Target> {
        call.target.clone()
    }

    #[test]
    fn a_call_starts_again_after_the_window_that_pumped_closed_and_another_opened() {
        let (calls, placed, _) = calls();
        // The first window to show the call pumps it. It closes with no other open (setup's window does, for the
        // main one): nobody pumps, and nothing of the window is kept.
        let first = Window::main(&calls);
        assert_eq!(calls.pump.get(), Some(first.seat));
        first.close(&calls);
        assert_eq!(calls.pump.get(), None);
        assert!(calls.seats.borrow().is_empty(), "a closed window's state is told nothing more");

        // The window opened after it pumps: a call from its pages is placed, and how it goes reaches the page.
        let mut main = Window::main(&calls);
        assert_eq!(calls.pump.get(), Some(main.seat));
        main.app.click("role:button \"Call Otto\"");
        main.turn();
        assert_eq!(placed.borrow().len(), 1);
        assert_eq!(with(&placed.borrow()[0]), Some(wire::Target::AgentId("otto".into())));
        assert_eq!(calls.last.borrow()["phase"], "connecting");
        goes(&placed, 0, "listening");
        main.turn();
        assert_eq!(main.app.error(), None);
        assert_eq!((calls.last.borrow()["phase"].clone(), calls.last.borrow()["agent"].clone()), (json!("active"), json!("otto")));
        assert!(main.app.find("#voice-callee >> \"Otto\"").is_some(), "{}", main.app.tree());

        // And its end: the line is free for the next call.
        ends(&placed, 0, None);
        main.turn();
        assert!(calls.live.borrow().is_none());
        assert_eq!(calls.last.borrow()["phase"], "idle");
        assert!(main.app.find("#voice-card").is_none(), "{}", main.app.tree());
        main.app.click("role:button \"Call Otto\"");
        main.turn();
        assert_eq!(placed.borrow().len(), 2, "a second call is placed");
    }

    #[test]
    fn a_call_outlives_the_main_window_behind_the_dock_and_is_ended_from_the_dock() {
        let (calls, placed, _) = calls();
        let mut main = Window::main(&calls);
        let mut dock = Window::dock(&calls);
        assert_eq!(calls.pump.get(), Some(main.seat), "the window that opened first pumps");

        // Settings in the main window chose a voice: the app is told, and the dock hears of it.
        let style = main.app.host.states().into_iter().map(|(name, _)| name).find(|name| name.ends_with("settings_voice_style"));
        main.app.host.set_state(&style.expect("the voice Settings chose"), Value::from("cedar")).expect("a voice is chosen");
        main.turn();
        assert_eq!(*calls.prefs.borrow(), json!({ "host": "", "voice": "cedar" }));

        // A call from the main window's pages, live: both windows show it.
        main.app.click("role:button \"Call Otto\"");
        main.turn();
        goes(&placed, 0, "listening");
        main.turn();
        dock.turn();
        assert_eq!(placed.borrow()[0].voice.as_deref(), Some("cedar"));
        assert!(main.app.find("#voice-callee >> \"Otto\"").is_some(), "{}", main.app.tree());
        assert!(dock.app.find("role:button \"End the call with Otto\"").is_some(), "{}", dock.app.tree());

        // The main window closes: the app stays behind the dock, and so does the call, which nobody hung up.
        main.close(&calls);
        assert_eq!(calls.pump.get(), Some(dock.seat), "the dock pumps from here");
        assert_eq!(calls.seats.borrow().len(), 1);
        assert!(calls.live.borrow().is_some() && !placed.borrow()[0].cancel.is_cancelled());
        // What the call says still reaches the dock.
        goes(&placed, 0, "speaking");
        dock.turn();
        assert_eq!(calls.last.borrow()["orb"], "speaking");
        dock.app.hover("#dock-call");
        dock.app.frames(6);
        assert!(dock.app.texts().iter().any(|t| t == "Speaking"), "{:?}", dock.app.texts());

        // The dock's button ends it.
        dock.app.click("#dock-call");
        dock.turn();
        assert!(placed.borrow()[0].cancel.is_cancelled(), "hung up from the dock");
        ends(&placed, 0, None);
        dock.turn();
        assert!(calls.live.borrow().is_none());
        assert_eq!(*calls.last.borrow(), json!({ "phase": "idle", "ended": null, "serial": 1 }));
        assert!(dock.app.find("role:button \"Call Ada\"").is_some(), "{}", dock.app.tree());

        // The main window opens again: a call from it is placed, pumped by the dock, and shown in both.
        let mut main = Window::main(&calls);
        assert_eq!(calls.pump.get(), Some(dock.seat));
        main.app.click("role:button \"Call Otto\"");
        main.turn();
        assert_eq!(placed.borrow().len(), 2);
        goes(&placed, 1, "listening");
        dock.turn();
        main.turn();
        assert!(main.app.find("#voice-callee >> \"Otto\"").is_some(), "{}", main.app.tree());
        assert!(dock.app.find("role:button \"End the call with Otto\"").is_some(), "{}", dock.app.tree());

        // The dock is turned off beside it: the pump goes back to the main window, with the call.
        dock.close(&calls);
        assert_eq!(calls.pump.get(), Some(main.seat));
        ends(&placed, 1, Some("connectionLost"));
        main.turn();
        assert!(calls.live.borrow().is_none());
        assert_eq!(calls.last.borrow()["ended"], "connectionLost");
        assert_eq!(main.app.error(), None);
    }

    #[test]
    fn the_dock_starts_a_call_with_the_main_window_closed() {
        let (calls, placed, asking) = calls();
        // The dock alone: the app's window was closed over it. What Settings chose there is still what it calls with.
        calls.choose(&json!({ "host": "", "voice": "cedar" }));
        let mut dock = Window::dock(&calls);
        assert_eq!(calls.pump.get(), Some(dock.seat));
        assert!(dock.app.find("role:button \"Call Ada\"").is_some(), "{}", dock.app.tree());
        dock.app.click("#dock-call");
        dock.turn();
        assert_eq!(placed.borrow().len(), 1, "{}", dock.app.tree());
        {
            let placed = placed.borrow();
            assert_eq!(with(&placed[0]), Some(wire::Target::AgentId("ada".into())));
            assert_eq!((placed[0].host.as_deref(), placed[0].voice.as_deref()), (Some("mac"), Some("cedar")));
        }
        // It shows as a call at once, and live once the line says so.
        assert!(dock.app.find("role:button \"End the call with Ada\"").is_some(), "{}", dock.app.tree());
        goes(&placed, 0, "listening");
        dock.turn();
        assert_eq!(calls.last.borrow()["phase"], "active");
        // A call that fails is over in the dock too, and the next one can be placed.
        ends(&placed, 0, Some("hostUnavailable"));
        dock.turn();
        assert!(calls.live.borrow().is_none());
        assert!(dock.app.find("role:button \"Call Ada\"").is_some(), "{}", dock.app.tree());

        // A window that closes while its call is still being placed (the microphone is asked for) leaves no call
        // behind: the dock, which pumps, says it is over.
        asking.set(true);
        let mut closing = futures::executor::LocalPool::new();
        {
            use futures::task::LocalSpawnExt;
            let me = calls.clone();
            closing
                .spawner()
                .spawn_local(async move {
                    let _ = me.start(&json!({ "op": "start", "agent": "otto" })).await;
                })
                .unwrap();
        }
        closing.run_until_stalled();
        dock.turn();
        assert!(calls.live.borrow().is_some() && placed.borrow().len() == 1, "asked for, not yet handed over");
        assert!(dock.app.find("role:button \"End the call with Otto\"").is_some(), "{}", dock.app.tree());
        drop(closing);
        dock.turn();
        assert!(calls.live.borrow().is_none(), "the call that was being placed is over");
        assert_eq!(placed.borrow().len(), 1);
        assert!(dock.app.find("role:button \"Call Ada\"").is_some(), "{}", dock.app.tree());
        assert_eq!(dock.app.error(), None);
    }

    #[test]
    fn an_agent_is_called_from_its_seat_its_page_and_the_head_of_its_chat() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let (mut app, state) = pages(asked.clone());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.use_office");
        app.host.run_command("agents_page.open");
        app.frames(30);
        assert_eq!(app.error(), None);
        let named = |asked: &Rc<RefCell<Vec<Json>>>| {
            asked.borrow().last().map(|args| (args["op"].clone(), args["agent"].clone(), args["chat"].clone()))
        };
        let start = |agent: &str| Some((json!("start"), json!(agent), Json::Null));
        // With a chief, a call that names nobody is one with the chief, and the sidebar says so.
        assert!(app.texts().iter().any(|t| t == "Talk to Ada"), "{:?}", app.texts());

        // A seat's own button calls its agent; the seat itself still opens the page.
        app.click("role:button \"Call Otto\"");
        app.frames(10);
        assert_eq!(named(&asked), start("otto"));
        assert!(app.find("role:button \"Call Retired\"").is_none(), "an archived agent has no seat to call from");
        // The seat opens the agent's main chat, its first tab, under the agent's head, whose call calls it.
        app.click("role:button \"Scout, Needs you\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        assert!(app.find("#agent-head >> role:tab \"Chat\"").is_some(), "{}", app.tree());
        assert!(app.find("#titlebar-call").is_none(), "the head calls, not the title bar beside it");
        app.click("#agent-call");
        app.frames(10);
        assert_eq!(named(&asked), start("scout"));

        // The call's card says who it is with, by face and by name.
        state.set(json_value(&json!({
            "phase": "active", "orb": "listening", "work": "idle", "muted": false,
            "agent": "scout", "direct": false, "serial": 1,
        })));
        app.frames(20);
        assert_eq!(app.error(), None);
        assert!(app.find("#voice-callee >> \"Scout\"").is_some(), "{}", app.tree());
        let texts = app.texts();
        assert!(texts.iter().any(|t| t == "Ask Scout how its work stands, or hand it something new."), "{texts:?}");

        // Called again while that call lasts, Scout is the call there is: nothing is asked. (Somebody else is asked
        // for at once, and the call hangs up and dials: `calling_somebody_else_hangs_up_and_dials_again…`.)
        app.click("#agent-call");
        app.frames(10);
        assert_eq!(asked.borrow().len(), 2, "{:?}", asked.borrow());

        // A call that could not name its agent to an old voice device says what to do about it.
        state.set(json_value(&json!({ "phase": "idle", "ended": "updateHost", "serial": 2 })));
        app.frames(20);
        assert!(app.find("#voice-card").is_none(), "{}", app.tree());
        assert!(app.texts().iter().any(|t| t.contains("Update Wavex there")), "{:?}", app.texts());

        // Its page calls it too: the same head over its tasks.
        app.click("#agent-head >> role:tab \"Tasks\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        assert!(app.find("#agent-page").is_some(), "{}", app.tree());
        app.click("#agent-call");
        app.frames(10);
        assert_eq!(named(&asked), start("scout"));
        assert_eq!(asked.borrow().len(), 3);
        assert_eq!(app.error(), None);
    }

    /// `ui/tests/voice_call.test.luau`, which CI runs with `zgx test ui`: the card and the sidebar's foot through a call, who it is with, and how it ends.
    #[test]
    fn the_voice_call_luau_suite_passes() {
        let ui = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
        let mut said = Vec::new();
        let report = zgx_script::test_runner::run(&ui, Some("voice call:"), |outcome| {
            if let Some(failure) = &outcome.failure {
                said.push(format!("{}: {failure}", outcome.name));
            }
        })
        .expect("the voice suite runs");
        assert!(report.outcomes.len() >= 11, "only {} tests matched", report.outcomes.len());
        assert_eq!(report.failed(), 0, "{}", said.join("\n"));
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
