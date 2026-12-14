//! What the room refuses reaches who wrote it, and a team's registry syncs
//! into a member's view of it. Against the mocks in this crate: the
//! personal room (`mock_server`) and the team's room as a member meets it
//! (`mock_team`, the edge's member rules ported).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde_json::json;
use wavex_doc::{GuestRefusal, RegistryDoc};
use wavex_proto::{Agent, AgentPlace, Chat, Device};
use wavex_sync::registry::guest::team_http_error;
use wavex_sync::registry::mock_server::MockRegistryServer;
use wavex_sync::registry::mock_team::{LEFT_TEAM, MockTeamRegistry};
use wavex_sync::registry::{PushRejection, RegistryTransport};
use wavex_sync::{
    GuestAccess, GuestRegistry, GuestWriteError, RegistryClient, RegistryTuning, RejectedOp,
    StaticUrl, SyncError,
};

const PATIENCE: Duration = Duration::from_secs(10);
/// A socket nothing answers: only HTTPS gets through.
const NO_SOCKET: &str = "ws://127.0.0.1:1/ws";

fn ts(ms: i64) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(ms).unwrap_or(DateTime::UNIX_EPOCH)
}

fn device(id: &str) -> Device {
    Device {
        id: id.into(),
        name: format!("{id}-name"),
        platform: "macos".into(),
        last_seen_at: Some(ts(1_000)),
        created_at: Some(ts(500)),
        version: Some("3.0.0".into()),
        cursor_sdk_version: None,
        capabilities: Vec::new(),
        placement: Default::default(),
    }
}

fn agent(id: &str, name: &str, device: &str) -> Agent {
    Agent {
        id: id.into(),
        name: name.into(),
        icon: None,
        role: Some("Reads the sources".into()),
        group_id: None,
        chief: false,
        instructions: "Keep to the brief.".into(),
        config: None,
        home_device_id: device.into(),
        run_device_id: None,
        place: AgentPlace::Host,
        voice: None,
        allowed_servers: None,
        allowed_integrations: Some(vec!["github".into()]),
        main_chat_id: None,
        archived: false,
        created_at: ts(5_000),
    }
}

fn chat(id: &str, device_id: &str) -> Chat {
    Chat {
        id: id.into(),
        device_id: device_id.into(),
        title: Some("chat".into()),
        archived: false,
        cwd: Some("/srv/team".into()),
        branch: None,
        checkout_id: None,
        source_context: None,
        config: None,
        last_message_preview: None,
        last_message_at: None,
        created_at: ts(2_000),
        harness_session_id: Some("sess-1".into()),
        harness_session_cwd: Some("/srv/team".into()),
        harness_session_harness: Some("codex".into()),
        parent_chat_id: None,
        child_kind: None,
        space_id: None,
        last_seen_at: None,
        room_gen: None,
        sleep: None,
        agent_id: None,
        task: None,
        member_id: None,
    }
}

fn row(kind: &str, id: &str, fields: serde_json::Value) -> wavex_doc::RegistryRow {
    let fields: std::collections::BTreeMap<String, serde_json::Value> = serde_json::from_value(fields).unwrap();
    let clock = wavex_doc::encode_hlc(1_700_000_000_000, 0, "team-mac");
    wavex_doc::RegistryRow {
        kind: kind.into(),
        id: id.into(),
        seq: 1,
        deleted: false,
        del_hlc: None,
        clocks: fields.keys().map(|key| (key.clone(), clock.clone())).collect(),
        fields,
    }
}

async fn wait_until(mut condition: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if condition() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("condition not reached in time");
}

async fn next_rejection(rejections: &mut tokio::sync::broadcast::Receiver<PushRejection>) -> PushRejection {
    tokio::time::timeout(Duration::from_secs(20), rejections.recv())
        .await
        .expect("a refusal is said in time")
        .expect("the channel stays open")
}

/// The personal room over HTTPS alone.
struct OwnHttp(Arc<MockRegistryServer>);

impl RegistryTransport for OwnHttp {
    fn fetch(&self, since: u64) -> BoxFuture<'static, Result<String, SyncError>> {
        let body = self.0.pull(since);
        Box::pin(async move { Ok(body) })
    }

    fn push(&self, body: String) -> BoxFuture<'static, Result<String, SyncError>> {
        let answer = self.0.apply_push("phone", &body).map_err(SyncError::Refused);
        Box::pin(async move { answer })
    }
}

async fn own_client(server: &Arc<MockRegistryServer>, doc: &Arc<Mutex<RegistryDoc>>, socket: bool) -> RegistryClient {
    if socket {
        RegistryClient::connect(&server.url(), doc.clone(), "phone").await.expect("connects")
    } else {
        RegistryClient::connect_via_transport(
            Arc::new(StaticUrl(NO_SOCKET.into())),
            doc.clone(),
            "phone",
            RegistryTuning::default(),
            Arc::new(OwnHttp(server.clone())),
        )
        .await
        .expect("a transport client constructs at once")
    }
}

