//! A team's registry: its grants, and the doc a member keeps of it. The
//! rows and the refusals are the ones `edge/src/registry-member.test.ts`
//! uses, so the two sides are held to the same cases.

use super::*;
use wavex_proto::team::EVERYONE;
use wavex_proto::{GrantLevel, HarnessId, SandboxLevel, SessionStatus};

fn ts(ms: i64) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(ms).unwrap_or(DateTime::UNIX_EPOCH)
}

fn row(kind: &str, id: &str, fields: Value) -> RegistryRow {
    let fields: BTreeMap<String, Value> = serde_json::from_value(fields).unwrap();
    let clock = encode_hlc(1_700_000_000_000, 0, "box");
    RegistryRow {
        kind: kind.into(),
        id: id.into(),
        seq: 1,
        deleted: false,
        del_hlc: None,
        clocks: fields.keys().map(|key| (key.clone(), clock.clone())).collect(),
        fields,
    }
}

/// The team's registry whole, as its own devices keep it.
fn team() -> Vec<RegistryRow> {
    vec![
        row("devices", "box", json!({"id": "box", "name": "Team server", "platform": "linux"})),
        row("devices", "spare", json!({"id": "spare", "name": "Spare", "platform": "linux"})),
        row("agentGroups", "desk", json!({"id": "desk", "name": "Front desk"})),
        row("agentGroups", "books", json!({"id": "books", "name": "Books"})),
        row("agents", "research", json!({"id": "research", "name": "Research", "homeDeviceId": "box", "groupId": "desk", "instructions": "Keep to the brief."})),
        row("agents", "finance", json!({"id": "finance", "name": "Finance", "homeDeviceId": "spare", "groupId": "books"})),
        row("agents", "retired", json!({"id": "retired", "name": "Retired", "homeDeviceId": "box", "archived": true})),
        row("agentGrants", "research.everyone", json!({"level": "see"})),
        row("agentGrants", "research.bob", json!({"level": "use"})),
        row("agentGrants", "retired.bob", json!({"level": "manage"})),
        row("agentGrants", "finance.alice", json!({"level": "manage"})),
        row("agentGrants", "finance.bob", json!({"level": "owner"})),
    ]
}

/// What the room sends bob of it (`memberRows`): the agent he was granted,
/// less how it is told to work, what hangs on it, the grants named for him
/// or for everyone, and his own chat with what was started from it.
fn bobs_view() -> Vec<RegistryRow> {
    vec![
        row("devices", "box", json!({"id": "box", "name": "Team server", "platform": "linux"})),
        row("agentGroups", "desk", json!({"id": "desk", "name": "Front desk"})),
        row("agents", "research", json!({"id": "research", "name": "Research", "homeDeviceId": "box", "groupId": "desk"})),
        row("agentGrants", "research.everyone", json!({"level": "see"})),
        row("agentGrants", "research.bob", json!({"level": "use"})),
        row("agentGrants", "retired.bob", json!({"level": "manage"})),
        row("agentGrants", "finance.bob", json!({"level": "owner"})),
        row("chats", "his", json!({"id": "his", "deviceId": "box", "agentId": "research", "memberId": "bob", "title": "Kickoff", "createdAt": 1_000})),
        row("chats", "his-child", json!({"id": "his-child", "deviceId": "box", "parentChatId": "his", "createdAt": 2_000})),
        row("sessions", "his", json!({"chatId": "his", "deviceId": "box", "status": "working", "updatedAt": 3_000})),
    ]
}

fn bob() -> RegistryDoc {
    let mut doc = RegistryDoc::guest("phone", "bob");
    assert_eq!(doc.apply_state(7, true, 0, bobs_view()), StateOutcome::Replaced);
    doc
}

fn queued(doc: &RegistryDoc) -> Vec<RowOp> {
    doc.pending_ops().cloned().collect()
}

fn set_of(op: &RowOp) -> Value {
    serde_json::to_value(op.set.as_ref().expect("a set")).unwrap()
}

fn refusal<T: std::fmt::Debug>(result: Result<T, DocError>) -> GuestRefusal {
    match result {
        Err(DocError::Guest(refusal)) => refusal,
        other => panic!("expected a member's write to be refused, got {other:?}"),
    }
}

fn chat(id: &str, device_id: &str, agent_id: Option<&str>) -> Chat {
    Chat {
        id: id.into(),
        device_id: device_id.into(),
        title: Some("a question".into()),
        archived: false,
        cwd: Some("/srv/team".into()),
        branch: Some("main".into()),
        checkout_id: Some("checkout-1".into()),
        source_context: None,
        config: Some(ChatConfig {
            harness: HarnessId::Mock,
            model: Some("mock-1".into()),
            reasoning: None,
            model_options: Default::default(),
            sandbox: SandboxLevel::WorkspaceWrite,
            access: Default::default(),
            plan: false,
        }),
        last_message_preview: Some("hello".into()),
        last_message_at: Some(ts(2_500)),
        created_at: ts(2_000),
        harness_session_id: Some("sess-1".into()),
        harness_session_cwd: Some("/root".into()),
        harness_session_harness: Some("codex".into()),
        space_id: Some("someone-elses-project".into()),
        last_seen_at: None,
        room_gen: Some(3),
        parent_chat_id: None,
        child_kind: None,
        sleep: None,
        agent_id: agent_id.map(str::to_owned),
        task: None,
        member_id: Some("mallory".into()),
    }
}

fn agent(id: &str, device: &str) -> wavex_proto::Agent {
    wavex_proto::Agent {
        id: id.into(),
        name: "Research".into(),
        icon: None,
        role: None,
        group_id: None,
        chief: false,
        instructions: "Read first.".into(),
        config: None,
        home_device_id: device.into(),
        run_device_id: None,
        place: wavex_proto::AgentPlace::Host,
        voice: None,
        allowed_servers: None,
        allowed_integrations: None,
        main_chat_id: None,
        archived: false,
        created_at: ts(5_000),
    }
}

