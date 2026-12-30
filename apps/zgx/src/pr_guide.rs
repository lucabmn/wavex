//! The guide an agent writes for a pull request (target/polish/VERTRAG-GUIDE.md,
//! `pr-guide-v1`): chapters in the order to read them, run on the device with
//! the project's folder. Only the person starts one; nothing reaches GitHub.
//!
//! Actions: `pr_guide.start {repo, number, project_id?, cwd?, harness?, model?,
//! reasoning?, device?}`, `pr_guide.cancel {repo, number, device?}` and
//! `pr_guide.watch {repo, number, device?, stop?}`, whose answers fill the shared
//! value `pr_guide`, a record keyed `repo#number` (nil until the first answer,
//! `{error}` when the watch failed). Start asks in the interface's language.
//! The bundled GitHub plugin asks the same through its agents call (`handles`,
//! `ask`), which it polls, as it does `reviews.*`.
//!
//! The reviews' host actions (`pr_care.rs`) come with the merge of the PR care
//! branch; these sit beside them until then and fold into that file after it.

use std::{cell::RefCell, collections::HashMap, rc::Rc, time::{Duration, Instant}};

use serde_json::{Map, Value as Json, json};
use zgx_script::{ScriptHost, Shared, Value};

use crate::engine::{self, rpc::{Rpc, Watch}};
use crate::plugins::{json_value, value_json};

const START: &str = "StartPrGuide";
const CANCEL: &str = "CancelPrGuide";
const WATCH: &str = "WatchPrGuide";

/// What the bundled GitHub plugin may ask through `plugin.github.agents`, and nothing else.
const CALLS: [(&str, &str); 2] = [("pr_guide.start", START), ("pr_guide.cancel", CANCEL)];
const WATCHES: [(&str, &str); 1] = [("pr_guide.watch", WATCH)];
/// A plugin asks again every 30 seconds at most. One that stopped asking no longer looks.
const FORGOTTEN: Duration = Duration::from_secs(120);

/// The wire is camelCase, the scripts snake_case.
fn rename(value: Json, snake: bool) -> Json {
    match value {
        Json::Array(rows) => Json::Array(rows.into_iter().map(|row| rename(row, snake)).collect()),
        Json::Object(fields) => Json::Object(fields.into_iter().map(|(key, value)| {
            let mut out = String::new();
            let mut upper = false;
            for c in key.chars() {
                if snake && c.is_ascii_uppercase() {
                    out.push('_');
                    out.push(c.to_ascii_lowercase());
                } else if !snake && c == '_' {
                    upper = true;
                } else {
                    out.push(if upper { c.to_ascii_uppercase() } else { c });
                    upper = false;
                }
            }
            (out, rename(value, snake))
        }).collect()),
        other => other,
    }
}

/// An engine from before the guide answers that it doesn't know the method.
fn known(error: &str) -> String {
    if error.to_lowercase().contains("unknown method") { "not supported".into() } else { error.to_owned() }
}

/// Where a guide is kept: `owner/name#42`.
fn key_of(params: &Json) -> Option<String> {
    let repo = params["repo"].as_str().filter(|r| r.contains('/'))?;
    let number = params["number"].as_u64()
        .or_else(|| params["number"].as_f64().filter(|n| n.fract() == 0.).map(|n| n as u64))
        .filter(|n| *n >= 1)?;
    Some(format!("{repo}#{number}"))
}

thread_local! {
    /// The interface's language ("en", "zh-Hans"), which a new guide is written in.
    static LANGUAGE: RefCell<Option<Rc<Shared>>> = const { RefCell::new(None) };
    static POLLS: RefCell<Polls> = RefCell::default();
}

