//! The team of the organization the person is signed in to, for the pages:
//! the engine's `WatchTeam` as the shared value `team`, and what the person
//! asks of the team through it. A team is beside the person's own account
//! and never part of it (`roster.rs` is their own agents), so nothing here
//! is mixed into the chats, the agents or the devices of theirs.
//!
//! What the person may do (`canChat`, `canManage`, `role`, `access`) is the
//! engine's to say and is passed on as said; nothing here works a right out.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::Duration,
};

use serde::Deserialize;
use serde_json::{Value as Json, json};
use wavex_proto::{ChatIndicator, SeenMarks, Session};
use zgx_script::{ScriptHost, Shared, Value};

use crate::auth::text;
use crate::engine::{self, rpc::Watch};
use crate::plugins::{json_value, value_json};
use crate::sessions::{ONLINE_SECS, now_seconds, unix_seconds};

/// How long a chat shown at work is taken at its word before the page looks
/// again: a team's device that went quiet says nothing more.
const LOOK_AGAIN_SECS: u64 = 50;

#[derive(Default)]
struct Team {
    shared: RefCell<Vec<Shared>>,
    now: RefCell<Json>,
    watch: RefCell<Option<Watch>>,
    looking: Cell<bool>,
}

thread_local! {
    static TEAM: Rc<Team> = Rc::new(Team::default());
}

fn moment(at: &Json) -> Option<chrono::DateTime<chrono::Utc>> {
    at.as_str().and_then(unix_seconds).and_then(|at| chrono::DateTime::from_timestamp(at, 0))
}

/// A moment the edge keeps in milliseconds, as the seconds a script counts in.
fn seconds_of(ms: &Json) -> Json {
    ms.as_i64().filter(|ms| *ms > 0).map_or(Json::Null, |ms| json!(ms / 1000))
}

/// What each of the team's chats is doing: the row that says the most
/// lately, where a chat has several.
fn sessions_of(now: &Json) -> HashMap<String, Session> {
    let mut out: HashMap<String, Session> = HashMap::new();
    for row in now["sessions"].as_array().into_iter().flatten() {
        let Ok(session) = Session::deserialize(row) else { continue };
        match out.get(&session.chat_id) {
            Some(held) if held.updated_at >= session.updated_at => {}
            _ => {
                out.insert(session.chat_id.clone(), session);
            }
        }
    }
    out
}

/// How a chat stands, in the words every list of chats uses.
fn status_of(chat: &Json, session: Option<&Session>, at: chrono::DateTime<chrono::Utc>) -> Option<&'static str> {
    let marks = SeenMarks { last_message_at: moment(&chat["lastMessageAt"]), last_seen_at: moment(&chat["lastSeenAt"]) };
    match wavex_proto::view::display_status_from(marks, session, at) {
        ChatIndicator::Working => Some("working"),
        ChatIndicator::Waiting => Some("waiting"),
        ChatIndicator::AwaitingInput => Some("input"),
        ChatIndicator::Errored => Some("failed"),
        ChatIndicator::Completed => Some("done"),
        ChatIndicator::Idle => None,
    }
}

/// One of the member's chats with a team's agent, as the pages list it.
fn chat_shown(chat: &Json, agent: &str, session: Option<&Session>, at: chrono::DateTime<chrono::Utc>) -> Json {
    let id = chat["id"].as_str().unwrap_or_default();
    let created = chat["createdAt"].as_str().and_then(unix_seconds).unwrap_or(0);
    let updated = chat["lastMessageAt"].as_str().and_then(unix_seconds).unwrap_or(created);
    let mut shown = json!({
        "id": id,
        "agent": agent,
        "title": chat["title"].as_str().unwrap_or_default(),
        "thread": chat["threadId"].as_str().unwrap_or(id),
        "readOnly": chat["readOnly"] == true,
        "archived": chat["archived"] == true,
        "created": created,
        "updated": updated,
    });
    if let Some(status) = status_of(chat, session, at) {
        shown["status"] = json!(status);
    }
    if let Some(name) = chat["memberName"].as_str().filter(|name| !name.trim().is_empty()) {
        shown["memberName"] = json!(name);
    }
    // Why nothing is written into it, where the engine says: started by the agent, or its agent takes nothing now.
    if let Some(why) = chat["readOnlyReason"].as_str() {
        shown["readOnlyReason"] = json!(why);
    }
    shown
}