#[test]
fn grants_are_read_by_their_rows_names_and_a_level_unknown_here_grants_nothing() {
    let mut doc = RegistryDoc::new("box");
    let mut rows = team();
    // Not named as a grant, and one whose fields name someone else.
    rows.push(row("agentGrants", "research", json!({"level": "manage"})));
    rows.push(row("agentGrants", "research.carol", json!({"level": "see", "agentId": "finance", "memberId": "alice", "createdAt": 9_000})));
    assert!(doc.apply_rows(1, rows));

    let read: Vec<(String, Option<GrantLevel>)> =
        doc.read_agent_grants().into_iter().map(|grant| (grant.id(), grant.level)).collect();
    assert_eq!(
        read,
        vec![
            ("finance.alice".to_owned(), Some(GrantLevel::Manage)),
            ("finance.bob".to_owned(), None),
            ("research.bob".to_owned(), Some(GrantLevel::Use)),
            ("research.carol".to_owned(), Some(GrantLevel::See)),
            ("research.everyone".to_owned(), Some(GrantLevel::See)),
            ("retired.bob".to_owned(), Some(GrantLevel::Manage)),
        ]
    );
    let carols = doc.agent_grant("research", "carol").unwrap();
    assert_eq!((carols.agent_id.as_str(), carols.member_id.as_str()), ("research", "carol"));
    assert_eq!(carols.created_at, ts(9_000));
    assert_eq!(doc.agent_grant("research", EVERYONE).unwrap().member_id, EVERYONE);

    assert_eq!(doc.member_level("research", "bob"), Some(GrantLevel::Use));
    assert_eq!(doc.member_level("research", "dana"), Some(GrantLevel::See));
    assert_eq!(doc.member_level("finance", "alice"), Some(GrantLevel::Manage));
    // A level a newer build named grants nothing, and neither does a grant
    // on an agent that was put away or is gone.
    assert_eq!(doc.member_level("finance", "bob"), None);
    assert_eq!(doc.member_level("retired", "bob"), None);
    // Who keeps the put-away agent still does: to see, change and bring it back.
    assert_eq!(doc.granted_level("retired", "bob"), Some(GrantLevel::Manage));
    assert_eq!(doc.granted_level("nowhere", "bob"), None);
    assert_eq!(doc.member_level("nowhere", "bob"), None);
}

#[test]
fn a_grant_is_made_once_and_later_changes_write_only_its_level() {
    let mut doc = RegistryDoc::new("box");
    let made = doc.set_agent_grant("research", "bob", GrantLevel::Use, ts(4_000)).unwrap();
    assert_eq!((made.id(), made.level, made.created_at), ("research.bob".to_owned(), Some(GrantLevel::Use), ts(4_000)));
    let ops = queued(&doc);
    assert_eq!(ops.len(), 1);
    assert_eq!((ops[0].kind.as_str(), ops[0].id.as_str(), ops[0].op), (KIND_AGENT_GRANTS, "research.bob", OpKind::Upsert));
    // The four fields the room knows of a grant, and no other.
    assert_eq!(set_of(&ops[0]), json!({"agentId": "research", "memberId": "bob", "level": "use", "createdAt": 4_000}));
    assert_eq!(doc.agent_grant("research", "bob"), Some(made));

    let (row, _) = apply_op(None, &ops[0]);
    let batch = doc.take_pushable().remove(0).batch;
    assert!(doc.apply_rows(1, vec![row.unwrap()]));
    assert!(doc.ack_batch(&batch, 1));

    let raised = doc.set_agent_grant("research", "bob", GrantLevel::Manage, ts(8_000)).unwrap();
    assert_eq!((raised.level, raised.created_at), (Some(GrantLevel::Manage), ts(4_000)));
    let ops = queued(&doc);
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].op, OpKind::Update);
    assert_eq!(set_of(&ops[0]), json!({"level": "manage"}));
    doc.set_agent_grant("research", "bob", GrantLevel::Manage, ts(9_000)).unwrap();
    assert_eq!(doc.pending_ops_len(), 1, "saying the same again writes nothing");

    doc.set_agent_grant("research", EVERYONE, GrantLevel::See, ts(9_000)).unwrap();
    assert_eq!(doc.member_level("research", "anyone"), None, "no agent of that name here yet");
    assert_eq!(doc.read_agent_grants().len(), 2);

    assert!(doc.delete_agent_grant("research", "bob").unwrap());
    let last = queued(&doc).pop().unwrap();
    assert_eq!((last.kind.as_str(), last.id.as_str(), last.op, last.set), (KIND_AGENT_GRANTS, "research.bob", OpKind::Delete, None));
    assert_eq!(doc.agent_grant("research", "bob"), None);
    assert!(!doc.delete_agent_grant("research", "bob").unwrap());
    assert!(!doc.delete_agent_grant("research", "nobody").unwrap());
}

#[test]
fn a_grant_under_a_name_the_edge_refuses_is_not_written() {
    let mut doc = RegistryDoc::new("box");
    let long = "a".repeat(65);
    for (agent, member) in [("", "bob"), ("a b", "bob"), (long.as_str(), "bob"), ("research", ""), ("research", "a.b"), ("research", "bob@x")] {
        let refused = doc.set_agent_grant(agent, member, GrantLevel::Use, ts(1));
        assert!(matches!(refused, Err(DocError::Schema(_))), "{agent}/{member}");
    }
    assert_eq!(doc.pending_ops_len(), 0);
    assert!(doc.read_agent_grants().is_empty());
}

#[test]
fn a_registry_of_ones_own_reads_as_before_and_an_unknown_kind_is_still_ignored() {
    let mut doc = RegistryDoc::new("dev-a");
    let mut own = chat("chat-1", "dev-a", None);
    own.member_id = None;
    doc.upsert_chat(&own).unwrap();
    doc.save_agent(agent("research", "dev-a")).unwrap();
    assert!(!doc.is_guest() && doc.guest_member().is_none());
    assert!(doc.read_agent_grants().is_empty());
    assert_eq!(doc.member_level("research", "bob"), None);
    let saved: Value = serde_json::from_slice(&doc.to_bytes().unwrap()).unwrap();
    assert!(saved.get("guest").is_none(), "an owner's snapshot is written as it always was");

    let before = doc.read_all().unwrap();
    let agents = doc.read_agents();
    assert!(doc.apply_rows(1, vec![
        row("somethingNew", "x", json!({"level": "manage", "memberId": "bob"})),
        row("agentGrants", "research.bob", json!({"level": "use"})),
    ]));
    assert_eq!(doc.read_all().unwrap(), before);
    assert_eq!(doc.read_agents(), agents);
    assert_eq!(doc.read_agent_grants().len(), 1);
    assert_eq!(doc.chat("chat-1").unwrap().unwrap().member_id, None);
    // Kept for a build that knows it, across a restart.
    let reloaded = RegistryDoc::from_bytes(&doc.to_bytes().unwrap(), "dev-a").unwrap();
    assert_eq!(reloaded.overlay_rows("somethingNew").len(), 1);
    assert_eq!(reloaded.read_all().unwrap(), before);
}

