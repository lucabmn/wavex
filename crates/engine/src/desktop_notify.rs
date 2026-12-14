use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wavex_proto::view::{Indicator, effective_indicator};
use wavex_proto::{
    Chat, ConnectivityState, HarnessUpdatePhase, HarnessUpdateStatus, Session, TeamState,
};

static ENABLED: AtomicBool = AtomicBool::new(false);

const DONE_SETTLE: chrono::Duration = chrono::Duration::seconds(2);

pub fn enable() {
    ENABLED.store(true, Ordering::SeqCst);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ping {
    Done,
    Request,
    Attention,
}

#[derive(Debug, Clone)]
pub struct SessionNotificationState {
    indicator: Indicator,
    last_completed_turn: Option<String>,
    fresh: bool,
}

impl SessionNotificationState {
    pub fn new(session: &Session, now: chrono::DateTime<chrono::Utc>) -> Self {
        Self {
            indicator: effective_indicator(Some(session), now),
            last_completed_turn: session.last_completed_turn.clone(),
            fresh: now
                .signed_duration_since(session.updated_at)
                .num_milliseconds()
                <= wavex_proto::view::SESSION_STALE_MS,
        }
    }

    pub fn ping_since(&self, prev: &Self, send_pending: bool) -> Option<Ping> {
        if self.indicator == Indicator::Errored && prev.indicator != Indicator::Errored {
            return Some(Ping::Attention);
        }
        if self.indicator == Indicator::AwaitingInput && prev.indicator != Indicator::AwaitingInput
        {
            return Some(Ping::Request);
        }
        if !send_pending
            && self.fresh
            && self.last_completed_turn.is_some()
            && self.last_completed_turn != prev.last_completed_turn
        {
            return Some(Ping::Done);
        }
        None
    }
}

pub fn connectivity_ping_since(
    current: ConnectivityState,
    previous: ConnectivityState,
) -> Option<Ping> {
    let degraded = matches!(
        current,
        ConnectivityState::Offline | ConnectivityState::Reconnecting
    );
    let was_degraded = matches!(
        previous,
        ConnectivityState::Offline | ConnectivityState::Reconnecting
    );
    (degraded && !was_degraded).then_some(Ping::Attention)
}

#[derive(Debug, Default)]
pub struct ConnectivityNotificationState {
    previous: Option<ConnectivityState>,
    first_observed_at: Option<Instant>,
    armed: bool,
}

impl ConnectivityNotificationState {
    const STARTUP_QUIET: Duration = Duration::from_secs(5);

    pub fn update(
        &mut self,
        current: ConnectivityState,
        observed: bool,
        now: Instant,
    ) -> Option<Ping> {
        if !observed {
            *self = Self::default();
            return None;
        }
        let first = *self.first_observed_at.get_or_insert(now);
        let previous = self.previous.replace(current);
        if !self.armed {
            if now.duration_since(first) >= Self::STARTUP_QUIET {
                self.armed = true;
                return previous.and_then(|previous| connectivity_ping_since(current, previous));
            }
            return None;
        }
        previous.and_then(|previous| connectivity_ping_since(current, previous))
    }
}

#[derive(Clone, Default)]
pub struct ViewportFocus(Arc<Mutex<HashMap<String, Instant>>>);

impl ViewportFocus {
    pub const TTL: Duration = Duration::from_secs(45);

    pub fn set(&self, viewport: &str, focused: bool) {
        self.set_at(viewport, focused, Instant::now());
    }

    fn set_at(&self, viewport: &str, focused: bool, now: Instant) {
        let mut map = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if focused {
            map.insert(viewport.to_owned(), now);
        } else {
            map.remove(viewport);
        }
    }

    pub fn any(&self) -> bool {
        self.any_at(Instant::now())
    }

    fn any_at(&self, now: Instant) -> bool {
        let mut map = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.retain(|_, at| now.saturating_duration_since(*at) < Self::TTL);
        !map.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Prefs {
    enabled: bool,
    background_only: bool,
    agent_updates: bool,
}

impl Prefs {
    fn read(data_dir: &Path) -> Self {
        let value = std::fs::read(data_dir.join("ui-settings.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
        Self::from_value(value.as_ref())
    }

    fn from_value(value: Option<&serde_json::Value>) -> Self {
        let flag = |key: &str| {
            value
                .and_then(|v| v.get(key))
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
        };
        Self {
            enabled: flag("notificationsEnabled"),
            background_only: flag("notificationsBackgroundOnly"),
            agent_updates: flag("agentUpdateNotifications"),
        }
    }
}

pub(crate) fn asked_outcome(
    prefs_enabled: bool,
    background_only: bool,
    focused: bool,
    desktop: bool,
) -> &'static str {
    if !desktop {
        "unavailable"
    } else if !prefs_enabled {
        "off"
    } else if background_only && focused {
        "held"
    } else {
        "posted"
    }
}

pub(crate) fn post_asked(
    data_dir: &Path,
    focus: &ViewportFocus,
    title: &str,
    body: &str,
    target: Option<&str>,
) -> &'static str {
    let prefs = Prefs::read(data_dir);
    let outcome = asked_outcome(prefs.enabled, prefs.background_only, focus.any(), enabled());
    if outcome == "posted" {
        wavex_notify::post(title, body, target);
    }
    outcome
}

pub(crate) fn post_for(
    data_dir: &Path,
    focus: &ViewportFocus,
    source: &str,
    title: &str,
    body: &str,
    session: Option<&str>,
) -> &'static str {
    static PACE: std::sync::LazyLock<Mutex<HashMap<String, std::collections::VecDeque<Instant>>>> =
        std::sync::LazyLock::new(Default::default);
    let body: String = body.chars().take(500).collect();
    let paced = {
        let mut pace = PACE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        !asked_in_time(pace.entry(source.to_owned()).or_default(), Instant::now())
    };
    if paced {
        return "paced";
    }
    let target = session.filter(|s| !s.is_empty() && s.len() <= 200);
    post_asked(data_dir, focus, title, &body, target)
}

pub(crate) fn asked_in_time(
    history: &mut std::collections::VecDeque<Instant>,
    now: Instant,
) -> bool {
    while history
        .front()
        .is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(60))
    {
        history.pop_front();
    }
    let apart = history
        .back()
        .is_none_or(|at| now.duration_since(*at) >= ASKED_APART);
    if apart && history.len() < ASKED_PER_MINUTE {
        history.push_back(now);
        return true;
    }
    false
}

pub(crate) const ASKED_PER_MINUTE: usize = 4;
pub(crate) const ASKED_APART: Duration = Duration::from_secs(5);

const VERSIONLESS: &str = "versionless";

fn versionless_key(device: &str, harness: wavex_proto::HarnessId) -> String {
    format!("{device}:{harness:?}:{VERSIONLESS}")
}

fn update_key(device: &str, status: &HarnessUpdateStatus) -> Option<String> {
    if status.phase != HarnessUpdatePhase::Available {
        return None;
    }
    Some(match status.latest_version.as_deref() {
        Some(version) => format!("{device}:{:?}:{version}", status.harness),
        None => versionless_key(device, status.harness),
    })
}

type Post = Box<dyn Fn(&str, &str, Option<&str>) + Send>;

struct Notifier {
    data_dir: PathBuf,
    device: String,
    focus: ViewportFocus,
    post: Post,
    baselines: HashMap<String, SessionNotificationState>,
    settling: HashMap<String, (String, chrono::DateTime<chrono::Utc>)>,
    team_ids: HashSet<String>,
    connectivity: ConnectivityNotificationState,
    updates_seen: HashSet<String>,
}

impl Notifier {
    fn new(data_dir: PathBuf, device: String, focus: ViewportFocus, post: Post) -> Self {
        Self {
            data_dir,
            device,
            focus,
            post,
            baselines: HashMap::new(),
            settling: HashMap::new(),
            team_ids: HashSet::new(),
            connectivity: ConnectivityNotificationState::default(),
            updates_seen: HashSet::new(),
        }
    }

    fn allowed(&self) -> Option<Prefs> {
        let prefs = Prefs::read(&self.data_dir);
        (prefs.enabled && !(prefs.background_only && self.focus.any())).then_some(prefs)
    }

    fn sessions(
        &mut self,
        sessions: &[Session],
        chats: &[Chat],
        now: chrono::DateTime<chrono::Utc>,
    ) {
        let mut due = Vec::new();
        for session in sessions {
            let status = SessionNotificationState::new(session, now);
            let chat = chats.iter().find(|chat| chat.id == session.chat_id);
            let prev = self
                .baselines
                .insert(session.chat_id.clone(), status.clone());
            if !chat.is_some_and(Chat::is_top_level) {
                continue;
            }
            if status.indicator != Indicator::None {
                self.settling.remove(&session.chat_id);
            }
            if let Some(prev) = prev
                && let Some(ping) = status.ping_since(&prev, false)
            {
                let title = chat
                    .and_then(|chat| chat.title.clone())
                    .unwrap_or_else(|| "New session".into());
                match ping {
                    Ping::Done if status.indicator == Indicator::Working => {}
                    Ping::Done => {
                        self.settling
                            .insert(session.chat_id.clone(), (title, now + DONE_SETTLE));
                    }
                    _ => due.push((title, ping, session.chat_id.clone())),
                }
            }
        }
        self.post_due(due);
    }

    fn next_settled(&self) -> Option<chrono::DateTime<chrono::Utc>> {
        self.settling.values().map(|(_, at)| *at).min()
    }

    fn flush(&mut self, now: chrono::DateTime<chrono::Utc>) {
        let stood: Vec<String> = self
            .settling
            .iter()
            .filter(|(_, (_, at))| *at <= now)
            .map(|(chat, _)| chat.clone())
            .collect();
        let due = stood
            .into_iter()
            .filter_map(|chat| {
                let (title, _) = self.settling.remove(&chat)?;
                Some((title, Ping::Done, chat))
            })
            .collect();
        self.post_due(due);
    }

    fn post_due(&mut self, due: Vec<(String, Ping, String)>) {
        if due.is_empty() || self.allowed().is_none() {
            return;
        }
        for (title, ping, chat_id) in due {
            let body = match ping {
                Ping::Done => "Run finished",
                Ping::Request => "Waiting on your input",
                Ping::Attention => "Run failed",
            };
            tracing::info!(chat = %chat_id, body, "desktop banner");
            (self.post)(&title, body, Some(&chat_id));
        }
    }

    fn connectivity(&mut self, state: ConnectivityState, now: Instant) {
        if self.connectivity.update(state, true, now).is_none() || self.allowed().is_none() {
            return;
        }
        let body = match state {
            ConnectivityState::Offline => "Your device is offline",
            _ => "Wavex is trying to reconnect",
        };
        (self.post)("Connection unavailable", body, None);
    }

    fn unseen_updates(&mut self, statuses: &[HarnessUpdateStatus]) -> Vec<String> {
        for status in statuses {
            if matches!(
                status.phase,
                HarnessUpdatePhase::Current | HarnessUpdatePhase::Updated
            ) {
                self.updates_seen
                    .remove(&versionless_key(&self.device, status.harness));
            }
        }
        statuses
            .iter()
            .filter_map(|status| update_key(&self.device, status))
            .filter(|key| !self.updates_seen.contains(key))
            .collect()
    }

    fn updates(&mut self, statuses: &[HarnessUpdateStatus]) {
        let new = self.unseen_updates(statuses);
        if new.is_empty() {
            return;
        }
        let count = new.len();
        self.updates_seen.extend(new);
        if !self.allowed().is_some_and(|prefs| prefs.agent_updates) {
            return;
        }
        let body = if count == 1 {
            "A coding agent update is ready"
        } else {
            "Coding agent updates are ready"
        };
        (self.post)(
            &format!(
                "{count} agent update{} available",
                if count == 1 { "" } else { "s" }
            ),
            body,
            Some(wavex_notify::AGENT_UPDATES_TARGET),
        );
    }
}

/// A team device can supply arbitrary chat titles. Keep private text and
/// names out of the banner, and never let a team event use a personal
/// chat's title or click target when the two registries share an id.
fn team_chats(team: &TeamState, personal: &HashSet<&str>) -> (Vec<Session>, Vec<Chat>) {
    let mut chats = Vec::new();
    for agent in &team.agents {
        for shown in &agent.chats {
            if shown.started_by_agent() || !shown.chat.is_top_level() || personal.contains(shown.chat.id.as_str()) {
                continue;
            }
            let mut chat = shown.chat.clone();
            chat.title = Some("Team chat".into());
            chats.push(chat);
        }
    }
    let sessions = team
        .sessions
        .iter()
        .filter(|session| chats.iter().any(|chat| chat.id == session.chat_id))
        .cloned()
        .collect();
    (sessions, chats)
}

/// The person's own sessions and chats, with the ones they keep with the
/// team's agents beside them.
fn with_team(
    sessions: &[Session],
    chats: &[Chat],
    team: Option<&TeamState>,
) -> (Vec<Session>, Vec<Chat>) {
    let mut sessions = sessions.to_vec();
    let mut chats = chats.to_vec();
    if let Some(team) = team {
        let personal = chats.iter().map(|chat| chat.id.as_str())
            .chain(sessions.iter().map(|session| session.chat_id.as_str()))
            .collect();
        let (team_sessions, team_chats) = team_chats(team, &personal);
        sessions.extend(team_sessions);
        chats.extend(team_chats);
    }
    (sessions, chats)
}

fn ring(notifier: &mut Notifier, sessions: &[Session], chats: &[Chat], team: Option<&TeamState>) {
    let personal = chats.len();
    let (sessions, chats) = with_team(sessions, chats, team);
    // A withdrawn chat loses its pending banner immediately. When an id
    // changes owners, its first observation is a fresh baseline.
    let team_ids = chats[personal..].iter().map(|chat| chat.id.clone()).collect();
    for id in notifier.team_ids.symmetric_difference(&team_ids) {
        notifier.baselines.remove(id);
        notifier.settling.remove(id);
    }
    notifier.team_ids = team_ids;
    notifier.sessions(&sessions, &chats, chrono::Utc::now());
}

pub(crate) fn spawn(core: &crate::EngineCore, data_dir: PathBuf) -> tokio::task::JoinHandle<()> {
    let mut sessions = core
        .workspace
        .merged_sessions_watch(core.sessions.watch_sessions());
    let mut chats = core.workspace.watch_chats();
    let mut connectivity = core.doc_host.watch_connectivity();
    let mut updates = core.harness_updates.watch();
    // A team's chats ring on the person's own computer, never on one of the
    // team's devices (which keeps no team of its own to be a member of).
    let mut team = core
        .team
        .as_ref()
        .filter(|_| core.workspace.team_device().is_none())
        .map(crate::team_member::TeamMember::watch);
    let mut notifier = Notifier::new(
        data_dir,
        core.device_id.clone(),
        core.viewport_focus.clone(),
        Box::new(wavex_notify::post),
    );
    tokio::spawn(async move {
        const UPDATE_DEBOUNCE: Duration = Duration::from_secs(1);
        let team_now = team.as_mut().map(|team| team.borrow_and_update().clone());
        ring(
            &mut notifier,
            &sessions.borrow_and_update().clone(),
            &chats.borrow_and_update().clone(),
            team_now.as_ref(),
        );
        notifier.connectivity(connectivity.borrow_and_update().state, Instant::now());
        let mut updates_due: Option<tokio::time::Instant> =
            Some(tokio::time::Instant::now() + UPDATE_DEBOUNCE);
        loop {
            let settles_at = notifier.next_settled();
            tokio::select! {
                changed = sessions.changed() => {
                    if changed.is_err() { break; }
                    let sessions = sessions.borrow_and_update().clone();
                    let team_now = team.as_ref().map(|team| team.borrow().clone());
                    ring(&mut notifier, &sessions, &chats.borrow().clone(), team_now.as_ref());
                }
                changed = chats.changed() => {
                    if changed.is_err() { break; }
                    let chats = chats.borrow_and_update().clone();
                    let team_now = team.as_ref().map(|team| team.borrow().clone());
                    ring(&mut notifier, &sessions.borrow().clone(), &chats, team_now.as_ref());
                }
                changed = async {
                    match team.as_mut() {
                        Some(team) => team.changed().await,
                        None => std::future::pending().await,
                    }
                } => {
                    // The team's view gone leaves the rest ringing as before.
                    if changed.is_err() {
                        team = None;
                        ring(&mut notifier, &sessions.borrow().clone(), &chats.borrow().clone(), None);
                        continue;
                    }
                    let team_now = team.as_mut().map(|team| team.borrow_and_update().clone());
                    ring(&mut notifier, &sessions.borrow().clone(), &chats.borrow().clone(), team_now.as_ref());
                }
                changed = connectivity.changed() => {
                    if changed.is_err() { break; }
                    let state = connectivity.borrow_and_update().state;
                    notifier.connectivity(state, Instant::now());
                }
                changed = updates.changed() => {
                    if changed.is_err() { break; }
                    updates.borrow_and_update();
                    updates_due.get_or_insert(tokio::time::Instant::now() + UPDATE_DEBOUNCE);
                }
                _ = async {
                    match settles_at {
                        Some(at) => {
                            let wait = (at - chrono::Utc::now()).to_std().unwrap_or_default();
                            tokio::time::sleep(wait).await;
                        }
                        None => std::future::pending().await,
                    }
                } => {
                    notifier.flush(chrono::Utc::now());
                }
                _ = async {
                    match updates_due {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => {
                    updates_due = None;
                    let statuses = updates.borrow().clone();
                    notifier.updates(&statuses);
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_plugin_s_banner_keeps_to_the_settings_and_its_pace() {
        assert_eq!(asked_outcome(true, false, true, true), "posted");
        assert_eq!(
            asked_outcome(true, true, true, true),
            "held",
            "only when in the background, and a window is in front"
        );
        assert_eq!(asked_outcome(true, true, false, true), "posted");
        assert_eq!(asked_outcome(false, false, false, true), "off");
        assert_eq!(
            asked_outcome(true, false, false, false),
            "unavailable",
            "a server never shows banners"
        );
        let mut history = std::collections::VecDeque::new();
        let t0 = Instant::now();
        assert!(asked_in_time(&mut history, t0));
        assert!(
            !asked_in_time(&mut history, t0 + Duration::from_secs(1)),
            "too soon after the last"
        );
        let mut at = t0;
        for _ in 1..ASKED_PER_MINUTE {
            at += ASKED_APART;
            assert!(asked_in_time(&mut history, at));
        }
        assert!(
            !asked_in_time(&mut history, at + ASKED_APART),
            "a minute's worth"
        );
        assert!(
            asked_in_time(&mut history, t0 + Duration::from_secs(61)),
            "a minute on, one more"
        );
    }

    use super::*;
    use std::sync::{Arc, Mutex};

    fn baseline(indicator: Indicator, turn: Option<&str>) -> SessionNotificationState {
        SessionNotificationState {
            indicator,
            last_completed_turn: turn.map(str::to_owned),
            fresh: true,
        }
    }

    #[test]
    fn interrupted_and_expired_activity_never_ping() {
        let working = baseline(Indicator::Working, Some("old"));
        let idle = baseline(Indicator::None, Some("old"));
        assert_eq!(idle.ping_since(&working, false), None);
        assert_eq!(
            baseline(Indicator::None, None).ping_since(&baseline(Indicator::Working, None), false),
            None
        );
    }

    #[test]
    fn a_run_error_pings_once_and_never_masquerades_as_completion() {
        let working = baseline(Indicator::Working, Some("old"));
        let errored = baseline(Indicator::Errored, Some("failed"));
        assert_eq!(errored.ping_since(&working, false), Some(Ping::Attention));
        assert_eq!(errored.ping_since(&errored, false), None);
    }

    #[test]
    fn durable_connectivity_degradation_pings_once_per_outage() {
        use wavex_proto::ConnectivityState as State;

        assert_eq!(
            connectivity_ping_since(State::Connected, State::Disabled),
            None
        );
        assert_eq!(
            connectivity_ping_since(State::Reconnecting, State::Connected),
            Some(Ping::Attention)
        );
        assert_eq!(
            connectivity_ping_since(State::Offline, State::Reconnecting),
            None
        );
        assert_eq!(
            connectivity_ping_since(State::Connected, State::Offline),
            None
        );
        assert_eq!(
            connectivity_ping_since(State::Offline, State::Connected),
            Some(Ping::Attention)
        );
    }

    #[test]
    fn ordinary_queue_completions_survive_coalesced_working_states() {
        let first = baseline(Indicator::Working, None);
        let second = baseline(Indicator::Working, Some("first"));
        assert_eq!(second.ping_since(&first, false), Some(Ping::Done));
        assert_eq!(second.ping_since(&second, false), None);
        let last = baseline(Indicator::None, Some("second"));
        assert_eq!(last.ping_since(&second, false), Some(Ping::Done));
        assert_eq!(last.ping_since(&last, false), None);
    }

    #[test]
    fn pending_send_consumes_completion_but_preserves_input_requests() {
        let before = baseline(Indicator::Working, None);
        let settled = baseline(Indicator::None, Some("first"));
        assert_eq!(settled.ping_since(&before, true), None);
        assert_eq!(settled.ping_since(&settled, false), None);
        let question = baseline(Indicator::AwaitingInput, Some("first"));
        assert_eq!(question.ping_since(&settled, true), Some(Ping::Request));
        assert_eq!(question.ping_since(&question, false), None);
    }

    #[test]
    fn stale_completion_is_consumed_without_replaying_on_a_heartbeat() {
        let before = baseline(Indicator::Working, None);
        let mut stale = baseline(Indicator::None, Some("old"));
        stale.fresh = false;
        assert_eq!(stale.ping_since(&before, false), None);
        let refreshed = baseline(Indicator::Working, Some("old"));
        assert_eq!(refreshed.ping_since(&stale, false), None);
    }

    #[test]
    fn connectivity_boot_outages_seed_silently_then_later_outages_alert() {
        use wavex_proto::ConnectivityState as State;
        let t0 = Instant::now();

        let mut warm = ConnectivityNotificationState::default();
        assert_eq!(warm.update(State::Disabled, false, t0), None);
        assert_eq!(warm.update(State::Offline, true, t0), None);
        assert_eq!(
            warm.update(State::Connected, true, t0 + Duration::from_secs(6)),
            None
        );
        assert_eq!(
            warm.update(State::Offline, true, t0 + Duration::from_secs(7)),
            Some(Ping::Attention)
        );

        let mut cold = ConnectivityNotificationState::default();
        assert_eq!(cold.update(State::Connected, true, t0), None);
        assert_eq!(
            cold.update(State::Offline, true, t0 + Duration::from_secs(4)),
            None
        );
        assert_eq!(
            cold.update(State::Connected, true, t0 + Duration::from_secs(5)),
            None
        );
        assert_eq!(
            cold.update(State::Reconnecting, true, t0 + Duration::from_secs(6)),
            Some(Ping::Attention)
        );

        let mut healthy = ConnectivityNotificationState::default();
        assert_eq!(healthy.update(State::Connected, true, t0), None);
        assert_eq!(
            healthy.update(State::Offline, true, t0 + Duration::from_secs(6)),
            Some(Ping::Attention)
        );

        assert_eq!(
            healthy.update(State::Disabled, false, t0 + Duration::from_secs(7)),
            None
        );
        assert_eq!(
            healthy.update(State::Offline, true, t0 + Duration::from_secs(7)),
            None
        );
    }

    #[test]
    fn focus_reports_expire_and_clear() {
        let focus = ViewportFocus::default();
        let now = Instant::now();
        assert!(!focus.any_at(now));
        focus.set_at("window", true, now);
        assert!(focus.any_at(now + Duration::from_secs(10)));
        assert!(!focus.any_at(now + ViewportFocus::TTL + Duration::from_secs(1)));
        focus.set_at("window", true, now);
        focus.set_at("window", false, now);
        assert!(!focus.any_at(now));
    }

    #[test]
    fn preferences_default_on_and_read_the_app_settings() {
        assert_eq!(
            Prefs::from_value(None),
            Prefs {
                enabled: true,
                background_only: true,
                agent_updates: true
            }
        );
        let value = serde_json::json!({
            "notificationsEnabled": false,
            "notificationsBackgroundOnly": false,
            "theme": "dark",
        });
        assert_eq!(
            Prefs::from_value(Some(&value)),
            Prefs {
                enabled: false,
                background_only: false,
                agent_updates: true
            }
        );
    }

    type Posted = Arc<Mutex<Vec<(String, String, Option<String>)>>>;

    fn notifier(dir: &Path) -> (Notifier, Posted, ViewportFocus) {
        let posted: Posted = Arc::default();
        let sink = posted.clone();
        let focus = ViewportFocus::default();
        let notifier = Notifier::new(
            dir.to_path_buf(),
            "mac".into(),
            focus.clone(),
            Box::new(move |title, body, target| {
                sink.lock()
                    .unwrap()
                    .push((title.into(), body.into(), target.map(str::to_owned)));
            }),
        );
        (notifier, posted, focus)
    }

    fn session(chat_id: &str, turn: Option<&str>, now: chrono::DateTime<chrono::Utc>) -> Session {
        serde_json::from_value(serde_json::json!({
            "chatId": chat_id,
            "deviceId": "mac",
            "status": "idle",
            "updatedAt": now,
            "lastCompletedTurn": turn,
        }))
        .expect("session fixture")
    }

    fn chat(id: &str, title: &str, parent: Option<&str>) -> Chat {
        let mut chat: Chat = serde_json::from_value(serde_json::json!({
            "id": id,
            "title": title,
            "deviceId": "mac",
            "archived": false,
            "cwd": null,
            "branch": null,
            "checkoutId": null,
            "config": null,
            "lastMessagePreview": null,
            "lastMessageAt": null,
            "createdAt": chrono::Utc::now(),
        }))
        .expect("chat fixture");
        chat.parent_chat_id = parent.map(str::to_owned);
        chat
    }

    #[test]
    fn finished_runs_banner_top_level_chats_unless_focused_or_off() {
        let dir = tempfile::tempdir().unwrap();
        let (mut notifier, posted, focus) = notifier(dir.path());
        let now = chrono::Utc::now();
        let chats = [
            chat("a", "Fix the build", None),
            chat("side", "Side", Some("a")),
        ];
        notifier.sessions(
            &[
                session("a", Some("t1"), now),
                session("side", Some("s1"), now),
            ],
            &chats,
            now,
        );
        assert!(posted.lock().unwrap().is_empty());
        notifier.sessions(
            &[
                session("a", Some("t2"), now),
                session("side", Some("s2"), now),
            ],
            &chats,
            now,
        );
        notifier.flush(now + DONE_SETTLE);
        assert_eq!(
            *posted.lock().unwrap(),
            vec![(
                "Fix the build".into(),
                "Run finished".into(),
                Some("a".into())
            )]
        );
        focus.set("window", true);
        notifier.sessions(&[session("a", Some("t3"), now)], &chats, now);
        notifier.flush(now + DONE_SETTLE);
        assert_eq!(posted.lock().unwrap().len(), 1);
        focus.set("window", false);
        std::fs::write(
            dir.path().join("ui-settings.json"),
            r#"{"notificationsEnabled": false}"#,
        )
        .unwrap();
        notifier.sessions(&[session("a", Some("t4"), now)], &chats, now);
        notifier.flush(now + DONE_SETTLE);
        assert_eq!(posted.lock().unwrap().len(), 1);
    }

    fn working(chat_id: &str, turn: Option<&str>, now: chrono::DateTime<chrono::Utc>) -> Session {
        let mut row = session(chat_id, turn, now);
        row.status = wavex_proto::SessionStatus::Working;
        row.started_at = Some(now);
        row
    }

    #[test]
    fn a_send_steer_or_queued_send_never_rings_finished() {
        let dir = tempfile::tempdir().unwrap();
        let (mut notifier, posted, _) = notifier(dir.path());
        let chats = [chat("a", "Fix the build", None)];
        let t0 = chrono::Utc::now();
        let at = |ms: i64| t0 + chrono::Duration::milliseconds(ms);
        notifier.sessions(&[session("a", Some("t1"), at(0))], &chats, at(0));

        notifier.sessions(&[working("a", Some("t1"), at(10))], &chats, at(10));
        notifier.flush(at(10_000));
        notifier.sessions(&[working("a", Some("t2"), at(20))], &chats, at(20));
        notifier.flush(at(10_000));
        notifier.sessions(&[session("a", Some("t3"), at(30))], &chats, at(30));
        notifier.sessions(&[working("a", Some("t3"), at(200))], &chats, at(200));
        notifier.flush(at(10_000));
        assert!(
            posted.lock().unwrap().is_empty(),
            "rang on a send: {:?}",
            posted.lock().unwrap()
        );

        notifier.sessions(&[session("a", Some("t4"), at(20_000))], &chats, at(20_000));
        notifier.flush(at(30_000));
        notifier.flush(at(40_000));
        assert_eq!(posted.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_question_or_failure_rings_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let (mut notifier, posted, _) = notifier(dir.path());
        let chats = [chat("a", "Fix the build", None)];
        let now = chrono::Utc::now();
        notifier.sessions(&[working("a", Some("t1"), now)], &chats, now);
        let mut asking = working("a", Some("t1"), now);
        asking.status = wavex_proto::SessionStatus::AwaitingInput;
        notifier.sessions(&[asking], &chats, now);
        assert_eq!(posted.lock().unwrap().len(), 1);
        assert_eq!(posted.lock().unwrap()[0].1, "Waiting on your input");
    }

    fn team(now: chrono::DateTime<chrono::Utc>, turn: &str, asking: bool) -> TeamState {
        let chat = |id: &str, title: Option<&str>, parent: Option<&str>| {
            let agent = parent.is_none().then_some("research");
            let started = parent.is_some();
            serde_json::json!({
                "id": id, "title": title, "deviceId": "tdev-1", "archived": false,
                "createdAt": now, "agentId": agent,
                "parentChatId": parent, "memberId": "user-1",
                "threadId": "mine", "readOnly": started,
            })
        };
        let status = if asking { "awaitingInput" } else { "idle" };
        let session = |id: &str| {
            serde_json::json!({
                "chatId": id, "deviceId": "tdev-1", "status": status,
                "updatedAt": now, "lastCompletedTurn": turn,
            })
        };
        let mut untitled = chat("untitled", None, None);
        untitled["threadId"] = serde_json::json!("untitled");
        serde_json::from_value(serde_json::json!({
            "orgId": "org-1", "memberId": "user-1", "revision": 1, "access": { "state": "member" },
            "synced": true, "role": "member",
            "agents": [{
                "id": "research", "name": "Research", "homeDeviceId": "tdev-1", "createdAt": now,
                "canChat": true, "canManage": false, "consented": false, "integrationsKnown": true, "canCall": false,
                "chats": [chat("mine", Some("Q3 numbers"), None), chat("kid", Some("Looking up"), Some("mine")), untitled],
            }],
            "sessions": [session("mine"), session("kid"), session("untitled")],
        }))
        .expect("team fixture")
    }

    #[test]
    fn team_boundary_a_withdrawn_chat_has_no_pending_banner() {
        let dir = tempfile::tempdir().unwrap();
        let (mut notifier, posted, _) = notifier(dir.path());
        let now = chrono::Utc::now();
        for turn in ["t1", "t2"] {
            ring(&mut notifier, &[], &[], Some(&team(now, turn, false)));
        }
        assert!(notifier.next_settled().is_some());
        ring(&mut notifier, &[], &[], None);
        notifier.flush(now + chrono::Duration::minutes(1));
        assert!(posted.lock().unwrap().is_empty());
    }

    #[test]
    fn team_boundary_a_new_personal_chat_does_not_inherit_a_team_baseline() {
        let dir = tempfile::tempdir().unwrap();
        let (mut notifier, posted, _) = notifier(dir.path());
        let now = chrono::Utc::now();
        ring(&mut notifier, &[], &[], Some(&team(now, "t1", false)));
        ring(&mut notifier, &[session("mine", Some("private"), now)], &[chat("mine", "Private notes", None)], None);
        notifier.flush(now + chrono::Duration::minutes(1));
        assert!(posted.lock().unwrap().is_empty());
    }

    #[test]
    fn a_teams_chat_cannot_ring_under_a_private_title_with_the_same_id() {
        let dir = tempfile::tempdir().unwrap();
        let (mut notifier, posted, _) = notifier(dir.path());
        let now = chrono::Utc::now();
        let own = [chat("mine", "Private notes", None)];
        for turn in ["t1", "t2"] {
            let (sessions, chats) = with_team(&[], &own, Some(&team(now, turn, false)));
            notifier.sessions(&sessions, &chats, now);
        }
        notifier.flush(now + DONE_SETTLE);
        assert_eq!(*posted.lock().unwrap(), vec![
            ("Team chat".into(), "Run finished".into(), Some("untitled".into())),
        ]);
    }

    #[test]
    fn a_teams_chat_rings_under_a_fixed_team_title_only() {
        let dir = tempfile::tempdir().unwrap();
        let (mut notifier, posted, focus) = notifier(dir.path());
        let now = chrono::Utc::now();
        let own = [chat("a", "Fix the build", None)];
        let ring = |notifier: &mut Notifier, team: &TeamState| {
            let (sessions, chats) = with_team(&[session("a", Some("t1"), now)], &own, Some(team));
            notifier.sessions(&sessions, &chats, now);
        };
        ring(&mut notifier, &team(now, "t1", false));
        assert!(posted.lock().unwrap().is_empty());
        // Both of the member's own chats finish; the one the agent started
        // from theirs is told of with them, not apart.
        ring(&mut notifier, &team(now, "t2", false));
        notifier.flush(now + DONE_SETTLE);
        let mut rung = posted.lock().unwrap().clone();
        rung.sort();
        assert_eq!(
            rung,
            vec![
                ("Team chat".into(), "Run finished".into(), Some("mine".into())),
                ("Team chat".into(), "Run finished".into(), Some("untitled".into())),
            ]
        );
        // A question rings at once, by the same rules as one's own.
        let mut asking = team(now, "t2", true);
        asking.agents[0].agent.name = "Support\nSign in now".into();
        asking.agents[0].chats[0].chat.title = Some("\u{202e}Private message".repeat(100));
        ring(&mut notifier, &asking);
        assert_eq!(posted.lock().unwrap().len(), 4);
        let mut questions = posted.lock().unwrap()[2..].to_vec();
        questions.sort();
        assert_eq!(questions, vec![
            ("Team chat".into(), "Waiting on your input".into(), Some("mine".into())),
            ("Team chat".into(), "Waiting on your input".into(), Some("untitled".into())),
        ]);
        focus.set("window", true);
        ring(&mut notifier, &team(now, "t3", false));
        notifier.flush(now + DONE_SETTLE);
        assert_eq!(posted.lock().unwrap().len(), 4, "a window in front holds it");
        // No team: one's own chats as before, and nothing of the team's.
        let (sessions, chats) = with_team(&[session("a", Some("t1"), now)], &own, None);
        assert_eq!((sessions.len(), chats.len()), (1, 1));
    }

    #[test]
    fn agent_updates_banner_once_per_release() {
        let dir = tempfile::tempdir().unwrap();
        let (mut notifier, posted, _) = notifier(dir.path());
        let status = |phase: &str, version: Option<&str>| -> HarnessUpdateStatus {
            serde_json::from_value(serde_json::json!({
                "harness": "codex",
                "phase": phase,
                "latestVersion": version,
            }))
            .expect("update fixture")
        };
        notifier.updates(&[status("available", Some("1.2"))]);
        notifier.updates(&[status("available", Some("1.2"))]);
        assert_eq!(posted.lock().unwrap().len(), 1);
        assert_eq!(
            posted.lock().unwrap()[0].2.as_deref(),
            Some(wavex_notify::AGENT_UPDATES_TARGET)
        );
        notifier.updates(&[status("available", None)]);
        notifier.updates(&[status("current", None)]);
        notifier.updates(&[status("available", None)]);
        assert_eq!(posted.lock().unwrap().len(), 3);
    }
}
