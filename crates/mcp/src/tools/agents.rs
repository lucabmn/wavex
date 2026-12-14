//! The person's persistent agents, as an agent sees them: who there is, and
//! handing one of them a task.
//!
//! Reading is open to every chat. Changing an agent is not a tool: what an
//! agent is told and may do is the person's to decide, in Wavex's window.

use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use wavex_proto::{Agent, AgentsState, Chat, Session, chief_of};

use super::{SendArgs, ToolDef, Tools};

pub(super) const LIST_AGENTS: &str = "list_agents";
pub(super) const GET_AGENT: &str = "get_agent";
pub(super) const ASSIGN_TASK: &str = "assign_task";
pub(super) const NEEDS_YOU: &str = "needs_you";

pub(super) const NAMES: [&str; 4] = [LIST_AGENTS, GET_AGENT, ASSIGN_TASK, NEEDS_YOU];

/// The most tasks `get_agent` lists, newest first.
const MAX_TASKS: usize = 30;

pub(super) fn catalog() -> Vec<ToolDef> {
    let agent = |what: &str| json!({ "type": "string", "description": what });
    vec![
        ToolDef {
            name: LIST_AGENTS,
            description: "The person's agents with ID, name, role, group, chief flag, device, main chat and its status. `you` identifies this chat's agent, if any. Instructions, folder and memory persist across chats. Use assign_task for work or set_routine to schedule it.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "archived": { "type": "boolean", "description": "Also list archived agents (default false)." }
                }
            }),
        },
        ToolDef {
            name: GET_AGENT,
            description: "An agent's instructions, default model for new chats and its tasks (assigned chats, newest first, with sender, status and any lane the person chose). Use read_chat for results.",
            input_schema: json!({
                "type": "object",
                "properties": { "agent": agent("ID or exact name from list_agents.") },
                "required": ["agent"]
            }),
        },
        ToolDef {
            name: ASSIGN_TASK,
            description: concat!(
                "Start a new chat for the agent on its device in its folder. ",
                "The agent uses its own instructions and access and can delegate. ",
                "Include all context in `task`, its first message. It hasn't read this chat. ",
                "By default you get chatId immediately while it works. Follow with wait_for_turn or read_chat. Answer via send_message (peer=true). ",
                "Only the chief can assign to agents with more access than this chat."
            ),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "agent": agent("ID or exact name from list_agents."),
                    "task": { "type": "string", "description": "Full goal, known context and expected result." },
                    "title": { "type": "string", "description": "Short title on the agent's board." },
                    "wait": { "type": "boolean", "description": "Return the reply after the first turn ends (default false)." },
                    "timeout_secs": { "type": "integer", "minimum": 1, "description": "With wait: how long to wait at most." }
                },
                "required": ["agent", "task"]
            }),
        },
        ToolDef {
            name: NEEDS_YOU,
            description: concat!(
                "Flag a decision, approval or important result in one line visible outside the chat. ",
                "The person sees it under Needs you on all devices until they write here or dismiss it. A new line replaces it. done=true clears it. ",
                "This tool leaves your turn open and accepts no replies. Ask in chat, call this, then end your turn. ",
                "Skip progress updates and decisions you can make."
            ),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "One line up to 300 characters, e.g. 'Launch on the 3rd or 5th?'" },
                    "done": { "type": "boolean", "description": "Withdraw a resolved request." }
                }
            }),
        },
    ]
}

#[derive(Deserialize)]
struct ListArgs {
    #[serde(default)]
    archived: bool,
}

#[derive(Deserialize)]
struct GetArgs {
    agent: String,
}

#[derive(Deserialize)]
struct NeedsArgs {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    done: bool,
}

#[derive(Deserialize)]
struct AssignArgs {
    agent: String,
    #[serde(alias = "prompt", alias = "text")]
    task: String,
    title: Option<String>,
    #[serde(default)]
    wait: bool,
    timeout_secs: Option<u64>,
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(if args.is_null() { json!({}) } else { args }).map_err(|e| format!("invalid arguments: {e}"))
}