async fn a_write_refused_inside_a_batch_is_said(socket: bool) {
    let server = Arc::new(MockRegistryServer::start().await);
    server.reject_id("chat-2", "not this device's to write");
    let doc = Arc::new(Mutex::new(RegistryDoc::new("phone")));
    let client = own_client(&server, &doc, socket).await;
    // Subscribed before writing: a refusal nobody listens for is only logged.
    let mut rejections = client.rejections();
    {
        let mut d = doc.lock().unwrap();
        d.upsert_chat(&chat("chat-1", "phone")).unwrap();
        d.upsert_chat(&chat("chat-2", "phone")).unwrap();
    }
    client.nudge();
    let said = next_rejection(&mut rejections).await;
    assert!(!said.whole_batch, "the batch itself was taken");
    assert_eq!(
        said.ops,
        vec![RejectedOp { kind: "chats".into(), id: "chat-2".into(), error: "not this device's to write".into() }]
    );
    // Nothing else changes for a registry of one's own: the batch is
    // answered, and the doc reads as the room has it.
    wait_until(|| doc.lock().unwrap().pending_len() == 0).await;
    assert!(server.row("chats", "chat-1").is_some());
    assert!(server.row("chats", "chat-2").is_none());
    assert!(doc.lock().unwrap().chat("chat-1").unwrap().is_some());
    assert!(doc.lock().unwrap().chat("chat-2").unwrap().is_none());
    client.shutdown().await;
}

#[tokio::test]
async fn a_write_the_room_refuses_is_said_over_the_socket() {
    a_write_refused_inside_a_batch_is_said(true).await;
}

#[tokio::test]
async fn a_write_the_room_refuses_is_said_over_https() {
    a_write_refused_inside_a_batch_is_said(false).await;
}

async fn a_batch_refused_whole_names_its_rows(socket: bool) {
    let server = Arc::new(MockRegistryServer::start().await);
    server.refuse_id("poison");
    let doc = Arc::new(Mutex::new(RegistryDoc::new("phone")));
    let client = own_client(&server, &doc, socket).await;
    let mut rejections = client.rejections();
    doc.lock().unwrap().upsert_chat(&chat("poison", "phone")).unwrap();
    client.nudge();
    let said = next_rejection(&mut rejections).await;
    assert!(said.whole_batch);
    assert_eq!(said.ops.len(), 1);
    assert_eq!((said.ops[0].kind.as_str(), said.ops[0].id.as_str()), ("chats", "poison"));
    assert_eq!(said.ops[0].error, "chats/poison: bad id");
    wait_until(|| doc.lock().unwrap().pending_len() == 0).await;
    client.shutdown().await;
}

#[tokio::test]
async fn a_batch_refused_for_good_names_every_row_it_wrote_over_the_socket() {
    a_batch_refused_whole_names_its_rows(true).await;
}

#[tokio::test]
async fn a_batch_refused_for_good_names_every_row_it_wrote_over_https() {
    a_batch_refused_whole_names_its_rows(false).await;
}

#[tokio::test]
async fn an_ack_that_refuses_nothing_says_nothing() {
    let server = Arc::new(MockRegistryServer::start().await);
    let doc = Arc::new(Mutex::new(RegistryDoc::new("phone")));
    doc.lock().unwrap().upsert_chat(&chat("chat-1", "phone")).unwrap();
    let client = own_client(&server, &doc, true).await;
    let mut rejections = client.rejections();
    client.nudge();
    wait_until(|| doc.lock().unwrap().pending_len() == 0).await;
    assert!(rejections.try_recv().is_err());
    assert_eq!(client.join_refusal(), None);
    client.shutdown().await;
}

// ---- a team's registry, as a member ----

/// The team's room over HTTPS, as the member's login reaches it.
struct MemberHttp {
    server: Arc<MockTeamRegistry>,
    member: &'static str,
}

impl RegistryTransport for MemberHttp {
    fn fetch(&self, _since: u64) -> BoxFuture<'static, Result<String, SyncError>> {
        let answer = self
            .server
            .rows(self.member)
            .map_err(|(status, body)| team_http_error("registry pull", status, &body));
        Box::pin(async move { answer })
    }

    fn push(&self, body: String) -> BoxFuture<'static, Result<String, SyncError>> {
        let answer = self
            .server
            .push(self.member, &body)
            .map_err(|(status, body)| team_http_error("registry push", status, &body));
        Box::pin(async move { answer })
    }
}

/// A team with one machine and two agents: ana may use Research and see
/// Finance; ben was given nothing.
async fn team() -> Arc<MockTeamRegistry> {
    let server = Arc::new(MockTeamRegistry::start().await);
    server.name_member("ana", "Ana Example");
    let mut host = RegistryDoc::new("team-mac");
    host.upsert_device(&device("team-mac")).unwrap();
    host.save_agent(agent("research", "Research", "team-mac")).unwrap();
    host.save_agent(agent("finance", "Finance", "team-mac")).unwrap();
    for batch in host.take_pushable() {
        server.host_push(batch.ops);
    }
    server.grant("research", "ana", Some("use"));
    server.grant("finance", "ana", Some("see"));
    server
}

fn admin_push(server: &MockTeamRegistry, ops: serde_json::Value) -> serde_json::Value {
    let body = json!({ "batch": "offline", "ops": ops }).to_string();
    serde_json::from_str(&server.push("admin", &body).unwrap()).unwrap()
}

fn write(kind: &str, id: &str, at: i64, fields: serde_json::Value) -> serde_json::Value {
    let op = if fields.is_null() { "delete" } else { "upsert" };
    json!({ "kind": kind, "id": id, "op": op, "hlc": wavex_doc::encode_hlc(at, 0, "desk"), "set": fields })
}

