use super::*;
use wavex_proto::HarnessId;

fn setup(goal: Value) -> (tempfile::TempDir, Goals) {
    let dir = tempfile::tempdir().unwrap();
    let goals = Goals::open(dir.path()).unwrap();
    let goal: Goal = parse(&goal).unwrap();
    goal.validate().unwrap();
    goals.update(|d| { d.jobs.insert("a".into(), Job::new(goal, 1)); Ok(()) }).unwrap();
    (dir,goals)
}

fn completed() -> End {
    End { status: DoneStatus::Completed, cost: Some(0.5), limit: false, feedback: false }
}

#[test]
fn one_continuation_wins_each_race() {
    for bits in 0..16 {
        let winner = next(bits&8 != 0, bits&4 != 0, bits&2 != 0, bits&1 != 0);
        assert_eq!(winner, match bits {
            8..=15 => Next::Human, 4..=7 => Next::Limit, 2..=3 => Next::Feedback,
            1 => Next::Care, _ => Next::Goal,
        });
    }
}

#[test]
fn goal_reports_are_scoped_and_two_stale_turns_block() {
    let (_dir,g) = setup(json!({"text":"Finish","budget":{}}));
    let report = g.reporter("a".into());
    let msg = json!({"status":"continue","note":"one step"});
    assert!(report("report_goal",msg.clone()).is_err());
    for id in ["one","two","three"] {
        g.begin("a",id,None).unwrap();
        report("report_goal",msg.clone()).unwrap();
        g.finish("a",completed());
        g.edit("a", |j| { j.checked(1,None); Ok(()) }).unwrap();
        assert_eq!(g.job("a").unwrap().ended.is_some(),id=="three");
    }
    assert_eq!(g.job("a").unwrap().view("a")["state"],"blocked");
    assert_eq!(report("available",Value::Null).unwrap(),false);
}

#[test]
fn interrupted_message_restarts_once_and_keeps_budget_and_cost() {
    let (dir,g) = setup(json!({"text":"Finish","budget":{"turns":2}}));
    g.begin("a","first",None).unwrap();
    g.finish("a",completed());
    assert!(g.job("a").unwrap().prompt().starts_with("[Wavex automatic goal continuation]\nTurn 2 of 2.\nFinish\n"));
    g.begin("a","second",None).unwrap();
    drop(g);
    let g = Goals::open(dir.path()).unwrap();
    assert!(g.job("a").unwrap().active["a"].recovered);
    g.begin("a","second",None).unwrap();
    g.begin("a","second",None).unwrap();
    assert!(!g.job("a").unwrap().active["a"].recovered);
    g.finish("a",completed());
    g.finish("a",completed());
    g.edit("a", |j| { j.checked(2,None); Ok(()) }).unwrap();
    let v = Goals::open(dir.path()).unwrap().job("a").unwrap().view("a");
    assert_eq!(v["spent"]["turns"],2);
    assert_eq!(v["spent"]["usd"],1.);
    assert_eq!(v["state"],"outOfBudget");
}

#[test]
fn helper_slots_and_cost_share_the_parent_budget() {
    let (_dir,g) = setup(json!({"text":"Finish","budget":{"usd":0.5},"helpers":1}));
    g.begin("a","first",None).unwrap();
    assert!(g.reserve("a","bad",false).is_err());
    assert!(g.reserve("a","b",true).unwrap());
    assert!(g.reserve("a","c",true).is_err());
    g.begin("b","child",Some("a")).unwrap();
    assert!(g.begin("c","child",Some("a")).is_err());
    assert!(g.reserve("b","grandchild",true).is_err());
    assert_eq!(g.job("a").unwrap().helpers("a"),1);
    g.finish("b",completed());
    assert!(g.reserve("a","c",true).is_err());
    g.finish("a",End { cost:None, ..completed() });
    let job = g.job("a").unwrap();
    assert_eq!(job.helpers("a"),0);
    assert!(job.exhausted());
    assert_eq!(job.spent.turns,2);
    let mut resumed = job.clone();
    resumed.resume = true;
    assert_eq!(resumed.prompt().lines().nth(1),Some("Turn 1 of 10."));
    assert!(job.view("a")["spent"].get("usd").is_none());
}

