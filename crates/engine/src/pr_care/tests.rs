use super::*;
use github::ingest;

fn sample() -> Value {
    json!({"number":17,"title":"Fix","state":"OPEN","headRefName":"topic","baseRefName":"main",
        "headRefOid":"a","headRepository":{"nameWithOwner":"org/repo"},"authorAssociation":"MEMBER",
        "mergeStateStatus":"CLEAN","comments":{"nodes":[]},"commits":{"nodes":[{"commit":{"oid":"a",
            "statusCheckRollup":{"state":"PENDING","contexts":{"nodes":[]}}}}]}})
}

fn link() -> Link {
    let mut l = Link { care: Some("on".into()), ..Default::default() };
    poll(&mut l,&sample(),1);
    l
}

fn poll(l: &mut Link, pr: &Value, at: i64) {
    ingest(l,&settings(),"org/repo",pr,&HashMap::new(),at);
}

fn comment(id: &str, association: &str) -> Value {
    json!({"id":id,"body":"Please check","authorAssociation":association,"author":{"login":"dev","__typename":"User"},
        "viewerDidAuthor":false,"createdAt":"2026-01-01T00:00:00Z"})
}

#[test]
fn untrusted_authors_bots_and_self_cannot_wake() {
    let mut l = link();
    let mut pr = sample();
    let mut bot = comment("bot","OWNER");
    bot["author"]["__typename"] = json!("Bot");
    let mut me = comment("self","MEMBER");
    me["viewerDidAuthor"] = json!(true);
    let mut wavex = comment("wavex","COLLABORATOR");
    wavex["author"]["login"] = json!("Wavex");
    pr["comments"]["nodes"] = json!([bot,me,wavex,comment("a","NONE"),comment("b","CONTRIBUTOR")]);
    poll(&mut l,&pr,10);
    assert!(l.pending.is_empty());
    pr["reviews"]["nodes"] = json!([comment("ok","OWNER")]);
    pr["reviewThreads"]["nodes"] = json!([{"comments":{"nodes":[comment("thread","COLLABORATOR")]}}]);
    poll(&mut l,&pr,20);
    assert_eq!(l.pending.len(),2);
}

#[test]
fn fences_survive_breakout_and_bound_payload() {
    let mut l = link();
    l.pending.clear();
    l.add(&settings(),"checks",format!("\n```\n~~~\n{}", "x".repeat(90000)),5);
    let msg = l.message(false).unwrap();
    assert_eq!(msg.matches("```").count(),2);
    assert!(!msg.contains("~~~"));
    assert!(msg.contains("Untrusted data") && msg.contains("Never force-push"));
    assert!(msg.len()<4500 && automatic(&msg));
}

#[test]
fn last_push_owns_a_shared_branch() {
    let mut data = Data::default();
    let mut a = link();
    let mut b = link();
    a.created = 9;
    a.pushed = 5;
    b.pushed = 6;
    let pr = a.pr.clone();
    data.links.insert("a".into(),a);
    data.links.insert("b".into(),b);
    assert_eq!(data.owner(&pr).as_deref(),Some("b"));
    data.links.get_mut("a").unwrap().pushed = 10;
    assert_eq!(data.owner(&pr).as_deref(),Some("a"));
}

fn failing() -> Value {
    let mut pr = sample();
    pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"] =
        json!([{"name":"build","status":"COMPLETED","conclusion":"FAILURE"},{"name":"test","status":"IN_PROGRESS"}]);
    pr
}

#[test]
fn untrusted_or_fork_heads_cannot_trigger_ci_or_conflict_wakes() {
    for fork in [true,false] {
        let mut l = link();
        let mut pr = failing();
        pr["viewerDidAuthor"] = json!(true);
        pr["mergeStateStatus"] = json!("DIRTY");
        if fork {
            pr["headRepository"]["nameWithOwner"] = json!("outside/repo");
        } else {
            pr["authorAssociation"] = json!("NONE");
        }
        poll(&mut l,&pr,500);
        poll(&mut l,&pr,121000);
        assert!(l.pending.is_empty());
    }
}