fn delete(kind: &str, id: &str, at: i64) -> serde_json::Value {
    json!({ "kind": kind, "id": id, "op": "delete", "hlc": wavex_doc::encode_hlc(at, 0, "desk") })
}

fn machine_push(server: &MockTeamRegistry, device: &str, ops: serde_json::Value) -> serde_json::Value {
    let body = json!({ "batch": "replay", "ops": ops }).to_string();
    serde_json::from_str(&server.machine_push(device, &body).unwrap()).unwrap()
}

#[tokio::test]
async fn runner_replay_of_a_deleted_chat_and_session_keeps_the_original_tombstones() {
    let server = MockTeamRegistry::start().await;
    let device = "tdev-host";
    let rows = [("chats", "kid-chat-2"), ("chats", "kid-chat-1"), ("sessions", "kid-chat-1")];
    let creates = rows.map(|(kind, id)| write(kind, id, 10, json!({ "deviceId": device })));
    let deletes = rows.map(|(kind, id)| delete(kind, id, 20));
    assert_eq!(machine_push(&server, device, json!(creates))["applied"], 3);
    assert_eq!(machine_push(&server, device, json!(deletes))["applied"], 3);
    let gone = server.machine_rows(None);
    let unchanged = json!({ "batch": "replay", "seq": 2, "applied": 0 });
    assert_eq!(machine_push(&server, device, json!(deletes)), unchanged);
    assert_eq!(machine_push(&server, device, json!(creates)), unchanged);
    let later = rows.map(|(kind, id)| delete(kind, id, 30));
    assert_eq!(machine_push(&server, device, json!(later)), unchanged);
    assert_eq!(server.machine_rows(None), gone);
    assert!(server.refused_of(device).is_empty());
}

#[tokio::test]
async fn runner_replay_within_a_batch_only_acknowledges_the_former_hosts_unchanged_writes() {
    let server = MockTeamRegistry::start().await;
    let device = "tdev-host";
    for (index, kind) in ["chats", "sessions", "spaces"].into_iter().enumerate() {
        let create = write(kind, "one", 10, json!({ "deviceId": device }));
        let first = delete(kind, "one", 20);
        let again = delete(kind, "one", 30);
        let mut update = write(kind, "one", 40, json!({ "deviceId": device }));
        update["op"] = json!("update");
        let revive = write(kind, "one", 50, json!({ "deviceId": device }));
        let ack = machine_push(&server, device, json!([create, first, again, create, update, revive]));
        assert_eq!(ack["rejected"], json!([
            { "kind": kind, "id": "one", "error": "a runner cannot revive a deleted row" }
        ]));
        assert_eq!(ack["applied"], 2);
        let gone = server.row(kind, "one").unwrap();
        assert!(gone.deleted && gone.fields.is_empty() && gone.clocks.is_empty());
        assert_eq!(gone.del_hlc.as_deref(), first["hlc"].as_str());
        assert_eq!(gone.seq, index as u64 + 1);
        assert_eq!(server.seq(), gone.seq);
    }
}

#[tokio::test]
async fn runner_replay_refuses_unknown_hosts_other_hosts_and_unhosted_kinds() {
    let server = MockTeamRegistry::start().await;
    let device = "tdev-host";
    let setup = json!([
        write("chats", "one", 10, json!({ "deviceId": device })),
        write("sessions", "one", 10, json!({ "deviceId": "tdev-other" })),
        write("devices", "one", 10, json!({ "deviceId": device })),
        delete("chats", "one", 20),
        delete("sessions", "one", 20),
        delete("spaces", "one", 20),
        delete("devices", "one", 20)
    ]);
    assert_eq!(server.host_push(serde_json::from_value(setup).unwrap()), 7);
    let gone = server.machine_rows(None);
    let ops = ["sessions", "spaces", "devices"].map(|kind| delete(kind, "one", 30));
    let ack = machine_push(&server, device, json!(ops));
    assert_eq!(ack["rejected"], json!([
        { "kind": "sessions", "id": "one", "error": "no row of this runner's to delete" },
        { "kind": "spaces", "id": "one", "error": "no row of this runner's to delete" },
        { "kind": "devices", "id": "one", "error": "not this runner's device row" }
    ]));
    let old = write("sessions", "one", 10, json!({ "deviceId": device }));
    let missing = delete("chats", "missing", 30);
    let refused = machine_push(&server, device, json!([old, missing]));
    assert_eq!(refused["rejected"], json!([
        { "kind": "sessions", "id": "one", "error": "a runner cannot revive a deleted row" },
        { "kind": "chats", "id": "missing", "error": "no row of this runner's to delete" }
    ]));
    let own = delete("chats", "one", 30);
    assert_eq!(machine_push(&server, device, json!([own])), json!({ "batch": "replay", "seq": 1, "applied": 0 }));
    assert_eq!(server.machine_rows(None), gone);
}

