//! Editing a sent message and going back to it (target/polish/VERTRAG-ZURUECK.md, `chat-rewind-v1`).
//!
//! `rewind.plan`: what editing the message would do — the replies it replaces, the files that go
//! back and those that stay, and what stands in the way. `rewind.start`: the edit itself; the chat
//! as it was is kept as an archived chat, named in the answer. `rewind.undo`: back to that, until
//! the person sends another message; where the edit had a reply by then, that is kept as an archived
//! chat too, named in the answer (`taken_back`).
//!
//! Everything runs on the chat's own device (`device`, sent on as `targetDeviceId`). An engine
//! without these methods refuses them: the chat then offers "Edit as a new message" as before.
use serde_json::{Value as Json, json};
use zgx_script::{ScriptHost, Value};

use crate::{auth::text, engine};

const FILES: [&str; 3] = ["available", "none", "unavailable"];
const CHANGE: [&str; 3] = ["restore", "remove", "recreate"];
const KEPT: [&str; 4] = ["changedSince", "otherChat", "tooBig", "notRecorded"];

pub fn install(host: &ScriptHost) {
    for (action, method) in [
        ("rewind.plan", "PlanChatRewind"),
        ("rewind.start", "RewindChat"),
        ("rewind.undo", "UndoChatRewind"),
    ] {
        host.async_action(action, move |args| {
            // A plugin's preview may look, but changes nothing.
            let allowed = if method == "PlanChatRewind" { Ok(()) } else { crate::plugins::preview::refuse(action) };
            async move {
                allowed?;
                let mut params = params(method, &args)?;
                if method == "RewindChat" {
                    if let Some(list) = args.field("attachments") {
                        params["attachments"] = json!(attachments(list, params["targetDeviceId"].as_str()).await?);
                    }
                }
                let data = engine::get().call(method, params).await?;
                Ok(match method {
                    "PlanChatRewind" => plan(&data),
                    "RewindChat" => rewound(&data),
                    _ => undone(&data),
                })
            }
        });
    }
}

fn params(method: &str, args: &Value) -> Result<Json, String> {
    let arg = |key| args.field(key).map(text).filter(|v| !v.is_empty());
    let chat = arg("chat").ok_or("no chat")?;
    let mut params = match method {
        "PlanChatRewind" => json!({ "chatId": chat, "messageId": arg("message").ok_or("no message")? }),
        "RewindChat" => {
            let files = arg("files").unwrap_or_else(|| "keep".into());
            if files != "keep" && files != "restore" {
                return Err(format!("unknown files {files}"));
            }
            json!({
                "chatId": chat,
                "messageId": arg("message").ok_or("no message")?,
                "text": args.field("text").map(text).unwrap_or_default(),
                "files": files,
            })
        }
        _ => json!({ "chatId": chat, "earlierChatId": arg("earlier").ok_or("no earlier chat")? }),
    };
    if let Some(device) = arg("device") {
        params["targetDeviceId"] = json!(device);
    }
    Ok(params)
}

/// The edited message's attachments as the chat's device names them: those it has already stay as
/// they are, files of this computer are sent there first.
pub(crate) async fn attachments(list: &Value, target: Option<&str>) -> Result<Vec<String>, String> {
    let mut paths = Vec::new();
    for a in list.list() {
        let path = a.field("path").map(text).unwrap_or_else(|| text(a));
        if path.is_empty() {
            continue;
        }
        if a.field("on_host").is_some_and(Value::truthy) {
            paths.push(path);
            continue;
        }
        let name = a.field("name").map(text).unwrap_or_else(|| path.clone());
        paths.push(crate::chat::upload(&path, &name, target).await.map_err(String::from)?);
    }
    Ok(paths)
}

fn known<'a>(value: &'a Json, among: &[&'a str], or: &'a str) -> &'a str {
    value.as_str().filter(|v| among.contains(v)).unwrap_or(or)
}

fn number(value: &Json) -> f64 {
    value.as_f64().filter(|n| *n >= 0.).unwrap_or(0.)
}

