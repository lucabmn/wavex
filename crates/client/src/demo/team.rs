//! The demo's agents: a chief and four agents in two groups, the machines
//! they live on, the tasks handed between them, and what waits on the
//! person. Small on purpose: every lane, every place and every kind of
//! "needs you" is there once.

use std::collections::BTreeMap;

use chrono::Utc;
use serde_json::{Value, json};
use wavex_doc::{RegistryDoc, RegistryRow};
use wavex_proto::{
    Agent, AgentChange, AgentGroup, AgentPlace, AgentRequest, AgentRequestStatus, Device,
    DevicePlacement, IntegrationRequest, IntegrationRequestStatus, McpChange, McpRequestStatus,
    McpRequestView, SessionStatus, SpaceIcon, TaskLane, capabilities,
};

use super::fixtures::{DAY, DemoChat, HOUR, MAC, MIN, STUDIO, VPS, plain};
use crate::client::ms;
use crate::workspace::{DeviceRequests, HeldRequests};

/// Quill's sandbox machine, kept by the MacBook.
pub(crate) const SANDBOX: &str = "sbx-quill";
/// A server with no screen, added with a short code.
pub(crate) const SERVER: &str = "srv-4f7k2m";

pub(crate) const AGENT_REQUEST: &str = "req-ledger";
pub(crate) const INTEGRATION_REQUEST: &str = "req-mail";
pub(crate) const MCP_REQUEST: &str = "req-sentry";

const JUNO: &str = "chat-juno";
const SCOUT: &str = "chat-scout";

/// How readily each computer takes a new agent nobody placed.
pub(crate) const PLACEMENTS: &[(&str, DevicePlacement)] = &[
    (VPS, DevicePlacement::Rare),
    (STUDIO, DevicePlacement::Manual),
    (SERVER, DevicePlacement::Preferred),
];

/// What a computer that holds requests for the person says of itself.
pub(crate) const REQUEST_CAPABILITIES: [&str; 2] =
    [capabilities::AGENT_REQUESTS_V1, capabilities::INTEGRATIONS_V1];

pub(crate) fn server(capabilities: Vec<String>, now: i64) -> Device {
    Device {
        id: SERVER.into(),
        name: "build-box".into(),
        platform: "linux".into(),
        last_seen_at: Some(ms(now)),
        created_at: Some(ms(now - 8 * DAY)),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        cursor_sdk_version: None,
        capabilities,
        placement: Default::default(),
    }
}

/// The sandbox's row as the edge writes it: it alone says which computer
/// keeps the machine (`parentDeviceId`), which no device's own upsert does.
fn sandbox_row(now: i64) -> RegistryRow {
    let fields: BTreeMap<String, Value> = [
        ("id", json!(SANDBOX)),
        ("name", json!("Quill's sandbox")),
        ("platform", json!("linux")),
        ("kind", json!(wavex_proto::SANDBOX_DEVICE_KIND)),
        ("parentDeviceId", json!(MAC)),
        ("lastSeenAt", json!(now)),
        ("createdAt", json!(now - 9 * DAY)),
        ("version", json!(env!("CARGO_PKG_VERSION"))),
        ("capabilities", json!(crate::rpc::capability::ALL_QUEUE)),
    ]
    .into_iter()
    .map(|(field, value)| (field.to_owned(), value))
    .collect();
    RegistryRow {
        kind: wavex_doc::KIND_DEVICES.into(),
        id: SANDBOX.into(),
        seq: 0,
        deleted: false,
        del_hlc: None,
        fields,
        clocks: BTreeMap::new(),
    }
}

fn agents(now: i64) -> Vec<Agent> {
    let agent = |id: &str, name: &str, emoji: &str, hue: &str, role: &str, home: &str, main: &str, age: i64| Agent {
        id: id.into(),
        name: name.into(),
        icon: Some(SpaceIcon { emoji: Some(emoji.into()), image: None, hue: Some(hue.into()) }),
        role: Some(role.into()),
        group_id: None,
        chief: false,
        instructions: String::new(),
        config: None,
        home_device_id: home.into(),
        run_device_id: None,
        place: AgentPlace::Host,
        voice: None,
        allowed_servers: None,
        allowed_integrations: None,
        main_chat_id: Some(main.into()),
        archived: false,
        created_at: ms(now - age),
    };
    vec![
        Agent {
            chief: true,
            instructions: "Keep the team's work moving and tell me what needs a decision.".into(),
            ..agent("juno", "Juno", "🧭", "indigo", "Chief of staff", MAC, JUNO, 12 * DAY)
        },
        Agent {
            group_id: Some("group-product".into()),
            ..agent("scout", "Scout", "🔭", "teal", "Research", MAC, SCOUT, 11 * DAY)
        },
        Agent {
            group_id: Some("group-product".into()),
            place: AgentPlace::Sandbox,
            run_device_id: Some(SANDBOX.into()),
            ..agent("quill", "Quill", "🪶", "amber", "Writing", MAC, "chat-quill", 9 * DAY)
        },
        Agent {
            group_id: Some("group-ops".into()),
            allowed_integrations: Some(vec!["outlook".into()]),
            ..agent("otto", "Otto", "🔧", "orange", "Operations", SERVER, "chat-otto", 8 * DAY)
        },
        // At home on the computer that is away: reads as offline.
        agent("penny", "Penny", "📬", "rose", "Inbox", STUDIO, "chat-penny", 6 * DAY),
    ]
}