#[tokio::test]
async fn offline_agent_deletion_survives_replay_and_refuses_a_replacement_within_the_batch() {
    let server = MockTeamRegistry::start().await;
    server.set_admin("admin", true);
    server.keep_device("tdev-old");
    let create = write("agents", "lab", 10, json!({ "id": "lab", "homeDeviceId": "tdev-old" }));
    let grant = write("agentGrants", "lab.ana", 11, json!({ "level": "manage" }));
    let stale = write("agents", "lab", 9, json!(null));
    assert_eq!(admin_push(&server, json!([create, stale, grant]))["applied"], 2);
    assert!(!server.row("agents", "lab").unwrap().deleted);

    let delete = write("agents", "lab", 20, json!(null));
    let replace = write("agents", "lab", 30, json!({ "name": "Replacement" }));
    let renew = write("agentGrants", "lab.ana", 31, json!({ "level": "manage" }));
    let other = write("agents", "other", 32, json!({ "id": "other" }));
    let ack = admin_push(&server, json!([delete, replace, renew, other]));
    assert_eq!(ack["applied"], 2);
    assert_eq!(ack["rejected"], json!([
        { "kind": "agents", "id": "lab", "error": "this team agent was deleted" },
        { "kind": "agentGrants", "id": "lab.ana", "error": "this team agent was deleted" }
    ]));
    server.unkeep_device("tdev-old");
    let again = write("agents", "lab", 40, json!(null));
    assert_eq!(admin_push(&server, json!([create, grant, delete, again])),
        json!({ "batch": "offline", "seq": 2, "applied": 0 }));
    let state: serde_json::Value = serde_json::from_str(&server.machine_rows(Some(1))).unwrap();
    let rows = state["rows"].as_array().unwrap();
    let gone = rows.iter().find(|row| row["id"] == "lab").unwrap();
    assert_eq!(gone["deleted"], true);
    assert_eq!(gone["delHlc"], delete["hlc"]);
    assert_eq!(gone["fields"], json!({}));
    assert_eq!(gone["clocks"], json!({}));
    assert!(rows.iter().all(|row| row["kind"] != "agentGrants"));
    let revoke = write("agentGrants", "lab.ana", 41, json!(null));
    assert_eq!(admin_push(&server, json!([revoke]))["applied"], 1);
    assert_eq!(admin_push(&server, json!([replace]))["rejected"][0]["kind"], "agents");
}

#[tokio::test]
async fn offline_agent_id_is_bound_to_its_row_for_admins_and_managers() {
    let server = team().await;
    server.set_admin("admin", true);
    server.grant("research", "ana", Some("manage"));
    for actor in ["admin", "ana"] {
        let mut op = write("agents", "research", 1, json!({ "id": "finance" }));
        op["op"] = json!("update");
        let body = json!({ "batch": "wrong-id", "ops": [op] }).to_string();
        let ack: serde_json::Value = serde_json::from_str(&server.push(actor, &body).unwrap()).unwrap();
        assert_eq!(ack["rejected"][0]["error"], "an agent's id is its row's");
    }
}

#[tokio::test]
async fn offline_agent_grants_need_a_fresh_write_and_a_surviving_agent() {
    let server = MockTeamRegistry::start().await;
    server.set_admin("admin", true);
    let agent = write("agents", "lab", 1, json!({ "id": "lab" }));
    let grant = |at| write("agentGrants", "lab.everyone", at, json!({ "level": "use" }));
    let revoke = write("agentGrants", "lab.everyone", 3, json!(null));
    assert_eq!(admin_push(&server, json!([agent, grant(2), revoke]))["applied"], 3);
    let gone = server.row("agentGrants", "lab.everyone").unwrap();
    assert!(gone.deleted && gone.fields.is_empty() && gone.clocks.is_empty());
    assert_eq!(admin_push(&server, json!([grant(2)])), json!({ "batch": "offline", "seq": 1, "applied": 0 }));
    assert_eq!(admin_push(&server, json!([grant(4)]))["applied"], 1);
    assert_eq!(server.all("agentGrants")[0].fields["level"], "use");
    let remove = write("agents", "lab", 5, json!(null));
    assert_eq!(admin_push(&server, json!([remove]))["applied"], 1);
    let late = admin_push(&server, json!([grant(4), grant(6)]));
    assert_eq!(late["applied"], 0);
    assert_eq!(late["rejected"].as_array().unwrap().len(), 1);
}

/// What one of the team's machines writes: `chat`, as its own doc makes it.
fn host_chat(server: &MockTeamRegistry, chat: &Chat) {
    let mut host = RegistryDoc::new("team-mac");
    host.upsert_chat(chat).unwrap();
    for batch in host.take_pushable() {
        server.host_push(batch.ops);
    }
}

async fn member(server: &Arc<MockTeamRegistry>, who: &'static str, socket: bool) -> GuestRegistry {
    let doc = Arc::new(Mutex::new(RegistryDoc::guest("phone", who)));
    member_with(server, who, socket, doc).await
}

async fn member_with(
    server: &Arc<MockTeamRegistry>,
    who: &'static str,
    socket: bool,
    doc: Arc<Mutex<RegistryDoc>>,
) -> GuestRegistry {
    let url = if socket { server.ws_url(who) } else { NO_SOCKET.to_owned() };
    GuestRegistry::connect(
        Arc::new(StaticUrl(url)),
        doc,
        "phone",
        RegistryTuning { refused_recheck: Duration::from_millis(400), ..RegistryTuning::default() },
        Arc::new(MemberHttp { server: server.clone(), member: who }),
    )
    .await
    .expect("a member's sync constructs at once")
}

fn agents(registry: &GuestRegistry) -> Vec<String> {
    registry.doc().lock().unwrap().read_agents().into_iter().map(|a| a.id).collect()
}

fn chats(registry: &GuestRegistry) -> Vec<String> {
    registry.doc().lock().unwrap().read_chats().unwrap().into_iter().map(|c| c.id).collect()
}