#[test]
fn a_member_reads_what_the_room_sends_them() {
    let doc = bob();
    assert!(doc.is_guest());
    assert_eq!(doc.guest_member(), Some("bob"));
    assert_eq!(doc.read_devices().unwrap().iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), vec!["box"]);
    let agents = doc.read_agents();
    assert_eq!(agents.len(), 1);
    assert_eq!((agents[0].id.as_str(), agents[0].instructions.as_str()), ("research", ""));
    assert_eq!(doc.read_agent_groups().len(), 1);
    assert_eq!(doc.read_agent_grants().len(), 4);
    assert_eq!(doc.member_level("research", "bob"), Some(GrantLevel::Use));
    let chats = doc.read_chats().unwrap();
    assert_eq!(chats.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["his", "his-child"]);
    assert_eq!(chats[0].member_id.as_deref(), Some("bob"));
    assert_eq!(chats[0].agent_id.as_deref(), Some("research"));
    assert_eq!(chats[1].member_id, None);
    assert_eq!(doc.read_sessions().unwrap().len(), 1);
    assert_eq!(doc.pending_len(), 0);
}

#[test]
fn a_row_taken_from_a_member_is_gone_and_never_sent_back() {
    let mut doc = bob();
    // The agent was taken from him: the room sends what is left, in full.
    let left = vec![row("agentGrants", "finance.bob", json!({"level": "owner"}))];
    assert_eq!(doc.apply_state(8, true, 0, left.clone()), StateOutcome::Replaced);
    assert!(doc.read_agents().is_empty());
    assert!(doc.read_agent_groups().is_empty());
    assert!(doc.read_devices().unwrap().is_empty());
    assert!(doc.read_chats().unwrap().is_empty());
    assert!(doc.read_sessions().unwrap().is_empty());
    assert_eq!(doc.read_agent_grants().len(), 1);
    assert_eq!(doc.member_level("research", "bob"), None);
    assert_eq!(doc.pending_len(), 0);
    assert!(doc.take_pushable().is_empty());
    assert_eq!(doc.cursor(), 8);

    // A room that starts over is believed too, where an owner would fill it
    // again from what it holds.
    assert_eq!(doc.apply_state(2, true, 0, Vec::new()), StateOutcome::Replaced);
    assert!(doc.read_agent_grants().is_empty());
    assert_eq!(doc.pending_len(), 0);
    assert_eq!(doc.cursor(), 2);

    // The same frames at an owner's doc, which sends back what they lack.
    let mut owner = RegistryDoc::new("box");
    owner.apply_state(7, true, 0, bobs_view());
    assert_eq!(owner.pending_len(), 0);
    assert_eq!(owner.apply_state(8, true, 0, left), StateOutcome::Reseeded);
    assert_eq!(owner.pending_ops_len(), bobs_view().len() - 1);
    assert_eq!(owner.read_agents().len(), 1);
    assert_eq!(owner.apply_state(2, true, 0, Vec::new()), StateOutcome::Reseeded);
}

#[test]
fn a_row_the_room_deletes_or_changes_reaches_a_member_as_it_does_an_owner() {
    let mut doc = bob();
    let mut renamed = bobs_view().remove(7);
    renamed.fields.insert("title".into(), json!("Kickoff, again"));
    assert_eq!(doc.apply_state(8, false, 0, vec![renamed]), StateOutcome::Delta);
    assert_eq!(doc.chat("his").unwrap().unwrap().title.as_deref(), Some("Kickoff, again"));
    let gone = RegistryRow::tombstone("chats", "his-child", encode_hlc(1_800_000_000_000, 0, "box"));
    assert!(doc.apply_rows(9, vec![gone]));
    assert!(doc.chat("his-child").unwrap().is_none());
    assert!(doc.chat_deleted("his-child"));
    assert_eq!(doc.read_agents().len(), 1, "what a delta doesn't name stays");
    assert_eq!(doc.pending_len(), 0);
}

#[test]
fn a_member_starts_a_chat_in_the_shape_the_edge_takes() {
    let mut doc = bob();
    doc.start_member_chat("new", "research", Some("a question"), ts(1_700_000_000_000)).unwrap();
    let ops = queued(&doc);
    assert_eq!(ops.len(), 1);
    assert_eq!((ops[0].kind.as_str(), ops[0].id.as_str(), ops[0].op), (KIND_CHATS, "new", OpKind::Upsert));
    // `whole` in the edge's test, less what a member leaves at its default.
    assert_eq!(
        set_of(&ops[0]),
        json!({"id": "new", "agentId": "research", "deviceId": "box", "createdAt": 1_700_000_000_000i64, "title": "a question"})
    );
    assert!(ops[0].clocks.is_none());
    let started = doc.chat("new").unwrap().unwrap();
    assert_eq!((started.agent_id.as_deref(), started.device_id.as_str()), (Some("research"), "box"));
    assert_eq!(started.member_id, None, "the room says whose it is");

    doc.start_member_chat("bare", "research", None, ts(5)).unwrap();
    assert_eq!(set_of(&queued(&doc)[1]), json!({"id": "bare", "agentId": "research", "deviceId": "box", "createdAt": 5}));

    assert_eq!(refusal(doc.start_member_chat("new", "research", None, ts(6))), GuestRefusal::ChatExists);
    assert_eq!(refusal(doc.start_member_chat("his", "research", None, ts(6))), GuestRefusal::ChatExists);
    // Agents he doesn't read: one put away, one never granted, one unknown.
    for agent in ["retired", "finance", "nowhere", ""] {
        let refused = refusal(doc.start_member_chat("other", agent, None, ts(6)));
        assert_eq!(refused, GuestRefusal::NoAgent, "{agent}");
        assert_eq!(refused.to_string(), "a team chat is with one of the team's agents");
    }
    assert_eq!(queued(&doc).len(), 2);
}

