pub mod lists;
pub mod manager;
pub mod rpc;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use serde_json::{Value as Json, json};
use zgx_desktop::{TaskSpawner, WindowContext, WindowHandle};

use manager::{Config, Spawner};
use rpc::{DialError, Rpc};

const CONNECT_WAIT: Duration = Duration::from_secs(20);
const PREVIOUS_PORT_PROBE: Duration = Duration::from_secs(5);

type Listener = Rc<dyn Fn(&Rpc)>;
type Work = std::pin::Pin<Box<dyn std::future::Future<Output = ()>>>;

pub async fn local_device(rpc: &Rpc) -> Option<String> {
    ask_until_answered(
        || rpc.call("LocalDevice", json!({})),
        || rpc.is_closed(),
        |wait| Box::pin(zgx::timer::sleep(wait)),
    )
    .await
}

async fn ask_until_answered<A, AF>(
    ask: A,
    closed: impl Fn() -> bool,
    sleep: impl Fn(Duration) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>>,
) -> Option<String>
where
    A: Fn() -> AF,
    AF: std::future::Future<Output = Result<Json, String>>,
{
    let mut wait = Duration::from_millis(250);
    loop {
        if closed() {
            return None;
        }
        if let Ok(answer) = ask().await
            && let Some(id) = answer["deviceId"].as_str()
        {
            return Some(id.to_owned());
        }
        sleep(wait).await;
        wait = (wait * 2).min(Duration::from_secs(5));
    }
}

pub struct Engine {
    config: Result<Config, manager::Refusal>,
    rpc: RefCell<Option<Rpc>>,
    port: Cell<Option<u16>>,
    scope: RefCell<Option<String>>,
    signed_in: Cell<bool>,
    restarting: Cell<bool>,
    listeners: RefCell<Vec<Listener>>,
    answered: Cell<bool>,
    down_since: Cell<Instant>,
    unreachable_listeners: RefCell<Vec<Rc<dyn Fn()>>>,
    tasks: RefCell<Option<Rc<dyn Fn(Work)>>>,
    supervising: Cell<bool>,
    /// The window whose tasks keep the connection. Its tasks end with it, so once it has closed another window's take
    /// the keeping over.
    supervised_on: RefCell<Option<WindowHandle>>,
    /// Which keeping of the connection is the one: a window's tasks go a moment after it says it closed, and what
    /// took over by then is not ended by their going.
    supervision: Cell<u64>,
    spawner: RefCell<Spawner>,
}

thread_local! {
    static ENGINE: Rc<Engine> = Rc::new(Engine::new());
}

pub fn data_dir() -> Option<std::path::PathBuf> {
    get().data_dir()
}

pub fn get() -> Rc<Engine> {
    ENGINE.with(Rc::clone)
}

pub fn install(cx: &mut WindowContext) {
    keep_on(cx.tasks.clone(), cx.window.clone());
}

/// Runs the engine's work on `tasks`, of `window`, which is open, and keeps
/// its connection there unless a window that is still open keeps it: the
/// dock outlives the main window, and the main window a dock that is turned
/// off. A window says so as it closes, before its tasks go, and nothing
/// waits for them to have gone: the connection they kept is let go of here.
pub fn keep_on(tasks: TaskSpawner, window: WindowHandle) {
    let engine = get();
    let on = tasks.clone();
    *engine.tasks.borrow_mut() = Some(Rc::new(move |work| on.spawn(work)));
    let kept = engine.supervising.get();
    let orphaned = engine.supervised_on.borrow().as_ref().is_none_or(WindowHandle::is_closed);
    if !takes_over(kept, orphaned) {
        return;
    }
    if kept {
        engine.let_go();
    }
    let turn = engine.supervision.get() + 1;
    engine.supervision.set(turn);
    engine.supervising.set(true);
    *engine.supervised_on.borrow_mut() = Some(window);
    tasks.spawn(engine.clone().supervise(turn));
}