/// One of a team's agents as the pages read it: its row as the engine said
/// it, whatever it comes to carry, with its chats as rows of a list.
fn agent_shown(agent: &Json, sessions: &HashMap<String, Session>, at: chrono::DateTime<chrono::Utc>) -> Json {
    let id = agent["id"].as_str().unwrap_or_default();
    let mut shown = agent.clone();
    let chats: Vec<Json> = agent["chats"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|chat| chat_shown(chat, id, chat["id"].as_str().and_then(|chat| sessions.get(chat)), at))
        .collect();
    if let Some(object) = shown.as_object_mut() {
        object.insert("chats".into(), Json::Array(chats));
        object.insert("consentedAt".into(), seconds_of(&agent["consentedAtMs"]));
        object.remove("consentedAtMs");
    }
    shown
}

/// A word a device row may come to say of whether it can be reached.
fn said_online(row: &Json) -> Option<bool> {
    ["online", "reachable"].iter().find_map(|key| row[*key].as_bool())
}

/// The team's devices as the pages read them: one entry a device, from what
/// the edge keeps of it (an admin is told) and what it says of itself.
/// `online` is there only where something says so: the engine's list of the
/// devices heard from just now (`liveDevices`) where it sends one, and how
/// long ago a device was seen where it doesn't.
fn devices_shown(now: &Json, at: i64) -> Json {
    let live: Option<Vec<&str>> = now["liveDevices"].as_array().map(|live| live.iter().filter_map(Json::as_str).collect());
    let synced = now["synced"] == true;
    let mut out: Vec<Json> = Vec::new();
    for record in now["deviceRecords"].as_array().into_iter().flatten() {
        let Some(id) = record["deviceId"].as_str() else { continue };
        let mut shown = json!({
            "id": id,
            "enrolled": record["enrolled"] == true,
            "created": seconds_of(&record["createdAt"]),
            "listed": true,
        });
        if let Some(name) = record["name"].as_str().filter(|name| !name.trim().is_empty()) {
            shown["name"] = json!(name);
        }
        if let Some(online) = said_online(record) {
            shown["online"] = json!(online);
        }
        out.push(shown);
    }
    for device in now["devices"].as_array().into_iter().flatten() {
        let Some(id) = device["id"].as_str() else { continue };
        let at_row = match out.iter().position(|shown| shown["id"] == id) {
            Some(at_row) => at_row,
            None => {
                out.push(json!({ "id": id, "enrolled": true }));
                out.len() - 1
            }
        };
        let shown = &mut out[at_row];
        if shown["name"].is_null()
            && let Some(name) = device["name"].as_str().filter(|name| !name.trim().is_empty())
        {
            shown["name"] = json!(name);
        }
        for key in ["platform", "version"] {
            if let Some(said) = device[key].as_str().filter(|said| !said.is_empty()) {
                shown[key] = json!(said);
            }
        }
        let seen = device["lastSeenAt"].as_str().and_then(unix_seconds);
        // A device the engine didn't hear from just now may still be up: it is said to be away only once the team's view is in step, never from what this device kept from before.
        let heard = match &live {
            Some(live) if live.contains(&id) => Some(true),
            Some(_) if synced => Some(false),
            _ => None,
        };
        match (said_online(device).or(heard), seen) {
            (Some(online), seen) => {
                shown["online"] = json!(online);
                if let Some(seen) = seen.filter(|_| !online) {
                    shown["seen"] = json!(seen);
                }
            }
            // An engine that names the devices it heard from says nothing of this one yet: only when it was last seen.
            (None, Some(seen)) if live.is_some() => shown["seen"] = json!(seen),
            (None, Some(seen)) => {
                let online = at - seen <= ONLINE_SECS;
                shown["online"] = json!(online);
                if !online {
                    shown["seen"] = json!(seen);
                }
            }
            (None, None) => {}
        }
    }
    Json::Array(out)
}

