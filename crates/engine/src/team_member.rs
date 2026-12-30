//! The engine as a member of a team: the team of the organization the
//! person is signed in to, kept beside their own registry.
//!
//! A person's apps talk to the engine on their own computer and to nothing
//! else, so this engine is what knows the team for them. It reads the
//! team's registry as a guest (`wavex_sync::GuestRegistry` over
//! `/team/{org}/registry/…`), shows the part of it the person was granted
//! ([`TeamState`], `WatchTeam`), and writes there what a member may: a chat
//! of their own with one of the team's agents, its name, whether it is put
//! away, how far it was read. What an admin, or who keeps an agent, changes
//! goes over HTTPS, where the edge asks what the caller is each time
//! ([`admin`]).
//!
//! The team's registry is never the person's own. It is a second doc with a
//! file of its own (`team-registry.{org}.bin` in the profile's store
//! folder), opened only as this member's view; no row of it is written to
//! the person's registry and no row of theirs to it. A team's chat is read
//! and written to through its room under `/team/{org}` and is never hosted,
//! claimed or run here: [`crate::doc_host::GuestChats`] says so to the chat
//! rooms' host, also for a chat the team lets this person in no more.
//!
//! Only a person's own device does any of this ([`eligible`]): a team's own
//! device keeps the team's registry whole as its owner
//! (`crate::team_device`), and a machine has no membership.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock};
use std::time::Duration;

use chrono::Utc;
use futures::future::BoxFuture;
use tokio::sync::{Notify, watch};
use tokio_util::sync::CancellationToken;
use wavex_doc::{DocError, RegistryDoc};
use wavex_proto::TeamChatReadOnly;
use wavex_proto::team::{self, GrantLevel};
use wavex_proto::{
    Chat, TeamAccess, TeamAgent, TeamChat, TeamDeviceRecord, TeamRole, TeamState,
};
use wavex_sync::registry::guest::{team_base, team_consents_path, team_http_error, team_registry_path};
use wavex_sync::{
    GuestAccess, GuestRegistry, GuestWriteError, RegistryTransport, RegistryTuning, SyncError,
    UrlProvider,
};

use crate::doc_host::{EdgeConfig, GuestChat, GuestChats, GuestPart};

pub mod admin;
#[cfg(test)]
pub(crate) mod test_edge;
#[cfg(test)]
pub(crate) mod tests;

/// How long a member's write waits for the team's word on it.
const WRITE_PATIENCE: Duration = Duration::from_secs(12);
/// How often a team that granted this person nothing is asked again.
const EMPTY_TEAM_RECHECK: Duration = Duration::from_secs(30 * 60);
const JOIN_RETRY_BASE: Duration = Duration::from_secs(1);
const SAVE_DEBOUNCE: Duration = Duration::from_secs(1);
const CALL_TIMEOUT: Duration = Duration::from_secs(20);
/// How long an admin's change waits to show in the view before its caller
/// is answered anyway: the room sends it back in its own time.
const SHOWN_WAIT: Duration = Duration::from_secs(3);
/// How far up a chat is followed to the member's own chat it started from.
const MAX_PARENTS: usize = 16;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether an engine signed in as `user_id` in `org_id` on `device_id`
/// keeps that organization's team beside the person's own registry: a
/// person's own device, signed in to an organization the edge can name a
/// team for. Not a team's own device, a Cloud machine, a server or a
/// sandbox: the edge lets only a person in as a member.
pub fn eligible(device_id: &str, org_id: &str, user_id: &str) -> bool {
    let org_named = !org_id.is_empty()
        && org_id.len() <= 128
        && org_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    org_named
        && team::is_member_id(user_id)
        && !team::is_team_owner(user_id)
        && !wavex_proto::is_enrolled_computer(device_id)
        && !wavex_proto::is_sandbox_device(device_id)
        && !wavex_proto::is_cloud_device(device_id, &crate::runner::device_platform())
        && !crate::runner::session_machine()
}

/// Why something asked of the team wasn't done. Each reads as a sentence
/// to show the person; the edge's own words are kept where it gave some.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TeamError {
    /// This engine keeps no team ([`eligible`]), or the person signed out
    /// or into another organization.
    #[error("This device keeps no team: sign in to an organization to use its agents")]
    NoTeam,
    /// The team lets the person in no more, in the edge's words.
    #[error("{0}")]
    ClosedOut(String),
    #[error("{0}")]
    NotFound(String),
    /// The member's own view refused the write before anything was sent.
    #[error("The team doesn't allow this: {0}")]
    Refused(String),
    /// The edge refused it, in its own words. Nothing of it is kept here.
    #[error("The team refused this: {0}")]
    Rejected(String),
    /// No answer in time: the write was taken back.
    #[error("The team gave no answer, so nothing was changed. Try again")]
    Unanswered,
    #[error("The team can't be reached right now: {0}")]
    Unreached(String),
    #[error("Sign in again to reach the team")]
    SignedOut,
    /// One of the team's devices was asked and couldn't say, in words of
    /// what stood in the way (not connected, no answer in time, refused).
    #[error("{0}")]
    Device(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Internal(String),
}

impl From<GuestWriteError> for TeamError {
    fn from(error: GuestWriteError) -> Self {
        match error {
            GuestWriteError::Refused(refusal) => TeamError::Refused(refusal.to_string()),
            GuestWriteError::Rejected(op) => TeamError::Rejected(op.error),
            GuestWriteError::Closed(reason) => TeamError::ClosedOut(reason),
            GuestWriteError::Unanswered => TeamError::Unanswered,
            GuestWriteError::Doc(reason) => TeamError::Internal(reason),
        }
    }
}

impl From<DocError> for TeamError {
    fn from(error: DocError) -> Self {
        TeamError::from(GuestWriteError::from(error))
    }
}

pub type TeamResult<T> = Result<T, TeamError>;

/// Why a call of the team's routes got no answer at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unreached {
    RetryAfter(u16, Duration),
    SignedOut,
    Network(String),
}

impl From<Unreached> for TeamError {
    fn from(error: Unreached) -> Self {
        match error {
            Unreached::RetryAfter(status, wait) => TeamError::Unreached(format!("HTTP {status}, retry after {wait:?}")),
            Unreached::SignedOut => TeamError::SignedOut,
            Unreached::Network(reason) => TeamError::Unreached(reason),
        }
    }
}

