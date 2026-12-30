#![allow(dead_code)]
#![allow(clippy::result_large_err)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use futures::{SinkExt, StreamExt};
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use wavex_sync::chat_frames::{self, frame_type};
use wavex_sync::registry::mock_server::MockRegistryServer;
use wavex_sync::registry::mock_team::{MemberGate, MockTeamRegistry};

#[derive(Clone, Debug)]
pub struct Row {
    pub seq: u64,
    pub device: String,
    pub batch_id: String,
    pub bytes: Vec<u8>,
}

#[derive(Default)]
struct Room {
    rows: Vec<Row>,
    batches: HashMap<String, u64>,
    queue: Vec<Row>,
    checkpoint: Option<Checkpoint>,
    hellos: Vec<serde_json::Value>,
    hold_hello: Option<Arc<tokio::sync::Notify>>,
    wakes: usize,
}

#[derive(Clone)]
struct Checkpoint {
    bytes: Vec<u8>,
    frontier: Vec<u8>,
    seq: u64,
}

#[derive(Clone)]
struct RelayOut {
    chat: String,
    from: String,
    to: Option<String>,
    skip: Vec<String>,
    frame: Vec<u8>,
}

struct Shared {
    rooms: Mutex<HashMap<String, Room>>,
    tx: broadcast::Sender<(String, Row)>,
    sockets: Mutex<HashMap<String, usize>>,
    refuse_chat: Mutex<bool>,
    relays: Mutex<HashMap<String, RelayState>>,
    relay_dials: Mutex<HashMap<String, usize>>,
    connections: std::sync::atomic::AtomicUsize,
    nudge_status: Mutex<u16>,
    nudge_status_by_chat: Mutex<HashMap<String, u16>>,
    nudges: Mutex<Vec<(String, usize)>>,
    host_hints: Mutex<HashMap<String, String>>,
    relay_layer: Mutex<bool>,
    http: Mutex<bool>,
    relay_tx: broadcast::Sender<RelayOut>,
    kick_tx: broadcast::Sender<String>,
    downloads: Mutex<HashMap<String, usize>>,
    probes: Mutex<HashMap<String, usize>>,
    pulls: Mutex<HashMap<String, Vec<String>>>,
    http_pushes: Mutex<HashMap<String, Vec<String>>>,
    store_statuses: Mutex<std::collections::VecDeque<u16>>,
    store_puts: Mutex<Vec<String>>,
    stored: Mutex<HashMap<String, Vec<u8>>>,
    team_calls: Mutex<Vec<String>>,
    writes: Mutex<Vec<ChatWrite>>,
    consent_puts: Mutex<Vec<String>>,
    /// What the person's own routes (`/servers/{org}…`, `/integrations/{org}…`
    /// but a team's consents) answer, by `METHOD /path`, in turn; the last
    /// stays.
    personal: Mutex<HashMap<String, Personal>>,
    /// `METHOD /path body` of each call to them, with the caller's token.
    personal_calls: Mutex<Vec<String>>,
}

/// One batch a client sent a chat's room to write: over its socket as a
/// `push` or an `enqueue`, or over HTTPS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatWrite {
    pub chat: String,
    pub batch_id: String,
    /// `push`, `enqueue` or `http`.
    pub via: &'static str,
    /// Whether it was marked as a message a person typed, as the edge reads
    /// the mark (`edge/src/chat-authors.ts`): `"message": 1` in the frame's
    /// header, `message=1` exactly once in the query.
    pub message: bool,
    /// The code the room refused it with, where it did.
    pub refused: Option<&'static str>,
}

/// What a room answers a member who only reads the chat and writes to it
/// (`edge/src/member-access.ts`).
const READ_ONLY_CHAT: (&str, &str) =
    ("read_only_chat", "This chat was started by the agent: you can read it, and nothing of yours is written to it.");
const AGENT_ARCHIVED: (&str, &str) =
    ("agent_archived", "This chat's agent was put away: the chat can be read, and nothing is written to it.");

fn refusal_body((code, message): (&str, &str)) -> String {
    json!({ "error": code, "message": message }).to_string()
}

/// `"message": 1` and nothing else (`headerMarksMessage`).
fn header_marks_message(header: &serde_json::Value) -> bool {
    header.get("message").is_some_and(|mark| mark.is_u64() && mark.as_u64() == Some(1))
}

/// `message=1`, exactly once (`queryMarksMessage`).
fn query_marks_message(query: &str) -> bool {
    let said: Vec<&str> = query.split('&').filter_map(|kv| kv.strip_prefix("message=")).collect();
    said == ["1"]
}

enum Out {
    Frame(Vec<u8>),
    Close,
}

#[derive(Default)]
struct RelayState {
    host: Option<tokio::sync::mpsc::UnboundedSender<Out>>,
    clients: HashMap<String, tokio::sync::mpsc::UnboundedSender<Out>>,
}

