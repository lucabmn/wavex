//! The environment a project's fresh worktrees get before an agent starts in
//! them (target/polish/VERTRAG-ROUTINEN.md, part B): ignored files copied in
//! from the project, commands started in order, and whether the agent waits
//! for them. It is kept on the project's computer and never synced; the
//! files' contents never reach this app, only their paths and sizes.
//!
//! Actions: `environment.get|set|suggest {space, device}`,
//! `environment.resolve {chat, device, action}` and `environment.watch {chat,
//! device, stop?}`, whose answers are the shared value `environment.chat`.

use std::{cell::RefCell, rc::Rc};

use serde_json::{Map, Value as Json, json};
use zgx_script::{ScriptHost, Shared, Value};

use crate::engine::{self, rpc::{Rpc, Watch}};
use crate::plugins::{json_value, value_json};

/// What a startup command waits for before the next one starts.
const READY: [&str; 4] = ["exit", "port", "output", "none"];
pub(crate) const DEFAULT_TIMEOUT: u64 = 300;
const MIN_TIMEOUT: u64 = 10;
const MAX_TIMEOUT: u64 = 3600;
const MAX_COPY: usize = 50;
const MAX_STARTUP: usize = 20;

fn field(arg: &Value, key: &str) -> Option<String> {
    arg.field(key).map(crate::auth::text).filter(|s| !s.trim().is_empty())
}

/// Whether `path` names a file inside the project: relative, no step out of
/// it, no drive. The engine checks again where the file is.
fn inside(path: &str) -> bool {
    let p = path.replace('\\', "/");
    let bytes = p.as_bytes();
    !p.is_empty()
        && !p.starts_with('/')
        && !(bytes.len() >= 2 && bytes[1] == b':')
        && !p.split('/').any(|part| part == "..")
}

/// An environment as the page reads it: every field there, defaults filled in.
pub(crate) fn environment_shown(reply: &Json) -> Json {
    let env = reply.get("environment").unwrap_or(reply);
    let copy: Vec<Json> = env["copy"].as_array().into_iter().flatten().filter(|p| p.is_string()).cloned().collect();
    let startup: Vec<Json> = env["startup"].as_array().into_iter().flatten().filter(|s| s.is_object()).cloned().collect();
    json!({
        "copy": copy,
        "startup": startup,
        "waitForReady": env["waitForReady"].as_bool().unwrap_or(true),
        "timeoutSeconds": env["timeoutSeconds"].as_u64().unwrap_or(DEFAULT_TIMEOUT),
    })
}