#[tokio::test]
async fn only_a_members_view_syncs_a_teams_registry() {
    let server = team().await;
    let own = Arc::new(Mutex::new(RegistryDoc::new("phone")));
    let refused = GuestRegistry::connect(
        Arc::new(StaticUrl(server.ws_url("ana"))),
        own,
        "phone",
        RegistryTuning::default(),
        Arc::new(MemberHttp { server: server.clone(), member: "ana" }),
    )
    .await;
    assert!(matches!(refused, Err(SyncError::Protocol(_))));
}

async fn a_member_reads_what_the_room_sends_them(socket: bool) {
    let server = team().await;
    let registry = member(&server, "ana", socket).await;
    wait_until(|| agents(&registry).len() == 2).await;
    {
        let doc = registry.doc().lock().unwrap();
        let research = doc.read_agents().into_iter().find(|a| a.id == "research").unwrap();
        // How it is told to work stays with its keepers. Which accounts
        // it may read is told to everyone who sees it: theirs are asked for.
        assert_eq!(research.instructions, "");
        assert_eq!(research.allowed_integrations, Some(vec!["github".to_owned()]));
        assert_eq!(research.allowed_servers, None);
        assert_eq!(research.role.as_deref(), Some("Reads the sources"));
        assert_eq!(doc.member_level("research", "ana"), Some(wavex_proto::GrantLevel::Use));
        assert_eq!(doc.member_level("finance", "ana"), Some(wavex_proto::GrantLevel::See));
        assert_eq!(doc.read_devices().unwrap().len(), 1);
        assert_eq!(doc.pending_len(), 0);
    }
    assert_eq!(registry.access(), GuestAccess::Member);
    assert!(server.sent_by("ana").is_empty(), "reading sends nothing up");

    // Someone with nothing granted reads an empty team.
    let nobody = member(&server, "ben", socket).await;
    wait_until(|| nobody.client().stats().synced).await;
    assert!(agents(&nobody).is_empty());
    assert_eq!(nobody.access(), GuestAccess::Member);
    nobody.shutdown().await;
    registry.shutdown().await;
}

#[tokio::test]
async fn a_member_reads_what_the_room_sends_them_over_the_socket() {
    a_member_reads_what_the_room_sends_them(true).await;
}

#[tokio::test]
async fn a_member_reads_what_the_room_sends_them_over_https() {
    a_member_reads_what_the_room_sends_them(false).await;
}

#[tokio::test]
async fn a_full_state_replaces_what_a_member_held_and_sends_nothing_back() {
    let server = team().await;
    // What this phone kept from before: an agent since taken from her, and
    // a chat with it.
    let kept = Arc::new(Mutex::new(RegistryDoc::guest("phone", "ana")));
    {
        let rows = vec![
            row("devices", "team-mac", json!({"id": "team-mac", "name": "Team Mac", "platform": "macos"})),
            row("agents", "legal", json!({"id": "legal", "name": "Legal", "homeDeviceId": "team-mac"})),
            row("agentGrants", "legal.ana", json!({"level": "use"})),
            row("chats", "old-chat", json!({"id": "old-chat", "deviceId": "team-mac", "agentId": "legal", "memberId": "ana", "createdAt": 1_000})),
        ];
        let mut doc = kept.lock().unwrap();
        doc.apply_state(3, true, 0, rows);
        assert_eq!(doc.read_agents().len(), 1);
        assert_eq!(doc.read_chats().unwrap().len(), 1);
    }
    let registry = member_with(&server, "ana", false, kept).await;
    wait_until(|| agents(&registry).len() == 2).await;
    assert!(!agents(&registry).contains(&"legal".to_owned()));
    assert!(chats(&registry).is_empty());
    assert_eq!(registry.doc().lock().unwrap().pending_len(), 0);
    assert!(server.sent_by("ana").is_empty(), "an owner's doc would have sent the rows back");
    assert!(server.row("agents", "legal").is_none());
    assert!(server.row("chats", "old-chat").is_none());
    registry.shutdown().await;
}

#[tokio::test]
async fn a_right_taken_from_a_member_takes_the_agent_and_its_chats_from_their_view() {
    let server = team().await;
    let registry = member(&server, "ana", true).await;
    wait_until(|| agents(&registry).len() == 2).await;
    registry
        .write("chats", "ana-1", PATIENCE, |doc| doc.start_member_chat("ana-1", "research", Some("Kickoff"), ts(9_000)))
        .await
        .expect("she may use the agent");
    // The team's machine starts a chat from hers.
    let mut started = chat("ana-1-sources", "team-mac");
    started.parent_chat_id = Some("ana-1".into());
    started.agent_id = Some("research".into());
    host_chat(&server, &started);
    wait_until(|| chats(&registry).len() == 2).await;

    server.grant("research", "ana", Some("see"));
    // Seeing it is not using it: she keeps the agent and the chats she had.
    wait_until(|| {
        registry.doc().lock().unwrap().member_level("research", "ana") == Some(wavex_proto::GrantLevel::See)
    })
    .await;
    assert_eq!(chats(&registry).len(), 2);

    server.grant("research", "ana", None);
    wait_until(|| agents(&registry) == vec!["finance".to_owned()]).await;
    // The chats are still hers at the room; what she reads of them is what
    // the room sends, and that is theirs to decide.
    assert_eq!(registry.doc().lock().unwrap().pending_len(), 0);
    assert_eq!(registry.access(), GuestAccess::Member);
    assert_eq!(server.sent_by("ana").len(), 1, "nothing but her one chat ever went up");
    registry.shutdown().await;
}