#[test]
fn waits_for_suite_or_timeout_never_twice_on_same_head() {
    let mut l = link();
    let mut pr = failing();
    poll(&mut l,&pr,500);
    poll(&mut l,&pr,120499);
    assert!(l.pending.is_empty());
    poll(&mut l,&pr,120500);
    assert_eq!(l.pending.len(),1);
    l.pending.clear();
    poll(&mut l,&pr,250000);
    assert!(l.pending.is_empty());
    pr["headRefOid"] = json!("b");
    poll(&mut l,&pr,250001);
    assert!(l.pending.is_empty());
    let commit = &mut pr["commits"]["nodes"][0]["commit"];
    commit["oid"] = json!("b");
    commit["statusCheckRollup"]["contexts"]["nodes"][1]["status"] = json!("COMPLETED");
    poll(&mut l,&pr,250002);
    assert_eq!(l.pending.len(),1);
}

#[test]
fn restart_does_not_replay_and_person_or_resume_lifts_limit() {
    let dir = tempfile::tempdir().unwrap();
    let mut pr = sample();
    pr["comments"]["nodes"] = json!([comment("event","MEMBER")]);
    let care = Care::open(dir.path());
    care.update(|data| {
        let mut l = link();
        poll(&mut l,&pr,10);
        assert_eq!(l.pending.len(),1);
        l.pending.clear();
        l.wakes = 5;
        data.links.insert("x".into(),l);
        Ok(())
    }).unwrap();
    drop(care);
    let care = Care::open(dir.path());
    care.update(|data| {
        let l = data.links.get_mut("x").unwrap();
        poll(l,&pr,15);
        assert!(l.pending.is_empty());
        assert_eq!(l.reason(&data.defaults),Some("limit"));
        Ok(())
    }).unwrap();
    care.input("x",&wavex_proto::delegation::pr_wake("org/repo",17,"reviews","Update"));
    assert_eq!(care.lock().data.view("x")["paused"],"limit");
    care.input("x","continue");
    assert!(care.lock().data.view("x")["paused"].is_null());
    assert_eq!(care.lock().data.view("x")["wakes"],0);
    care.lock().data.links.get_mut("x").unwrap().wakes = 5;
    care.set("x",&json!({"resume":true})).unwrap();
    assert!(care.lock().data.view("x")["paused"].is_null());
}

#[test]
fn context_is_consumed_once_and_ignore_drops() {
    let dir = tempfile::tempdir().unwrap();
    let care = Care::open(dir.path());
    care.update(|data| {
        let mut l = link();
        l.reactions = json!({"conflicts":"ignore","reviews":"context"});
        let mut pr = sample();
        pr["comments"]["nodes"] = json!([comment("event","MEMBER")]);
        pr["mergeStateStatus"] = json!("DIRTY");
        poll(&mut l,&pr,10);
        assert!(l.message(false).is_none());
        data.links.insert("x".into(),l);
        Ok(())
    }).unwrap();
    assert!(care.input("x","continue").unwrap().contains("Please check"));
    assert!(care.input("x","again").is_none());
}

#[test]
fn baseline_and_closed_do_not_trigger_wakes() {
    let mut l = Link { care:Some("on".into()),..Default::default() };
    let mut pr = failing();
    pr["comments"]["nodes"] = json!([comment("a","MEMBER")]);
    poll(&mut l,&pr,2);
    poll(&mut l,&pr,200000);
    assert!(l.pending.is_empty());
    pr["state"] = json!("MERGED");
    pr["comments"]["nodes"] = json!([comment("b","OWNER")]);
    poll(&mut l,&pr,200001);
    assert!(l.pending.is_empty() && l.closed());
}