fn groups(now: i64) -> Vec<AgentGroup> {
    let group = |id: &str, name: &str, hue: &str, lead: &str, order: &str| AgentGroup {
        id: id.into(),
        name: name.into(),
        hue: Some(hue.into()),
        lead_agent_id: Some(lead.into()),
        order_key: Some(order.into()),
        created_at: ms(now - 11 * DAY),
    };
    vec![
        group("group-product", "Product", "blue", "scout", "a0"),
        group("group-ops", "Operations", "emerald", "otto", "a1"),
    ]
}

/// Each agent's main chat, and the tasks: one per lane, and one more that
/// is done and looked at.
pub(crate) fn chats() -> Vec<DemoChat> {
    let of = |agent: &'static str, chat: DemoChat| DemoChat { agent: Some(agent), ..chat };
    let main = |agent, id, device, title, preview, last_ago_ms, created_ago_ms| {
        of(agent, DemoChat { last_ago_ms, created_ago_ms, ..plain(id, None, device, title, preview) })
    };
    vec![
        main("juno", JUNO, MAC, "Juno", "Two things need you; the rest is moving.", 150 * MIN, 12 * DAY),
        main("scout", SCOUT, MAC, "Scout", "Pricing comparison is under way.", 25 * HOUR, 11 * DAY),
        main("quill", "chat-quill", SANDBOX, "Quill", "Send me the launch notes when they're ready.", 27 * HOUR, 9 * DAY),
        main("otto", "chat-otto", SERVER, "Otto", "Staging is green again after last night's deploy.", 2 * DAY, 8 * DAY),
        main("penny", "chat-penny", STUDIO, "Penny", "Inbox is sorted: four need a reply.", 3 * DAY + 2 * HOUR, 6 * DAY),
        of(
            "scout",
            DemoChat {
                assigned_by: Some(JUNO),
                status: Some(SessionStatus::Working),
                last_ago_ms: 4 * MIN,
                created_ago_ms: 20 * MIN,
                ..plain("chat-task-pricing", None, MAC, "Compare the three pricing pages", "Reading the second page now.")
            },
        ),
        of(
            "quill",
            DemoChat {
                assigned_by: Some(JUNO),
                needs: Some("Pick a subject line: “Welcome aboard” or “Your first week”?"),
                seen: false,
                last_ago_ms: 140 * MIN,
                created_ago_ms: 5 * HOUR,
                ..plain(
                    "chat-task-email",
                    None,
                    SANDBOX,
                    "Draft the onboarding email",
                    "Two subject lines are ready; I need you to pick one.",
                )
            },
        ),
        of(
            "otto",
            DemoChat {
                assigned_by: Some(JUNO),
                status: Some(SessionStatus::Errored),
                seen: false,
                last_ago_ms: 3 * HOUR,
                created_ago_ms: 5 * HOUR,
                ..plain(
                    "chat-task-certs",
                    None,
                    SERVER,
                    "Rotate the staging certificates",
                    "Renewal failed: the DNS challenge timed out.",
                )
            },
        ),
        of(
            "scout",
            DemoChat {
                assigned_by: Some(JUNO),
                completed: true,
                seen: false,
                last_ago_ms: 4 * HOUR,
                created_ago_ms: 6 * HOUR,
                ..plain(
                    "chat-task-support",
                    None,
                    MAC,
                    "Summarise last week's support themes",
                    "Three themes stand out; billing questions lead.",
                )
            },
        ),
        // Handed over by the person, and not begun.
        of(
            "otto",
            DemoChat {
                last_ago_ms: 26 * HOUR,
                created_ago_ms: 26 * HOUR,
                ..plain("chat-task-changelog", None, SERVER, "Tidy the changelog", "Tidy the changelog before Friday's release.")
            },
        ),
        // Handed on by another agent, done and looked at.
        of(
            "quill",
            DemoChat {
                assigned_by: Some(SCOUT),
                completed: true,
                lane: Some(TaskLane::Done),
                last_ago_ms: 29 * HOUR,
                created_ago_ms: 30 * HOUR,
                ..plain("chat-task-faq", None, SANDBOX, "Proofread the pricing FAQ", "Fixed nine typos and two broken links.")
            },
        ),
    ]
}