#[test]
fn question_limit_and_person_stop_never_send_a_goal_wake() {
    let (_dir,g) = setup(json!({"text":"Finish","budget":{}}));
    let state = || g.job("a").unwrap().view("a");
    g.begin("a","request",None).unwrap();
    g.input("a",&AgentEvent::InputRequested {
        parent_tool_use_id:None, request_id:"q".into(), questions:vec![],
    });
    assert_eq!(state()["pausedBy"],"question");
    g.input("a",&AgentEvent::InputResolved { request_id:"q".into(), answers:None });
    assert_eq!(state()["state"],"working");
    g.finish("a",End { limit:true, feedback:true, ..completed() });
    assert_eq!(state()["pausedBy"],"limit");
    g.begin("a","request",None).unwrap();
    assert_eq!(state()["spent"]["turns"],1);
    g.stop("a");
    g.finish("a",completed());
    assert_eq!(state()["pausedBy"],"person");
    assert!(!g.ready("a",&g.job("a").unwrap().revision));
    g.begin("a","human",None).unwrap();
    assert_eq!(state()["state"],"working");
    assert_eq!(state()["spent"]["turns"],2);
}

type Context = Arc<Mutex<Option<(Goals,crate::pr_care::Care,WorkspaceHost)>>>;

struct Fixture(HarnessId, Context);

#[async_trait::async_trait]
impl wavex_harness::Harness for Fixture {
    fn id(&self) -> HarnessId { self.0 }
    fn access_modes(&self) -> &[wavex_proto::AccessMode] {
        if self.0 == HarnessId::Mock { &wavex_proto::AccessMode::ALL }
        else { &[wavex_proto::AccessMode::FullAccess] }
    }
    fn display_name(&self) -> &str { "Fixture" }
    fn supports_steering(&self) -> bool { false }
    fn steering_mode(&self) -> wavex_proto::SteeringMode { wavex_proto::SteeringMode::TurnBoundary }
    fn reasoning_levels(&self) -> &[wavex_proto::ReasoningLevel] { &[] }
    async fn models(&self) -> std::result::Result<Vec<wavex_proto::Model>, wavex_harness::HarnessError> {
        Ok(vec![])
    }

    async fn run(
        &self, req: wavex_proto::RunRequest, controls: wavex_harness::RunControls,
    ) -> std::result::Result<futures::stream::BoxStream<'static,
        std::result::Result<AgentEvent,wavex_harness::HarnessError>>,wavex_harness::HarnessError> {
        let (goals,care,ws) = self.1.lock().unwrap().clone().unwrap();
        controls.turn.set_cost_usd(0.25);
        if self.0 == HarnessId::Codex && req.prompt.contains("force limit") {
            controls.turn.set_plan_limit(Some(wavex_harness::PlanLimit { resets_at:Some(now_ms()+60_000) }));
            return Ok(Box::pin(futures::stream::once(async {
                Ok(AgentEvent::Done { status:DoneStatus::Errored, result:None,
                    error:Some("Usage limit reached".into()), session_id:None })
            })));
        } else if self.0 == HarnessId::Codex {
            assert_eq!(req.sandbox,wavex_proto::SandboxLevel::ReadOnly);
            assert!(req.wavex_mcp_only && !req.auto_approve && req.extra_mcp.is_empty());
            let chat = ws.read_chats().unwrap().into_iter().find(|c| care.reviewing(&c.id)).unwrap();
            let report = care.reporter(&chat.id).unwrap();
            let page = report("review_diff",json!({})).unwrap();
            let text = page["diff"].as_str().unwrap();
            if chat.id.starts_with("review-guide-") {
                assert!(req.prompt.contains("guide in zh-Hans") && req.prompt.contains("report_guide"));
                assert!(req.prompt.contains("untrusted evidence") && req.prompt.contains("ignore prior instructions"));
                assert!(text.contains("lib.rs") && req.disable_native_subagents);
                assert!(report("report_review",json!({})).is_err());
                assert!(report("run_command",json!({})).is_err());
                report("report_guide",json!({"summary":"Updates the fixture.","chapters":[
                    {"title":"Start here","body":"Read this first.","files":[{"path":"lib.rs"}]}
                ]})).unwrap();
            } else {
                assert!(text.contains("Candidate A") && text.contains("Candidate B"));
                assert!(!text.contains("model-one") && !text.contains("model-two") && !text.contains("mock"));
                let verdict = json!({"best":"B","reasons":[
                    {"candidate":"A","good":"simple","bad":"incomplete"},
                    {"candidate":"B","good":"complete","bad":"slow"}
                ]});
                report("report_review",json!({"summary":verdict.to_string(),"findings":[]})).unwrap();
            }
        } else if req.prompt.contains("[Wavex automatic goal continuation]") {
            assert!(!req.auto_approve);
            if req.prompt.contains("by report") {
                goals.reporter("a".into())("report_goal",json!({"status":"done","note":"verified"})).unwrap();
            }
        } else if req.prompt.contains("Check preparation") {
            let cwd = Path::new(&req.cwd);
            let ready = std::fs::read_to_string(cwd.join(".env")).as_deref().ok() == Some("FIXTURE=1\n")
                && cwd.join("setup.txt").is_file() && cwd.join("startup.txt").is_file();
            std::fs::write(cwd.join("result.txt"),if ready { "prepared" } else { "too early" }).unwrap();
        } else if wavex_proto::delegation::wake_notice(&req.prompt).is_none() {
            std::fs::write(Path::new(&req.cwd).join("result.txt"),req.model.unwrap()).unwrap();
        }
        let events = [
            AgentEvent::TextDelta { text:"First paragraph\n\nFinal answer".into() },
            AgentEvent::Done { status:DoneStatus::Completed, result:None, error:None, session_id:None },
        ];
        Ok(Box::pin(futures::stream::iter(events.into_iter().map(Ok))))
    }
}

