//! Asking the person for a change to their agents: a new one, one told
//! something else, one allowed one more app or MCP server, one put away or
//! deleted.
//!
//! The engine decides who may ask for what and makes no change without the
//! person's yes, so this tool only shapes the call and says what happens
//! next.

use serde::Deserialize;
use serde_json::{Map, Value, json};
use wavex_proto::{AgentRequest, AgentsState};
use wavex_rpc::methods;

use super::{ToolDef, Tools, agents::resolve};

pub(super) const REQUEST_AGENT_CHANGE: &str = "request_agent_change";

pub(super) const NAMES: [&str; 1] = [REQUEST_AGENT_CHANGE];

pub(super) fn catalog() -> Vec<ToolDef> {
    vec![ToolDef {
        name: REQUEST_AGENT_CHANGE,
        description: "Asks the person for a change to their agents: `create`, `update` (name, role, instructions, group), `allow_app` or `allow_server` (one more integration or MCP server), `archive`, or `delete` (never the chief). Nothing changes until they approve it; you're told their answer here, so don't wait or ask twice. An agent asks for changes to itself; only the chief for a new agent or another's. Access, sandbox, where it runs and who is chief can't be asked for. Brief a new agent like a colleague starting tomorrow: its purpose, how to work, what not to do.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["create", "update", "allow_app", "allow_server", "archive", "delete"] },
                "agent": { "type": "string", "description": "By id or name from list_agents. Left out on update and allow_*: this chat's agent." },
                "allow": { "type": "string", "description": "App id (integrations `apps`) or server id (list_mcp_servers)." },
                "name": { "type": "string", "description": "At most 64 characters. Needed for create." },
                "role": { "type": "string", "description": "One line on what it is for. Empty clears it." },
                "instructions": { "type": "string", "description": "What every run is told, in full: update replaces all of it. Under 12,000 characters." },
                "group": { "type": "string", "description": "By id or name from list_agents. Empty: none." },
                "reason": { "type": "string", "description": "Why, for the person deciding." }
            },
            "required": ["action"]
        }),
    }]
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
enum Action {
    Create,
    Update,
    AllowApp,
    AllowServer,
    Archive,
    Delete,
}

#[derive(Deserialize)]
struct Args {
    action: Action,
    agent: Option<String>,
    name: Option<String>,
    role: Option<String>,
    instructions: Option<String>,
    group: Option<String>,
    allow: Option<String>,
    reason: Option<String>,
}

impl Args {
    /// Whether it names anything a change to who an agent is would set.
    fn sets_fields(&self) -> bool {
        self.name.is_some() || self.role.is_some() || self.instructions.is_some() || self.group.is_some()
    }
}

/// What is named in `value`, or what to say when nothing is.
fn asked(value: Option<&str>, missing: &str) -> Result<String, String> {
    value.map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned).ok_or_else(|| missing.to_owned())
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(if args.is_null() { json!({}) } else { args }).map_err(|e| format!("invalid arguments: {e}"))
}

/// The group named by id or by name; an empty name is no group.
fn group_id(state: &AgentsState, named: &str) -> Result<Value, String> {
    let named = named.trim();
    if named.is_empty() {
        return Ok(Value::Null);
    }
    state
        .groups
        .iter()
        .find(|group| group.id == named)
        .or_else(|| state.groups.iter().find(|group| group.name.eq_ignore_ascii_case(named)))
        .map(|group| json!(group.id))
        .ok_or_else(|| format!("No group is called '{named}': list_agents names the groups, and the person makes new ones"))
}

/// What the arguments ask to set, as the engine takes it.
fn patch_of(args: &Args, state: &AgentsState) -> Result<Map<String, Value>, String> {
    let mut patch = Map::new();
    if let Some(name) = args.name.as_deref() {
        patch.insert("name".into(), json!(name));
    }
    if let Some(role) = args.role.as_deref() {
        patch.insert("role".into(), if role.trim().is_empty() { Value::Null } else { json!(role) });
    }
    if let Some(instructions) = args.instructions.as_deref() {
        patch.insert("instructions".into(), json!(instructions));
    }
    if let Some(group) = args.group.as_deref() {
        patch.insert("groupId".into(), group_id(state, group)?);
    }
    Ok(patch)
}

fn view(request: &AgentRequest) -> Value {
    json!({
        "request": request.id,
        "status": request.status,
        "agent": request.agent_name,
        "next": "The person decides in Wavex. You'll be told their answer in this chat: carry on with what doesn't depend on it, or end your turn.",
    })
}

