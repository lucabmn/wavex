//! Moving a chat to another of the person's devices (target/polish/VERTRAG-UMZUG.md).
//!
//! `move.plan`: what a move would do — where the chat's folder is there, what goes along, what stays,
//! the agent there, and what stands in the way. `move.start` / `move.cancel`: the move itself.
//! `move.watch` / `move.unwatch`: a chat's move under way, published under the shared `chat_moves`
//! (chat id → the move, absent while there is none).
//!
//! Everything runs on the chat's current device (`device`, sent on as `targetDeviceId`). An engine
//! without these methods refuses them: the menus and the chat then show nothing of them.
//!
//! The draft in the composer travels: `move.start` sends the moving chat's draft along, and a desktop
//! takes a draft moved to it (`WatchMovedDrafts`, `AcceptMovedDraft`) only into an empty composer.
use serde_json::{Value as Json, json};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};
use zgx_script::{PathKey, ScriptHost, Shared, Value};

use crate::{
    auth::text,
    engine::{
        self,
        rpc::{Rpc, Watch},
    },
};

const FOLDER: [&str; 4] = ["same", "found", "clone", "none"];
const AGENT: [&str; 4] = ["ready", "missing", "signedOut", "modelMissing"];
const STATE: [&str; 6] = ["preparing", "sending", "applying", "done", "failed", "cancelled"];
const REASON: [&str; 12] = [
    "comparison",
    "detachedHead",
    "gitOperation",
    "unmerged",
    "submodule",
    "noCommonCommit",
    "tooLarge",
    "unsupportedFile",
    "sourceChanged",
    "noSpace",
    "cloneFailed",
    "other",
];

fn value(json: &Json) -> Value {
    Value::from_json(&json.to_string()).unwrap_or_default()
}

/// The desktop composer's drafts, by chat: the one shown and the ones kept for chats not shown
/// (ui/screens/chat/shared.luau). Only a draft with something in it travels; one moved here lands
/// only in an empty composer.
#[derive(Clone)]
struct Composer {
    here: Shared,
    kept: Shared,
    made: Shared,
    parts: Vec<(&'static str, Shared)>,
}

impl Composer {
    fn new(host: &ScriptHost) -> Self {
        Self {
            here: host.shared("chat.composer.here", Value::from("")),
            made: host.shared("chat.composer.chips_made", Value::Num(0.)),
            kept: host.shared("chat.composer.drafts", value(&json!({}))),
            parts: ["text", "atoms", "cargo", "quotes", "chosen"]
                .into_iter()
                .map(|name| {
                    let initial = match name {
                        "text" => Value::from(""),
                        "cargo" | "atoms" => value(&json!([])),
                        _ => value(&json!({})),
                    };
                    (name, host.shared(&format!("chat.composer.{name}"), initial))
                })
                .collect(),
        }
    }

    fn showing(&self, chat: &str) -> bool {
        self.here.with_untracked(|v| text(v) == chat)
    }

    fn draft(&self, chat: &str) -> Option<Json> {
        if chat.is_empty() {
            return None;
        }
        let draft = if self.showing(chat) {
            Value::record(self.parts.iter().map(|(name, state)| (*name, state.with_untracked(Clone::clone))))
        } else {
            self.kept.with_untracked(|all| all.field(chat).cloned())?
        };
        let json: Json = serde_json::from_str(&draft.to_json()).ok()?;
        (json["text"].as_str().is_some_and(|s| !s.is_empty())
            || json["cargo"].as_array().is_some_and(|a| !a.is_empty())
            || json["chosen"].as_object().is_some_and(|a| !a.is_empty()))
        .then_some(json)
    }