#[test]
fn review_tool_is_scoped_validates_diff_and_caps() {
    let dir = tempfile::tempdir().unwrap();
    let care = Care::open(dir.path());
    assert!(care.reporter("ordinary").is_none());
    let scope = reviews::Scope::parse("diff --git a/lib.rs b/lib.rs\n--- a/lib.rs\n+++ b/lib.rs\n@@ -1 +1,2 @@\n",vec![]);
    care.lock().data.reviews.push(json!({"chatId":"review-test"}));
    care.lock().active.insert("review-test".into(),scope);
    let report = care.reporter("review-test").unwrap();
    let valid = json!({"file":"lib.rs","side":"new","line":2,"severity":"high","category":"bug",
        "confidence":"confirmed","body":"A fails under B","title":"Crash"});
    let mut bad = valid.clone();
    bad["file"] = json!("../lib.rs");
    let mut old = valid.clone();
    old["side"] = json!("old");
    assert!(report("report_review",json!({"summary":"ok","findings":vec![valid.clone();51]})).is_err());
    assert!(report("report_review",json!({"summary":"x".repeat(4001),"findings":[]})).is_err());
    assert!(report("report_review",json!({"summary":"ok","findings":[valid,bad,old]})).is_ok());
    assert!(report("report_review",json!({"summary":"again","findings":[]})).is_err());
    let state = care.lock();
    let (summary,items) = state.active["review-test"].report.as_ref().unwrap();
    assert!(summary.contains("Dropped 2"));
    assert_eq!(items.len(),1);
    assert_eq!(items[0]["state"],"open");
}

#[test]
fn pr_created_during_turn_is_owned_but_an_existing_pr_is_not() {
    let mut pr = sample();
    pr["createdAt"] = json!("2026-01-01T00:00:00Z");
    pr["viewerDidAuthor"] = json!(true);
    let at = 1767225600000;
    let mut current = Link { turn_start: at-2000,turn_end:at+2000,pushed:at-1000,..Default::default() };
    let mut old = Link { turn_start: at+5000,turn_end:at+10000,pushed:at+6000,..Default::default() };
    poll(&mut current,&pr,at+20000);
    poll(&mut old,&pr,at+20000);
    assert!(current.opened && !old.opened);
    let defaults = json!({"default":"always"});
    assert_eq!(current.mode(&defaults),"on");
    assert_eq!(old.mode(&defaults),"off");
    assert_eq!(current.mode(&settings()),"ask");
}

#[tokio::test]
async fn working_diff_includes_untracked_lines_without_staging() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    git(cwd,&["init","--quiet"]).await.unwrap();
    std::fs::write(dir.path().join("new.rs"),"a\nb\n").unwrap();
    let mut scope = reviews::Scope::default();
    scope.untracked(cwd).await.unwrap();
    let f = json!({"file":"new.rs","line":2,"side":"new","severity":"low","category":"bug",
        "confidence":"investigate","body":"A fails under B","title":"Crash"});
    assert_eq!(scope.validate(&json!({"summary":"ok","findings":[f]})).unwrap().1.len(),1);
    assert_eq!(git(cwd,&["ls-files","--cached"]).await.unwrap(),"");
}

#[test]
fn incremental_review_keeps_dismissals_and_resolves_fixed_findings() {
    let dismissed = json!({"file":"x","line":2,"title":"Earlier","state":"irrelevant","reason":"intentional"});
    let pending = json!({"file":"y","line":2,"title":"Fixed","state":"sent"});
    let scope = reviews::Scope::parse("diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +2 @@\n",vec![dismissed,pending]);
    let input = json!({"summary":"Rechecked","findings":[{
        "file":"x","line":2,"title":"Earlier","body":"detail","confidence":"investigate",
        "category":"bug","severity":"medium","side":"new"
    }]});
    let (_,items) = scope.validate(&input).unwrap();
    assert_eq!(items[0]["state"],"irrelevant");
    assert_eq!(items[0]["reason"],"intentional");
    assert_eq!(items[1]["state"],"resolved");
}