#[test]
fn a_member_starts_a_chat_only_with_an_agent_they_may_use_where_it_runs() {
    // Carol reads the agent by everyone's grant, and may not use it.
    let mut carol = RegistryDoc::guest("laptop", "carol");
    let mut view = bobs_view();
    view.retain(|row| row.kind != "chats" && row.kind != "sessions" && !row.id.ends_with(".bob"));
    carol.apply_state(7, true, 0, view);
    let refused = refusal(carol.start_member_chat("new", "research", None, ts(6)));
    assert_eq!(refused, GuestRefusal::NotGranted);
    assert_eq!(refused.to_string(), "this member was not given that agent to use");
    assert_eq!(carol.pending_len(), 0);

    // An agent whose turns run on another of the team's devices is talked
    // to there: an agent lives and runs on the team's devices alone.
    let mut doc = RegistryDoc::guest("phone", "bob");
    let mut view = bobs_view();
    view[2].fields.insert("runDeviceId".into(), json!("tdev-9"));
    doc.apply_state(7, true, 0, view);
    doc.start_member_chat("new", "research", None, ts(6)).unwrap();
    assert_eq!(set_of(&queued(&doc)[0])["deviceId"], json!("tdev-9"));
    let mut elsewhere = chat("elsewhere", "box", Some("research"));
    elsewhere.title = None;
    let refused = refusal(doc.upsert_chat(&elsewhere));
    assert_eq!(refused, GuestRefusal::NotAgentsHost);
    assert_eq!(refused.to_string(), "a team chat runs where its agent does");

    // A chat the room deleted is not made again under its name.
    let mut doc = bob();
    assert!(doc.apply_rows(8, vec![RegistryRow::tombstone("chats", "old", encode_hlc(1_800_000_000_000, 0, "box"))]));
    assert_eq!(refusal(doc.start_member_chat("old", "research", None, ts(6))), GuestRefusal::DeletedChat);

    // Only a member's view starts a member's chat.
    let mut owner = RegistryDoc::new("box");
    owner.apply_state(7, true, 0, team());
    assert!(matches!(owner.start_member_chat("new", "research", None, ts(6)), Err(DocError::Schema(_))));
    assert_eq!(owner.pending_len(), 0);
}

#[test]
fn a_whole_chat_written_by_a_member_carries_only_what_a_member_says() {
    let mut doc = bob();
    // The caller hands over a chat as an owner would write it: a folder,
    // a configuration, a project, a harness session, a name for whose it is.
    doc.upsert_chat(&chat("new", "box", Some("research"))).unwrap();
    let ops = queued(&doc);
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].op, OpKind::Upsert);
    assert_eq!(
        set_of(&ops[0]),
        json!({"id": "new", "agentId": "research", "deviceId": "box", "createdAt": 2_000, "title": "a question", "archived": false})
    );
    let set = ops[0].set.as_ref().unwrap();
    for left_out in ["cwd", "config", "spaceId", "branch", "checkoutId", "harnessSessionId", "roomGen", "lastMessagePreview", "memberId"] {
        assert!(!set.contains_key(left_out), "{left_out} is left out, not cleared");
    }

    // On a chat of theirs that is there, only how they keep it.
    let mut his = chat("his", "box", Some("research"));
    his.title = Some("renamed".into());
    his.archived = true;
    his.last_seen_at = Some(ts(9));
    doc.upsert_chat(&his).unwrap();
    let last = queued(&doc).pop().unwrap();
    assert_eq!((last.id.as_str(), last.op), ("his", OpKind::Upsert));
    assert_eq!(set_of(&last), json!({"title": "renamed", "archived": true, "lastSeenAt": 9}));
    let read = doc.chat("his").unwrap().unwrap();
    assert_eq!((read.title.as_deref(), read.archived, read.member_id.as_deref()), (Some("renamed"), true, Some("bob")));

    // With no agent named, or one he may not use, nothing is written.
    assert_eq!(refusal(doc.upsert_chat(&chat("plain", "box", None))), GuestRefusal::NoAgent);
    assert_eq!(refusal(doc.upsert_chat(&chat("books", "spare", Some("finance")))), GuestRefusal::NoAgent);
    assert_eq!(refusal(doc.upsert_chat(&chat("his-child", "box", Some("research")))), GuestRefusal::NotOwnChat);
    assert_eq!(queued(&doc).len(), 2);
}

#[test]
fn a_member_keeps_their_own_chat_and_writes_no_more_of_it() {
    let mut doc = bob();
    assert!(doc.rename_chat("his", "renamed").unwrap());
    assert!(doc.set_chat_archived("his", true).unwrap());
    assert!(doc.set_chat_seen("his", ts(9)).unwrap());
    assert!(doc.set_chat_sleep("his", Some(ts(10_000)), ts(9_000)).unwrap());
    assert!(doc.wake_chat("his", ts(9_500)).unwrap());
    let ops = queued(&doc);
    // `theirs` in the edge's test: every field a member says of a chat.
    let mut said = BTreeMap::new();
    for op in &ops {
        assert_eq!((op.kind.as_str(), op.id.as_str()), (KIND_CHATS, "his"));
        assert_ne!(op.op, OpKind::Delete);
        said.extend(op.set.clone().unwrap());
    }
    assert_eq!(
        serde_json::to_value(&said).unwrap(),
        json!({"title": "renamed", "archived": true, "lastSeenAt": 9, "sleepUntil": 10_000, "sleptAt": 9_000, "sleepWokeAt": 9_500})
    );
    assert_eq!(said.keys().map(String::as_str).collect::<HashSet<_>>(), MEMBER_CHAT_FIELDS.iter().copied().collect::<HashSet<_>>());

    // A chat that isn't there is no error, as for an owner.
    assert!(!doc.rename_chat("nowhere", "x").unwrap());
    assert!(!doc.delete_chat("nowhere").unwrap());

    // Deleting it deletes its row; its session is the hosting device's.
    let before = queued(&doc).len();
    assert!(doc.delete_chat("his").unwrap());
    let ops = queued(&doc);
    assert_eq!(ops.len(), before + 1);
    let last = ops.last().unwrap();
    assert_eq!((last.kind.as_str(), last.id.as_str(), last.op, &last.set), (KIND_CHATS, "his", OpKind::Delete, &None));
    assert!(doc.chat("his").unwrap().is_none());
    assert_eq!(doc.read_sessions().unwrap().len(), 1);
}

