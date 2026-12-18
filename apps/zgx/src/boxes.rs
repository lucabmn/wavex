//! Boxes: the isolated Linux machines a chat can run in, on this computer or
//! at Cubicle (`docs/design/boxes.md`, `ui/account/boxes.luau`).
//!
//! The engine makes and keeps them. Here its `WatchBoxes` is published to the
//! pages, and each thing a page can do is one engine call. The Cubicle token
//! only ever goes in: nothing here reads it back, names it in an error or
//! writes it to a log.

use std::cell::RefCell;
use std::rc::Rc;

use serde_json::{Map, Value as Json, json};
use zgx_script::{ScriptHost, Shared, Value};

use crate::auth::text;
use crate::engine::{self, rpc::Watch};
use crate::plugins::json_value;

#[derive(Default)]
struct Boxes {
    now: RefCell<Json>,
    shared: RefCell<Vec<Shared>>,
    watch: RefCell<Option<Watch>>,
}

thread_local! {
    static BOXES: Rc<Boxes> = Rc::default();
}

impl Boxes {
    fn heard(&self, item: Json) {
        if *self.now.borrow() == item {
            return;
        }
        crate::box_web::listed(&item);
        *self.now.borrow_mut() = item;
        let value = json_value(&shown(&self.now.borrow()));
        for shared in self.shared.borrow().iter() {
            shared.set(value.clone());
        }
    }
}

pub fn install(host: &ScriptHost) {
    let boxes = BOXES.with(Rc::clone);
    let first = boxes.shared.borrow().is_empty();
    boxes.shared.borrow_mut().push(host.shared("boxes", json_value(&shown(&boxes.now.borrow()))));
    if first {
        let weak = Rc::downgrade(&boxes);
        engine::get().on_connect(move |rpc| {
            let Some(boxes) = weak.upgrade() else { return };
            let (heard, ended) = (weak.clone(), weak.clone());
            let on_item = move |item| {
                if let Some(boxes) = heard.upgrade() {
                    boxes.heard(item);
                }
            };
            // An engine from before Boxes answers with an error and no item:
            // the pages then offer none, and Settings says why.
            let on_end = move |why: String| {
                if let Some(boxes) = ended.upgrade().filter(|_| words(&why) == "outdated") {
                    boxes.heard(Json::String("outdated".into()));
                }
            };
            let watch = rpc.watch_ending("WatchBoxes", json!({}), on_item, on_end);
            *boxes.watch.borrow_mut() = Some(watch);
        });
    }

    host.async_action("boxes.action", |args| {
        let allowed = crate::plugins::preview::refuse("boxes.action");
        let asked = action_asked(&args);
        async move {
            allowed?;
            call("BoxAction", asked?).await.map(|_| Value::Nil)
        }
    });
    host.async_action("boxes.copy", |args| {
        let allowed = crate::plugins::preview::refuse("boxes.copy");
        let chat = field(&args, "chat");
        async move {
            allowed?;
            let copied = call("CopyBoxBranch", json!({ "chatId": chat.ok_or("invalid")? })).await?;
            Ok(json_value(&json!({ "branch": copied["branch"], "commits": copied["commits"] })))
        }
    });
    host.async_action("boxes.prepare", |_| {
        let allowed = crate::plugins::preview::refuse("boxes.prepare");
        async move {
            allowed?;
            call("PrepareBoxes", json!({})).await.map(|_| Value::Nil)
        }
    });
    host.async_action("boxes.set_settings", |args| {
        let allowed = crate::plugins::preview::refuse("boxes.set_settings");
        let asked = settings_asked(&args);
        async move {
            allowed?;
            call("SetBoxSettings", asked?).await.map(|_| Value::Nil)
        }
    });
    host.async_action("boxes.set_token", |args| {
        let allowed = crate::plugins::preview::refuse("boxes.set_token");
        let token = field(&args, "token").map(|t| t.trim().to_owned());
        async move {
            allowed?;
            let token = token.ok_or("invalid")?;
            let said = engine::get().call("SetCubicleToken", json!({ "token": token })).await;
            said.map(|_| Value::Nil).map_err(|error| words(&error).replace(&token, "…"))
        }
    });
    host.async_action("boxes.remove_token", |_| {
        let allowed = crate::plugins::preview::refuse("boxes.remove_token");
        async move {
            allowed?;
            call("RemoveCubicleToken", json!({})).await.map(|_| Value::Nil)
        }
    });
}

