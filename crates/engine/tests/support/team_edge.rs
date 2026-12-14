//! An edge for a team's member and one of the team's own machines at once,
//! for tests: each person's registry, the team's registry as its members
//! and its machines reach it (`MockTeamRegistry`, which keeps the edge's
//! rules for both), the chat rooms under both ways in, the tool outputs kept
//! beside a chat, and the machines' own rooms.
//!
//! Who asks is the token's `user@org`; a team's machine is `team-{org}@{org}`
//! with a `tdev-…` device id, as `edge/src/auth.ts` lets one be.
//!
//! What it does as the edge does, because a test here leans on it:
//! - A chat's room belongs to who reached it first (`chat-room.ts`, `owner`):
//!   the team, for a chat a member opened through `/team/{org}/chat2/…`.
//!   Anybody else is turned away with 403.
//! - A member is let into a chat's room, its rows and its tool outputs only
//!   while the team's registry says the chat is theirs and its agent still
//!   theirs to use (`memberChatGate`), and is closed out of a room they are
//!   in once it says otherwise.
//! - A row taken from somebody who named another machine as the chat's host
//!   wakes that machine (`acceptRow` → `queueChatWake` → the machine's room
//!   → a `nudge` frame on its host socket), in the name of the room's
//!   owner. A wake waits for a machine that isn't connected, and is sent
//!   again until the machine says it took it (`nudgeAck`).
//! - A machine's room is its owner's: a team's machine's the team's, so a
//!   member reaches none, by socket or by `POST …/nudge`.
//!
//! - A member writes only into the chat they opened, while its agent is
//!   theirs to use (`memberChatGate`). A chat started from it, and a room
//!   beside a chat (`{chat}--sub--…`), they read and listen to: a write
//!   there is refused with `read_only_chat`, 403 over HTTPS and an error
//!   frame naming the batch on the socket, and what a reader sends beside
//!   (`presence`, `delivered`, `relay`) is dropped. A chat whose agent was
//!   put away is read over HTTPS alone: no socket, and a write is refused
//!   with `agent_archived`. One whose agent they may no longer use is
//!   refused with `no_right`, the socket included; a push on a socket held
//!   from before finds it closed, as the edge closes them out.
//! - A row is a member's message only where its sender says so (`message=1`
//!   over HTTPS, `"message": 1` in a push's header) and the room takes the
//!   batch anew (`chat-authors.ts`). Only that lets the chat's device ask
//!   for the member's connected accounts (`GET /integrations/{org}/chat/…`,
//!   `teamTurnGate`): `not_host`, `no_right`, `no_consent`,
//!   `no_recent_message`.
//! - The machine a member names as a chat's host is woken only where the
//!   team's registry says that machine hosts the chat (`chat-route.ts`).
//! - An admin, and who keeps an agent on a device, asks that device what it
//!   offers (`POST /team/{org}/devices/{device}/rpc`, `team-device-ask.ts`):
//!   one call, passed to the device's host socket as a person's, answered
//!   with what the device says first.
//!
//! What it doesn't do: the rooms never offer the relay layer (`relay: 1`),
//! so every chat stays in generation 2 and is read and written as rows, and
//! what a reader's relay frames come to is proven in `crates/sync` instead.
//! It keeps no thirty minutes: a marked message opens the accounts until the
//! test ends. It counts no asks (`too_many`) and holds no answer to a size
//! (`reply_too_large`). An app's tools aren't served, so no app is refused
//! alone (`no_consent` with `consent: "app"`); the chat's refusal says
//! `consent: "none"`. Team devices are closed to each other's rows as they
//! write, not to each other's chat rooms.

#![allow(dead_code)]
#![allow(clippy::result_large_err)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc};
use tokio_tungstenite::tungstenite::Message;
use wavex_rpc::{DeviceFrameHeader, decode_device_frame, encode_device_frame};
use wavex_sync::chat_frames::{self, frame_type};
use wavex_sync::registry::mock_server::MockRegistryServer;
use wavex_sync::registry::mock_team::{LEFT_TEAM, MemberGate, MockTeamRegistry};

const NOT_YOUR_CHAT: &str = r#"{"error":"forbidden","message":"This chat isn't yours in this team."}"#;
const NOT_THIS_TEAM: &str = r#"{"error":"forbidden","message":"You aren't signed in to this team."}"#;
const FORBIDDEN: &str = r#"{"error":"forbidden"}"#;
const READ_ONLY_CHAT_WORDS: &str = "This chat was started by the agent: you can read it, and nothing of yours is written to it.";
const AGENT_ARCHIVED_WORDS: &str = "This chat's agent was put away: the chat can be read, and nothing is written to it.";
/// What a member is told who may no longer use their chat's agent
/// (`NO_RIGHT`, `edge/src/member-access.ts`).
pub const NO_RIGHT_WORDS: &str =
    "You may no longer use this chat's agent: the chat can be put away or deleted, and is neither read nor written.";
const ADMINS_DEVICES: &str = r#"{"error":"forbidden","message":"Only an admin adds or removes the team's devices."}"#;
/// The calls a team's device is asked this way (`ASKED_METHODS`).
const ASKED_METHODS: &[&str] = &["ListHarnesses", "ListModels", "DeviceStats", "UpdateStatus"];

fn said(error: &str, message: &str) -> String {
    json!({ "error": error, "message": message }).to_string()
}

/// How the edge answers a team's routes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TeamRoutes {
    /// As the edge does today.
    On,
    /// An edge from before there were teams: 404, as for any path it
    /// doesn't know.
    Missing,
    /// Taken and never answered.
    Silent,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub seq: u64,
    pub device: String,
    pub batch_id: String,
    pub bytes: Vec<u8>,
    /// The team's member who wrote it, where one did.
    pub member: Option<String>,
    /// Whether its sender said it is a message a person typed.
    pub message: bool,
}

#[derive(Clone)]
struct Checkpoint {
    bytes: Vec<u8>,
    frontier: Vec<u8>,
    seq: u64,
}

#[derive(Default)]
struct Room {
    owner: Option<String>,
    rows: Vec<Row>,
    batches: HashMap<String, u64>,
    checkpoint: Option<Checkpoint>,
    /// The devices with a socket in the room, one entry a socket.
    present: Vec<String>,
    /// Every device that ever said hello here, in order.
    joined: Vec<String>,
    /// When each member last sent a row they said is a message.
    asked: HashMap<String, Instant>,
}

#[derive(Default)]
struct DeviceRoom {
    owner: Option<String>,
    host: Option<mpsc::UnboundedSender<Vec<u8>>>,
    /// Calls passed to the machine that wait for its answer, by the
    /// connection each was made on.
    asks: HashMap<String, tokio::sync::oneshot::Sender<Result<Value, String>>>,
    /// Wakes the machine hasn't said it took: the chat, and the wake's token.
    pending: Vec<(String, String)>,
    /// Every chat a wake was sent to the machine for, once a send.
    sent: Vec<String>,
}