/// The edge as the person signed in reaches it for their team. One
/// implementation talks to the edge; the tests' stands in for it.
pub trait TeamEdge: Send + Sync + 'static {
    /// The socket of the room at `path` (`/team/{org}/registry/ws`).
    fn socket(&self, path: String) -> Arc<dyn UrlProvider>;
    /// One call as the person signed in: the status and the body, whatever
    /// the status. `path` starts at the edge's root and may carry a query.
    fn call(
        &self,
        method: reqwest::Method,
        path: String,
        body: Option<String>,
    ) -> BoxFuture<'static, Result<(u16, String), Unreached>>;
    /// Where a team's chat rooms and blobs are: the edge with `base`
    /// (`/team/{org}`) in front of every path, as the same login.
    fn rooms(&self, base: &str) -> EdgeConfig;
}

/// The edge itself.
pub struct LiveEdge {
    edge: EdgeConfig,
    http: reqwest::Client,
}

impl LiveEdge {
    pub fn new(edge: EdgeConfig) -> Self {
        Self { edge, http: reqwest::Client::new() }
    }
}

impl TeamEdge for LiveEdge {
    fn socket(&self, path: String) -> Arc<dyn UrlProvider> {
        self.edge.room_url(path)
    }

    fn call(
        &self,
        method: reqwest::Method,
        path: String,
        body: Option<String>,
    ) -> BoxFuture<'static, Result<(u16, String), Unreached>> {
        let (edge, http) = (self.edge.clone(), self.http.clone());
        Box::pin(async move {
            let bearer = edge.bearer().await.map_err(|error| match error {
                wavex_rpc::TokenError::SignedOut => Unreached::SignedOut,
                other => Unreached::Network(other.to_string()),
            })?;
            let url = format!("{}{path}", edge.url.trim_end_matches('/'));
            let mut request = http.request(method, url).bearer_auth(bearer).timeout(CALL_TIMEOUT);
            if let Some(body) = body {
                request = request.header("content-type", "application/json").body(body);
            }
            let response = request
                .send()
                .await
                .map_err(|error| Unreached::Network(crate::http_error::describe_http_error(error)))?;
            let status = response.status().as_u16();
            let floor = wavex_sync::retry::http_floor(status, response.headers());
            if !floor.is_zero() && (status == 429 || status >= 500) {
                return Err(Unreached::RetryAfter(status, floor));
            }
            let body = response
                .text()
                .await
                .map_err(|error| Unreached::Network(crate::http_error::describe_http_error(error)))?;
            Ok((status, body))
        })
    }

    fn rooms(&self, base: &str) -> EdgeConfig {
        EdgeConfig {
            url: format!("{}{base}", self.edge.url.trim_end_matches('/')),
            token: self.edge.token.clone(),
            device_id: self.edge.device_id.clone(),
        }
    }
}

/// A query value as the edge reads it back.
pub(crate) fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// What an answer that wasn't a success said: its `message`, else its
/// `error`, else the status.
pub(crate) fn said(what: &str, status: u16, body: &str) -> (String, String) {
    let value: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let code = value["error"].as_str().unwrap_or_default().to_owned();
    let words = value["message"]
        .as_str()
        .or(value["error"].as_str())
        .map_or_else(|| format!("{what} http {status}"), str::to_owned);
    (code, words)
}

/// The team's registry over HTTPS, as its member.
struct Routes {
    edge: Arc<dyn TeamEdge>,
    org_id: String,
    device_id: String,
}

impl Routes {
    fn path(&self, leaf: &str) -> String {
        format!("{}?device={}", team_registry_path(&self.org_id, leaf), encode(&self.device_id))
    }

    fn ask(&self, method: reqwest::Method, leaf: &'static str, body: Option<String>) -> BoxFuture<'static, Result<String, SyncError>> {
        let call = self.edge.call(method, self.path(leaf), body);
        let what = if leaf == "rows" { "registry pull" } else { "registry push" };
        Box::pin(async move {
            let (status, body) = call.await.map_err(|error| match error {
                Unreached::RetryAfter(status, wait) => SyncError::RetryAfter(format!("team HTTP {status}"), wait),
                Unreached::SignedOut => SyncError::Auth("signed out".into()),
                Unreached::Network(reason) => SyncError::WebSocket(reason),
            })?;
            if !(200..300).contains(&status) {
                return Err(team_http_error(what, status, &body));
            }
            Ok(body)
        })
    }
}

impl RegistryTransport for Routes {
    fn fetch(&self, _since: u64) -> BoxFuture<'static, Result<String, SyncError>> {
        // A member is sent all of it every time: no cursor to say.
        self.ask(reqwest::Method::GET, "rows", None)
    }

    fn push(&self, body: String) -> BoxFuture<'static, Result<String, SyncError>> {
        self.ask(reqwest::Method::POST, "push", Some(body))
    }
}

/// How long the sync waits between its steps. The tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    pub empty_recheck: Duration,
    pub join_retry: Duration,
    pub write_patience: Duration,
    pub save_debounce: Duration,
    pub shown_wait: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            empty_recheck: EMPTY_TEAM_RECHECK,
            join_retry: JOIN_RETRY_BASE,
            write_patience: WRITE_PATIENCE,
            save_debounce: SAVE_DEBOUNCE,
            shown_wait: SHOWN_WAIT,
        }
    }
}

/// What is known of the person's place in the team beside its registry.
#[derive(Default)]
struct Seat {
    /// The edge's words when the team's routes refused the person.
    refused: Option<String>,
    /// Whether the team's registry answered since this start.
    asked: bool,
    /// Why this engine left the team for good: signed out, or signed in to
    /// another organization. Nothing is shown or asked while it stands.
    left: Option<String>,
    role: TeamRole,
    device_records: Vec<TeamDeviceRecord>,
    /// The agents the person let read their connected accounts. `None`
    /// until the edge said.
    consents: Option<BTreeMap<String, Consent>>,
    /// What the consents were last read for: the agents the person may
    /// use, each with the apps it may read.
    consents_for: Vec<(String, Vec<String>)>,
    /// What the organization is called, as the person's sign-in lists it.
    org_name: Option<String>,
}

/// The person's yes to one agent.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Consent {
    /// Since when, or since it was last given for more.
    at: i64,
    /// The apps it is for. `None` from an edge that doesn't say: there a
    /// yes is for whatever the agent may read.
    apps: Option<Vec<String>>,
}

type ShownChat = (Chat, bool, GuestPart);