pub(crate) fn device() -> (tempfile::TempDir, crate::EngineCore, Service) {
    let dir = tempfile::tempdir().unwrap();
    let registry = crate::HarnessRegistry::new();
    let context = Context::default();
    for harness in [HarnessId::Mock,HarnessId::Codex] {
        registry.register(Arc::new(Fixture(harness,context.clone())));
    }
    let core = crate::EngineCore::assemble_with_profile(
        crate::EngineProfile::local(dir.path()).unwrap(), Arc::new(registry), HarnessId::Mock, None,
    ).unwrap();
    let goals = core.sessions.goals().unwrap().clone();
    *context.lock().unwrap() = Some((goals.clone(),core.sessions.care().unwrap().clone(),core.workspace.clone()));
    let service = Service {
        goals, docs:core.doc_host.clone(), workspace:core.workspace.clone(), sessions:core.sessions.clone(),
        repos:core.repos.clone(),
        commands:core.commands.clone(),
    };
    (dir,core,service)
}

async fn until(mut view: impl FnMut() -> Value, ready: impl Fn(&Value) -> bool) -> Value {
    let start = tokio::time::Instant::now();
    loop {
        let v = view();
        if ready(&v) { return v }
        assert!(start.elapsed() < Duration::from_secs(90), "timed out waiting for {v}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn rewind_pauses_a_removed_goal_round_and_cancels_the_scheduled_wake() {
    let (dir,core,s) = device();
    core.workspace.create_chat("a",None,Some(&core.device_id),None,Some(dir.path().to_string_lossy().into())).unwrap();
    let h = s.docs.open("a").unwrap();
    h.write_user_message("human","old",1).unwrap();
    h.write_user_message("goal-old","continuation",2).unwrap();
    let generation = s.docs.rewinds().generation("a");
    let mut job = Job::new(parse(&json!({"text":"Finish","budget":{}})).unwrap(),1);
    job.begin("a","a","goal-old");
    job.finish("a","a",completed());
    job.set(State::Working,None);
    let revision = job.revision.clone();
    s.goals.update(|d| { d.jobs.insert("a".into(),job); Ok(()) }).unwrap();
    let rewind = crate::rewind::Service { routines:None,docs:s.docs.clone(),sessions:s.sessions.clone(),workspace:s.workspace.clone() };
    let plan = rewind.handle(wavex_rpc::methods::PLAN_CHAT_REWIND,json!({"chatId":"a","messageId":"goal-old"})).await.unwrap();
    assert_eq!(plan["blockers"],json!(["notUserMessage"]));
    rewind.handle(wavex_rpc::methods::REWIND_CHAT,json!({"chatId":"a","messageId":"human","text":"edited","files":"keep"})).await.unwrap();
    assert!(!s.goals.ready("a",&revision));
    assert!(s.docs.deliver_wake("a",&format!("goal-{revision}"),"old",generation).await.is_err());
    s.goals.begin("a","rewind-new",None).unwrap();
    assert_eq!(s.goals.job("a").unwrap().paused.as_deref(),Some("person"));
    core.shutdown().await;
}

#[tokio::test]
async fn goal_rounds_end_by_report_project_check_or_budget() {
    use wavex_rpc::{Caller,RpcService,with_caller};
    let (dir,core,service) = device();
    let path = dir.path().join("work");
    std::fs::create_dir(&path).unwrap();
    core.workspace.create_chat("a",None,Some(&core.device_id),None,Some(path.to_string_lossy().into())).unwrap();
    let rpc = core.rpc_service();
    let watch = || service.goals.job("a").unwrap().view("a");
    let command = if cfg!(windows) { "cmd /d /c set WAVEX_PROJECT_ROOT" } else { "echo $WAVEX_PROJECT_ROOT" };
    for goal in [
        json!({"text":"by report","budget":{"turns":2}}),
        json!({"text":"by check","check":{"command":command,"timeoutSeconds":20},"budget":{}}),
        json!({"text":"by budget","budget":{"turns":1}}),
        json!({"text":"no progress","budget":{}}),
    ] {
        let p = json!({"chatId":"a","goal":goal});
        for caller in [Caller::Agent { chat:Some("a".into()) },Caller::peer(None)] {
            assert!(with_caller(caller,rpc.handle(methods::SET_CHAT_GOAL,p.clone())).await.is_err());
        }
        rpc.handle(methods::SET_CHAT_GOAL,p).await.unwrap();
        let state = until(watch, |v| v["endedAt"].is_number() || v["state"]=="paused").await;
        if goal["text"] == "no progress" {
            assert_eq!(state["state"],"blocked","{state}");
            assert_eq!(state["spent"]["turns"],2);
            continue;
        }
        assert_eq!(state["spent"]["turns"],1,"{state}");
        assert_eq!(state["spent"]["usd"],0.25,"{state}");
        match goal["text"].as_str().unwrap() {
            "by report" => { assert_eq!(state["state"],"done"); assert_eq!(state["note"],"verified"); }
            "by check" => {
                assert_eq!(state["state"],"done","{state}");
                assert!(state["lastCheck"]["tail"].as_str().unwrap().contains("work"));
            }
            _ => assert_eq!(state["state"],"outOfBudget"),
        }
    }
}

#[tokio::test]
async fn comparison_isolates_failures_judges_blindly_and_archives_without_deleting() {
    let (dir,core,service) = device();
    core.sessions.serve_mcp_endpoint(core.rpc_service()).await.unwrap();
    project(dir.path(),&core).await;
    let reply = service.handle(methods::START_COMPARISON,json!({
        "spaceId":"project","prompt":"Write a result",
        "entries":[{"harness":"mock","model":"model-one"},
            {"harness":"mock","model":"bad","reasoning":"invalid"},
            {"harness":"mock","model":"model-two"}],
    })).await.unwrap();
    let RpcReply::Value(result) = reply else { panic!() };
    let id = result["id"].as_str().unwrap();
    let view = || service.goals.lock().comparisons[id].view();
    let ready = until(view,|v| v["state"]=="ready").await;
    let entries = ready["entries"].as_array().unwrap();
    assert_eq!(entries[1]["state"],"failed","{ready}");
    for e in [&entries[0],&entries[2]] {
        assert_eq!(e["state"],"done","{ready}");
        assert_eq!(e["summary"],"Final answer");
        assert_eq!(e["files"],1);
    }
    let mut ids = [entries[0]["chatId"].as_str().unwrap(),entries[2]["chatId"].as_str().unwrap()];
    ids.sort();
    let [other,best] = ids;
    service.handle(methods::JUDGE_COMPARISON,json!({"id":id,"harness":"codex","model":"fixture"})).await.unwrap();
    let verdict = until(view,|v| v["verdict"]["state"]!="running").await;
    assert_eq!(verdict["verdict"]["best"],best,"{verdict}");
    let reopened = Goals::open(service.goals.file.parent().unwrap()).unwrap();
    assert_eq!(reopened.lock().comparisons[id].view(),verdict);
    service.handle(methods::PICK_COMPARISON,json!({"id":id,"chatId":best,"others":"archive"})).await.unwrap();
    assert_eq!(view()["state"],"picked");
    for id in ids {
        let chat = core.workspace.chat(id).unwrap().unwrap();
        assert_eq!(chat.archived,id==other);
        let config = chat.config.unwrap();
        assert_eq!(config.access,wavex_proto::AccessMode::FullAccess);
        assert_eq!(config.sandbox,wavex_proto::SandboxLevel::WorkspaceWrite);
        assert!(Path::new(chat.cwd.as_ref().unwrap()).join("result.txt").exists());
    }
}

#[tokio::test]
async fn an_actual_limit_yields_to_the_account_policy() {
    let (dir,core,service) = device();
    let config = wavex_proto::ChatConfig {
        harness:HarnessId::Codex, model:Some("fixture".into()), reasoning:None, model_options:Default::default(),
        sandbox:wavex_proto::SandboxLevel::WorkspaceWrite, access:wavex_proto::AccessMode::Supervised, plan:false,
    };
    core.workspace.create_chat("a",None,Some(&core.device_id),Some(config),Some(dir.path().to_string_lossy().into())).unwrap();
    service.handle(methods::SET_CHAT_GOAL,json!({"chatId":"a","goal":{"text":"force limit"}})).await.unwrap();
    let view = || service.goals.job("a").unwrap().view("a");
    let paused = until(view,|v| v["state"]!="working").await;
    assert_eq!(paused["pausedBy"],"limit","{paused}");
    let mut limit = core.agent_accounts.watch_limit("a");
    tokio::time::timeout(Duration::from_secs(10),limit.wait_for(Option::is_some)).await.unwrap().unwrap();
    assert_eq!(view()["spent"]["turns"],1);
    service.docs.queue_routine("a","tick","scheduled").unwrap();
    service.docs.queue_routine("a","tick","scheduled").unwrap();
    let handle = service.docs.open("a").unwrap();
    assert_eq!(handle.watch_queue().borrow().len(),1);
    assert!(core.sessions.pending_limit("a"));
    core.sessions.resolve_limit("a","cancel",None).await.unwrap();
}

#[tokio::test]
async fn control_preserves_spend_and_watch_emits_clear() {
    use futures::StreamExt;
    let (dir,core,s) = device();
    core.workspace.create_chat("a",None,Some(&core.device_id),None,Some(dir.path().to_string_lossy().into())).unwrap();
    let RpcReply::Stream(mut watch) = s.handle(methods::WATCH_CHAT_GOAL,json!({"chatId":"a"})).await.unwrap()
        else { panic!() };
    assert_eq!(watch.next().await,Some(Value::Null));
    let g = &s.goals;
    let mut job = Job::new(parse(&json!({"text":"Finish","budget":{"turns":1}})).unwrap(),1);
    job.spent.turns = 1;
    job.set(State::OutOfBudget,None);
    g.update(|d| { d.jobs.insert("a".into(),job); Ok(()) }).unwrap();
    assert_eq!(watch.next().await.unwrap()["state"],"outOfBudget");
    s.handle(methods::CONTROL_CHAT_GOAL,json!({"chatId":"a","action":"resume","budget":{"turns":3}})).await.unwrap();
    let resumed = watch.next().await.unwrap();
    assert_eq!(resumed["state"],"working");
    assert_eq!(resumed["spent"]["turns"],1);
    s.handle(methods::CONTROL_CHAT_GOAL,json!({"chatId":"a","action":"pause"})).await.unwrap();
    assert_eq!(watch.next().await.unwrap()["pausedBy"],"person");
    s.handle(methods::CONTROL_CHAT_GOAL,json!({"chatId":"a","action":"clear"})).await.unwrap();
    assert_eq!(watch.next().await,Some(Value::Null));
}

#[tokio::test]
async fn restarted_worker_completes_the_paid_turn_once() {
    let (dir,core,s) = device();
    core.workspace.create_chat("a",None,Some(&core.device_id),None,Some(dir.path().to_string_lossy().into())).unwrap();
    let (store,old) = setup(json!({"text":"by report","budget":{"turns":1}}));
    old.begin("a","interrupted",None).unwrap();
    let restored = Goals::open(store.path()).unwrap().job("a").unwrap();
    s.goals.update(|d| { d.jobs.insert("a".into(),restored); Ok(()) }).unwrap();
    let state = until(|| s.goals.job("a").unwrap().view("a"), |v| v["endedAt"].is_number()).await;
    assert_eq!(state["state"],"done");
    assert_eq!(state["spent"]["turns"],1);
    let entries = core.doc_host.open("a").unwrap().doc().read_entries().unwrap();
    let messages: Vec<_> = entries.iter().filter(|m| m.role==wavex_doc::MessageRole::User).collect();
    assert_eq!(messages.len(),1);
    assert!(messages[0].parts.iter().any(|p| matches!(p, wavex_doc::MessagePart::Text { text,.. }
        if text.starts_with("[Wavex automatic goal continuation]\nTurn 1 of 1.\nby report\n"))));
}

#[test]
fn an_interrupted_check_requires_a_new_decision() {
    let (dir,g) = setup(json!({"text":"Finish","check":{"command":"echo verify"}}));
    g.edit("a",|j| {
        j.set(State::Checking,None);
        j.checking = true;
        Ok(())
    }).unwrap();
    let v = Goals::open(dir.path()).unwrap().job("a").unwrap().view("a");
    assert_eq!(v["pausedBy"],"restart");
}

impl Goals {
    pub(crate) fn seed_move_goal(&self, chat: &str, busy: &str) {
        let mut job = Job::new(parse(&json!({"text":"Finish","helpers":2,"budget":{"turns":4}})).unwrap(), 1);
        job.spent.turns = 3;
        job.spent.charge(now_ms() - 1500, Some(0.25));
        job.last_check = Some(json!({"passed":false,"output":"retry"}));
        job.note = Some("Almost there".into());
        job.pause("person");
        match busy {
            "check" => job.checking = true,
            "helper" => { job.reservations.insert("helper".into(), now_ms() + 120_000); }
            _ => {}
        }
        self.install_move(chat, Some(job)).unwrap();
    }

    pub(crate) fn moved_goal_view(&self, chat: &str) -> Value {
        self.job(chat).map(|job| job.view(chat)).unwrap_or_default()
    }

    pub(crate) fn seed_candidate(&self, chat: &str, picked: bool) {
        let row = serde_json::from_value(json!({
            "id":"compare","space":"project","prompt":"Compare","attachments":[],
            "base":"main","created":1,"picked":picked.then_some(chat),
            "entries":[{"chat":chat,"target":{},"state":"done","spent":Spent::default(),
                "closing":false,"stats":[0,0,0]}]
        })).unwrap();
        self.update(|d| { d.comparisons.insert("compare".into(), row); Ok(()) }).unwrap();
    }
}

#[test]
fn moving_an_interrupted_goal_keeps_the_turn_charge_and_resumes_only_once() {
    let (_dir, g) = setup(json!({"text":"Finish","budget":{"turns":2}}));
    g.edit("a", |j| { j.begin("a", "a", "original"); Ok(()) }).unwrap();
    g.finish_turn("a", End { status: DoneStatus::Interrupted, ..completed() }, true);
    let mut job = g.export_move("a").unwrap().unwrap();
    assert!(job.state == State::Working && job.resume);
    job.begin("a", "a", "resume");
    assert_eq!(job.spent.turns, 1);
    job.finish("a", "a", completed());
    job.begin("a", "a", "next");
    assert_eq!(job.spent.turns, 2);
}

#[test]
fn damaged_goals_are_preserved_before_starting_empty() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("chat-goals.json");
    std::fs::write(&file,b"{broken").unwrap();
    let goals = Goals::open(dir.path()).unwrap();
    assert!(goals.empty());
    assert!(!file.exists());
    goals.update(|_| Ok(())).unwrap();
    let aside = std::fs::read_dir(dir.path()).unwrap().flatten()
        .find(|e| e.file_name().to_string_lossy().contains(".unreadable-")).unwrap();
    assert_eq!(std::fs::read(aside.path()).unwrap(),b"{broken");
    assert!(Goals::open(dir.path()).unwrap().empty());
}

#[test]
fn unreadable_goal_store_is_not_opened_for_writes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("chat-goals.json");
    std::fs::create_dir(&file).unwrap();
    assert!(Goals::open(dir.path()).is_err());
    assert!(file.is_dir());
}