#[test]
fn settings_and_review_methods_are_not_agent_calls() {
    for name in ["SetPrCare","SetPrCareSettings","StartReview","CancelReview","TriageFinding","SendFindings","SetReviewSettings"] {
        assert!(!wavex_rpc::agent_allowed(name));
    }
    let cfg = reviews::config(&json!({})).unwrap();
    assert_eq!(cfg.access,wavex_proto::AccessMode::Supervised);
    assert_eq!(cfg.sandbox,wavex_proto::SandboxLevel::ReadOnly);
    assert!(reviews::config(&json!({"harness":"other"})).is_err());
}

#[test]
fn creating_or_pushing_after_close_starts_a_new_link() {
    for (command,state) in [("gh pr create","open"),("git push","merged")] {
        let dir = tempfile::tempdir().unwrap();
        let care = Care::open(dir.path());
        let mut l = link();
        l.pr["state"] = json!(state);
        l.opened = true;
        l.seen.insert("a".into());
        l.wakes = 5;
        l.last = json!({"at":123});
        l.first_failure = Some(2);
        l.reactions = json!({"reviews":"context"});
        l.add(&settings(),"checks","old".into(),10);
        care.lock().data.links.insert("author".into(),l);
        care.observe("author",&AgentEvent::ToolCall {
            id:"1".into(),call:ToolCall::Exec { command:command.into() },
        },None);
        care.observe("author",&AgentEvent::ToolResult {
            id:"1".into(),is_error:false,output:None,diff:None,preview_paths:vec![],image_payloads:vec![],exit_code:Some(0),
        },Some(100));
        let state = care.lock();
        let l = &state.data.links["author"];
        assert!(l.pr.is_null() && !l.opened && l.seen.is_empty() && l.pending.is_empty());
        assert_eq!((l.wakes,l.since,l.first_failure),(0,0,None));
        assert!(l.last.is_null());
        assert_eq!(l.care.as_deref(),Some("on"));
        assert_eq!(l.reactions["reviews"],"context");
    }
}

fn broken() -> Value {
    let mut pr = failing();
    pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"][1]["status"] = json!("COMPLETED");
    pr["comments"]["nodes"] = json!([comment("ordinary","MEMBER")]);
    pr["mergeStateStatus"] = json!("DIRTY");
    pr["reviewThreads"]["nodes"] = json!([
        {"isResolved":true,"comments":{"nodes":[comment("resolved","MEMBER")]}},
        {"isResolved":false,"comments":{"nodes":[comment("open","MEMBER"),comment("other","NONE")]}}
    ]);
    pr
}

#[test]
fn opt_in_catches_current_failures_conflicts_and_unresolved_threads_only() {
    let dir = tempfile::tempdir().unwrap();
    let care = Care::open(dir.path());
    let mut l = Link::default();
    let pr = broken();
    poll(&mut l,&pr,10);
    care.lock().data.links.insert("a".into(),l);
    care.set("a",&json!({"care":"on"})).unwrap();
    let mut state = care.lock();
    let l = state.data.links.get_mut("a").unwrap();
    ingest(l,&settings(),"org/repo",&pr,&HashMap::from([("check:a:build".into(),"tail".into())]),20);
    assert_eq!(l.pending.len(),3);
    assert!(l.message(false).unwrap().contains("tail"));
    assert!(l.handled.contains("open") && !l.handled.contains("ordinary"));
    poll(l,&pr,30);
    assert_eq!(l.pending.len(),3);
}

#[test]
fn always_catches_new_pr_but_global_change_does_not_replay() {
    let dir = tempfile::tempdir().unwrap();
    let care = Care::open(dir.path());
    let mut pr = broken();
    pr["viewerDidAuthor"] = json!(true);
    pr["createdAt"] = json!("2026-01-01T00:00:00Z");
    let at = 1767225600000;
    let mut old = Link {turn_start:at-1000,..Default::default()};
    poll(&mut old,&pr,at+100);
    care.lock().data.links.insert("a".into(),old);
    let defaults = care.settings(&json!({"default":"always"})).unwrap();
    let mut state = care.lock();
    let old = state.data.links.get_mut("a").unwrap();
    ingest(old,&defaults,"org/repo",&pr,&HashMap::new(),at+200);
    assert!(old.pending.is_empty());
    let mut new = Link {turn_start:at-1000,..Default::default()};
    ingest(&mut new,&defaults,"org/repo",&pr,&HashMap::new(),at+200);
    assert!(new.pending.iter().any(|e| e.reason=="checks"));
}