/// The agent `key` names: by id, or by its name whatever the case.
pub(super) fn resolve<'a>(agents: &'a [Agent], key: &str) -> Result<&'a Agent, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("Say which agent: its id or name, from list_agents".into());
    }
    if let Some(agent) = agents.iter().find(|agent| agent.id == key) {
        return Ok(agent);
    }
    let named: Vec<&Agent> = agents.iter().filter(|agent| agent.name.eq_ignore_ascii_case(key)).collect();
    match named.as_slice() {
        [agent] => Ok(agent),
        [] => Err(format!("No agent is called '{key}': list_agents says who there is")),
        several => Err(format!(
            "{} agents are called '{key}': say which by id ({})",
            several.len(),
            several.iter().map(|agent| agent.id.as_str()).collect::<Vec<_>>().join(", ")
        )),
    }
}

fn summary(agent: &Agent, state: &AgentsState, sessions: &[Session], chief: Option<&str>) -> Value {
    let group = agent
        .group_id
        .as_deref()
        .and_then(|id| state.groups.iter().find(|group| group.id == id))
        .map(|group| group.name.as_str());
    let status = agent
        .main_chat_id
        .as_deref()
        .and_then(|main| sessions.iter().find(|session| session.chat_id == main))
        .map(|session| json!(session.status));
    json!({
        "id": agent.id,
        "name": agent.name,
        "role": agent.role,
        "group": group,
        "chief": chief == Some(agent.id.as_str()),
        "place": agent.place.as_str(),
        "deviceId": agent.run_device(),
        "mainChatId": agent.main_chat_id,
        "status": status,
        "archived": agent.archived,
    })
}

impl Tools {
    pub(super) async fn agents(&self, tool: &str, args: Value, index: usize) -> Result<Value, String> {
        match tool {
            LIST_AGENTS => self.list_agents(parse(args)?).await,
            GET_AGENT => self.get_agent(parse(args)?).await,
            NEEDS_YOU => self.needs_you(parse(args)?).await,
            _ => Box::pin(self.assign_task(parse(args)?, index)).await,
        }
    }

    pub(super) async fn agents_state(&self) -> Result<AgentsState, String> {
        self.wavex
            .agents()
            .await
            .map_err(|_| "This Wavex has no agents yet; update Wavex to use them.".to_owned())
    }

