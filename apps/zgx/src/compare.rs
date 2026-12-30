//! The same task on several models, side by side (target/polish/VERTRAG-ZIELE.md, part B).
//!
//! `compare.start`: one prompt to 2 to 4 models, each in a chat of its own, in a copy of the project
//! of its own from the same commit. `compare.list`: the comparisons of a project (or all).
//! `compare.watch` / `compare.unwatch`: one comparison as it goes, published under the shared
//! `comparisons` (id → the comparison, absent while unwatched). `compare.diff`: what one entry
//! changed: the engine's `CheckoutDiff` (crates/proto), its patch, files and counts, and whether
//! the patch was cut short. `compare.judge`: a reviewer that reads the changes without knowing
//! which model wrote them. `compare.pick`: go on with one; the others are kept or archived, never
//! deleted.
//!
//! Everything runs on the project's device (`device`, sent on as `targetDeviceId`). An engine
//! without these methods refuses them: the new chat and the sidebar then show nothing of them.
use serde_json::{Value as Json, json};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};
use zgx_script::{ScriptHost, Shared, Value};

use crate::{
    auth::text,
    engine::{
        self,
        rpc::{Rpc, Watch},
    },
};

const STATE: [&str; 3] = ["running", "ready", "picked"];
const ENTRY: [&str; 5] = ["starting", "working", "needsYou", "done", "failed"];
const VERDICT: [&str; 3] = ["running", "done", "failed"];
const OTHERS: [&str; 2] = ["keep", "archive"];
/// The composer's access choices, in the engine's words (as a new chat sends them).
const ACCESS: [(&str, &str); 4] = [("supervised", "supervised"), ("edits", "auto-accept-edits"), ("auto", "auto"), ("full", "full-access")];
/// How many models one comparison takes.
const FEWEST: usize = 2;
const MOST: usize = 4;

/// One comparison watched: by how many views, on which device, what it said last.
#[derive(Default)]
struct Held {
    holders: usize,
    device: Option<String>,
    said: Option<Json>,
    turn: u64,
    watch: Option<Watch>,
}

#[derive(Default)]
struct Comparisons {
    shared: RefCell<Vec<Shared>>,
    held: RefCell<BTreeMap<String, Held>>,
    turns: Cell<u64>,
    listening: Cell<bool>,
}

thread_local! {
    static COMPARISONS: Rc<Comparisons> = Rc::new(Comparisons::default());
}

/// The actions that change something: a plugin's preview may not use them.
pub const WRITING: [&str; 3] = ["compare.start", "compare.judge", "compare.pick"];

pub fn install(host: &ScriptHost) {
    for (action, method) in [
        ("compare.start", "StartComparison"),
        ("compare.list", "ListComparisons"),
        ("compare.diff", "GetComparisonDiff"),
        ("compare.judge", "JudgeComparison"),
        ("compare.pick", "PickComparison"),
    ] {
        host.async_action(action, move |args| {
            let allowed = if WRITING.contains(&action) { crate::plugins::preview::refuse(action) } else { Ok(()) };
            async move {
                allowed?;
                let params = request(method, &args).await?;
                let data = engine::get().call(method, params).await?;
                Ok(match method {
                    "StartComparison" => Value::record([("id", Value::from(data["id"].as_str().unwrap_or_default()))]),
                    "ListComparisons" => script(&json!(
                        data["comparisons"].as_array().or(data.as_array()).into_iter().flatten().map(comparison).collect::<Vec<_>>()
                    )),
                    "GetComparisonDiff" => script(&diff(&data)),
                    _ => Value::Bool(true),
                })
            }
        });
    }

    let c = COMPARISONS.with(Rc::clone);
    c.shared.borrow_mut().push(host.shared("comparisons", c.value()));
    if !c.listening.replace(true) {
        let weak = Rc::downgrade(&c);
        engine::get().on_connect(move |rpc| {
            let Some(c) = weak.upgrade() else { return };
            let ids: Vec<String> = c.held.borrow().keys().cloned().collect();
            for id in ids {
                c.watch(rpc, &id);
            }
        });
    }
    let me = c.clone();
    host.action("compare.watch", move |arg| {
        let field = |key| arg.field(key).map(text).filter(|v| !v.is_empty());
        let Some(id) = field("id") else { return };
        let device = field("device");
        let start = {
            let mut held = me.held.borrow_mut();
            let entry = held.entry(id.clone()).or_default();
            entry.holders += 1;
            let moved = entry.device != device;
            entry.device = device;
            entry.watch.is_none() || moved
        };
        if start {
            if let Some(rpc) = engine::get().current() {
                me.watch(&rpc, &id);
            }
        }
    });
    let me = c.clone();
    host.action("compare.unwatch", move |arg| {
        let id = arg.field("id").map(text).unwrap_or_default();
        let gone = {
            let mut held = me.held.borrow_mut();
            let last = held.get_mut(&id).is_some_and(|entry| {
                entry.holders = entry.holders.saturating_sub(1);
                entry.holders == 0
            });
            if last { held.remove(&id) } else { None }
        };
        if let Some(entry) = gone {
            drop(entry.watch);
            me.publish();
        }
    });
}