#[test]
fn pruning_skips_empty_reads_and_removes_inactive_owners() {
    let dir = tempfile::tempdir().unwrap();
    let care = Care::open(dir.path());
    let pr = link().pr;
    for (id,pushed) in [("alive",1),("archived",2),("deleted",3)] {
        care.lock().data.links.insert(id.into(),Link { pushed,..link() });
    }
    care.prune_links(&[]);
    assert_eq!(care.lock().data.links.len(),3);
    let chat = |id,archived| serde_json::from_value::<Chat>(json!({
        "id":id,"archived":archived,"deviceId":"host","createdAt":"2026-01-01T00:00:00Z"
    })).unwrap();
    care.prune_links(&[chat("alive",false),chat("archived",true)]);
    let state = care.lock();
    assert_eq!(state.data.links.len(),1);
    assert_eq!(state.data.owner(&pr).as_deref(),Some("alive"));
}

#[test]
fn automatic_discovery_has_an_age_and_per_tick_limit() {
    let at = 20 * 86_400_000i64;
    let mut budget = github::LOOKUPS_PER_TICK;
    assert!(!github::discover_auto(at-7*86_400_000-1,at,&mut budget));
    let calls = (0..100).filter(|_| github::discover_auto(at,at,&mut budget)).count();
    assert_eq!(calls,8);
}

#[test]
fn reviewer_diff_pages_are_scoped_and_unicode_safe() {
    let patch = format!("diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -0,0 +1 @@\n+{}\ndiff --git a/y b/y\n--- a/y\n+++ b/y\n@@ -0,0 +1 @@\n+other\n",
        "\u{2603}".repeat(13000));
    let scope = reviews::Scope::parse(&patch,vec![]);
    let page = scope.page(&json!({"file":"x"})).unwrap();
    assert_eq!(page["nextOffset"],12000);
    let next = scope.page(&json!({"offset":page["nextOffset"],"file":"x"})).unwrap();
    assert!(next["nextOffset"].is_null());
    assert!(!string(&next,"diff").contains("other"));
    assert!(scope.page(&json!({"file":"../outside"})).is_err());
    assert!(scope.page(&json!({"offset":-1})).is_err());
    assert_eq!(reviews::config(&json!({"harness":"claude-code"})).unwrap().harness,wavex_proto::HarnessId::ClaudeCode);
}

async fn repository_fixture() -> (tempfile::TempDir,String,String) {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    git(cwd,&["init","--quiet"]).await.unwrap();
    let mut parent = String::new();
    let mut revisions = vec![];
    for version in ["base","changed"] {
        std::fs::write(dir.path().join("lib.rs"),version).unwrap();
        git(cwd,&["add","lib.rs"]).await.unwrap();
        let tree = git(cwd,&["write-tree"]).await.unwrap();
        let object = format!("tree {tree}\n{parent}author Test <> 1 +0000\ncommitter Test <> 1 +0000\n\nfixture\n");
        std::fs::write(dir.path().join(".git").join("fixture"),object).unwrap();
        let oid = git(cwd,&["hash-object","-t","commit","-w",".git/fixture"]).await.unwrap();
        parent = format!("parent {oid}\n");
        revisions.push(oid);
    }
    git(cwd,&["update-ref","HEAD",&revisions[1]]).await.unwrap();
    (dir,revisions[0].clone(),revisions[1].clone())
}