/// The team's chats this person reads, for the chat rooms' host.
#[derive(Default)]
struct Shown {
    /// Each chat's row, whether its host reads a relayed room's queue, and
    /// what this device does in its room.
    chats: HashMap<String, ShownChat>,
    /// Since when each chat this device writes into has been shown so
    /// ([`GuestChat::writes_since`]).
    writes_since: HashMap<String, std::time::Instant>,
    /// Every chat ever shown here, kept on disk: never hosted here, also
    /// once the team shows it no more.
    ever: HashSet<String>,
}

type GoneHook = Box<dyn Fn(&str) + Send + Sync>;

struct Inner {
    org_id: String,
    member: String,
    device_id: String,
    edge: Arc<dyn TeamEdge>,
    /// Where the member's view is kept, apart from the person's own registry.
    file: Option<PathBuf>,
    doc: Arc<Mutex<RegistryDoc>>,
    registry: Mutex<Option<Arc<GuestRegistry>>>,
    seat: Mutex<Seat>,
    shown: RwLock<Shown>,
    state: watch::Sender<TeamState>,
    recheck: Notify,
    save: Notify,
    cancel: CancellationToken,
    started: AtomicBool,
    pace: Pace,
    on_gone: OnceLock<GoneHook>,
}

/// The team of the person's organization, as this engine keeps it.
#[derive(Clone)]
pub struct TeamMember {
    inner: Arc<Inner>,
}

/// Who a [`TeamMember`] is made for.
pub struct TeamMemberConfig {
    pub org_id: String,
    pub member_id: String,
    pub device_id: String,
    /// The profile's store folder; `None` keeps nothing on disk.
    pub store_root: Option<PathBuf>,
    pub pace: Pace,
}

/// The file a member's view of `org_id`'s registry is kept in.
pub fn registry_file(store_root: &Path, org_id: &str) -> PathBuf {
    store_root.join(format!("team-registry.{org_id}.bin"))
}

fn chats_file(registry_file: &Path) -> PathBuf {
    registry_file.with_extension("chats.json")
}

fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

impl TeamMember {
    /// Opens what this device last kept of the team for this member, or an
    /// empty view. Nothing is asked of the edge until [`Self::start`].
    pub fn open(config: TeamMemberConfig, edge: Arc<dyn TeamEdge>) -> Self {
        let file = config.store_root.as_deref().map(|root| registry_file(root, &config.org_id));
        let kept = file.as_deref().and_then(|file| std::fs::read(file).ok());
        let doc = kept
            .and_then(|bytes| match RegistryDoc::guest_from_bytes(&bytes, &config.device_id, &config.member_id) {
                Ok(doc) => Some(doc),
                Err(error) => {
                    // Kept for someone else, or unreadable: never shown.
                    tracing::warn!(%error, "team registry file not opened; starting empty");
                    None
                }
            })
            .unwrap_or_else(|| RegistryDoc::guest(config.device_id.clone(), config.member_id.clone()));
        let ever: HashSet<String> = file
            .as_deref()
            .and_then(|file| std::fs::read(chats_file(file)).ok())
            .and_then(|bytes| serde_json::from_slice::<Vec<String>>(&bytes).ok())
            .map(|ids| ids.into_iter().collect())
            .unwrap_or_default();
        let (state, _) = watch::channel(TeamState::default());
        let member = Self {
            inner: Arc::new(Inner {
                org_id: config.org_id,
                member: config.member_id,
                device_id: config.device_id,
                edge,
                file,
                doc: Arc::new(Mutex::new(doc)),
                registry: Mutex::new(None),
                seat: Mutex::new(Seat::default()),
                shown: RwLock::new(Shown { chats: HashMap::new(), writes_since: HashMap::new(), ever }),
                state,
                recheck: Notify::new(),
                save: Notify::new(),
                cancel: CancellationToken::new(),
                started: AtomicBool::new(false),
                pace: config.pace,
                on_gone: OnceLock::new(),
            }),
        };
        member.refresh_view();
        member
    }

    pub fn org_id(&self) -> &str {
        &self.inner.org_id
    }

    pub fn member_id(&self) -> &str {
        &self.inner.member
    }

    /// Called with the id of each chat the team shows this person no more,
    /// so that what was kept of it here is dropped.
    pub fn on_chat_gone(&self, hook: impl Fn(&str) + Send + Sync + 'static) {
        let _ = self.inner.on_gone.set(Box::new(hook));
    }

    /// The view as the chat rooms' host asks it.
    pub fn guest_chats(&self) -> Arc<dyn GuestChats> {
        Arc::new(self.clone())
    }

    pub fn watch(&self) -> watch::Receiver<TeamState> {
        self.inner.state.subscribe()
    }

    pub fn state(&self) -> TeamState {
        self.inner.state.borrow().clone()
    }

    /// Whether this chat is one of the team's this person reads now.
    pub fn shows(&self, chat_id: &str) -> bool {
        self.inner.shown.read().unwrap_or_else(PoisonError::into_inner).chats.contains_key(chat_id)
    }

    /// Whether this chat is, or ever was here, one of a team's.
    pub fn knows(&self, chat_id: &str) -> bool {
        self.inner.shown.read().unwrap_or_else(PoisonError::into_inner).ever.contains(chat_id)
    }

    fn registry(&self) -> Option<Arc<GuestRegistry>> {
        lock(&self.inner.registry).clone()
    }

    /// Why nothing can be asked of the team now, if so.
    fn closed(&self) -> Option<TeamError> {
        let seat = lock(&self.inner.seat);
        if seat.left.is_some() {
            return Some(TeamError::NoTeam);
        }
        if let Some(reason) = &seat.refused {
            return Some(TeamError::ClosedOut(reason.clone()));
        }
        drop(seat);
        match self.registry().map(|registry| registry.access()) {
            Some(GuestAccess::Refused(reason)) => Some(TeamError::ClosedOut(reason)),
            _ => None,
        }
    }