/// The devices, agents and groups. The chats are seeded with the rest
/// (`fixtures::seed`), which ties each to its agent.
pub(crate) fn seed(doc: &mut RegistryDoc, capabilities: Vec<String>, now: i64) -> Result<(), wavex_doc::DocError> {
    doc.upsert_device(&server(capabilities, now))?;
    // Only an edge writes a sandbox's row; the demo stands in for it.
    let _ = doc.apply_rows(0, vec![sandbox_row(now)]);
    for (device, placement) in PLACEMENTS {
        doc.set_device_placement(device, *placement)?;
    }
    for group in groups(now) {
        doc.save_agent_group(group).map_err(invalid)?;
    }
    for agent in agents(now) {
        doc.save_agent(agent).map_err(invalid)?;
    }
    Ok(())
}

fn invalid(error: wavex_doc::SaveAgentError) -> wavex_doc::DocError {
    match error {
        wavex_doc::SaveAgentError::Doc(error) => error,
        other => wavex_doc::DocError::Schema(other.to_string()),
    }
}

/// What the computers hold for the person to answer: Juno asks for a new
/// agent on the MacBook, Otto to send an email from the server.
pub(crate) fn requests(now: i64) -> HeldRequests {
    let change = AgentChange::Create {
        patch: json!({
            "name": "Ledger",
            "role": "Bookkeeping",
            "instructions": "Match invoices to payments each morning and flag what doesn't add up.",
        })
        .as_object()
        .cloned()
        .unwrap_or_default(),
    };
    let summary = wavex_proto::summarize_agent_change(&change, &agents(now), MAC, Utc::now()).ok();
    let asked = AgentRequest {
        id: AGENT_REQUEST.into(),
        agent_name: summary.as_ref().map_or_else(|| "Ledger".to_owned(), |s| s.agent_name.clone()),
        lines: summary.map(|s| s.lines).unwrap_or_default(),
        change,
        reason: Some("Invoices keep landing on Scout; a bookkeeper would keep research moving.".into()),
        chat_id: Some(JUNO.into()),
        by_agent_id: Some("juno".into()),
        status: AgentRequestStatus::Pending,
        agent_id: None,
        error: None,
        at: now - 35 * MIN,
    };
    let arguments = json!({
        "to": "ops@example.com",
        "subject": "Staging certificates expire on Friday",
        "body": "The automatic renewal failed on the DNS challenge. I'm retrying with a longer timeout and will confirm once it is through.",
    })
    .as_object()
    .cloned()
    .unwrap_or_default();
    let write = IntegrationRequest {
        id: INTEGRATION_REQUEST.into(),
        app: "outlook".into(),
        app_name: "Outlook".into(),
        tool: "send_email".into(),
        title: "Send email".into(),
        lines: wavex_proto::integration_request_lines(&arguments),
        arguments,
        reason: Some("So the team hears about the failed renewal before the certificates run out.".into()),
        chat_id: Some("chat-task-certs".into()),
        by_agent_id: Some("otto".into()),
        status: IntegrationRequestStatus::Pending,
        error: None,
        at: now - 170 * MIN,
    };
    // Scout wants a server of the MacBook's for the errors it reads: a
    // program the MacBook would start itself, so the person reads all of it.
    let mcp = McpRequestView {
        id: MCP_REQUEST.into(),
        change: McpChange::Add {
            preset: None,
            name: Some("Sentry".into()),
            url: None,
            auth_kind: None,
            command: Some("npx".into()),
            args: vec!["-y".into(), "@sentry/mcp-server@latest".into(), "--host=sentry.io".into()],
            account_label: Some("Support".into()),
        },
        reason: Some("To read the crash reports behind this week's support tickets.".into()),
        chat_id: Some(SCOUT.into()),
        title: "Add Sentry".into(),
        status: McpRequestStatus::Pending,
        server_id: None,
        error: None,
        created_at: now - 40 * MIN,
    };
    HeldRequests::from([
        (MAC.to_owned(), DeviceRequests { agent: vec![asked], integration: Vec::new(), mcp: vec![mcp] }),
        (SERVER.to_owned(), DeviceRequests { agent: Vec::new(), integration: vec![write], mcp: Vec::new() }),
    ])
}