/// The engine's work and its connection on a test's own tasks, with no window.
#[cfg(test)]
pub fn keep_without_window(spawn: impl Fn(Work) + 'static) {
    let engine = get();
    let spawn: Rc<dyn Fn(Work)> = Rc::new(spawn);
    *engine.tasks.borrow_mut() = Some(spawn.clone());
    let turn = engine.supervision.get() + 1;
    engine.supervision.set(turn);
    engine.supervising.set(true);
    spawn(Box::pin(engine.clone().supervise(turn)));
}

/// Whether a window starts keeping the connection: nothing keeps it, or what
/// kept it ran on a window that has closed.
fn takes_over(kept: bool, orphaned: bool) -> bool {
    !kept || orphaned
}

pub fn start_ahead() {
    let engine = get();
    if let Ok(config) = &engine.config
        && !wavex_launch::data_dir_held(&config.data_dir)
    {
        engine.spawner.borrow_mut().start_if_due(config);
    }
}

/// Starts the engine as `start_ahead` does, and returns once the start was made: for a launch that ends right
/// after it (the start at sign-in with no dock), whose engine runs on without the app.
pub fn start_before_leaving() {
    let engine = get();
    if let Ok(config) = &engine.config
        && !wavex_launch::data_dir_held(&config.data_dir)
    {
        manager::start_now(config);
    }
}

struct Supervising(Rc<Engine>, u64);

impl Drop for Supervising {
    fn drop(&mut self) {
        // One whose window closed after another took over ends nothing of the other's.
        if self.0.supervision.get() == self.1 {
            self.0.supervising.set(false);
            self.0.let_go();
        }
    }
}

impl Engine {
    fn new() -> Self {
        let account = crate::auth::endpoint();
        let config = Config::from_env(&account.edge, &account.client, account.port);
        match &config {
            Ok(config) => eprintln!("wavex-zgx: engine: {}", config.describe()),
            Err(why) => eprintln!("wavex-zgx: engine: refused ({why}); nothing that needs it works"),
        }
        Self {
            config,
            rpc: RefCell::default(),
            port: Cell::new(None),
            scope: RefCell::default(),
            signed_in: Cell::new(false),
            restarting: Cell::new(false),
            listeners: RefCell::default(),
            answered: Cell::new(false),
            down_since: Cell::new(Instant::now()),
            unreachable_listeners: RefCell::default(),
            tasks: RefCell::default(),
            supervising: Cell::new(false),
            supervised_on: RefCell::default(),
            supervision: Cell::new(0),
            spawner: RefCell::new(Spawner::new()),
        }
    }

    /// The connection is no longer kept: whoever asks waits for the next one.
    fn let_go(&self) {
        self.rpc.borrow_mut().take();
        self.down_since.set(Instant::now());
    }

    pub fn started_engine(&self) -> bool {
        self.spawner.borrow().starting()
    }

    pub fn ipc_endpoint(&self) -> Option<(u16, std::path::PathBuf)> {
        self.config.as_ref().ok().map(|c| (self.port.get().unwrap_or(c.port), c.data_dir.clone()))
    }

    pub fn config(&self) -> Option<&Config> {
        self.config.as_ref().ok()
    }