#[test]
fn a_members_doc_refuses_what_is_the_agents_and_its_hosts_to_say_of_a_chat() {
    let mut doc = bob();
    let config = chat("x", "box", None).config.unwrap();
    let context = wavex_proto::ConversationSourceContext {
        checkout_id: "checkout-1".into(),
        repo_root: "/srv/team".into(),
        cwd: "/srv/team".into(),
        branch: "main".into(),
        head_sha: None,
        observed_at: ts(1),
    };
    let task = wavex_proto::ChatTask { assigned_by: Some("chief".into()), ..Default::default() };
    // The fields the edge's test names as kept from a member, by the write
    // that would set each.
    let kept: Vec<(&str, Result<bool, DocError>)> = vec![
        ("cwd", doc.set_chat_cwd("his", "/etc")),
        ("config", doc.set_chat_config("his", &config)),
        ("harnessSessionCwd", doc.set_chat_harness_session("his", "sess-1", "/root", Some("codex"))),
        ("assignedBy", doc.set_chat_task("his", &task)),
        ("taskNeeds", doc.set_chat_needs("his", Some("a decision"))),
        ("branch", doc.set_chat_branch("his", "main")),
        ("roomGen", doc.set_chat_room_gen("his", 3)),
        ("deviceId", doc.set_chat_host("his", "spare")),
        ("agentId", doc.set_chat_agent("his", Some("finance"))),
        ("checkoutId", doc.set_chat_checkout("his", "checkout-1")),
        ("branch", doc.set_chat_source_context("his", &context)),
        ("lastMessageAt", doc.set_chat_last_message("his", "hello", ts(5))),
        ("createdAt", doc.set_chat_activity("his", None, Some(5))),
    ];
    for (field, result) in kept {
        let refused = refusal(result);
        assert_eq!(refused, GuestRefusal::ChatField(field.into()));
        assert_eq!(refused.to_string(), format!("a member does not set a chat's {field}"));
    }
    // What was started from his chat is its host's, not his.
    let refused = refusal(doc.rename_chat("his-child", "mine"));
    assert_eq!((refused.clone(), refused.to_string()), (GuestRefusal::NotOwnChat, "another member's chat".to_owned()));
    assert_eq!(refusal(doc.delete_chat("his-child")), GuestRefusal::NotOwnChat);
    assert_eq!(doc.pending_len(), 0);
    assert_eq!(doc.chat("his").unwrap().unwrap().title.as_deref(), Some("Kickoff"));
}

#[test]
fn a_members_doc_refuses_every_write_that_is_not_a_members() {
    let mut doc = bob();
    let device = Device {
        id: "phone".into(),
        name: "Phone".into(),
        platform: "ios".into(),
        last_seen_at: None,
        created_at: None,
        version: None,
        cursor_sdk_version: None,
        capabilities: Vec::new(),
        placement: Default::default(),
    };
    let space = Space {
        id: "space-1".into(),
        device_id: "box".into(),
        path: "/srv/team".into(),
        name: None,
        git_detected: false,
        git_checked_at: None,
        checkout_id: None,
        repository_id: None,
        github_repo: None,
        icon: None,
        created_at: ts(1),
    };
    let session = Session {
        last_completed_turn: None,
        last_turn_outcome: None,
        terminal_activity: None,
        running_subagents: 0,
        background_tasks: Vec::new(),
        chat_id: "his".into(),
        device_id: "box".into(),
        status: SessionStatus::Idle,
        started_at: None,
        updated_at: ts(1),
        waiting: None,
        blocked_on_wait: false,
    };
    let kind = |kind: &str| GuestRefusal::Kind(kind.into());
    assert_eq!(refusal(doc.upsert_device(&device)), kind("devices"));
    assert_eq!(refusal(doc.rename_device("box", "Mine")), kind("devices"));
    assert_eq!(refusal(doc.delete_device("box")), kind("devices"));
    assert_eq!(refusal(doc.set_device_last_seen("box", ts(1))), kind("devices"));
    assert_eq!(refusal(doc.set_device_placement("box", wavex_proto::DevicePlacement::default())), kind("devices"));
    assert_eq!(refusal(doc.upsert_space(&space)), kind("spaces"));
    assert_eq!(refusal(doc.upsert_session(&session)), kind("sessions"));
    assert_eq!(refusal(doc.set_agent_grant("research", "carol", GrantLevel::Use, ts(1))), kind("agentGrants"));
    assert_eq!(refusal(doc.delete_agent_grant("research", "bob")), kind("agentGrants"));
    assert_eq!(
        refusal(doc.change_sidebar_pin(&wavex_proto::SidebarPinChange::Pin { session_id: "his".into(), after: None, before: None })),
        kind("preferences")
    );
    assert_eq!(refusal(doc.reconcile_sidebar_pins(true)), kind("preferences"));
    let refused = kind("agents");
    assert_eq!(refused.to_string(), "kind agents is not writable by a member");
    assert!(matches!(doc.save_agent(agent("mine", "phone")), Err(SaveAgentError::Doc(DocError::Guest(r))) if r == refused));
    let group = wavex_proto::AgentGroup { id: "mine".into(), name: "Mine".into(), hue: None, lead_agent_id: None, order_key: None, created_at: ts(1) };
    assert!(matches!(doc.save_agent_group(group), Err(SaveAgentError::Doc(DocError::Guest(r))) if r == kind("agentGroups")));
    let workspace = WorkspaceState { devices: vec![device], spaces: Vec::new(), chats: Vec::new(), sessions: Vec::new() };
    assert_eq!(refusal(doc.seed_from_workspace(&workspace)), kind("devices"));

    // The writes whose signature has no error to give say they did nothing.
    assert!(!doc.set_agent_archived("research", true));
    assert!(!doc.set_agent_main_chat("research", Some("his")));
    assert!(!doc.set_agent_run_device("research", Some("spare")));
    assert!(!doc.delete_agent("research"));
    assert!(!doc.delete_agent_group("desk"));
    doc.set_cloud_agent_choice("codex", CloudAgentChoice::CodeMode, true);
    doc.claim_chat("claimed", Some("/etc"), None, ts(1));
    assert!(doc.chat("claimed").unwrap().is_none());

    assert_eq!(doc.pending_len(), 0, "nothing of it was queued");
    assert!(doc.take_pushable().is_empty());
    assert_eq!(doc.read_agents().len(), 1);
    assert!(!doc.read_agents()[0].archived);
}

