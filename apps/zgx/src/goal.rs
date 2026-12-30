//! A chat's goal with a budget (target/polish/VERTRAG-ZIELE.md, part A).
//!
//! `goal.set`: what should be true at the end, an optional command that says so, and how many turns
//! (and minutes, dollars, helpers) it may take. `goal.control`: pause, resume (with more budget) or clear.
//! `goal.watch` / `goal.unwatch`: the chat's goal as it goes, published under the shared `chat_goals`
//! (chat id → the goal, absent while there is none).
//!
//! Everything runs on the chat's device (`device`, sent on as `targetDeviceId`). An engine without
//! these methods refuses them: the composer, the palette and the chat then show nothing of them.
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

const STATE: [&str; 6] = ["working", "checking", "paused", "done", "blocked", "outOfBudget"];
const PAUSED_BY: [&str; 5] = ["person", "question", "error", "limit", "restart"];
const CONTROL: [&str; 3] = ["pause", "resume", "clear"];
pub const MAX_TEXT: usize = 2000;
pub const MAX_TURNS: f64 = 50.;
pub const TURNS: f64 = 10.;
pub const MAX_HELPERS: f64 = 8.;

/// One chat watched: by how many views, on which device, what it said last.
#[derive(Default)]
struct Held {
    holders: usize,
    device: Option<String>,
    said: Option<Json>,
    turn: u64,
    watch: Option<Watch>,
}

#[derive(Default)]
struct Goals {
    shared: RefCell<Vec<Shared>>,
    held: RefCell<BTreeMap<String, Held>>,
    turns: Cell<u64>,
    listening: Cell<bool>,
}

thread_local! {
    static GOALS: Rc<Goals> = Rc::new(Goals::default());
}

pub fn install(host: &ScriptHost) {
    for (action, method) in [("goal.set", "SetChatGoal"), ("goal.control", "ControlChatGoal")] {
        host.async_action(action, move |args| {
            let params = params(method, &args);
            // A plugin's preview may look, but sets no goal.
            let allowed = crate::plugins::preview::refuse(action);
            async move {
                allowed?;
                let params = params?;
                engine::get().call(method, params).await?;
                Ok(Value::Bool(true))
            }
        });
    }

    let g = GOALS.with(Rc::clone);
    g.shared.borrow_mut().push(host.shared("chat_goals", g.value()));
    if !g.listening.replace(true) {
        let weak = Rc::downgrade(&g);
        engine::get().on_connect(move |rpc| {
            let Some(g) = weak.upgrade() else { return };
            let chats: Vec<String> = g.held.borrow().keys().cloned().collect();
            for chat in chats {
                g.watch(rpc, &chat);
            }
        });
    }
    let me = g.clone();
    host.action("goal.watch", move |arg| {
        let field = |key| arg.field(key).map(text).filter(|v| !v.is_empty());
        let Some(chat) = field("chat") else { return };
        let device = field("device");
        let start = {
            let mut held = me.held.borrow_mut();
            let entry = held.entry(chat.clone()).or_default();
            entry.holders += 1;
            let moved = entry.device != device;
            entry.device = device;
            entry.watch.is_none() || moved
        };
        if start {
            if let Some(rpc) = engine::get().current() {
                me.watch(&rpc, &chat);
            }
        }
    });
    let me = g.clone();
    host.action("goal.unwatch", move |arg| {
        let chat = arg.field("chat").map(text).unwrap_or_default();
        let gone = {
            let mut held = me.held.borrow_mut();
            let last = held.get_mut(&chat).is_some_and(|entry| {
                entry.holders = entry.holders.saturating_sub(1);
                entry.holders == 0
            });
            if last { held.remove(&chat) } else { None }
        };
        if let Some(entry) = gone {
            drop(entry.watch);
            me.publish();
        }
    });
}

impl Goals {
    fn watch(&self, rpc: &Rpc, chat: &str) {
        let turn = self.turns.get() + 1;
        self.turns.set(turn);
        let device = {
            let mut held = self.held.borrow_mut();
            let Some(entry) = held.get_mut(chat) else { return };
            entry.turn = turn;
            entry.device.clone()
        };
        let mut params = json!({ "chatId": chat });
        if let Some(device) = device {
            params["targetDeviceId"] = json!(device);
        }
        let (item, end) = (chat.to_string(), chat.to_string());
        let watch = rpc.watch_ending(
            "WatchChatGoal",
            params,
            move |said| GOALS.with(|g| g.say(&item, turn, Some(said))),
            // An engine that doesn't know the method, or a watch that ends: nothing to show.
            move |_| GOALS.with(|g| g.say(&end, turn, None)),
        );
        let before = match self.held.borrow_mut().get_mut(chat) {
            Some(entry) => entry.watch.replace(watch),
            None => Some(watch),
        };
        drop(before);
    }