    /// The agent the calling chat belongs to.
    pub(super) async fn own_agent<'a>(&self, state: &'a AgentsState) -> Option<&'a Agent> {
        let mut next = self.wavex.origin().chat_id.as_deref()?;
        let chats = self.wavex.chats().await.ok()?;
        // Match WorkspaceHost::chat_owner. A child acts for the nearest
        // agent in its ancestry, even if only its parent names that agent.
        for _ in 0..16 {
            let chat = chats.iter().find(|chat| chat.id == next)?;
            if let Some(id) = chat.agent_id.as_deref() {
                return state.agents.iter().find(|agent| agent.id == id);
            }
            next = chat.parent_chat_id.as_deref()?;
        }
        None
    }

    async fn list_agents(&self, args: ListArgs) -> Result<Value, String> {
        let state = self.agents_state().await?;
        let sessions = self.wavex.sessions().await.unwrap_or_default();
        let chief = chief_of(&state.agents).map(|agent| agent.id.clone());
        let you = self.own_agent(&state).await.map(|agent| agent.id.clone());
        let agents: Vec<Value> = state
            .agents
            .iter()
            .filter(|agent| args.archived || !agent.archived)
            .map(|agent| summary(agent, &state, &sessions, chief.as_deref()))
            .collect();
        let mut reply = json!({ "you": you, "chief": chief, "agents": agents });
        if agents_empty(&reply) {
            reply["note"] = json!("The person has made no agents yet: they make one in Wavex, under Agents.");
        }
        Ok(reply)
    }

    async fn get_agent(&self, args: GetArgs) -> Result<Value, String> {
        let state = self.agents_state().await?;
        let agent = resolve(&state.agents, &args.agent)?;
        let (chats, sessions) = tokio::join!(self.wavex.chats(), self.wavex.sessions());
        let (chats, sessions) = (chats.unwrap_or_default(), sessions.unwrap_or_default());
        let chief = chief_of(&state.agents).map(|agent| agent.id.clone());
        let mut tasks: Vec<&Chat> = chats
            .iter()
            .filter(|chat| chat.agent_id.as_deref() == Some(agent.id.as_str()))
            .filter(|chat| agent.main_chat_id.as_deref() != Some(chat.id.as_str()))
            // The line of a spoken call is the agent's, and no task of its.
            .filter(|chat| !wavex_proto::voice::is_orchestrator_chat(&chat.id))
            .collect();
        tasks.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        let more = tasks.len().saturating_sub(MAX_TASKS);
        let tasks: Vec<Value> = tasks
            .into_iter()
            .take(MAX_TASKS)
            .map(|chat| {
                let handed_by = chat
                    .task
                    .as_ref()
                    .and_then(|task| task.assigned_by.as_deref())
                    .and_then(|from| chats.iter().find(|other| other.id == from))
                    .map(|from| json!({ "chatId": from.id, "title": from.title }));
                json!({
                    "chatId": chat.id,
                    "title": chat.title,
                    "lane": chat.task.as_ref().and_then(|task| task.lane).map(wavex_proto::TaskLane::as_str),
                    "handedBy": handed_by,
                    "needsYou": chat.task.as_ref().and_then(|task| task.needs.as_deref()),
                    "status": sessions.iter().find(|session| session.chat_id == chat.id).map(|session| json!(session.status)),
                    "archived": chat.archived,
                })
            })
            .collect();
        let mut reply = summary(agent, &state, &sessions, chief.as_deref());
        reply["instructions"] = json!(agent.instructions);
        reply["config"] = json!(agent.config);
        reply["homeDeviceId"] = json!(agent.home_device_id);
        // A team's agent has no tasks: the chats that carry its id there
        // are members' chats with it, and this thread sees only its own.
        if self.member_thread() {
            reply["note"] = json!("A team's agent has no tasks and no main chat: it works in each member's chat with it, and this chat is this member's.");
            return Ok(reply);
        }
        reply["tasks"] = json!(tasks);
        if more > 0 {
            reply["olderTasks"] = json!(more);
        }
        Ok(reply)
    }

    async fn needs_you(&self, args: NeedsArgs) -> Result<Value, String> {
        let Some(chat) = self.wavex.origin().chat_id.clone() else {
            return Err("needs_you speaks for the chat it is called from, and this isn't one".into());
        };
        let text = args.text.as_deref().and_then(wavex_proto::task_needs);
        let text = match (args.done, text) {
            (true, _) => None,
            (false, Some(text)) => Some(text),
            (false, None) => return Err("Say in `text` what you need from the person, or `done: true` to take it back".into()),
        };
        self.wavex
            .mutate(json!({ "op": "setChatNeeds", "chatId": chat, "text": text }))
            .await
            .map_err(|error| error.to_string())?;
        Ok(match text {
            Some(text) => json!({
                "shown": text,
                "next": "The person sees it under Needs you. End your turn when nothing else is left: what they write here wakes you.",
            }),
            None => json!({ "shown": Value::Null }),
        })
    }

    async fn assign_task(&self, args: AssignArgs, index: usize) -> Result<Value, String> {
        let task = args.task.trim();
        if task.is_empty() {
            return Err("task is empty: say what the agent should do".into());
        }
        let state = self.agents_state().await?;
        let agent = resolve(&state.agents, &args.agent)?;
        if self.own_agent(&state).await.is_some_and(|own| own.id == agent.id) {
            return Err(format!(
                "{} is you. Do the work in this chat, or start a chat of your own for it with create_chat.",
                agent.name
            ));
        }
        let chat_id = uuid::Uuid::new_v4().to_string();
        let mut mutate = json!({ "op": "createAgentTask", "agentId": agent.id, "chatId": chat_id });
        if let Some(title) = args.title.as_deref().map(str::trim).filter(|title| !title.is_empty()) {
            mutate["title"] = json!(title);
        }
        self.wavex.mutate(mutate).await.map_err(|error| error.to_string())?;
        self.chat_listed(&chat_id).await?;
        let sent = self
            .send_message(
                SendArgs {
                    chat: chat_id.clone(),
                    text: task.to_owned(),
                    mode: None,
                    wait: args.wait,
                    wake: Default::default(),
                    peer: true,
                    timeout_secs: args.timeout_secs,
                },
                index,
            )
            .await
            .map_err(|error| format!("The task was made ({chat_id}) but its first message wasn't sent: {error}"))?;
        let mut reply = json!({
            "agent": { "id": agent.id, "name": agent.name },
            "chatId": chat_id,
            "title": args.title,
        });
        if let (Some(reply), Some(sent)) = (reply.as_object_mut(), sent.as_object()) {
            for (key, value) in sent {
                reply.entry(key.clone()).or_insert_with(|| value.clone());
            }
        }
        if !args.wait {
            reply["next"] = json!(format!(
                "{} works on it in the background. wait_for_turn or read_chat (chat: {chat_id}) shows how it goes.",
                agent.name
            ));
        }
        Ok(reply)
    }

    /// Waits until the chat list this connection reads names `chat_id`: the
    /// engine wrote its row, and the list follows a moment later.
    async fn chat_listed(&self, chat_id: &str) -> Result<(), String> {
        for _ in 0..60 {
            if self.wavex.chats().await.is_ok_and(|chats| chats.iter().any(|chat| chat.id == chat_id)) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(format!("The task was made ({chat_id}) but didn't show up in the chat list: send it its task with send_message"))
    }
}