    /// Starts the sync and the saving. Needs a runtime; without one the
    /// view stays what was kept.
    pub fn start(&self) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        if self.inner.started.swap(true, Ordering::AcqRel) {
            return;
        }
        runtime.spawn(sync(self.clone()));
        runtime.spawn(saver(self.clone()));
    }

    /// Asks the team again now instead of when it next would be: its
    /// registry, what the person is in it, and what they consented to.
    pub fn refresh(&self) {
        self.inner.recheck.notify_one();
        if let Some(registry) = self.registry() {
            registry.client().redial();
        }
        self.spawn_probe();
    }

    /// Follows who is signed in: the team is kept only while that is the
    /// organization this engine was started for. Signed out, or signed in
    /// to another, the sync stops for good, the socket closes, the view is
    /// saved and shows no team. (Another organization is another profile:
    /// its engine keeps that one's team in a file of its own.)
    pub fn signed_in_to(&self, org_id: Option<&str>) {
        if org_id == Some(self.inner.org_id.as_str()) {
            return;
        }
        let reason = if org_id.is_some() { "signed in to another organization" } else { "signed out" };
        self.leave(reason);
    }

    /// Follows the sign-in for as long as this runs ([`Self::signed_in_to`]).
    pub fn follow_sign_in(&self, auth: &crate::auth::Auth) {
        // A development login has no organizations to move between.
        if !auth.workos_enabled() {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let mut states = auth.watch_state();
        let mut previous = None;
        let member = self.clone();
        runtime.spawn(async move {
            loop {
                let state = states.borrow_and_update().clone();
                member.signed_in_to(state.org_id());
                if previous.as_ref().is_some_and(|old| old != &state) && !member.inner.cancel.is_cancelled() {
                    member.spawn_probe();
                }
                previous = Some(state);
                tokio::select! {
                    _ = member.inner.cancel.cancelled() => return,
                    changed = states.changed() => {
                        if changed.is_err() {
                            return;
                        }
                    }
                }
            }
        });
    }

    fn leave(&self, reason: &str) {
        if lock(&self.inner.seat).left.replace(reason.to_owned()).is_some() {
            return;
        }
        tracing::info!(org = %self.inner.org_id, reason, "team: leaving its registry");
        self.inner.cancel.cancel();
        self.persist();
        self.refresh_view();
    }

    /// Stops the sync and saves the view. The engine is stopping, or its
    /// edge was taken away.
    pub fn shutdown(&self) {
        self.inner.cancel.cancel();
        self.persist();
    }

    fn persist(&self) {
        let Some(file) = &self.inner.file else { return };
        let bytes = lock(&self.inner.doc).to_bytes();
        match bytes {
            Ok(bytes) => {
                if let Err(error) = write_whole(file, &bytes) {
                    tracing::warn!(%error, "team registry file not saved");
                }
            }
            Err(error) => tracing::warn!(%error, "team registry not written out"),
        }
    }

    fn persist_ever(&self, ever: &HashSet<String>) {
        let Some(file) = &self.inner.file else { return };
        let mut ids: Vec<&String> = ever.iter().collect();
        ids.sort();
        match serde_json::to_vec(&ids) {
            Ok(bytes) => {
                if let Err(error) = write_whole(&chats_file(file), &bytes) {
                    tracing::warn!(%error, "team chats file not saved");
                }
            }
            Err(error) => tracing::warn!(%error, "team chats not written out"),
        }
    }

    /// Reads the view again from the doc and says so if it changed.
    pub(crate) fn refresh_view(&self) {
        let (mut next, chats) = self.derive();
        let gone: Vec<String> = {
            let mut shown = self.inner.shown.write().unwrap_or_else(PoisonError::into_inner);
            let gone = shown.chats.keys().filter(|id| !chats.contains_key(*id)).cloned().collect();
            let before = shown.ever.len();
            shown.ever.extend(chats.keys().cloned());
            if shown.ever.len() != before {
                // Before any of them is opened: a chat known here as the
                // team's is never taken for the person's own.
                self.persist_ever(&shown.ever);
            }
            // A chat written into again (its agent brought back) is so from
            // now: what its room refused before is no word for what comes.
            let now = std::time::Instant::now();
            let since = chats
                .iter()
                .filter(|(_, (_, _, part))| *part == GuestPart::Writes)
                .map(|(id, _)| {
                    let before = shown.chats.get(id).is_some_and(|(_, _, part)| *part == GuestPart::Writes);
                    let kept = before.then(|| shown.writes_since.get(id).copied()).flatten();
                    (id.clone(), kept.unwrap_or(now))
                })
                .collect();
            shown.writes_since = since;
            shown.chats = chats;
            gone
        };
        if let Some(hook) = self.inner.on_gone.get() {
            for chat in &gone {
                hook(chat);
            }
        }
        // A yes is for the apps it was given for: one more app on an agent
        // is as much a reason to ask what stands as one more agent.
        let rights: Vec<(String, Vec<String>)> = next
            .agents
            .iter()
            .filter(|agent| agent.can_chat)
            .map(|agent| (agent.agent.id.clone(), agent.agent.allowed_integrations.clone().unwrap_or_default()))
            .collect();
        let rights_moved = {
            let mut seat = lock(&self.inner.seat);
            let moved = seat.consents_for != rights;
            seat.consents_for = rights;
            moved
        };
        self.inner.state.send_if_modified(|current| {
            next.revision = current.revision;
            if *current == next {
                return false;
            }
            next.revision += 1;
            *current = next;
            true
        });
        self.inner.save.notify_one();
        if rights_moved && self.inner.started.load(Ordering::Acquire) && !self.inner.cancel.is_cancelled() {
            self.spawn_consents();
        }
    }

    fn derive(&self) -> (TeamState, HashMap<String, ShownChat>) {
        let inner = &self.inner;
        let seat = lock(&inner.seat);
        let mut state = TeamState {
            org_id: inner.org_id.clone(),
            member_id: inner.member.clone(),
            ..TeamState::default()
        };
        if seat.left.is_some() {
            // Signed out, or signed in elsewhere: no team is kept here.
            return (TeamState::default(), HashMap::new());
        }
        let registry = self.registry();
        let refused = seat.refused.clone().or_else(|| match registry.as_ref().map(|registry| registry.access()) {
            Some(GuestAccess::Refused(reason)) => Some(reason),
            _ => None,
        });
        state.synced = seat.asked || registry.as_ref().is_some_and(|registry| registry.client().stats().synced);
        state.org_name = seat.org_name.clone();
        if let Some(reason) = refused {
            state.access = TeamAccess::ClosedOut { reason };
            return (state, HashMap::new());
        }
        state.access = TeamAccess::Member;
        state.role = seat.role;
        state.device_records = seat.device_records.clone();
        let consents = seat.consents.clone().unwrap_or_default();
        drop(seat);

        let doc = lock(&inner.doc);
        let agents = doc.read_agents();
        let chats = doc.read_chats().unwrap_or_default();
        let sessions = doc.read_sessions().unwrap_or_default();
        state.devices = doc.read_devices().unwrap_or_default();
        let fresh = fresh_beats(registry.as_deref());
        state.live_devices =
            state.devices.iter().filter(|device| fresh.contains_key(&device.id)).map(|device| device.id.clone()).collect();
        state.groups = doc.read_agent_groups();
        state.grants = doc.read_agent_grants();
        let levels: HashMap<String, GrantLevel> = agents
            .iter()
            // Put away or not: who keeps an archived agent still does.
            .filter_map(|agent| Some((agent.id.clone(), doc.granted_level(&agent.id, &inner.member)?)))
            .collect();
        let names: HashMap<String, String> =
            chats.iter().filter_map(|chat| Some((chat.id.clone(), doc.chat_member_name(&chat.id)?))).collect();
        drop(doc);

        let relays: HashSet<&str> = state
            .devices
            .iter()
            .filter(|device| device.supports(wavex_proto::relay_gen::CHAT_RELAY_CAPABILITY))
            .map(|device| device.id.as_str())
            .collect();
        let threads = threads(&chats, &inner.member);
        let activity = |chat: &Chat| chat.last_message_at.unwrap_or(chat.created_at);
        let admin = state.role == TeamRole::Admin;
        let mut shown: HashMap<String, ShownChat> = HashMap::new();
        // The devices an admin was told are the team's, once they were
        // asked for, and the ones that came: a member is told only of the
        // ones an agent of theirs is on, so for them none is ruled out.
        let kept_devices: Option<HashSet<&str>> = (admin && !state.device_records.is_empty()).then(|| {
            let records = state.device_records.iter().map(|record| record.device_id.as_str());
            records.chain(state.devices.iter().map(|device| device.id.as_str())).collect()
        });
        for agent in agents {
            let right = levels.get(&agent.id).copied();
            let granted = team::may_use(right);
            // An agent's home that is no device of the team's answers no
            // chat (`HOMELESS_AGENT_REFUSAL` at the edge).
            let home_missing = !agent.home_device_id.starts_with(wavex_proto::TEAM_DEVICE_PREFIX)
                || kept_devices.as_ref().is_some_and(|kept| !kept.contains(agent.home_device_id.as_str()));
            // An agent that was put away stays with who keeps it, to read,
            // change and bring back: nobody starts a chat with it, and the
            // chats it has are read (`memberUses` at the edge).
            let can_chat = granted && !agent.archived && !home_missing;
            let can_manage = admin || team::may_manage(right);
            // A chat runs on the device it was started on, wherever its agent
            // lives since: where that device is gone, nothing answers in it,
            // however well the agent is housed now.
            let gone = |device: &str| {
                !device.starts_with(wavex_proto::TEAM_DEVICE_PREFIX)
                    || match &kept_devices {
                        Some(kept) => !kept.contains(device),
                        None => !state.devices.iter().any(|row| row.id == device),
                    }
            };
            let unwritten = |chat: &Chat| {
                if !granted {
                    // Kept, or once used, without being theirs to use now:
                    // their chat stays, to read (`memberUses` at the edge).
                    Some(TeamChatReadOnly::NoRight)
                } else if agent.archived {
                    Some(TeamChatReadOnly::AgentArchived)
                } else if gone(&chat.device_id) || chat.device_id != agent.run_device() {
                    // A device that is still the team's, but no longer where
                    // the agent runs, refuses the run (`member_run`): an
                    // admin, who still sees it, reads the chat like anyone.
                    Some(TeamChatReadOnly::AgentHomeless)
                } else {
                    None
                }
            };
            let mut listed: Vec<TeamChat> = Vec::new();
            // The member's own chats with it, whatever they may do with it
            // now: the team sends each of them its own (`memberRow`).
            {
                let row = |chat: &Chat, thread: &str| {
                    let started = chat.id != thread;
                    let why = unwritten(chat).or(started.then_some(TeamChatReadOnly::StartedByAgent));
                    TeamChat {
                        chat: chat.clone(),
                        thread_id: thread.to_owned(),
                        read_only: why.is_some(),
                        member_name: names.get(&chat.id).cloned(),
                        read_only_reason: why,
                    }
                };
                // Threads with this agent: the member's own chats with it.
                let mut own: Vec<&Chat> = chats
                    .iter()
                    .filter(|chat| chat.agent_id.as_deref() == Some(agent.id.as_str()))
                    .filter(|chat| threads.get(&chat.id) == Some(&chat.id))
                    .collect();
                let newest = |thread: &str| {
                    chats
                        .iter()
                        .filter(|chat| threads.get(&chat.id).map(String::as_str) == Some(thread))
                        .map(activity)
                        .max()
                };
                own.sort_by(|a, b| newest(&b.id).cmp(&newest(&a.id)).then_with(|| a.id.cmp(&b.id)));
                for thread in own {
                    listed.push(row(thread, &thread.id));
                    let mut started: Vec<&Chat> = chats
                        .iter()
                        .filter(|chat| chat.id != thread.id && threads.get(&chat.id) == Some(&thread.id))
                        .collect();
                    started.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
                    listed.extend(started.into_iter().map(|chat| row(chat, &thread.id)));
                }
            }
            for chat in &listed {
                // What this device does in the chat's room is what the room
                // lets a member do there (`memberChatGate` at the edge).
                let part = if agent.archived || !granted {
                    GuestPart::Reads
                } else if chat.read_only {
                    GuestPart::Listens
                } else {
                    GuestPart::Writes
                };
                shown.insert(
                    chat.chat.id.clone(),
                    (chat.chat.clone(), relays.contains(chat.chat.device_id.as_str()), part),
                );
            }
            let consent = consents.get(&agent.id).filter(|_| can_chat);
            let consented_at_ms = consent.map(|consent| consent.at);
            let may_read = agent.allowed_integrations.clone().unwrap_or_default();
            let (consented_apps, unconsented_apps): (Vec<String>, Vec<String>) = match consent {
                _ if !can_chat => (Vec::new(), Vec::new()),
                None => (Vec::new(), may_read),
                Some(Consent { apps: None, .. }) => (may_read, Vec::new()),
                Some(Consent { apps: Some(apps), .. }) => may_read.into_iter().partition(|app| apps.contains(app)),
            };
            let group_name = agent
                .group_id
                .as_deref()
                .and_then(|id| state.groups.iter().find(|group| group.id == id))
                .map(|group| group.name.clone());
            state.agents.push(TeamAgent {
                agent,
                group_name,
                right,
                can_chat,
                can_manage,
                consented: consented_at_ms.is_some(),
                consented_at_ms,
                integrations_known: can_manage || team::may_see(right),
                consented_apps,
                unconsented_apps,
                can_call: false,
                chats: listed,
                home_missing,
            });
        }
        state.sessions = sessions.into_iter().filter(|session| shown.contains_key(&session.chat_id)).collect();
        (state, shown)
    }

    /// How long until the first of the devices shown as reachable stops
    /// being so, if none of them is heard from again.
    fn next_lapse(&self) -> Option<Duration> {
        let shown = self.inner.state.borrow().live_devices.clone();
        if shown.is_empty() {
            return None;
        }
        let now = Utc::now().timestamp_millis();
        let beats = self.registry().map(|registry| registry.client().presence()).unwrap_or_default();
        let left = shown
            .iter()
            .map(|device| match beats.get(device) {
                Some(at) => (at + crate::workspace_host::PRESENCE_FRESH_MS).saturating_sub(now).max(0),
                None => 0,
            })
            .min()?;
        Some(Duration::from_millis(left as u64 + 50))
    }

    fn spawn_probe(&self) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let member = self.clone();
        runtime.spawn(async move {
            member.probe_role().await;
            member.read_consents().await;
            member.read_org_name().await;
        });
    }

    /// Reads what the organization is called from the person's sign-in
    /// (`/auth/orgs`). One without a name of its own there is shown by
    /// none; a failed read keeps what was read before.
    async fn read_org_name(&self) {
        if lock(&self.inner.seat).left.is_some() {
            return;
        }
        match self.inner.edge.call(reqwest::Method::GET, "/auth/orgs".to_owned(), None).await {
            Ok((status, body)) if (200..300).contains(&status) => {
                let value: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                let org = &self.inner.org_id;
                let name = value["orgs"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|listed| listed["organizationId"].as_str() == Some(org.as_str()))
                    .and_then(|listed| listed["name"].as_str())
                    .map(str::trim)
                    .filter(|name| !name.is_empty() && *name != org.as_str())
                    .map(str::to_owned);
                let mut seat = lock(&self.inner.seat);
                if seat.org_name == name {
                    return;
                }
                seat.org_name = name;
                drop(seat);
                self.refresh_view();
            }
            Ok((status, _)) => tracing::debug!(org = %self.inner.org_id, status, "the organization's name not read"),
            Err(error) => tracing::debug!(org = %self.inner.org_id, ?error, "the organization's name not reached"),
        }
    }

    fn spawn_consents(&self) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let member = self.clone();
        runtime.spawn(async move { member.read_consents().await });
    }

    /// Asks what the person consented to. What stands is the edge's to say.
    pub(crate) async fn read_consents(&self) {
        if lock(&self.inner.seat).left.is_some() {
            return;
        }
        let path = team_consents_path(&self.inner.org_id, None);
        match self.inner.edge.call(reqwest::Method::GET, path, None).await {
            Ok((status, body)) if (200..300).contains(&status) => {
                let value: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                let consents: BTreeMap<String, Consent> = value["consents"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|consent| {
                        let apps = consent["apps"]
                            .as_array()
                            .map(|apps| apps.iter().filter_map(|app| app.as_str().map(str::to_owned)).collect());
                        Some((consent["agentId"].as_str()?.to_owned(), Consent { at: consent["at"].as_i64().unwrap_or(0), apps }))
                    })
                    .collect();
                lock(&self.inner.seat).consents = Some(consents);
                self.refresh_view();
            }
            Ok((status, _)) => tracing::debug!(org = %self.inner.org_id, status, "team consents not read"),
            Err(error) => tracing::debug!(org = %self.inner.org_id, ?error, "team consents not reached"),
        }
    }

    /// Makes a member's write to the chat `chat_id` and waits for the
    /// team's word on it. Anything but its yes leaves the view as the team
    /// has it.
    async fn write_chat<T>(
        &self,
        chat_id: &str,
        write: impl FnOnce(&mut RegistryDoc) -> Result<T, DocError>,
    ) -> TeamResult<T> {
        if let Some(closed) = self.closed() {
            return Err(closed);
        }
        let Some(registry) = self.registry() else {
            return Err(self.not_joined());
        };
        let result = registry.write("chats", chat_id, self.inner.pace.write_patience, write).await;
        self.refresh_view();
        Ok(result?)
    }

    fn not_joined(&self) -> TeamError {
        if lock(&self.inner.seat).asked {
            TeamError::Refused("the team gave you no agent to use".into())
        } else {
            TeamError::Unreached("its registry hasn't answered yet".into())
        }
    }

    /// Starts a chat of the person's own with one of the team's agents, on
    /// the machine the agent runs on: no folder, no model and no session of
    /// the person's is said, those are the team's. The chat's id, once the
    /// team took it.
    pub async fn start_chat(&self, agent_id: &str, title: Option<&str>) -> TeamResult<String> {
        if let Some(closed) = self.closed() {
            return Err(closed);
        }
        if self.state().agent(agent_id).is_none() {
            return Err(TeamError::NotFound("No such agent in this team".into()));
        }
        let chat_id = crate::new_id();
        let title = title.map(str::trim).filter(|title| !title.is_empty()).map(str::to_owned);
        let (id, agent) = (chat_id.clone(), agent_id.to_owned());
        self.write_chat(&chat_id, move |doc| doc.start_member_chat(&id, &agent, title.as_deref(), Utc::now()))
            .await?;
        Ok(chat_id)
    }

    async fn write_shown_chat(
        &self,
        chat_id: &str,
        write: impl FnOnce(&mut RegistryDoc, &str) -> Result<bool, DocError>,
    ) -> TeamResult<()> {
        if let Some(closed) = self.closed() {
            return Err(closed);
        }
        if !self.shows(chat_id) {
            return Err(no_chat());
        }
        let id = chat_id.to_owned();
        match self.write_chat(chat_id, move |doc| write(doc, &id)).await? {
            true => Ok(()),
            false => Err(no_chat()),
        }
    }

    /// Renames a chat of the person's own. One the agent started from it
    /// is its host's to name.
    pub async fn rename_chat(&self, chat_id: &str, title: &str) -> TeamResult<()> {
        let title = title.trim().to_owned();
        if title.is_empty() {
            return Err(TeamError::Invalid("A chat's name can't be empty".into()));
        }
        self.write_shown_chat(chat_id, move |doc, chat| doc.rename_chat(chat, &title)).await
    }

    /// Puts a chat of the person's own away, or takes it out again.
    pub async fn set_chat_archived(&self, chat_id: &str, archived: bool) -> TeamResult<()> {
        self.write_shown_chat(chat_id, move |doc, chat| doc.set_chat_archived(chat, archived)).await
    }

    /// Lets a chat of the person's own rest until `until`, or wakes it.
    pub async fn set_chat_sleep(&self, chat_id: &str, until: Option<chrono::DateTime<Utc>>) -> TeamResult<()> {
        self.write_shown_chat(chat_id, move |doc, chat| doc.set_chat_sleep(chat, until, Utc::now())).await
    }

    /// Removes a chat of the person's own from the team's registry. What
    /// its machine kept of it is that machine's to drop.
    pub async fn delete_chat(&self, chat_id: &str) -> TeamResult<()> {
        match self.write_shown_chat(chat_id, move |doc, chat| doc.delete_chat(chat)).await {
            // A batch is sent until it is acked, and the room keeps no list
            // of the batches it took: where the ack of a delete was lost (a
            // socket that dropped, a push over HTTPS that timed out), the copy
            // sent again finds the chat gone and is refused for it. What was
            // asked is done all the same.
            Err(TeamError::Rejected(words)) if self.gone_at_the_room(chat_id).await => {
                tracing::debug!(chat = %chat_id, %words, "team: a delete sent again found the chat gone already");
                self.refresh_view();
                Ok(())
            }
            other => other,
        }
    }

    /// Whether the team's registry, asked over HTTPS, tells the person their
    /// chat `chat_id` as deleted (as the room tells whose it was). Not
    /// reached, or not told of at all, reads as there.
    async fn gone_at_the_room(&self, chat_id: &str) -> bool {
        let routes = Routes {
            edge: self.inner.edge.clone(),
            org_id: self.inner.org_id.clone(),
            device_id: self.inner.device_id.clone(),
        };
        let Ok(body) = routes.fetch(0).await else {
            return false;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&body) else {
            return false;
        };
        let Some(rows) = value["rows"].as_array() else {
            return false;
        };
        rows.iter()
            .any(|row| row["kind"] == "chats" && row["id"] == chat_id && row["deleted"].as_bool() == Some(true))
    }

    /// Marks a chat as read up to `at`: the person's own, or one the agent
    /// started from it. Not waited on; a refusal of it only shows in the
    /// view staying as the team has it.
    pub fn mark_chat_seen(&self, chat_id: &str, at: chrono::DateTime<Utc>) -> TeamResult<()> {
        if let Some(closed) = self.closed() {
            return Err(closed);
        }
        if !self.shows(chat_id) {
            return Err(no_chat());
        }
        let Some(registry) = self.registry() else {
            return Err(self.not_joined());
        };
        let found = registry.write_queued(|doc| doc.set_chat_seen(chat_id, at))?;
        self.refresh_view();
        if found { Ok(()) } else { Err(no_chat()) }
    }

    /// Lets one of the team's agents read the person's connected accounts
    /// while they are writing to it, or takes that back.
    pub async fn set_consent(&self, agent_id: &str, consent: bool) -> TeamResult<()> {
        self.set_consent_for(agent_id, consent, None).await
    }

    /// The same, with a yes that names the apps it is for: the ones the
    /// person was shown when they said it. Without them it is for whatever
    /// the agent may read as the team has it now. A no takes all of it back.
    pub async fn set_consent_for(&self, agent_id: &str, consent: bool, apps: Option<&[String]>) -> TeamResult<()> {
        if let Some(closed) = self.closed() {
            return Err(closed);
        }
        if self.state().agent(agent_id).is_none() {
            return Err(TeamError::NotFound("No such agent in this team".into()));
        }
        let method = if consent { reqwest::Method::PUT } else { reqwest::Method::DELETE };
        let path = team_consents_path(&self.inner.org_id, Some(agent_id));
        let named = apps.filter(|_| consent).map(|apps| serde_json::json!({ "apps": apps }).to_string());
        let answer = self.inner.edge.call(method, path, named).await;
        // What stands now is the edge's to say, whatever it answered.
        self.read_consents().await;
        let (status, body) = answer?;
        if (200..300).contains(&status) {
            return Ok(());
        }
        let (code, words) = said("consents", status, &body);
        Err(match (status, code.as_str()) {
            (403, "no_right") => TeamError::Rejected(words),
            (403, _) => TeamError::ClosedOut(words),
            (404, _) => TeamError::NotFound(words),
            (401, _) => TeamError::SignedOut,
            _ => TeamError::Unreached(words),
        })
    }
}