    fn say(&self, chat: &str, turn: u64, said: Option<Json>) {
        {
            let mut held = self.held.borrow_mut();
            let Some(entry) = held.get_mut(chat) else { return };
            if entry.turn != turn {
                return;
            }
            // `null`: the chat has no goal.
            entry.said = said.filter(|s| s.is_object());
        }
        self.publish();
    }

    fn value(&self) -> Value {
        let mut out = serde_json::Map::new();
        for (chat, entry) in self.held.borrow().iter() {
            if let Some(said) = &entry.said {
                out.insert(chat.clone(), chat_goal(chat, said));
            }
        }
        Value::from_json(&Json::Object(out).to_string()).unwrap_or(Value::Nil)
    }

    fn publish(&self) {
        let value = self.value();
        for shared in self.shared.borrow().iter() {
            shared.set(value.clone());
        }
    }
}

fn number(args: &Value, key: &str) -> Option<f64> {
    args.field(key).and_then(Value::as_f64).filter(|n| n.is_finite())
}

/// The budget as the engine reads it: turns 1 to 50 (10 unless given), minutes and dollars only when above nothing.
fn budget(args: &Value) -> Json {
    let turns = number(args, "turns").map_or(TURNS, |t| t.round().clamp(1., MAX_TURNS));
    let mut b = json!({ "turns": turns as u64 });
    if let Some(m) = number(args, "minutes").filter(|m| *m > 0.) {
        b["minutes"] = json!(m.round() as u64);
    }
    if let Some(usd) = number(args, "usd").filter(|u| *u > 0.) {
        b["usd"] = json!(usd);
    }
    b
}

fn params(method: &str, args: &Value) -> Result<Json, String> {
    let arg = |key| args.field(key).map(text).filter(|v| !v.trim().is_empty());
    let chat = arg("chat").ok_or("no chat")?;
    let mut params = match method {
        "SetChatGoal" => {
            let words = arg("text").ok_or("no goal")?;
            let words: String = words.trim().chars().take(MAX_TEXT).collect();
            let mut goal = json!({ "text": words, "budget": budget(args) });
            // The person's command only: an agent never sets one (the script sends it from the dialog).
            if let Some(command) = arg("command") {
                let mut check = json!({ "command": command.trim() });
                if let Some(t) = number(args, "timeout").filter(|t| *t > 0.) {
                    check["timeoutSeconds"] = json!(t.round() as u64);
                }
                goal["check"] = check;
            }
            if let Some(h) = number(args, "helpers") {
                goal["helpers"] = json!(h.round().clamp(0., MAX_HELPERS) as u64);
            }
            json!({ "chatId": chat, "goal": goal })
        }
        _ => {
            let action = arg("action").filter(|a| CONTROL.contains(&a.as_str())).ok_or("no such goal action")?;
            let mut p = json!({ "chatId": chat, "action": action });
            if action == "resume" && args.field("turns").is_some() {
                p["budget"] = budget(args);
            }
            p
        }
    };
    if let Some(device) = arg("device") {
        params["targetDeviceId"] = json!(device);
    }
    Ok(params)
}

fn known<'a>(value: &'a Json, among: &[&'a str], or: &'a str) -> &'a str {
    value.as_str().filter(|v| among.contains(v)).unwrap_or(or)
}

fn count(value: &Json) -> f64 {
    value.as_f64().filter(|n| n.is_finite() && *n >= 0.).unwrap_or(0.)
}