#[tokio::test]
async fn nothing_a_member_may_not_write_goes_up() {
    let server = team().await;
    let registry = member(&server, "ana", true).await;
    wait_until(|| agents(&registry).len() == 2).await;

    registry
        .write("chats", "ana-1", PATIENCE, |doc| doc.start_member_chat("ana-1", "research", Some("Kickoff"), ts(9_000)))
        .await
        .expect("she may use the agent");
    // The room says whose it is and what she is called; she said neither.
    let row = server.row("chats", "ana-1").expect("the chat is the room's now");
    assert_eq!(row.fields.get("memberId"), Some(&json!("ana")));
    assert_eq!(row.fields.get("memberName"), Some(&json!("Ana Example")));
    assert_eq!(row.fields.get("deviceId"), Some(&json!("team-mac")));
    assert!(!row.fields.contains_key("cwd"));
    {
        let doc = registry.doc().lock().unwrap();
        assert_eq!(doc.chat("ana-1").unwrap().unwrap().member_id.as_deref(), Some("ana"));
        assert_eq!(doc.chat_member_name("ana-1").as_deref(), Some("Ana Example"));
    }

    // Her own chat is hers to rename, put away and mark as read.
    registry.write("chats", "ana-1", PATIENCE, |doc| doc.rename_chat("ana-1", "Kickoff, again")).await.unwrap();
    registry.write("chats", "ana-1", PATIENCE, |doc| doc.set_chat_archived("ana-1", true)).await.unwrap();
    registry.write_queued(|doc| doc.set_chat_seen("ana-1", ts(9_500))).unwrap();
    wait_until(|| server.row("chats", "ana-1").unwrap().fields.get("lastSeenAt") == Some(&json!(9_500))).await;
    let row = server.row("chats", "ana-1").unwrap();
    assert_eq!(row.fields.get("title"), Some(&json!("Kickoff, again")));
    assert_eq!(row.fields.get("archived"), Some(&json!(true)));

    // What is the host's, the agent's or an admin's to say is refused here,
    // by name, and never queued.
    let before = server.sent_by("ana").len();
    let cwd = registry.write("chats", "ana-1", PATIENCE, |doc| doc.set_chat_cwd("ana-1", "/etc")).await;
    assert_eq!(cwd, Err(GuestWriteError::Refused(GuestRefusal::ChatField("cwd".into()))));
    let seen_only = registry
        .write("chats", "ana-2", PATIENCE, |doc| doc.start_member_chat("ana-2", "finance", None, ts(9_600)))
        .await;
    assert_eq!(seen_only, Err(GuestWriteError::Refused(GuestRefusal::NotGranted)));
    let device_row = registry.write("devices", "phone", PATIENCE, |doc| doc.upsert_device(&device("phone"))).await;
    assert_eq!(device_row, Err(GuestWriteError::Refused(GuestRefusal::Kind("devices".into()))));
    assert_eq!(registry.doc().lock().unwrap().pending_len(), 0);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let sent = server.sent_by("ana");
    assert_eq!(sent.len(), before);
    let allowed = ["id", "agentId", "deviceId", "createdAt", "title", "archived", "lastSeenAt", "sleepUntil", "sleptAt", "sleepWokeAt"];
    for op in &sent {
        assert_eq!(op.kind, "chats");
        for key in op.set.iter().flatten().map(|(key, _)| key.as_str()) {
            assert!(allowed.contains(&key), "a member sent {key}");
        }
    }
    assert!(server.row("devices", "phone").is_none());
    registry.shutdown().await;
}

#[tokio::test]
async fn a_chat_started_from_a_members_is_marked_as_read_and_no_more() {
    let server = team().await;
    let registry = member(&server, "ana", true).await;
    wait_until(|| agents(&registry).len() == 2).await;
    registry
        .write("chats", "ana-1", PATIENCE, |doc| doc.start_member_chat("ana-1", "research", Some("Kickoff"), ts(9_000)))
        .await
        .unwrap();
    let mut started = chat("ana-1-sources", "team-mac");
    started.parent_chat_id = Some("ana-1".into());
    started.agent_id = Some("research".into());
    started.title = Some("Sources".into());
    host_chat(&server, &started);
    wait_until(|| chats(&registry).len() == 2).await;
    {
        let doc = registry.doc().lock().unwrap();
        let read = doc.chat("ana-1-sources").unwrap().unwrap();
        assert_eq!(read.member_id.as_deref(), Some("ana"));
        assert_eq!((read.cwd, read.harness_session_id), (None, None), "the host's folder and session stay there");
        assert_eq!(doc.chat_member_name("ana-1-sources").as_deref(), Some("Ana Example"));
    }
    assert_eq!(server.row("chats", "ana-1-sources").unwrap().fields.get("cwd"), Some(&json!("/srv/team")));

    registry
        .write("chats", "ana-1-sources", PATIENCE, |doc| doc.set_chat_seen("ana-1-sources", ts(9_900)))
        .await
        .expect("how far she has read it is hers to say");
    assert_eq!(server.row("chats", "ana-1-sources").unwrap().fields.get("lastSeenAt"), Some(&json!(9_900)));

    let renamed = registry.write("chats", "ana-1-sources", PATIENCE, |doc| doc.rename_chat("ana-1-sources", "mine")).await;
    assert_eq!(renamed, Err(GuestWriteError::Refused(GuestRefusal::StartedChat)));
    let deleted = registry.write("chats", "ana-1-sources", PATIENCE, |doc| doc.delete_chat("ana-1-sources")).await;
    assert_eq!(deleted, Err(GuestWriteError::Refused(GuestRefusal::StartedChat)));
    assert_eq!(server.row("chats", "ana-1-sources").unwrap().fields.get("title"), Some(&json!("Sources")));
    registry.shutdown().await;
}

