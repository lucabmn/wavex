//! A team beside the person's own account, against the fake edge: the
//! team's registry as its room sends it to a member (`mock_team`, the
//! edge's member rules ported), its chat rooms behind the members' gate,
//! and the consents under `/integrations/{org}/consents`.

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use loro::{ExportMode, LoroDoc};
use serde_json::json;
use support::mock_edge::MockEdge;
use wavex_client::workspace::AgentStatus;
use wavex_client::{
    Client, ClientConfig, ClientError, ClientEvent, ClientListener, Credentials, MessageRole, SendOutcome,
    SendRequest, TeamAccess, TeamAgentView, TeamChatReadOnly, TeamChatView, TeamError, TeamReach, TeamRefusal,
    TeamRight, TeamView,
};
use wavex_doc::{
    MessagePart, RegistryDoc, SessionCommandPayload, SessionCommandStatus, SessionDoc, SessionMessageEntry,
};
use wavex_proto::{Agent, AgentPlace, Chat, Device};
use wavex_sync::RegistryClient;
use wavex_sync::registry::mock_team::LEFT_TEAM;

const ORG: &str = "org-1";
const ME: &str = "user-1";
const PHONE: &str = "ios-team";
/// The team's own machine.
const HOST: &str = "team-mac";
/// The person's own computer, in their own account.
const OWN_HOST: &str = "dev-mac";
const OWN_CHAT: &str = "chat-own";
const RESEARCH: &str = "research";
const FINANCE: &str = "finance";

#[derive(Default)]
struct Heard(Mutex<Vec<ClientEvent>>);

impl ClientListener for Heard {
    fn on_event(&self, event: ClientEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Heard {
    fn team_changes(&self) -> usize {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|event| matches!(event, ClientEvent::TeamChanged { org_id, .. } if org_id == ORG))
            .count()
    }
}

async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let waited = tokio::time::timeout(Duration::from_secs(20), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(waited.is_ok(), "timed out waiting for {what}");
}

fn device(id: &str) -> Device {
    Device {
        id: id.into(),
        name: format!("{id}-name"),
        platform: "macos".into(),
        last_seen_at: Some(Utc::now()),
        created_at: Some(Utc::now()),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        cursor_sdk_version: None,
        capabilities: wavex_client::rpc::capability::ALL_QUEUE.iter().map(|c| (*c).to_owned()).collect(),
        placement: Default::default(),
    }
}

fn agent(id: &str, name: &str) -> Agent {
    Agent {
        id: id.into(),
        name: name.into(),
        icon: None,
        role: Some("Reads the sources".into()),
        group_id: None,
        chief: false,
        instructions: "Keep to the brief.".into(),
        config: None,
        home_device_id: HOST.into(),
        run_device_id: None,
        place: AgentPlace::Host,
        voice: None,
        allowed_servers: None,
        allowed_integrations: Some(vec!["github".into()]),
        main_chat_id: None,
        archived: false,
        created_at: Utc::now(),
    }
}

fn chat(id: &str, device_id: &str, title: &str) -> Chat {
    Chat {
        id: id.into(),
        device_id: device_id.into(),
        title: Some(title.into()),
        archived: false,
        cwd: Some("/srv/work".into()),
        branch: None,
        checkout_id: None,
        source_context: None,
        config: None,
        last_message_preview: None,
        last_message_at: Some(Utc::now()),
        created_at: Utc::now(),
        harness_session_id: Some("sess-1".into()),
        harness_session_cwd: Some("/srv/work".into()),
        harness_session_harness: Some("codex".into()),
        parent_chat_id: None,
        child_kind: None,
        space_id: None,
        last_seen_at: None,
        room_gen: Some(2),
        sleep: None,
        agent_id: None,
        task: None,
        member_id: None,
    }
}

/// What the team's machine writes, as its own doc makes it.
fn host_write(edge: &MockEdge, write: impl FnOnce(&mut RegistryDoc)) {
    let mut host = RegistryDoc::new(HOST);
    write(&mut host);
    for batch in host.take_pushable() {
        edge.team.host_push(batch.ops);
    }
}

/// A team with one machine and two agents: the person may use Research
/// and see Finance. The machine said it is there.
fn seed(edge: &MockEdge) {
    edge.team.name_member(ME, "Robin Vale");
    edge.team.set_presence(HOST, Utc::now().timestamp_millis());
    host_write(edge, |host| {
        host.upsert_device(&device(HOST)).unwrap();
        host.save_agent(agent(RESEARCH, "Research")).unwrap();
        host.save_agent(agent(FINANCE, "Finance")).unwrap();
    });
    edge.team.grant(RESEARCH, ME, Some("use"));
    edge.team.grant(FINANCE, ME, Some("see"));
}

fn phone_at(edge_url: String, dir: &std::path::Path) -> (Client, Arc<Heard>) {
    let mut config = ClientConfig::new(edge_url, dir);
    config.device_id = PHONE.into();
    config.device_name = "Team iPhone".into();
    let heard = Arc::new(Heard::default());
    let client = Client::new(
        config,
        Credentials::Dev {
            user_id: ME.into(),
            org_id: ORG.into(),
        },
        heard.clone(),
    )
    .unwrap();
    (client, heard)
}

fn phone(edge: &MockEdge, dir: &std::path::Path) -> (Client, Arc<Heard>) {
    phone_at(edge.edge_url(), dir)
}

fn team(client: &Client) -> Arc<TeamView> {
    client.team(ORG).expect("the login's team")
}

fn team_agent(client: &Client, id: &str) -> Option<TeamAgentView> {
    team(client).agent(id).cloned()
}

fn team_chat(client: &Client, id: &str) -> Option<TeamChatView> {
    team(client).chat(id).cloned()
}

async fn joined(client: &Client) {
    until("the team's agents", || team(client).agents.len() == 2 && team(client).synced).await;
}

fn field(edge: &MockEdge, chat: &str, key: &str) -> Option<serde_json::Value> {
    edge.team.row("chats", chat).and_then(|row| row.fields.get(key).cloned())
}

/// The person's own computer with one chat, in their own registry.
async fn own_host(edge: &MockEdge) -> RegistryClient {
    let doc = Arc::new(Mutex::new(RegistryDoc::new(OWN_HOST)));
    {
        let mut doc = doc.lock().unwrap();
        doc.upsert_device(&device(OWN_HOST)).unwrap();
        doc.upsert_chat(&chat(OWN_CHAT, OWN_HOST, "My own chat")).unwrap();
    }
    let client = RegistryClient::connect(&edge.registry.url(), doc, OWN_HOST).await.unwrap();
    client.nudge();
    client.set_presence(Utc::now().timestamp_millis());
    client
}

/// The team's machine reading the chat's room and answering the first
/// command that waits there.
fn host_answers(edge: &MockEdge, chat_id: &str, host_doc: &LoroDoc) -> Option<(String, String)> {
    for row in edge.rows(chat_id) {
        let _ = host_doc.import(&row.bytes);
    }
    let session = SessionDoc::from_doc(host_doc.clone());
    let commands = session.read_commands().ok()?;
    let (command_id, message_id, prompt) = commands.iter().find_map(|c| match &c.payload {
        SessionCommandPayload::Run { request, message_id } if c.status == SessionCommandStatus::Pending => {
            Some((c.id.clone(), message_id.clone(), request.prompt.clone()))
        }
        _ => None,
    })?;
    let before = host_doc.oplog_vv();
    session.set_command_status(&command_id, SessionCommandStatus::Applied, None).unwrap();
    let now = Utc::now().timestamp_millis();
    let entry = |id: &str, role, device: &str, text: &str| SessionMessageEntry {
        id: id.into(),
        role,
        parts: vec![MessagePart::Text { id: "t0".into(), text: text.into() }],
        created_at: now,
        device_id: device.into(),
        status: Some(wavex_doc::MessageStatus::Complete),
        continuation_of: None,
        duration_ms: None,
    };
    session.push_message(&entry(&message_id, MessageRole::User, PHONE, &prompt)).unwrap();
    session.push_message(&entry("reply-1", MessageRole::Assistant, HOST, "Three sources, linked below.")).unwrap();
    host_doc.commit();
    let update = host_doc.export(ExportMode::updates(&before)).unwrap();
    edge.inject(chat_id, HOST, update);
    Some((message_id, prompt))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_team_shows_its_agents_as_the_member_may_know_them() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, heard) = phone(&edge, dir.path());
    joined(&client).await;