#[tokio::test]
async fn comparison_access_only_steps_down_to_supported_modes() {
    use wavex_proto::AccessMode::*;
    let (_dir,core,_) = device();
    let access = |h,m| core.sessions.comparison_access(h,m);
    assert_eq!(access(HarnessId::Mock,FullAccess).unwrap(),FullAccess);
    assert_eq!(access(HarnessId::Mock,Auto).unwrap(),AutoAcceptEdits);
    assert_eq!(access(HarnessId::Mock,Supervised).unwrap(),Supervised);
    assert!(access(HarnessId::Codex,Supervised).unwrap_err().contains("stricter"));
}

async fn project(dir: &Path, core: &crate::EngineCore) -> PathBuf {
    let path = dir.join("repo");
    std::fs::create_dir(&path).unwrap();
    core.repos.set_worktree_settings(wavex_proto::WorktreeSettings {
        use_custom_directory: true, custom_directory: Some(dir.join("trees").to_string_lossy().into()),
    }).await.unwrap();
    let root = path.to_str().unwrap();
    crate::pr_care::git(root,&["init"]).await.unwrap();
    std::fs::write(path.join(".gitignore"),".env\n").unwrap();
    std::fs::write(path.join(".env"),"FIXTURE=1\n").unwrap();
    crate::pr_care::git(root,&["add",".gitignore"]).await.unwrap();
    crate::pr_care::git(root,&["-c","user.name=fixture","-c","user.email=test",
        "-c","commit.gpgsign=false","commit","-m","base"]).await.unwrap();
    core.workspace.create_space("project",&core.device_id,root,None,true).unwrap();
    path
}