fn paths(value: &Json, key: &str, among: &[&str], or: &str) -> Vec<Json> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["path"].as_str().is_some_and(|p| !p.is_empty()))
        .map(|f| json!({ "path": f["path"], key: known(&f[key], among, or) }))
        .collect()
}

/// `RewindPlan` in the script's words. Unknown values read as the careful ones: files that
/// can't be restored, a session read again as text.
fn plan(data: &Json) -> Value {
    let files = &data["files"];
    let blockers: Vec<Json> = data["blockers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b.as_str().is_some_and(|s| !s.is_empty()))
        .cloned()
        .collect();
    let out = json!({
        "messages": number(&data["messages"]),
        "turns": number(&data["turns"]),
        "running": data["running"] == true,
        "session": known(&data["session"], &["exact", "text"], "text"),
        "files": {
            "state": known(&files["state"], &FILES, "unavailable"),
            "changed": paths(&files["changed"], "kind", &CHANGE, "restore"),
            "kept": paths(&files["kept"], "reason", &KEPT, "notRecorded"),
        },
        "children": number(&data["children"]),
        "commits": number(&data["commits"]),
        "blockers": blockers,
    });
    Value::from_json(&out.to_string()).unwrap_or(Value::Nil)
}

/// What an edit did: the archived chat it left, and how many files went back or stayed.
fn rewound(data: &Json) -> Value {
    let count = |v: &Json| v.as_array().map(|a| a.len() as f64).unwrap_or_else(|| number(v));
    let out = json!({
        "earlier": data["earlierChatId"],
        "restored": count(&data["restored"]),
        "kept": count(&data["kept"]),
    });
    Value::from_json(&out.to_string()).unwrap_or(Value::Nil)
}

/// What an undo left: the archived chat with the reply to the edit, where there was one by then; how
/// many files went back; and the files it left as they are now, each with why (as in the plan).
fn undone(data: &Json) -> Value {
    let restored = data["restored"].as_array().map(|a| a.len() as f64).unwrap_or_else(|| number(&data["restored"]));
    let mut out = json!({
        "restored": restored,
        "kept": paths(&data["kept"], "reason", &KEPT, "notRecorded"),
    });
    if let Some(id) = data["takenBackChatId"].as_str().filter(|id| !id.is_empty()) {
        out["taken_back"] = json!(id);
    }
    Value::from_json(&out.to_string()).unwrap_or(Value::Nil)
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

    /// `ui/tests/chat_rewind.test.luau`: editing in place, the plan, the line after, undo.
    #[test]
    fn the_chat_rewind_luau_suite_passes() {
        suite("chat rewind:", 8);
    }

    #[test]
    fn an_edit_is_asked_of_the_chats_own_device() {
        let plan = Value::record([
            ("chat", Value::from("c")),
            ("message", Value::from("m4")),
            ("device", Value::from("desk")),
        ]);
        assert_eq!(
            params("PlanChatRewind", &plan).unwrap(),
            json!({"chatId":"c", "messageId":"m4", "targetDeviceId":"desk"})
        );
        let start = Value::record([
            ("chat", Value::from("c")),
            ("message", Value::from("m4")),
            ("text", Value::from("Only the docs folder")),
            ("files", Value::from("restore")),
        ]);
        assert_eq!(
            params("RewindChat", &start).unwrap(),
            json!({"chatId":"c", "messageId":"m4", "text":"Only the docs folder", "files":"restore"})
        );
        // Files stay where nothing says otherwise; anything else is refused.
        let bare = Value::record([("chat", Value::from("c")), ("message", Value::from("m4"))]);
        assert_eq!(params("RewindChat", &bare).unwrap()["files"], "keep");
        let odd = Value::record([("chat", Value::from("c")), ("message", Value::from("m4")), ("files", Value::from("all"))]);
        assert!(params("RewindChat", &odd).is_err());
        let undo = Value::record([("chat", Value::from("c")), ("earlier", Value::from("c-before"))]);
        assert_eq!(params("UndoChatRewind", &undo).unwrap(), json!({"chatId":"c", "earlierChatId":"c-before"}));
        assert!(params("PlanChatRewind", &Value::record([("chat", Value::from("c"))])).is_err());
        assert!(params("UndoChatRewind", &Value::record([("chat", Value::from("c"))])).is_err());
    }

    #[test]
    fn a_plan_reads_in_the_scripts_words_with_unknown_values_made_careful() {
        let value = plan(&json!({
            "messages": 4, "turns": 2, "running": true, "session": "exact",
            "files": { "state": "available",
                "changed": [{ "path": "src/a.rs", "kind": "restore" }, { "path": "new.md", "kind": "remove" }, { "path": "" }],
                "kept": [{ "path": "README.md", "reason": "changedSince" }, { "path": "x", "reason": "lost" }] },
            "children": 1, "commits": 2, "blockers": ["moving", ""],
        }));
        assert!(matches!(value.field("running"), Some(Value::Bool(true))));
        assert_eq!(value.field("session").map(text).as_deref(), Some("exact"));
        let files = value.field("files").unwrap();
        assert_eq!(files.field("state").map(text).as_deref(), Some("available"));
        assert_eq!(files.field("changed").unwrap().list().len(), 2);
        let kept = files.field("kept").unwrap().list();
        assert_eq!(kept[1].field("reason").map(text).as_deref(), Some("notRecorded"));
        assert_eq!(value.field("commits").and_then(Value::as_f64), Some(2.));
        let blockers: Vec<String> = value.field("blockers").unwrap().list().iter().map(text).collect();
        assert_eq!(blockers, ["moving"]);
        let bare = plan(&json!({ "session": "telepathy", "files": { "state": "maybe" } }));
        assert_eq!(bare.field("session").map(text).as_deref(), Some("text"));
        assert_eq!(bare.field("files").unwrap().field("state").map(text).as_deref(), Some("unavailable"));
        assert!(matches!(bare.field("running"), Some(Value::Bool(false))));
    }

    #[test]
    fn an_edit_names_the_chat_it_left_and_counts_the_files() {
        let done = rewound(&json!({ "earlierChatId": "c-before", "restored": ["a", "b"], "kept": 1 }));
        assert_eq!(done.field("earlier").map(text).as_deref(), Some("c-before"));
        assert_eq!(done.field("restored").and_then(Value::as_f64), Some(2.));
        assert_eq!(done.field("kept").and_then(Value::as_f64), Some(1.));
    }

    #[test]
    fn an_undo_names_where_the_reply_to_the_edit_went_only_when_there_was_one() {
        let taken = undone(&json!({ "takenBackChatId": "c-taken" }));
        assert_eq!(taken.field("taken_back").map(text).as_deref(), Some("c-taken"));
        for none in [json!({}), json!({ "takenBackChatId": "" }), Json::Null] {
            let left = undone(&none);
            assert!(left.field("taken_back").is_none(), "{none}");
            assert_eq!(left.field("kept").map_or(0, |k| k.list().len()), 0, "{none}");
        }
    }

    #[test]
    fn an_undo_names_the_files_it_left_as_they_are_now_and_why() {
        let left = undone(&json!({ "restored": ["a"], "kept": [
            { "path": "src/loop.rs", "reason": "changedSince" }, { "path": "", "reason": "tooBig" }, { "path": "x", "reason": "lost" } ] }));
        assert_eq!(left.field("restored").and_then(Value::as_f64), Some(1.));
        let kept = left.field("kept").unwrap().list();
        assert_eq!(kept.len(), 2, "a file without a path is left out");
        assert_eq!(kept[0].field("path").map(text).as_deref(), Some("src/loop.rs"));
        assert_eq!(kept[0].field("reason").map(text).as_deref(), Some("changedSince"));
        assert_eq!(kept[1].field("reason").map(text).as_deref(), Some("notRecorded"));
    }

    #[test]
    fn a_plugins_preview_may_plan_but_not_edit() {
        assert!(!crate::plugins::preview::blocked("rewind.plan"));
        assert!(crate::plugins::preview::blocked("rewind.start"));
        assert!(crate::plugins::preview::blocked("rewind.undo"));
    }
}