    pub async fn stop(&self) -> Result<(), String> {
        let Some(rpc) = self.rpc.borrow().clone() else {
            return Err("offline".into());
        };
        match rpc.call("StopEngine", json!({})).await {
            Ok(_) => Ok(()),
            Err(error) if error == "closed" => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub fn current(&self) -> Option<Rpc> {
        self.rpc.borrow().clone()
    }

    pub fn data_dir(&self) -> Option<std::path::PathBuf> {
        self.config.as_ref().ok().map(|c| c.data_dir.clone())
    }

    pub fn spawn(&self, work: impl std::future::Future<Output = ()> + 'static) {
        let tasks = self.tasks.borrow().clone();
        if let Some(tasks) = tasks {
            tasks(Box::pin(work));
        }
    }

    pub fn on_connect(&self, listener: impl Fn(&Rpc) + 'static) {
        let listener: Listener = Rc::new(listener);
        self.listeners.borrow_mut().push(listener.clone());
        let current = self.rpc.borrow().clone();
        if let Some(rpc) = current {
            listener(&rpc);
        }
    }

    pub fn on_unreachable(&self, listener: impl Fn() + 'static) {
        self.unreachable_listeners.borrow_mut().push(Rc::new(listener));
    }

    pub fn unreachable(&self) -> bool {
        says_unreachable(self.config.is_err(), self.answered.get(), self.can_start(), self.down_since.get().elapsed())
    }

    pub fn can_start(&self) -> bool {
        self.config.as_ref().is_ok_and(|config| config.startable().is_some())
    }

    pub async fn connection(&self, wait: Duration) -> Option<Rpc> {
        let until = Instant::now() + wait;
        loop {
            if let Some(rpc) = self.rpc.borrow().clone().filter(|rpc| !rpc.is_closed()) {
                return Some(rpc);
            }
            if self.config.is_err() || Instant::now() >= until {
                return None;
            }
            zgx::timer::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn connection_for_call(&self) -> Option<Rpc> {
        let until = Instant::now() + CONNECT_WAIT;
        loop {
            if let Some(rpc) = self.rpc.borrow().clone().filter(|rpc| !rpc.is_closed()) {
                return Some(rpc);
            }
            let waiting = keeps_waiting(self.answered.get(), self.can_start());
            if self.config.is_err() || (!waiting && Instant::now() >= until) {
                return None;
            }
            zgx::timer::sleep(Duration::from_millis(100)).await;
        }
    }

    pub async fn call(&self, method: &str, params: Json) -> Result<Json, String> {
        let Some(rpc) = self.connection_for_call().await else {
            return Err("offline".into());
        };
        rpc.call(method, params).await
    }

    pub async fn call_soon(&self, method: &str, params: Json) -> Result<Json, String> {
        let Some(rpc) = self.connection(CONNECT_WAIT).await else {
            return Err("offline".into());
        };
        rpc.call(method, params).await
    }

    pub fn session(&self, signed_in: bool) {
        self.signed_in.set(signed_in);
        self.follow_session();
    }

    pub fn keeps_chats_local(&self) -> bool {
        self.data_dir().is_some_and(|dir| wavex_proto::keeps_chats_local(&dir))
    }

    pub fn keep_chats_local(&self, on: bool) -> Result<(), String> {
        let dir = self.data_dir().ok_or("offline")?;
        wavex_proto::set_keep_chats_local(&dir, on).map_err(|error| error.to_string())?;
        self.follow_session();
        Ok(())
    }

    fn follow_session(&self) {
        let scope = self.scope.borrow().clone();
        let keep_local = self.keeps_chats_local();
        if self.restarting.get() || !manager::needs_restart(scope.as_deref(), self.signed_in.get(), keep_local) {
            return;
        }
        let Some(rpc) = self.rpc.borrow().clone() else {
            return;
        };
        self.restarting.set(true);
        if keep_local {
            eprintln!("wavex-zgx: engine: chats kept on this device; starting it again on the local workspace");
        } else {
            eprintln!("wavex-zgx: engine: signed in on a local workspace; starting it again to sync");
        }
        self.spawn(async move {
            if let Err(error) = rpc.call("StopEngine", json!({})).await
                && error != "closed"
            {
                eprintln!("wavex-zgx: engine: didn't stop: {error}");
            }
        });
    }

    async fn supervise(self: Rc<Self>, turn: u64) {
        let _supervising = Supervising(self.clone(), turn);
        let Ok(config) = &self.config else {
            return;
        };
        let mut delay = Duration::from_millis(250);
        let mut said = None::<String>;
        let mut said_unreachable = false;
        let mut refused = None::<Option<String>>;
        let mut probed = None::<Instant>;
        loop {
            let token = rpc::read_token(&config.data_dir);
            let stale = refused.as_ref() == Some(&token);
            let mut refused_now = false;
            if !wavex_launch::data_dir_held(&config.data_dir) {
                self.spawner.borrow_mut().start_if_due(config);
            }
            // Its window is closing and another's tasks keep the connection now: this one is done.
            if self.supervision.get() != turn {
                return;
            }
            let mut dialed = rpc::connect(config.port, token.clone()).await.map(|rpc| (rpc, config.port));
            let left_behind = matches!(dialed, Err(DialError::Refused))
                && wavex_launch::data_dir_held(&config.data_dir)
                && !self.spawner.borrow().starting()
                && probed.is_none_or(|at: Instant| at.elapsed() >= PREVIOUS_PORT_PROBE);
            if left_behind && let Some(previous) = config.previous_port() {
                probed = Some(Instant::now());
                if let Ok(rpc) = rpc::connect(previous, token.clone()).await {
                    eprintln!("wavex-zgx: engine: this data's engine still answers on port {previous}, where 2.0.0 started it");
                    dialed = Ok((rpc, previous));
                }
            }
            if self.supervision.get() != turn {
                return;
            }
            match dialed {
                Ok((rpc, port)) => {
                    zgx::profile::mark("engine IPC connected");
                    self.port.set(Some(port));
                    delay = Duration::from_millis(250);
                    said = None;
                    said_unreachable = false;
                    refused = None;
                    self.answered.set(true);
                    eprintln!("wavex-zgx: engine: connected");
                    *self.rpc.borrow_mut() = Some(rpc.clone());
                    self.scope.borrow_mut().take();
                    self.restarting.set(false);
                    let (me, info) = (self.clone(), rpc.clone());
                    self.spawn(async move {
                        if let Ok(answer) = info.call("EngineInfo", json!({})).await {
                            *me.scope.borrow_mut() = answer["workspaceScope"].as_str().map(Into::into);
                            me.follow_session();
                        }
                    });
                    let listeners = self.listeners.borrow().clone();
                    for listener in listeners {
                        listener(&rpc);
                    }
                    zgx::profile::mark("engine listeners installed");
                    let reason = rpc.pump().await;
                    if self.supervision.get() != turn {
                        return;
                    }
                    self.let_go();
                    eprintln!("wavex-zgx: engine: connection ended ({reason})");
                }
                Err(DialError::Refused) => {
                    refused = None;
                    let mut spawner = self.spawner.borrow_mut();
                    if spawner.start_if_due(config) || spawner.held() || spawner.starting() {
                        delay = Duration::from_millis(100);
                    }
                }
                Err(DialError::Unauthorized) => {
                    if stale && said.as_deref() != Some(STALE_TOKEN) {
                        eprintln!(
                            "wavex-zgx: engine: {STALE_TOKEN} ({}): trying it again less often",
                            config.data_dir.join("ipc-token").display()
                        );
                        said = Some(STALE_TOKEN.to_string());
                    }
                    refused = Some(token);
                    refused_now = true;
                }
                Err(DialError::Other(error)) => {
                    refused = None;
                    if said.as_deref() != Some(&error) {
                        eprintln!("wavex-zgx: engine: can't connect: {error}");
                        said = Some(error);
                    }
                }
            }
            if !said_unreachable && self.rpc.borrow().is_none() && self.unreachable() {
                said_unreachable = true;
                let listeners = self.unreachable_listeners.borrow().clone();
                for listener in listeners {
                    listener();
                }
            }
            let waited = Instant::now();
            loop {
                zgx::timer::sleep(delay.min(TOKEN_LOOK)).await;
                let changed = refused.as_ref().is_some_and(|was| *was != rpc::read_token(&config.data_dir));
                if changed || waited.elapsed() >= delay {
                    break;
                }
            }
            delay = next_delay(delay, stale && refused_now);
        }
    }
}

const STALE_TOKEN: &str = "the engine refuses this window's token";
const TOKEN_LOOK: Duration = Duration::from_secs(3);
const STALE_TOKEN_WAIT: Duration = Duration::from_secs(60);

fn next_delay(delay: Duration, stale_token: bool) -> Duration {
    (delay * 2).min(if stale_token { STALE_TOKEN_WAIT } else { Duration::from_secs(3) })
}

fn keeps_waiting(answered: bool, startable: bool) -> bool {
    !answered && startable
}

fn says_unreachable(refused: bool, answered: bool, startable: bool, down_for: Duration) -> bool {
    refused || (!keeps_waiting(answered, startable) && down_for >= CONNECT_WAIT)
}

pub fn outcome(error: &str) -> &'static str {
    let lower = error.to_ascii_lowercase();
    if error == "offline" || error == "closed" || lower.contains("unreachable") {
        "offline"
    } else if lower.contains("signed out") || lower.contains("signed-in") || lower.contains("sign in") {
        "signed_out"
    } else {
        "failed"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(3600);

    #[test]
    fn a_window_keeps_the_connection_when_nothing_does_or_what_did_closed() {
        assert!(takes_over(false, true), "the first window");
        assert!(takes_over(false, false), "the keeping ended, its window still open");
        assert!(takes_over(true, true), "the window that kept it closed: no waiting for its tasks to go");
        assert!(!takes_over(true, false), "a window that is open keeps it");
    }

    fn run<T>(future: impl std::future::Future<Output = T>) -> T {
        let mut future = std::pin::pin!(future);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        loop {
            if let std::task::Poll::Ready(out) = future.as_mut().poll(&mut cx) {
                return out;
            }
        }
    }

    #[test]
    fn this_device_is_asked_for_until_the_engine_answers() {
        let asks = Cell::new(0);
        let waits = RefCell::new(Vec::new());
        let here = run(ask_until_answered(
            || {
                asks.set(asks.get() + 1);
                let answer = match asks.get() {
                    1 => Err("closed".to_owned()),
                    2 => Ok(json!({})),
                    3 => Err("timed out".to_owned()),
                    _ => Ok(json!({ "deviceId": "mac" })),
                };
                std::future::ready(answer)
            },
            || false,
            |wait| {
                waits.borrow_mut().push(wait);
                Box::pin(std::future::ready(()))
            },
        ));
        assert_eq!(here.as_deref(), Some("mac"));
        assert_eq!(asks.get(), 4);
        assert_eq!(
            *waits.borrow(),
            [250, 500, 1000].map(Duration::from_millis).to_vec()
        );

        let closed = run(ask_until_answered(
            || std::future::ready(Err("closed".to_owned())),
            || true,
            |_| Box::pin(std::future::ready(())),
        ));
        assert_eq!(closed, None);
    }

    #[test]
    fn a_token_refused_again_is_dialled_less_often() {
        let dials_in_ten_minutes = |stale: bool| {
            let (mut delay, mut at, mut dials) = (Duration::from_millis(250), Duration::ZERO, 0);
            while at < Duration::from_secs(600) {
                dials += 1;
                at += delay;
                delay = next_delay(delay, stale);
            }
            dials
        };
        assert!(dials_in_ten_minutes(false) >= 195, "an engine starting is retried as before");
        assert!(dials_in_ten_minutes(true) <= 20, "{} dials", dials_in_ten_minutes(true));
        assert_eq!(next_delay(Duration::from_secs(3), false), Duration::from_secs(3));
        assert_eq!(next_delay(Duration::from_secs(40), true), STALE_TOKEN_WAIT);
    }

    #[test]
    fn a_launch_keeps_waiting_for_an_engine_it_can_start() {
        assert!(keeps_waiting(false, true));
        assert!(!says_unreachable(false, false, true, LONG));
    }

    #[test]
    fn nothing_waits_for_an_engine_that_can_t_come() {
        assert!(!keeps_waiting(false, false));
        assert!(!says_unreachable(false, false, false, Duration::ZERO));
        assert!(says_unreachable(false, false, false, CONNECT_WAIT));
        assert!(says_unreachable(true, false, true, Duration::ZERO));
    }

    #[test]
    fn losing_an_engine_that_answered_is_said_after_a_while() {
        assert!(!keeps_waiting(true, true));
        assert!(!says_unreachable(false, true, true, Duration::from_secs(1)));
        assert!(says_unreachable(false, true, true, CONNECT_WAIT));
    }
}