fn language() -> Option<String> {
    LANGUAGE.with_borrow(|l| l.as_ref().map(|s| crate::auth::text(&s.signal().with_untracked(Value::clone))))
        .filter(|l| !l.is_empty() && l.len() <= 64 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// What the engine is asked: camelCase, the PR's number whole, the language added to a start,
/// and a chat's device named for it. Anything else the script said is left out.
fn params_of(op: &str, args: &Json) -> Result<Json, String> {
    let args = rename(if args.is_object() { args.clone() } else { json!({}) }, false);
    let key = key_of(&args).ok_or("Say which pull request")?;
    let (repo, number) = key.rsplit_once('#').expect("a key has a #");
    let mut params = json!({ "repo": repo, "number": number.parse::<u64>().unwrap_or_default() });
    if op == "pr_guide.start" {
        for field in ["projectId", "cwd", "harness", "model", "reasoning", "language"] {
            if let Some(v) = args[field].as_str().filter(|v| !v.trim().is_empty()) {
                params[field] = json!(v);
            }
        }
        if params["language"].is_null() && let Some(language) = language() {
            params["language"] = json!(language);
        }
    }
    if let Some(device) = args["targetDeviceId"].as_str().filter(|d| !d.is_empty()) {
        params["targetDeviceId"] = json!(device);
    } else if let Some(host) = args["chatId"].as_str().and_then(crate::chat::host_of) {
        params["targetDeviceId"] = json!(host);
    }
    Ok(params)
}

pub(crate) fn handles(op: &str) -> bool {
    CALLS.iter().chain(&WATCHES).any(|(name, _)| *name == op)
}

/// Answers one of the plugin's asks.
pub(crate) async fn ask(op: &str, args: &Json) -> Result<Json, String> {
    let stop = args["stop"].as_bool() == Some(true);
    let params = params_of(op, args)?;
    if let Some((_, method)) = WATCHES.iter().find(|(name, _)| *name == op) {
        return poll(method, params, stop).map(|said| rename(said, true));
    }
    let (_, method) = CALLS.iter().find(|(name, _)| *name == op).ok_or("not supported")?;
    engine::get().call(method, params).await.map(|said| rename(said, true)).map_err(|error| known(&error))
}

/// A watch the plugin polls: it has no shared values, so it asks for the latest one.
struct Polled {
    asked: Instant,
    turn: u64,
    ended: bool,
    said: Json,
    _watch: Option<Watch>,
}

#[derive(Default)]
struct Polls {
    turn: u64,
    held: HashMap<String, Polled>,
}

fn poll(method: &'static str, params: Json, stop: bool) -> Result<Json, String> {
    let key = format!("{method} {params}");
    let now = Instant::now();
    let mut gone = Vec::new();
    let start = POLLS.with_borrow_mut(|polls| {
        let old: Vec<String> = polls.held.iter()
            .filter(|(at, held)| (stop && **at == key) || now.duration_since(held.asked) > FORGOTTEN)
            .map(|(at, _)| at.clone()).collect();
        gone.extend(old.iter().filter_map(|at| polls.held.remove(at)));
        if stop { return None }
        if let Some(held) = polls.held.get_mut(&key) {
            held.asked = now;
            if !held.ended { return None }
        }
        polls.turn += 1;
        Some(polls.turn)
    });
    drop(gone);
    if stop { return Ok(Json::Null) }
    // What was last said stays while a watch that ended is taken up again.
    let said = POLLS.with_borrow(|polls| polls.held.get(&key).map(|held| held.said.clone())).unwrap_or_default();
    if let (Some(turn), Some(rpc)) = (start, engine::get().current()) {
        let (item, end) = (key.clone(), key.clone());
        let watch = rpc.watch_ending(method, params,
            move |said| hear(&item, turn, Some(said), None),
            move |error| hear(&end, turn, None, Some(error)));
        let held = Polled { asked: now, turn, ended: false, said: said.clone(), _watch: Some(watch) };
        let before = POLLS.with_borrow_mut(|polls| polls.held.insert(key, held));
        drop(before);
    }
    match said["error"].as_str() {
        Some("not supported") => Err("not supported".into()),
        _ => Ok(said),
    }
}

/// Only the watch that holds the place may speak: one replaced can still end after it.
fn hear(key: &str, turn: u64, said: Option<Json>, ended: Option<String>) {
    POLLS.with_borrow_mut(|polls| {
        let Some(held) = polls.held.get_mut(key).filter(|held| held.turn == turn) else { return };
        if let Some(said) = said { held.said = said }
        if let Some(error) = ended {
            held.ended = true;
            if !error.is_empty() && error != "closed" { held.said = json!({ "error": known(&error) }) }
        }
    });
}

/// The guides followed for the desktop's own scripts, by `repo#number`.
#[derive(Default)]
struct Follow {
    asked: HashMap<String, Json>,
    watches: HashMap<String, Watch>,
    said: Map<String, Json>,
}

fn connect(state: &Rc<RefCell<Follow>>, shared: &Rc<Shared>, rpc: &Rpc, key: &str) {
    let Some(params) = state.borrow().asked.get(key).cloned() else { return };
    let (heard, ended) = (Rc::downgrade(state), Rc::downgrade(state));
    let (said_to, lost_to) = (shared.clone(), shared.clone());
    let (said_key, lost_key) = (key.to_owned(), key.to_owned());
    let watch = rpc.watch_ending(WATCH, params,
        move |item| {
            if let Some(state) = heard.upgrade() {
                put(&state, &said_to, &said_key, rename(item, true));
            }
        },
        move |error| {
            if let Some(state) = ended.upgrade() && !error.is_empty() && error != "closed" {
                put(&state, &lost_to, &lost_key, json!({ "error": known(&error) }));
            }
        });
    state.borrow_mut().watches.insert(key.to_owned(), watch);
}

fn put(state: &Rc<RefCell<Follow>>, shared: &Shared, key: &str, value: Json) {
    let mut f = state.borrow_mut();
    if !f.asked.contains_key(key) { return }
    if value.is_null() { f.said.remove(key); } else { f.said.insert(key.to_owned(), value); }
    let now = Json::Object(f.said.clone());
    drop(f);
    shared.set(json_value(&now));
}

pub fn install(host: &ScriptHost) {
    LANGUAGE.with_borrow_mut(|l| *l = Some(Rc::new(host.shared("wavex.locale", Value::from("en")))));
    for (action, method) in CALLS {
        host.async_action(action, move |args| {
            let allowed = crate::plugins::preview::refuse(action);
            let params = params_of(action, &value_json(&args));
            async move {
                allowed?;
                let item = engine::get().call(method, params?).await.map_err(|error| known(&error))?;
                Ok(json_value(&rename(item, true)))
            }
        });
    }
    let shared = Rc::new(host.shared("pr_guide", Value::Nil));
    let state = Rc::new(RefCell::new(Follow::default()));
    {
        let (state, shared) = (Rc::downgrade(&state), Rc::downgrade(&shared));
        engine::get().on_connect(move |rpc| {
            if let (Some(state), Some(shared)) = (state.upgrade(), shared.upgrade()) {
                let keys: Vec<String> = state.borrow().asked.keys().cloned().collect();
                for key in keys {
                    connect(&state, &shared, rpc, &key);
                }
            }
        });
    }
    host.action("pr_guide.watch", move |args| {
        let args = value_json(&args);
        let stop = args["stop"].as_bool() == Some(true);
        let Ok(params) = params_of("pr_guide.watch", &args) else { return };
        let Some(key) = key_of(&params) else { return };
        let mut f = state.borrow_mut();
        if !stop && f.asked.get(&key) == Some(&params) && f.watches.contains_key(&key) {
            return;
        }
        f.watches.remove(&key);
        f.said.remove(&key);
        if stop {
            f.asked.remove(&key);
        } else {
            f.asked.insert(key.clone(), params);
        }
        let now = Json::Object(f.said.clone());
        drop(f);
        shared.set(json_value(&now));
        if !stop && let Some(rpc) = engine::get().current() {
            connect(&state, &shared, &rpc, &key);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_own_asks_pass_through_the_plugin() {
        assert!(handles("pr_guide.watch") && handles("pr_guide.start") && handles("pr_guide.cancel"));
        for other in ["pr_guide", "pr_guide.delete", "reviews.start", ""] {
            assert!(!handles(other), "{other}");
        }
    }

    #[test]
    fn a_start_names_its_pull_request_whole_and_only_what_the_engine_takes() {
        let params = params_of("pr_guide.start", &json!({
            "repo": "example/atlas", "number": 42.0, "project_id": "p1", "harness": "codex", "model": " ",
            "language": "zh-Hans", "title": "ignored",
        })).unwrap();
        assert_eq!(params, json!({ "repo": "example/atlas", "number": 42, "projectId": "p1", "harness": "codex", "language": "zh-Hans" }));
        // A cancel and a watch name the pull request only.
        let params = params_of("pr_guide.cancel", &json!({ "repo": "example/atlas", "number": 42, "harness": "codex" })).unwrap();
        assert_eq!(params, json!({ "repo": "example/atlas", "number": 42 }));
        for bad in [json!({ "repo": "atlas", "number": 1 }), json!({ "repo": "example/atlas" }), json!({ "repo": "example/atlas", "number": 0 })] {
            assert!(params_of("pr_guide.watch", &bad).is_err(), "{bad}");
        }
        assert_eq!(key_of(&json!({ "repo": "example/atlas", "number": 42 })).as_deref(), Some("example/atlas#42"));
    }

    #[test]
    fn a_guide_reads_in_snake_case_and_an_older_engine_as_not_supported() {
        let said = rename(json!({ "headSha": "a1", "chapters": [{ "title": "", "files": [{ "path": "a.rs", "lines": [{ "start": 1, "end": 2, "side": "new" }] }] }],
            "previous": { "finishedAt": 3 } }), true);
        assert_eq!(said["head_sha"], "a1");
        assert_eq!(said["previous"]["finished_at"], 3);
        assert_eq!(said["chapters"][0]["files"][0]["lines"][0]["side"], "new");
        assert_eq!(known("unknown method: WatchPrGuide"), "not supported");
        assert_eq!(known("Four reviews are already running"), "Four reviews are already running");
    }

    #[test]
    fn a_polled_watch_keeps_its_latest_word_and_an_older_one_is_not_heard() {
        let held = |turn| Polled { asked: Instant::now(), turn, ended: false, said: Json::Null, _watch: None };
        let said = |key: &str| POLLS.with_borrow(|polls| polls.held[key].said.clone());
        POLLS.with_borrow_mut(|polls| polls.held.insert("k".into(), held(2)));
        hear("k", 1, Some(json!("old")), None);
        assert_eq!(said("k"), Json::Null);
        hear("k", 2, Some(json!("new")), None);
        hear("k", 2, None, Some("closed".into()));
        assert_eq!(said("k"), json!("new"));
        hear("k", 2, None, Some("unknown method: WatchPrGuide".into()));
        assert_eq!(said("k"), json!({ "error": "not supported" }));
        POLLS.with_borrow_mut(|polls| polls.held.clear());
    }
}