impl Comparisons {
    fn watch(&self, rpc: &Rpc, id: &str) {
        let turn = self.turns.get() + 1;
        self.turns.set(turn);
        let device = {
            let mut held = self.held.borrow_mut();
            let Some(entry) = held.get_mut(id) else { return };
            entry.turn = turn;
            entry.device.clone()
        };
        let mut params = json!({ "id": id });
        if let Some(device) = device {
            params["targetDeviceId"] = json!(device);
        }
        let (item, end) = (id.to_string(), id.to_string());
        let watch = rpc.watch_ending(
            "WatchComparison",
            params,
            move |said| COMPARISONS.with(|c| c.say(&item, turn, Some(said))),
            // An engine that doesn't know the method, or a watch that ends: nothing to show.
            move |_| COMPARISONS.with(|c| c.say(&end, turn, None)),
        );
        let before = match self.held.borrow_mut().get_mut(id) {
            Some(entry) => entry.watch.replace(watch),
            None => Some(watch),
        };
        drop(before);
    }

    fn say(&self, id: &str, turn: u64, said: Option<Json>) {
        {
            let mut held = self.held.borrow_mut();
            let Some(entry) = held.get_mut(id) else { return };
            if entry.turn != turn {
                return;
            }
            entry.said = said.filter(|s| s.is_object());
        }
        self.publish();
    }

    fn value(&self) -> Value {
        let mut out = serde_json::Map::new();
        for (id, entry) in self.held.borrow().iter() {
            if let Some(said) = &entry.said {
                out.insert(id.clone(), comparison(said));
            }
        }
        script(&Json::Object(out))
    }

    fn publish(&self) {
        let value = self.value();
        for shared in self.shared.borrow().iter() {
            shared.set(value.clone());
        }
    }
}

fn script(json: &Json) -> Value {
    Value::from_json(&json.to_string()).unwrap_or(Value::Nil)
}

/// A model as the engine knows it: `{ harness, model, reasoning? }`.
fn model_of(v: &Value) -> Option<Json> {
    let field = |key| v.field(key).map(text).filter(|s| !s.is_empty());
    let mut m = json!({ "harness": field("harness")?, "model": field("model")? });
    if let Some(r) = field("reasoning") {
        m["reasoning"] = json!(r);
    }
    Some(m)
}

async fn request(method: &str, args: &Value) -> Result<Json, String> {
    let mut params = params(method, args)?;
    if method == "StartComparison" && let Some(list) = args.field("attachments") {
        let paths = crate::rewind::attachments(list, params["targetDeviceId"].as_str()).await?;
        if !paths.is_empty() {
            params["attachments"] = json!(paths);
        }
    }
    Ok(params)
}

fn params(method: &str, args: &Value) -> Result<Json, String> {
    let arg = |key| args.field(key).map(text).filter(|v| !v.is_empty());
    let mut params = match method {
        "StartComparison" => {
            let entries: Vec<Json> = args.field("entries").map(Value::list).unwrap_or_default().iter().filter_map(model_of).collect();
            if !(FEWEST..=MOST).contains(&entries.len()) {
                return Err(format!("{FEWEST} to {MOST} models"));
            }
            let mut p = json!({
                "spaceId": arg("space").ok_or("no project")?,
                "prompt": arg("prompt").ok_or("nothing to ask")?,
                "entries": entries,
            });
            if let Some(base) = arg("base") {
                p["base"] = json!(base);
            }
            let access = arg("access").and_then(|a| ACCESS.iter().find(|(ours, theirs)| a == *ours || a == *theirs));
            p["access"] = json!(access.map_or("supervised", |(_, wire)| *wire));
            p
        }
        "ListComparisons" => match arg("space") {
            Some(space) => json!({ "spaceId": space }),
            None => json!({}),
        },
        "GetComparisonDiff" => json!({ "id": arg("id").ok_or("no comparison")?, "chatId": arg("chat").ok_or("no chat")? }),
        "JudgeComparison" => {
            let by = model_of(args).ok_or("which model judges")?;
            json!({ "id": arg("id").ok_or("no comparison")?, "harness": by["harness"], "model": by["model"] })
        }
        "PickComparison" => json!({
            "id": arg("id").ok_or("no comparison")?,
            "chatId": arg("chat").ok_or("no chat")?,
            "others": arg("others").as_deref().filter(|o| OTHERS.contains(o)).unwrap_or("keep"),
        }),
        _ => json!({ "id": arg("id").ok_or("no comparison")? }),
    };
    if let Some(device) = arg("device") {
        params["targetDeviceId"] = json!(device);
    }
    Ok(params)
}