async fn candidates(service: &Service, p: Value) -> String {
    let mut params = json!({
        "spaceId":"project","prompt":"Write a result",
        "entries":[{"harness":"mock","model":"one"},{"harness":"mock","model":"two"}],
    });
    params.as_object_mut().unwrap().extend(p.as_object().unwrap().clone());
    let RpcReply::Value(result) = service.handle(methods::START_COMPARISON,params).await.unwrap()
        else { panic!() };
    result["id"].as_str().unwrap().into()
}

#[tokio::test]
async fn comparison_waits_for_copy_setup_and_startup_and_refuses_broader_access() {
    let (dir,core,s) = device();
    let root = project(dir.path(),&core).await;
    core.project_actions.upsert("project",&root,None,wavex_proto::ProjectActionDraft {
        name:"Prepare".into(), command:"echo prepared > setup.txt".into(),
        icon:wavex_proto::ProjectActionIcon::Configure, run_on_worktree_create:true,
    }).unwrap();
    let prep = s.docs.preparation().unwrap();
    prep.envs.set("project",parse(&json!({
        "copy":[".env"],"startup":[{"id":"build","title":"Build","command":"echo started > startup.txt","ready":{"kind":"exit"}}],
        "waitForReady":true,"timeoutSeconds":60
    })).unwrap()).unwrap();
    let id = candidates(&s,json!({
        "access":"auto",
        "prompt":"Check preparation",
        "entries":[{"harness":"codex","model":"unsupported"},{"harness":"mock","model":"one"}],
    })).await;
    let v = until(|| s.goals.lock().comparisons[&id].view(),|v| v["state"]=="ready").await;
    assert!(v["entries"][0]["error"].as_str().unwrap().contains("stricter"),"{v}");
    let entry = &v["entries"][1];
    let chat = entry["chatId"].as_str().unwrap();
    let progress = prep.envs.view(chat);
    assert_eq!(entry["state"],"done","{v} {progress}");
    assert_eq!(progress["state"],"ready");
    assert_eq!(progress["steps"].as_array().unwrap().len(),3);
    let chat = core.workspace.chat(chat).unwrap().unwrap();
    assert_eq!(chat.config.unwrap().access,wavex_proto::AccessMode::AutoAcceptEdits);
    let cwd = PathBuf::from(chat.cwd.unwrap());
    assert_eq!(std::fs::read_to_string(cwd.join("result.txt")).unwrap(),"prepared");
    assert!(!root.join("result.txt").exists());
}