/// The team's devices heard from just now, with each one's last beat: what
/// a person's own devices count as reachable by
/// ([`crate::workspace_host::PRESENCE_FRESH_MS`]).
fn fresh_beats(registry: Option<&GuestRegistry>) -> HashMap<String, i64> {
    let now = Utc::now().timestamp_millis();
    let mut beats = registry.map(|registry| registry.client().presence()).unwrap_or_default();
    beats.retain(|_, at| now.saturating_sub(*at) < crate::workspace_host::PRESENCE_FRESH_MS);
    beats
}

fn no_chat() -> TeamError {
    TeamError::NotFound("No such chat of yours in this team".into())
}

impl GuestChats for TeamMember {
    fn is_guest_chat(&self, chat_id: &str) -> bool {
        self.knows(chat_id)
    }

    fn guest_chat(&self, chat_id: &str) -> Option<GuestChat> {
        let shown = self.inner.shown.read().unwrap_or_else(PoisonError::into_inner);
        let (row, host_relays, part) = shown.chats.get(chat_id).cloned()?;
        let writes_since = shown.writes_since.get(chat_id).copied();
        drop(shown);
        Some(GuestChat { row, edge: self.inner.edge.rooms(&team_base(&self.inner.org_id)), host_relays, part, writes_since })
    }
}