#[test]
fn a_members_unsent_writes_outlive_a_full_state() {
    let mut doc = bob();
    doc.start_member_chat("new", "research", Some("a question"), ts(5)).unwrap();
    doc.rename_chat("his", "renamed").unwrap();
    let before = queued(&doc);
    assert_eq!(before.len(), 2);

    // The room sends all of it again, as it does whenever a grant moves.
    assert_eq!(doc.apply_state(8, true, 0, bobs_view()), StateOutcome::Replaced);
    assert_eq!(queued(&doc), before);
    assert_eq!(doc.chat("new").unwrap().unwrap().title.as_deref(), Some("a question"));
    assert_eq!(doc.chat("his").unwrap().unwrap().title.as_deref(), Some("renamed"));

    // Sent and not yet answered, they stay through another one, and through
    // a restart.
    let sent = doc.take_pushable();
    assert_eq!(sent.iter().flat_map(|batch| batch.ops.clone()).collect::<Vec<_>>(), before);
    doc.apply_state(9, true, 0, bobs_view());
    assert_eq!(queued(&doc), before);
    let reloaded = RegistryDoc::guest_from_bytes(&doc.to_bytes().unwrap(), "phone", "bob").unwrap();
    assert_eq!(queued(&reloaded), before);
    assert_eq!(reloaded.chat("new").unwrap().unwrap().agent_id.as_deref(), Some("research"));

    // Still his to write while it is only his own queued start.
    doc.mark_disconnected();
    assert!(doc.rename_chat("new", "a better question").unwrap());
    assert!(doc.set_chat_seen("new", ts(7)).unwrap());

    // The room takes them and says whose the new chat is.
    let mut server: HashMap<(String, String), RegistryRow> =
        bobs_view().into_iter().map(|row| ((row.kind.clone(), row.id.clone()), row)).collect();
    let mut seq = 9;
    for batch in doc.take_pushable() {
        seq += 1;
        let mut touched = Vec::new();
        for op in &batch.ops {
            let key = (op.kind.clone(), op.id.clone());
            let fresh = !server.contains_key(&key);
            let (next, changed) = apply_op(server.get(&key), op);
            let mut next = next.unwrap();
            assert!(changed);
            if fresh {
                next.fields.insert("memberId".into(), json!("bob"));
                next.clocks.insert("memberId".into(), op.hlc.clone());
            }
            next.seq = seq;
            server.insert(key, next.clone());
            touched.push(next);
        }
        assert!(doc.apply_rows(seq, touched));
        assert!(doc.ack_batch(&batch.batch, seq));
    }
    assert_eq!(doc.pending_len(), 0);
    let new = doc.chat("new").unwrap().unwrap();
    assert_eq!((new.title.as_deref(), new.member_id.as_deref(), new.last_seen_at), (Some("a better question"), Some("bob"), Some(ts(7))));
    assert_eq!(doc.chat("his").unwrap().unwrap().title.as_deref(), Some("renamed"));
}

#[test]
fn an_unsent_write_to_a_chat_taken_from_a_member_brings_nothing_back() {
    let mut doc = bob();
    doc.rename_chat("his", "renamed").unwrap();
    let mut left = bobs_view();
    left.retain(|row| row.id != "his");
    doc.apply_state(8, true, 0, left);
    assert_eq!(doc.pending_ops_len(), 1, "the room answers it; the doc doesn't guess");
    assert!(doc.chat("his").unwrap().is_none());
    assert_eq!(doc.read_chats().unwrap().iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["his-child"]);
    // And he writes no more to it.
    assert!(!doc.rename_chat("his", "again").unwrap());
    assert_eq!(doc.pending_ops_len(), 1);
}

#[test]
fn whose_a_chat_is_lands_in_no_operation_from_either_kind_of_doc() {
    fn names_a_member(ops: &[RowOp]) -> bool {
        ops.iter().any(|op| {
            serde_json::to_string(op).unwrap().contains("memberId")
                || op.set.iter().flatten().any(|(key, _)| key == "memberId")
        })
    }
    // An owner's doc, handed a chat that names a member.
    let mut owner = RegistryDoc::new("box");
    let named = chat("chat-1", "box", Some("research"));
    assert_eq!(named.member_id.as_deref(), Some("mallory"));
    owner.upsert_chat(&named).unwrap();
    owner.claim_chat("chat-2", Some("/srv/team"), None, ts(1));
    owner.set_chat_agent("chat-1", Some("research")).unwrap();
    owner.rename_chat("chat-1", "renamed").unwrap();
    owner.set_chat_config("chat-1", named.config.as_ref().unwrap()).unwrap();
    owner.set_chat_seen("chat-1", ts(9)).unwrap();
    let workspace = WorkspaceState { devices: Vec::new(), spaces: Vec::new(), chats: vec![named.clone()], sessions: Vec::new() };
    assert_eq!(owner.seed_from_workspace(&workspace).unwrap(), 1);
    assert!(owner.pending_ops_len() >= 2);
    assert!(!names_a_member(&queued(&owner)));
    assert_eq!(owner.chat("chat-1").unwrap().unwrap().member_id, None);
    // What the room stamped is read, and a re-send of the rows it lacks
    // carries it as the row holds it; no write of this doc's put it there.
    let saved: Value = serde_json::from_slice(&owner.to_bytes().unwrap()).unwrap();
    assert!(!saved.to_string().contains("memberId"));

    // A member's doc, across every write a member has.
    let mut doc = bob();
    doc.start_member_chat("new", "research", Some("a question"), ts(5)).unwrap();
    doc.upsert_chat(&chat("other", "box", Some("research"))).unwrap();
    doc.upsert_chat(&chat("his", "box", Some("research"))).unwrap();
    doc.rename_chat("his", "renamed").unwrap();
    doc.set_chat_archived("his", true).unwrap();
    doc.set_chat_seen("his", ts(9)).unwrap();
    doc.set_chat_sleep("his", Some(ts(10_000)), ts(9_000)).unwrap();
    doc.delete_chat("his").unwrap();
    assert!(doc.pending_ops_len() >= 4);
    assert!(!names_a_member(&queued(&doc)));
    assert!(doc.take_pushable().iter().all(|batch| !serde_json::to_string(batch).unwrap().contains("memberId")));
}

