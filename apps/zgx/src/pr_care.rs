//! Desktop bindings for the two PR streams. Dropping a watch releases engine demand.
use std::{cell::RefCell, collections::HashMap, rc::Rc, time::{Duration, Instant}};

use serde_json::{Value as Json, json};
use zgx_script::{ScriptHost, Shared, Value};

use crate::engine::{self, rpc::{Rpc, Watch}};
use crate::plugins::{json_value, value_json};

pub(crate) fn rename(value: Json, snake: bool) -> Json {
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

struct Stream {
    shared: Rc<Shared>,
    method: &'static str,
    params: Option<Json>,
    watch: Option<Watch>,
}

impl Stream {
    fn connect(&mut self, rpc: &Rpc) {
        let Some(params) = self.params.clone() else { return };
        let shared = self.shared.clone();
        let failed = shared.clone();
        self.watch = Some(rpc.watch_ending(self.method, params,
            move |item| {
                shared.set(json_value(&rename(item, true)));
            },
            move |error| {
                if !error.is_empty() {
                    failed.set(json_value(&json!({"error":error})));
                }
            },
        ));
    }
}

/// What the bundled GitHub plugin may ask through `plugin.github.agents`, and nothing else.
const CALLS: [(&str, &str); 10] = [
    ("pr_care.list", "ListPrCare"),
    ("pr_care.set", "SetPrCare"),
    ("pr_care.get_settings", "GetPrCareSettings"),
    ("pr_care.set_settings", "SetPrCareSettings"),
    ("reviews.start", "StartReview"),
    ("reviews.cancel", "CancelReview"),
    ("reviews.triage", "TriageFinding"),
    ("reviews.send", "SendFindings"),
    ("reviews.get_settings", "GetReviewSettings"),
    ("reviews.set_settings", "SetReviewSettings"),
];
const WATCHES: [(&str, &str); 2] = [("pr_care.watch", "WatchPrCare"), ("reviews.watch", "WatchReviews")];
/// A plugin asks again every 30 seconds at most. One that stopped asking no longer looks.
const FORGOTTEN: Duration = Duration::from_secs(120);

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

thread_local! {
    static POLLS: RefCell<Polls> = RefCell::default();
}

pub(crate) fn handles(op: &str) -> bool {
    CALLS.iter().chain(&WATCHES).any(|(name, _)| *name == op)
}

/// Answers one of the plugin's asks. A chat on another of the person's devices is asked for there.
pub(crate) async fn ask(op: &str, args: &Json) -> Result<Json, String> {
    let mut params = rename(args.clone(), false);
    if !params.is_object() { params = json!({}) }
    let host = params["targetDeviceId"].is_null().then(|| params["chatId"].as_str().and_then(crate::chat::host_of)).flatten();
    if let Some(host) = host {
        params["targetDeviceId"] = json!(host);
    }
    if let Some((_, method)) = WATCHES.iter().find(|(name, _)| *name == op) {
        let stop = params.as_object_mut().and_then(|p| p.remove("stop")) == Some(Json::Bool(true));
        return poll(method, params, stop).map(|said| rename(said, true));
    }
    let (_, method) = CALLS.iter().find(|(name, _)| *name == op).ok_or("not supported")?;
    engine::get().call(method, params).await.map(|said| rename(said, true)).map_err(|error| known(&error))
}

/// An engine from before this answers that it doesn't know the method.
pub(crate) fn known(error: &str) -> String {
    if error.to_lowercase().contains("unknown method") { "not supported".into() } else { error.to_owned() }
}

pub(crate) fn poll(method: &'static str, params: Json, stop: bool) -> Result<Json, String> {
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

pub fn install(host: &ScriptHost) {
    for (action, key, method) in [
        ("pr_care.watch", "pr_care", "WatchPrCare"),
        ("reviews.watch", "reviews", "WatchReviews"),
    ] {
        let stream = Rc::new(RefCell::new(Stream {
            shared: Rc::new(host.shared(key, Value::Nil)), method, params: None, watch: None,
        }));
        let weak = Rc::downgrade(&stream);
        engine::get().on_connect(move |rpc| {
            if let Some(stream) = weak.upgrade() {
                stream.borrow_mut().connect(rpc);
            }
        });
        host.action(action, move |args| {
            if crate::plugins::preview::refuse(action).is_err() { return }
            let mut params = rename(value_json(&args), false);
            let stop = params.as_object_mut().and_then(|p| p.remove("stop")) == Some(Json::Bool(true));
            let mut stream = stream.borrow_mut();
            if stop && stream.params.as_ref() != Some(&params) { return }
            stream.watch = None;
            stream.shared.set(Value::Nil);
            stream.params = (!stop).then_some(params);
            if let Some(rpc) = engine::get().current() {
                stream.connect(&rpc);
            }
        });
    }
    for (action, method) in CALLS {
        host.async_action(action, move |args| {
            let allowed = crate::plugins::preview::refuse(action);
            let mut params = rename(value_json(&args), false);
            if !params.is_object() { params = json!({}) }
            async move {
                allowed?;
                let item = engine::get().call(method, params).await.map_err(|error| known(&error))?;
                Ok(json_value(&rename(item, true)))
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_own_asks_pass_through_the_plugin() {
        assert!(handles("pr_care.watch") && handles("reviews.start"));
        for other in ["usage", "reviews.delete", "pr_care", ""] {
            assert!(!handles(other), "{other}");
        }
    }

    #[test]
    fn an_older_engine_reads_as_not_supported() {
        assert_eq!(known("unknown method: WatchPrCare"), "not supported");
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
        // The connection going away keeps what was shown.
        hear("k", 2, None, Some("closed".into()));
        assert_eq!(said("k"), json!("new"));
        assert!(POLLS.with_borrow(|polls| polls.held["k"].ended));
        hear("k", 2, None, Some("unknown method: WatchPrCare".into()));
        assert_eq!(said("k"), json!({ "error": "not supported" }));
        POLLS.with_borrow_mut(|polls| polls.held.clear());
    }
}
