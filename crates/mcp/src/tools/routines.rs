//! An agent's routines, as an agent sees them: what there is, setting one,
//! and deleting one.
//!
//! The engine decides whose routines a chat may set (its own agent's, and
//! the chief anyone's), so these tools only shape the call.

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use wavex_proto::{Agent, AgentsState, Routine, RoutineTarget, Schedule};
use wavex_rpc::methods;

use super::{ToolDef, Tools, agents::resolve};

pub(super) const LIST_ROUTINES: &str = "list_routines";
pub(super) const SET_ROUTINE: &str = "set_routine";
pub(super) const DELETE_ROUTINE: &str = "delete_routine";

pub(super) const NAMES: [&str; 3] = [LIST_ROUTINES, SET_ROUTINE, DELETE_ROUTINE];

pub(super) fn catalog() -> Vec<ToolDef> {
    let agent = json!({
        "type": "string",
        "description": "Agent ID or name. Default: this chat's agent."
    });
    vec![
        ToolDef {
            name: LIST_ROUTINES,
            description: "List routines, run times and errors. Without a chat agent, lists all agents.",
            input_schema: json!({
                "type": "object",
                "properties": { "agent": agent }
            }),
        },
        ToolDef {
            name: SET_ROUTINE,
            description: "Set your own routine (chief: any agent). Create with title, prompt and one schedule. Supply id for partial edits. Each run costs money. Minimize frequency and include all context.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "agent": agent,
                    "id": { "type": "string", "description": "ID from list_routines. Omit to create." },
                    "title": { "type": "string", "maxLength":80 },
                    "prompt": { "type": "string" },
                    "trigger": {
                        "type": "object", "description": "GitHub events since saving. Requires every_minutes for polling.",
                        "required": ["kind", "repo", "events"],
                        "properties": {
                            "kind": {"enum":["github"]}, "repo":{"type":"string","description":"owner/name"},
                            "events":{"type":"array","items":{"enum":wavex_proto::GITHUB_EVENTS}},
                            "branch":{"type":"string"}, "labels":{"type":"array","items":{"type":"string"}},
                            "from":{"enum":["collaborators"]}
                        }
                    },
                    "max_runs_per_day":{"type":"integer","minimum":1,"maximum":200},
                    "overlap":{"enum":["skip","queue"]},
                    "every_minutes": { "type": "integer", "minimum": 5, "maximum": 10080 },
                    "daily_at": { "type": "string", "description": "24-hour HH:MM on the agent's device." },
                    "weekdays": { "type": "array", "items": { "type": "integer", "minimum": 1, "maximum": 7 }, "description": "daily_at only, Mon=1 to Sun=7." },
                    "once_at": { "type": "string", "description": "Run once with UTC offset, e.g. 2026-03-02T09:00:00+01:00." },
                    "target": { "type": "string", "enum": ["main", "task"], "description": "Main chat (default) or new task per run." },
                    "enabled": { "type": "boolean" }
                }
            }),
        },
        ToolDef {
            name: DELETE_ROUTINE,
            description: "Delete permanently. To pause, use set_routine with enabled=false.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "ID from list_routines." },
                    "agent": agent
                },
                "required": ["id"]
            }),
        },
    ]
}

#[derive(Deserialize)]
struct ListArgs {
    agent: Option<String>,
}

#[derive(Deserialize, Default)]
struct SetArgs {
    agent: Option<String>,
    id: Option<String>,
    title: Option<String>,
    prompt: Option<String>,
    trigger: Option<wavex_proto::GithubTrigger>,
    max_runs_per_day: Option<u16>,
    overlap: Option<String>,
    every_minutes: Option<u32>,
    daily_at: Option<String>,
    weekdays: Option<Vec<u8>>,
    once_at: Option<String>,
    target: Option<RoutineTarget>,
    enabled: Option<bool>,
}

#[derive(Deserialize)]
struct DeleteArgs {
    id: String,
    agent: Option<String>,
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(if args.is_null() { json!({}) } else { args }).map_err(|e| format!("invalid arguments: {e}"))
}

