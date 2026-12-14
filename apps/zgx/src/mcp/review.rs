//! One review per visible confirmation. Keep the opaque revision, the original
//! response and the connection in Rust. Never reinterpret a failed read as 2.x.
use super::*;
use sha2::{Digest, Sha256};
use std::pin::Pin;
use wavex_proto::{AgentChange, AgentRequest, McpChange, McpRequestView, McpServersSnapshot, McpTransport};

type Reply = Result<Json, String>;
pub(crate) type Call = Rc<dyn Fn(&str, Json) -> Pin<Box<dyn Future<Output = Reply>>>>;
const CHANGED: &str = "Request unavailable or changed";

#[derive(PartialEq)]
struct Review {
    info: Json,
    revision: Option<String>,
    row: Json,
    context: Json,
    card: Json,
}

struct Pending {
    call: Call,
    shown: Rc<Review>,
    view: Json,
    approve: bool,
    kind: &'static str,
    id: String,
    reading: bool,
}

fn digest(value: &Json) -> String {
    format!("{:x}", Sha256::digest(value.to_string().as_bytes()))
}

fn valid_digest(v: &Json) -> bool {
    v.as_str().is_some_and(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
}

// The sessions bridge exposes chat bindings, not whole protocol Chats. Keep
// this projection in step with wavex_proto::agent_requests::review_context.
fn registry(row: &Json, view: &Json) -> Json {
    let chat = |id: &Json| id.as_str().and_then(|id| view["chats"].get(id));
    let binding = |c: &Json| json!([c["id"], c["device"], c["agent_id"], c["parent"]]);
    let agent = |id: &Json| id.as_str().and_then(crate::roster::review_agent);
    let target = agent(&row["change"]["agentId"]);
    let main = target.as_ref().and_then(|a| chat(&a["mainChatId"])).map(binding);
    let mut path = vec![];
    let mut next = &row["chatId"];
    let mut asker = None;
    for _ in 0..16 {
        let Some(c) = chat(next) else { break };
        path.push(binding(c));
        if c["agent_id"].is_string() {
            asker = agent(&c["agent_id"]);
            break;
        }
        next = &c["parent"];
    }
    json!([target, main, path, asker])
}

// Return only the selected public setup. No token, private configuration,
// raw headers, environment values, errors or unrelated servers enter Luau.
fn server_card(snapshot: &Json, change: Option<&McpChange>, grant: Option<&str>, card: &mut Json) -> bool {
    let Ok(data) = serde_json::from_value::<McpServersSnapshot>(json!({
        "servers":snapshot["servers"], "presets":snapshot["presets"],
    })) else { return false };
    let key = match change {
        Some(McpChange::Add { preset, name, url, command, args, .. }) => {
            let named = name.as_ref().is_some_and(|n| !n.trim().is_empty());
            return match (preset, url, command) {
                (Some(id), None, None) if args.is_empty() => {
                    let mut matches = data.presets.iter().filter(|p| p.id == *id);
                    let Some(p) = matches.next() else { return false };
                    if matches.next().is_some() || p.url.trim().is_empty() { return false; }
                    card["preset"] = json!(p);
                    true
                }
                (None, Some(url), None) => named && !url.trim().is_empty() && args.is_empty(),
                (None, None, Some(program)) => named && !program.trim().is_empty(),
                _ => false,
            };
        }
        Some(McpChange::SetEnabled { server, .. } | McpChange::Remove { server }) => {
            let key = server.trim();
            key.strip_prefix("mcp:").unwrap_or(key)
        }
        None => match grant {
            Some(id) => id,
            None => return true,
        },
    };
    let exact = data.servers.iter().any(|s| s.id == key);
    let mut matches = data.servers.iter().filter(|s| {
        if exact { s.id == key } else { grant.is_none() && s.agent_name.eq_ignore_ascii_case(key) }
    });
    let Some(server) = matches.next() else { return false };
    if matches.next().is_some() || key.is_empty() || server.id.is_empty() { return false; }
    let mut shown = json!(server);
    // McpServerView has serde defaults. Verify the wire fields before treating
    // an empty argument vector as a complete local command.
    let complete = snapshot["servers"].as_array().is_some_and(|rows| rows.contains(&shown))
        && server.storage == wavex_proto::McpStorage::Local;
    shown.as_object_mut().unwrap().remove("lastError");
    card["server"] = shown;
    // This RPC is local. An explicitly empty args array or an origin-only
    // URL is complete here.
    complete && match server.transport {
        McpTransport::Stdio => server.command.as_ref().is_some_and(|s| !s.trim().is_empty()) && server.url.is_none(),
        McpTransport::Http | McpTransport::Sse =>
            server.url.as_ref().is_some_and(|s| !s.trim().is_empty()) && server.command.is_none() && server.args.is_empty(),
    }
}

async fn read(
    call: &Call, kind: &str, id: &str, view: &Json, previous: Option<&Review>,
) -> Result<Review, String> {
    // Deferred engines expose provisional capabilities until the service is ready.
    if call("EngineReady", json!({})).await?["ready"] != true {
        return Err(CHANGED.into());
    }
    let info = call("EngineInfo", json!({})).await?;
    let holder: wavex_proto::EngineInfo = serde_json::from_value(info.clone()).map_err(|_| CHANGED)?;
    if holder.device_id.is_empty() || view["here"] != holder.device_id || previous.is_some_and(|r| r.info != info)
        || wavex_proto::is_cloud_device(&holder.device_id, "") || wavex_proto::is_sandbox_device(&holder.device_id)
        || wavex_proto::is_enrolled_computer(&holder.device_id)
    {
        return Err(CHANGED.into());
    }
    let modern = holder.supports(wavex_proto::capabilities::REQUEST_REVIEW_V1);
    let mut snapshot = if modern {
        call("ReviewRequest", json!({"kind":kind, "id":id})).await?
    } else {
        call(if kind == "agent" { "ListAgentRequests" } else { "ListMcpServers" }, json!({})).await?
    };
    let rows = snapshot["requests"].as_array().ok_or(CHANGED)?;
    let mut matching = rows.iter().filter(|r| r["id"] == id);
    let row = matching.next().ok_or(CHANGED)?.clone();
    if matching.next().is_some() || row["status"] != "pending" || (modern && rows.len() != 1) {
        return Err(CHANGED.into());
    }
    let context = registry(&row, view);
    let mut can = false;
    let revision = if modern {
        if !valid_digest(&snapshot["revision"]) || !valid_digest(&snapshot["contextHash"]) {
            return Err(CHANGED.into());
        }
        can = snapshot["canApprove"].as_bool().ok_or(CHANGED)? && snapshot["contextHash"] == digest(&context);
        Some(snapshot["revision"].as_str().unwrap().to_owned())
    } else {
        None
    };
    let mut card = json!({"kind":kind, "id":id});
    if kind == "agent" {
        let mut shown = crate::roster::request_shown(&row);
        if let Ok(request) = serde_json::from_value::<AgentRequest>(row.clone()) {
            let target = &context[0];
            let change = &request.change;
            let creates = matches!(change, AgentChange::Create { .. });
            can = (can || (!modern && creates)) && json!(request) == row && shown["kind"].is_string()
                && (creates || (target.is_object() && matches!(target["place"].as_str(), Some("host" | "cloud" | "sandbox"))))
                && (row["byAgentId"] == context[3]["id"]);
            match change {
                AgentChange::Delete { .. } if target["place"] == "cloud" => can = false,
                AgentChange::AllowIntegration { .. } if target["place"] != "host" => can = false,
                AgentChange::AllowMcpServer { server_id, .. } => {
                    if !modern {
                        snapshot = call("ListMcpServers", json!({})).await?;
                    }
                    can &= server_card(&snapshot, None, Some(server_id), &mut card);
                }
                _ => {}
            }
            if !target.is_null() {
                card["target"] = json!({"name":target["name"],"place":target["place"],"home":target["homeDeviceId"],"machine":target["runDeviceId"]});
            }
        } else {
            // A future change still has a pending id that can be declined.
            can = false;
            shown["kind"] = Json::Null;
            shown["lines"] = json!([]);
        }
        shown.as_object_mut().ok_or(CHANGED)?.retain(|k,_| matches!(k.as_str(),
            "id" | "kind" | "agentName" | "targetId" | "reason" | "chatId" | "byAgentId" | "reach" | "lines" | "at" | "status"));
        card["row"] = shown;
    } else {
        let request: McpRequestView = serde_json::from_value(row.clone()).map_err(|_| CHANGED)?;
        let complete = server_card(&snapshot, Some(&request.change), None, &mut card);
        let legacy = matches!(&request.change, McpChange::SetEnabled { server, enabled: false }
            if card["server"]["id"] == *server);
        can = (can || (!modern && legacy)) && complete && json!(request) == row;
        card["row"] = json!(request);
        card["row"].as_object_mut().unwrap().remove("error");
    }
    card["canApprove"] = json!(can);
    Ok(Review { info, revision, row, context: json!([context, snapshot["contextHash"], snapshot["canApprove"]]), card })
}

pub(super) fn install(host: &ScriptHost) {
    wire(host, || async {
        let rpc = engine::get().connection(Duration::ZERO).await.ok_or(CHANGED)?;
        Ok(Rc::new(move |method: &str, params| rpc.call(method, params)) as Call)
    });
}

pub(crate) fn wire<F>(host: &ScriptHost, connect: impl Fn() -> F + 'static)
where
    F: Future<Output = Result<Call, String>> + 'static,
{
    let reviews = Rc::new(RefCell::new(BTreeMap::<String, Pending>::new()));
    let cancel = reviews.clone();
    host.action("roster.dismiss_review", move |arg| {
        cancel.borrow_mut().remove(&text(&arg));
    });
    let keep = reviews.clone();
    host.async_action("roster.review_request", move |args| {
        let allowed = crate::plugins::preview::refuse("roster.review_request");
        let keep = keep.clone();
        let connection = connect();
        let args = value_json(&args);
        async move {
            allowed?;
            let kind = match args["kind"].as_str() {
                Some("agent") => "agent",
                Some("mcp") => "mcp",
                _ => return Err(CHANGED.into()),
            };
            let id = args["id"].as_str().filter(|s| !s.trim().is_empty()).ok_or(CHANGED)?;
            let approve = args["approve"].as_bool().ok_or(CHANGED)?;
            let call = connection.await?;
            let view = json!({"here":args["here"], "chats":args["chats"]});
            let shown = Rc::new(read(&call, kind, id, &view, None).await.map_err(|_| CHANGED)?);
            let token = crate::sessions::new_id();
            let mut card = shown.card.clone();
            card["token"] = json!(token);
            let mut reviews = keep.borrow_mut();
            if reviews.len() >= 64 { reviews.clear(); }
            reviews.insert(token, Pending { call, shown, view, approve, kind, id:id.to_owned(), reading:false });
            Ok(json_value(&card))
        }
    });
    for (kind, name) in [("agent", "roster.answer_request"), ("mcp", "mcp.resolve_request")] {
        let reviews = reviews.clone();
        host.async_action(name, move |args| {
            let allowed = match name {
                "mcp.resolve_request" => crate::plugins::preview::refuse("mcp.resolve_request"),
                "roster.answer_request" => crate::plugins::preview::refuse("roster.answer_request"),
                _ => unreachable!(),
            };
            let reviews = reviews.clone();
            let args = value_json(&args);
            async move {
                allowed?;
                let token = args["token"].as_str().ok_or(CHANGED)?;
                let (call, shown, view) = {
                    let mut reviews = reviews.borrow_mut();
                    let p = reviews.get_mut(token).ok_or(CHANGED)?;
                    if p.reading || p.kind != kind || args["id"] != p.id || args["approve"] != p.approve {
                        return Err(CHANGED.into());
                    }
                    p.reading = true;
                    (p.call.clone(), p.shown.clone(), p.view.clone())
                };
                let id = args["id"].as_str().ok_or(CHANGED)?;
                let fresh = read(&call, kind, id, &view, Some(&shown)).await;
                // The card can disappear or be replaced while the read runs.
                let pending = reviews.borrow_mut().remove(token).ok_or(CHANGED)?;
                let approve = pending.approve;
                if fresh.as_ref().ok() != Some(&shown) || (approve && shown.card["canApprove"] != true) {
                    return Err(CHANGED.into());
                }
                let mut params = json!({"id":id,"approve":approve});
                let method = if let Some(revision) = &shown.revision {
                    params["kind"] = json!(kind);
                    params["expectedRevision"] = json!(revision);
                    "ResolveReviewedRequest"
                } else if kind == "agent" {
                    "ResolveAgentRequest"
                } else {
                    "ResolveMcpRequest"
                };
                let reply = call(method, params).await.map_err(|_| CHANGED)?;
                let done = if kind == "agent" { &reply["request"] } else { &reply };
                if done["id"] != id || (done["status"] != "failed"
                    && done["status"] != if approve { "approved" } else { "declined" })
                {
                    return Err(CHANGED.into());
                }
                if kind == "mcp" {
                    if let Ok(snapshot) = call("ListMcpServers", json!({})).await && snapshot.is_object() {
                        MCP.with(|m| m.take_snapshot(snapshot));
                    }
                }
                Ok(json_value(&json!({"id":id, "status":done["status"], "serverId":done["serverId"]})))
            }
        });
    }
}