#[test]
fn a_members_view_opens_only_as_what_it_was_saved_as() {
    let mut doc = bob();
    doc.rename_chat("his", "renamed").unwrap();
    let bytes = doc.to_bytes().unwrap();
    let saved: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(saved["guest"], json!("bob"));

    let reloaded = RegistryDoc::guest_from_bytes(&bytes, "phone", "bob").unwrap();
    assert_eq!(reloaded.guest_member(), Some("bob"));
    assert_eq!((reloaded.cursor(), reloaded.pending_len()), (7, 1));
    assert_eq!(reloaded.read_all().unwrap(), doc.read_all().unwrap());
    assert_eq!(reloaded.read_agent_grants(), doc.read_agent_grants());
    let (chained, clean) = RegistryDoc::guest_from_saved(&bytes, &[], &[], "phone", "bob").unwrap();
    assert!(clean && chained.is_guest());

    // As an owner's it would send his view back as its own rows.
    assert!(matches!(RegistryDoc::from_bytes(&bytes, "phone"), Err(DocError::Schema(_))));
    assert!(matches!(RegistryDoc::from_saved(&bytes, &[], &[], "phone"), Err(DocError::Schema(_))));
    // Another member's, and it would show them his chats.
    assert!(matches!(RegistryDoc::guest_from_bytes(&bytes, "phone", "carol"), Err(DocError::Schema(_))));
    // An owner's opened as a member's would drop what the room lacks.
    let own = RegistryDoc::new("phone").to_bytes().unwrap();
    assert!(matches!(RegistryDoc::guest_from_bytes(&own, "phone", "bob"), Err(DocError::Schema(_))));
    assert!(matches!(RegistryDoc::guest_from_saved(&own, &[], &[], "phone", "bob"), Err(DocError::Schema(_))));
    assert!(RegistryDoc::from_bytes(&own, "phone").is_ok());
}

/// The room judges a member's write whole, so one it may refuse (how far
/// they read, once the agent is no longer theirs to use) never travels with
/// one it takes (putting the chat away).
#[test]
fn a_members_writes_of_different_fields_are_sent_apart() {
    let mut doc = bob();
    doc.set_chat_seen("his", ts(5_000)).unwrap();
    doc.set_chat_seen("his", ts(6_000)).unwrap();
    assert_eq!(doc.pending_len(), 1, "the same field folds");
    let seen = doc.batches_writing(KIND_CHATS, "his");
    doc.set_chat_archived("his", true).unwrap();
    assert_eq!(doc.pending_len(), 2);
    let both = doc.batches_writing(KIND_CHATS, "his");
    assert!(seen.is_subset(&both) && both.len() == 2);
    let fields: Vec<Vec<String>> = queued(&doc).iter().map(|op| op.set.iter().flatten().map(|(key, _)| key.clone()).collect()).collect();
    assert_eq!(fields, [vec!["lastSeenAt".to_owned()], vec!["archived".to_owned()]]);
}

#[test]
fn a_members_view_is_never_the_only_copy() {
    let mut doc = bob();
    doc.rename_chat("his", "renamed").unwrap();
    doc.set_local_only(true);
    assert_eq!(doc.pending_len(), 1, "what was queued stays queued");
    doc.apply_state(8, true, 0, bobs_view());
    assert_eq!(doc.chat("his").unwrap().unwrap().title.as_deref(), Some("renamed"));
    doc.set_local_only(false);
    assert_eq!(doc.pending_ops_len(), 1, "and nothing of the view is sent back");
}

#[test]
fn what_an_admin_changes_is_handed_back_and_never_queued() {
    let mut doc = bob();
    let (granted, batches) = doc.unqueued(|doc| doc.set_agent_grant("research", "carol", GrantLevel::Use, ts(4_000)));
    assert_eq!(granted.unwrap().id(), "research.carol");
    assert_eq!(batches.len(), 1);
    assert!(batches[0].batch.starts_with("b-"));
    assert_eq!(batches[0].ops.len(), 1);
    let op = &batches[0].ops[0];
    assert_eq!((op.kind.as_str(), op.id.as_str(), op.op), (KIND_AGENT_GRANTS, "research.carol", OpKind::Upsert));
    assert_eq!(set_of(op), json!({"agentId": "research", "memberId": "carol", "level": "use", "createdAt": 4_000}));
    // The frame the room's `/push` takes: its batch and its ops.
    let frame = serde_json::to_value(&batches[0]).unwrap();
    assert_eq!(frame.as_object().unwrap().keys().collect::<Vec<_>>(), vec!["batch", "ops"]);

    // An existing grant changes by its level alone, and goes by a delete.
    let (_, batches) = doc.unqueued(|doc| doc.set_agent_grant("research", "bob", GrantLevel::Manage, ts(1)).unwrap());
    assert_eq!((batches[0].ops[0].op, set_of(&batches[0].ops[0])), (OpKind::Update, json!({"level": "manage"})));
    let (deleted, batches) = doc.unqueued(|doc| doc.delete_agent_grant("research", "bob").unwrap());
    assert!(deleted);
    assert_eq!((batches[0].ops[0].op, batches[0].ops[0].id.as_str()), (OpKind::Delete, "research.bob"));
    // An agent's row goes the same way.
    let (saved, batches) = doc.unqueued(|doc| doc.save_agent(agent("scout", "box")));
    assert!(saved.is_ok());
    assert_eq!((batches[0].ops[0].kind.as_str(), batches[0].ops[0].id.as_str()), (KIND_AGENTS, "scout"));
    let (nothing, batches) = doc.unqueued(|doc| doc.delete_agent_grant("research", "nobody").unwrap());
    assert!(!nothing && batches.is_empty());

    // None of it is queued or shown until the room sends it, and outside
    // of it a member's doc refuses as before.
    assert_eq!(doc.pending_len(), 0);
    assert_eq!(doc.agent_grant("research", "carol"), None);
    assert_eq!(doc.member_level("research", "bob"), Some(GrantLevel::Use));
    assert!(doc.agent("scout").is_none());
    assert_eq!(refusal(doc.set_agent_grant("research", "carol", GrantLevel::Use, ts(1))), GuestRefusal::Kind("agentGrants".into()));

    // An owner's doc hands back the same, and queues what is asked plainly.
    let mut owner = RegistryDoc::new("box");
    let (_, batches) = owner.unqueued(|doc| doc.set_agent_grant("research", "carol", GrantLevel::See, ts(1)).unwrap());
    assert_eq!((batches.len(), owner.pending_len()), (1, 0));
    owner.set_agent_grant("research", "carol", GrantLevel::See, ts(1)).unwrap();
    assert_eq!(owner.pending_len(), 1);
}

#[test]
fn a_deleted_agent_is_told_by_its_tombstone_alone() {
    let mut doc = RegistryDoc::new("box");
    assert_eq!(doc.apply_state(1, true, 0, team()), StateOutcome::Replaced);
    assert!(!doc.agent_deleted("research") && !doc.agent_deleted("nobody"));
    let mut gone = RegistryRow::tombstone("agents", "research", encode_hlc(1_800_000_000_000, 0, "box"));
    gone.seq = 2;
    doc.apply_rows(2, vec![gone]);
    assert!(doc.agent("research").is_none());
    assert!(doc.agent_deleted("research"));
    assert!(!doc.agent_deleted("finance") && !doc.agent_deleted("nobody"));
}