/// The schedule the arguments name, if they name one.
fn schedule_of(args: &SetArgs) -> Result<Option<Schedule>, String> {
    let named = [args.every_minutes.is_some(), args.daily_at.is_some(), args.once_at.is_some()];
    match named.iter().filter(|given| **given).count() {
        0 if args.weekdays.is_some() => Err("weekdays go with daily_at: name the time of day too".into()),
        0 => Ok(None),
        1 => {
            if args.weekdays.is_some() && args.daily_at.is_none() {
                return Err("weekdays go with daily_at only".into());
            }
            if let Some(minutes) = args.every_minutes {
                return Ok(Some(Schedule::Every { minutes }));
            }
            if let Some(at) = args.once_at.as_deref() {
                let at = DateTime::parse_from_rfc3339(at.trim()).map_err(|_| {
                    format!("once_at is a moment with its UTC offset, like 2026-03-02T09:00:00+01:00, not {at:?}")
                })?;
                return Ok(Some(Schedule::At { at: at.with_timezone(&Utc) }));
            }
            let time = args.daily_at.as_deref().unwrap_or_default().trim();
            let (hour, minute) = time
                .split_once(':')
                .and_then(|(hour, minute)| Some((hour.parse::<u8>().ok()?, minute.parse::<u8>().ok()?)))
                .ok_or_else(|| format!("daily_at is a time of day like 09:30, not {time:?}"))?;
            Ok(Some(Schedule::Daily { hour, minute, weekdays: args.weekdays.clone().unwrap_or_default() }))
        }
        _ => Err("A routine has one schedule: give only one of every_minutes, daily_at and once_at".into()),
    }
}

/// A schedule in the words `set_routine` takes, so one read can be sent back.
fn schedule_view(schedule: &Schedule) -> Value {
    match schedule {
        Schedule::Every { minutes } => json!({ "every_minutes": minutes }),
        Schedule::Daily { hour, minute, weekdays } if weekdays.is_empty() => {
            json!({ "daily_at": format!("{hour:02}:{minute:02}") })
        }
        Schedule::Daily { hour, minute, weekdays } => {
            json!({ "daily_at": format!("{hour:02}:{minute:02}"), "weekdays": weekdays })
        }
        Schedule::At { at } => json!({ "once_at": at.to_rfc3339() }),
    }
}

fn view(routine: &Routine, agent: &Agent) -> Value {
    json!({
        "id": routine.id,
        "agent": { "id": agent.id, "name": agent.name },
        "title": routine.title,
        "prompt": routine.prompt,
        "schedule": schedule_view(&routine.schedule),
        "target": routine.target,
        "trigger": routine.trigger,
        "overlap": routine.overlap,
        "max_runs_per_day": routine.max_runs_per_day,
        "enabled": routine.enabled,
        "nextRunAt": routine.next_run_at.map(|at| at.to_rfc3339()),
        "lastRunAt": routine.last_run_at.map(|at| at.to_rfc3339()),
        "lastError": routine.last_error,
    })
}

impl Tools {
    pub(super) async fn routines(&self, tool: &str, args: Value) -> Result<Value, String> {
        match tool {
            LIST_ROUTINES => self.list_routines(parse(args)?).await,
            SET_ROUTINE => self.set_routine(parse(args)?).await,
            _ => self.delete_routine(parse(args)?).await,
        }
    }