struct Shared {
    org: String,
    team: Arc<MockTeamRegistry>,
    people: tokio::sync::Mutex<HashMap<String, Arc<MockRegistryServer>>>,
    rooms: Mutex<HashMap<String, Room>>,
    rows_tx: broadcast::Sender<(String, Row)>,
    devices: Mutex<HashMap<String, DeviceRoom>>,
    /// `{owner}/{chat}/{part}` → its content type and bytes.
    blobs: Mutex<HashMap<String, (String, Vec<u8>)>>,
    calls: Mutex<Vec<(Instant, String)>>,
    refused: Mutex<Vec<String>>,
    team_routes: AtomicU8,
    next_token: AtomicU64,
    /// How long a team's device has to answer what it is asked, in ms.
    ask_timeout_ms: AtomicU64,
}

impl Shared {
    fn team_owner(&self) -> String {
        format!("team-{}", self.org)
    }

    fn team_routes(&self) -> TeamRoutes {
        match self.team_routes.load(Ordering::Relaxed) {
            0 => TeamRoutes::On,
            1 => TeamRoutes::Missing,
            _ => TeamRoutes::Silent,
        }
    }

    /// Lets `user` into the chat's room, which is theirs from then on, or
    /// says it is somebody else's.
    fn enter(&self, chat: &str, user: &str) -> bool {
        let mut rooms = self.rooms.lock().unwrap();
        let room = rooms.entry(chat.to_owned()).or_default();
        match &room.owner {
            Some(owner) => owner == user,
            None => {
                room.owner = Some(user.to_owned());
                true
            }
        }
    }

    /// Whose a machine's room is: a team's machine's is the team's, and
    /// anybody else's their own from the first time they reach it.
    fn device_owner(&self, device: &str, user: &str) -> String {
        if device.starts_with("tdev-") {
            return self.team_owner();
        }
        let mut devices = self.devices.lock().unwrap();
        devices.entry(device.to_owned()).or_default().owner.get_or_insert_with(|| user.to_owned()).clone()
    }

    /// Wakes `host` for `chat` in the name of `user` (`deliverWake`): kept
    /// until the machine says it took it, and sent now where it listens.
    fn wake(&self, chat: &str, host: &str, user: &str) {
        if self.device_owner(host, user) != user {
            self.refused.lock().unwrap().push(format!("wake of {host} for {chat} by {user}"));
            return;
        }
        let mut devices = self.devices.lock().unwrap();
        let room = devices.entry(host.to_owned()).or_default();
        let token = match room.pending.iter().find(|(pending, _)| pending == chat) {
            Some((_, token)) => token.clone(),
            None => {
                let token = format!("wake-{}", self.next_token.fetch_add(1, Ordering::Relaxed));
                room.pending.push((chat.to_owned(), token.clone()));
                token
            }
        };
        if let Some(host) = &room.host {
            room.sent.push(chat.to_owned());
            let _ = host.send(nudge_frame(chat, &token));
        }
    }
}

fn nudge_frame(chat: &str, token: &str) -> Vec<u8> {
    let payload = json!({ "chatId": chat, "token": token }).to_string();
    encode_device_frame(&DeviceFrameHeader::new(chat, wavex_rpc::device_room::NUDGE_KIND), payload.as_bytes())
        .expect("a nudge frame")
}

pub struct TeamEdge {
    /// The team's registry: seeded and asked by the test, reached by the
    /// engines through this edge's routes.
    pub team: Arc<MockTeamRegistry>,
    port: u16,
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl TeamEdge {
    pub async fn start(org: &str) -> Self {
        let team = Arc::new(MockTeamRegistry::start().await);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared {
            org: org.to_owned(),
            team: team.clone(),
            people: Default::default(),
            rooms: Default::default(),
            rows_tx: broadcast::channel(4096).0,
            devices: Default::default(),
            blobs: Default::default(),
            calls: Default::default(),
            refused: Default::default(),
            team_routes: AtomicU8::new(0),
            next_token: AtomicU64::new(1),
            ask_timeout_ms: AtomicU64::new(15_000),
        });
        let accept_shared = shared.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(serve(stream, accept_shared.clone()));
            }
        });
        Self { team, port, shared, task }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn set_team_routes(&self, routes: TeamRoutes) {
        let as_number = match routes {
            TeamRoutes::On => 0,
            TeamRoutes::Missing => 1,
            TeamRoutes::Silent => 2,
        };
        self.shared.team_routes.store(as_number, Ordering::Relaxed);
    }

    /// The registry of `user`'s own, as their devices reach it.
    pub async fn person(&self, user: &str) -> Arc<MockRegistryServer> {
        person(&self.shared, user).await
    }

    /// Everything asked of this edge so far, each as `METHOD path` (`WS` for
    /// a socket), with when.
    pub fn calls(&self) -> Vec<(Instant, String)> {
        self.shared.calls.lock().unwrap().clone()
    }

    /// The calls whose path starts with `prefix`.
    pub fn calls_to(&self, prefix: &str) -> Vec<(Instant, String)> {
        self.calls()
            .into_iter()
            .filter(|(_, call)| call.split_once(' ').is_some_and(|(_, path)| path.starts_with(prefix)))
            .collect()
    }

    /// What this edge turned away, in words.
    pub fn refused(&self) -> Vec<String> {
        self.shared.refused.lock().unwrap().clone()
    }

    pub fn rows(&self, chat: &str) -> Vec<Row> {
        self.shared.rooms.lock().unwrap().get(chat).map(|room| room.rows.clone()).unwrap_or_default()
    }

    /// The rows the team's members wrote into the room.
    pub fn member_rows(&self, chat: &str) -> Vec<Row> {
        self.rows(chat).into_iter().filter(|row| row.member.is_some()).collect()
    }

    /// What the chat's device is told when it asks for its member's
    /// connected accounts (`teamTurnGate`): the apps it may read, or the
    /// code it is refused with. With the apps of those still waiting for the
    /// member's yes (`needsConsent`).
    pub fn turn(&self, device: &str, chat: &str) -> Result<(Vec<String>, Vec<String>), String> {
        turn(&self.shared, device, chat).map_err(|(_, code, _)| code.to_owned())
    }

    /// How long a team's device has to answer what it is asked.
    pub fn set_ask_timeout(&self, timeout: Duration) {
        self.shared.ask_timeout_ms.store(timeout.as_millis() as u64, Ordering::Relaxed);
    }

    pub fn room_owner(&self, chat: &str) -> Option<String> {
        self.shared.rooms.lock().unwrap().get(chat).and_then(|room| room.owner.clone())
    }

    /// The devices with a socket in the chat's room right now.
    pub fn in_room(&self, chat: &str) -> Vec<String> {
        self.shared.rooms.lock().unwrap().get(chat).map(|room| room.present.clone()).unwrap_or_default()
    }

    /// Every device that ever joined the chat's room, in order.
    pub fn joined(&self, chat: &str) -> Vec<String> {
        self.shared.rooms.lock().unwrap().get(chat).map(|room| room.joined.clone()).unwrap_or_default()
    }

    /// The chats `device` was sent a wake for, once a send.
    pub fn wakes(&self, device: &str) -> Vec<String> {
        self.shared.devices.lock().unwrap().get(device).map(|room| room.sent.clone()).unwrap_or_default()
    }

    /// The wakes `device` hasn't said it took.
    pub fn pending_wakes(&self, device: &str) -> usize {
        self.shared.devices.lock().unwrap().get(device).map_or(0, |room| room.pending.len())
    }

    pub fn host_connected(&self, device: &str) -> bool {
        self.shared.devices.lock().unwrap().get(device).is_some_and(|room| room.host.is_some())
    }

    /// A tool's output kept beside `chat` for `owner`, as its host put it.
    pub fn blob(&self, owner: &str, chat: &str, part: &str) -> Option<Vec<u8>> {
        self.shared.blobs.lock().unwrap().get(&format!("{owner}/{chat}/{part}")).map(|(_, bytes)| bytes.clone())
    }

    pub fn put_blob(&self, owner: &str, chat: &str, part: &str, bytes: &[u8]) {
        self.shared
            .blobs
            .lock()
            .unwrap()
            .insert(format!("{owner}/{chat}/{part}"), ("text/plain; charset=utf-8".into(), bytes.to_vec()));
    }
}