    let teams = client.teams();
    assert_eq!(teams.teams.len(), 1, "the one team the login is for");
    let view = team(&client);
    assert_eq!(view.org_id, ORG);
    assert_eq!(view.member_id, ME);
    assert_eq!(view.access, TeamAccess::Member);
    assert!(client.team("org-other").is_none());

    let research = view.agent(RESEARCH).unwrap();
    assert_eq!(research.name, "Research");
    assert_eq!(research.role.as_deref(), Some("Reads the sources"));
    assert_eq!(research.right, TeamRight::Use);
    assert!(research.can_chat);
    assert!(!research.consented && research.consented_at_ms.is_none());
    assert!(!research.can_call, "no voice calls with a team's agent");
    assert_eq!(research.reach, TeamReach::Reachable, "its machine said it is there");
    assert_ne!(research.status, AgentStatus::Offline);
    assert!(!research.archived && !research.home_missing);
    // The team says which apps an agent may read to everyone it shows the
    // agent to: that is what a member is asked to say yes to.
    assert!(research.integrations_known);
    assert_eq!(research.integrations, ["github"]);
    assert!(research.consented_apps.is_empty(), "no yes was said");
    assert_eq!(research.unconsented_apps, ["github"]);
    assert!(research.chats.is_empty());

    let finance = view.agent(FINANCE).unwrap();
    assert_eq!(finance.right, TeamRight::See);
    assert!(!finance.can_chat && finance.chats.is_empty());
    assert!(finance.integrations_known);
    assert_eq!(finance.integrations, ["github"], "told from the right to see it");
    assert!(
        finance.consented_apps.is_empty() && finance.unconsented_apps.is_empty(),
        "nothing to say yes to for an agent they may not use"
    );

    until("the app told the team changed", || heard.team_changes() >= 1).await;
    let calls = edge.team_calls();
    assert!(calls.contains(&format!("GET /team/{ORG}/registry/rows")), "{calls:?}");
    assert!(calls.contains(&format!("WS /team/{ORG}/registry/ws")), "{calls:?}");
    assert!(calls.contains(&format!("GET /integrations/{ORG}/consents")), "{calls:?}");
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn who_keeps_an_agent_reads_the_apps_it_may_use() {
    let edge = MockEdge::start().await;
    seed(&edge);
    edge.team.grant(RESEARCH, ME, Some("manage"));
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let research = team_agent(&client, RESEARCH).unwrap();
    assert_eq!(research.right, TeamRight::Manage);
    assert!(research.can_chat && research.integrations_known);
    assert_eq!(research.integrations, ["github"]);
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_right_this_build_does_not_know_is_no_right() {
    let edge = MockEdge::start().await;
    seed(&edge);
    edge.team.grant(FINANCE, ME, Some("audit"));
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    until("the team's agents", || team(&client).synced && team_agent(&client, RESEARCH).is_some()).await;
    // Whether the edge still sends the agent or not, nothing may be done
    // with it.
    assert!(team_agent(&client, FINANCE).is_none_or(|agent| !agent.can_chat));
    let started = client.start_team_chat(ORG, FINANCE, None).await;
    assert!(
        matches!(
            started,
            Err(TeamError::NotFound(_) | TeamError::Refused { what: TeamRefusal::NotGranted | TeamRefusal::NoAgent, .. })
        ),
        "{started:?}"
    );
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_team_that_granted_nothing_holds_no_socket_until_it_grants() {
    let edge = MockEdge::start().await;
    edge.team.name_member(ME, "Robin Vale");
    host_write(&edge, |host| {
        host.upsert_device(&device(HOST)).unwrap();
        host.save_agent(agent(RESEARCH, "Research")).unwrap();
    });
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    until("the team's first answer", || team(&client).synced).await;
    let view = team(&client);
    assert_eq!(view.access, TeamAccess::Member);
    assert!(view.agents.is_empty());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!edge.team_calls().iter().any(|call| call.starts_with("WS ")), "{:?}", edge.team_calls());
    assert_eq!(
        client.start_team_chat(ORG, RESEARCH, None).await,
        Err(TeamError::NotFound(RESEARCH.into())),
        "an agent the member wasn't given isn't there for them"
    );

    edge.team.grant(RESEARCH, ME, Some("use"));
    client.refresh_teams();
    until("the granted agent", || team_agent(&client, RESEARCH).is_some_and(|agent| agent.can_chat)).await;
    assert!(edge.team_calls().contains(&format!("WS /team/{ORG}/registry/ws")));
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_starts_a_chat_and_writes_to_it_through_the_teams_room() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;

    let chat_id = client.start_team_chat(ORG, RESEARCH, Some("  Sources for the brief ")).await.unwrap();
    // Only what a member may say went up; whose it is, the room said.
    let sent = edge.team.sent_by(ME);
    let created = sent.iter().find(|op| op.kind == "chats" && op.id == chat_id).expect("the chat was sent");
    let mut said: Vec<&str> = created.set.as_ref().unwrap().keys().map(String::as_str).collect();
    said.sort();
    assert_eq!(said, ["agentId", "createdAt", "deviceId", "id", "title"]);
    assert_eq!(field(&edge, &chat_id, "memberId"), Some(json!(ME)));
    assert_eq!(field(&edge, &chat_id, "deviceId"), Some(json!(HOST)));
    assert_eq!(field(&edge, &chat_id, "title"), Some(json!("Sources for the brief")));

    until("the chat in the view", || team_chat(&client, &chat_id).is_some_and(|c| c.member_name.is_some())).await;
    let shown = team_chat(&client, &chat_id).unwrap();
    assert_eq!(shown.title, "Sources for the brief");
    assert_eq!(shown.thread_id, chat_id);
    assert!(!shown.read_only && shown.parent_chat_id.is_none());
    assert_eq!(shown.member_name.as_deref(), Some("Robin Vale"));
    assert_eq!(team_agent(&client, RESEARCH).unwrap().chats.len(), 1);

    let session = client.open_session(&chat_id).unwrap();
    session.set_view_attached(true);
    let SendOutcome::Started { message_id } = session.send(SendRequest::text("find three sources")).unwrap() else {
        panic!("an idle chat starts a turn");
    };
    let host_doc = LoroDoc::new();
    let mut answered = None;
    until("the command in the team's chat room", || {
        answered = host_answers(&edge, &chat_id, &host_doc);
        answered.is_some()
    })
    .await;
    assert_eq!(answered, Some((message_id.clone(), "find three sources".into())));
    until("the agent's reply", || {
        let snap = session.snapshot();
        snap.pending.is_empty() && snap.entry("reply-1").is_some() && snap.entry(&message_id).is_some()
    })
    .await;

    // The room was reached where the team lets its members in, and the
    // team's machine was not asked to wake over the person's own routes.
    assert!(edge.team_calls().contains(&format!("WS /team/{ORG}/chat2/{chat_id}/ws")));
    assert_eq!(edge.nudges(&chat_id), 0);
    // A file has no way to a team's machine from here yet.
    let mut with_file = SendRequest::text("and this");
    with_file.attachments.push(wavex_client::OutgoingAttachment {
        name: "notes.png".into(),
        mime_type: "image/png".into(),
        data: vec![1, 2, 3],
    });
    assert!(matches!(session.send(with_file), Err(ClientError::Unsupported(_))));
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_renames_archives_and_marks_their_own_chat_as_read() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, heard) = phone(&edge, dir.path());
    joined(&client).await;
    let chat_id = client.start_team_chat(ORG, RESEARCH, None).await.unwrap();
    until("the chat in the view", || team_chat(&client, &chat_id).is_some()).await;
    assert!(!team_chat(&client, &chat_id).unwrap().has_title);

    let before = heard.team_changes();
    client.rename_team_chat(ORG, &chat_id, " Reading list ").await.unwrap();
    assert_eq!(field(&edge, &chat_id, "title"), Some(json!("Reading list")));
    until("the new name", || team_chat(&client, &chat_id).is_some_and(|c| c.title == "Reading list")).await;
    until("the app told", || heard.team_changes() > before).await;
    assert_eq!(
        client.rename_team_chat(ORG, &chat_id, "   ").await,
        Err(TeamError::InvalidArgument("a chat's name can't be empty".into()))
    );

    client.archive_team_chat(ORG, &chat_id, true).await.unwrap();
    assert_eq!(field(&edge, &chat_id, "archived"), Some(json!(true)));
    until("put away", || team_chat(&client, &chat_id).is_some_and(|c| c.archived)).await;
    client.archive_team_chat(ORG, &chat_id, false).await.unwrap();
    until("taken out again", || team_chat(&client, &chat_id).is_some_and(|c| !c.archived)).await;

    // The agent says something: unread until the member says they read it.
    let said_at = Utc::now().timestamp_millis() + 1_000;
    edge.team.host_set(
        HOST,
        "chats",
        &chat_id,
        json!({ "lastMessagePreview": "Three sources, linked below.", "lastMessageAt": said_at }),
    );
    until("the unread reply", || team_chat(&client, &chat_id).is_some_and(|c| c.unseen)).await;
    assert_eq!(team_chat(&client, &chat_id).unwrap().preview.as_deref(), Some("Three sources, linked below."));
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    client.mark_team_chat_seen(ORG, &chat_id).unwrap();
    until("read", || team_chat(&client, &chat_id).is_some_and(|c| !c.unseen)).await;
    until("said to the team", || field(&edge, &chat_id, "lastSeenAt").and_then(|at| at.as_i64()).is_some_and(|at| at >= said_at))
        .await;

    assert_eq!(
        client.rename_team_chat(ORG, "no-such-chat", "x").await,
        Err(TeamError::NotFound("no-such-chat".into()))
    );
    assert_eq!(client.mark_team_chat_seen(ORG, "no-such-chat"), Err(TeamError::NotFound("no-such-chat".into())));
    assert_eq!(
        client.archive_team_chat("org-other", &chat_id, true).await,
        Err(TeamError::NoTeam("org-other".into()))
    );
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chat_the_agent_started_is_read_and_marked_as_read_and_no_more() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let own = client.start_team_chat(ORG, RESEARCH, Some("Brief")).await.unwrap();
    let started = format!("{own}-sources");
    host_write(&edge, |host| {
        let mut child = chat(&started, HOST, "Collect sources");
        child.parent_chat_id = Some(own.clone());
        child.agent_id = Some(RESEARCH.into());
        host.upsert_chat(&child).unwrap();
    });
    until("the started chat", || team_chat(&client, &started).is_some()).await;

    let chats = team_agent(&client, RESEARCH).unwrap().chats;
    let ids: Vec<&str> = chats.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, [own.as_str(), started.as_str()], "a thread reads together, its own chat first");
    let child = &chats[1];
    assert!(child.read_only);
    assert_eq!(child.thread_id, own);
    assert_eq!(child.parent_chat_id.as_deref(), Some(own.as_str()));
    assert_eq!(child.title, "Collect sources");