pub struct MockEdge {
    pub registry: MockRegistryServer,
    /// The registry of the team a login's organization is, reached as its
    /// members reach it: `/team/{org}/…` and `/integrations/{org}/consents`.
    pub team: Arc<MockTeamRegistry>,
    port: u16,
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl MockEdge {
    pub async fn start() -> Self {
        let registry = MockRegistryServer::start().await;
        let registry_url = registry.url();
        let team = Arc::new(MockTeamRegistry::start().await);
        let accept_team = team.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, _) = broadcast::channel(4096);
        let shared = Arc::new(Shared {
            rooms: Mutex::new(HashMap::new()),
            tx,
            sockets: Mutex::new(HashMap::new()),
            refuse_chat: Mutex::new(false),
            relays: Mutex::new(HashMap::new()),
            relay_dials: Mutex::new(HashMap::new()),
            connections: Default::default(),
            nudge_status: Mutex::new(200),
            nudge_status_by_chat: Mutex::new(HashMap::new()),
            nudges: Mutex::new(Vec::new()),
            host_hints: Mutex::new(HashMap::new()),
            relay_layer: Mutex::new(false),
            http: Mutex::new(false),
            relay_tx: broadcast::channel(4096).0,
            kick_tx: broadcast::channel(64).0,
            downloads: Mutex::new(HashMap::new()),
            probes: Mutex::new(HashMap::new()),
            pulls: Mutex::new(HashMap::new()),
            http_pushes: Mutex::new(HashMap::new()),
            store_statuses: Mutex::new(std::collections::VecDeque::new()),
            store_puts: Mutex::new(Vec::new()),
            stored: Mutex::new(HashMap::new()),
            team_calls: Mutex::new(Vec::new()),
            writes: Mutex::new(Vec::new()),
            consent_puts: Mutex::new(Vec::new()),
            personal: Mutex::new(HashMap::new()),
            personal_calls: Mutex::new(Vec::new()),
        });
        let accept_shared = shared.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let shared = accept_shared.clone();
                let registry_url = registry_url.clone();
                let team = accept_team.clone();
                tokio::spawn(async move {
                    // A team's routes are dials like any other.
                    let mut peek = [0u8; 5];
                    if let Ok(n) = stream.peek(&mut peek).await
                        && &peek[..n] != b"HEAD "
                    {
                        shared.connections.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                    let Some(mut stream) = serve_team(stream, &team, &shared).await else {
                        return;
                    };
                    let mut first = [0u8; 4];
                    if *shared.http.lock().unwrap() && serve_plain_get(&mut stream, &shared).await {
                        return;
                    }
                    if stream.peek(&mut first).await.is_ok() && first[0] == b'P' {
                        let mut request = Vec::new();
                        let mut buf = [0u8; 4096];
                        loop {
                            let Ok(n) = stream.read(&mut buf).await else {
                                return;
                            };
                            if n == 0 {
                                return;
                            }
                            request.extend_from_slice(&buf[..n]);
                            let Some(end) = request.windows(4).position(|b| b == b"\r\n\r\n")
                            else {
                                continue;
                            };
                            let headers = String::from_utf8_lossy(&request[..end]);
                            let length = headers
                                .lines()
                                .find_map(|line| {
                                    let (key, value) = line.split_once(':')?;
                                    key.eq_ignore_ascii_case("content-length")
                                        .then(|| value.trim().parse::<usize>().ok())
                                        .flatten()
                                })
                                .unwrap_or(0);
                            if request.len() < end + 4 + length {
                                continue;
                            }
                            let first_line = headers.lines().next().unwrap_or_default().to_owned();
                            if first_line.contains("/attachments/") {
                                let upload = first_line
                                    .split_whitespace()
                                    .nth(1)
                                    .and_then(|p| p.rsplit('/').next())
                                    .unwrap_or_default()
                                    .to_owned();
                                let scripted = shared.store_statuses.lock().unwrap().pop_front();
                                let status = scripted.unwrap_or(200);
                                shared.store_puts.lock().unwrap().push(upload.clone());
                                if status == 200 {
                                    shared.stored.lock().unwrap().insert(
                                        upload,
                                        request[end + 4..end + 4 + length].to_vec(),
                                    );
                                }
                                let response = format!(
                                    "HTTP/1.1 {status} Test\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
                                );
                                let _ = stream.write_all(response.as_bytes()).await;
                                return;
                            }
                            if headers
                                .lines()
                                .next()
                                .is_some_and(|l| l.contains("/nudge "))
                            {
                                let mut nudge_chat = None;
                                if let Ok(body) = serde_json::from_slice::<serde_json::Value>(
                                    &request[end + 4..end + 4 + length],
                                ) {
                                    if let Some(chat) = body["chatId"].as_str() {
                                        nudge_chat = Some(chat.to_owned());
                                        let rows = shared
                                            .rooms
                                            .lock()
                                            .unwrap()
                                            .get(chat)
                                            .map_or(0, |r| r.rows.len());
                                        shared.nudges.lock().unwrap().push((chat.to_owned(), rows));
                                    }
                                }
                                let status = nudge_chat
                                    .as_ref()
                                    .and_then(|chat| {
                                        shared
                                            .nudge_status_by_chat
                                            .lock()
                                            .unwrap()
                                            .get(chat)
                                            .copied()
                                    })
                                    .unwrap_or_else(|| *shared.nudge_status.lock().unwrap());
                                let response = format!(
                                    "HTTP/1.1 {status} Test\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
                                );
                                let _ = stream.write_all(response.as_bytes()).await;
                            } else if *shared.http.lock().unwrap()
                                && let Some(reply) = http_push(
                                    &headers,
                                    &request[end + 4..end + 4 + length],
                                    &shared,
                                )
                            {
                                let _ = stream.write_all(&reply).await;
                            }
                            return;
                        }
                    }
                    let path = Arc::new(Mutex::new(String::new()));
                    let seen = path.clone();
                    let callback = move |request: &Request, response: Response| {
                        *seen.lock().unwrap() = request.uri().to_string();
                        Ok(response)
                    };
                    let Ok(ws) = tokio_tungstenite::accept_hdr_async(stream, callback).await else {
                        return;
                    };
                    let uri = path.lock().unwrap().clone();
                    let (path, query) = uri.split_once('?').unwrap_or((uri.as_str(), ""));
                    let query: HashMap<String, String> = query
                        .split('&')
                        .filter_map(|kv| kv.split_once('='))
                        .map(|(k, v)| (k.to_owned(), v.to_owned()))
                        .collect();
                    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
                    match parts.as_slice() {
                        ["device", device, "ws"] => {
                            serve_relay(ws, device.to_string(), query, shared).await
                        }
                        ["registry", _, "ws"] => proxy(ws, &registry_url).await,
                        ["chat2", chat, "ws"] => {
                            if *shared.refuse_chat.lock().unwrap() {
                                return;
                            }
                            if let Some(host) = query.get("hostDevice") {
                                shared
                                    .host_hints
                                    .lock()
                                    .unwrap()
                                    .insert(chat.to_string(), host.clone());
                            }
                            serve_chat(ws, chat.to_string(), shared, false).await
                        }
                        _ => {}
                    }
                });
            }
        });
        Self {
            registry,
            team,
            port,
            shared,
            task,
        }
    }

    /// What was asked of the team's routes so far, each as `METHOD path`
    /// without its query (`WS` for a socket that was let in).
    pub fn team_calls(&self) -> Vec<String> {
        self.shared.team_calls.lock().unwrap().clone()
    }

    /// Every batch a client sent `chat`'s room to write, refused or not, in
    /// the order they came.
    pub fn writes(&self, chat: &str) -> Vec<ChatWrite> {
        self.shared.writes.lock().unwrap().iter().filter(|write| write.chat == chat).cloned().collect()
    }

    /// What `METHOD /path` of the person's own routes answers next; one
    /// queued after another answers in turn, and the last one given answers
    /// every call after until another is queued.
    pub fn personal_reply(&self, call: &str, status: u16, body: serde_json::Value) {
        self.shared.personal.lock().unwrap().entry(call.to_owned()).or_default().queued.push_back((status, body.to_string()));
    }

    /// Each call to the person's own routes: `METHOD /path body`, where the
    /// body is `-` when there is none, then `as <token>`.
    pub fn personal_calls(&self) -> Vec<String> {
        self.shared.personal_calls.lock().unwrap().clone()
    }

    /// The bodies a member's yes came with (`PUT …/consents/{agent}`), each
    /// as `{agent} {body}`.
    pub fn consent_puts(&self) -> Vec<String> {
        self.shared.consent_puts.lock().unwrap().clone()
    }

    pub async fn start_relay() -> Self {
        let edge = Self::start().await;
        *edge.shared.relay_layer.lock().unwrap() = true;
        *edge.shared.http.lock().unwrap() = true;
        edge
    }

    pub fn set_relay_layer(&self, on: bool) {
        *self.shared.relay_layer.lock().unwrap() = on;
    }

    pub fn post_checkpoint(&self, chat: &str, bytes: Vec<u8>, frontier: Vec<u8>) {
        let mut rooms = self.shared.rooms.lock().unwrap();
        let room = rooms.entry(chat.to_owned()).or_default();
        let seq = room.rows.len() as u64;
        room.checkpoint = Some(Checkpoint { bytes, frontier, seq });
    }

    pub fn kick(&self, chat: &str) {
        let _ = self.shared.kick_tx.send(chat.to_owned());
    }

    pub fn queue_len(&self, chat: &str) -> usize {
        self.shared
            .rooms
            .lock()
            .unwrap()
            .get(chat)
            .map_or(0, |r| r.queue.len())
    }

    pub fn hold_next_hello(&self, chat: &str) -> Arc<tokio::sync::Notify> {
        let resume = Arc::new(tokio::sync::Notify::new());
        self.shared.rooms.lock().unwrap().entry(chat.into()).or_default().hold_hello = Some(resume.clone());
        resume
    }

    pub fn hellos(&self, chat: &str) -> Vec<serde_json::Value> {
        self.shared
            .rooms
            .lock()
            .unwrap()
            .get(chat)
            .map(|r| r.hellos.clone())
            .unwrap_or_default()
    }

    pub fn checkpoint_downloads(&self, chat: &str) -> usize {
        self.shared.downloads.lock().unwrap().get(chat).copied().unwrap_or(0)
    }

    pub fn probes(&self, chat: &str) -> usize {
        self.shared.probes.lock().unwrap().get(chat).copied().unwrap_or(0)
    }

    pub fn pulls(&self, chat: &str) -> Vec<String> {
        self.shared.pulls.lock().unwrap().get(chat).cloned().unwrap_or_default()
    }

    pub fn http_pushes(&self, chat: &str) -> Vec<String> {
        self.shared.http_pushes.lock().unwrap().get(chat).cloned().unwrap_or_default()
    }

    pub fn script_store(&self, statuses: &[u16]) {
        self.shared
            .store_statuses
            .lock()
            .unwrap()
            .extend(statuses.iter().copied());
    }

    pub fn stored(&self, upload_id: &str) -> Option<Vec<u8>> {
        self.shared.stored.lock().unwrap().get(upload_id).cloned()
    }

    pub fn store_puts(&self) -> usize {
        self.shared.store_puts.lock().unwrap().len()
    }

    pub fn nudge_status(&self, status: u16) {
        *self.shared.nudge_status.lock().unwrap() = status;
    }

    pub fn host_hint(&self, chat: &str) -> Option<String> {
        self.shared.host_hints.lock().unwrap().get(chat).cloned()
    }

    pub fn nudge_status_for(&self, chat: &str, status: u16) {
        self.shared
            .nudge_status_by_chat
            .lock()
            .unwrap()
            .insert(chat.to_owned(), status);
    }

    pub fn nudges(&self, chat: &str) -> usize {
        self.shared
            .nudges
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, _)| id == chat)
            .count()
    }

    pub fn last_nudge_row_count(&self, chat: &str) -> Option<usize> {
        self.shared
            .nudges
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(id, _)| id == chat)
            .map(|(_, rows)| *rows)
    }

    pub fn edge_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn rows(&self, chat: &str) -> Vec<Row> {
        self.shared
            .rooms
            .lock()
            .unwrap()
            .get(chat)
            .map(|r| r.rows.clone())
            .unwrap_or_default()
    }

    pub fn inject(&self, chat: &str, device: &str, bytes: Vec<u8>) -> u64 {
        let row = {
            let mut rooms = self.shared.rooms.lock().unwrap();
            let room = rooms.entry(chat.to_owned()).or_default();
            let seq = room.rows.len() as u64 + 1;
            let row = Row {
                seq,
                device: device.to_owned(),
                batch_id: format!("host-{seq}"),
                bytes,
            };
            room.rows.push(row.clone());
            row
        };
        let seq = row.seq;
        let _ = self.shared.tx.send((chat.to_owned(), row));
        seq
    }

    pub fn chat_sockets(&self, chat: &str) -> usize {
        self.shared
            .sockets
            .lock()
            .unwrap()
            .get(chat)
            .copied()
            .unwrap_or(0)
    }

    pub fn connections(&self) -> usize {
        self.shared.connections.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn relay_client_dials(&self, device: &str) -> usize {
        self.shared
            .relay_dials
            .lock()
            .unwrap()
            .get(device)
            .copied()
            .unwrap_or(0)
    }

    pub fn relay_host_connected(&self, device: &str) -> bool {
        self.shared
            .relays
            .lock()
            .unwrap()
            .get(device)
            .is_some_and(|r| r.host.is_some())
    }

    pub fn refuse_chat_joins(&self, refuse: bool) {
        *self.shared.refuse_chat.lock().unwrap() = refuse;
    }
}

