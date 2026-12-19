//! Boxes: the isolated Linux machines a chat can run in, on this computer or
//! at Cubicle (`docs/design/boxes.md`, `ui/account/boxes.luau`).
//!
//! The engine makes and keeps them. Here its `WatchBoxes` is published to the
//! pages, and each thing a page can do is one engine call. The person's other
//! computers keep Boxes of their own: theirs are watched the same way and
//! published apart (`boxes_elsewhere`, by computer), and a call for one of
//! them names it (`on`). The Cubicle token only ever goes in: nothing here
//! reads it back, names it in an error or writes it to a log.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use serde_json::{Map, Value as Json, json};
use zgx_script::{ScriptHost, Shared, Value};

use crate::auth::text;
use crate::engine::{self, rpc::Watch};
use crate::plugins::json_value;

/// How long after another computer's answer broke off it is asked again. A
/// computer that comes online is asked at once.
const ASK_AGAIN: [u64; 4] = [2, 10, 30, 120];

#[derive(Default)]
struct Boxes {
    now: RefCell<Json>,
    shared: RefCell<Vec<Shared>>,
    watch: RefCell<Option<Watch>>,
    elsewhere: RefCell<BTreeMap<String, Elsewhere>>,
    shared_elsewhere: RefCell<Vec<Shared>>,
    asked: Cell<u64>,
}

/// Another of the person's computers. What it last said stays while it can't
/// be reached, for the chats in its Boxes.
#[derive(Default)]
struct Elsewhere {
    now: Json,
    /// Whether what it said is still so.
    reached: bool,
    watch: Option<Watch>,
    /// Which asking this is; an answer to an earlier one counts for nothing.
    turn: u64,
    failed: usize,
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

    fn elsewhere_value(&self) -> Value {
        let all = self.elsewhere.borrow();
        let shown: Map<String, Json> = all.iter().map(|(id, e)| (id.clone(), shown_elsewhere(&e.now, e.reached))).collect();
        json_value(&Json::Object(shown))
    }

    fn publish_elsewhere(&self) {
        let value = self.elsewhere_value();
        for shared in self.shared_elsewhere.borrow().iter() {
            shared.set(value.clone());
        }
    }

    /// Follows the computers that are online and keep Boxes, and lets go of
    /// the others. One the person removed is forgotten.
    fn follow(self: &Rc<Self>, computers: &[(String, bool)]) {
        let mut changed = false;
        let mut ask = Vec::new();
        {
            let mut all = self.elsewhere.borrow_mut();
            let before = all.len();
            all.retain(|id, _| computers.iter().any(|(known, _)| known == id));
            changed |= all.len() != before;
            for (id, online) in computers {
                let known = all.contains_key(id);
                let e = all.entry(id.clone()).or_default();
                changed |= !known;
                if *online && e.turn == 0 {
                    ask.push(id.clone());
                } else if !online && e.turn != 0 {
                    changed |= e.reached;
                    (e.watch, e.reached, e.turn, e.failed) = (None, false, 0, 0);
                }
            }
        }
        for id in ask {
            self.ask(&id);
        }
        if changed {
            self.publish_elsewhere();
        }
    }

    fn ask(self: &Rc<Self>, computer: &str) {
        let Some(rpc) = engine::get().current() else { return };
        self.asked.set(self.asked.get() + 1);
        let turn = self.asked.get();
        match self.elsewhere.borrow_mut().get_mut(computer) {
            Some(e) => e.turn = turn,
            None => return,
        }
        let (heard, ended) = (Rc::downgrade(self), Rc::downgrade(self));
        let (from, of) = (computer.to_owned(), computer.to_owned());
        let on_item = move |item: Json| {
            if let Some(boxes) = heard.upgrade() {
                boxes.heard_from(&from, turn, item);
            }
        };
        let on_end = move |why: String| {
            if let Some(boxes) = ended.upgrade() {
                boxes.broke_off(&of, turn, &why);
            }
        };
        let watch = rpc.watch_ending("WatchBoxes", json!({ "targetDeviceId": computer }), on_item, on_end);
        if let Some(e) = self.elsewhere.borrow_mut().get_mut(computer).filter(|e| e.turn == turn) {
            e.watch = Some(watch);
        }
    }

    fn heard_from(&self, computer: &str, turn: u64, item: Json) {
        {
            let mut all = self.elsewhere.borrow_mut();
            let Some(e) = all.get_mut(computer).filter(|e| e.turn == turn && item.is_object()) else { return };
            e.failed = 0;
            if e.reached && e.now == item {
                return;
            }
            (e.now, e.reached) = (item, true);
        }
        self.publish_elsewhere();
    }