    let before = edge.team.sent_by(ME).len();
    for refused in [
        client.rename_team_chat(ORG, &started, "Mine now").await,
        client.archive_team_chat(ORG, &started, true).await,
    ] {
        assert!(
            matches!(&refused, Err(TeamError::Refused { what: TeamRefusal::StartedChat, .. })),
            "{refused:?}"
        );
    }
    assert_eq!(edge.team.sent_by(ME).len(), before, "nothing of it was sent");
    assert_eq!(field(&edge, &started, "title"), Some(json!("Collect sources")));
    let shown = team_chat(&client, &started).unwrap();
    assert!(!shown.archived && shown.title == "Collect sources");

    // How far they have read it is the member's to say.
    client.mark_team_chat_seen(ORG, &started).unwrap();
    until("read, at the team", || field(&edge, &started, "lastSeenAt").is_some()).await;
    until("read, in the view", || team_chat(&client, &started).is_some_and(|c| !c.unseen)).await;

    assert_eq!(child.read_only_reason, Some(TeamChatReadOnly::StartedByAgent));
    assert_eq!(chats[0].read_only_reason, None);

    // It opens to be read, and takes nothing: no message, no interrupt, no
    // answer and nothing queued, each refused here by name before anything
    // is written.
    let session = client.open_session(&started).unwrap();
    session.set_view_attached(true);
    until("the started chat's room", || edge.chat_sockets(&started) == 1).await;
    let read_only = |refused: Result<(), ClientError>| {
        assert!(
            matches!(&refused, Err(ClientError::ReadOnly { why: TeamChatReadOnly::StartedByAgent, .. })),
            "{refused:?}"
        );
    };
    read_only(session.send(SendRequest::text("hello")).map(|_| ()));
    read_only(session.interrupt());
    read_only(session.respond_input("request-1", Vec::new()));
    read_only(session.enqueue("later", Vec::new(), false).map(|_| ()));
    read_only(session.move_queued("queued-1", 0).map(|_| ()));
    read_only(session.retry_delivery());
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(edge.writes(&started).is_empty(), "nothing was sent to be written: {:?}", edge.writes(&started));
    assert!(edge.rows(&started).is_empty());
    assert!(session.snapshot().pending.is_empty(), "and nothing waits here to be sent");
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_started_chat_of_an_agent_put_away_says_it_was_put_away_first() {
    let edge = MockEdge::start().await;
    seed(&edge);
    edge.team.grant(RESEARCH, ME, Some("manage"));
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let own = client.start_team_chat(ORG, RESEARCH, Some("Brief")).await.unwrap();
    let started = format!("{own}-sources");
    host_write(&edge, |host| {
        let mut child = chat(&started, HOST, "Collect sources");
        child.parent_chat_id = Some(own.clone());
        child.agent_id = Some(RESEARCH.into());
        host.upsert_chat(&child).unwrap();
    });
    until("the started chat", || team_chat(&client, &started).is_some()).await;
    assert_eq!(team_chat(&client, &started).unwrap().read_only_reason, Some(TeamChatReadOnly::StartedByAgent));

    // The engine names what its agent says before who started it.
    edge.team.host_set(HOST, "agents", RESEARCH, json!({ "archived": true }));
    until("the agent put away", || team_agent(&client, RESEARCH).is_some_and(|agent| agent.archived)).await;
    let shown = team_chat(&client, &started).expect("the started chat stays to read");
    assert!(shown.read_only);
    assert_eq!(shown.read_only_reason, Some(TeamChatReadOnly::AgentArchived));
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_the_right_to_use_an_agent_nothing_is_started_with_it() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;

    let before = edge.team.sent_by(ME).len();
    let started = client.start_team_chat(ORG, FINANCE, Some("Budget")).await;
    assert!(
        matches!(&started, Err(TeamError::Refused { what: TeamRefusal::NotGranted, .. })),
        "{started:?}"
    );
    assert_eq!(edge.team.sent_by(ME).len(), before, "this device's own rules refused it; nothing was sent");
    assert!(team_agent(&client, FINANCE).unwrap().chats.is_empty());

    // The edge says the same of a consent.
    let consent = client.set_team_consent(ORG, FINANCE, true).await;
    assert_eq!(
        consent,
        Err(TeamError::Rejected {
            what: Some(TeamRefusal::NotGranted),
            reason: "You may see this agent, not use it.".into(),
        })
    );
    assert!(!team_agent(&client, FINANCE).unwrap().consented);
    assert!(!edge.team.consented(ME, FINANCE));

    assert_eq!(client.start_team_chat(ORG, "nobody", None).await, Err(TeamError::NotFound("nobody".into())));
    assert_eq!(client.set_team_consent(ORG, "nobody", true).await, Err(TeamError::NotFound("nobody".into())));
    assert_eq!(
        client.start_team_chat("org-other", RESEARCH, None).await,
        Err(TeamError::NoTeam("org-other".into()))
    );
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_write_the_edge_refuses_is_named_and_the_view_reads_as_the_edge_has_it() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let chat_id = client.start_team_chat(ORG, RESEARCH, Some("Brief")).await.unwrap();
    until("the chat in the view", || team_chat(&client, &chat_id).is_some()).await;

    // The right is taken while word of it is still on its way here: this
    // device would still let the writes go, and the edge refuses them.
    edge.team.hold_news(true);
    edge.team.grant(RESEARCH, ME, Some("see"));
    let started = client.start_team_chat(ORG, RESEARCH, Some("Second")).await;
    assert_eq!(
        started,
        Err(TeamError::Rejected {
            what: Some(TeamRefusal::NotGranted),
            reason: "this member was not given that agent to use".into(),
        })
    );
    // The chat it queued for a moment is gone again, here and there.
    let titles: Vec<String> = team_agent(&client, RESEARCH).unwrap().chats.iter().map(|c| c.title.clone()).collect();
    assert_eq!(titles, ["Brief"]);
    assert_eq!(edge.team.sent_by(ME).iter().filter(|op| op.kind == "chats").count(), 2);
    assert!(edge.team.row("chats", &chat_id).is_some());

    assert_eq!(team_chat(&client, &chat_id).unwrap().title, "Brief");

    // Once the word arrives, the agent is only seen: the member's chat with
    // it stays listed, says why, and is not opened.
    edge.team.hold_news(false);
    until("the lesser right", || team_agent(&client, RESEARCH).is_some_and(|agent| agent.right == TeamRight::See)).await;
    let kept: Vec<(String, Option<TeamChatReadOnly>)> =
        team_agent(&client, RESEARCH).unwrap().chats.iter().map(|c| (c.title.clone(), c.read_only_reason)).collect();
    assert_eq!(kept, [("Brief".to_owned(), Some(TeamChatReadOnly::NoRight))]);
    assert!(team_chat(&client, &chat_id).unwrap().read_only);
    assert!(matches!(client.open_session(&chat_id), Err(ClientError::ReadOnly { why: TeamChatReadOnly::NoRight, .. })));
    let before = edge.team.sent_by(ME).len();
    let started = client.start_team_chat(ORG, RESEARCH, None).await;
    assert!(
        matches!(&started, Err(TeamError::Refused { what: TeamRefusal::NotGranted, .. })),
        "{started:?}"
    );
    assert_eq!(edge.team.sent_by(ME).len(), before);
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chat_whose_agent_the_member_may_no_longer_use_is_closed_and_only_put_away_or_deleted() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let chat_id = client.start_team_chat(ORG, RESEARCH, Some("Brief")).await.unwrap();
    let other = client.start_team_chat(ORG, RESEARCH, Some("Notes")).await.unwrap();
    until("the chats in the view", || team_chat(&client, &chat_id).is_some() && team_chat(&client, &other).is_some()).await;
    let session = client.open_session(&chat_id).unwrap();
    session.set_view_attached(true);
    until("the chat's room", || edge.chat_sockets(&chat_id) == 1).await;

    // Kept to see, no longer to use: the open session is let go.
    edge.team.grant(RESEARCH, ME, Some("see"));
    until("no right", || {
        team_chat(&client, &chat_id).is_some_and(|c| c.read_only_reason == Some(TeamChatReadOnly::NoRight))
    })
    .await;
    until("the room left", || edge.chat_sockets(&chat_id) == 0).await;
    // What the page still holds takes nothing, and says why.
    let sent = session.send(SendRequest::text("still there?"));
    assert!(matches!(&sent, Err(ClientError::ReadOnly { why: TeamChatReadOnly::NoRight, .. })), "{sent:?}");
    assert!(matches!(client.open_session(&chat_id), Err(ClientError::ReadOnly { why: TeamChatReadOnly::NoRight, .. })));

    // Put away, and deleted for good.
    client.archive_team_chat(ORG, &chat_id, true).await.unwrap();
    assert_eq!(field(&edge, &chat_id, "archived"), Some(json!(true)));
    until("put away", || team_chat(&client, &chat_id).is_some_and(|c| c.archived)).await;
    client.delete_team_chat(ORG, &other).await.unwrap();
    until("deleted", || team_chat(&client, &other).is_none()).await;
    assert!(team_chat(&client, &chat_id).is_some(), "the other stays");
    assert_eq!(client.delete_team_chat(ORG, &other).await, Err(TeamError::NotFound(other.clone())));

    // Given again, the chat opens as before.
    edge.team.grant(RESEARCH, ME, Some("use"));
    until("the right back", || team_chat(&client, &chat_id).is_some_and(|c| c.read_only_reason.is_none())).await;
    assert!(client.open_session(&chat_id).is_ok());
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_write_the_team_never_answers_is_taken_back() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    edge.team.set_silent(true);
    let started = client.start_team_chat(ORG, RESEARCH, Some("Unheard")).await;
    assert_eq!(started, Err(TeamError::Unanswered));
    assert!(team_agent(&client, RESEARCH).unwrap().chats.is_empty(), "nothing stays shown that wasn't done");
    // And it is not sent later in the member's name.
    edge.team.set_silent(false);
    client.refresh_teams();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!edge.team.sent_by(ME).iter().any(|op| op.kind == "chats"));
    assert!(team_agent(&client, RESEARCH).unwrap().chats.is_empty());
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_right_taken_while_a_chat_is_open_takes_the_chat_and_its_session() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let chat_id = client.start_team_chat(ORG, RESEARCH, Some("Brief")).await.unwrap();
    client.set_team_consent(ORG, RESEARCH, true).await.unwrap();
    until("the chat in the view", || team_chat(&client, &chat_id).is_some()).await;
    let session = client.open_session(&chat_id).unwrap();
    session.set_view_attached(true);
    until("the chat's room", || edge.chat_sockets(&chat_id) == 1).await;
    assert!(team_agent(&client, RESEARCH).unwrap().consented);

