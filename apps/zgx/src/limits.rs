//! Accounts in order, and what happens at a plan limit (target/polish/VERTRAG-LIMITS.md).
//!
//! `limits.policies` / `limits.set`: per agent (harness), the order its accounts are tried in (own
//! and hub accounts together, the first preferred) and what a chat does when its account is at its
//! limit: ask, go on with the next account, or wait for the reset. Per device: `device` addresses
//! another one.
//!
//! `limits.watch` / `limits.unwatch`: a chat whose run ended on a plan limit, published under the
//! shared `chat_limits` (chat id → the limit, absent while it has none); `limits.resolve` answers
//! it: switch, wait or cancel.
//!
//! An engine without these methods refuses them: the page and the chat then show nothing of them.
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

const ON_LIMIT: [&str; 3] = ["ask", "switch", "wait"];
const RESOLVE: [&str; 3] = ["switch", "wait", "cancel"];

/// One chat watched: by how many views, on which device, what it said last.
#[derive(Default)]
struct Held {
    holders: usize,
    device: Option<String>,
    said: Option<Json>,
    /// Which watch may speak: one replaced may still end after its successor began.
    turn: u64,
    watch: Option<Watch>,
}

#[derive(Default)]
struct Limits {
    shared: RefCell<Vec<Shared>>,
    held: RefCell<BTreeMap<String, Held>>,
    turns: Cell<u64>,
    listening: Cell<bool>,
}

thread_local! {
    static LIMITS: Rc<Limits> = Rc::new(Limits::default());
}