/// What the pages read: whether the team has been heard of at all, whether
/// it lets the person in, and its agents, groups, devices and grants.
fn shown(now: &Json, at: i64) -> Json {
    let moment = chrono::DateTime::from_timestamp(at, 0).unwrap_or_default();
    let (access, reason) = match now["access"]["state"].as_str() {
        Some("member") => ("member", Json::Null),
        Some("closedOut") => ("closed", now["access"]["reason"].clone()),
        _ => ("none", Json::Null),
    };
    let sessions = sessions_of(now);
    let agents: Vec<Json> =
        now["agents"].as_array().into_iter().flatten().map(|agent| agent_shown(agent, &sessions, moment)).collect();
    let list = |key: &str| now.get(key).filter(|list| list.is_array()).cloned().unwrap_or_else(|| json!([]));
    json!({
        "state": if now.is_object() { "ready" } else { "loading" },
        "access": access,
        "reason": reason,
        "org": now["orgId"].as_str().unwrap_or_default(),
        "member": now["memberId"].as_str().unwrap_or_default(),
        // The organization's name as the engine heard it from the sign-in, where it did.
        "orgName": now["orgName"].as_str().map(str::trim).filter(|name| !name.is_empty()),
        "synced": now["synced"] == true,
        "admin": now["role"] == "admin",
        "agents": agents,
        "groups": list("groups"),
        "devices": devices_shown(now, at),
        "grants": list("grants"),
    })
}

/// The team's chats as the chat view keeps them beside the person's own:
/// each row marked as a team's, so nothing is asked of the machine it runs on.
fn chat_rows(now: &Json) -> Vec<Json> {
    let mut rows = Vec::new();
    for agent in now["agents"].as_array().into_iter().flatten() {
        for chat in agent["chats"].as_array().into_iter().flatten() {
            let mut row = chat.clone();
            row["team"] = json!(true);
            rows.push(row);
        }
    }
    rows
}

/// A member as the grants dialog reads them. Whom a grant names is
/// `memberId`: one the edge didn't say can be given nothing from here.
fn member_shown(member: &Json) -> Json {
    let said = |key: &str| member[key].as_str().filter(|said| !said.trim().is_empty());
    let mut shown = json!({ "id": member["id"], "you": member["you"] == true });
    for key in ["memberId", "name", "email", "role", "avatar", "title", "username"] {
        if let Some(said) = said(key) {
            shown[key] = json!(said);
        }
    }
    // An edge that names them by `userId` is read the same.
    if shown["memberId"].is_null()
        && let Some(id) = said("userId")
    {
        shown["memberId"] = json!(id);
    }
    shown
}

/// The line the admin runs on the computer that becomes the team's device,
/// in whichever shell it has: cmd, PowerShell, bash or zsh. What the edge
/// issues is `{org}.{owner}.{device}.{code}`, ids and a base64url code in
/// letters, digits, `-`, `_` and `.` (`edge/src/team-devices.ts`), which
/// each of those takes as one word as it stands, so it is written bare: no
/// quoting means the same in all four (cmd takes `'…'` for part of the
/// word). Anything else goes in double quotes, the one quoting they share.
fn login_command(enroll: &str) -> String {
    let bare = enroll.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && enroll.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if bare { format!("wavex login --code {enroll}") } else { format!("wavex login --code \"{enroll}\"") }
}

/// A device just added: what it is, the command that signs it in, and the
/// second its line runs out.
fn added_device_shown(reply: &Json) -> Json {
    let enroll = reply["enroll"].as_str().unwrap_or_default();
    json!({
        "id": reply["deviceId"],
        "name": reply["name"],
        "enrolled": reply["enrolled"] == true,
        "created": seconds_of(&reply["createdAt"]),
        "command": login_command(enroll),
        "expires": seconds_of(&reply["expiresAt"]),
    })
}

/// An agent's patch as the engine takes it: an empty text clears what can
/// be cleared, an empty table is an empty list, and what only one of the
/// person's own agents has (a voice, a place to run in, being the chief) is
/// never sent for a team's.
fn agent_asked(patch: Json) -> Json {
    let patch = crate::roster::lists(crate::roster::patch_of(patch, &["role", "groupId", "config"]), &["allowedIntegrations", "allowedServers"]);
    let mut patch = patch;
    if let Some(object) = patch.as_object_mut() {
        for key in ["voice", "place", "chief", "mainChatId"] {
            object.remove(key);
        }
    }
    patch
}