#[tokio::test]
async fn the_rooms_refusal_of_a_members_write_is_named_and_the_doc_reads_as_the_room_has_it() {
    let server = team().await;
    let registry = member(&server, "ana", true).await;
    wait_until(|| agents(&registry).len() == 2).await;
    // The right is taken while word of it is still on its way to her.
    server.hold_news(true);
    server.grant("research", "ana", Some("see"));
    let refused = registry
        .write("chats", "ana-1", PATIENCE, |doc| doc.start_member_chat("ana-1", "research", Some("Kickoff"), ts(9_000)))
        .await;
    assert_eq!(
        refused,
        Err(GuestWriteError::Rejected(RejectedOp {
            kind: "chats".into(),
            id: "ana-1".into(),
            error: "this member was not given that agent to use".into(),
        }))
    );
    // The chat she saw for a moment is gone again: it was only ever queued.
    assert!(chats(&registry).is_empty());
    assert_eq!(registry.doc().lock().unwrap().pending_len(), 0);
    assert!(server.row("chats", "ana-1").is_none());
    assert!(registry.client().stats().rejected >= 1);

    server.hold_news(false);
    wait_until(|| {
        registry.doc().lock().unwrap().member_level("research", "ana") == Some(wavex_proto::GrantLevel::See)
    })
    .await;
    // Now her own doc refuses it, before anything is sent.
    let before = server.sent_by("ana").len();
    let refused = registry
        .write("chats", "ana-1", PATIENCE, |doc| doc.start_member_chat("ana-1", "research", None, ts(9_100)))
        .await;
    assert_eq!(refused, Err(GuestWriteError::Refused(GuestRefusal::NotGranted)));
    assert_eq!(server.sent_by("ana").len(), before);
    registry.shutdown().await;
}

#[tokio::test]
async fn the_rooms_refusal_of_a_members_write_is_said_over_https() {
    let server = team().await;
    let registry = member(&server, "ana", false).await;
    wait_until(|| agents(&registry).len() == 2).await;
    let mut rejections = registry.client().rejections();
    {
        // Held across both, so no pull lands between them.
        let mut doc = registry.doc().lock().unwrap();
        server.grant("research", "ana", Some("see"));
        doc.start_member_chat("ana-1", "research", Some("Kickoff"), ts(9_000)).unwrap();
    }
    let said = next_rejection(&mut rejections).await;
    assert!(!said.whole_batch);
    assert_eq!(said.ops.len(), 1);
    assert_eq!((said.ops[0].kind.as_str(), said.ops[0].id.as_str()), ("chats", "ana-1"));
    assert!(
        ["this member was not given that agent to use", "a team chat is with one of the team's agents"]
            .contains(&said.ops[0].error.as_str()),
        "{}",
        said.ops[0].error
    );
    wait_until(|| registry.doc().lock().unwrap().pending_len() == 0).await;
    assert!(chats(&registry).is_empty());
    assert!(server.row("chats", "ana-1").is_none());
    registry.shutdown().await;
}

#[tokio::test]
async fn a_write_the_room_never_answers_is_taken_back() {
    let server = team().await;
    let registry = member(&server, "ana", true).await;
    wait_until(|| agents(&registry).len() == 2).await;
    server.set_silent(true);
    let unanswered = registry
        .write("chats", "ana-1", Duration::from_millis(400), |doc| {
            doc.start_member_chat("ana-1", "research", Some("Kickoff"), ts(9_000))
        })
        .await;
    assert_eq!(unanswered, Err(GuestWriteError::Unanswered));
    assert_eq!(registry.doc().lock().unwrap().pending_len(), 0);
    assert!(chats(&registry).is_empty(), "the doc reads as the room last had it");
    server.set_silent(false);
    // And nothing of it is sent later in her name.
    registry
        .write("chats", "ana-2", PATIENCE, |doc| doc.start_member_chat("ana-2", "research", None, ts(9_100)))
        .await
        .unwrap();
    assert!(server.row("chats", "ana-1").is_none());
    assert!(server.row("chats", "ana-2").is_some());
    registry.shutdown().await;
}