async fn call(method: &str, params: Json) -> Result<Json, String> {
    engine::get().call(method, params).await.map_err(|error| {
        eprintln!("wavex-zgx: boxes: {method} failed: {error}");
        words(&error)
    })
}

/// A refusal as the pages show it: the engine's own sentence when it is one
/// the person can read, else a word they have a sentence for.
pub(crate) fn words(error: &str) -> String {
    if error.to_ascii_lowercase().contains("unknown method") {
        return "outdated".into();
    }
    let mut said = error.trim();
    for prefix in ["forwarded:", "bad params:", "failed:"] {
        while let Some(rest) = said.strip_prefix(prefix) {
            said = rest.trim();
        }
    }
    let sentence = said.contains(' ')
        && said.len() <= 240
        && said.chars().next().is_some_and(char::is_uppercase)
        && !said.contains('{');
    if sentence { said.to_owned() } else { engine::outcome(error).to_owned() }
}

/// What the pages read: the engine's state field by field, so nothing it adds
/// later reaches a page unseen. `known` is whether it has said so yet, and
/// `outdated` that it never will: it is from before Boxes.
fn shown(now: &Json) -> Json {
    let pick = |from: &Json, keys: &[&str]| -> Json {
        let mut out = Map::new();
        for key in keys {
            if let Some(v) = from.get(*key).filter(|v| !v.is_null()) {
                out.insert((*key).to_owned(), v.clone());
            }
        }
        Json::Object(out)
    };
    let mut local = pick(&now["local"], &["available", "reason", "prepared", "maxCpus", "maxMemoryMb"]);
    if now["local"]["preparing"].is_object() {
        local["preparing"] = pick(&now["local"]["preparing"], &["step", "done", "total"]);
    }
    let boxes: Vec<Json> = now["boxes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["deviceId"].is_string())
        .map(|b| pick(b, &["deviceId", "provider", "chatId", "agentId", "state", "step", "error", "createdAt"]))
        .collect();
    json!({
        "known": now.is_object(),
        "outdated": now.as_str() == Some("outdated"),
        "local": local,
        "cubicle": pick(&now["cubicle"], &["connected", "label", "reason"]),
        "settings": pick(&now["settings"], &SETTINGS),
        "boxes": boxes,
    })
}

const SETTINGS: [&str; 5] = ["cpus", "memoryMb", "idleMinutes", "carryEnvFiles", "carryLoginsToCubicle"];

fn settings_asked(args: &Value) -> Result<Json, String> {
    let mut out = Map::new();
    for key in SETTINGS {
        let value = args.field(key).ok_or_else(|| format!("Missing {key}"))?;
        let sent = match (key, value) {
            ("carryEnvFiles" | "carryLoginsToCubicle", Value::Bool(on)) => Json::Bool(*on),
            ("cpus" | "memoryMb" | "idleMinutes", Value::Num(n)) if n.fract() == 0. && *n >= 0. => json!(*n as u64),
            _ => return Err(format!("Invalid {key}")),
        };
        out.insert(key.to_owned(), sent);
    }
    Ok(Json::Object(out))
}

fn action_asked(args: &Value) -> Result<Json, String> {
    let device = field(args, "device").filter(|id| wavex_proto::is_sandbox_device(id)).ok_or("invalid")?;
    let action = field(args, "action")
        .filter(|a| matches!(a.as_str(), "start" | "stop" | "retry" | "delete"))
        .ok_or("invalid")?;
    Ok(json!({ "deviceId": device, "action": action }))
}

/// The Box a new chat asks for (`createChat`'s `box`), from the composer's.
pub(crate) fn box_asked(args: &Value) -> Option<Json> {
    let wanted = args.field("box")?;
    let provider = field(wanted, "provider").filter(|p| matches!(p.as_str(), "local" | "cubicle"))?;
    Some(json!({ "provider": provider, "carryChanges": wanted.field("carryChanges").is_some_and(Value::truthy) }))
}

fn field(args: &Value, key: &str) -> Option<String> {
    args.field(key).map(text).filter(|s| !s.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arg(json: &str) -> Value {
        Value::from_json(json).unwrap()
    }

    #[test]
    fn the_pages_read_the_boxes_field_by_field() {
        let none = shown(&Json::Null);
        assert_eq!(none, json!({ "known": false, "outdated": false, "local": {}, "cubicle": {}, "settings": {}, "boxes": [] }));
        let old = shown(&json!("outdated"));
        assert_eq!((&old["known"], &old["outdated"]), (&json!(false), &json!(true)));
        let now = json!({
            "local": { "available": true, "prepared": false, "preparing": { "step": "template", "done": 2, "total": 5 }, "reason": null, "maxCpus": 8, "maxMemoryMb": 16384, "path": "x" },
            "cubicle": { "connected": true, "label": "Example", "token": "cbk_secret" },
            "settings": { "cpus": 4, "memoryMb": 4096, "idleMinutes": 30, "carryEnvFiles": true, "carryLoginsToCubicle": false },
            "boxes": [{ "deviceId": "sbx-1", "provider": "local", "chatId": "c", "state": "creating", "step": "project", "createdAt": 5, "secret": "x" }, {}],
        });
        let said = shown(&now);
        assert_eq!(said["known"], true);
        assert_eq!(
            said["local"],
            json!({ "available": true, "prepared": false, "preparing": { "step": "template", "done": 2, "total": 5 }, "maxCpus": 8, "maxMemoryMb": 16384 })
        );
        assert_eq!(said["cubicle"], json!({ "connected": true, "label": "Example" }), "a token never reaches a page");
        assert_eq!(said["boxes"].as_array().unwrap().len(), 1);
        assert!(said["boxes"][0].get("secret").is_none());
        assert_eq!(said["settings"], now["settings"]);
    }

    #[test]
    fn a_box_is_asked_for_and_acted_on_in_the_contracts_shapes() {
        assert_eq!(box_asked(&arg(r#"{"box":{"provider":"local","carryChanges":true}}"#)), Some(json!({ "provider": "local", "carryChanges": true })));
        assert_eq!(box_asked(&arg(r#"{"box":{"provider":"cubicle"}}"#)), Some(json!({ "provider": "cubicle", "carryChanges": false })));
        assert_eq!(box_asked(&arg(r#"{"box":{"provider":"other"}}"#)), None);
        assert_eq!(box_asked(&arg(r#"{"cloud":true}"#)), None);
        assert_eq!(action_asked(&arg(r#"{"device":"sbx-1","action":"stop"}"#)), Ok(json!({ "deviceId": "sbx-1", "action": "stop" })));
        for refused in [r#"{"device":"mac","action":"delete"}"#, r#"{"device":"sbx-1","action":"copy"}"#, r#"{"action":"stop"}"#] {
            assert!(action_asked(&arg(refused)).is_err(), "{refused} passed");
        }
        let all = r#"{"cpus":4,"memoryMb":4096,"idleMinutes":0,"carryEnvFiles":true,"carryLoginsToCubicle":false,"token":"x"}"#;
        assert_eq!(
            settings_asked(&arg(all)),
            Ok(json!({ "cpus": 4, "memoryMb": 4096, "idleMinutes": 0, "carryEnvFiles": true, "carryLoginsToCubicle": false }))
        );
        assert!(settings_asked(&arg(r#"{"cpus":4}"#)).is_err(), "settings go whole, so none is reset unseen");
        assert!(settings_asked(&arg(&all.replace("4096", "\"4096\""))).is_err());
    }

    #[test]
    fn a_refusal_is_a_sentence_or_a_word_the_pages_know() {
        assert_eq!(words("forwarded: Not enough memory for another Box."), "Not enough memory for another Box.");
        assert_eq!(words("unknown method BoxAction"), "outdated");
        assert_eq!(words("offline"), "offline");
        assert_eq!(words("panicked at {\"x\":1}"), "failed");
    }

    /// `ui/tests/boxes*.test.luau`, on `ui/boxes_stub.luau`'s stand-in for the engine.
    #[test]
    fn the_boxes_luau_suite_passes() {
        let ui = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
        let mut said = Vec::new();
        let report = zgx_script::test_runner::run(&ui, Some("boxes:"), |outcome| {
            if let Some(failure) = &outcome.failure {
                said.push(format!("{}: {failure}", outcome.name));
            }
        })
        .expect("the boxes suite runs");
        assert!(report.outcomes.len() >= 20, "only {} tests matched", report.outcomes.len());
        assert_eq!(report.failed(), 0, "{}", said.join("\n"));
    }
}