/// What one of the team's devices answers `method` with: the team asks it
/// for the person (`AskTeamDevice`), and says in its own words when it
/// won't, or the device can't be reached or didn't answer in time.
async fn ask_device(device: String, method: &'static str, params: Json) -> Result<Json, String> {
    let reply = ask("AskTeamDevice", json!({ "deviceId": device, "method": method, "params": params })).await?;
    Ok(reply["result"].clone())
}

/// The harnesses a team's device lists, as who sets up a team's agent picks
/// one: those it has and runs, each with whether it runs a member's chat at
/// all. Older devices can still advertise unrestricted harnesses.
fn device_harnesses_shown(listed: &Json) -> Json {
    let restricted_access = |h: &Json| {
        h["accessModes"]
            .as_array()
            .is_none_or(|modes| modes.iter().any(|mode| matches!(mode.as_str(), Some("supervised" | "auto-accept-edits" | "auto"))))
    };
    let harnesses = listed
        .as_array()
        .into_iter()
        .flatten()
        .filter(|h| {
            h["id"].as_str().is_some_and(|id| !id.is_empty() && id != "mock")
                && h["installed"].as_bool() != Some(false)
                && h["enabled"].as_bool() != Some(false)
        })
        .map(|h| {
            let id = h["id"].as_str().unwrap_or_default();
            let permitted = matches!(id, "codex" | "muse");
            let fits = restricted_access(h);
            let mut shown = json!({ "id": id, "label": h["name"].as_str().filter(|name| !name.trim().is_empty()).unwrap_or(id), "fits": permitted && fits });
            if !permitted && fits {
                shown["restricted"] = json!(true);
            }
            shown
        })
        .collect();
    Json::Array(harnesses)
}

/// The models a harness on a team's device lists, by the id a config names.
fn device_models_shown(listed: &Json) -> Json {
    let models = listed
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["id"].as_str().filter(|id| !id.is_empty())?;
            let mut shown = json!({ "id": id, "label": m["label"].as_str().filter(|label| !label.trim().is_empty()).unwrap_or(id) });
            if m["default"].as_bool() == Some(true) {
                shown["default"] = json!(true);
            }
            Some(shown)
        })
        .collect();
    Json::Array(models)
}

impl Team {
    fn value(&self) -> Value {
        json_value(&shown(&self.now.borrow(), now_seconds()))
    }

    fn publish(&self) {
        let value = self.value();
        for shared in self.shared.borrow().iter() {
            shared.set(value.clone());
        }
    }

    fn heard(self: &Rc<Self>, item: Json) {
        if *self.now.borrow() == item {
            return;
        }
        crate::chat::team_heard(chat_rows(&item), item["sessions"].as_array().cloned().unwrap_or_default());
        *self.now.borrow_mut() = item;
        self.publish();
        self.look_again();
    }

    /// A chat shown at work is looked at again in a while: its device may
    /// have gone quiet without a last word.
    fn look_again(self: &Rc<Self>) {
        let live = self.now.borrow()["sessions"].as_array().is_some_and(|rows| !rows.is_empty());
        if !live || self.looking.replace(true) {
            return;
        }
        let me = Rc::downgrade(self);
        engine::get().spawn(async move {
            zgx::timer::sleep(Duration::from_secs(LOOK_AGAIN_SECS)).await;
            let Some(me) = me.upgrade() else { return };
            me.looking.set(false);
            me.publish();
            me.look_again();
        });
    }
}

fn id_of(args: &Value, key: &str) -> String {
    args.field(key).map(text).unwrap_or_default()
}

fn named(args: &Value, key: &str) -> Option<String> {
    Some(id_of(args, key).trim().to_owned()).filter(|said| !said.is_empty())
}

async fn ask(method: &'static str, params: Json) -> Result<Json, String> {
    engine::get().call(method, params).await
}