    // Taken altogether: the agent is no longer there for this member.
    edge.team.grant(RESEARCH, ME, None);
    until("the agent gone", || team_agent(&client, RESEARCH).is_none()).await;
    let view = team(&client);
    assert_eq!(view.access, TeamAccess::Member, "still in the team, with what is left");
    assert!(view.agent(FINANCE).is_some());
    assert!(view.chat(&chat_id).is_none(), "no stale chat stays behind");

    // The open session is let go: its room is left and it takes nothing.
    until("the room left", || edge.chat_sockets(&chat_id) == 0).await;
    assert!(matches!(session.send(SendRequest::text("still there?")), Err(ClientError::NotFound(_))));
    assert!(matches!(client.open_session(&chat_id), Err(ClientError::NotFound(_))));
    assert_eq!(
        client.rename_team_chat(ORG, &chat_id, "x").await,
        Err(TeamError::NotFound(chat_id.clone()))
    );
    assert_eq!(client.mark_team_chat_seen(ORG, &chat_id), Err(TeamError::NotFound(chat_id.clone())));
    assert!(!edge.team.consented(ME, RESEARCH), "a yes ends with the right it was given for");

    // Given again, the agent and the member's chat with it are back.
    edge.team.grant(RESEARCH, ME, Some("use"));
    until("the chat back", || team_chat(&client, &chat_id).is_some()).await;
    until("no consent carried over", || team_agent(&client, RESEARCH).is_some_and(|agent| !agent.consented)).await;
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_the_team_let_go_is_closed_out_and_keeps_nothing() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let chat_id = client.start_team_chat(ORG, RESEARCH, Some("Brief")).await.unwrap();
    until("the chat in the view", || team_chat(&client, &chat_id).is_some()).await;
    let session = client.open_session(&chat_id).unwrap();