    fn accept(&self, chat: &str, draft: &Json) -> bool {
        if chat.is_empty() || self.draft(chat).is_some() || !draft["text"].is_string() {
            return false;
        }
        if self.showing(chat) {
            for (name, state) in &self.parts {
                if let Some(v) = draft.get(*name) {
                    state.set(value(v));
                }
            }
        } else {
            let Ok(all) = self.kept.with_untracked(|all| all.set_path(&[PathKey::Key(chat.into())], value(draft))) else {
                return false;
            };
            self.kept.set(all);
        }
        // The next attachment made here mustn't reuse a moved chip's id.
        let top = draft["cargo"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|chip| chip["id"].as_str())
            .filter_map(|id| id.trim_start_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().ok())
            .max()
            .unwrap_or_default();
        if self.made.with_untracked(|n| matches!(n, Value::Num(v) if *v < top as f64)) {
            self.made.set(Value::Num(top as f64));
        }
        true
    }
}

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
struct Moves {
    shared: RefCell<Vec<Shared>>,
    held: RefCell<BTreeMap<String, Held>>,
    turns: Cell<u64>,
    listening: Cell<bool>,
    drafts: RefCell<Option<Watch>>,
}

thread_local! {
    static MOVES: Rc<Moves> = Rc::new(Moves::default());
}

pub fn install(host: &ScriptHost) {
    let composer = Composer::new(host);
    for (action, method) in [
        ("move.plan", "PlanChatMove"),
        ("move.start", "MoveChat"),
        ("move.cancel", "CancelChatMove"),
    ] {
        let composer = composer.clone();
        host.async_action(action, move |args| {
            let mut params = params(method, &args);
            // A plugin's preview may look, but moves nothing.
            let allowed = if method == "PlanChatMove" { Ok(()) } else { crate::plugins::preview::refuse(action) };
            // The draft in this desktop's composer goes along.
            if allowed.is_ok()
                && method == "MoveChat"
                && let Ok(p) = params.as_mut()
                && let Some(draft) = p["chatId"].as_str().and_then(|chat| composer.draft(chat))
            {
                p["draft"] = draft;
            }
            async move {
                allowed?;
                let params = params?;
                let data = engine::get().call(method, params).await?;
                Ok(match method {
                    "PlanChatMove" => plan(&data),
                    "MoveChat" => Value::from_json(&chat_move(&data).to_string()).unwrap_or(Value::Nil),
                    _ => Value::Bool(true),
                })
            }
        });
    }

    let m = MOVES.with(Rc::clone);
    m.shared.borrow_mut().push(host.shared("chat_moves", m.value()));
    if !m.listening.replace(true) {
        let weak = Rc::downgrade(&m);
        engine::get().on_connect(move |rpc| {
            let Some(m) = weak.upgrade() else { return };
            let chats: Vec<String> = m.held.borrow().keys().cloned().collect();
            for chat in chats {
                m.watch(rpc, &chat);
            }
            // Drafts moved to this device, each taken once into an empty composer.
            let composer = composer.clone();
            let drafts = rpc.watch("WatchMovedDrafts", json!({}), move |reply| {
                let Some(items) = reply.as_object() else { return };
                for (chat, item) in items {
                    if composer.accept(chat, &item["draft"]) {
                        let p = json!({ "chatId": chat, "id": item["id"] });
                        engine::get().spawn(async move {
                            let _ = engine::get().call("AcceptMovedDraft", p).await;
                        });
                    }
                }
            });
            m.drafts.replace(Some(drafts));
        });
    }
    let me = m.clone();
    host.action("move.watch", move |arg| {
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
    let me = m.clone();
    host.action("move.unwatch", move |arg| {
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

impl Moves {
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
            "WatchChatMove",
            params,
            move |said| MOVES.with(|m| m.say(&item, turn, Some(said))),
            // An engine that doesn't know the method, or a watch that ends: nothing to show.
            move |_| MOVES.with(|m| m.say(&end, turn, None)),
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
                out.insert(chat.clone(), chat_move(said));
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
    let chat = arg("chat").ok_or("no chat")?;
    let mut params = match method {
        "PlanChatMove" => json!({ "chatId": chat, "toDeviceId": arg("to").ok_or("no device to move to")? }),
        "MoveChat" => {
            let mut p = json!({ "chatId": chat, "toDeviceId": arg("to").ok_or("no device to move to")? });
            if let Some(folder) = arg("folder") {
                p["folder"] = json!(folder);
            }
            if let Some(Value::Bool(take)) = args.field("take_changes") {
                p["takeChanges"] = json!(take);
            }
            // Only once the person said so in the dialog: the reply under way stops first.
            if let Some(Value::Bool(true)) = args.field("confirm_turn_stop") {
                p["confirmTurnStop"] = json!(true);
            }
            p
        }
        _ => json!({ "chatId": chat }),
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

fn strings(value: &Json) -> Vec<Json> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v.as_str().is_some_and(|s| !s.is_empty()))
        .cloned()
        .collect()
}

/// `MovePlan` in the script's words.
fn plan(data: &Json) -> Value {
    let changes = &data["changes"];
    let skipped: Vec<Json> = changes["skipped"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["path"].as_str().is_some_and(|p| !p.is_empty()))
        .map(|s| {
            json!({
                "path": s["path"],
                "why": known(&s["why"], &["tooLarge", "ignored", "secret"], "ignored"),
            })
        })
        .collect();
    let out = json!({
        "chat": data["chatId"],
        "from": data["fromDeviceId"],
        "to": data["toDeviceId"],
        "busy": data["busy"] == true,
        "folder": {
            "state": known(&data["folder"]["state"], &FOLDER, "none"),
            "path": data["folder"]["path"],
            "repo": data["folder"]["repo"],
        },
        "changes": {
            "branch": changes["branch"],
            "ahead": number(&changes["ahead"]),
            "files": number(&changes["files"]),
            "bytes": number(&changes["bytes"]),
            "untracked": number(&changes["untracked"]),
            "skipped": skipped,
        },
        "agent": {
            "state": known(&data["agent"]["state"], &AGENT, "missing"),
            "label": data["agent"]["label"],
        },
        "blockers": strings(&data["blockers"]),
        "warnings": strings(&data["warnings"]),
        "reasons": reasons(&data["reasons"]),
    });
    Value::from_json(&out.to_string()).unwrap_or(Value::Nil)
}

/// What stands in the way, and where: `[{ code, path? }]`, a code not known read as "other".
fn reasons(value: &Json) -> Vec<Json> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r.is_object())
        .map(|r| json!({ "code": known(&r["code"], &REASON, "other"), "path": r["path"].as_str().filter(|p| !p.is_empty()) }))
        .collect()
}

/// `ChatMove` in the script's words; times stay milliseconds. A failure may carry its reasons too.
fn chat_move(data: &Json) -> Json {
    json!({
        "chat": data["chatId"],
        "to": data["toDeviceId"],
        "state": known(&data["state"], &STATE, "preparing"),
        "sent": number(&data["sent"]),
        "total": number(&data["total"]),
        "error": data["error"],
        "detail": data["detail"],
        "reasons": reasons(&data["reasons"]),
        "started_at": data["startedAt"].as_f64(),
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

    /// `ui/tests/move_chat.test.luau`: the menus, the dialog, the move under way and after.
    #[test]
    fn the_move_chat_luau_suite_passes() {
        suite("move chat:", 10);
    }

    #[test]
    fn a_move_is_asked_of_the_chats_own_device() {
        let args = Value::record([
            ("chat", Value::from("c")),
            ("to", Value::from("studio")),
            ("device", Value::from("desk")),
        ]);
        assert_eq!(
            params("PlanChatMove", &args).unwrap(),
            json!({"chatId":"c", "toDeviceId":"studio", "targetDeviceId":"desk"})
        );
        let start = Value::record([
            ("chat", Value::from("c")),
            ("to", Value::from("studio")),
            ("folder", Value::from("/work/app")),
            ("take_changes", Value::Bool(false)),
        ]);
        assert_eq!(
            params("MoveChat", &start).unwrap(),
            json!({"chatId":"c", "toDeviceId":"studio", "folder":"/work/app", "takeChanges":false})
        );
        assert_eq!(params("CancelChatMove", &Value::record([("chat", Value::from("c"))])).unwrap(), json!({"chatId":"c"}));
        assert!(params("PlanChatMove", &Value::record([("chat", Value::from("c"))])).is_err());
        assert!(params("CancelChatMove", &Value::Nil).is_err());
    }

    #[test]
    fn a_plan_reads_in_the_scripts_words_with_unknown_values_made_safe() {
        let value = plan(&json!({
            "chatId":"c", "fromDeviceId":"desk", "toDeviceId":"studio", "busy":true,
            "folder": { "state":"clone", "path":null, "repo":"git@example.invalid:app.git" },
            "changes": { "branch":"main", "ahead":3, "files":7, "bytes":1200, "untracked":1,
                "skipped":[{ "path":".env", "why":"secret" }, { "path":"big.bin", "why":"tooLarge" }, { "path":"" }] },
            "agent": { "state":"signedOut", "label":"Claude Code" },
            "blockers":["agentSignedOut", ""], "warnings":["turnStops","freshSession"],
        }));
        assert!(matches!(value.field("busy"), Some(Value::Bool(true))));
        let folder = value.field("folder").unwrap();
        assert_eq!(folder.field("state").map(text).as_deref(), Some("clone"));
        let changes = value.field("changes").unwrap();
        assert_eq!(changes.field("ahead").and_then(Value::as_f64), Some(3.));
        assert_eq!(changes.field("skipped").unwrap().list().len(), 2);
        let blockers: Vec<String> = value.field("blockers").unwrap().list().iter().map(text).collect();
        assert_eq!(blockers, ["agentSignedOut"]);
        let odd = plan(&json!({ "folder": { "state":"somewhere" }, "agent": {} }));
        assert_eq!(odd.field("folder").unwrap().field("state").map(text).as_deref(), Some("none"));
        assert_eq!(odd.field("agent").unwrap().field("state").map(text).as_deref(), Some("missing"));
    }

    #[test]
    fn a_move_under_way_reads_in_the_scripts_words() {
        let said = chat_move(&json!({
            "chatId":"c", "toDeviceId":"studio", "state":"sending", "sent":512, "total":2048,
            "error":null, "startedAt": 1_893_456_000_000u64,
        }));
        assert_eq!(said["state"], "sending");
        assert_eq!(said["sent"], 512.);
        assert_eq!(said["total"], 2048.);
        assert_eq!(said["started_at"], 1_893_456_000_000f64);
        assert_eq!(chat_move(&json!({ "state":"teleporting" }))["state"], "preparing");
        let failed = chat_move(&json!({ "state":"failed", "error":"noSpace", "reasons":[{ "code":"noSpace" }, { "code":"warp", "path":"a.bin" }] }));
        assert_eq!(failed["reasons"], json!([{ "code":"noSpace", "path":null }, { "code":"other", "path":"a.bin" }]));
    }

    #[test]
    fn the_turn_stops_only_when_the_person_confirmed_it() {
        let base = [("chat", Value::from("c")), ("to", Value::from("studio"))];
        let asked = Value::record(base.clone().into_iter().chain([("confirm_turn_stop", Value::Bool(true))]));
        assert_eq!(params("MoveChat", &asked).unwrap()["confirmTurnStop"], json!(true));
        let unsaid = Value::record(base.clone());
        assert!(params("MoveChat", &unsaid).unwrap().get("confirmTurnStop").is_none());
        let no = Value::record(base.into_iter().chain([("confirm_turn_stop", Value::Bool(false))]));
        assert!(params("MoveChat", &no).unwrap().get("confirmTurnStop").is_none());
    }

    #[test]
    fn a_comparison_must_be_picked_before_moving() {
        assert_eq!(reasons(&json!([{"code":"comparison"}]))[0]["code"], "comparison");
    }

    #[test]
    fn a_plans_reasons_say_where_with_unknown_codes_read_as_other() {
        let value = plan(&json!({ "reasons":[{ "code":"unsupportedFile", "path":"tools/run.lnk" }, { "code":"detachedHead" }, { "code":"martian" }, "junk"] }));
        let said: Vec<(String, Option<String>)> = value
            .field("reasons")
            .unwrap()
            .list()
            .iter()
            .map(|r| (r.field("code").map(text).unwrap_or_default(), r.field("path").map(text).filter(|p| !p.is_empty())))
            .collect();
        assert_eq!(
            said,
            [("unsupportedFile".into(), Some("tools/run.lnk".into())), ("detachedHead".into(), None), ("other".into(), None)]
        );
    }

    #[test]
    fn a_moved_draft_lands_in_the_right_composer_without_replacing_what_is_typed() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/composer_chat_fixture.luau");
        let app = zgx_script::testing::TestApp::new(move |runtime| ScriptHost::new(runtime, path));
        let composer = Composer::new(&app.host);
        composer.here.set(Value::from("open"));
        let draft = json!({"text":"pending","cargo":[{"id":"image42"}],"atoms":[],"quotes":{},"chosen":{}});
        assert!(composer.accept("other", &draft));
        assert_eq!(composer.draft("other").unwrap()["text"], "pending");
        assert_eq!(composer.made.with_untracked(Clone::clone), Value::Num(42.));
        assert!(composer.accept("open", &draft));
        assert!(!composer.accept("open", &json!({"text":"replacement"})));
        assert_eq!(composer.draft("open").unwrap()["text"], "pending");
        assert!(composer.draft("nobody").is_none());
    }
}
