use super::*;
use wavex_proto::HarnessId;

fn setup(goal: Value) -> (tempfile::TempDir, Goals) {
    let dir = tempfile::tempdir().unwrap();
    let goals = Goals::open(dir.path());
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
    g.begin("a","second",None).unwrap();
    drop(g);
    let g = Goals::open(dir.path());
    assert!(g.job("a").unwrap().active["a"].recovered);
    g.begin("a","second",None).unwrap();
    g.begin("a","second",None).unwrap();
    assert!(!g.job("a").unwrap().active["a"].recovered);
    g.finish("a",completed());
    g.finish("a",completed());
    g.edit("a", |j| { j.checked(2,None); Ok(()) }).unwrap();
    let v = Goals::open(dir.path()).job("a").unwrap().view("a");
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
            assert!(text.contains("Candidate A") && text.contains("Candidate B"));
            assert!(!text.contains("model-one") && !text.contains("model-two") && !text.contains("mock"));
            let verdict = json!({"best":"B","reasons":[
                {"candidate":"A","good":"simple","bad":"incomplete"},
                {"candidate":"B","good":"complete","bad":"slow"}
            ]});
            report("report_review",json!({"summary":verdict.to_string(),"findings":[]})).unwrap();
        } else if req.prompt.contains("[Wavex automatic goal continuation]") {
            assert!(!req.auto_approve);
            if req.prompt.contains("by report") {
                goals.reporter("a".into())("report_goal",json!({"status":"done","note":"verified"})).unwrap();
            }
        } else {
            std::fs::write(Path::new(&req.cwd).join("result.txt"),req.model.unwrap()).unwrap();
        }
        let events = [
            AgentEvent::TextDelta { text:"First paragraph\n\nFinal answer".into() },
            AgentEvent::Done { status:DoneStatus::Completed, result:None, error:None, session_id:None },
        ];
        Ok(Box::pin(futures::stream::iter(events.into_iter().map(Ok))))
    }
}

fn device() -> (tempfile::TempDir, crate::EngineCore, Service) {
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
        repos:crate::repos::Repos::with_worktrees_root(dir.path(),&core.device_id,dir.path().join("trees")),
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
    let path = dir.path().join("repo");
    std::fs::create_dir(&path).unwrap();
    let root = path.to_str().unwrap();
    crate::pr_care::git(root,&["init"]).await.unwrap();
    crate::pr_care::git(root,&["-c","user.name=fixture","-c","user.email=test",
        "-c","commit.gpgsign=false","commit","--allow-empty","-m","base"]).await.unwrap();
    core.workspace.create_space("project",&core.device_id,root,None,true).unwrap();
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
    let reopened = Goals::open(service.goals.file.parent().unwrap());
    assert_eq!(reopened.lock().comparisons[id].view(),verdict);
    service.handle(methods::PICK_COMPARISON,json!({"id":id,"chatId":best,"others":"archive"})).await.unwrap();
    assert_eq!(view()["state"],"picked");
    for id in ids {
        let chat = core.workspace.chat(id).unwrap().unwrap();
        assert_eq!(chat.archived,id==other);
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
    let restored = Goals::open(store.path()).job("a").unwrap();
    s.goals.update(|d| { d.jobs.insert("a".into(),restored); Ok(()) }).unwrap();
    let state = until(|| s.goals.job("a").unwrap().view("a"), |v| v["endedAt"].is_number()).await;
    assert_eq!(state["state"],"done");
    assert_eq!(state["spent"]["turns"],1);
    let entries = core.doc_host.open("a").unwrap().doc().read_entries().unwrap();
    assert_eq!(entries.iter().filter(|m| m.role==wavex_doc::MessageRole::User).count(),1);
}

#[test]
fn an_interrupted_check_requires_a_new_decision() {
    let (dir,g) = setup(json!({"text":"Finish","check":{"command":"echo verify"}}));
    g.edit("a",|j| {
        j.set(State::Checking,None);
        j.checking = true;
        Ok(())
    }).unwrap();
    let v = Goals::open(dir.path()).job("a").unwrap().view("a");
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