pub fn install(host: &ScriptHost) {
    for (action, method) in [
        ("limits.policies", "GetAccountPolicies"),
        ("limits.set", "SetAccountPolicy"),
        ("limits.resolve", "ResolveChatLimit"),
    ] {
        host.async_action(action, move |args| {
            let params = params(method, &args);
            // A plugin's preview reads the policies, but changes nothing.
            let allowed = if method == "GetAccountPolicies" { Ok(()) } else { crate::plugins::preview::refuse(action) };
            async move {
                allowed?;
                let params = params?;
                let data = engine::get().call(method, params).await?;
                Ok(match method {
                    "GetAccountPolicies" => Value::record([("policies", policies(&data["policies"]))]),
                    "SetAccountPolicy" => policy(&data),
                    _ => Value::Bool(true),
                })
            }
        });
    }

    let l = LIMITS.with(Rc::clone);
    l.shared.borrow_mut().push(host.shared("chat_limits", l.value()));
    if !l.listening.replace(true) {
        let weak = Rc::downgrade(&l);
        engine::get().on_connect(move |rpc| {
            let Some(l) = weak.upgrade() else { return };
            let chats: Vec<String> = l.held.borrow().keys().cloned().collect();
            for chat in chats {
                l.watch(rpc, &chat);
            }
        });
    }
    let me = l.clone();
    host.action("limits.watch", move |arg| {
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
    let me = l.clone();
    host.action("limits.unwatch", move |arg| {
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

impl Limits {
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
            "WatchChatLimit",
            params,
            move |said| LIMITS.with(|l| l.say(&item, turn, Some(said))),
            // An engine that doesn't know the method, or a watch that ends: nothing to show.
            move |_| LIMITS.with(|l| l.say(&end, turn, None)),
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
            entry.said = said.filter(|s| s.is_object());
        }
        self.publish();
    }

    fn value(&self) -> Value {
        let mut out = serde_json::Map::new();
        for (chat, entry) in self.held.borrow().iter() {
            if let Some(said) = &entry.said {
                out.insert(chat.clone(), chat_limit(said));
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

fn params(method: &str, args: &Value) -> Result<Json, String> {
    let arg = |key| args.field(key).map(text).filter(|v| !v.is_empty());
    let mut params = match method {
        "GetAccountPolicies" => json!({}),
        "SetAccountPolicy" => {
            let mut p = json!({ "harness": arg("harness").ok_or("no harness")? });
            if let Some(Value::List(order)) = args.field("order") {
                let ids: Vec<String> = order.iter().map(text).filter(|id| !id.is_empty()).collect();
                p["order"] = json!(ids);
            }
            if let Some(on_limit) = arg("on_limit") {
                if !ON_LIMIT.contains(&on_limit.as_str()) {
                    return Err(format!("unknown onLimit {on_limit}"));
                }
                p["onLimit"] = json!(on_limit);
            }
            p
        }
        _ => {
            let action = arg("action").ok_or("no action")?;
            if !RESOLVE.contains(&action.as_str()) {
                return Err(format!("unknown action {action}"));
            }
            let mut p = json!({ "chatId": arg("chat").ok_or("no chat")?, "action": action });
            if let Some(account) = arg("account") {
                p["accountId"] = json!(account);
            }
            p
        }
    };
    if let Some(device) = arg("device") {
        params["targetDeviceId"] = json!(device);
    }
    Ok(params)
}

fn policies(data: &Json) -> Value {
    Value::List(data.as_array().into_iter().flatten().map(policy).collect::<Vec<_>>().into())
}

fn policy(data: &Json) -> Value {
    let order: Vec<Value> = data["order"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().filter(|id| !id.is_empty()).map(Value::from))
        .collect();
    let on_limit = data["onLimit"].as_str().filter(|v| ON_LIMIT.contains(v)).unwrap_or("ask");
    Value::record([
        ("harness", data["harness"].as_str().map_or(Value::Nil, Value::from)),
        ("order", Value::List(order.into())),
        ("on_limit", Value::from(on_limit)),
    ])
}

/// `ChatLimit` in the script's words; times stay milliseconds, as the engine gives them.
fn chat_limit(data: &Json) -> Json {
    let next = match &data["next"] {
        Json::Object(n) if n.get("accountId").and_then(Json::as_str).is_some_and(|id| !id.is_empty()) => json!({
            "account": n["accountId"], "label": n.get("label").cloned().unwrap_or(Json::Null),
            "model": n.get("model").cloned().unwrap_or(Json::Null),
        }),
        _ => Json::Null,
    };
    json!({
        "chat": data["chatId"],
        "harness": data["harness"],
        "account": data["accountId"],
        "account_label": data["accountLabel"],
        "resets_at": data["resetsAt"].as_f64(),
        "next": next,
        "state": data["state"].as_str().filter(|s| ["asking", "waiting", "switched"].contains(s)).unwrap_or("asking"),
        "wait_until": data["waitUntil"].as_f64(),
        "unsent": data["unsent"] == true,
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

    /// `ui/tests/account_order.test.luau`: the order and "At a limit" in Settings → Providers.
    #[test]
    fn the_account_order_luau_suite_passes() {
        suite("account order:", 5);
    }

    /// `ui/tests/limit_card.test.luau`: the card above the composer.
    #[test]
    fn the_limit_card_luau_suite_passes() {
        suite("limit card:", 5);
    }

    #[test]
    fn a_policy_is_set_on_the_device_asked_and_only_with_known_choices() {
        let args = Value::record([
            ("harness", Value::from("codex")),
            ("order", Value::List(vec![Value::from("b"), Value::from("hub-codex-h")].into())),
            ("on_limit", Value::from("switch")),
            ("device", Value::from("desk")),
        ]);
        assert_eq!(
            params("SetAccountPolicy", &args).unwrap(),
            json!({"harness":"codex", "order":["b","hub-codex-h"], "onLimit":"switch", "targetDeviceId":"desk"})
        );
        // Only what is given changes.
        let only = Value::record([("harness", Value::from("codex")), ("on_limit", Value::from("wait"))]);
        assert_eq!(params("SetAccountPolicy", &only).unwrap(), json!({"harness":"codex", "onLimit":"wait"}));
        let wrong = Value::record([("harness", Value::from("codex")), ("on_limit", Value::from("retry"))]);
        assert!(params("SetAccountPolicy", &wrong).is_err());
        assert!(params("SetAccountPolicy", &Value::Nil).is_err());
        assert_eq!(params("GetAccountPolicies", &Value::Nil).unwrap(), json!({}));
    }

    #[test]
    fn a_limit_is_resolved_with_the_account_chosen() {
        let args = Value::record([
            ("chat", Value::from("c")),
            ("action", Value::from("switch")),
            ("account", Value::from("b")),
        ]);
        assert_eq!(
            params("ResolveChatLimit", &args).unwrap(),
            json!({"chatId":"c", "action":"switch", "accountId":"b"})
        );
        let odd = Value::record([("chat", Value::from("c")), ("action", Value::from("retry"))]);
        assert!(params("ResolveChatLimit", &odd).is_err());
    }

    #[test]
    fn policies_read_with_ask_where_the_engine_says_nothing_known() {
        let value = policy(&json!({ "harness":"claude-code", "order":["a","", "b"], "onLimit":"later" }));
        assert_eq!(value.field("harness").map(text).as_deref(), Some("claude-code"));
        let order: Vec<String> = value.field("order").unwrap().list().iter().map(text).collect();
        assert_eq!(order, ["a", "b"]);
        assert_eq!(value.field("on_limit").map(text).as_deref(), Some("ask"));
    }

    #[test]
    fn a_chat_limit_reads_in_the_scripts_words() {
        let said = chat_limit(&json!({
            "chatId":"c", "harness":"codex", "accountId":"a", "accountLabel":"Work",
            "resetsAt": 1_893_456_000_000u64, "state":"waiting", "waitUntil": 1_893_456_000_000u64,
            "next": { "accountId":"b", "label":"Home", "model":"gpt-5" }, "unsent": true,
        }));
        assert_eq!(said["account_label"], "Work");
        assert_eq!(said["resets_at"], 1_893_456_000_000f64);
        assert_eq!(said["next"]["account"], "b");
        assert_eq!(said["next"]["label"], "Home");
        assert_eq!(said["state"], "waiting");
        assert_eq!(said["unsent"], true);
        let bare = chat_limit(&json!({ "chatId":"c", "accountId":"a", "next": { "accountId":"" } }));
        assert_eq!(bare["next"], Json::Null);
        assert_eq!(bare["state"], "asking");
        assert_eq!(bare["resets_at"], Json::Null);
    }
}