/// The member's own chat each chat belongs to, by the chat it was started
/// from, however far up.
fn threads(chats: &[Chat], member: &str) -> HashMap<String, String> {
    let by_id: HashMap<&str, &Chat> = chats.iter().map(|chat| (chat.id.as_str(), chat)).collect();
    let mut out = HashMap::new();
    for chat in chats {
        let mut at = chat;
        let mut root = None;
        for _ in 0..=MAX_PARENTS {
            // A pending row can still lack a stamp, but no ancestor may
            // assign part of this thread to another member.
            if at.member_id.as_deref().is_some_and(|whose| whose != member) {
                break;
            }
            match at.parent_chat_id.as_deref().and_then(|parent| by_id.get(parent)) {
                Some(parent) => at = parent,
                None => {
                    // The top of the thread is a chat the member opened: the
                    // room says it is theirs, or it is still on its way there.
                    let theirs = at.parent_chat_id.is_none() && at.agent_id.is_some();
                    root = theirs.then(|| at.id.clone());
                    break;
                }
            }
        }
        if let Some(root) = root {
            out.insert(chat.id.clone(), root);
        }
    }
    out
}

/// Saves the view a moment after it changed, and once more when stopping.
async fn saver(member: TeamMember) {
    let inner = member.inner.clone();
    let mut saved = u64::MAX;
    loop {
        tokio::select! {
            _ = inner.cancel.cancelled() => return,
            _ = inner.save.notified() => {}
        }
        tokio::select! {
            _ = inner.cancel.cancelled() => return,
            _ = tokio::time::sleep(inner.pace.save_debounce) => {}
        }
        let generation = lock(&inner.doc).generation();
        if generation != saved {
            member.persist();
            saved = generation;
        }
    }
}