async fn a_member_closed_out_reads_nothing_more(socket: bool) {
    let server = team().await;
    let registry = member(&server, "ana", socket).await;
    wait_until(|| agents(&registry).len() == 2).await;
    if socket {
        registry
            .write("chats", "ana-1", PATIENCE, |doc| doc.start_member_chat("ana-1", "research", None, ts(9_000)))
            .await
            .unwrap();
    } else {
        // Queued when the room closes her out: nothing it will ever take.
        registry.write_queued(|doc| doc.start_member_chat("ana-1", "research", None, ts(9_000))).unwrap();
    }
    let mut rejections = registry.client().rejections();
    server.drop_member("ana");
    wait_until(|| registry.access() == GuestAccess::Refused(LEFT_TEAM.into())).await;
    wait_until(|| agents(&registry).is_empty() && chats(&registry).is_empty()).await;
    wait_until(|| registry.doc().lock().unwrap().pending_len() == 0).await;
    assert!(registry.doc().lock().unwrap().read_agent_grants().is_empty());
    if !socket && server.row("chats", "ana-1").is_none() {
        let said = next_rejection(&mut rejections).await;
        assert!(said.whole_batch);
        assert_eq!((said.ops[0].id.as_str(), said.ops[0].error.as_str()), ("ana-1", LEFT_TEAM));
    }
    // A write now is answered at once, without asking the room again.
    let before = server.sent_by("ana").len();
    let closed = registry
        .write("chats", "ana-9", PATIENCE, |doc| doc.start_member_chat("ana-9", "research", None, ts(9_900)))
        .await;
    assert_eq!(closed, Err(GuestWriteError::Closed(LEFT_TEAM.into())));
    assert_eq!(server.sent_by("ana").len(), before);

    // Let in again, she reads the team again, without a restart.
    server.readmit_member("ana");
    wait_until(|| registry.access() == GuestAccess::Member).await;
    wait_until(|| agents(&registry).len() == 2).await;
    registry.shutdown().await;
}

#[tokio::test]
async fn team_boundary_a_refused_push_clears_the_view_even_when_the_pull_fails() {
    closed_guest(true).await;
}

#[tokio::test]
async fn team_boundary_a_refused_pull_discards_writes_after_an_unanswered_push() {
    closed_guest(false).await;
}

async fn closed_guest(refuse_push: bool) {
    struct Closed(bool);
    impl RegistryTransport for Closed {
        fn fetch(&self, _: u64) -> BoxFuture<'static, Result<String, SyncError>> {
            let refused = !self.0;
            Box::pin(async move { Err(if refused { SyncError::JoinRefused(LEFT_TEAM.into()) } else { SyncError::Protocol("unavailable".into()) }) })
        }

        fn push(&self, _: String) -> BoxFuture<'static, Result<String, SyncError>> {
            let refused = self.0;
            Box::pin(async move { Err(if refused { SyncError::JoinRefused(LEFT_TEAM.into()) } else { SyncError::Protocol("unavailable".into()) }) })
        }
    }

    let server = team().await;
    let state: serde_json::Value = serde_json::from_str(&server.rows("ana").unwrap()).unwrap();
    let mut guest = RegistryDoc::guest("phone", "ana");
    guest.apply_state(1, true, 0, serde_json::from_value(state["rows"].clone()).unwrap());
    guest.start_member_chat("offline", "research", None, ts(9_000)).unwrap();
    let registry = GuestRegistry::connect(
        Arc::new(StaticUrl(NO_SOCKET.into())), Arc::new(Mutex::new(guest)), "phone",
        RegistryTuning::default(), Arc::new(Closed(refuse_push)),
    ).await.unwrap();
    wait_until(|| registry.access() == GuestAccess::Refused(LEFT_TEAM.into())).await;
    assert_eq!(registry.doc().lock().unwrap().pending_len(), 0);
    assert!(agents(&registry).is_empty());
    registry.shutdown().await;
}

#[tokio::test]
async fn team_boundary_a_closed_guest_cannot_queue_a_write() {
    let server = team().await;
    let registry = member(&server, "ana", false).await;
    wait_until(|| agents(&registry).len() == 2).await;
    server.drop_member("ana");
    wait_until(|| registry.access() == GuestAccess::Refused(LEFT_TEAM.into())).await;
    let queued = registry.write_queued(|doc| doc.start_member_chat("after", "research", None, ts(9_000)));
    assert_eq!(queued, Err(GuestWriteError::Closed(LEFT_TEAM.into())));
    assert_eq!(registry.doc().lock().unwrap().pending_len(), 0);
    registry.shutdown().await;
}

#[tokio::test]
async fn a_member_closed_out_reads_nothing_more_over_the_socket() {
    a_member_closed_out_reads_nothing_more(true).await;
}

#[tokio::test]
async fn a_member_closed_out_reads_nothing_more_over_https() {
    a_member_closed_out_reads_nothing_more(false).await;
}

/// Let in again, a member whose engine asks for the team again now (the
/// person refreshed) isn't left to wait out the pause that follows the
/// room's refusal.
#[tokio::test]
async fn a_member_let_in_again_reads_the_team_at_once_when_asked_to() {
    let server = team().await;
    let doc = Arc::new(Mutex::new(RegistryDoc::guest("phone", "ana")));
    let registry = GuestRegistry::connect(
        Arc::new(StaticUrl(server.ws_url("ana"))),
        doc,
        "phone",
        RegistryTuning { refused_recheck: Duration::from_secs(300), ..RegistryTuning::default() },
        Arc::new(MemberHttp { server: server.clone(), member: "ana" }),
    )
    .await
    .expect("a member's sync constructs at once");
    wait_until(|| agents(&registry).len() == 2).await;
    server.drop_member("ana");
    wait_until(|| registry.access() == GuestAccess::Refused(LEFT_TEAM.into())).await;
    // Now waiting out the pause after the refusal.
    tokio::time::sleep(Duration::from_secs(1)).await;
    server.readmit_member("ana");
    registry.client().redial();
    wait_until(|| registry.access() == GuestAccess::Member).await;
    wait_until(|| agents(&registry).len() == 2).await;
    registry.shutdown().await;
}