/// An environment as a page asks for it, as the engine takes it; the first
/// thing wrong with it in words.
pub(crate) fn environment_asked(asked: &Json) -> Result<Json, String> {
    let mut copy: Vec<String> = Vec::new();
    for path in asked["copy"].as_array().into_iter().flatten() {
        let path = path.as_str().unwrap_or_default().trim().replace('\\', "/");
        if path.is_empty() {
            continue;
        }
        if !inside(&path) {
            return Err(format!("{path} isn't inside the project. Give a path from the project's folder, like .env"));
        }
        if !copy.contains(&path) {
            copy.push(path);
        }
    }
    if copy.len() > MAX_COPY {
        return Err(format!("At most {MAX_COPY} files can be copied"));
    }
    let mut startup = Vec::new();
    for (i, step) in asked["startup"].as_array().into_iter().flatten().enumerate() {
        let command = step["command"].as_str().unwrap_or_default().trim().to_string();
        if command.is_empty() {
            return Err(format!("Command {} has nothing to run", i + 1));
        }
        let title = step["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).unwrap_or(&command).to_string();
        let kind = step["ready"]["kind"].as_str().unwrap_or("exit");
        if !READY.contains(&kind) {
            return Err(format!("{title}: unknown way to be ready"));
        }
        let ready = match kind {
            "port" => {
                let port = step["ready"]["port"].as_f64().filter(|p| p.fract() == 0.0 && (1.0..=65535.0).contains(p));
                let port = port.ok_or_else(|| format!("{title}: give the port it listens on, 1 to 65535"))?;
                json!({ "kind": "port", "port": port as u64 })
            }
            "output" => {
                let text = step["ready"]["text"].as_str().unwrap_or_default();
                if text.trim().is_empty() {
                    return Err(format!("{title}: give the text it prints once it is ready"));
                }
                json!({ "kind": "output", "text": text })
            }
            kind => json!({ "kind": kind }),
        };
        let id = step["id"].as_str().filter(|id| !id.is_empty()).map(str::to_string).unwrap_or_else(crate::sessions::new_id);
        startup.push(json!({ "id": id, "title": title, "command": command, "ready": ready }));
    }
    if startup.len() > MAX_STARTUP {
        return Err(format!("At most {MAX_STARTUP} commands can start"));
    }
    let timeout = asked["timeoutSeconds"].as_f64().map_or(DEFAULT_TIMEOUT, |t| t.round().max(0.0) as u64);
    Ok(json!({
        "copy": copy,
        "startup": startup,
        "waitForReady": asked["waitForReady"].as_bool().unwrap_or(true),
        "timeoutSeconds": timeout.clamp(MIN_TIMEOUT, MAX_TIMEOUT),
    }))
}

/// The files a project could copy: paths and sizes, nothing else of them.
pub(crate) fn suggestions_shown(reply: &Json) -> Json {
    let copy: Vec<Json> = reply["copy"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| Some(json!({ "path": f["path"].as_str()?, "bytes": f["bytes"].as_u64().unwrap_or(0) })))
        .collect();
    json!({ "copy": copy })
}

/// A chat's environment as the line over its composer reads it: `none` when
/// it has none (or its computer doesn't prepare one), else its state and steps.
pub(crate) fn chat_shown(chat: &str, item: &Json) -> Json {
    if !item.is_object() {
        return json!({ "chat": chat, "state": "none", "steps": [] });
    }
    let state = item["state"].as_str().filter(|s| ["preparing", "ready", "failed", "skipped"].contains(s)).unwrap_or("none");
    let steps: Vec<Json> = item["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let mut out = Map::new();
            out.insert("id".into(), s["id"].clone());
            out.insert("title".into(), Json::from(s["title"].as_str()?));
            out.insert("state".into(), Json::from(s["state"].as_str().unwrap_or("waiting")));
            for key in ["detail", "terminalId"] {
                if let Some(v) = s[key].as_str() {
                    out.insert(key.into(), Json::from(v));
                }
            }
            Some(Json::Object(out))
        })
        .collect();
    json!({ "chat": chat, "state": state, "steps": steps })
}

fn said(error: String) -> String {
    let lower = error.to_ascii_lowercase();
    if lower.contains("unknown method") || lower.contains("unknownmethod") { "unsupported".into() } else { error }
}

async fn call(method: &str, mut params: Json, device: Option<String>) -> Result<Json, String> {
    if let Some(device) = crate::files::route_to(device).await {
        params["targetDeviceId"] = Json::from(device);
    }
    engine::get().call(method, params).await.map_err(said)
}

/// The one chat whose environment is followed: the one open.
#[derive(Default)]
struct Follow {
    chat: Option<String>,
    device: Option<String>,
    watch: Option<Watch>,
    /// Counts the asks, so a route found late for a chat left since is dropped.
    asked: u64,
}