impl Drop for TeamEdge {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn person(shared: &Shared, user: &str) -> Arc<MockRegistryServer> {
    let mut people = shared.people.lock().await;
    if let Some(registry) = people.get(user) {
        return registry.clone();
    }
    let registry = Arc::new(MockRegistryServer::start().await);
    people.insert(user.to_owned(), registry.clone());
    registry
}

type Ws = tokio_tungstenite::WebSocketStream<TcpStream>;

struct Asked {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
}

impl Asked {
    fn socket(&self) -> bool {
        self.headers.get("upgrade").is_some_and(|upgrade| upgrade.eq_ignore_ascii_case("websocket"))
    }

    fn token(&self) -> Option<String> {
        let bearer = self.headers.get("authorization").and_then(|value| value.strip_prefix("Bearer "));
        Some(self.query.get("token").map(String::as_str).or(bearer)?.replace("%40", "@").replace("%7E", "~"))
    }

    /// Who asks, by the token: `user@org`, and `owner@org~device` for a
    /// team's machine, whose key is one device's and says which.
    fn user(&self, org: &str) -> Option<String> {
        let token = self.token()?;
        let (user, rest) = token.split_once('@')?;
        let token_org = rest.split_once('~').map_or(rest, |(org, _)| org);
        (token_org == org && !user.is_empty()).then(|| user.to_owned())
    }

    /// The device that asks: the one a machine's key is for, whatever the
    /// call says, and otherwise the one the call names.
    fn device(&self) -> String {
        let keyed = self.token().and_then(|token| token.split_once('~').map(|(_, device)| device.to_owned()));
        keyed.unwrap_or_else(|| self.query.get("device").cloned().unwrap_or_default())
    }
}

/// Reads the head of the request without taking it off the socket.
async fn peek_head(stream: &TcpStream) -> Option<Asked> {
    let mut buf = vec![0u8; 32 * 1024];
    for _ in 0..400 {
        let n = stream.peek(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        let Some(end) = buf[..n].windows(4).position(|window| window == b"\r\n\r\n") else {
            tokio::time::sleep(Duration::from_millis(5)).await;
            continue;
        };
        let head = String::from_utf8_lossy(&buf[..end]).into_owned();
        let mut lines = head.lines();
        let mut words = lines.next()?.split_whitespace();
        let method = words.next()?.to_owned();
        let target = words.next()?.to_owned();
        let (path, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
        let query = query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(key, value)| (key.trim().to_ascii_lowercase(), value.trim().to_owned()))
            .collect();
        return Some(Asked { method, path: path.to_owned(), query, headers });
    }
    None
}

/// Takes the request off the socket: its body.
async fn read_body(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut request = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = stream.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        request.extend_from_slice(&buf[..n]);
        let Some(end) = request.windows(4).position(|window| window == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&request[..end]).into_owned();
        let length = head
            .lines()
            .find_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().ok()).flatten()
            })
            .unwrap_or(0);
        while request.len() < end + 4 + length {
            let n = stream.read(&mut buf).await.ok()?;
            if n == 0 {
                return None;
            }
            request.extend_from_slice(&buf[..n]);
        }
        return Some(request[end + 4..end + 4 + length].to_vec());
    }
}

async fn answer_bytes(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status} Test\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body).await;
    let _ = stream.flush().await;
}

async fn answer(stream: &mut TcpStream, status: u16, body: &str) {
    answer_bytes(stream, status, "application/json", body.as_bytes()).await;
}

/// Answers a request that was only looked at so far.
async fn turn_away(mut stream: TcpStream, status: u16, body: &str) {
    let _ = read_body(&mut stream).await;
    answer(&mut stream, status, body).await;
}