fn agents_empty(reply: &Value) -> bool {
    reply["agents"].as_array().is_none_or(Vec::is_empty)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use wavex_proto::AgentPlace;

    fn agent(id: &str, name: &str) -> Agent {
        Agent {
            id: id.into(),
            name: name.into(),
            icon: None,
            role: None,
            group_id: None,
            chief: false,
            instructions: String::new(),
            config: None,
            home_device_id: "desk".into(),
            run_device_id: None,
            place: AgentPlace::Host,
            voice: None,
            allowed_servers: None,
            allowed_integrations: None,
            main_chat_id: None,
            archived: false,
            created_at: Utc.timestamp_opt(1_800_000_000, 0).unwrap(),
        }
    }

    #[test]
    fn an_agent_is_named_by_id_or_by_name_and_two_of_a_name_must_be_told_apart() {
        let agents = [agent("ada", "Ada"), agent("inbox", "Inbox"), agent("inbox-2", "inbox")];
        assert_eq!(resolve(&agents, "ada").unwrap().id, "ada");
        assert_eq!(resolve(&agents, " ADA ").unwrap().id, "ada");
        assert_eq!(resolve(&agents, "inbox").unwrap().id, "inbox", "an id wins over a name");
        let two = resolve(&agents, "Inbox").unwrap_err();
        assert!(two.contains("2 agents are called 'Inbox'") && two.contains("inbox, inbox-2"), "{two}");
        assert!(resolve(&agents, "nobody").unwrap_err().contains("list_agents"));
        assert!(resolve(&agents, "  ").unwrap_err().contains("Say which agent"));
    }

    #[test]
    fn a_summary_says_who_the_chief_is_and_where_an_agent_runs() {
        let mut ada = agent("ada", "Ada");
        ada.chief = true;
        ada.group_id = Some("office".into());
        let mut dev = agent("dev", "Dev");
        dev.place = AgentPlace::Sandbox;
        dev.run_device_id = Some("sbx-1".into());
        let state = AgentsState {
            agents: vec![ada, dev],
            groups: vec![wavex_proto::AgentGroup {
                id: "office".into(),
                name: "Office".into(),
                hue: None,
                lead_agent_id: None,
                order_key: None,
                created_at: Utc.timestamp_opt(1_800_000_000, 0).unwrap(),
            }],
        };
        let ada = summary(&state.agents[0], &state, &[], Some("ada"));
        assert_eq!((ada["chief"].as_bool(), ada["group"].as_str(), ada["deviceId"].as_str()), (Some(true), Some("Office"), Some("desk")));
        let dev = summary(&state.agents[1], &state, &[], Some("ada"));
        assert_eq!((dev["chief"].as_bool(), dev["place"].as_str(), dev["deviceId"].as_str()), (Some(false), Some("sandbox"), Some("sbx-1")));
        assert!(dev["status"].is_null());
    }

    #[test]
    fn every_agent_tool_is_listed_once() {
        assert_eq!(catalog().iter().map(|def| def.name).collect::<Vec<_>>(), NAMES);
    }
}
