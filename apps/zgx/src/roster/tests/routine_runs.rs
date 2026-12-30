//! A routine's history and the check of its trigger, as the pages read them.

use serde_json::json;

use super::super::{check_shown, routine_asked, run_shown, runs_merged, runs_of};

#[test]
fn a_runs_moments_are_seconds_whichever_way_the_engine_says_them() {
    let run = run_shown(&json!({ "id": "r1", "at": "2026-03-02T08:00:00Z", "endedAt": 1_772_438_460_000u64, "status": "done" }));
    assert_eq!((run["at"].as_i64(), run["endedAt"].as_i64()), (Some(1_772_438_400), Some(1_772_438_460)));
    assert!(run_shown(&json!({ "id": "r2", "at": "2026-03-02T08:00:00Z" }))["endedAt"].is_null());
}

#[test]
fn a_watch_replaces_the_list_whole_or_one_run_at_a_time_newest_first() {
    let whole = runs_of(&json!({ "runs": [
        { "id": "a", "at": 100, "status": "done" },
        { "id": "b", "at": 300, "status": "running" },
        { "at": 200 },
    ]}));
    assert_eq!(whole.iter().map(|r| r["id"].as_str().unwrap()).collect::<Vec<_>>(), ["b", "a"]);
    let now = runs_merged(&whole, &json!({ "id": "b", "at": 300, "status": "failed", "error": "The agent stopped" }));
    assert_eq!((now.len(), now[0]["status"].as_str()), (2, Some("failed")));
    let now = runs_merged(&now, &json!({ "id": "c", "at": 400, "status": "skipped", "reason": "cap" }));
    assert_eq!(now[0]["id"], "c");
    assert_eq!(runs_merged(&now, &json!(null)).len(), 3, "nothing heard changes nothing");
    let many: Vec<_> = (0..60).map(|i| json!({ "id": format!("r{i}"), "at": i })).collect();
    assert_eq!(runs_merged(&many.iter().map(super::super::run_shown).collect::<Vec<_>>(), &json!({ "id": "new", "at": 99 })).len(), 50);
}

#[test]
fn a_trigger_check_says_a_known_problem_or_how_many_would_have_matched() {
    assert_eq!(check_shown(&json!({ "ok": true, "recent": 4 })), json!({ "ok": true, "problem": null, "recent": 4 }));
    assert_eq!(check_shown(&json!({ "ok": false, "problem": "signedOut" }))["problem"], "signedOut");
    assert_eq!(check_shown(&json!({ "ok": true, "problem": "noAccess" }))["ok"], false, "a problem is never ok");
    assert!(check_shown(&json!({ "ok": false, "problem": "somethingNew" }))["problem"].is_null());
}

#[test]
fn a_routine_with_a_trigger_goes_to_the_engine_as_written() {
    let asked = routine_asked(json!({
        "id": "r1", "agentId": "ada", "title": "Triage", "prompt": "Look at it.", "target": "task", "enabled": true,
        "schedule": { "kind": "every", "minutes": 5 },
        "trigger": { "kind": "github", "repo": "example/atlas", "events": ["prOpened", "comment"], "branch": "main", "from": "collaborators" },
        "maxRunsPerDay": 20, "overlap": "skip", "next": 1, "last": 2,
    }))
    .unwrap();
    assert_eq!(asked["trigger"]["events"], json!(["prOpened", "comment"]));
    assert_eq!((asked["maxRunsPerDay"].as_u64(), asked["overlap"].as_str()), (Some(20), Some("skip")));
    assert!(asked.get("next").is_none() && asked.get("last").is_none());
}