async fn serve(mut stream: TcpStream, shared: Arc<Shared>) {
    let Some(asked) = peek_head(&stream).await else {
        return;
    };
    let label = if asked.socket() { "WS" } else { asked.method.as_str() };
    shared.calls.lock().unwrap().push((Instant::now(), format!("{label} {}", asked.path)));
    let parts: Vec<&str> = asked.path.trim_matches('/').split('/').collect();
    let teams = matches!(parts.first(), Some(&"team") | Some(&"integrations"));
    if teams {
        match shared.team_routes() {
            TeamRoutes::On => {}
            TeamRoutes::Missing => return turn_away(stream, 404, "not found").await,
            TeamRoutes::Silent => {
                // Held open and never answered, until whoever asked gives up.
                let mut sink = [0u8; 4096];
                let _ = tokio::time::timeout(Duration::from_secs(120), async {
                    while stream.read(&mut sink).await.is_ok_and(|n| n > 0) {}
                })
                .await;
                return;
            }
        }
    }
    let Some(user) = asked.user(&shared.org) else {
        let body = if teams { NOT_THIS_TEAM } else { r#"{"error":"unauthorized"}"# };
        return turn_away(stream, if teams { 403 } else { 401 }, body).await;
    };
    let refuse = |what: &str| shared.refused.lock().unwrap().push(format!("{label} {} as {user}: {what}", asked.path));
    let machine = user == shared.team_owner();
    if teams {
        // A team's own device asks what its chat's member lets it read.
        if machine && matches!(parts.as_slice(), ["integrations", _, "chat", ..]) {
            let device = asked.device();
            let sent: Value = read_body(&mut stream)
                .await
                .and_then(|body| serde_json::from_slice(&body).ok())
                .unwrap_or_default();
            if parts.get(1) != Some(&shared.org.as_str()) || !device.starts_with("tdev-") {
                return answer(&mut stream, 403, &said("forbidden", "Only a team's own device asks for a member's chat.")).await;
            }
            let chat = parts.get(3).copied().unwrap_or_default();
            return match (asked.method.as_str(), parts.len(), turn(&shared, &device, chat)) {
                (_, _, Err((status, code, message))) => {
                    refuse(code);
                    let mut refusal: Value = serde_json::from_str(&said(code, message)).unwrap_or_default();
                    // Which yes it waits for (`noConsent`): none at all here.
                    if code == "no_consent" {
                        refusal["consent"] = json!("none");
                    }
                    answer(&mut stream, status, &refusal.to_string()).await
                }
                // An app's tools, and a call of one: refused by name for an
                // app the member's yes isn't for (`consent: "app"`).
                ("GET", 5, Ok((apps, asks))) | ("POST", 5, Ok((apps, asks))) if matches!(parts[4], "tools" | "call") => {
                    let app = match parts[4] {
                        "call" => sent["app"].as_str().unwrap_or_default().to_owned(),
                        _ => asked.query.get("app").cloned().unwrap_or_default(),
                    };
                    if !apps.contains(&app) {
                        refuse("app_not_allowed");
                        return answer(&mut stream, 403, &said("app_not_allowed", "This agent may not read that app.")).await;
                    }
                    if asks.contains(&app) {
                        refuse("no_consent");
                        let message = format!("The chat's member hasn't let this agent read their {app} yet: it was given that app after they said yes.");
                        let refusal = json!({ "error": "no_consent", "message": message, "consent": "app" });
                        return answer(&mut stream, 403, &refusal.to_string()).await;
                    }
                    let tools = json!([{ "name": "SEARCH", "title": "Search", "description": "Search.", "input": { "type": "object" }, "writes": false }]);
                    let body = if parts[4] == "tools" {
                        json!({ "app": app, "tools": tools })
                    } else {
                        json!({ "ok": true, "result": { "app": app, "hits": 1 } })
                    };
                    answer(&mut stream, 200, &body.to_string()).await
                }
                ("GET", 4, Ok((apps, asks))) => {
                    let apps: Vec<Value> = apps
                        .iter()
                        .map(|app| {
                            json!({
                                "id": app,
                                "name": app,
                                "connection": { "state": "connected" },
                                "needsConsent": asks.contains(app),
                            })
                        })
                        .collect();
                    answer(&mut stream, 200, &json!({ "available": true, "apps": apps }).to_string()).await
                }
                _ => answer(&mut stream, 404, r#"{"error":"not_found"}"#).await,
            };
        }
        // Only a person reaches a team as its member.
        if machine {
            refuse("a machine on the members' routes");
            return turn_away(stream, 403, r#"{"error":"forbidden","message":"Only a person reaches a team as its member."}"#).await;
        }
        return serve_member(stream, &asked, &parts, &user, &shared).await;
    }
    let device = asked.device();
    if machine && !device.starts_with("tdev-") && parts.first() != Some(&"blob") && parts.first() != Some(&"health") {
        refuse("the team's key on a device that isn't the team's");
        return turn_away(stream, 403, r#"{"error":"revoked","message":"This team device is not enrolled."}"#).await;
    }
    if asked.socket() {
        match parts.as_slice() {
            ["registry", _, "ws"] => {
                let upstream = if machine {
                    shared.team.machine_ws_url(&device)
                } else {
                    person(&shared, &user).await.url()
                };
                let Ok((upstream, _)) = tokio_tungstenite::connect_async(upstream).await else {
                    return turn_away(stream, 503, "{}").await;
                };
                let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                pump(ws, upstream).await;
            }
            ["chat2", chat, "ws"] => {
                if !shared.enter(chat, &user) {
                    refuse("somebody else's chat room");
                    return turn_away(stream, 403, FORBIDDEN).await;
                }
                let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                let peer = ChatPeer { user, device, host: asked.query.get("hostDevice").cloned(), member: None };
                serve_chat(ws, chat.to_string(), peer, shared).await;
            }
            ["device", room, "ws"] => {
                if shared.device_owner(room, &user) != user {
                    refuse("somebody else's machine");
                    return turn_away(stream, 403, FORBIDDEN).await;
                }
                let host = asked.query.get("role").map(String::as_str) == Some("host");
                let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                serve_device(ws, room.to_string(), host, shared).await;
            }
            _ => turn_away(stream, 404, "not found").await,
        }
        return;
    }
    let Some(body) = read_body(&mut stream).await else {
        return;
    };
    match (asked.method.as_str(), parts.as_slice()) {
        ("GET", ["health"]) => answer(&mut stream, 200, "{}").await,
        ("GET", ["registry", _, "rows"]) => {
            let since = asked.query.get("since").and_then(|since| since.parse::<u64>().ok());
            let rows = if machine {
                shared.team.machine_rows(since)
            } else {
                person(&shared, &user).await.pull(since.unwrap_or(0))
            };
            answer(&mut stream, 200, &rows).await;
        }
        ("POST", ["registry", _, "push"]) => {
            let body = String::from_utf8_lossy(&body);
            let result = if machine {
                shared.team.machine_push(&device, &body)
            } else {
                person(&shared, &user).await.apply_push(&device, &body).map_err(|refusal| (400, refusal))
            };
            match result {
                Ok(ack) => answer(&mut stream, 200, &ack).await,
                Err((status, refusal)) => answer(&mut stream, status, &refusal).await,
            }
        }
        (method, ["chat2", chat, route]) => {
            if !shared.enter(chat, &user) {
                refuse("somebody else's chat room");
                return answer(&mut stream, 403, FORBIDDEN).await;
            }
            let host = asked.query.get("hostDevice").cloned();
            chat_http(&mut stream, &shared, &asked, method, chat, route, &body, &user, host, true, None).await;
        }
        ("PUT", ["blob", chat, part]) => {
            if !shared.enter(chat, &user) {
                refuse("a tool's output into somebody else's chat");
                return answer(&mut stream, 403, FORBIDDEN).await;
            }
            let kind = asked.headers.get("content-type").cloned().unwrap_or_default();
            shared.blobs.lock().unwrap().insert(format!("{user}/{chat}/{}", unescape(part)), (kind, body));
            answer(&mut stream, 200, "{}").await;
        }
        ("GET", ["blob", chat, part]) => {
            let found = shared.blobs.lock().unwrap().get(&format!("{user}/{chat}/{}", unescape(part))).cloned();
            match found {
                Some((kind, bytes)) => answer_bytes(&mut stream, 200, &kind, &bytes).await,
                None => answer(&mut stream, 404, r#"{"error":"not_found"}"#).await,
            }
        }
        ("POST", ["device", room, "nudge"]) => {
            if shared.device_owner(room, &user) != user {
                refuse("a wake of somebody else's machine");
                return answer(&mut stream, 403, FORBIDDEN).await;
            }
            let asked_chat = serde_json::from_slice::<Value>(&body).ok().and_then(|body| body["chatId"].as_str().map(str::to_owned));
            if let Some(chat) = asked_chat {
                shared.wake(&chat, room, &user);
            }
            answer(&mut stream, 200, "{}").await;
        }
        _ => answer(&mut stream, 404, "not found").await,
    }
}

fn unescape(segment: &str) -> String {
    let mut out = Vec::with_capacity(segment.len());
    let bytes = segment.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let hex = (bytes[at] == b'%' && at + 2 < bytes.len() + 0)
            .then(|| std::str::from_utf8(&bytes[at + 1..(at + 3).min(bytes.len())]).ok())
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A team's routes for a member (`team-routes.ts`, `integrations/team.ts`).
async fn serve_member(mut stream: TcpStream, asked: &Asked, parts: &[&str], member: &str, shared: &Arc<Shared>) {
    let org = parts.get(1).copied().unwrap_or_default();
    if org != shared.org {
        return turn_away(stream, 403, NOT_THIS_TEAM).await;
    }
    let team = &shared.team;
    let owner = shared.team_owner();
    let left = json!({ "error": "forbidden", "message": LEFT_TEAM }).to_string();
    if asked.socket() {
        match parts {
            ["team", _, "registry", "ws"] => {
                // The room itself says whether this member is let in.
                let Ok((upstream, _)) = tokio_tungstenite::connect_async(team.ws_url(member)).await else {
                    return turn_away(stream, 403, &left).await;
                };
                let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                pump(ws, upstream).await;
            }
            ["team", _, "chat2", chat, "ws"] => {
                match team.member_gate(member, chat) {
                    MemberGate::Writes | MemberGate::Listens => {}
                    // Read by one request at a time: no socket is held there.
                    MemberGate::Reads => {
                        return turn_away(stream, 403, &said("agent_archived", AGENT_ARCHIVED_WORDS)).await;
                    }
                    MemberGate::Refused if team.member_uses_no_more(member, chat) => {
                        return turn_away(stream, 403, &said("no_right", NO_RIGHT_WORDS)).await;
                    }
                    MemberGate::Refused => return turn_away(stream, 403, NOT_YOUR_CHAT).await,
                }
                if !shared.enter(chat, &owner) {
                    return turn_away(stream, 403, NOT_YOUR_CHAT).await;
                }
                let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                let peer = ChatPeer {
                    user: owner,
                    device: asked.device(),
                    host: hosts_chat(shared, chat, asked.query.get("hostDevice")),
                    member: Some(member.to_owned()),
                };
                serve_chat(ws, chat.to_string(), peer, shared.clone()).await;
            }
            _ => turn_away(stream, 404, r#"{"error":"not_found"}"#).await,
        }
        return;
    }
    let Some(body) = read_body(&mut stream).await else {
        return;
    };
    let text = String::from_utf8_lossy(&body).into_owned();
    let method = asked.method.as_str();
    let result = match (method, parts) {
        ("GET", ["team", _, "registry", "rows"]) => team.rows(member),
        ("POST", ["team", _, "registry", "push"]) => team.push(member, &text),
        ("GET", ["integrations", _, "consents"]) => team.consents(member),
        ("PUT", ["integrations", _, "consents", agent]) => {
            let apps = serde_json::from_str::<Value>(&text).ok().and_then(|body| {
                let apps = body.get("apps")?.as_array()?;
                Some(apps.iter().filter_map(|app| app.as_str().map(str::to_owned)).collect::<Vec<String>>())
            });
            team.give_consent_for(member, agent, apps.as_deref())
        }
        ("DELETE", ["integrations", _, "consents", agent]) => team.take_consent(member, agent),
        ("POST", ["team", _, "devices", device, "rpc"]) => {
            return ask_device(&mut stream, shared, member, device, &text).await;
        }
        ("GET", ["team", _, "devices"]) if team.is_admin(member) => {
            let devices: Vec<Value> = team
                .kept_devices()
                .unwrap_or_default()
                .into_iter()
                .map(|device| json!({ "deviceId": device, "enrolled": true }))
                .collect();
            Ok(json!({ "devices": devices }).to_string())
        }
        (_, ["team", _, "devices", ..]) => Err((403, ADMINS_DEVICES.to_owned())),
        (_, ["team", _, "chat2", chat, route]) => {
            // What a member does in a chat of theirs: read it, and write to it.
            let theirs = matches!((*route, method), ("checkpoint" | "tail" | "diff" | "stats", "GET") | ("rows", "GET" | "POST"));
            if !theirs {
                return answer(&mut stream, 404, r#"{"error":"not_found"}"#).await;
            }
            // Read where they read, written only where they write.
            match (team.member_gate(member, chat), method) {
                (MemberGate::Refused, _) if team.member_uses_no_more(member, chat) => {
                    shared.refused.lock().unwrap().push(format!("{method} {} as {member}: no_right", asked.path));
                    return answer(&mut stream, 403, &said("no_right", NO_RIGHT_WORDS)).await;
                }
                (MemberGate::Refused, _) => return answer(&mut stream, 403, NOT_YOUR_CHAT).await,
                (MemberGate::Writes, _) | (MemberGate::Listens | MemberGate::Reads, "GET") => {}
                (MemberGate::Listens, _) => {
                    shared.refused.lock().unwrap().push(format!("POST {} as {member}: read_only_chat", asked.path));
                    return answer(&mut stream, 403, &said("read_only_chat", READ_ONLY_CHAT_WORDS)).await;
                }
                (MemberGate::Reads, _) => {
                    shared.refused.lock().unwrap().push(format!("POST {} as {member}: agent_archived", asked.path));
                    return answer(&mut stream, 403, &said("agent_archived", AGENT_ARCHIVED_WORDS)).await;
                }
            }
            if !shared.enter(chat, &owner) {
                return answer(&mut stream, 403, NOT_YOUR_CHAT).await;
            }
            let host = hosts_chat(shared, chat, asked.query.get("hostDevice"));
            let writer = Some(member);
            return chat_http(&mut stream, shared, asked, method, chat, route, &body, &owner, host, false, writer).await;
        }
        ("GET" | "HEAD", ["team", _, "blob", chat, part]) => {
            if team.member_gate(member, chat) == MemberGate::Refused {
                return answer(&mut stream, 403, NOT_YOUR_CHAT).await;
            }
            let found = shared.blobs.lock().unwrap().get(&format!("{owner}/{chat}/{}", unescape(part))).cloned();
            return match found {
                Some((kind, bytes)) if method == "GET" => answer_bytes(&mut stream, 200, &kind, &bytes).await,
                Some((kind, _)) => answer_bytes(&mut stream, 200, &kind, &[]).await,
                None => answer(&mut stream, 404, r#"{"error":"not_found"}"#).await,
            };
        }
        _ => Err((404, r#"{"error":"not_found"}"#.to_owned())),
    };
    match result {
        Ok(body) => answer(&mut stream, 200, &body).await,
        Err((status, body)) => answer(&mut stream, status, &body).await,
    }
}

async fn pump(
    client: Ws,
    server: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>,
) {
    let (mut client_tx, mut client_rx) = client.split();
    let (mut server_tx, mut server_rx) = server.split();
    let up = async {
        while let Some(Ok(message)) = client_rx.next().await {
            if server_tx.send(message).await.is_err() {
                return;
            }
        }
        let _ = server_tx.close().await;
    };
    let down = async {
        while let Some(Ok(message)) = server_rx.next().await {
            if client_tx.send(message).await.is_err() {
                return;
            }
        }
        let _ = client_tx.close().await;
    };
    tokio::select! {
        _ = up => {}
        _ = down => {}
    }
}

fn state_frame(room: Option<&Room>) -> Vec<u8> {
    let head_seq = room.map_or(0, |room| room.rows.len() as u64);
    let checkpoint = room.and_then(|room| room.checkpoint.as_ref());
    let state = json!({
        "headSeq": head_seq,
        "seqFloor": 0,
        "checkpointSeq": checkpoint.map_or(0, |checkpoint| checkpoint.seq),
        "checkpointSize": checkpoint.map_or(0, |checkpoint| checkpoint.bytes.len()),
        "rowCount": head_seq,
        "rowBytes": 0,
    });
    chat_frames::encode(frame_type::STATE, &state, checkpoint.map_or(&[][..], |checkpoint| &checkpoint.frontier))
}

fn row_frame(row: &Row) -> Vec<u8> {
    chat_frames::encode(
        frame_type::ROW,
        &json!({ "seq": row.seq, "device": row.device, "batchId": row.batch_id }),
        &row.bytes,
    )
}

/// Takes one batch into the room: its seq, and the row where it is new.
/// `member` is the team's member who sent it, and `message` whether they
/// said it is a message of theirs: noted only with a batch the room takes
/// anew (`noteMemberRow`).
fn accept_row(
    shared: &Shared,
    chat: &str,
    device: &str,
    batch_id: &str,
    bytes: &[u8],
    member: Option<&str>,
    message: bool,
) -> (u64, bool) {
    let (seq, row) = {
        let mut rooms = shared.rooms.lock().unwrap();
        let room = rooms.entry(chat.to_owned()).or_default();
        match room.batches.get(batch_id) {
            Some(seq) => (*seq, None),
            None => {
                let seq = room.rows.len() as u64 + 1;
                let message = message && member.is_some();
                if let Some(member) = member.filter(|_| message) {
                    room.asked.insert(member.to_owned(), Instant::now());
                }
                let row = Row {
                    seq,
                    device: device.to_owned(),
                    batch_id: batch_id.to_owned(),
                    bytes: bytes.to_vec(),
                    member: member.map(str::to_owned),
                    message,
                };
                room.rows.push(row.clone());
                room.batches.insert(batch_id.to_owned(), seq);
                (seq, Some(row))
            }
        }
    };
    let dup = row.is_none();
    if let Some(row) = row {
        let _ = shared.rows_tx.send((chat.to_owned(), row));
    }
    (seq, dup)
}

/// A chat room's routes beside its socket. `hosts` is whether the asker may
/// do what only a chat's own side does (post a checkpoint).
#[allow(clippy::too_many_arguments)]
async fn chat_http(
    stream: &mut TcpStream,
    shared: &Shared,
    asked: &Asked,
    method: &str,
    chat: &str,
    route: &str,
    body: &[u8],
    user: &str,
    host: Option<String>,
    hosts: bool,
    member: Option<&str>,
) {
    match (method, route) {
        ("GET", "rows") => {
            let after = asked.query.get("after").and_then(|after| after.parse::<u64>().ok()).unwrap_or(0);
            let (state, rows, head_seq) = {
                let rooms = shared.rooms.lock().unwrap();
                let room = rooms.get(chat);
                let head_seq = room.map_or(0, |room| room.rows.len() as u64);
                let rows: Vec<Row> =
                    room.map(|room| room.rows.iter().filter(|row| row.seq > after).cloned().collect()).unwrap_or_default();
                (state_frame(room), rows, head_seq)
            };
            let mut frames = vec![state];
            frames.extend(rows.iter().map(row_frame));
            frames.push(chat_frames::encode(frame_type::ROWS_DONE, &json!({ "headSeq": head_seq }), &[]));
            let mut out = Vec::new();
            for frame in frames {
                out.extend_from_slice(&(frame.len() as u32).to_le_bytes());
                out.extend_from_slice(&frame);
            }
            answer_bytes(stream, 200, "application/octet-stream", &out).await;
        }
        ("POST", "rows") => {
            let batch = asked.query.get("batchId").cloned().unwrap_or_default();
            let device = asked.device();
            // Said once, and exactly so (`saysMessage`).
            let message = asked.query.get("message").map(String::as_str) == Some("1");
            let (seq, dup) = accept_row(shared, chat, &device, &batch, body, member, message);
            if let Some(host) = host.filter(|host| *host != device) {
                shared.wake(chat, &host, user);
            }
            answer(stream, 200, &json!({ "batchId": batch, "seq": seq, "dup": dup }).to_string()).await;
        }
        ("GET", "checkpoint") => {
            let found = shared.rooms.lock().unwrap().get(chat).and_then(|room| room.checkpoint.clone());
            match found {
                Some(checkpoint) => answer_bytes(stream, 200, "application/octet-stream", &checkpoint.bytes).await,
                None => answer(stream, 404, r#"{"error":"not_found"}"#).await,
            }
        }
        ("POST", "checkpoint") if hosts && !asked.query.contains_key("staged") => {
            let seq = asked.query.get("seqCovered").and_then(|seq| seq.parse::<u64>().ok()).unwrap_or(0);
            let frontier = asked
                .headers
                .get("x-chat2-frontier")
                .and_then(|frontier| base64::engine::general_purpose::STANDARD.decode(frontier).ok())
                .unwrap_or_default();
            shared.rooms.lock().unwrap().entry(chat.to_owned()).or_default().checkpoint =
                Some(Checkpoint { bytes: body.to_vec(), frontier, seq });
            answer(stream, 200, "{}").await;
        }
        _ => answer(stream, 404, r#"{"error":"not_found"}"#).await,
    }
}

struct ChatPeer {
    /// In whose name the room is reached: its owner.
    user: String,
    device: String,
    /// The machine the peer says the chat runs on, where it isn't the peer.
    host: Option<String>,
    /// The team's member the peer is, by the team's routes.
    member: Option<String>,
}

async fn serve_chat(ws: Ws, chat: String, peer: ChatPeer, shared: Arc<Shared>) {
    let (mut tx, mut rx) = ws.split();
    let mut broadcasts = shared.rows_tx.subscribe();
    let mut device = peer.device.clone();
    let mut joined = false;
    let mut said_hello = false;
    let mut gate = tokio::time::interval(Duration::from_millis(100));
    loop {
        tokio::select! {
            message = rx.next() => {
                let Some(Ok(message)) = message else { break };
                let bytes = match message {
                    Message::Binary(bytes) => bytes.to_vec(),
                    Message::Text(text) if text.as_str() == "ping" => {
                        let _ = tx.send(Message::Text("pong".into())).await;
                        continue;
                    }
                    Message::Close(_) => break,
                    _ => continue,
                };
                let Some(frame) = chat_frames::decode(&bytes) else { continue };
                match frame.kind {
                    frame_type::HELLO => {
                        if let Some(said) = frame.header["device"].as_str().filter(|said| !said.is_empty()) {
                            device = said.to_owned();
                        }
                        let state = {
                            let mut rooms = shared.rooms.lock().unwrap();
                            let room = rooms.entry(chat.clone()).or_default();
                            if !said_hello {
                                room.present.push(device.clone());
                                room.joined.push(device.clone());
                            }
                            state_frame(Some(room))
                        };
                        said_hello = true;
                        if tx.send(Message::Binary(state)).await.is_err() {
                            break;
                        }
                    }
                    frame_type::ROWS_REQ => {
                        let after = frame.header["after"].as_u64().unwrap_or(0);
                        let exclude_own = frame.header["excludeOwn"].as_bool().unwrap_or(false);
                        let (rows, head_seq) = {
                            let rooms = shared.rooms.lock().unwrap();
                            let room = rooms.get(&chat);
                            let rows: Vec<Row> = room
                                .map(|room| room.rows.iter().filter(|row| row.seq > after).cloned().collect())
                                .unwrap_or_default();
                            (rows, room.map_or(0, |room| room.rows.len() as u64))
                        };
                        let mut failed = false;
                        for row in rows {
                            if exclude_own && row.device == device {
                                continue;
                            }
                            if tx.send(Message::Binary(row_frame(&row))).await.is_err() {
                                failed = true;
                                break;
                            }
                        }
                        let done = chat_frames::encode(frame_type::ROWS_DONE, &json!({ "headSeq": head_seq }), &[]);
                        if failed || tx.send(Message::Binary(done)).await.is_err() {
                            break;
                        }
                        joined = true;
                    }
                    // One who may no longer use the chat's agent is closed
                    // out of the room as their right goes (`member-drop`):
                    // what they push as it goes finds the room closed, and
                    // is refused by name over HTTPS.
                    frame_type::PUSH | frame_type::ENQUEUE
                        if peer.member.as_deref().is_some_and(|member| shared.team.member_uses_no_more(member, &chat)) =>
                    {
                        let _ = tx.close().await;
                        break;
                    }
                    // A reader writes nothing: its push is refused by name,
                    // so that it is dropped and not sent again.
                    frame_type::PUSH | frame_type::ENQUEUE
                        if peer.member.as_deref().is_some_and(|member| shared.team.member_gate(member, &chat) != MemberGate::Writes) =>
                    {
                        let batch_id = frame.header["batchId"].as_str().unwrap_or_default().to_owned();
                        shared.refused.lock().unwrap().push(format!("push into {chat} by a reader: read_only_chat"));
                        let error = chat_frames::encode(
                            frame_type::ERROR,
                            &json!({ "code": "read_only_chat", "message": READ_ONLY_CHAT_WORDS, "batchId": batch_id }),
                            &[],
                        );
                        if tx.send(Message::Binary(error)).await.is_err() {
                            break;
                        }
                    }
                    frame_type::PUSH => {
                        let batch_id = frame.header["batchId"].as_str().unwrap_or_default().to_owned();
                        let message = frame.header["message"].as_u64() == Some(1) && frame.header["message"].is_u64();
                        let (seq, dup) =
                            accept_row(&shared, &chat, &device, &batch_id, &frame.payload, peer.member.as_deref(), message);
                        // Whoever the chat runs on is told there is something
                        // for it, where that isn't who wrote.
                        if let Some(host) = peer.host.as_deref().filter(|host| *host != device) {
                            shared.wake(&chat, host, &peer.user);
                        }
                        let ack = chat_frames::encode(frame_type::ACK, &json!({ "batchId": batch_id, "seq": seq, "dup": dup }), &[]);
                        if tx.send(Message::Binary(ack)).await.is_err() {
                            break;
                        }
                    }
                    frame_type::PROBE => {
                        let head_seq = shared.rooms.lock().unwrap().get(&chat).map_or(0, |room| room.rows.len() as u64);
                        let ok = chat_frames::encode(frame_type::PROBE_OK, &json!({ "headSeq": head_seq }), &[]);
                        if tx.send(Message::Binary(ok)).await.is_err() {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            broadcast = broadcasts.recv() => {
                let Ok((room, row)) = broadcast else { continue };
                if room != chat || !joined || row.device == device {
                    continue;
                }
                if tx.send(Message::Binary(row_frame(&row))).await.is_err() {
                    break;
                }
            }
            // A member is in the room only while the team's registry says
            // the chat is theirs (`dropLapsedMembers`).
            _ = gate.tick() => {
                if peer.member.as_deref().is_some_and(|member| {
                    !matches!(shared.team.member_gate(member, &chat), MemberGate::Writes | MemberGate::Listens)
                }) {
                    let _ = tx.close().await;
                    break;
                }
            }
        }
    }
    if said_hello
        && let Some(room) = shared.rooms.lock().unwrap().get_mut(&chat)
        && let Some(at) = room.present.iter().position(|present| *present == device)
    {
        room.present.remove(at);
    }
}

/// The machine a member named as the chat's host, where the team's registry
/// says that machine hosts the chat (`chat-route.ts`): no other is woken
/// on a member's word.
fn hosts_chat(shared: &Shared, room: &str, hint: Option<&String>) -> Option<String> {
    let chat = room.split("--sub--").next().unwrap_or(room);
    let host = shared.team.row("chats", chat).filter(|row| !row.deleted)?.fields.get("deviceId")?.as_str()?.to_owned();
    hint.filter(|hint| **hint == host).cloned()
}

/// What the device that hosts `chat` may read for the chat's member
/// (`teamTurnGate`): the apps, and of those the ones the member hasn't said
/// yes to. Or the status, code and words it is refused with.
fn turn(shared: &Shared, device: &str, chat: &str) -> Result<(Vec<String>, Vec<String>), (u16, &'static str, &'static str)> {
    let Some(turn) = shared.team.member_turn(device, chat) else {
        return Err((403, "not_host", "This device doesn't host that chat for a member of the team."));
    };
    if !turn.uses {
        return Err((403, "no_right", "The chat's member may no longer use this agent."));
    }
    let Some(consented) = turn.consented else {
        return Err((403, "no_consent", "The chat's member hasn't let this agent read their connected accounts."));
    };
    let asked = shared.rooms.lock().unwrap().get(chat).is_some_and(|room| room.asked.contains_key(&turn.member));
    if !asked {
        return Err((
            403,
            "no_recent_message",
            "The chat's member hasn't sent a message here recently; their accounts are read only while they are asking.",
        ));
    }
    let asks = turn.integrations.iter().filter(|app| !consented.contains(app)).cloned().collect();
    Ok((turn.integrations, asks))
}

/// `POST /team/{org}/devices/{device}/rpc` as `member`: one call to one of
/// the team's devices, for an admin or who keeps an agent there.
async fn ask_device(stream: &mut TcpStream, shared: &Arc<Shared>, member: &str, device: &str, body: &str) {
    let team = &shared.team;
    let refuse = |code: &str| shared.refused.lock().unwrap().push(format!("ask of {device} as {member}: {code}"));
    if team.has_left(member) {
        return answer(stream, 403, &said("left_team", LEFT_TEAM)).await;
    }
    let admin = team.is_admin(member);
    if !admin && !team.keeps_agent_on(member, device) {
        refuse("forbidden");
        let words = "Only an admin, or who keeps an agent on this device, asks what it offers.";
        return answer(stream, 403, &said("forbidden", words)).await;
    }
    if !device.starts_with("tdev-") || team.kept_devices().is_some_and(|kept| !kept.iter().any(|kept| kept == device)) {
        refuse("not_found");
        return answer(stream, 404, &said("not_found", "No such device in this team.")).await;
    }
    let Ok(asked) = serde_json::from_str::<Value>(body) else {
        return answer(stream, 400, &said("bad_request", "Body must be a JSON object.")).await;
    };
    let Some(method) = asked["method"].as_str() else {
        return answer(stream, 400, &said("bad_request", "Expected {method, params}.")).await;
    };
    if !ASKED_METHODS.contains(&method) {
        refuse("method_not_asked");
        let words = "A team's device is asked only ListHarnesses, ListModels, DeviceStats and UpdateStatus this way.";
        return answer(stream, 403, &said("method_not_asked", words)).await;
    }
    let params = match &asked["params"] {
        Value::Null => json!({}),
        Value::Object(params) => Value::Object(params.clone()),
        _ => return answer(stream, 400, &said("bad_request", "params must be a JSON object.")).await,
    };
    if params.get("targetDeviceId").is_some() {
        refuse("target_not_asked");
        let words = "A call to a team's device names no device to pass it on to.";
        return answer(stream, 403, &said("target_not_asked", words)).await;
    }
    let offline = || said("device_offline", "This device isn't connected right now.");
    let conn = format!("ask-{}", shared.next_token.fetch_add(1, Ordering::Relaxed));
    let (settle, answered) = tokio::sync::oneshot::channel();
    let passed = {
        let mut devices = shared.devices.lock().unwrap();
        match devices.get_mut(device).filter(|room| room.host.is_some()) {
            None => false,
            Some(room) => {
                // Stamped with who asks, as a person: under no device's
                // name, and never as a machine.
                let mut header = DeviceFrameHeader::new("rpc", "rpc");
                header.from = Some(conn.clone());
                header.from_user = Some(member.to_owned());
                let call = json!({ "id": 1, "method": method, "params": params }).to_string();
                let frame = encode_device_frame(&header, call.as_bytes()).expect("a call's frame");
                room.asks.insert(conn.clone(), settle);
                room.host.as_ref().is_some_and(|host| host.send(frame).is_ok())
            }
        }
    };
    if !passed {
        refuse("device_offline");
        return answer(stream, 503, &offline()).await;
    }
    let timeout = Duration::from_millis(shared.ask_timeout_ms.load(Ordering::Relaxed));
    let outcome = tokio::time::timeout(timeout, answered).await;
    if let Some(room) = shared.devices.lock().unwrap().get_mut(device) {
        room.asks.remove(&conn);
    }
    match outcome {
        Ok(Ok(Ok(value))) => answer(stream, 200, &json!({ "result": value }).to_string()).await,
        Ok(Ok(Err(refusal))) => answer(stream, 502, &said("device_refused", &refusal)).await,
        Ok(Err(_)) => answer(stream, 503, &offline()).await,
        Err(_) => {
            refuse("device_timeout");
            answer(stream, 504, &said("device_timeout", "The device didn't answer in time.")).await
        }
    }
}

/// A machine's own room (`device-room.ts`), as far as a wake goes: the
/// machine's host socket is sent every wake it hasn't taken, and takes one
/// by saying so. What a client sends there goes nowhere.
async fn serve_device(ws: Ws, device: String, host: bool, shared: Arc<Shared>) {
    let (mut sink, mut stream) = ws.split();
    if !host {
        while let Some(Ok(message)) = stream.next().await {
            if matches!(message, Message::Close(_)) {
                break;
            }
        }
        return;
    }
    let (tx, mut out) = mpsc::unbounded_channel::<Vec<u8>>();
    {
        let mut devices = shared.devices.lock().unwrap();
        let room = devices.entry(device.clone()).or_default();
        room.host = Some(tx.clone());
        for (chat, token) in room.pending.clone() {
            room.sent.push(chat.clone());
            let _ = tx.send(nudge_frame(&chat, &token));
        }
    }
    loop {
        tokio::select! {
            frame = out.recv() => {
                let Some(frame) = frame else { break };
                if sink.send(Message::Binary(frame)).await.is_err() {
                    break;
                }
            }
            message = stream.next() => {
                let bytes = match message {
                    Some(Ok(Message::Binary(bytes))) => bytes,
                    Some(Ok(Message::Text(text))) if text.as_str() == "ping" => {
                        let _ = sink.send(Message::Text("pong".into())).await;
                        continue;
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    Some(Ok(_)) => continue,
                };
                let Ok((header, payload)) = decode_device_frame(&bytes) else { continue };
                // What the machine says first to a call that waits is its
                // answer (`DeviceRoom.answer`).
                if header.k == "rpc" {
                    let Ok(reply) = serde_json::from_slice::<Value>(&payload) else { continue };
                    if reply["id"].as_u64() != Some(1) {
                        continue;
                    }
                    let outcome = if let Some(refusal) = reply["err"].as_str() {
                        Err(refusal.to_owned())
                    } else if reply.get("ok").is_some() {
                        Ok(reply["ok"].clone())
                    } else if reply.get("item").is_some() {
                        Ok(reply["item"].clone())
                    } else if reply["done"].as_bool() == Some(true) {
                        Ok(Value::Null)
                    } else {
                        continue;
                    };
                    let waiting = {
                        let mut devices = shared.devices.lock().unwrap();
                        let Some(room) = devices.get_mut(&device) else { continue };
                        let conn = header.to.clone().filter(|conn| room.asks.contains_key(conn));
                        let conn = conn.or_else(|| (room.asks.len() == 1).then(|| room.asks.keys().next().cloned()).flatten());
                        conn.and_then(|conn| room.asks.remove(&conn))
                    };
                    if let Some(waiting) = waiting {
                        let _ = waiting.send(outcome);
                    }
                    continue;
                }
                if header.k != "nudgeAck" {
                    continue;
                }
                let token = serde_json::from_slice::<Value>(&payload).ok().and_then(|ack| ack["token"].as_str().map(str::to_owned));
                if let (Some(token), Some(room)) = (token, shared.devices.lock().unwrap().get_mut(&device)) {
                    room.pending.retain(|(_, pending)| *pending != token);
                }
            }
        }
    }
    let mut devices = shared.devices.lock().unwrap();
    if let Some(room) = devices.get_mut(&device)
        && room.host.as_ref().is_some_and(|current| current.same_channel(&tx))
    {
        room.host = None;
        // Whoever waits for its answer hears that it went (`gone`).
        room.asks.clear();
    }
}