impl Drop for MockEdge {
    fn drop(&mut self) {
        self.task.abort();
    }
}

type Ws = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

async fn pump(
    client: Ws,
    server: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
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

/// Reads one request off `stream`: its head, and the body its
/// `content-length` names.
async fn read_request(stream: &mut tokio::net::TcpStream) -> Option<(String, Vec<u8>)> {
    let mut request = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = stream.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        request.extend_from_slice(&buf[..n]);
        let Some(end) = request.windows(4).position(|b| b == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&request[..end]).into_owned();
        let length = head
            .lines()
            .find_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())
                    .flatten()
            })
            .unwrap_or(0);
        if request.len() >= end + 4 + length {
            return Some((head, request[end + 4..end + 4 + length].to_vec()));
        }
    }
}

async fn answer(stream: &mut tokio::net::TcpStream, status: u16, body: &str) {
    let response = format!(
        "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
}

const NOT_THIS_TEAM: &str = r#"{"error":"forbidden","message":"You aren't signed in to this team."}"#;
const NOT_YOUR_CHAT: &str = r#"{"error":"forbidden","message":"This chat isn't yours in this team."}"#;

/// A team's routes for its members, as the edge has them (`team-routes.ts`,
/// `integrations/team.ts`): the registry, a chat's room, and what the
/// member let an agent read. Hands `stream` back when the request is for
/// none of them.
///
/// Who asks is the dev token's `user@org`; a token for another
/// organization than the path's is turned away, as at the edge.
async fn serve_team(
    mut stream: tokio::net::TcpStream,
    team: &MockTeamRegistry,
    shared: &Arc<Shared>,
) -> Option<tokio::net::TcpStream> {
    let mut peeked = [0u8; 4096];
    let Ok(n) = stream.peek(&mut peeked).await else {
        return Some(stream);
    };
    let head = String::from_utf8_lossy(&peeked[..n]).into_owned();
    let mut words = head.lines().next().unwrap_or_default().split_whitespace();
    let method = words.next().unwrap_or_default().to_owned();
    let target = words.next().unwrap_or_default().to_owned();
    if target.starts_with("/cloud/") || target.starts_with("/servers/") || (target.starts_with("/integrations/") && !target.contains("/consents")) {
        serve_personal(&mut stream, &method, &target, shared).await;
        return None;
    }
    if !target.starts_with("/team/") && !target.starts_with("/integrations/") {
        return Some(stream);
    }
    let (path, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let org = parts.get(1).copied().unwrap_or_default();
    let who = |token: &str| -> Option<String> {
        let token = token.replace("%40", "@");
        let (user, token_org) = token.split_once('@')?;
        (token_org == org).then(|| user.to_owned())
    };
    let called = |method: &str| shared.team_calls.lock().unwrap().push(format!("{method} {path}"));

    if parts.last() == Some(&"ws") {
        let member = query.split('&').find_map(|kv| kv.strip_prefix("token=")).and_then(who);
        let Some(member) = member else {
            let _ = read_request(&mut stream).await;
            answer(&mut stream, 403, NOT_THIS_TEAM).await;
            return None;
        };
        match parts.as_slice() {
            ["team", _, "registry", "ws"] => {
                // The room itself says whether this member is let in.
                let Ok((upstream, _)) = tokio_tungstenite::connect_async(team.ws_url(&member)).await else {
                    let _ = read_request(&mut stream).await;
                    let body = json!({ "error": "forbidden", "message": wavex_sync::registry::mock_team::LEFT_TEAM });
                    answer(&mut stream, 403, &body.to_string()).await;
                    return None;
                };
                let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                    return None;
                };
                called("WS");
                pump(ws, upstream).await;
            }
            ["team", _, "chat2", chat, "ws"] => {
                // A socket is for who writes the chat or listens to it; a
                // chat whose agent was put away is read over HTTPS only.
                let gate = if *shared.refuse_chat.lock().unwrap() { MemberGate::Refused } else { team.member_gate(&member, chat) };
                let refusal = match gate {
                    MemberGate::Writes | MemberGate::Listens => None,
                    MemberGate::Reads => Some(refusal_body(AGENT_ARCHIVED)),
                    MemberGate::Refused => Some(NOT_YOUR_CHAT.to_owned()),
                };
                if let Some(body) = refusal {
                    let _ = read_request(&mut stream).await;
                    called("WS-REFUSED");
                    answer(&mut stream, 403, &body).await;
                    return None;
                }
                let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                    return None;
                };
                called("WS");
                serve_chat(ws, chat.to_string(), shared.clone(), gate == MemberGate::Listens).await;
            }
            _ => {
                let _ = read_request(&mut stream).await;
                answer(&mut stream, 404, "{}").await;
            }
        }
        return None;
    }

    let (head, body) = read_request(&mut stream).await?;
    called(&method);
    let member = head
        .lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case("authorization").then(|| value.trim().to_owned())
        })
        .and_then(|value| value.strip_prefix("Bearer ").map(str::to_owned))
        .and_then(|token| who(&token));
    let Some(member) = member else {
        answer(&mut stream, 403, NOT_THIS_TEAM).await;
        return None;
    };
    // A chat's room over HTTPS: read by who writes it, listens to it or
    // only reads it, and written by who writes it and no one else.
    if let ["team", _, "chat2", chat, leaf] = parts.as_slice() {
        let gate = team.member_gate(&member, chat);
        let (status, bytes) = match (method.as_str(), *leaf, gate) {
            (_, _, MemberGate::Refused) => (403, NOT_YOUR_CHAT.as_bytes().to_vec()),
            ("GET", "rows", _) => (200, rows_body(shared, chat, query)),
            ("GET", "checkpoint", _) => match checkpoint_body(shared, chat) {
                Some(bytes) => (200, bytes),
                None => (404, b"{}".to_vec()),
            },
            ("POST", "rows", MemberGate::Writes) => (200, take_http_push(shared, chat, query, &body, None).into_bytes()),
            ("POST", "rows", MemberGate::Listens) => {
                take_http_push(shared, chat, query, &body, Some(READ_ONLY_CHAT.0));
                (403, refusal_body(READ_ONLY_CHAT).into_bytes())
            }
            ("POST", "rows", MemberGate::Reads) => {
                take_http_push(shared, chat, query, &body, Some(AGENT_ARCHIVED.0));
                (403, refusal_body(AGENT_ARCHIVED).into_bytes())
            }
            _ => (404, b"{}".to_vec()),
        };
        let head = format!("HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len());
        let _ = stream.write_all(head.as_bytes()).await;
        let _ = stream.write_all(&bytes).await;
        return None;
    }
    let body = String::from_utf8_lossy(&body).into_owned();
    let result = match (method.as_str(), parts.as_slice()) {
        ("GET", ["team", _, "registry", "rows"]) => team.rows(&member),
        ("POST", ["team", _, "registry", "push"]) => team.push(&member, &body),
        ("GET", ["integrations", _, "consents"]) => team.consents(&member),
        ("PUT", ["integrations", _, "consents", agent]) => {
            shared.consent_puts.lock().unwrap().push(format!("{agent} {body}"));
            // The apps the member's client named, where it named any
            // (`namedApps` in `edge/src/registry-consents.ts`).
            let named: Option<Option<Vec<String>>> = if body.trim().is_empty() {
                Some(None)
            } else {
                serde_json::from_str::<serde_json::Value>(&body).ok().and_then(|said| match said.get("apps") {
                    None => Some(None),
                    Some(apps) => serde_json::from_value::<Vec<String>>(apps.clone())
                        .ok()
                        .filter(|apps| apps.len() <= 64 && apps.iter().all(|app| !app.is_empty() && app.len() <= 128))
                        .map(Some),
                })
            };
            match named {
                Some(named) => team.give_consent_for(&member, agent, named.as_deref()),
                None => Err((400, r#"{"error":"bad_request"}"#.to_owned())),
            }
        }
        ("DELETE", ["integrations", _, "consents", agent]) => team.take_consent(&member, agent),
        _ => Err((404, "{}".to_owned())),
    };
    match result {
        Ok(body) => answer(&mut stream, 200, &body).await,
        Err((status, body)) => answer(&mut stream, status, &body).await,
    }
    None
}

/// What one of the person's own routes answers: those queued in turn, then
/// the last one given.
#[derive(Default)]
struct Personal {
    queued: std::collections::VecDeque<(u16, String)>,
    last: Option<(u16, String)>,
}

/// The person's own routes, as the test has them answer.
async fn serve_personal(stream: &mut tokio::net::TcpStream, method: &str, target: &str, shared: &Shared) {
    let Some((head, body)) = read_request(stream).await else { return };
    let token = head
        .lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case("authorization").then(|| value.trim().to_owned())
        })
        .and_then(|value| value.strip_prefix("Bearer ").map(str::to_owned))
        .unwrap_or_default();
    let body = String::from_utf8_lossy(&body).into_owned();
    let shown = if body.is_empty() { "-".to_owned() } else { body };
    shared.personal_calls.lock().unwrap().push(format!("{method} {target} {shown} as {token}"));
    let key = format!("{method} {target}");
    let reply = {
        let mut personal = shared.personal.lock().unwrap();
        personal.get_mut(&key).and_then(|replies| {
            if let Some(next) = replies.queued.pop_front() {
                replies.last = Some(next);
            }
            replies.last.clone()
        })
    };
    let (status, body) = reply.unwrap_or((404, r#"{"error":"not_found","message":"Not found."}"#.to_owned()));
    answer(stream, status, &body).await;
}

async fn proxy(client: Ws, upstream: &str) {
    let Ok((server, _)) = tokio_tungstenite::connect_async(upstream).await else {
        return;
    };
    pump(client, server).await
}

async fn serve_plain_get(stream: &mut tokio::net::TcpStream, shared: &Shared) -> bool {
    let mut peeked = [0u8; 2048];
    let Ok(n) = stream.peek(&mut peeked).await else {
        return false;
    };
    let head = String::from_utf8_lossy(&peeked[..n]).to_ascii_lowercase();
    if !head.starts_with("get ") || head.contains("upgrade: websocket") {
        return false;
    }
    let line = String::from_utf8_lossy(&peeked[..n]);
    let path = line.split_whitespace().nth(1).unwrap_or_default().to_owned();
    let (path, query) = path.split_once('?').unwrap_or((path.as_str(), ""));
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let mut buf = [0u8; 4096];
    let _ = stream.read(&mut buf).await;
    let (status, body) = match parts.as_slice() {
        ["chat2", chat, "checkpoint"] => match checkpoint_body(shared, chat) {
            Some(bytes) => (200, bytes),
            None => (404, Vec::new()),
        },
        ["chat2", chat, "rows"] => (200, rows_body(shared, chat, query)),
        _ => (404, Vec::new()),
    };
    let head = format!(
        "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(&body).await;
    true
}

/// A room's checkpoint as `GET …/checkpoint` answers it, where it has one.
fn checkpoint_body(shared: &Shared, chat: &str) -> Option<Vec<u8>> {
    let found = shared.rooms.lock().unwrap().get(chat).and_then(|r| r.checkpoint.clone())?;
    *shared.downloads.lock().unwrap().entry(chat.to_string()).or_default() += 1;
    Some(found.bytes)
}

/// A room's rows after `after` as `GET …/rows` answers them: its state, the
/// rows, and that they are all.
fn rows_body(shared: &Shared, chat: &str, query: &str) -> Vec<u8> {
    shared.pulls.lock().unwrap().entry(chat.to_string()).or_default().push(query.to_owned());
    let after = query
        .split('&')
        .find_map(|kv| kv.strip_prefix("after="))
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let (state, rows, head_seq) = {
        let rooms = shared.rooms.lock().unwrap();
        let room = rooms.get(chat);
        let head_seq = room.map_or(0, |r| r.rows.len() as u64);
        let rows: Vec<Row> =
            room.map(|r| r.rows.iter().filter(|row| row.seq > after).cloned().collect()).unwrap_or_default();
        (state_frame(room, head_seq, false), rows, head_seq)
    };
    let mut frames = vec![state];
    frames.extend(rows.iter().map(row_frame));
    frames.push(chat_frames::encode(frame_type::ROWS_DONE, &json!({ "headSeq": head_seq }), &[]));
    let mut body = Vec::new();
    for frame in frames {
        body.extend_from_slice(&(frame.len() as u32).to_le_bytes());
        body.extend_from_slice(&frame);
    }
    body
}

fn http_push(headers: &str, body: &[u8], shared: &Shared) -> Option<Vec<u8>> {
    let line = headers.lines().next()?;
    let target = line.split_whitespace().nth(1)?;
    let (path, query) = target.split_once('?')?;
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let ["chat2", chat, "rows"] = parts.as_slice() else {
        return None;
    };
    let reply = take_http_push(shared, chat, query, body, None);
    Some(
        format!(
            "HTTP/1.1 200 Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
            reply.len()
        )
        .into_bytes(),
    )
}

/// One batch posted to a room (`POST …/rows?batchId=…`): noted with
/// whether it was marked as a typed message, and kept unless the room
/// refuses it (`refused`). Answers what the room says to one it takes.
fn take_http_push(shared: &Shared, chat: &str, query: &str, body: &[u8], refused: Option<&'static str>) -> String {
    shared
        .http_pushes
        .lock()
        .unwrap()
        .entry(chat.to_string())
        .or_default()
        .push(query.to_owned());
    let field = |name: &str| {
        query
            .split('&')
            .find_map(|kv| kv.strip_prefix(name))
            .unwrap_or_default()
            .to_owned()
    };
    let batch = field("batchId=");
    let device = field("device=");
    shared.writes.lock().unwrap().push(ChatWrite {
        chat: chat.to_owned(),
        batch_id: batch.clone(),
        via: "http",
        message: query_marks_message(query),
        refused,
    });
    if refused.is_some() {
        return String::new();
    }
    let seq = {
        let mut rooms = shared.rooms.lock().unwrap();
        let room = rooms.entry(chat.to_string()).or_default();
        match room.batches.get(&batch) {
            Some(seq) => *seq,
            None => {
                let seq = room.rows.len() as u64 + 1;
                let row = Row { seq, device, batch_id: batch.clone(), bytes: body.to_vec() };
                room.rows.push(row.clone());
                room.batches.insert(batch.clone(), seq);
                let _ = shared.tx.send((chat.to_string(), row));
                seq
            }
        }
    };
    json!({ "batchId": batch, "seq": seq, "dup": false }).to_string()
}

fn state_frame(room: Option<&Room>, head_seq: u64, relay: bool) -> Vec<u8> {
    let checkpoint = room.and_then(|r| r.checkpoint.as_ref());
    let mut state = json!({
        "headSeq": head_seq,
        "seqFloor": checkpoint.map_or(0, |c| c.seq),
        "checkpointSeq": checkpoint.map_or(0, |c| c.seq),
        "checkpointSize": checkpoint.map_or(0, |c| c.bytes.len()),
        "rowCount": head_seq,
        "rowBytes": 0,
    });
    if relay {
        state["relay"] = json!(1);
        state["legacyPeers"] = json!(0);
    }
    chat_frames::encode(
        frame_type::STATE,
        &state,
        checkpoint.map_or(&[][..], |c| &c.frontier),
    )
}

fn row_frame(row: &Row) -> Vec<u8> {
    chat_frames::encode(
        frame_type::ROW,
        &json!({ "seq": row.seq, "device": row.device, "batchId": row.batch_id }),
        &row.bytes,
    )
}

/// A chat's room over its socket. `read_only` is a member who listens to
/// the chat and doesn't write it: what they send to be written is refused
/// with `read_only_chat` and kept nowhere.
async fn serve_chat(ws: Ws, chat: String, shared: Arc<Shared>, read_only: bool) {
    *shared
        .sockets
        .lock()
        .unwrap()
        .entry(chat.clone())
        .or_default() += 1;
    let (mut tx, mut rx) = ws.split();
    let mut broadcasts = shared.tx.subscribe();
    let mut relayed = shared.relay_tx.subscribe();
    let mut kicks = shared.kick_tx.subscribe();
    let mut device = String::new();
    let mut joined = false;
    let mut relay = false;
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
                let head = |shared: &Shared| {
                    shared.rooms.lock().unwrap().get(&chat).map_or(0, |r| r.rows.len() as u64)
                };
                match frame.kind {
                    frame_type::HELLO => {
                        device = frame.header["device"].as_str().unwrap_or_default().to_owned();
                        relay = *shared.relay_layer.lock().unwrap() && frame.header["relay"] == 1;
                        let head_seq = head(&shared);
                        let (state, hold) = {
                            let mut rooms = shared.rooms.lock().unwrap();
                            let room = rooms.entry(chat.clone()).or_default();
                            room.hellos.push(frame.header.clone());
                            if frame.header["gen"] == 3 {
                                room.wakes += 1;
                            }
                            (state_frame(Some(room), head_seq, relay), room.hold_hello.take())
                        };
                        if let Some(resume) = hold {
                            resume.notified().await;
                        }
                        if tx.send(Message::Binary(state)).await.is_err() {
                            break;
                        }
                    }
                    frame_type::ROWS_REQ => {
                        let after = frame.header["after"].as_u64().unwrap_or(0);
                        let exclude_own = frame.header["excludeOwn"].as_bool().unwrap_or(false);
                        let rows: Vec<Row> = shared
                            .rooms
                            .lock()
                            .unwrap()
                            .get(&chat)
                            .map(|r| r.rows.iter().filter(|row| row.seq > after).cloned().collect())
                            .unwrap_or_default();
                        let head_seq = head(&shared);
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
                        if failed {
                            break;
                        }
                        let done = chat_frames::encode(frame_type::ROWS_DONE, &json!({ "headSeq": head_seq }), &[]);
                        if tx.send(Message::Binary(done)).await.is_err() {
                            break;
                        }
                        joined = true;
                    }
                    frame_type::PUSH | frame_type::ENQUEUE if read_only => {
                        let batch_id = frame.header["batchId"].as_str().unwrap_or_default().to_owned();
                        shared.writes.lock().unwrap().push(ChatWrite {
                            chat: chat.clone(),
                            batch_id: batch_id.clone(),
                            via: if frame.kind == frame_type::PUSH { "push" } else { "enqueue" },
                            message: header_marks_message(&frame.header),
                            refused: Some(READ_ONLY_CHAT.0),
                        });
                        let error = chat_frames::encode(
                            frame_type::ERROR,
                            &json!({ "code": READ_ONLY_CHAT.0, "message": READ_ONLY_CHAT.1, "batchId": batch_id }),
                            &[],
                        );
                        if tx.send(Message::Binary(error)).await.is_err() {
                            break;
                        }
                    }
                    frame_type::PUSH => {
                        let batch_id = frame.header["batchId"].as_str().unwrap_or_default().to_owned();
                        shared.writes.lock().unwrap().push(ChatWrite {
                            chat: chat.clone(),
                            batch_id: batch_id.clone(),
                            via: "push",
                            message: header_marks_message(&frame.header),
                            refused: None,
                        });
                        let (seq, dup, row) = {
                            let mut rooms = shared.rooms.lock().unwrap();
                            let room = rooms.entry(chat.clone()).or_default();
                            match room.batches.get(&batch_id) {
                                Some(seq) => (*seq, true, None),
                                None => {
                                    let seq = room.rows.len() as u64 + 1;
                                    let row = Row {
                                        seq,
                                        device: device.clone(),
                                        batch_id: batch_id.clone(),
                                        bytes: frame.payload.clone(),
                                    };
                                    room.rows.push(row.clone());
                                    room.batches.insert(batch_id.clone(), seq);
                                    (seq, false, Some(row))
                                }
                            }
                        };
                        let ack = chat_frames::encode(
                            frame_type::ACK,
                            &json!({ "batchId": batch_id, "seq": seq, "dup": dup }),
                            &[],
                        );
                        if tx.send(Message::Binary(ack)).await.is_err() {
                            break;
                        }
                        if let Some(row) = row {
                            let _ = shared.tx.send((chat.clone(), row));
                        }
                    }
                    frame_type::PROBE => {
                        *shared.probes.lock().unwrap().entry(chat.clone()).or_default() += 1;
                        let ok = chat_frames::encode(frame_type::PROBE_OK, &json!({ "headSeq": head(&shared) }), &[]);
                        if tx.send(Message::Binary(ok)).await.is_err() {
                            break;
                        }
                    }
                    frame_type::RELAY | frame_type::ANNOUNCE | frame_type::SYNC_REQ | frame_type::SYNC_DATA if relay => {
                        let mut header = frame.header.clone();
                        let to = header.get("to").and_then(|v| v.as_str()).map(str::to_owned);
                        let skip = header
                            .get("skip")
                            .and_then(|v| v.as_array())
                            .map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                            .unwrap_or_default();
                        if let Some(map) = header.as_object_mut() {
                            map.remove("to");
                            map.remove("skip");
                            map.insert("device".into(), json!(device));
                        }
                        let _ = shared.relay_tx.send(RelayOut {
                            chat: chat.clone(),
                            from: device.clone(),
                            to,
                            skip,
                            frame: chat_frames::encode(frame.kind, &header, &frame.payload),
                        });
                    }
                    frame_type::ENQUEUE if relay => {
                        let batch_id = frame.header["batchId"].as_str().unwrap_or_default().to_owned();
                        shared.writes.lock().unwrap().push(ChatWrite {
                            chat: chat.clone(),
                            batch_id: batch_id.clone(),
                            via: "enqueue",
                            message: header_marks_message(&frame.header),
                            refused: None,
                        });
                        let dup = {
                            let mut rooms = shared.rooms.lock().unwrap();
                            let room = rooms.entry(chat.clone()).or_default();
                            let dup = room.queue.iter().any(|row| row.batch_id == batch_id);
                            if !dup {
                                room.queue.push(Row {
                                    seq: 0,
                                    device: device.clone(),
                                    batch_id: batch_id.clone(),
                                    bytes: frame.payload.clone(),
                                });
                            }
                            dup
                        };
                        if !dup {
                            let _ = shared.relay_tx.send(RelayOut {
                                chat: chat.clone(),
                                from: device.clone(),
                                to: None,
                                skip: Vec::new(),
                                frame: chat_frames::encode(
                                    frame_type::RELAY,
                                    &json!({ "device": device, "queued": true, "batchId": batch_id }),
                                    &frame.payload,
                                ),
                            });
                        }
                        let ack = chat_frames::encode(frame_type::QUEUED, &json!({ "batchId": batch_id, "dup": dup }), &[]);
                        if tx.send(Message::Binary(ack)).await.is_err() {
                            break;
                        }
                    }
                    frame_type::QUEUE_REQ if relay => {
                        let rows: Vec<Row> = shared
                            .rooms
                            .lock()
                            .unwrap()
                            .get(&chat)
                            .map(|r| r.queue.clone())
                            .unwrap_or_default();
                        let count = rows.len();
                        let mut failed = false;
                        for row in rows {
                            let out = chat_frames::encode(
                                frame_type::RELAY,
                                &json!({ "device": row.device, "queued": true, "batchId": row.batch_id }),
                                &row.bytes,
                            );
                            if tx.send(Message::Binary(out)).await.is_err() {
                                failed = true;
                                break;
                            }
                        }
                        let done = chat_frames::encode(frame_type::QUEUE_DONE, &json!({ "count": count }), &[]);
                        if failed || tx.send(Message::Binary(done)).await.is_err() {
                            break;
                        }
                    }
                    frame_type::DELIVERED if relay => {
                        let ids: Vec<String> = frame.header["batchIds"]
                            .as_array()
                            .map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                            .unwrap_or_default();
                        if let Some(room) = shared.rooms.lock().unwrap().get_mut(&chat) {
                            room.queue.retain(|row| !ids.contains(&row.batch_id));
                        }
                    }
                    _ => {}
                }
            }
            out = relayed.recv() => {
                let Ok(out) = out else { continue };
                if !relay || out.chat != chat || out.from == device || out.skip.contains(&device) {
                    continue;
                }
                if out.to.as_ref().is_some_and(|to| *to != device) {
                    continue;
                }
                if tx.send(Message::Binary(out.frame)).await.is_err() {
                    break;
                }
            }
            kicked = kicks.recv() => {
                if kicked.is_ok_and(|kicked| kicked == chat) {
                    let _ = tx.close().await;
                    break;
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
        }
    }
    if let Some(count) = shared.sockets.lock().unwrap().get_mut(&chat) {
        *count = count.saturating_sub(1);
    }
}

fn relay_error(code: &str) -> Vec<u8> {
    json!({ "error": code }).to_string().into_bytes()
}

async fn serve_relay(ws: Ws, device: String, query: HashMap<String, String>, shared: Arc<Shared>) {
    use wavex_rpc::device_room::{
        CLIENT_CLOSED, CLIENT_GONE, HOST_CLOSED, HOST_OFFLINE, RELAY_KIND,
    };
    use wavex_rpc::{DeviceFrameHeader, decode_device_frame, encode_device_frame};

    let is_host = query.get("role").map(String::as_str) == Some("host");
    let conn_id = query
        .get("connId")
        .cloned()
        .unwrap_or_else(|| "anon".into());
    let (mut sink, mut stream) = ws.split();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Out>();
    {
        let mut relays = shared.relays.lock().unwrap();
        let st = relays.entry(device.clone()).or_default();
        if is_host {
            if let Some(old) = st.host.take() {
                let _ = old.send(Out::Close);
            }
            st.host = Some(tx.clone());
        } else {
            st.clients.insert(conn_id.clone(), tx.clone());
            *shared.relay_dials.lock().unwrap().entry(device.clone()).or_default() += 1;
        }
    }
    let writer = tokio::spawn(async move {
        while let Some(out) = rx.recv().await {
            match out {
                Out::Frame(bytes) => {
                    if sink.send(Message::Binary(bytes)).await.is_err() {
                        break;
                    }
                }
                Out::Close => {
                    let _ = sink.send(Message::Close(None)).await;
                    break;
                }
            }
        }
    });
    while let Some(message) = stream.next().await {
        let bytes = match message {
            Ok(Message::Binary(bytes)) => bytes,
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => continue,
        };
        let Ok((header, payload)) = decode_device_frame(&bytes) else {
            break;
        };
        let mut relays = shared.relays.lock().unwrap();
        let st = relays.entry(device.clone()).or_default();
        if !is_host {
            match &st.host {
                Some(host) => {
                    let mut routed = DeviceFrameHeader::new(header.s, header.k);
                    routed.from = Some(conn_id.clone());
                    let _ = host.send(Out::Frame(encode_device_frame(&routed, &payload).unwrap()));
                }
                None => {
                    let bounce = DeviceFrameHeader::new(header.s, RELAY_KIND);
                    let _ = tx.send(Out::Frame(
                        encode_device_frame(&bounce, &relay_error(HOST_OFFLINE)).unwrap(),
                    ));
                }
            }
            continue;
        }
        let Some(to) = header.to else { continue };
        match st.clients.get(&to) {
            Some(client) => {
                let stripped = DeviceFrameHeader::new(header.s, header.k);
                let _ = client.send(Out::Frame(
                    encode_device_frame(&stripped, &payload).unwrap(),
                ));
            }
            None => {
                let bounce = DeviceFrameHeader::new(header.s, RELAY_KIND).with_to(to);
                let _ = tx.send(Out::Frame(
                    encode_device_frame(&bounce, &relay_error(CLIENT_GONE)).unwrap(),
                ));
            }
        }
    }
    {
        let mut relays = shared.relays.lock().unwrap();
        let st = relays.entry(device.clone()).or_default();
        if is_host {
            if st.host.as_ref().is_some_and(|h| h.same_channel(&tx)) {
                st.host = None;
            }
            for client in st.clients.values() {
                let header = DeviceFrameHeader::new("", RELAY_KIND);
                let _ = client.send(Out::Frame(
                    encode_device_frame(&header, &relay_error(HOST_CLOSED)).unwrap(),
                ));
            }
        } else {
            st.clients.remove(&conn_id);
            if let Some(host) = &st.host {
                let mut header = DeviceFrameHeader::new("", RELAY_KIND);
                header.from = Some(conn_id.clone());
                let _ = host.send(Out::Frame(
                    encode_device_frame(&header, &relay_error(CLIENT_CLOSED)).unwrap(),
                ));
            }
        }
    }
    writer.abort();
}