/// Keeps the member's view live. A team that granted this person nothing is
/// asked over HTTPS now and then and holds no socket: most people's
/// organization has no team agents for them. With something granted the
/// room is joined, and stays joined: a room that then refuses the person
/// is left alone by the sync underneath and asked again only rarely
/// (`RegistryTuning::refused_recheck`), never dialed again and again.
async fn sync(member: TeamMember) {
    let inner = member.inner.clone();
    let cancel = inner.cancel.clone();
    let routes = Arc::new(Routes {
        edge: inner.edge.clone(),
        org_id: inner.org_id.clone(),
        device_id: inner.device_id.clone(),
    });
    let mut wake = wavex_sync::wake::subscribe();
    let mut online = wavex_sync::wake::subscribe_online();
    let mut retry = wavex_sync::retry::Backoff::default();
    let mut probe_due = true;
    let registry = 'join: loop {
        loop {
            let answer = tokio::select! {
                _ = cancel.cancelled() => return,
                answer = routes.fetch(0) => answer,
            };
            let empty = |inner: &Inner| {
                let mut doc = lock(&inner.doc);
                let seq = doc.cursor();
                doc.apply_state(seq, true, 0, Vec::new());
            };
            let start = match &answer {
                Ok(body) => {
                    {
                        let mut seat = lock(&inner.seat);
                        seat.refused = None;
                        seat.asked = true;
                    }
                    let granted = serde_json::from_str::<serde_json::Value>(body)
                        .ok()
                        .and_then(|state| state["rows"].as_array().map(|rows| !rows.is_empty()))
                        .unwrap_or(false);
                    if !granted {
                        // Nothing granted: what was kept from before is gone too.
                        empty(&inner);
                    }
                    granted
                }
                Err(SyncError::JoinRefused(reason)) => {
                    tracing::info!(org = %inner.org_id, "team: its registry lets this person in no more");
                    lock(&inner.seat).refused = Some(reason.clone());
                    // This is before the first join. Even pending writes
                    // from the last run must not survive readmission.
                    *lock(&inner.doc) = RegistryDoc::guest(inner.device_id.clone(), inner.member.clone());
                    false
                }
                Err(error) => {
                    tracing::debug!(org = %inner.org_id, %error, "team registry not reached");
                    // Unreached, what was kept from before is shown until it is.
                    false
                }
            };
            member.refresh_view();
            if probe_due && answer.is_ok() {
                probe_due = false;
                member.spawn_probe();
            }
            if start {
                break;
            }
            let delay = match answer {
                Ok(_) => inner.pace.empty_recheck,
                Err(err) => retry.next_from(inner.pace.join_retry, err.retry_floor()),
            };
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep(delay) => {}
                _ = inner.recheck.notified() => {}
                _ = wake.recv() => {
                    retry.reset();
                    probe_due = true;
                }
                _ = online.recv() => retry.reset(),
            }
        }
        let transport: Arc<dyn RegistryTransport> = routes.clone();
        let provider = inner.edge.socket(team_registry_path(&inner.org_id, "ws"));
        let joining =
            GuestRegistry::connect(provider, inner.doc.clone(), &inner.device_id, RegistryTuning::default(), transport);
        let joined = tokio::select! {
            _ = cancel.cancelled() => return,
            joined = joining => joined,
        };
        let backoff = retry.next_from(inner.pace.join_retry, joined.as_ref().err().map_or(Duration::ZERO, SyncError::retry_floor));
        match joined {
            Ok(registry) => break 'join Arc::new(registry),
            Err(error) => tracing::debug!(org = %inner.org_id, %error, "team registry not joined"),
        }
        tokio::select! {
            _ = cancel.cancelled() => return,
            _ = tokio::time::sleep(backoff) => {}
            _ = inner.recheck.notified() => {}
            _ = wake.recv() => {
                retry.reset();
                probe_due = true;
            }
            _ = online.recv() => retry.reset(),
        }
    };
    let mut events = registry.client().events();
    *lock(&inner.registry) = Some(registry);
    member.refresh_view();
    loop {
        // A device that stops beating says nothing: the view is read again
        // when the oldest beat still counted stops counting.
        let lapse = member.next_lapse();
        let event = tokio::select! {
            _ = cancel.cancelled() => break,
            _ = wake.recv() => {
                member.spawn_probe();
                continue;
            }
            _ = inner.recheck.notified() => {
                member.refresh_view();
                continue;
            }
            _ = tokio::time::sleep(lapse.unwrap_or(Duration::from_secs(3600))), if lapse.is_some() => {
                member.refresh_view();
                continue;
            }
            event = events.recv() => event,
        };
        match event {
            // The edge closes the registry socket on a role change. The new
            // socket proves membership, but admin rights need a separate probe.
            Ok(wavex_sync::RegistryEvent::Connected) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                member.refresh_view();
                member.spawn_probe();
            }
            Ok(_) => member.refresh_view(),
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
    let registry = lock(&inner.registry).take();
    if let Some(registry) = registry {
        // Whoever still holds it finishes its write first; the socket
        // closes with the last of them.
        match Arc::try_unwrap(registry) {
            Ok(registry) => registry.shutdown().await,
            Err(shared) => drop(shared),
        }
    }
    member.refresh_view();
}