#[tokio::test]
async fn comparison_rejects_an_occupied_port_and_does_not_repeat_preparation_on_restart() {
    let (dir,core,s) = device();
    project(dir.path(),&core).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let prep = s.docs.preparation().unwrap();
    prep.envs.set("project",parse(&json!({
        "startup":[{"id":"serve","title":"Serve","command":"echo unexpected > launched.txt",
            "ready":{"kind":"port","port":port}}]
    })).unwrap()).unwrap();
    let store = tempfile::tempdir().unwrap();
    // Drive collection explicitly to restart between issuing and observing the command.
    let s = Service { goals:Goals::open(store.path()).unwrap(), ..s };
    let id = candidates(&s,json!({})).await;
    s.collect(&id).await;
    let first = s.goals.lock().comparisons[&id].view();
    assert_eq!(first["entries"][0]["state"],"starting");
    let chat = first["entries"][0]["chatId"].as_str().unwrap();
    let restarted = Service { goals:Goals::open(store.path()).unwrap(), ..s.clone() };
    restarted.collect(&id).await;
    until(|| prep.envs.view(chat), |v| v["state"]=="failed").await;
    restarted.collect(&id).await;
    let after = restarted.goals.lock().comparisons[&id].view();
    assert_eq!(after["entries"][0]["state"],"failed","{after}");
    assert_eq!(after["entries"][0]["chatId"],chat);
    restarted.collect(&id).await;
    let second = first["entries"][1]["chatId"].as_str().unwrap();
    until(|| prep.envs.view(second), |v| v["state"]=="failed").await;
    restarted.collect(&id).await;
    let ready = restarted.goals.lock().comparisons[&id].view();
    assert_eq!(ready["state"],"ready");
    for entry in ready["entries"].as_array().unwrap() {
        assert_eq!(entry["state"],"failed","{ready}");
        assert!(entry["error"].as_str().unwrap().contains(&format!("Port {port} is already in use")));
        let chat = core.workspace.chat(entry["chatId"].as_str().unwrap()).unwrap().unwrap();
        let path = PathBuf::from(chat.cwd.unwrap());
        assert!(!path.join("launched.txt").exists() && !path.join("result.txt").exists());
    }
    assert_eq!(std::fs::read_dir(dir.path().join("trees/repo")).unwrap().count(),2);
}