#[test]
fn a_teams_agent_moves_to_another_device_and_says_where_it_runs_anew() {
    let mut doc = bob();
    let mut research = doc.agent("research").unwrap();
    research.home_device_id = "spare".into();
    research.run_device_id = None;
    let (saved, batches) = doc.unqueued(|doc| doc.save_agent(research.clone()));
    assert_eq!(saved.unwrap().home_device_id, "spare");
    let op = &batches[0].ops[0];
    assert_eq!((op.kind.as_str(), op.id.as_str(), op.op), (KIND_AGENTS, "research", OpKind::Update));
    assert_eq!(set_of(op)["homeDeviceId"], "spare");
    // Where it lives is the team's to change; how it is placed stays.
    let mut placed = doc.agent("research").unwrap();
    placed.place = wavex_proto::AgentPlace::Sandbox;
    let (refused, _) = doc.unqueued(|doc| doc.save_agent(placed));
    assert!(matches!(refused, Err(SaveAgentError::PlaceFixed)));
}

/// Bob's view with a chat the team's device started from his, as the room
/// sends it: saying whose it is and what he is called (`stampHosted`), and
/// without the folder it works in or its harness session (`memberRow`).
fn bob_with_a_started_chat() -> RegistryDoc {
    let mut rows = bobs_view();
    rows.push(row(
        "chats",
        "his-started",
        json!({"id": "his-started", "deviceId": "box", "agentId": "research", "parentChatId": "his", "memberId": "bob", "memberName": "Bob Example", "title": "Sources", "createdAt": 2_500}),
    ));
    let mut doc = RegistryDoc::guest("phone", "bob");
    assert_eq!(doc.apply_state(8, true, 0, rows), StateOutcome::Replaced);
    doc
}

#[test]
fn a_chat_started_from_a_members_is_theirs_to_read_and_to_mark_as_read_only() {
    let mut doc = bob_with_a_started_chat();
    // A row without `cwd` and with `memberName` reads like any other.
    let started = doc.chat("his-started").unwrap().expect("the started chat is read");
    assert_eq!(started.cwd, None);
    assert_eq!(started.harness_session_id, None);
    assert_eq!(started.parent_chat_id.as_deref(), Some("his"));
    assert_eq!(started.member_id.as_deref(), Some("bob"));
    assert_eq!(doc.chat_member_name("his-started").as_deref(), Some("Bob Example"));
    assert_eq!(doc.chat_member_name("his"), None);

    // How far he has read it is his to say, and all he says of it.
    assert!(doc.set_chat_seen("his-started", ts(4_000)).unwrap());
    let ops = queued(&doc);
    assert_eq!(ops.len(), 1);
    assert_eq!((ops[0].id.as_str(), ops[0].op, set_of(&ops[0])), ("his-started", OpKind::Update, json!({"lastSeenAt": 4_000})));

    // Everything else is its host's, in the edge's words.
    let refused = [
        refusal(doc.rename_chat("his-started", "mine")),
        refusal(doc.set_chat_archived("his-started", true)),
        refusal(doc.set_chat_sleep("his-started", Some(ts(10_000)), ts(9_000))),
        refusal(doc.delete_chat("his-started")),
        refusal(doc.set_chat_cwd("his-started", "/etc")),
    ];
    for refused in refused {
        assert_eq!(refused, GuestRefusal::StartedChat);
        assert_eq!(refused.to_string(), "a chat started inside another is its host's");
    }
    assert_eq!(queued(&doc).len(), 1, "a refused write is never queued");
    let kept = doc.chat("his-started").unwrap().unwrap();
    assert_eq!((kept.title.as_deref(), kept.archived), (Some("Sources"), false));

    // Written whole, it carries how far he has read it and nothing else.
    let mut whole = kept.clone();
    whole.title = Some("renamed".into());
    whole.archived = true;
    whole.last_seen_at = Some(ts(5_000));
    doc.upsert_chat(&whole).unwrap();
    let last = queued(&doc).pop().unwrap();
    assert_eq!((last.id.as_str(), set_of(&last)), ("his-started", json!({"lastSeenAt": 5_000})));

    // His own chat beside it stays his to rename, put away and delete.
    assert!(doc.rename_chat("his", "renamed").unwrap());
    assert!(doc.delete_chat("his").unwrap());
}

#[test]
fn a_teams_device_sends_back_only_what_it_hosts_when_the_room_lost_it() {
    // The room the device knew, with rows of another of the team's devices.
    let rows = vec![
        row("devices", "tdev-1", json!({"id": "tdev-1", "name": "Team box", "platform": "linux"})),
        row("devices", "tdev-2", json!({"id": "tdev-2", "name": "Other box", "platform": "linux"})),
        row("agents", "research", json!({"id": "research", "name": "Research", "homeDeviceId": "tdev-1"})),
        row("chats", "mine", json!({"id": "mine", "deviceId": "tdev-1", "createdAt": 1})),
        row("chats", "theirs", json!({"id": "theirs", "deviceId": "tdev-2", "createdAt": 1})),
        row("sessions", "mine", json!({"chatId": "mine", "deviceId": "tdev-1", "status": "idle", "updatedAt": 1})),
        row("sessions", "theirs", json!({"chatId": "theirs", "deviceId": "tdev-2", "status": "idle", "updatedAt": 1})),
    ];
    let mut device = RegistryDoc::new("tdev-1");
    let _ = device.apply_state(9, true, 0, rows.clone());
    // The room went back to before it had any of them.
    let _ = device.apply_state(1, true, 0, Vec::new());
    let mut sent: Vec<(String, String)> = queued(&device).into_iter().map(|op| (op.kind, op.id)).collect();
    sent.sort();
    assert_eq!(
        sent,
        vec![
            ("chats".to_owned(), "mine".to_owned()),
            ("devices".to_owned(), "tdev-1".to_owned()),
            ("sessions".to_owned(), "mine".to_owned()),
        ],
        "a team's device writes nothing of another's, nor the team's agents"
    );

    // A person's own device sends back all it had, as before.
    let mut own = RegistryDoc::new("laptop");
    let _ = own.apply_state(9, true, 0, rows.clone());
    let _ = own.apply_state(1, true, 0, Vec::new());
    assert_eq!(queued(&own).len(), rows.len());
}
