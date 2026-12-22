//! A member's engine against the test edge: what the team shows by right,
//! a chat's life, refusals, being closed out, an admin's changes, consents,
//! and that the team's registry and the person's own never mix.

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde_json::json;
use wavex_doc::RegistryDoc;
use wavex_proto::team::GrantLevel;
use wavex_proto::{Agent, AgentPlace, Chat, Device, TeamAccess, TeamRole};
use wavex_sync::registry::mock_team::LEFT_TEAM;

use super::test_edge::{NOT_ADMIN, TestEdge};
use super::{Pace, TeamError, TeamMember, TeamMemberConfig, registry_file};

pub(crate) const ORG: &str = "org-1";
pub(crate) const ME: &str = "user-1";
const DESK: &str = "desk-1";
/// The team's own machine.
pub(crate) const HOST: &str = "tdev-1";
pub(crate) const RESEARCH: &str = "research";
const FINANCE: &str = "finance";
const HIDDEN: &str = "payroll";

pub(crate) async fn until(what: &str, mut ready: impl FnMut() -> bool) {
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
        capabilities: vec![wavex_proto::capabilities::TEAM_AGENTS_V1.to_string()],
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

fn started_chat(id: &str, parent: &str) -> Chat {
    Chat {
        id: id.into(),
        device_id: HOST.into(),
        title: Some("Looking things up".into()),
        archived: false,
        cwd: Some("/srv/work".into()),
        branch: None,
        checkout_id: None,
        source_context: None,
        config: None,
        last_message_preview: None,
        last_message_at: None,
        created_at: Utc::now(),
        harness_session_id: Some("sess-1".into()),
        harness_session_cwd: Some("/srv/work".into()),
        harness_session_harness: Some("codex".into()),
        parent_chat_id: Some(parent.into()),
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

#[test]
fn team_boundary_a_foreign_stamp_breaks_the_members_thread() {
    let mut root = started_chat("mine", "");
    root.parent_chat_id = None;
    root.agent_id = Some(RESEARCH.into());
    root.member_id = Some(ME.into());
    let mut other = started_chat("other", "mine");
    other.member_id = Some("user-2".into());
    let rows = [root, other, started_chat("grandchild", "other"), started_chat("new", "mine")];
    let threads = super::threads(&rows, ME);
    assert_eq!(threads.get("new").map(String::as_str), Some("mine"));
    assert!(!threads.contains_key("other") && !threads.contains_key("grandchild"));
}

/// What the team's machine writes, as its own doc makes it.
pub(crate) fn host_write(edge: &TestEdge, write: impl FnOnce(&mut RegistryDoc)) {
    let mut host = RegistryDoc::new(HOST);
    write(&mut host);
    for batch in host.take_pushable() {
        edge.team.host_push(batch.ops);
    }
}

/// A team with one machine and three agents: the person may use Research,
/// see Finance, and was told nothing of Payroll.
pub(crate) fn seed(edge: &TestEdge) {
    edge.team.name_member(ME, "Robin Vale");
    host_write(edge, |host| {
        host.upsert_device(&device(HOST)).unwrap();
        host.save_agent(agent(RESEARCH, "Research")).unwrap();
        host.save_agent(agent(FINANCE, "Finance")).unwrap();
        host.save_agent(agent(HIDDEN, "Payroll")).unwrap();
    });
    edge.team.grant(RESEARCH, ME, Some("use"));
    edge.team.grant(FINANCE, ME, Some("see"));
}

pub(crate) fn quick() -> Pace {
    Pace {
        empty_recheck: Duration::from_millis(150),
        join_retry: Duration::from_millis(100),
        write_patience: Duration::from_secs(5),
        save_debounce: Duration::from_millis(30),
        shown_wait: Duration::from_millis(1500),
    }
}

pub(crate) fn member_with(edge: &Arc<TestEdge>, root: Option<&std::path::Path>, pace: Pace) -> TeamMember {
    let member = TeamMember::open(
        TeamMemberConfig {
            org_id: ORG.into(),
            member_id: ME.into(),
            device_id: DESK.into(),
            store_root: root.map(std::path::Path::to_path_buf),
            pace,
        },
        edge.clone(),
    );
    member.start();
    member
}

pub(crate) async fn joined(edge: &Arc<TestEdge>, root: Option<&std::path::Path>) -> TeamMember {
    let member = member_with(edge, root, quick());
    until("the team's agents", || member.state().synced && member.state().agents.len() == 2).await;
    member
}

/// A field of a row at the edge, where it is there and says something.
fn field(edge: &TestEdge, kind: &str, id: &str, key: &str) -> Option<serde_json::Value> {
    edge.team.row(kind, id).filter(|row| !row.deleted).and_then(|row| row.fields.get(key).cloned()).filter(|value| !value.is_null())
}

fn live(edge: &TestEdge, kind: &str, id: &str) -> bool {
    edge.team.row(kind, id).is_some_and(|row| !row.deleted)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_sees_the_teams_agents_by_what_they_were_granted() {
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    let member = joined(&edge, None).await;
    let team = member.state();
    assert_eq!((team.org_id.as_str(), team.member_id.as_str()), (ORG, ME));
    assert_eq!((team.access.clone(), team.role), (TeamAccess::Member, TeamRole::Member));

    let research = team.agent(RESEARCH).expect("the agent they may use");
    assert_eq!((research.right, research.can_chat, research.can_manage), (Some(GrantLevel::Use), true, false));
    let finance = team.agent(FINANCE).expect("the agent they may see");
    assert_eq!((finance.right, finance.can_chat, finance.can_manage), (Some(GrantLevel::See), false, false));
    assert!(team.agent(HIDDEN).is_none(), "an agent they were granted nothing on is not theirs to know");

    // How an agent is told to work is its keepers'. Which accounts it may
    // read is told to everyone who sees it: they are the ones it asks.
    assert_eq!(research.agent.instructions, "");
    assert_eq!(research.agent.allowed_integrations, Some(vec!["github".to_owned()]));
    assert!(research.integrations_known && finance.integrations_known && !research.can_call);
    // No yes yet: every app it may read is still theirs to allow, and of
    // an agent they may only see none is.
    assert_eq!((research.consented_apps.len(), research.unconsented_apps.clone()), (0, vec!["github".to_owned()]));
    assert!(finance.consented_apps.is_empty() && finance.unconsented_apps.is_empty());
    // The machine the agents run on is shown; an admin's list of devices is not.
    assert_eq!(team.devices.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), vec![HOST]);
    assert!(team.device_records.is_empty());
    // An organization listed by its id has no name to show; one that is
    // named, or renamed, shows by it once the person's sign-in is asked again.
    until("the sign-in asked for the organization", || edge.called("GET /auth/orgs") > 0).await;
    assert_eq!(member.state().org_name, None);
    edge.name_org(Some("Acme Research"));
    member.refresh();
    until("the organization's name", || member.state().org_name.as_deref() == Some("Acme Research")).await;

    // A right given later shows, and one taken back hides the agent again.
    edge.team.grant(HIDDEN, "everyone", Some("see"));
    until("the agent granted to everyone", || member.state().agent(HIDDEN).is_some()).await;
    edge.team.grant(FINANCE, ME, None);
    until("the agent taken back", || member.state().agent(FINANCE).is_none()).await;
    assert!(member.state().revision > team.revision);
    member.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_team_that_granted_nothing_holds_no_socket_and_is_asked_again() {
    let edge = TestEdge::start(ORG, ME).await;
    host_write(&edge, |host| {
        host.upsert_device(&device(HOST)).unwrap();
        host.save_agent(agent(RESEARCH, "Research")).unwrap();
    });
    let member = member_with(&edge, None, quick());
    until("the team's first word", || member.state().synced).await;
    let team = member.state();
    assert_eq!(team.access, TeamAccess::Member);
    assert!(team.agents.is_empty() && team.devices.is_empty());
    assert!(matches!(member.start_chat(RESEARCH, None).await, Err(TeamError::NotFound(_))));
    // Asked again over HTTPS; once something is granted the room is joined.
    edge.team.grant(RESEARCH, ME, Some("use"));
    until("the agent granted meanwhile", || member.state().agent(RESEARCH).is_some()).await;
    let chat = member.start_chat(RESEARCH, Some("First")).await.unwrap();
    assert!(member.shows(&chat));
    member.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chat_with_a_teams_agent_is_started_named_put_away_and_read() {
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    let member = joined(&edge, None).await;

    let chat = member.start_chat(RESEARCH, Some("  Kickoff ")).await.unwrap();
    // The team took it: on the agent's machine, the member's by the room's word.
    assert_eq!(field(&edge, "chats", &chat, "agentId"), Some(json!(RESEARCH)));
    assert_eq!(field(&edge, "chats", &chat, "deviceId"), Some(json!(HOST)));
    assert_eq!(field(&edge, "chats", &chat, "memberId"), Some(json!(ME)));
    assert_eq!(field(&edge, "chats", &chat, "title"), Some(json!("Kickoff")));
    until("the room's word on whose chat it is", || {
        member.state().chat(&chat).is_some_and(|c| c.member_name.as_deref() == Some("Robin Vale"))
    })
    .await;
    let shown = member.state().chat(&chat).cloned().unwrap();
    assert_eq!((shown.thread_id.as_str(), shown.read_only), (chat.as_str(), false));
    assert_eq!(shown.chat.member_id.as_deref(), Some(ME));
    assert_eq!((shown.chat.cwd.clone(), shown.chat.config.clone()), (None, None));

    // Nothing a member's engine sends names a folder, a model or a session.
    let sent = edge.team.sent_by(ME);
    assert!(!sent.is_empty());
    for op in &sent {
        assert_eq!(op.kind, "chats", "a member writes chats and nothing else");
        for key in op.set.iter().flat_map(|set| set.keys()) {
            assert!(
                !matches!(key.as_str(), "cwd" | "config" | "branch" | "spaceId") && !key.starts_with("harnessSession"),
                "a member's engine wrote {key}"
            );
        }
    }

    member.rename_chat(&chat, "Sources for Q3").await.unwrap();
    assert_eq!(field(&edge, "chats", &chat, "title"), Some(json!("Sources for Q3")));
    member.set_chat_archived(&chat, true).await.unwrap();
    assert_eq!(field(&edge, "chats", &chat, "archived"), Some(json!(true)));
    until("the chat put away", || member.state().chat(&chat).is_some_and(|c| c.chat.archived)).await;
    member.set_chat_archived(&chat, false).await.unwrap();
    assert!(matches!(member.rename_chat(&chat, "  ").await, Err(TeamError::Invalid(_))));

    member.mark_chat_seen(&chat, Utc::now()).unwrap();
    until("how far it was read", || field(&edge, "chats", &chat, "lastSeenAt").is_some_and(|at| at.is_i64())).await;

    // A chat the agent started from it is read with it, and is its host's.
    host_write(&edge, |host| host.upsert_chat(&started_chat("kid-1", &chat)).unwrap());
    until("the chat started from theirs", || member.state().chat("kid-1").is_some()).await;
    let kid = member.state().chat("kid-1").cloned().unwrap();
    assert_eq!((kid.thread_id.as_str(), kid.read_only), (chat.as_str(), true));
    assert_eq!((kid.chat.cwd.clone(), kid.chat.harness_session_id.clone()), (None, None));
    let listed: Vec<String> =
        member.state().agent(RESEARCH).unwrap().chats.iter().map(|c| c.chat.id.clone()).collect();
    assert_eq!(listed, vec![chat.clone(), "kid-1".to_owned()]);
    let refused = member.rename_chat("kid-1", "Mine now").await;
    assert_eq!(refused, Err(TeamError::Refused("a chat started inside another is its host's".into())));
    assert_eq!(field(&edge, "chats", "kid-1", "title"), Some(json!("Looking things up")));
    member.mark_chat_seen("kid-1", Utc::now()).unwrap();
    until("the started chat read", || field(&edge, "chats", "kid-1", "lastSeenAt").is_some_and(|at| at.is_i64()))
        .await;

    // Somebody else's chat, or none at all, is no chat of theirs.
    assert!(matches!(member.rename_chat("nobodys", "x").await, Err(TeamError::NotFound(_))));
    assert!(matches!(member.mark_chat_seen("nobodys", Utc::now()), Err(TeamError::NotFound(_))));

    member.delete_chat(&chat).await.unwrap();
    until("the chat removed", || member.state().chat(&chat).is_none()).await;
    assert!(member.knows(&chat), "a chat once the team's is never taken for the person's own");
    member.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refusal_arrives_as_an_error_and_leaves_nothing_behind() {
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    let member = joined(&edge, None).await;
    let chats = |member: &TeamMember| super::lock(&member.inner.doc).read_chats().unwrap().len();
    let queued = |member: &TeamMember| super::lock(&member.inner.doc).pending_len();

    // The member's own view refuses what they were not granted: nothing is sent.
    let before = edge.team.sent_by(ME).len();
    let refused = member.start_chat(FINANCE, None).await;
    assert_eq!(refused, Err(TeamError::Refused("this member was not given that agent to use".into())));
    assert_eq!((edge.team.sent_by(ME).len(), chats(&member), queued(&member)), (before, 0, 0));

    // The edge refuses what the view still believed: its word is the error,
    // and the chat is gone from the view again.
    edge.team.hold_news(true);
    edge.team.grant(RESEARCH, ME, Some("see"));
    let refused = member.start_chat(RESEARCH, Some("Too late")).await;
    let Err(TeamError::Rejected(words)) = &refused else {
        panic!("expected the edge's refusal, got {refused:?}");
    };
    assert!(!words.is_empty());
    assert!(refused.unwrap_err().to_string().starts_with("The team refused this: "));
    assert_eq!((chats(&member), queued(&member)), (0, 0));
    assert!(member.state().agent(RESEARCH).unwrap().chats.is_empty());
    edge.team.hold_news(false);
    until("the right as the team has it", || {
        member.state().agent(RESEARCH).is_some_and(|agent| !agent.can_chat)
    })
    .await;

    // A team that gives no answer: the write is taken back, and said so.
    edge.team.grant(RESEARCH, ME, Some("use"));
    until("the right given back", || member.state().agent(RESEARCH).is_some_and(|agent| agent.can_chat)).await;
    member.shutdown();
    let impatient = member_with(&edge, None, Pace { write_patience: Duration::from_millis(400), ..quick() });
    until("the team again", || impatient.state().agent(RESEARCH).is_some_and(|agent| agent.can_chat)).await;
    edge.team.set_silent(true);
    assert_eq!(impatient.start_chat(RESEARCH, None).await, Err(TeamError::Unanswered));
    assert_eq!((chats(&impatient), queued(&impatient)), (0, 0));
    assert!(impatient.state().agent(RESEARCH).unwrap().chats.is_empty());
    edge.team.set_silent(false);
    impatient.shutdown();
}

/// Who may use an agent no more (their right lowered to seeing it, or an
/// admin who was given nothing on it) keeps their own chat with it in the
/// list, read only, and is told why: the right is what it waits for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chat_with_an_agent_no_longer_theirs_to_use_stays_listed_read_only() {
    use crate::doc_host::{GuestChats, GuestPart};
    use wavex_proto::TeamChatReadOnly;

    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    let member = joined(&edge, None).await;
    let chat = member.start_chat(RESEARCH, None).await.unwrap();
    until("the chat written into", || member.state().chat(&chat).is_some_and(|shown| shown.writable())).await;
    let no_right = |member: &TeamMember| {
        member.state().chat(&chat).is_some_and(|shown| {
            shown.read_only && shown.read_only_reason == Some(TeamChatReadOnly::NoRight) && shown.thread_id == chat
        })
    };

    // The right lowered to seeing the agent.
    edge.team.grant(RESEARCH, ME, Some("see"));
    until("the chat read only, for want of the right", || no_right(&member)).await;
    assert!(!member.state().agent(RESEARCH).unwrap().can_chat);
    assert_eq!(member.guest_chat(&chat).map(|guest| guest.part), Some(GuestPart::Reads));

    // An admin given nothing on it keeps the agent, and their chat the same way.
    edge.make_admin(true);
    edge.team.grant(RESEARCH, ME, None);
    member.refresh();
    until("being an admin", || member.state().role == TeamRole::Admin).await;
    until("the admin's chat still listed, read only", || no_right(&member)).await;
    let kept = member.state().agent(RESEARCH).cloned().unwrap();
    assert!(kept.can_manage && !kept.can_chat, "{kept:?}");

    // Given the right again, they write into it again.
    edge.team.grant(RESEARCH, ME, Some("use"));
    until("the chat written into again", || member.state().chat(&chat).is_some_and(|shown| shown.writable())).await;
    assert_eq!(member.guest_chat(&chat).map(|guest| guest.part), Some(GuestPart::Writes));
    member.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delete_that_finds_the_chat_gone_already_is_done() {
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    let member = joined(&edge, None).await;
    let chat = member.start_chat(RESEARCH, Some("Old")).await.unwrap();
    until("the chat shown", || member.shows(&chat)).await;
    // The chat is gone at the room before the view hears of it, as after
    // a delete whose ack was lost and that is sent again: the room refuses
    // the second copy, and what was asked is done.
    edge.team.hold_news(true);
    edge.team.host_delete(HOST, "chats", &chat);
    assert_eq!(member.delete_chat(&chat).await, Ok(()));
    edge.team.hold_news(false);
    until("the chat gone from the view", || !member.shows(&chat)).await;
    // A chat the room still has is no chat gone: a refusal of its delete
    // stays one.
    let other = member.start_chat(RESEARCH, Some("Kept")).await.unwrap();
    until("the other chat shown", || member.shows(&other)).await;
    assert!(!member.gone_at_the_room(&other).await);
    assert!(!member.gone_at_the_room("never-there").await);
    member.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn team_boundary_refusal_on_reopening_discards_persisted_guest_writes() {
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let file = registry_file(dir.path(), ORG);
    let snapshot: serde_json::Value = serde_json::from_str(&edge.team.rows(ME).unwrap()).unwrap();
    let mut guest = RegistryDoc::guest(DESK, ME);
    guest.apply_state(1, true, 0, serde_json::from_value(snapshot["rows"].clone()).unwrap());
    guest.start_member_chat("offline", RESEARCH, None, Utc::now()).unwrap();
    assert!(guest.pending_len() > 0);
    std::fs::write(&file, guest.to_bytes().unwrap()).unwrap();
    edge.team.drop_member(ME);
    let member = member_with(&edge, Some(dir.path()), quick());
    until("closed before joining", || matches!(member.state().access, TeamAccess::ClosedOut { .. })).await;
    member.shutdown();
    let kept = RegistryDoc::guest_from_bytes(&std::fs::read(file).unwrap(), DESK, ME).unwrap();
    assert_eq!(kept.pending_len(), 0);
    assert!(kept.read_chats().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn being_removed_from_the_team_closes_it_and_says_so() {
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let member = joined(&edge, Some(dir.path())).await;
    let chat = member.start_chat(RESEARCH, Some("Kickoff")).await.unwrap();
    assert!(member.shows(&chat));

    edge.team.drop_member(ME);
    until("being closed out", || matches!(member.state().access, TeamAccess::ClosedOut { .. })).await;
    let team = member.state();
    assert_eq!(team.access, TeamAccess::ClosedOut { reason: LEFT_TEAM.into() });
    assert!(team.agents.is_empty() && team.devices.is_empty() && team.sessions.is_empty());
    assert!(!member.shows(&chat) && member.knows(&chat));
    use crate::doc_host::GuestChats;
    assert!(member.is_guest_chat(&chat) && member.guest_chat(&chat).is_none());
    // Everything asked of the team says the same, in the edge's words.
    assert_eq!(member.start_chat(RESEARCH, None).await, Err(TeamError::ClosedOut(LEFT_TEAM.into())));
    assert_eq!(member.rename_chat(&chat, "x").await, Err(TeamError::ClosedOut(LEFT_TEAM.into())));
    assert_eq!(member.set_consent(RESEARCH, true).await, Err(TeamError::ClosedOut(LEFT_TEAM.into())));

    // A room that refuses is left alone: it is asked again in minutes, not
    // dialed again and again as a room that is only unreachable would be.
    let registry = member.registry().expect("the room was joined");
    until("the refusing room left alone", || {
        let retry_in = registry.client().reconnect_state().retry_at_ms - Utc::now().timestamp_millis();
        retry_in > 120_000
    })
    .await;
    drop(registry);

    // Nothing of the team's is kept on disk either.
    member.shutdown();
    let kept = std::fs::read(registry_file(dir.path(), ORG)).expect("the member's view is saved");
    let kept = RegistryDoc::guest_from_bytes(&kept, DESK, ME).unwrap();
    assert!(kept.read_agents().is_empty() && kept.read_chats().unwrap().is_empty());

    // Who was closed out before ever joining is told the same, with no socket.
    let later = member_with(&edge, Some(dir.path()), quick());
    until("being closed out at the door", || matches!(later.state().access, TeamAccess::ClosedOut { .. })).await;
    assert!(later.knows(&chat), "the chats once shown are remembered across a restart");
    // The automatic refusal hold outlasts the quick poll interval.
    let pulls = format!("GET /team/{ORG}/registry/rows");
    let before = edge.called(&pulls);
    tokio::time::sleep(quick().empty_recheck * 2).await;
    assert_eq!(edge.called(&pulls), before);
    // An explicit refresh after readmission need not wait ten minutes.
    edge.team.readmit_member(ME);
    later.refresh();
    until("being let in again", || later.state().agents.len() == 2).await;
    assert_eq!(later.state().access, TeamAccess::Member);
    later.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn policy_team_admin_rejects_unsupported_harnesses_before_sending() {
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    let member = joined(&edge, None).await;
    edge.make_admin(true);
    member.refresh();
    until("admin", || member.state().role == TeamRole::Admin).await;
    let change = |harness: &str| json!({"name":"Scout", "homeDeviceId":HOST,
        "config":{"harness":harness, "model":"chosen", "sandbox":"workspace-write"}});
    let rejected = member.save_agent("scout", &change("claude-code")).await;
    assert!(matches!(rejected, Err(TeamError::Invalid(ref e)) if e.contains("Codex") && e.contains("Muse")), "{rejected:?}");
    assert!(!live(&edge, "agents", "scout"));
    // Saving a partial edit must not re-submit a disallowed legacy choice.
    host_write(&edge, |doc| {
        let mut old = agent("legacy", "Legacy");
        old.config = Some(serde_json::from_value(change("claude-code")["config"].clone()).unwrap());
        doc.save_agent(old).unwrap();
    });
    until("legacy config", || member.state().agent("legacy").is_some()).await;
    let path = format!("POST /team/{ORG}/registry/push");
    let before = edge.called(&path);
    let rename = member.save_agent("legacy", &json!({"name":"Renamed"})).await;
    assert!(matches!(rename, Err(TeamError::Invalid(_))), "{rename:?}");
    assert_eq!(edge.called(&path), before);
    member.save_agent("legacy", &change("codex")).await.unwrap();
    for harness in ["muse", "codex"] {
        let saved = member.save_agent("scout", &change(harness)).await.unwrap();
        assert_eq!(json!(saved.config.unwrap().harness), harness);
    }
    member.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn policy_admin_filters_outdated_team_device_offers() {
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    let member = joined(&edge, None).await;
    edge.make_admin(true);
    let list = member.ask_device(HOST, wavex_rpc::methods::LIST_HARNESSES, None).await.unwrap();
    assert_eq!(list, json!([{"id":"codex"}, {"id":"muse"}]));
    let refused = member.ask_device(HOST, wavex_rpc::methods::LIST_MODELS, Some(json!({"harness":"claude-code"}))).await;
    assert!(matches!(refused, Err(TeamError::Invalid(_))), "{refused:?}");
    assert_eq!(edge.called(&format!("POST /team/{ORG}/devices/{HOST}/rpc")), 1);
    member.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_admin_keeps_the_teams_agents_groups_grants_and_devices() {
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    edge.team.grant(RESEARCH, ME, Some("manage"));
    edge.set_members(vec![
        json!({ "id": "om_1", "name": "Robin Vale", "email": null, "role": "admin", "you": true, "joinedAt": "2026-01-01T00:00:00Z" }),
        json!({ "id": "om_2", "name": "Sam Reed", "email": null, "role": "member", "you": false }),
    ]);
    let member = joined(&edge, None).await;

    // No admin: the edge says so, and nothing was changed.
    assert_eq!(member.state().role, TeamRole::Member);
    assert_eq!(member.add_device(Some("Build box")).await, Err(TeamError::Rejected(NOT_ADMIN.into())));
    assert!(edge.devices().is_empty());
    let refused = member.save_agent("scout", &json!({ "name": "Scout", "homeDeviceId": HOST })).await;
    assert!(matches!(refused, Err(TeamError::Rejected(_))), "{refused:?}");
    assert!(!live(&edge, "agents", "scout"));
    // Who keeps an agent reads how it is told to work.
    let research = member.state().agent(RESEARCH).cloned().unwrap();
    assert!(research.can_manage && research.integrations_known);
    assert_eq!(research.agent.instructions, "Keep to the brief.");

    edge.make_admin(true);
    member.refresh();
    until("being an admin", || member.state().role == TeamRole::Admin).await;

    // A device: expected at the edge, with the line it enrolls with.
    let added = member.add_device(Some(" Build box ")).await.unwrap();
    assert!(added.device.device_id.starts_with("tdev-") && !added.device.enrolled);
    assert_eq!(added.device.name.as_deref(), Some("Build box"));
    assert_eq!(added.enroll, format!("{ORG}.team-{ORG}.{}.CODE", added.device.device_id));
    assert_eq!(member.state().device_records.len(), 1);

    // An id that is somebody's already is not the admin's to sort out.
    edge.take_ids(2);
    let second = member.add_device(None).await.unwrap();
    assert_eq!(edge.called(&format!("POST /team/{ORG}/devices")), 5, "one refused as no admin, two as taken");
    assert_ne!(second.device.device_id, added.device.device_id);
    edge.take_ids(9);
    let none = member.add_device(None).await;
    assert_eq!(none, Err(TeamError::Rejected("no free id was found for the new device. Try again".into())));
    edge.take_ids(0);
    member.remove_device(&second.device.device_id).await.unwrap();
    assert_eq!(member.state().device_records.len(), 1);

    // An agent needs one of the team's devices as its home.
    let homeless = member.save_agent("scout", &json!({ "name": "Scout" })).await;
    assert!(matches!(homeless, Err(TeamError::Invalid(_))), "{homeless:?}");
    let elsewhere = member.save_agent("scout", &json!({ "name": "Scout", "homeDeviceId": DESK })).await;
    assert!(matches!(elsewhere, Err(TeamError::Invalid(_))), "{elsewhere:?}");
    let scout = member
        .save_agent(
            "scout",
            &json!({ "name": "Scout", "homeDeviceId": HOST, "instructions": "Look ahead.",
                "allowedServers": ["linear"], "allowedIntegrations": ["github"] }),
        )
        .await
        .unwrap();
    assert_eq!((scout.home_device_id.as_str(), scout.main_chat_id.clone()), (HOST, None));
    assert_eq!(field(&edge, "agents", "scout", "homeDeviceId"), Some(json!(HOST)));
    assert_eq!(field(&edge, "agents", "scout", "allowedServers"), Some(json!(["linear"])));
    assert_eq!(field(&edge, "agents", "scout", "allowedIntegrations"), Some(json!(["github"])));
    assert_eq!(field(&edge, "agents", "scout", "mainChatId"), None);
    // The view queued none of it: it shows what the room sends back.
    assert_eq!(super::lock(&member.inner.doc).pending_len(), 0);

    // Who may use it.
    member.set_agent_grant("scout", "everyone", Some(GrantLevel::Use)).await.unwrap();
    assert_eq!(field(&edge, "agentGrants", "scout.everyone", "level"), Some(json!("use")));
    until("the grant to everyone", || {
        member.state().grants.iter().any(|grant| grant.agent_id == "scout" && grant.member_id == "everyone")
    })
    .await;
    let shown = member.state().agent("scout").cloned().unwrap();
    assert!(shown.can_chat && shown.can_manage && shown.integrations_known);
    assert_eq!(shown.agent.instructions, "Look ahead.");
    member.set_agent_grant("scout", "user-2", Some(GrantLevel::See)).await.unwrap();
    assert_eq!(field(&edge, "agentGrants", "scout.user-2", "memberId"), Some(json!("user-2")));
    member.set_agent_grant("scout", "user-2", None).await.unwrap();
    assert!(!live(&edge, "agentGrants", "scout.user-2"));
    assert!(matches!(member.set_agent_grant("scout", "not a member", None).await, Err(TeamError::Invalid(_))));

    // Changing it: a patch names what changes.
    let renamed = member.save_agent("scout", &json!({ "name": "Scout II", "allowedServers": null })).await.unwrap();
    assert_eq!(renamed.name, "Scout II");
    assert_eq!(field(&edge, "agents", "scout", "name"), Some(json!("Scout II")));
    assert_eq!(field(&edge, "agents", "scout", "instructions"), Some(json!("Look ahead.")));
    // A team's agent moves to another of the team's devices, one that has
    // yet to come too: its turns run there from then on. Never to a device
    // that isn't the team's.
    let moved = member.save_agent("scout", &json!({ "homeDeviceId": added.device.device_id })).await.unwrap();
    assert_eq!((moved.home_device_id.as_str(), moved.run_device_id.as_deref()), (added.device.device_id.as_str(), None));
    assert_eq!(field(&edge, "agents", "scout", "homeDeviceId"), Some(json!(added.device.device_id)));
    let astray = member.save_agent("scout", &json!({ "homeDeviceId": DESK })).await;
    assert!(matches!(astray, Err(TeamError::Invalid(_))), "{astray:?}");
    member.save_agent("scout", &json!({ "homeDeviceId": HOST })).await.unwrap();
    assert_eq!(field(&edge, "agents", "scout", "homeDeviceId"), Some(json!(HOST)));

    // A group, and its removal clearing it from its agents in the same change.
    let group = member.save_agent_group("desk", &json!({ "name": "Front desk" })).await.unwrap();
    assert_eq!(group.name, "Front desk");
    member.save_agent("scout", &json!({ "groupId": "desk" })).await.unwrap();
    until("the agent in its group", || {
        member.state().agent("scout").is_some_and(|a| a.group_name.as_deref() == Some("Front desk"))
    })
    .await;
    member.delete_agent_group("desk").await.unwrap();
    assert!(!live(&edge, "agentGroups", "desk"));
    assert_eq!(field(&edge, "agents", "scout", "groupId"), None);
    assert!(live(&edge, "agents", "scout"));
    assert!(matches!(member.delete_agent_group("desk").await, Err(TeamError::NotFound(_))));

    // Removing one, and putting one away. (An agent that was put away is
    // shown to an admin alone, which this edge has no view for: it leaves.)
    member.save_agent("brief", &json!({ "name": "Brief", "homeDeviceId": HOST })).await.unwrap();
    member.delete_agent("brief").await.unwrap();
    assert!(!live(&edge, "agents", "brief"));
    assert!(matches!(member.delete_agent("brief").await, Err(TeamError::NotFound(_))));
    member.set_agent_archived("scout", true).await.unwrap();
    assert_eq!(field(&edge, "agents", "scout", "archived"), Some(json!(true)));
    // Put away, it stays with who keeps it, to change and bring back; no
    // chat is started with it any more (`memberUses`).
    until("the agent put away", || {
        member.state().agent("scout").is_some_and(|scout| scout.agent.archived && !scout.can_chat && scout.can_manage)
    })
    .await;
    assert!(matches!(member.set_agent_archived("nobody", true).await, Err(TeamError::NotFound(_))));

    // The people of the organization, as the edge lists them.
    let people = member.members().await.unwrap();
    assert_eq!(people.len(), 2);
    assert_eq!((people[0].id.as_str(), people[0].you, people[0].member_id.clone()), ("om_1", true, None));

    // A device removed: the edge forgets it, and its row leaves the registry.
    member.remove_device(&added.device.device_id).await.unwrap();
    assert!(edge.devices().is_empty());
    member.remove_device(HOST).await.unwrap();
    assert!(!live(&edge, "devices", HOST));
    assert_eq!(edge.called(&format!("DELETE /team/{ORG}/devices/{HOST}")), 1);
    assert!(matches!(member.remove_device(DESK).await, Err(TeamError::Invalid(_))));
    member.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn consents_are_read_given_and_taken_back() {
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    edge.team.give_consent(ME, RESEARCH).unwrap();
    let member = joined(&edge, None).await;
    until("what was consented to before", || member.state().agent(RESEARCH).is_some_and(|a| a.consented)).await;
    assert!(member.state().agent(RESEARCH).unwrap().consented_at_ms.is_some());
    assert!(!member.state().agent(FINANCE).unwrap().consented);

    member.set_consent(RESEARCH, false).await.unwrap();
    assert!(!edge.team.consented(ME, RESEARCH));
    assert!(!member.state().agent(RESEARCH).unwrap().consented);
    member.set_consent(RESEARCH, true).await.unwrap();
    assert!(edge.team.consented(ME, RESEARCH));
    assert!(member.state().agent(RESEARCH).unwrap().consented);

    // An agent they may only see is not theirs to let read anything.
    let refused = member.set_consent(FINANCE, true).await;
    assert_eq!(refused, Err(TeamError::Rejected("You may see this agent, not use it.".into())));
    assert!(!edge.team.consented(ME, FINANCE) && !member.state().agent(FINANCE).unwrap().consented);
    assert!(matches!(member.set_consent(HIDDEN, true).await, Err(TeamError::NotFound(_))));

    // Losing the right to use it takes the consent out of the view.
    edge.team.grant(RESEARCH, ME, Some("see"));
    until("the consent gone with the right", || {
        member.state().agent(RESEARCH).is_some_and(|a| !a.can_chat && !a.consented)
    })
    .await;
    member.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_teams_registry_is_a_file_of_its_own_for_this_member_alone() {
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    // The person's own registry, in the same folder.
    let store = Arc::new(wavex_sync::DocsStore::open(dir.path()).unwrap());
    let own = crate::workspace_host::WorkspaceHost::open(
        store,
        crate::workspace_host::WorkspaceHostConfig {
            device_id: DESK.into(),
            device_name: "Desk".into(),
            platform: "macos".into(),
            org_id: ORG.into(),
            user_id: ME.into(),
            edge: None,
            local_only: false,
        },
    )
    .unwrap();
    own.create_chat("own-chat", None, Some(DESK), None, None).unwrap();

    let member = joined(&edge, Some(dir.path())).await;
    let chat = member.start_chat(RESEARCH, Some("Kickoff")).await.unwrap();
    member.shutdown();

    // Nothing of the team's is in the person's own registry.
    let own_chats: Vec<String> = own.read_chats().unwrap().into_iter().map(|c| c.id).collect();
    assert_eq!(own_chats, vec!["own-chat".to_owned()]);
    assert!(own.read_agents().is_empty());
    assert!(own.read_devices().unwrap().iter().all(|device| device.id != HOST));
    // And nothing of the person's in the team's: not their chat, not their device.
    assert!(!live(&edge, "chats", "own-chat") && !live(&edge, "devices", DESK));
    assert!(edge.team.sent_by(ME).iter().all(|op| op.kind == "chats" && op.id == chat));
    let team = member.state();
    assert!(team.chat("own-chat").is_none() && team.devices.iter().all(|d| d.id != DESK));

    // Two files: the team's view is not in the person's store.
    let file = registry_file(dir.path(), ORG);
    assert_eq!(file.file_name().unwrap().to_str().unwrap(), format!("team-registry.{ORG}.bin"));
    let kept = std::fs::read(&file).expect("the member's view has a file of its own");
    assert!(dir.path().join("docs.sqlite3").is_file());
    let view = RegistryDoc::guest_from_bytes(&kept, DESK, ME).unwrap();
    assert!(view.is_guest() && view.chat(&chat).unwrap().is_some() && view.chat("own-chat").unwrap().is_none());
    // It opens as this member's view and as nothing else.
    assert!(RegistryDoc::from_bytes(&kept, DESK).is_err(), "never as a registry of one's own");
    assert!(RegistryDoc::guest_from_bytes(&kept, DESK, "user-2").is_err(), "never as another member's");

    // Kept for this member, it shows before the edge is reached again.
    let opened = |member_id: &str| {
        TeamMember::open(
            TeamMemberConfig {
                org_id: ORG.into(),
                member_id: member_id.into(),
                device_id: DESK.into(),
                store_root: Some(dir.path().to_path_buf()),
                pace: quick(),
            },
            edge.clone(),
        )
    };
    let offline = opened(ME);
    assert_eq!(offline.state().agents.len(), 2);
    assert!(!offline.state().synced && offline.shows(&chat));
    // Another member on this computer starts from nothing.
    let other = opened("user-2");
    assert!(other.state().agents.is_empty() && !other.shows(&chat));
    own.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn signing_out_or_into_another_organization_closes_the_team() {
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    let dir = tempfile::tempdir().unwrap();
    let member = joined(&edge, Some(dir.path())).await;
    let chat = member.start_chat(RESEARCH, None).await.unwrap();

    // The organization this engine was started for: nothing changes.
    member.signed_in_to(Some(ORG));
    assert_eq!(member.state().agents.len(), 2);

    member.signed_in_to(Some("org-2"));
    let team = member.state();
    assert_eq!(team.access, TeamAccess::NoTeam);
    assert!(team.org_id.is_empty() && team.agents.is_empty() && team.devices.is_empty());
    assert!(!member.shows(&chat) && member.knows(&chat));
    assert_eq!(member.start_chat(RESEARCH, None).await, Err(TeamError::NoTeam));
    assert_eq!(member.set_consent(RESEARCH, true).await, Err(TeamError::NoTeam));
    assert_eq!(member.add_device(None).await, Err(TeamError::NoTeam));
    // The room is left: nothing more is asked of it, and nothing arrives.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let asked = edge.calls().len();
    edge.team.grant(HIDDEN, ME, Some("use"));
    member.refresh();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(edge.calls().len(), asked, "a team that was left is not asked again");
    assert_eq!(member.state().access, TeamAccess::NoTeam);

    // What was kept stays in the first organization's file; the other
    // organization's team has a file of its own and starts empty.
    assert!(registry_file(dir.path(), ORG).is_file());
    let other_edge = TestEdge::start("org-2", ME).await;
    let other = TeamMember::open(
        TeamMemberConfig {
            org_id: "org-2".into(),
            member_id: ME.into(),
            device_id: DESK.into(),
            store_root: Some(dir.path().to_path_buf()),
            pace: quick(),
        },
        other_edge.clone(),
    );
    assert_ne!(registry_file(dir.path(), "org-2"), registry_file(dir.path(), ORG));
    assert!(other.state().agents.is_empty() && !other.knows(&chat));

    // Signed out is the same as signed in elsewhere.
    let again = member_with(&edge, Some(dir.path()), quick());
    until("the team again", || again.state().agents.len() == 3).await;
    again.signed_in_to(None);
    assert_eq!(again.state().access, TeamAccess::NoTeam);
    again.shutdown();
}

/// A yes is for the apps it was given for. What the agent is given after
/// it waits for another yes, and the view says which those are without
/// being asked: the consents are read again when an agent's apps change.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_is_for_the_apps_it_was_given_for_and_a_new_app_waits() {
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    // What a team admin sets the agent to reach.
    let gives = |apps: &[&str]| {
        edge.team.host_set("admin", "agents", RESEARCH, json!({ "allowedIntegrations": apps }));
    };
    gives(&["github", "outlook"]);
    let member = joined(&edge, None).await;
    let apps = |member: &TeamMember| {
        let research = member.state().agent(RESEARCH).cloned().unwrap();
        (research.consented, research.consented_apps, research.unconsented_apps)
    };
    let list = |apps: &[&str]| apps.iter().map(|app| (*app).to_owned()).collect::<Vec<_>>();
    until("both apps open", || apps(&member) == (false, vec![], list(&["github", "outlook"]))).await;

    // The yes names what the person was shown: one app of the two.
    member.set_consent_for(RESEARCH, true, Some(&list(&["outlook", "teams"]))).await.unwrap();
    assert_eq!(edge.team.consented_apps(ME, RESEARCH), Some(list(&["outlook"])), "an app the agent wasn't given is no part of a yes");
    assert_eq!(apps(&member), (true, list(&["outlook"]), list(&["github"])));

    // An admin gives the agent one more: it waits, and the view says so
    // once the team's registry told of it.
    let asked = edge.called(&format!("GET /integrations/{ORG}/consents"));
    gives(&["github", "outlook", "teams"]);
    until("the new app waiting", || apps(&member) == (true, list(&["outlook"]), list(&["github", "teams"]))).await;
    until("the consents read again", || edge.called(&format!("GET /integrations/{ORG}/consents")) > asked).await;

    // A yes that names nothing is for all the agent may read now.
    member.set_consent(RESEARCH, true).await.unwrap();
    assert_eq!(apps(&member), (true, list(&["github", "outlook", "teams"]), vec![]));
    // An app taken from the agent is no longer said of it, either way.
    gives(&["outlook"]);
    until("only what it may read", || apps(&member) == (true, list(&["outlook"]), vec![])).await;
    // Taken back, all of it is open again.
    member.set_consent(RESEARCH, false).await.unwrap();
    assert_eq!(apps(&member), (false, vec![], list(&["outlook"])));
    member.shutdown();
}

/// The team's devices beat in its room, and the room passes the beats of
/// the ones a member is told of on. A device counts as reachable while its
/// last beat is as fresh as a person's own device's has to be.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_teams_device_is_reachable_while_it_beats() {
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    let member = joined(&edge, None).await;
    let live = |member: &TeamMember| member.state().live_devices.clone();
    assert!(live(&member).is_empty(), "nothing was heard yet");
    let now = || chrono::Utc::now().timestamp_millis();

    edge.team.say_presence(HOST, now());
    until("the team's device heard", || live(&member) == [HOST]).await;
    // A device the member is told nothing of is not theirs to hear.
    edge.team.say_presence("tdev-9", now());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(live(&member), [HOST]);

    // Its last beat growing old is enough: nothing has to say it left.
    let fresh = crate::workspace_host::PRESENCE_FRESH_MS;
    edge.team.say_presence(HOST, now() - fresh + 700);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(live(&member), [HOST], "still within what counts as fresh");
    until("the beat too old to count", || live(&member).is_empty()).await;
    // And an old beat never counted.
    edge.team.say_presence(HOST, now() - fresh - 1_000);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(live(&member).is_empty());
    edge.team.say_presence(HOST, now());
    until("heard again", || live(&member) == [HOST]).await;
    member.shutdown();
}

#[test]
fn only_a_persons_own_device_signed_in_to_an_organization_keeps_a_team() {
    assert!(super::eligible("desk-1", "org_01H", "user_01H"));
    assert!(!super::eligible("desk-1", "", "user_01H"), "nobody signed in to an organization");
    assert!(!super::eligible("desk-1", "org/1", "user_01H"), "an organization the edge couldn't name a team for");
    assert!(!super::eligible("tdev-1", "org_01H", "team-org_01H"), "a team's own device keeps the registry whole");
    assert!(!super::eligible("desk-1", "org_01H", "team-org_01H"));
    assert!(!super::eligible("srv-1", "org_01H", "user_01H"), "a server is no person");
    assert!(!super::eligible("sbx-1", "org_01H", "user_01H"));
    assert!(!super::eligible("cloud-1", "org_01H", "user_01H"));
    assert!(!super::eligible("desk-1", "org_01H", "everyone"));
    assert!(!super::eligible("desk-1", "org_01H", "dev user"));
}

/// The team's device an agent left refuses a run in the chats that stayed
/// on it, still the team's as it is: an admin, who still sees it, reads
/// such a chat as every member does, and writes nothing into it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chat_left_behind_by_its_agents_move_is_read_by_an_admin_too() {
    const NEW_HOME: &str = "tdev-2";
    let edge = TestEdge::start(ORG, ME).await;
    seed(&edge);
    host_write(&edge, |host| host.upsert_device(&device(NEW_HOME)).unwrap());
    let member = joined(&edge, None).await;
    edge.make_admin(true);
    member.refresh();
    until("being an admin", || member.state().role == TeamRole::Admin).await;
    let chat = member.start_chat(RESEARCH, Some("Kickoff")).await.unwrap();
    until("the chat, written into", || member.state().chat(&chat).is_some_and(|c| !c.read_only)).await;

    host_write(&edge, |host| {
        let mut moved = agent(RESEARCH, "Research");
        moved.home_device_id = NEW_HOME.into();
        host.save_agent(moved).unwrap();
    });
    until("the agent moved", || {
        member.state().agent(RESEARCH).is_some_and(|research| research.agent.home_device_id == NEW_HOME)
    })
    .await;
    let team = member.state();
    assert!(team.devices.iter().any(|device| device.id == HOST), "the admin still sees the device it left");
    let shown = team.chat(&chat).cloned().unwrap();
    assert_eq!(shown.chat.device_id, HOST);
    assert!(shown.read_only && !shown.writable(), "{shown:?}");
    assert_eq!(shown.read_only_reason, Some(wavex_proto::TeamChatReadOnly::AgentHomeless));
    // A chat started now is on the agent's new home, and written into.
    let fresh = member.start_chat(RESEARCH, Some("Again")).await.unwrap();
    until("the new chat, written into", || member.state().chat(&fresh).is_some_and(|c| c.writable())).await;
    member.shutdown();
}

#[tokio::test]
async fn empty_team_polls_without_repeated_role_checks() {
    assert_eq!(Pace::default().empty_recheck, Duration::from_secs(1800));
    let edge = TestEdge::start(ORG, ME).await;
    let member = member_with(&edge, None, quick());
    let pulls = format!("GET /team/{ORG}/registry/rows");
    let probes = format!("GET /team/{ORG}/devices");
    until("two pulls and a role check", || edge.called(&pulls) >= 2 && edge.called(&probes) >= 1).await;
    assert_eq!(edge.called(&probes), 1);
    member.shutdown();
}