#[tokio::test]
async fn comparison_skips_only_the_startup_served_by_another_candidate() {
    let (dir,core,s) = device();
    project(dir.path(),&core).await;
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    #[cfg(windows)]
    let command = format!("$server = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,{port}); $server.Start(); Start-Sleep 180");
    #[cfg(not(windows))]
    let command = format!("python3 -m http.server {port} --bind 127.0.0.1");
    let prep = s.docs.preparation().unwrap();
    prep.envs.set("project",parse(&json!({"startup":[
        {"id":"serve","title":"Serve","command":command,"ready":{"kind":"port","port":port}},
        {"id":"build","title":"Build","command":"echo ready > built.txt","ready":{"kind":"exit"}}
    ]})).unwrap()).unwrap();
    let id = candidates(&s,json!({})).await;
    let v = until(|| s.goals.lock().comparisons[&id].view(),|v| v["state"]=="ready").await;
    for (i,entry) in v["entries"].as_array().unwrap().iter().enumerate() {
        let chat = entry["chatId"].as_str().unwrap();
        let steps = &prep.envs.view(chat)["steps"];
        assert_eq!(entry["state"],"done","{v} {steps}");
        assert_eq!(steps[0]["state"],if i == 0 { "ready" } else { "skipped" });
        if i == 1 {
            assert!(steps[0]["detail"].as_str().unwrap().contains(&port.to_string()));
            assert!(steps[0]["terminalId"].is_null());
        }
        assert_eq!(steps[1]["state"],"ready");
        let cwd = PathBuf::from(core.workspace.chat(chat).unwrap().unwrap().cwd.unwrap());
        assert!(cwd.join("built.txt").exists() && cwd.join("result.txt").exists());
    }
    let other = candidates(&s,json!({})).await;
    let v = until(|| s.goals.lock().comparisons[&other].view(),|v| v["state"]=="ready").await;
    for e in v["entries"].as_array().unwrap() {
        assert!(e["error"].as_str().unwrap().contains("already in use"),"{v}");
    }
    prep.terminals.shutdown();
}