    fn broke_off(self: &Rc<Self>, computer: &str, turn: u64, why: &str) {
        let wait = {
            let mut all = self.elsewhere.borrow_mut();
            let Some(e) = all.get_mut(computer).filter(|e| e.turn == turn) else { return };
            e.reached = false;
            let wait = ASK_AGAIN[e.failed.min(ASK_AGAIN.len() - 1)];
            e.failed += 1;
            if words(why) == "outdated" {
                e.now = Json::String("outdated".into());
            }
            wait
        };
        self.publish_elsewhere();
        let weak = Rc::downgrade(self);
        let computer = computer.to_owned();
        engine::get().spawn(async move {
            zgx::timer::sleep(Duration::from_secs(wait)).await;
            let Some(boxes) = weak.upgrade() else { return };
            let still = boxes.elsewhere.borrow().get(&computer).is_some_and(|e| e.turn == turn);
            if still {
                boxes.ask(&computer);
            }
        });
    }

    /// The engine is another one now: whatever was asked of the last is void.
    fn ask_all_again(self: &Rc<Self>) {
        for e in self.elsewhere.borrow_mut().values_mut() {
            (e.watch, e.reached, e.turn, e.failed) = (None, false, 0, 0);
        }
        self.follow(&crate::sessions::box_computers());
        self.publish_elsewhere();
    }
}

/// The person's computers changed: one came, went or was removed.
pub(crate) fn computers_changed(computers: &[(String, bool)]) {
    BOXES.with(Rc::clone).follow(computers);
}

pub fn install(host: &ScriptHost) {
    let boxes = BOXES.with(Rc::clone);
    let first = boxes.shared.borrow().is_empty();
    boxes.shared.borrow_mut().push(host.shared("boxes", json_value(&shown(&boxes.now.borrow()))));
    boxes.shared_elsewhere.borrow_mut().push(host.shared("boxes_elsewhere", boxes.elsewhere_value()));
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
            boxes.ask_all_again();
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
        let (chat, on) = (field(&args, "chat"), field(&args, "on"));
        async move {
            allowed?;
            let copied = call("CopyBoxBranch", sent_to(on, json!({ "chatId": chat.ok_or("invalid")? }))).await?;
            Ok(json_value(&json!({ "branch": copied["branch"], "commits": copied["commits"] })))
        }
    });
    host.async_action("boxes.prepare", |args| {
        let allowed = crate::plugins::preview::refuse("boxes.prepare");
        let asked = sent_to(field(&args, "on"), json!({}));
        async move {
            allowed?;
            call("PrepareBoxes", asked).await.map(|_| Value::Nil)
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
        let (token, on) = (field(&args, "token").map(|t| t.trim().to_owned()), field(&args, "on"));
        async move {
            allowed?;
            let token = token.ok_or("invalid")?;
            let said = engine::get().call("SetCubicleToken", sent_to(on, json!({ "token": token }))).await;
            said.map(|_| Value::Nil).map_err(|error| words(&error).replace(&token, "…"))
        }
    });
    host.async_action("boxes.remove_token", |args| {
        let allowed = crate::plugins::preview::refuse("boxes.remove_token");
        let asked = sent_to(field(&args, "on"), json!({}));
        async move {
            allowed?;
            call("RemoveCubicleToken", asked).await.map(|_| Value::Nil)
        }
    });
}