/// What a member says of a chat of theirs with a team's agent: the engine
/// takes it for the team's registry.
async fn say_of_chat(params: Json) -> Result<Value, String> {
    ask("Mutate", params).await.map(|_| Value::Nil)
}

pub fn install(host: &ScriptHost) {
    let team = TEAM.with(Rc::clone);
    team.shared.borrow_mut().push(host.shared("team", team.value()));
    if team.shared.borrow().len() == 1 {
        let weak = Rc::downgrade(&team);
        engine::get().on_connect(move |rpc| {
            let Some(team) = weak.upgrade() else { return };
            // An engine from before teams answers with an error and no
            // item: the pages then show none.
            let heard = Rc::downgrade(&team);
            let watch = rpc.watch("WatchTeam", json!({}), move |item| {
                if let Some(team) = heard.upgrade() {
                    team.heard(item);
                }
            });
            *team.watch.borrow_mut() = Some(watch);
        });
    }

    // Asks the team again now: reading changes nothing.
    host.async_action("team.refresh", |_| async move { ask("RefreshTeam", json!({})).await.map(|_| Value::Nil) });

    host.async_action("team.start_chat", |args| {
        let allowed = crate::plugins::preview::refuse("team.start_chat");
        let mut params = json!({ "agentId": id_of(&args, "agent") });
        if let Some(title) = named(&args, "title") {
            params["title"] = json!(title);
        }
        async move {
            allowed?;
            let reply = ask("StartTeamChat", params).await?;
            Ok(json_value(&reply["chatId"]))
        }
    });

    // A message to a chat with a team's agent: words only, left in its room
    // for the team's device. What it runs with and where is the team's, so
    // nothing of that is sent, and no file. Answers with the id the words
    // wait under, which the message keeps once the device takes it.
    host.async_action("team.send", |args| {
        let allowed = crate::plugins::preview::refuse("team.send");
        let hold = args.field("running").is_some_and(|v| v.truthy());
        let params = json!({ "chatId": id_of(&args, "chat"), "text": id_of(&args, "text"), "holdForTurnEnd": hold });
        async move {
            allowed?;
            let reply = ask("QueueMessage", params).await?;
            Ok(json_value(&reply["id"]))
        }
    });

    host.async_action("team.rename_chat", |args| {
        let allowed = crate::plugins::preview::refuse("team.rename_chat");
        let params = json!({ "op": "renameChat", "chatId": id_of(&args, "id"), "title": id_of(&args, "title") });
        async move {
            allowed?;
            say_of_chat(params).await
        }
    });
    host.async_action("team.set_chat_archived", |args| {
        let allowed = crate::plugins::preview::refuse("team.set_chat_archived");
        let archived = args.field("archived").is_some_and(|v| v.truthy());
        let params = json!({ "op": "setChatArchived", "chatId": id_of(&args, "id"), "archived": archived });
        async move {
            allowed?;
            say_of_chat(params).await
        }
    });
    host.async_action("team.delete_chat", |args| {
        let allowed = crate::plugins::preview::refuse("team.delete_chat");
        let params = json!({ "op": "deleteChat", "chatId": id_of(&args, "id") });
        async move {
            allowed?;
            say_of_chat(params).await
        }
    });
    host.async_action("team.seen", |args| {
        let params = json!({ "op": "markChatSeen", "chatId": id_of(&args, "id") });
        async move { say_of_chat(params).await }
    });

    host.async_action("team.set_consent", |args| {
        let allowed = crate::plugins::preview::refuse("team.set_consent");
        let mut params = json!({
            "agentId": id_of(&args, "agent"),
            "consent": args.field("consent").is_some_and(|v| v.truthy()),
        });
        // The apps it is said for, where the page names them.
        if let Some(apps) = args.field("apps").map(|apps| value_json(&apps)).filter(Json::is_array) {
            params["apps"] = apps;
        }
        async move {
            allowed?;
            ask("SetTeamConsent", params).await.map(|_| Value::Nil)
        }
    });

    host.async_action("team.save_agent", |args| {
        let allowed = crate::plugins::preview::refuse("team.save_agent");
        let id = Some(id_of(&args, "id")).filter(|id| !id.is_empty()).unwrap_or_else(crate::sessions::new_id);
        let patch = agent_asked(args.field("agent").map(|a| value_json(&a)).unwrap_or(Json::Null));
        async move {
            allowed?;
            let reply = ask("SaveTeamAgent", json!({ "agentId": id, "agent": patch })).await?;
            Ok(json_value(&reply["agent"]))
        }
    });
    host.async_action("team.set_agent_archived", |args| {
        let allowed = crate::plugins::preview::refuse("team.set_agent_archived");
        let archived = args.field("archived").is_some_and(|v| v.truthy());
        let params = json!({ "agentId": id_of(&args, "id"), "archived": archived });
        async move {
            allowed?;
            ask("SetTeamAgentArchived", params).await.map(|_| Value::Nil)
        }
    });
    host.async_action("team.delete_agent", |args| {
        let allowed = crate::plugins::preview::refuse("team.delete_agent");
        let params = json!({ "agentId": id_of(&args, "id") });
        async move {
            allowed?;
            ask("DeleteTeamAgent", params).await.map(|_| Value::Nil)
        }
    });

    host.async_action("team.save_group", |args| {
        let allowed = crate::plugins::preview::refuse("team.save_group");
        let id = Some(id_of(&args, "id")).filter(|id| !id.is_empty()).unwrap_or_else(crate::sessions::new_id);
        let patch = crate::roster::patch_of(args.field("group").map(|g| value_json(&g)).unwrap_or(Json::Null), &["hue", "leadAgentId", "orderKey"]);
        async move {
            allowed?;
            ask("SaveTeamAgentGroup", json!({ "groupId": id, "group": patch })).await?;
            Ok(Value::from(id.as_str()))
        }
    });
    host.async_action("team.delete_group", |args| {
        let allowed = crate::plugins::preview::refuse("team.delete_group");
        let params = json!({ "groupId": id_of(&args, "id") });
        async move {
            allowed?;
            ask("DeleteTeamAgentGroup", params).await.map(|_| Value::Nil)
        }
    });

    host.async_action("team.set_grant", |args| {
        let allowed = crate::plugins::preview::refuse("team.set_grant");
        // No level takes back what they were given.
        let level = named(&args, "level").filter(|level| level != "none");
        let params = json!({ "agentId": id_of(&args, "agent"), "memberId": id_of(&args, "member"), "level": level });
        async move {
            allowed?;
            ask("SetTeamAgentGrant", params).await.map(|_| Value::Nil)
        }
    });
    // The people of the organization, for saying who may use an agent.
    // Reading changes nothing.
    host.async_action("team.members", |_| async move {
        let reply = ask("ListTeamMembers", json!({})).await?;
        let members: Vec<Json> = reply["members"].as_array().into_iter().flatten().map(member_shown).collect();
        Ok(json_value(&Json::Array(members)))
    });

    // What one of the team's devices offers to run an agent with, for who
    // sets one up: asked of the device through the team, which says who may
    // ask. Reading changes nothing.
    host.async_action("team.device_harnesses", |args| {
        let device = id_of(&args, "device");
        async move {
            let listed = ask_device(device, "ListHarnesses", json!({})).await?;
            Ok(json_value(&device_harnesses_shown(&listed)))
        }
    });
    host.async_action("team.device_models", |args| {
        let (device, harness) = (id_of(&args, "device"), id_of(&args, "harness"));
        async move {
            let listed = ask_device(device, "ListModels", json!({ "harness": harness })).await?;
            Ok(json_value(&device_models_shown(&listed)))
        }
    });

    host.async_action("team.add_device", |args| {
        let allowed = crate::plugins::preview::refuse("team.add_device");
        let name = named(&args, "name");
        async move {
            allowed?;
            let reply = ask("AddTeamDevice", json!({ "name": name })).await?;
            Ok(json_value(&added_device_shown(&reply)))
        }
    });
    host.async_action("team.remove_device", |args| {
        let allowed = crate::plugins::preview::refuse("team.remove_device");
        let params = json!({ "deviceId": id_of(&args, "device") });
        async move {
            allowed?;
            ask("RemoveTeamDevice", params).await.map(|_| Value::Nil)
        }
    });
}

#[cfg(test)]
mod tests;