    /// The agent a routine call is about: the one named, or the calling
    /// chat's own.
    async fn routine_agent<'a>(&self, state: &'a AgentsState, named: Option<&str>) -> Result<Option<&'a Agent>, String> {
        match named.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => resolve(&state.agents, name).map(Some),
            None => Ok(self.own_agent(state).await),
        }
    }

    async fn routines_of(&self, agent: &Agent) -> Result<Vec<Routine>, String> {
        let reply = self
            .wavex
            .call(methods::LIST_ROUTINES, json!({ "agentId": agent.id }))
            .await
            .map_err(|error| format!("{}'s routines couldn't be read: {error}", agent.name))?;
        serde_json::from_value(reply).map_err(|error| format!("{}'s routines couldn't be read: {error}", agent.name))
    }

    async fn list_routines(&self, args: ListArgs) -> Result<Value, String> {
        let state = self.agents_state().await?;
        if let Some(agent) = self.routine_agent(&state, args.agent.as_deref()).await? {
            let routines: Vec<Value> = self.routines_of(agent).await?.iter().map(|routine| view(routine, agent)).collect();
            return Ok(json!({ "routines": routines }));
        }
        // No agent named and none this chat's own: everyone's. A device
        // that can't be reached now is named rather than failing the rest.
        let (mut routines, mut unread) = (Vec::new(), Vec::new());
        for agent in state.agents.iter().filter(|agent| !agent.archived) {
            match self.routines_of(agent).await {
                Ok(kept) => routines.extend(kept.iter().map(|routine| view(routine, agent))),
                Err(why) => unread.push(why),
            }
        }
        let mut reply = json!({ "routines": routines });
        if !unread.is_empty() {
            reply["unread"] = json!(unread);
        }
        Ok(reply)
    }

    async fn set_routine(&self, args: SetArgs) -> Result<Value, String> {
        let state = self.agents_state().await?;
        let Some(agent) = self.routine_agent(&state, args.agent.as_deref()).await? else {
            return Err("Say which agent the routine is for: agent, its id or name from list_agents".into());
        };
        let schedule = schedule_of(&args)?;
        let before = match args.id.as_deref() {
            Some(id) => Some(
                self.routines_of(agent)
                    .await?
                    .into_iter()
                    .find(|routine| routine.id == id)
                    .ok_or_else(|| format!("{} has no routine {id}: list_routines shows its routines", agent.name))?,
            ),
            None => None,
        };
        let missing = |what: &str| format!("A new routine needs {what}");
        let trigger = args.trigger.or_else(|| before.as_ref()?.trigger.clone());
        if trigger.as_ref().is_some_and(|t| t.from != "collaborators") {
            return Err("Only the person in the app can set a routine that accepts events from anyone".into());
        }
        let overlap = args.overlap.or_else(|| before.as_ref()?.overlap.clone());
        let cap = args.max_runs_per_day.or_else(|| before.as_ref()?.max_runs_per_day);
        let mut draft = match before {
            Some(before) => json!({
                "id": before.id,
                "agentId": agent.id,
                "title": args.title.unwrap_or(before.title),
                "prompt": args.prompt.unwrap_or(before.prompt),
                "schedule": schedule.unwrap_or(before.schedule),
                "target": args.target.unwrap_or(before.target),
                "enabled": args.enabled.unwrap_or(before.enabled),
            }),
            None => json!({
                "agentId": agent.id,
                "title": args.title.ok_or_else(|| missing("a title"))?,
                "prompt": args.prompt.ok_or_else(|| missing("a prompt: what the agent is told each time"))?,
                "schedule": schedule.ok_or_else(|| missing("a schedule: every_minutes, daily_at or once_at"))?,
                "target": args.target.unwrap_or_default(),
                "enabled": args.enabled.unwrap_or(true),
            }),
        };
        if let Some(t) = trigger { draft["trigger"] = json!(t); }
        if let Some(n) = cap { draft["maxRunsPerDay"] = json!(n); }
        if let Some(s) = overlap { draft["overlap"] = json!(s); }
        let reply = self
            .wavex
            .call(methods::SAVE_ROUTINE, json!({ "routine": draft }))
            .await
            .map_err(|error| error.to_string())?;
        let saved: Routine = serde_json::from_value(reply["routine"].clone()).map_err(|error| error.to_string())?;
        Ok(view(&saved, agent))
    }

    async fn delete_routine(&self, args: DeleteArgs) -> Result<Value, String> {
        let state = self.agents_state().await?;
        let Some(agent) = self.routine_agent(&state, args.agent.as_deref()).await? else {
            return Err("Say whose routine it is: agent, its id or name from list_agents".into());
        };
        let reply = self
            .wavex
            .call(methods::DELETE_ROUTINE, json!({ "agentId": agent.id, "id": args.id }))
            .await
            .map_err(|error| error.to_string())?;
        if reply["ok"] != true {
            return Err(format!("{} has no routine {}: list_routines shows its routines", agent.name, args.id));
        }
        Ok(json!({ "deleted": args.id, "agent": { "id": agent.id, "name": agent.name } }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_routine_tool_is_listed_once() {
        assert_eq!(catalog().iter().map(|def| def.name).collect::<Vec<_>>(), NAMES);
    }

    #[test]
    fn a_schedule_is_one_of_three_and_reads_back_as_it_was_given() {
        let args = |value: Value| serde_json::from_value::<SetArgs>(value).unwrap();
        let every = schedule_of(&args(json!({"every_minutes": 90}))).unwrap().unwrap();
        assert_eq!(every, Schedule::Every { minutes: 90 });
        assert_eq!(schedule_view(&every), json!({"every_minutes": 90}));

        let daily = schedule_of(&args(json!({"daily_at": " 7:05", "weekdays": [1, 5]}))).unwrap().unwrap();
        assert_eq!(daily, Schedule::Daily { hour: 7, minute: 5, weekdays: vec![1, 5] });
        assert_eq!(schedule_view(&daily), json!({"daily_at": "07:05", "weekdays": [1, 5]}));

        let once = schedule_of(&args(json!({"once_at": "2026-03-02T09:00:00+01:00"}))).unwrap().unwrap();
        assert_eq!(schedule_view(&once), json!({"once_at": "2026-03-02T08:00:00+00:00"}));

        // Nothing named changes nothing; two, a stray weekday list, and a
        // time that isn't one are said in words.
        assert_eq!(schedule_of(&args(json!({"title": "x"}))).unwrap(), None);
        for (bad, why) in [
            (json!({"every_minutes": 60, "daily_at": "09:00"}), "only one"),
            (json!({"weekdays": [1]}), "daily_at"),
            (json!({"every_minutes": 60, "weekdays": [1]}), "daily_at only"),
            (json!({"daily_at": "nine"}), "like 09:30"),
            (json!({"once_at": "tomorrow"}), "UTC offset"),
        ] {
            let refused = schedule_of(&args(bad.clone())).unwrap_err();
            assert!(refused.contains(why), "{bad}: {refused}");
        }
    }
}