    edge.team.drop_member(ME);
    until("closed out", || matches!(team(&client).access, TeamAccess::ClosedOut { .. })).await;
    let view = team(&client);
    assert_eq!(view.access, TeamAccess::ClosedOut { reason: LEFT_TEAM.into() });
    assert!(view.agents.is_empty(), "no agent and no chat stays behind");
    assert!(matches!(session.send(SendRequest::text("hello?")), Err(ClientError::NotFound(_))));
    assert!(matches!(client.open_session(&chat_id), Err(ClientError::NotFound(_))));
    assert_eq!(client.start_team_chat(ORG, RESEARCH, None).await, Err(TeamError::NotFound(RESEARCH.into())));
    client.shutdown();
    drop(session);
    drop(client);

    // Nothing of the team was kept on the device for the next start.
    let (offline, _) = phone_at("http://127.0.0.1:9".into(), dir.path());
    assert!(team(&offline).agents.is_empty());
    offline.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_gives_and_takes_back_what_an_agent_may_read() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, heard) = phone(&edge, dir.path());
    joined(&client).await;

    let before = heard.team_changes();
    client.set_team_consent(ORG, RESEARCH, true).await.unwrap();
    assert!(edge.team.consented(ME, RESEARCH));
    let research = team_agent(&client, RESEARCH).unwrap();
    assert!(research.consented && research.consented_at_ms.is_some());
    // The yes named the apps the view showed, and is for those.
    assert_eq!(edge.consent_puts(), [format!(r#"{RESEARCH} {{"apps":["github"]}}"#)]);
    assert_eq!(research.consented_apps, ["github"]);
    assert!(research.unconsented_apps.is_empty());
    assert!(!team_agent(&client, FINANCE).unwrap().consented);
    until("the app told", || heard.team_changes() > before).await;

    // What stands is the edge's to say: another device's no is read too.
    edge.team.take_consent(ME, RESEARCH).unwrap();
    client.refresh_teams();
    until("the consent gone", || team_agent(&client, RESEARCH).is_some_and(|agent| !agent.consented)).await;

    client.set_team_consent(ORG, RESEARCH, true).await.unwrap();
    client.set_team_consent(ORG, RESEARCH, false).await.unwrap();
    assert!(!edge.team.consented(ME, RESEARCH));
    assert!(!team_agent(&client, RESEARCH).unwrap().consented);

    let calls = edge.team_calls();
    assert!(calls.contains(&format!("PUT /integrations/{ORG}/consents/{RESEARCH}")), "{calls:?}");
    assert!(calls.contains(&format!("DELETE /integrations/{ORG}/consents/{RESEARCH}")), "{calls:?}");
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_teams_rows_and_the_persons_own_never_share_a_list() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let own = own_host(&edge).await;
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    until("the person's own chat", || client.workspace().session(OWN_CHAT).is_some()).await;
    let chat_id = client.start_team_chat(ORG, RESEARCH, Some("Team brief")).await.unwrap();
    until("the chat in the view", || team_chat(&client, &chat_id).is_some()).await;
    client.rename_team_chat(ORG, &chat_id, "Team brief, second pass").await.unwrap();
    client.mark_team_chat_seen(ORG, &chat_id).unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;

    // The person's own lists hold nothing of the team's.
    let workspace = client.workspace();
    assert!(workspace.session(&chat_id).is_none());
    assert!(workspace.agents.agent(RESEARCH).is_none() && workspace.agents.agent(FINANCE).is_none());
    assert!(workspace.device(HOST).is_none());
    assert!(client.search("Team brief", 20).iter().all(|hit| hit.session.id != chat_id));
    // Their own registry was sent none of it.
    assert!(edge.registry.row("chats", &chat_id).is_none());
    assert!(edge.registry.row("agents", RESEARCH).is_none());
    assert!(edge.registry.row("devices", HOST).is_none());

    // And the team's holds nothing of the person's own.
    let view = team(&client);
    assert!(view.chat(OWN_CHAT).is_none());
    assert!(edge.team.row("chats", OWN_CHAT).is_none());
    assert!(edge.team.row("devices", OWN_HOST).is_none());
    assert!(edge.team.sent_by(ME).iter().all(|op| op.kind == "chats" && op.id == chat_id));
    // A team's write path takes no chat of the person's own.
    assert_eq!(
        client.rename_team_chat(ORG, OWN_CHAT, "x").await,
        Err(TeamError::NotFound(OWN_CHAT.into()))
    );
    assert_eq!(client.mark_team_chat_seen(ORG, OWN_CHAT), Err(TeamError::NotFound(OWN_CHAT.into())));

    // Kept apart on the device too: each comes back as itself.
    client.shutdown();
    drop(client);
    own.shutdown().await;
    let (offline, _) = phone_at("http://127.0.0.1:9".into(), dir.path());
    let kept = team(&offline);
    assert!(!kept.synced, "shown as last kept until the team is heard from");
    assert_eq!(kept.chat(&chat_id).map(|c| c.title.as_str()), Some("Team brief, second pass"));
    assert!(kept.chat(OWN_CHAT).is_none());
    assert!(offline.workspace().session(OWN_CHAT).is_some());
    assert!(offline.workspace().session(&chat_id).is_none());
    assert!(offline.workspace().agents.agent(RESEARCH).is_none());
    offline.shutdown();
}

/// Held by the tests that wake every room of the process
/// (`wavex_sync::wake::notify_wake`, to hurry a room read over HTTPS) and by
/// the one that counts how often a closed-out team is asked: a wake is a
/// reason to ask again.
static WAKES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The commands the room's row `at` adds to what the rows before it hold.
fn commands_of(rows: &[support::mock_edge::Row], at: usize) -> Vec<SessionCommandPayload> {
    let doc = LoroDoc::new();
    let ids = |doc: &LoroDoc| -> Vec<String> {
        SessionDoc::from_doc(doc.clone()).read_commands().unwrap_or_default().into_iter().map(|c| c.id).collect()
    };
    for row in &rows[..at] {
        let _ = doc.import(&row.bytes);
    }
    let before = ids(&doc);
    let _ = doc.import(&rows[at].bytes);
    SessionDoc::from_doc(doc)
        .read_commands()
        .unwrap_or_default()
        .into_iter()
        .filter(|c| !before.contains(&c.id))
        .map(|c| c.payload)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_batch_that_carries_a_typed_message_is_marked_as_one() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let own = own_host(&edge).await;
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let chat_id = client.start_team_chat(ORG, RESEARCH, Some("Brief")).await.unwrap();
    until("the chat in the view", || team_chat(&client, &chat_id).is_some()).await;

    // Opening the chat writes nothing into its room, marked or not.
    let session = client.open_session(&chat_id).unwrap();
    session.set_view_attached(true);
    until("the chat's room", || edge.chat_sockets(&chat_id) == 1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(edge.writes(&chat_id).is_empty(), "opening wrote: {:?}", edge.writes(&chat_id));
    assert!(edge.rows(&chat_id).is_empty());

    // What the person typed is one batch, marked once, and carries the run
    // and nothing else.
    let SendOutcome::Started { message_id } = session.send(SendRequest::text("find three sources")).unwrap() else {
        panic!("an idle chat starts a turn");
    };
    until("the message in the room", || edge.writes(&chat_id).len() == 1).await;
    let typed = edge.writes(&chat_id).remove(0);
    assert!(typed.message, "the typed message is marked: {typed:?}");
    assert_eq!((typed.via, typed.refused), ("push", None));
    assert!(wavex_sync::chat_frames::is_message_batch(&typed.batch_id));
    let rows = edge.rows(&chat_id);
    assert_eq!(rows.len(), 1);
    let carried = commands_of(&rows, 0);
    assert!(
        matches!(carried.as_slice(), [SessionCommandPayload::Run { request, message_id: id }]
            if request.prompt == "find three sources" && *id == message_id),
        "{carried:?}"
    );
    // A member is sent no configuration of the chat: the run names no
    // harness and no model, and the team's machine runs it as the chat is.
    let [SessionCommandPayload::Run { request, .. }] = carried.as_slice() else { unreachable!() };
    assert!(request.harness.is_none() && request.model.is_none() && request.reasoning.is_none());

    // An interrupt and an answer are no message: sent, and not marked.
    session.interrupt().unwrap();
    until("the interrupt in the room", || edge.writes(&chat_id).len() == 2).await;
    session.respond_input("request-1", Vec::new()).unwrap();
    until("the answer in the room", || edge.writes(&chat_id).len() == 3).await;
    // A message queued for later is typed too, and marked as one.
    session.enqueue("and a fourth, if there is one", Vec::new(), false).unwrap();
    until("the queued message in the room", || edge.writes(&chat_id).len() == 4).await;
    let marks: Vec<bool> = edge.writes(&chat_id).iter().map(|write| write.message).collect();
    assert_eq!(marks, [true, false, false, true], "{:?}", edge.writes(&chat_id));
    let ids: std::collections::HashSet<String> = edge.writes(&chat_id).into_iter().map(|w| w.batch_id).collect();
    assert_eq!(ids.len(), 4, "each write is a batch of its own");
    let rows = edge.rows(&chat_id);
    assert!(matches!(commands_of(&rows, 1).as_slice(), [SessionCommandPayload::Interrupt {}]), "{:?}", commands_of(&rows, 1));
    assert!(matches!(commands_of(&rows, 2).as_slice(), [SessionCommandPayload::RespondInput { .. }]));
    assert!(commands_of(&rows, 3).is_empty(), "the queued row carries no command");

    // Nothing in a chat of the person's own is ever marked.
    until("the person's own chat", || client.workspace().session(OWN_CHAT).is_some()).await;
    let mine = client.open_session(OWN_CHAT).unwrap();
    mine.set_view_attached(true);
    mine.send(SendRequest::text("my own words")).unwrap();
    until("the own message in its room", || !edge.writes(OWN_CHAT).is_empty()).await;
    assert!(edge.writes(OWN_CHAT).iter().all(|write| !write.message), "{:?}", edge.writes(OWN_CHAT));
    assert!(edge.writes(OWN_CHAT).iter().all(|write| !wavex_sync::chat_frames::is_message_batch(&write.batch_id)));
    client.shutdown();
    own.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_typed_message_says_so_over_https_exactly_once() {
    let _wakes = WAKES.lock().await;
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let chat_id = client.start_team_chat(ORG, RESEARCH, Some("Brief")).await.unwrap();
    until("the chat in the view", || team_chat(&client, &chat_id).is_some()).await;

    // No socket to the chat's room: what is written goes over HTTPS.
    edge.refuse_chat_joins(true);
    let session = client.open_session(&chat_id).unwrap();
    session.set_view_attached(true);
    let read = format!("GET /team/{ORG}/chat2/{chat_id}/rows");
    until("the room read over HTTPS", || edge.team_calls().contains(&read)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    session.send(SendRequest::text("find three sources")).unwrap();
    until("the message over HTTPS", || {
        wavex_sync::wake::notify_wake();
        !edge.writes(&chat_id).is_empty()
    })
    .await;
    session.interrupt().unwrap();
    until("the interrupt over HTTPS", || {
        wavex_sync::wake::notify_wake();
        edge.writes(&chat_id).len() >= 2
    })
    .await;
    let writes = edge.writes(&chat_id);
    assert!(writes.iter().all(|write| write.via == "http" && write.refused.is_none()), "{writes:?}");
    assert_eq!(writes.iter().map(|write| write.message).collect::<Vec<_>>(), [true, false], "{writes:?}");
    let queries = edge.http_pushes(&chat_id);
    assert_eq!(queries[0].matches("message=").count(), 1, "{queries:?}");
    assert!(queries[0].split('&').any(|kv| kv == "message=1"), "{queries:?}");
    assert!(!queries[1].contains("message"), "{queries:?}");
    assert!(edge.team_calls().contains(&format!("POST /team/{ORG}/chat2/{chat_id}/rows")));
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_write_the_room_refuses_for_good_is_dropped_and_never_sent_again() {
    let _wakes = WAKES.lock().await;
    let edge = MockEdge::start().await;
    seed(&edge);
    edge.team.grant(RESEARCH, ME, Some("manage"));
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let own = client.start_team_chat(ORG, RESEARCH, Some("Brief")).await.unwrap();
    until("the chat in the view", || team_chat(&client, &own).is_some()).await;
    let session = client.open_session(&own).unwrap();
    session.set_view_attached(true);
    until("the chat's room", || edge.chat_sockets(&own) == 1).await;

    // The agent is put away while word of it is still on its way here:
    // this device lets the write go, and the room refuses it.
    edge.team.hold_news(true);
    edge.team.host_set(HOST, "agents", RESEARCH, json!({ "archived": true }));
    edge.kick(&own);
    session.send(SendRequest::text("still there?")).unwrap();
    until("the refused write", || {
        wavex_sync::wake::notify_wake();
        edge.writes(&own).iter().any(|write| write.refused == Some("agent_archived"))
    })
    .await;
    // Refused for good: said in the composer, and never sent a second time.
    until("the refusal said", || session.composer().queue_error.is_some()).await;
    assert!(matches!(
        session.interrupt(),
        Err(ClientError::ReadOnly { why: TeamChatReadOnly::AgentArchived, .. })
    ));
    let refused = edge.writes(&own).len();
    for _ in 0..5 {
        wavex_sync::wake::notify_wake();
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    assert_eq!(edge.writes(&own).len(), refused, "a write refused for good is not retried: {:?}", edge.writes(&own));
    assert!(edge.rows(&own).is_empty(), "nothing of it was kept");

    // Once the word arrives the view says why: the agent was put away.
    edge.team.hold_news(false);
    until("the agent put away", || team_agent(&client, RESEARCH).is_some_and(|agent| agent.archived)).await;
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_that_was_put_away_is_kept_to_read_and_takes_nothing() {
    let _wakes = WAKES.lock().await;
    let edge = MockEdge::start().await;
    seed(&edge);
    edge.team.grant(RESEARCH, ME, Some("manage"));
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let chat_id = client.start_team_chat(ORG, RESEARCH, Some("Brief")).await.unwrap();
    until("the chat in the view", || team_chat(&client, &chat_id).is_some()).await;
    client.set_team_consent(ORG, RESEARCH, true).await.unwrap();

    edge.team.host_set(HOST, "agents", RESEARCH, json!({ "archived": true }));
    until("the agent put away", || team_agent(&client, RESEARCH).is_some_and(|agent| agent.archived)).await;
    // Who keeps it still sees it, with its chats to read; nobody uses it.
    let research = team_agent(&client, RESEARCH).unwrap();
    assert_eq!(research.right, TeamRight::Manage);
    assert!(!research.can_chat && !research.home_missing);
    assert!(!research.consented, "a yes ends with the agent being put away");
    assert!(research.consented_apps.is_empty() && research.unconsented_apps.is_empty());
    let shown = team_chat(&client, &chat_id).expect("its chat stays to read");
    assert!(shown.read_only);
    assert_eq!(shown.read_only_reason, Some(TeamChatReadOnly::AgentArchived));

    // No chat is started with it: said here by name, and nothing is sent.
    let before = edge.team.sent_by(ME).len();
    let started = client.start_team_chat(ORG, RESEARCH, Some("Second")).await;
    assert!(
        matches!(&started, Err(TeamError::Refused { what: TeamRefusal::AgentArchived, .. })),
        "{started:?}"
    );
    assert_eq!(edge.team.sent_by(ME).len(), before);

    // Its chat opens to be read: over HTTPS, as the room gives no socket for
    // it, and nothing is written into it.
    let host_doc = LoroDoc::new();
    let said = SessionDoc::from_doc(host_doc.clone());
    said.push_message(&SessionMessageEntry {
        id: "note-1".into(),
        role: MessageRole::Assistant,
        parts: vec![MessagePart::Text { id: "t0".into(), text: "Put away on Friday.".into() }],
        created_at: Utc::now().timestamp_millis(),
        device_id: HOST.into(),
        status: Some(wavex_doc::MessageStatus::Complete),
        continuation_of: None,
        duration_ms: None,
    })
    .unwrap();
    host_doc.commit();
    edge.inject(&chat_id, HOST, host_doc.export(ExportMode::all_updates()).unwrap());
    let session = client.open_session(&chat_id).unwrap();
    session.set_view_attached(true);
    until("what was said in it", || {
        wavex_sync::wake::notify_wake();
        session.snapshot().entry("note-1").is_some()
    })
    .await;
    assert_eq!(edge.chat_sockets(&chat_id), 0, "no socket for a chat whose agent was put away");
    assert!(edge.team_calls().contains(&format!("GET /team/{ORG}/chat2/{chat_id}/rows")));
    for refused in [session.send(SendRequest::text("hello?")).map(|_| ()), session.interrupt()] {
        assert!(
            matches!(&refused, Err(ClientError::ReadOnly { why: TeamChatReadOnly::AgentArchived, .. })),
            "{refused:?}"
        );
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(edge.writes(&chat_id).is_empty(), "{:?}", edge.writes(&chat_id));

    // Brought back, it is used again.
    edge.team.host_set(HOST, "agents", RESEARCH, json!({ "archived": false }));
    until("the agent back", || team_agent(&client, RESEARCH).is_some_and(|agent| agent.can_chat)).await;
    assert_eq!(team_chat(&client, &chat_id).unwrap().read_only_reason, None);
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_put_away_is_gone_for_who_was_only_given_it_to_use() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let chat_id = client.start_team_chat(ORG, RESEARCH, Some("Brief")).await.unwrap();
    until("the chat in the view", || team_chat(&client, &chat_id).is_some()).await;
    let session = client.open_session(&chat_id).unwrap();

    edge.team.host_set(HOST, "agents", RESEARCH, json!({ "archived": true }));
    until("the agent gone", || team_agent(&client, RESEARCH).is_none()).await;
    assert!(team_chat(&client, &chat_id).is_none());
    assert!(matches!(session.send(SendRequest::text("hello?")), Err(ClientError::NotFound(_))));
    assert_eq!(
        client.start_team_chat(ORG, RESEARCH, None).await,
        Err(TeamError::NotFound(RESEARCH.into())),
        "to them it is not there"
    );
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_whose_home_is_no_device_of_the_teams_takes_no_new_chat() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let chat_id = client.start_team_chat(ORG, RESEARCH, Some("Brief")).await.unwrap();
    until("the chat in the view", || team_chat(&client, &chat_id).is_some()).await;

    // The edge's own word for it, while this device still reads the home as
    // there: refused there, and named here.
    edge.team.keep_device("tdev-another");
    let started = client.start_team_chat(ORG, RESEARCH, Some("Second")).await;
    assert_eq!(
        started,
        Err(TeamError::Rejected {
            what: Some(TeamRefusal::AgentHomeless),
            reason: "this agent's home is no device of the team's".into(),
        })
    );

    // The device's row is gone: the view says so, and nothing more is sent.
    edge.team.host_delete(HOST, "devices", HOST);
    until("the home gone", || team_agent(&client, RESEARCH).is_some_and(|agent| agent.home_missing)).await;
    let research = team_agent(&client, RESEARCH).unwrap();
    assert!(!research.can_chat && !research.archived);
    assert_eq!(research.right, TeamRight::Use);
    assert_eq!(
        team_chat(&client, &chat_id).unwrap().read_only_reason,
        Some(TeamChatReadOnly::AgentHomeless),
        "nothing would answer what is written"
    );
    let before = edge.team.sent_by(ME).len();
    let started = client.start_team_chat(ORG, RESEARCH, Some("Third")).await;
    assert!(
        matches!(&started, Err(TeamError::Refused { what: TeamRefusal::AgentHomeless, .. })),
        "{started:?}"
    );
    assert_eq!(edge.team.sent_by(ME).len(), before);
    let session = client.open_session(&chat_id).unwrap();
    assert!(matches!(
        session.send(SendRequest::text("anyone?")),
        Err(ClientError::ReadOnly { why: TeamChatReadOnly::AgentHomeless, .. })
    ));
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_moved_to_another_device_takes_new_chats_and_its_old_ones_are_read() {
    const NEW_HOST: &str = "team-mini";
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let old = client.start_team_chat(ORG, RESEARCH, Some("Brief")).await.unwrap();
    until("the chat in the view", || team_chat(&client, &old).is_some()).await;

    // The agent moves to another of the team's devices, and the old one is
    // removed: its chats there are dead, the agent is not.
    host_write(&edge, |host| host.upsert_device(&device(NEW_HOST)).unwrap());
    edge.team.set_presence(NEW_HOST, Utc::now().timestamp_millis());
    edge.team.host_set(HOST, "agents", RESEARCH, json!({ "homeDeviceId": NEW_HOST, "runDeviceId": null }));
    edge.team.host_delete(HOST, "devices", HOST);
    until("the old device gone", || {
        team_chat(&client, &old).is_some_and(|chat| chat.read_only_reason == Some(TeamChatReadOnly::AgentHomeless))
    })
    .await;
    let research = team_agent(&client, RESEARCH).unwrap();
    assert!(!research.home_missing && research.can_chat, "{research:?}");
    let session = client.open_session(&old).unwrap();
    assert!(matches!(
        session.send(SendRequest::text("still there?")),
        Err(ClientError::ReadOnly { why: TeamChatReadOnly::AgentHomeless, .. })
    ));
    assert_eq!(
        TeamChatReadOnly::AgentHomeless.words(),
        "The team's device this chat runs on isn't available anymore: nothing would answer, so nothing is written to it"
    );

    // A new chat runs on the device it lives on now, and is written to.
    let new = client.start_team_chat(ORG, RESEARCH, Some("Again")).await.unwrap();
    until("the new chat in the view", || team_chat(&client, &new).is_some()).await;
    assert_eq!(team_chat(&client, &new).unwrap().read_only_reason, None);
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_moved_off_a_device_that_stays_the_teams_leaves_its_old_chats_to_read() {
    const NEW_HOST: &str = "team-mini";
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;
    let old = client.start_team_chat(ORG, RESEARCH, Some("Brief")).await.unwrap();
    until("the chat in the view", || team_chat(&client, &old).is_some()).await;
    assert_eq!(team_chat(&client, &old).unwrap().read_only_reason, None);

    // The agent moves to another of the team's devices, and the old one
    // stays the team's: it refuses the run there, so the old chat is read,
    // as the engine says (`derive` in `crates/engine/src/team_member.rs`).
    host_write(&edge, |host| host.upsert_device(&device(NEW_HOST)).unwrap());
    edge.team.set_presence(NEW_HOST, Utc::now().timestamp_millis());
    edge.team.host_set(HOST, "agents", RESEARCH, json!({ "homeDeviceId": NEW_HOST, "runDeviceId": null }));
    until("the old chat read only", || {
        team_chat(&client, &old).is_some_and(|chat| chat.read_only_reason == Some(TeamChatReadOnly::AgentHomeless))
    })
    .await;
    let research = team_agent(&client, RESEARCH).unwrap();
    assert!(!research.home_missing && research.can_chat, "{research:?}");
    let session = client.open_session(&old).unwrap();
    assert!(matches!(
        session.send(SendRequest::text("still there?")),
        Err(ClientError::ReadOnly { why: TeamChatReadOnly::AgentHomeless, .. })
    ));
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_machine_reads_as_away_only_once_the_team_is_listened_to_and_it_was_not_heard() {
    let edge = MockEdge::start().await;
    edge.team.name_member(ME, "Robin Vale");
    host_write(&edge, |host| {
        host.upsert_device(&device(HOST)).unwrap();
        host.save_agent(agent(RESEARCH, "Research")).unwrap();
        host.save_agent(agent(FINANCE, "Finance")).unwrap();
    });
    edge.team.grant(RESEARCH, ME, Some("use"));
    edge.team.grant(FINANCE, ME, Some("see"));
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;

    // Listened to, and its machine never said it is there.
    until("not reachable", || team_agent(&client, RESEARCH).is_some_and(|a| a.reach == TeamReach::Unreachable)).await;
    let research = team_agent(&client, RESEARCH).unwrap();
    assert_eq!(research.status, AgentStatus::Offline);
    assert!(research.can_chat, "a chat is still started: the room keeps what is written");
    assert_eq!(team_agent(&client, FINANCE).unwrap().reach, TeamReach::Unreachable, "told from the right to see it");

    // The machine says it is there.
    edge.team.say_presence(HOST, Utc::now().timestamp_millis());
    until("reachable", || team_agent(&client, RESEARCH).is_some_and(|a| a.reach == TeamReach::Reachable)).await;
    assert_ne!(team_agent(&client, RESEARCH).unwrap().status, AgentStatus::Offline);
    client.shutdown();
    drop(client);

    // Not listening is not the same as away: what was kept from before
    // reads as not known, and never as offline.
    let (offline, _) = phone_at("http://127.0.0.1:9".into(), dir.path());
    let kept = team_agent(&offline, RESEARCH).expect("kept from before");
    assert!(!team(&offline).synced);
    assert_eq!(kept.reach, TeamReach::Unknown);
    assert_ne!(kept.status, AgentStatus::Offline);
    offline.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_is_for_the_apps_it_was_given_for_and_a_new_app_stays_open() {
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;

    client.consent_to_team_apps(ORG, RESEARCH, &["github".into()]).await.unwrap();
    assert_eq!(edge.team.consented_apps(ME, RESEARCH), Some(vec!["github".to_owned()]));
    let research = team_agent(&client, RESEARCH).unwrap();
    assert!(research.consented);
    assert_eq!((research.consented_apps.clone(), research.unconsented_apps.clone()), (vec!["github".to_owned()], vec![]));

    // The agent is given another app: the consents are read again, and the
    // yes is not for the new one.
    let asked = |edge: &MockEdge| {
        edge.team_calls().iter().filter(|call| **call == format!("GET /integrations/{ORG}/consents")).count()
    };
    let before = asked(&edge);
    edge.team.host_set(HOST, "agents", RESEARCH, json!({ "allowedIntegrations": ["github", "linear"] }));
    until("the new app, open", || {
        team_agent(&client, RESEARCH).is_some_and(|agent| agent.unconsented_apps == ["linear"])
    })
    .await;
    until("the consents read again", || asked(&edge) > before).await;
    let research = team_agent(&client, RESEARCH).unwrap();
    assert!(research.consented, "the yes stands for what it was given for");
    assert_eq!(research.integrations, ["github", "linear"]);
    assert_eq!(research.consented_apps, ["github"]);

    // Said again for the app that was shown, it adds to what it was for.
    client.consent_to_team_apps(ORG, RESEARCH, &["linear".into()]).await.unwrap();
    assert_eq!(edge.consent_puts().last().map(String::as_str), Some(r#"research {"apps":["linear"]}"#));
    let research = team_agent(&client, RESEARCH).unwrap();
    assert_eq!(research.consented_apps, ["github", "linear"]);
    assert!(research.unconsented_apps.is_empty());
    let mut kept = edge.team.consented_apps(ME, RESEARCH).unwrap();
    kept.sort();
    assert_eq!(kept, ["github", "linear"]);

    // A list that is none is refused here, and nothing is sent.
    let puts = edge.consent_puts().len();
    assert!(matches!(
        client.consent_to_team_apps(ORG, RESEARCH, &[String::new()]).await,
        Err(TeamError::InvalidArgument(_))
    ));
    assert_eq!(edge.consent_puts().len(), puts);
    client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_closed_out_for_a_while_comes_back_without_asking_in_a_loop() {
    let _wakes = WAKES.lock().await;
    let edge = MockEdge::start().await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = phone(&edge, dir.path());
    joined(&client).await;

    edge.team.drop_member(ME);
    until("closed out", || matches!(team(&client).access, TeamAccess::ClosedOut { .. })).await;
    // Refused is refused: the team is not asked over and over meanwhile.
    let asked = |edge: &MockEdge| edge.team_calls().len();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let before = asked(&edge);
    tokio::time::sleep(Duration::from_millis(2_000)).await;
    assert!(asked(&edge) - before <= 2, "asked {} times in two seconds: {:?}", asked(&edge) - before, &edge.team_calls()[before..]);

    // Let in again (as after a change of role), and asked: back as a member.
    edge.team.readmit_member(ME);
    until("a member again", || {
        client.refresh_teams();
        let view = team(&client);
        view.access == TeamAccess::Member && view.agents.len() == 2
    })
    .await;
    client.shutdown();
}