/// The goal in the script's words; times stay milliseconds. A cost the provider doesn't name stays absent.
fn chat_goal(chat: &str, data: &Json) -> Json {
    let goal = &data["goal"];
    let check = &goal["check"];
    let spent = &data["spent"];
    let last = &data["lastCheck"];
    json!({
        "chat": chat,
        "goal": {
            "text": goal["text"].as_str().unwrap_or_default(),
            "check": if check["command"].as_str().is_some_and(|c| !c.is_empty()) {
                json!({ "command": check["command"], "timeout_seconds": check["timeoutSeconds"].as_f64() })
            } else {
                Json::Null
            },
            "budget": {
                "turns": goal["budget"]["turns"].as_f64().unwrap_or(TURNS),
                "minutes": goal["budget"]["minutes"].as_f64(),
                "usd": goal["budget"]["usd"].as_f64(),
            },
            "helpers": count(&goal["helpers"]),
        },
        "state": known(&data["state"], &STATE, "working"),
        "spent": { "turns": count(&spent["turns"]), "minutes": count(&spent["minutes"]), "usd": spent["usd"].as_f64() },
        "helpers_running": count(&data["helpersRunning"]),
        "note": data["note"].as_str().filter(|n| !n.trim().is_empty()),
        "last_check": if last.is_object() {
            json!({ "ok": last["ok"] == true, "exit_code": last["exitCode"].as_f64(), "tail": last["tail"].as_str().unwrap_or_default(), "at": last["at"].as_f64() })
        } else {
            Json::Null
        },
        "paused_by": data["pausedBy"].as_str().map(|p| known(&Json::from(p), &PAUSED_BY, "person").to_string()),
        "started_at": data["startedAt"].as_f64(),
        "ended_at": data["endedAt"].as_f64(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// `ui/tests/goal*.test.luau`: the dialog, the line over the composer, the transcript's continuations.
    #[test]
    fn the_goal_luau_suite_passes() {
        suite("goal:", 10);
    }

    #[test]
    fn a_goal_is_set_with_its_budget_kept_in_bounds() {
        let args = Value::record([
            ("chat", Value::from("c")),
            ("text", Value::from("  The test suite passes  ")),
            ("command", Value::from("npm test")),
            ("turns", Value::from(80.)),
            ("minutes", Value::from(0.)),
            ("helpers", Value::from(12.)),
            ("device", Value::from("desk")),
        ]);
        assert_eq!(
            params("SetChatGoal", &args).unwrap(),
            json!({ "chatId": "c", "targetDeviceId": "desk", "goal": {
                "text": "The test suite passes", "check": { "command": "npm test" },
                "budget": { "turns": 50 }, "helpers": 8 } })
        );
        let plain = Value::record([("chat", Value::from("c")), ("text", Value::from("Ship it"))]);
        assert_eq!(params("SetChatGoal", &plain).unwrap()["goal"]["budget"], json!({ "turns": 10 }));
        assert!(params("SetChatGoal", &Value::record([("chat", Value::from("c")), ("text", Value::from("  "))])).is_err());
        let long: String = "x".repeat(MAX_TEXT + 50);
        let long = Value::record([("chat", Value::from("c")), ("text", Value::from(long.as_str()))]);
        assert_eq!(params("SetChatGoal", &long).unwrap()["goal"]["text"].as_str().unwrap().len(), MAX_TEXT);
    }

    #[test]
    fn a_goal_is_paused_resumed_with_more_turns_and_cleared() {
        let pause = Value::record([("chat", Value::from("c")), ("action", Value::from("pause"))]);
        assert_eq!(params("ControlChatGoal", &pause).unwrap(), json!({ "chatId": "c", "action": "pause" }));
        let more = Value::record([("chat", Value::from("c")), ("action", Value::from("resume")), ("turns", Value::from(15.))]);
        assert_eq!(params("ControlChatGoal", &more).unwrap(), json!({ "chatId": "c", "action": "resume", "budget": { "turns": 15 } }));
        let odd = Value::record([("chat", Value::from("c")), ("action", Value::from("explode"))]);
        assert!(params("ControlChatGoal", &odd).is_err());
    }

    #[test]
    fn a_watched_goal_reads_in_the_scripts_words_with_unknown_values_made_safe() {
        let said = chat_goal("c", &json!({
            "goal": { "text": "Tests pass", "check": { "command": "cargo test", "timeoutSeconds": 600 }, "budget": { "turns": 10, "usd": 5 } },
            "state": "outOfBudget", "spent": { "turns": 10, "minutes": 42 }, "helpersRunning": 1,
            "note": "Two tests still fail.", "lastCheck": { "ok": false, "exitCode": 101, "tail": "2 failed", "at": 1_893_456_000_000u64 },
            "startedAt": 1_893_450_000_000u64,
        }));
        assert_eq!(said["state"], "outOfBudget");
        assert_eq!(said["goal"]["check"]["timeout_seconds"], 600.);
        assert_eq!(said["spent"]["turns"], 10.);
        assert!(said["spent"]["usd"].is_null(), "a cost not named stays unknown");
        assert_eq!(said["last_check"]["exit_code"], 101.);
        assert_eq!(said["last_check"]["ok"], false);
        let odd = chat_goal("c", &json!({ "state": "dreaming", "pausedBy": "gremlins", "goal": {} }));
        assert_eq!(odd["state"], "working");
        assert_eq!(odd["paused_by"], "person");
        assert_eq!(odd["goal"]["budget"]["turns"], TURNS);
        assert!(odd["goal"]["check"].is_null());
        assert!(odd["last_check"].is_null());
    }
}