/// The call, for the computer that keeps the Boxes it is about: `on`, or this
/// one where none is named.
fn sent_to(on: Option<String>, mut params: Json) -> Json {
    if let Some(computer) = on.filter(|id| !wavex_proto::is_sandbox_device(id)) {
        params["targetDeviceId"] = Json::from(computer);
    }
    params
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
    // The other computer was there a moment ago, or is known to be off.
    if error.contains("transport: peer ") {
        return "offline".into();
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

/// The same of another computer. `reached` is whether it still stands: one
/// that is offline is shown as it was last seen.
fn shown_elsewhere(now: &Json, reached: bool) -> Json {
    let mut out = shown(now);
    out["reached"] = Json::Bool(reached);
    out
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
    Ok(sent_to(field(args, "on"), Json::Object(out)))
}

fn action_asked(args: &Value) -> Result<Json, String> {
    let device = field(args, "device").filter(|id| wavex_proto::is_sandbox_device(id)).ok_or("invalid")?;
    let action = field(args, "action")
        .filter(|a| matches!(a.as_str(), "start" | "stop" | "retry" | "delete"))
        .ok_or("invalid")?;
    Ok(sent_to(field(args, "on"), json!({ "deviceId": device, "action": action })))
}

/// The Box a new chat asks for (`createChat`'s `box`), from the composer's.
pub(crate) fn box_asked(args: &Value) -> Option<Json> {
    let wanted = args.field("box")?;
    let provider = field(wanted, "provider").filter(|p| matches!(p.as_str(), "local" | "cubicle"))?;
    Some(json!({ "provider": provider, "carryChanges": wanted.field("carryChanges").is_some_and(Value::truthy) }))
}

/// The other computer it is to be made on, where the composer names one.
pub(crate) fn box_asked_of(args: &Value) -> Option<String> {
    field(args.field("box")?, "on").filter(|id| !wavex_proto::is_sandbox_device(id))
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
    fn a_call_for_another_computers_boxes_names_it() {
        let action = |json: &str| action_asked(&arg(json)).unwrap();
        assert_eq!(action(r#"{"device":"sbx-1","action":"start","on":"desk"}"#)["targetDeviceId"], "desk");
        assert!(action(r#"{"device":"sbx-1","action":"start","on":""}"#).get("targetDeviceId").is_none());
        assert!(action(r#"{"device":"sbx-1","action":"start","on":"sbx-2"}"#).get("targetDeviceId").is_none(), "a Box keeps no Boxes");
        let settings = r#"{"cpus":4,"memoryMb":4096,"idleMinutes":0,"carryEnvFiles":true,"carryLoginsToCubicle":false,"on":"desk"}"#;
        assert_eq!(settings_asked(&arg(settings)).unwrap()["targetDeviceId"], "desk");
        assert_eq!(box_asked_of(&arg(r#"{"box":{"provider":"local","on":"desk"}}"#)).as_deref(), Some("desk"));
        assert_eq!(box_asked_of(&arg(r#"{"box":{"provider":"local"}}"#)), None);
        assert_eq!(box_asked(&arg(r#"{"box":{"provider":"local","on":"desk"}}"#)), Some(json!({ "provider": "local", "carryChanges": false })));
    }

    #[test]
    fn other_computers_boxes_are_kept_by_computer_and_outlast_their_connection() {
        let boxes = Rc::new(Boxes::default());
        let on = |pairs: &[(&str, bool)]| pairs.iter().map(|(id, on)| (id.to_string(), *on)).collect::<Vec<_>>();
        let now = |id: &str| boxes.elsewhere.borrow().get(id).map(|e| shown_elsewhere(&e.now, e.reached));
        boxes.follow(&on(&[("desk", true), ("attic", false)]));
        assert_eq!(now("desk").unwrap()["known"], false);
        let turn = 7;
        boxes.elsewhere.borrow_mut().get_mut("desk").unwrap().turn = turn;
        let said = json!({ "local": { "available": true }, "boxes": [{ "deviceId": "sbx-1", "state": "running" }], "cubicle": { "token": "cbk_x" } });
        boxes.heard_from("desk", turn - 1, said.clone());
        assert_eq!(now("desk").unwrap()["known"], false, "an earlier asking counts for nothing");
        boxes.heard_from("desk", turn, said);
        let desk = now("desk").unwrap();
        assert_eq!((&desk["known"], &desk["reached"], &desk["boxes"][0]["deviceId"]), (&json!(true), &json!(true), &json!("sbx-1")));
        assert!(!desk.to_string().contains("cbk_x"));
        boxes.follow(&on(&[("desk", false), ("attic", false)]));
        let desk = now("desk").unwrap();
        assert_eq!((&desk["reached"], &desk["boxes"][0]["state"]), (&json!(false), &json!("running")), "as it was last seen");
        boxes.follow(&on(&[("attic", false)]));
        assert!(now("desk").is_none(), "a removed computer is forgotten");
    }

    #[test]
    fn a_refusal_is_a_sentence_or_a_word_the_pages_know() {
        assert_eq!(words("forwarded: Not enough memory for another Box."), "Not enough memory for another Box.");
        assert_eq!(words("unknown method BoxAction"), "outdated");
        assert_eq!(words("offline"), "offline");
        assert_eq!(words("transport: peer desk: readiness check failed: connection closed"), "offline", "a computer that just went");
        assert_eq!(words("transport: peer desk: device is offline (no recent presence)"), "offline");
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