fn follow(state: &Rc<RefCell<Follow>>, shared: &Rc<Shared>, rpc: Rpc) {
    let (chat, device, asked) = {
        let f = state.borrow();
        let Some(chat) = f.chat.clone() else { return };
        (chat, f.device.clone(), f.asked)
    };
    let (state, shared) = (state.clone(), shared.clone());
    engine::get().spawn(async move {
        let mut params = json!({ "chatId": chat });
        if let Some(device) = crate::files::route_to(device).await {
            params["targetDeviceId"] = Json::from(device);
        }
        if state.borrow().asked != asked {
            return;
        }
        let (heard, ended) = (shared.clone(), shared.clone());
        let (said_of, lost) = (chat.clone(), chat.clone());
        let watch = rpc.watch_ending(
            "WatchChatEnvironment",
            params,
            move |item| {
                heard.set(json_value(&chat_shown(&said_of, &item)));
            },
            move |_why| {
                ended.set(json_value(&chat_shown(&lost, &Json::Null)));
            },
        );
        state.borrow_mut().watch = Some(watch);
    });
}

pub fn install(host: &ScriptHost) {
    host.async_action("environment.get", |arg| {
        let (space, device) = (field(&arg, "space"), field(&arg, "device"));
        async move {
            let space = space.ok_or("no project")?;
            let reply = call("GetProjectEnvironment", json!({ "spaceId": space }), device).await?;
            Ok(json_value(&environment_shown(&reply)))
        }
    });
    host.async_action("environment.set", |arg| {
        let allowed = crate::plugins::preview::refuse("environment.set");
        let (space, device) = (field(&arg, "space"), field(&arg, "device"));
        let asked = environment_asked(&arg.field("environment").map(value_json).unwrap_or(Json::Null));
        async move {
            allowed?;
            let space = space.ok_or("no project")?;
            let environment = asked?;
            let reply = call("SetProjectEnvironment", json!({ "spaceId": space, "environment": environment }), device).await?;
            Ok(json_value(&environment_shown(if reply.is_object() { &reply } else { &environment })))
        }
    });
    host.async_action("environment.suggest", |arg| {
        let (space, device) = (field(&arg, "space"), field(&arg, "device"));
        async move {
            let space = space.ok_or("no project")?;
            let reply = call("SuggestProjectEnvironment", json!({ "spaceId": space }), device).await?;
            Ok(json_value(&suggestions_shown(&reply)))
        }
    });
    host.async_action("environment.resolve", |arg| {
        let allowed = crate::plugins::preview::refuse("environment.resolve");
        let (chat, device, action) = (field(&arg, "chat"), field(&arg, "device"), field(&arg, "action"));
        async move {
            allowed?;
            let chat = chat.ok_or("no chat")?;
            let action = action.filter(|a| a == "retry" || a == "startAnyway").ok_or("Say retry or startAnyway")?;
            call("ResolveChatEnvironment", json!({ "chatId": chat, "action": action }), device).await.map(|_| Value::Nil)
        }
    });

    let shared = Rc::new(host.shared("environment.chat", Value::Nil));
    let state = Rc::new(RefCell::new(Follow::default()));
    {
        let (state, shared) = (Rc::downgrade(&state), Rc::downgrade(&shared));
        engine::get().on_connect(move |rpc| {
            if let (Some(state), Some(shared)) = (state.upgrade(), shared.upgrade()) {
                state.borrow_mut().watch = None;
                follow(&state, &shared, rpc.clone());
            }
        });
    }
    host.action("environment.watch", move |arg| {
        let chat = field(&arg, "chat");
        let stop = arg.field("stop").is_some_and(|s| s.truthy());
        let mut f = state.borrow_mut();
        // A chat that is leaving stops only its own: the one that follows may have asked already.
        if stop {
            if f.chat != chat {
                return;
            }
        } else if f.chat == chat && f.watch.is_some() {
            return;
        }
        f.asked += 1;
        f.watch = None;
        f.chat = if stop { None } else { chat };
        f.device = field(&arg, "device");
        shared.set(Value::Nil);
        drop(f);
        if let Some(rpc) = engine::get().current() {
            follow(&state, &shared, rpc);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_environment_is_read_with_its_defaults_and_taken_tidied() {
        assert_eq!(
            environment_shown(&json!({ "environment": null })),
            json!({ "copy": [], "startup": [], "waitForReady": true, "timeoutSeconds": 300 })
        );
        let asked = environment_asked(&json!({
            "copy": [" .env ", "apps\\web\\.env.local", ".env", ""],
            "startup": [
                { "title": "", "command": "npm run dev", "ready": { "kind": "port", "port": 3000.0 } },
                { "id": "s2", "title": "Worker", "command": "cargo run -p worker", "ready": { "kind": "output", "text": "listening" } },
                { "title": "Seed", "command": "npm run seed" },
            ],
            "waitForReady": false,
            "timeoutSeconds": 5.0,
        }))
        .unwrap();
        assert_eq!(asked["copy"], json!([".env", "apps/web/.env.local"]));
        assert_eq!(asked["startup"][0]["title"], "npm run dev");
        assert_eq!(asked["startup"][0]["ready"], json!({ "kind": "port", "port": 3000 }));
        assert_eq!(asked["startup"][1]["id"], "s2");
        assert_eq!(asked["startup"][2]["ready"], json!({ "kind": "exit" }));
        assert!(asked["startup"][0]["id"].as_str().is_some_and(|id| !id.is_empty()));
        assert_eq!((asked["waitForReady"].as_bool(), asked["timeoutSeconds"].as_u64()), (Some(false), Some(MIN_TIMEOUT)));
    }

    #[test]
    fn an_environment_out_of_the_project_or_half_said_is_refused_in_words() {
        for (asked, says) in [
            (json!({ "copy": ["../secrets/.env"] }), "isn't inside the project"),
            (json!({ "copy": ["/etc/passwd"] }), "isn't inside the project"),
            (json!({ "copy": ["C:/Users/x/.env"] }), "isn't inside the project"),
            (json!({ "startup": [{ "command": " " }] }), "Command 1 has nothing to run"),
            (json!({ "startup": [{ "command": "web", "ready": { "kind": "port", "port": 0 } }] }), "give the port"),
            (json!({ "startup": [{ "command": "web", "ready": { "kind": "output", "text": "" } }] }), "give the text"),
            (json!({ "startup": [{ "command": "web", "ready": { "kind": "later" } }] }), "unknown way"),
        ] {
            let error = environment_asked(&asked).unwrap_err();
            assert!(error.contains(says), "{asked}: {error}");
        }
    }

    #[test]
    fn suggestions_carry_paths_and_sizes_only() {
        let shown = suggestions_shown(&json!({ "copy": [{ "path": ".env", "bytes": 120, "content": "SECRET=1" }, { "bytes": 3 }] }));
        assert_eq!(shown, json!({ "copy": [{ "path": ".env", "bytes": 120 }] }));
    }

    #[test]
    fn a_chats_environment_is_none_until_the_engine_says_otherwise() {
        assert_eq!(chat_shown("c1", &Json::Null), json!({ "chat": "c1", "state": "none", "steps": [] }));
        let shown = chat_shown("c1", &json!({ "state": "failed", "steps": [
            { "id": "copy", "title": "Copy 2 files", "state": "ready" },
            { "id": "web", "title": "npm run dev", "state": "failed", "detail": "exited with 1", "terminalId": "t9" },
        ]}));
        assert_eq!(shown["state"], "failed");
        assert_eq!(shown["steps"][1], json!({ "id": "web", "title": "npm run dev", "state": "failed", "detail": "exited with 1", "terminalId": "t9" }));
        assert_eq!(chat_shown("c1", &json!({ "state": "odd" }))["state"], "none");
    }

    #[test]
    fn preview_refuses_what_writes() {
        for action in ["environment.set", "environment.resolve"] {
            assert!(crate::plugins::preview::blocked(action), "{action}");
        }
        for action in ["environment.get", "environment.suggest", "environment.watch", "routines.runs", "routines.check_trigger"] {
            assert!(!crate::plugins::preview::blocked(action), "{action}");
        }
    }
}