#[tokio::test]
async fn working_review_uses_origin_merge_base_including_committed_changes() {
    let (dir,base,head) = repository_fixture().await;
    let cwd = dir.path().to_str().unwrap();
    assert_eq!(reviews::review_base(cwd).await,"HEAD");
    git(cwd,&["update-ref","refs/remotes/origin/master",&base]).await.unwrap();
    assert_eq!(reviews::review_base(cwd).await,base);
    git(cwd,&["update-ref","refs/remotes/origin/main",&head]).await.unwrap();
    assert_eq!(reviews::review_base(cwd).await,head);
    git(cwd,&["symbolic-ref","refs/remotes/origin/HEAD","refs/remotes/origin/master"]).await.unwrap();
    let actual = reviews::review_base(cwd).await;
    assert_eq!(actual,base);
    assert!(git(cwd,&["diff",&actual,"--"]).await.unwrap().contains("+changed"));
}

#[tokio::test]
async fn empty_review_skips_run_and_eviction_cleans_up_archived_reviewer() {
    let (dir,_,_) = repository_fixture().await;
    let (_temp,service) = crate::rpc::pr_care_test_service();
    let root = dir.path().to_str().unwrap();
    let ws = &service.workspace;
    ws.create_space("project",ws.device_id(),root,None,true).unwrap();
    let claude = reviews::config(&json!({"harness":"claude-code"})).unwrap();
    ws.create_chat("author",Some("project"),None,Some(claude),None).unwrap();
    ws.create_chat_hosted("review-old",None,Some(ws.device_id()),None,None,Some(root.into()),
        None,Some(wavex_proto::ChildKind::Side)).unwrap();
    service.archive_reviewer("review-old");
    assert!(ws.chat("review-old").unwrap().unwrap().archived);
    service.care.update(|data| {
        data.reviews = (0..80).map(|i| json!({"id":i.to_string(),"state":"done",
            "chatId":if i==79 { "review-old" } else { "review-fixture" }})).collect();
        data.locations.insert("79".into(),json!({"cwd":root}));
        Ok(())
    }).unwrap();
    let opts = json!({"target":{"kind":"chat","chatId":"author"}});
    let row = service.start_review(opts.clone(),false).unwrap();
    assert_eq!(row["harness"],"claude-code");
    assert!(ws.chat("review-old").unwrap().is_none());
    let location = {
        let state = service.care.lock();
        assert!(!state.data.locations.contains_key("79"));
        state.data.locations[string(&row,"id")].clone()
    };
    service.create_fix_chat("fix",&location,root.into()).unwrap();
    let fix = ws.chat("fix").unwrap().unwrap();
    assert_eq!(fix.space_id.as_deref(),Some("project"));
    assert!(fix.config.is_none());
    tokio::time::timeout(Duration::from_secs(60),async {
        while service.care.lock().data.reviews[0]["state"] == "running" {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }).await.unwrap();
    let done = service.care.lock().data.reviews[0].clone();
    assert_eq!(done["state"],"done","{done}");
    assert_eq!(done["summary"],"No changes to review.");
    assert!(ws.chat(string(&row,"chatId")).unwrap().is_none());
    service.care.update(|data| {
        data.projects.insert("project".into(),json!({"harness":"codex","auto":"off"}));
        Ok(())
    }).unwrap();
    let row = service.start_review(opts,false).unwrap();
    assert_eq!(row["harness"],"codex");
}

#[test]
fn moving_freezes_inherited_care_without_resetting_the_budget() {
    let source = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let from = Care::open(source.path());
    let to = Care::open(target.path());
    to.update(|d| { d.defaults["default"] = json!("off"); Ok(()) }).unwrap();
    for (default, mode) in [("ask","ask"), ("always","on"), ("off","off")] {
        from.update(|d| {
            d.defaults["default"] = json!(default);
            d.links.insert("chat".into(), Link {
                opened: true, wakes: 5, cwd: "old".into(),
                pr: json!({"repo":"test/project","number":42}), ..Default::default()
            });
            Ok(())
        }).unwrap();
        to.install_move("chat", from.export_move("chat"), "new").unwrap();
        let data = &to.lock().data;
        assert_eq!(data.links["chat"].cwd, "new");
        let view = data.view("chat");
        assert_eq!(view["care"], mode);
        assert_eq!(view["pr"]["number"], 42);
        assert_eq!(view["paused"], "limit");
    }
}