impl Tools {
    pub(super) async fn agent_requests(&self, _tool: &str, args: Value) -> Result<Value, String> {
        let args: Args = parse(args)?;
        let state = self.agents_state().await?;
        let named = args.agent.as_deref().map(str::trim).filter(|name| !name.is_empty());
        let change = match args.action {
            Action::Create => {
                if named.is_some() {
                    return Err("A new agent has no `agent` yet: give its name in `name`".into());
                }
                json!({ "kind": "create", "patch": patch_of(&args, &state)? })
            }
            Action::Update => {
                let agent = match named {
                    Some(name) => resolve(&state.agents, name)?,
                    None => self
                        .own_agent(&state)
                        .await
                        .ok_or("Say which agent to change: agent, its id or name from list_agents")?,
                };
                json!({ "kind": "update", "agentId": agent.id, "patch": patch_of(&args, &state)? })
            }
            Action::AllowApp | Action::AllowServer => {
                if args.sets_fields() {
                    return Err("Ask for one more app or MCP server alone, and for other changes apart".into());
                }
                let agent = match named {
                    Some(name) => resolve(&state.agents, name)?,
                    None => self
                        .own_agent(&state)
                        .await
                        .ok_or("Say which agent it is for: agent, its id or name from list_agents")?,
                };
                if args.action == Action::AllowApp {
                    let app = asked(
                        args.allow.as_deref(),
                        "Say which app in allow: its id from the integrations tool's `apps`",
                    )?;
                    json!({ "kind": "allowIntegration", "agentId": agent.id, "integration": app })
                } else {
                    let server =
                        asked(args.allow.as_deref(), "Say which MCP server in allow: its id from list_mcp_servers")?;
                    json!({ "kind": "allowMcpServer", "agentId": agent.id, "serverId": server })
                }
            }
            Action::Archive | Action::Delete => {
                let what = if args.action == Action::Archive { "archive" } else { "delete" };
                let name = asked(named, &format!("Say which agent to {what}: agent, its id or name from list_agents"))?;
                if args.sets_fields() {
                    return Err(format!("To {what} an agent changes nothing else: ask for it alone"));
                }
                json!({ "kind": what, "agentId": resolve(&state.agents, &name)?.id })
            }
        };
        let reply = self
            .wavex
            .call(methods::REQUEST_AGENT_CHANGE, json!({ "change": change, "reason": args.reason }))
            .await
            .map_err(|error| error.to_string())?;
        let request: AgentRequest = serde_json::from_value(reply["request"].clone()).map_err(|error| error.to_string())?;
        Ok(view(&request))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavex_proto::AgentGroup;

    fn args(value: Value) -> Args {
        parse(value).unwrap()
    }

    fn state() -> AgentsState {
        let group: AgentGroup =
            serde_json::from_value(json!({ "id": "g-office", "name": "Office", "createdAt": "2027-01-15T08:00:00Z" })).unwrap();
        AgentsState { groups: vec![group], ..Default::default() }
    }

    #[test]
    fn only_what_is_named_is_asked_for_and_an_empty_line_clears() {
        let asked = args(json!({ "action": "update", "role": "  ", "instructions": "Read first.", "group": "office" }));
        assert_eq!(
            Value::Object(patch_of(&asked, &state()).unwrap()),
            json!({ "role": null, "instructions": "Read first.", "groupId": "g-office" })
        );
        let out = args(json!({ "action": "update", "group": "" }));
        assert_eq!(Value::Object(patch_of(&out, &state()).unwrap()), json!({ "groupId": null }));
        assert!(patch_of(&args(json!({ "action": "create", "name": "Inbox" })), &state()).unwrap().contains_key("name"));
    }

    #[test]
    fn a_group_is_one_the_person_made() {
        let asked = args(json!({ "action": "create", "name": "Inbox", "group": "Finance" }));
        let error = patch_of(&asked, &state()).unwrap_err();
        assert!(error.contains("No group is called 'Finance'"), "{error}");
        assert_eq!(group_id(&state(), "g-office").unwrap(), json!("g-office"));
    }

    #[test]
    fn an_action_is_one_the_engine_takes_and_access_is_no_argument() {
        assert!(parse::<Args>(json!({ "action": "promote", "agent": "inbox" })).is_err());
        for action in ["create", "update", "allow_app", "allow_server", "archive", "delete"] {
            assert!(parse::<Args>(json!({ "action": action })).is_ok(), "{action}");
        }
        assert_eq!(asked(Some("  outlook "), "none").unwrap(), "outlook");
        assert_eq!(asked(Some(" "), "Say which app").unwrap_err(), "Say which app");
        assert!(parse::<Args>(json!({ "name": "Inbox" })).is_err());
        let schema = &catalog()[0].input_schema["properties"];
        for field in ["chief", "allowedServers", "allowedIntegrations", "homeDeviceId", "place", "config"] {
            assert!(schema.get(field).is_none(), "{field}");
        }
    }
}