fn known<'a>(value: &'a Json, among: &[&'a str], or: &'a str) -> &'a str {
    value.as_str().filter(|v| among.contains(v)).unwrap_or(or)
}

fn number(value: &Json) -> f64 {
    value.as_f64().unwrap_or(0.)
}

fn words(value: &Json) -> Json {
    value.as_str().filter(|s| !s.is_empty()).map_or(Json::Null, |s| json!(s))
}

/// A file's state as ds/badge knows it: a copy is a new file, an unmerged one a conflict.
fn file_status(value: &Json) -> &'static str {
    match value.as_str().unwrap_or_default() {
        "added" | "copied" => "added",
        "deleted" => "deleted",
        "renamed" => "renamed",
        "untracked" => "untracked",
        "unmerged" | "conflict" => "conflict",
        _ => "modified",
    }
}

/// What an entry changed: `CheckoutDiff` (crates/proto, camelCase) in the script's words.
fn diff(data: &Json) -> Json {
    let files: Vec<Json> = data["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["path"].as_str().is_some_and(|p| !p.is_empty()))
        .map(|f| {
            json!({
                "path": f["path"],
                "old_path": words(&f["oldPath"]),
                "status": file_status(&f["status"]),
                "added": number(&f["additions"]),
                "removed": number(&f["deletions"]),
                "binary": f["binary"].as_bool().unwrap_or(false),
            })
        })
        .collect();
    json!({
        "patch": data["patch"].as_str().unwrap_or_default(),
        "files": files,
        "added": number(&data["additions"]),
        "removed": number(&data["deletions"]),
        "truncated": data["truncated"].as_bool().unwrap_or(false),
    })
}

/// `Comparison` in the script's words; times stay milliseconds, cost only where known.
fn comparison(data: &Json) -> Json {
    let entries: Vec<Json> = data["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["chatId"].as_str().is_some_and(|c| !c.is_empty()))
        .map(|e| {
            json!({
                "chat": e["chatId"],
                "harness": words(&e["harness"]),
                "model": words(&e["model"]),
                "reasoning": words(&e["reasoning"]),
                "state": known(&e["state"], &ENTRY, "working"),
                "error": words(&e["error"]),
                "added": number(&e["added"]),
                "removed": number(&e["removed"]),
                "files": number(&e["files"]),
                "minutes": number(&e["minutes"]),
                "usd": e["usd"].as_f64(),
                "summary": words(&e["summary"]),
            })
        })
        .collect();
    let verdict = &data["verdict"];
    let verdict = if verdict.is_object() {
        let reasons: Vec<Json> = verdict["reasons"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["chatId"].as_str().is_some())
            .map(|r| json!({ "chat": r["chatId"], "good": words(&r["good"]), "bad": words(&r["bad"]) }))
            .collect();
        json!({
            "state": known(&verdict["state"], &VERDICT, "running"),
            "harness": words(&verdict["by"]["harness"]),
            "model": words(&verdict["by"]["model"]),
            "best": words(&verdict["best"]),
            "reasons": reasons,
            "error": words(&verdict["error"]),
        })
    } else {
        Json::Null
    };
    json!({
        "id": data["id"],
        "space": words(&data["spaceId"]),
        "title": words(&data["title"]),
        "prompt": words(&data["prompt"]),
        "base": words(&data["base"]),
        "created_at": data["createdAt"].as_f64(),
        "state": known(&data["state"], &STATE, "running"),
        "entries": entries,
        "picked": words(&data["picked"]),
        "verdict": verdict,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavex_proto as proto;

    fn suite(prefix: &str, at_least: usize) {
        let ui = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
        let mut said = Vec::new();
        let report = zgx_script::test_runner::run(&ui, Some(prefix), |outcome| {
            if let Some(failure) = &outcome.failure {
                said.push(format!("{}: {failure}", outcome.name));
            }
        })
        .expect("the suite runs");
        assert!(report.outcomes.len() >= at_least, "only {} tests matched", report.outcomes.len());
        assert_eq!(report.failed(), 0, "{}", said.join("\n"));
    }

    /// `ui/tests/compare*.test.luau`: picking models, the page, the verdict, going on with one, the sidebar.
    #[test]
    fn the_compare_luau_suite_passes() {
        suite("compare:", 10);
    }

    fn model(harness: &str, model: &str) -> Value {
        Value::record([("harness", Value::from(harness)), ("model", Value::from(model))])
    }

    #[test]
    fn comparison_never_sends_a_local_path_to_the_project_device() {
        let start = |file: Value| {
            let args = Value::record([
                ("space", Value::from("atlas")),
                ("prompt", Value::from("x")),
                ("device", Value::from("desk")),
                ("entries", Value::List(vec![model("claude-code", "opus"), model("codex", "gpt-5")].into())),
                ("attachments", Value::List(vec![file].into())),
            ]);
            futures::executor::block_on(request("StartComparison", &args))
        };
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.png");
        assert!(start(Value::from(missing.to_string_lossy().as_ref())).is_err());
        let present = Value::record([("path", Value::from("on-host.png")), ("on_host", Value::Bool(true))]);
        assert_eq!(start(present).unwrap()["attachments"], json!(["on-host.png"]));
    }

    #[test]
    fn a_comparison_starts_with_two_to_four_models_on_the_projects_device() {
        let args = Value::record([
            ("space", Value::from("atlas")),
            ("prompt", Value::from("Make the tests pass")),
            ("entries", Value::List(vec![model("claude-code", "opus"), model("codex", "gpt-5"), Value::record([("harness", Value::from("x"))])].into())),
            ("device", Value::from("desk")),
        ]);
        assert_eq!(
            params("StartComparison", &args).unwrap(),
            json!({
                "spaceId": "atlas", "prompt": "Make the tests pass", "targetDeviceId": "desk",
                "entries": [{ "harness": "claude-code", "model": "opus" }, { "harness": "codex", "model": "gpt-5" }],
                "access": "supervised",
            })
        );
        let one = Value::record([
            ("space", Value::from("atlas")),
            ("prompt", Value::from("x")),
            ("entries", Value::List(vec![model("codex", "gpt-5")].into())),
        ]);
        assert!(params("StartComparison", &one).is_err());
        let five = Value::record([
            ("space", Value::from("atlas")),
            ("prompt", Value::from("x")),
            ("entries", Value::List((0..5).map(|i| model("codex", &format!("m{i}"))).collect::<Vec<_>>().into())),
        ]);
        assert!(params("StartComparison", &five).is_err());
    }

    #[test]
    fn picking_keeps_the_others_unless_archiving_is_asked() {
        let pick = |others: &str| {
            params(
                "PickComparison",
                &Value::record([("id", Value::from("c1")), ("chat", Value::from("a")), ("others", Value::from(others))]),
            )
            .unwrap()
        };
        assert_eq!(pick("archive")["others"], "archive");
        assert_eq!(pick("delete")["others"], "keep");
        let judge = params("JudgeComparison", &Value::record([("id", Value::from("c1")), ("harness", Value::from("codex")), ("model", Value::from("gpt-5"))])).unwrap();
        assert_eq!(judge, json!({ "id": "c1", "harness": "codex", "model": "gpt-5" }));
        assert!(params("JudgeComparison", &Value::record([("id", Value::from("c1"))])).is_err());
        assert_eq!(params("ListComparisons", &Value::Nil).unwrap(), json!({}));
        assert!(params("GetComparisonDiff", &Value::record([("id", Value::from("c1"))])).is_err());
    }

    #[test]
    fn a_comparison_reads_in_the_scripts_words_with_unknown_values_made_safe() {
        let said = comparison(&json!({
            "id": "c1", "spaceId": "atlas", "title": "Make the tests pass", "prompt": "Make the tests pass", "base": "abc",
            "createdAt": 1_893_456_000_000u64, "state": "ready",
            "entries": [
                { "chatId": "a", "harness": "claude-code", "model": "opus", "state": "done", "added": 40, "removed": 3, "files": 4, "minutes": 6.5, "usd": 0.42, "summary": "Fixed it." },
                { "chatId": "b", "harness": "codex", "model": "gpt-5", "state": "dreaming", "error": "" },
                { "harness": "codex" },
            ],
            "verdict": { "state": "done", "by": { "harness": "codex", "model": "gpt-5" }, "best": "a", "reasons": [{ "chatId": "a", "good": "Small", "bad": "" }] },
        }));
        assert_eq!(said["state"], "ready");
        assert_eq!(said["created_at"], 1_893_456_000_000f64);
        let entries = said["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["usd"], 0.42);
        assert_eq!(entries[1]["state"], "working");
        assert_eq!(entries[1]["usd"], Json::Null);
        assert_eq!(entries[1]["error"], Json::Null);
        assert_eq!(said["verdict"]["best"], "a");
        assert_eq!(said["verdict"]["reasons"][0]["bad"], Json::Null);
        assert_eq!(comparison(&json!({ "state": "lost" }))["state"], "running");
        assert_eq!(comparison(&json!({}))["verdict"], Json::Null);
    }

    #[test]
    fn a_comparison_starts_with_the_composers_access_in_the_engines_words() {
        let start = |access: &str| {
            let args = Value::record([
                ("space", Value::from("atlas")),
                ("prompt", Value::from("x")),
                ("entries", Value::List(vec![model("claude-code", "opus"), model("codex", "gpt-5")].into())),
                ("access", Value::from(access)),
            ]);
            params("StartComparison", &args).unwrap()
        };
        assert_eq!(start("supervised")["access"], "supervised");
        assert_eq!(start("edits")["access"], "auto-accept-edits");
        assert_eq!(start("auto")["access"], "auto");
        assert_eq!(start("full")["access"], "full-access");
        assert_eq!(start("full-access")["access"], "full-access");
        assert_eq!(start("root")["access"], "supervised");
        assert_eq!(start("")["access"], "supervised");
    }

    /// `GetComparisonDiff` answers with `CheckoutDiff` from crates/proto, as it serializes.
    #[test]
    fn a_diff_reads_as_the_engines_checkout_diff() {
        let sent = serde_json::to_value(proto::CheckoutDiff {
            checkout_id: "k1".into(),
            device_id: "desk".into(),
            cwd: "/work/atlas".into(),
            patch: "diff --git a/src/zone.ts b/src/zone.ts
@@ -1 +1 @@
-a
+b
".into(),
            files: vec![
                proto::DiffFileSummary { path: "src/zone.ts".into(), old_path: None, status: "modified".into(), additions: 1, deletions: 1, binary: false },
                proto::DiffFileSummary { path: "src/when.ts".into(), old_path: Some("src/date.ts".into()), status: "renamed".into(), additions: 0, deletions: 0, binary: false },
                proto::DiffFileSummary { path: "logo.png".into(), old_path: None, status: "copied".into(), additions: 0, deletions: 0, binary: true },
                proto::DiffFileSummary { path: "merge.ts".into(), old_path: None, status: "unmerged".into(), additions: 2, deletions: 0, binary: false },
            ],
            additions: 3,
            deletions: 1,
            truncated: true,
            checksum: "c".into(),
            updated_at: chrono::Utc::now(),
        })
        .unwrap();
        let d = diff(&sent);
        assert_eq!(d["patch"], sent["patch"]);
        assert_eq!((d["added"].as_f64(), d["removed"].as_f64()), (Some(3.), Some(1.)));
        assert_eq!(d["truncated"], true);
        let files = d["files"].as_array().unwrap();
        assert_eq!(files.len(), 4);
        assert_eq!(files[0], json!({ "path": "src/zone.ts", "old_path": null, "status": "modified", "added": 1., "removed": 1., "binary": false }));
        assert_eq!((files[1]["status"].as_str(), files[1]["old_path"].as_str()), (Some("renamed"), Some("src/date.ts")));
        assert_eq!((files[2]["status"].as_str(), files[2]["binary"].as_bool()), (Some("added"), Some(true)));
        assert_eq!(files[3]["status"], "conflict");
        // Nothing cut short unless it says so; an empty answer is no changes.
        let mut whole = sent.clone();
        whole.as_object_mut().unwrap().remove("truncated");
        assert_eq!(diff(&whole)["truncated"], false);
        assert_eq!(diff(&json!({})), json!({ "patch": "", "files": [], "added": 0., "removed": 0., "truncated": false }));
    }
}
