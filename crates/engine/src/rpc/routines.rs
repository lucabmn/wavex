//! Routines over RPC. The device an agent's runs happen on keeps its
//! routines, so a call that names an agent is answered there.

use futures::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use wavex_proto::{Routine, RoutineTarget, Schedule};
use wavex_rpc::{RpcError, RpcReply, methods, parse_params};

use super::{EngineRpc, watch_stream};

pub(super) fn handles(method: &str) -> bool {
    matches!(
        method,
        methods::WATCH_ROUTINES
            | methods::LIST_ROUTINE_RUNS
            | methods::WATCH_ROUTINE_RUNS
            | methods::CHECK_ROUTINE_TRIGGER
            | methods::LIST_ROUTINES
            | methods::SAVE_ROUTINE
            | methods::DELETE_ROUTINE
            | methods::RUN_ROUTINE
    )
}

/// The agent a routine call is about, if it names one.
pub(super) fn agent_named<'a>(method: &str, params: &'a Value) -> Option<&'a str> {
    match method {
        methods::SAVE_ROUTINE => params["routine"]["agentId"].as_str(),
        _ => params["agentId"].as_str(),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct About {
    #[serde(default)]
    agent_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct One {
    #[serde(default)]
    agent_id: Option<String>,
    id: String,
}

fn on() -> bool {
    true
}

/// A routine as it is asked for: without what the device that keeps it
/// works out.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Draft {
    #[serde(default)]
    id: Option<String>,
    agent_id: String,
    title: String,
    prompt: String,
    schedule: Schedule,
    trigger: Option<wavex_proto::GithubTrigger>,
    max_runs_per_day: Option<u16>,
    overlap: Option<String>,
    #[serde(default)]
    target: RoutineTarget,
    #[serde(default = "on")]
    enabled: bool,
}

#[derive(Deserialize)]
struct SaveParams {
    routine: Draft,
}

pub(super) fn public_trigger(params: &Value) -> Result<bool, RpcError> {
    let trigger = &params["routine"]["trigger"];
    if trigger.is_null() { return Ok(false) }
    let trigger: wavex_proto::GithubTrigger = parse_params(trigger.clone())?;
    Ok(trigger.from == "anyone")
}

#[test]
fn positional_trigger_is_also_public() {
    assert!(public_trigger(&json!({"routine":{"trigger":["github","org/project",["comment"],null,[],"anyone"]}})).unwrap());
}

fn of(routines: Vec<Routine>, agent: Option<&str>) -> Vec<Routine> {
    match agent {
        Some(agent) => routines.into_iter().filter(|routine| routine.agent_id == agent).collect(),
        None => routines,
    }
}

impl EngineRpc {
    /// Sends a routine call that names an agent to the device that keeps
    /// that agent's routines, unless the call already says where it goes.
    pub(super) fn routed_routine(&self, method: &str, mut params: Value) -> Value {
        if !handles(method) || !params.is_object() || params.get("targetDeviceId").is_some_and(|to| !to.is_null()) {
            return params;
        }
        if let Some(agent) = agent_named(method, &params).and_then(|id| self.workspace.agent(id)) {
            if !agent.run_device().is_empty() {
                params["targetDeviceId"] = json!(agent.run_device());
            }
        }
        params
    }

    pub(super) async fn routines(&self, method: &str, params: Value) -> Result<RpcReply, RpcError> {
        let Some(routines) = self.routines.clone() else {
            return Err(RpcError::Failed("This device keeps no routines".into()));
        };
        let here = self.doc_host.device_id();
        match method {
            methods::CHECK_ROUTINE_TRIGGER => {
                let trigger = parse_params(params["trigger"].clone())?;
                RpcReply::value(&crate::routines::github::check(trigger).await)
            }
            methods::WATCH_ROUTINE_RUNS | methods::LIST_ROUTINE_RUNS => {
                let id = params["routineId"].as_str().ok_or_else(|| RpcError::Failed("Missing routineId".into()))?.to_owned();
                if method == methods::WATCH_ROUTINE_RUNS {
                    let stream = watch_stream(routines.watch_runs()).map(move |_| json!(routines.runs(&id, None, 50)));
                    return Ok(RpcReply::Stream(stream.boxed()));
                }
                let before = params["before"].as_i64().and_then(chrono::DateTime::from_timestamp_millis)
                    .or_else(|| serde_json::from_value(params["before"].clone()).ok());
                let limit = params["limit"].as_u64().unwrap_or(50).min(50) as usize;
                RpcReply::value(&routines.runs(&id, before, limit))
            }
            methods::WATCH_ROUTINES => {
                let p: About = parse_params(params)?;
                let all = watch_stream(routines.watch());
                Ok(RpcReply::Stream(match p.agent_id {
                    Some(agent) => all
                        .map(move |routines| {
                            let kept: Vec<Value> = routines
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter(|routine| routine["agentId"] == agent.as_str())
                                .cloned()
                                .collect();
                            Value::Array(kept)
                        })
                        .boxed(),
                    None => all,
                }))
            }
            methods::LIST_ROUTINES => {
                let p: About = parse_params(params)?;
                RpcReply::value(&of(routines.list(), p.agent_id.as_deref()))
            }
            methods::SAVE_ROUTINE => {
                if self.workspace.team_device().is_some() {
                    return Err(RpcError::Failed(crate::team_device::TEAM_RUNS_NO_ROUTINES.into()));
                }
                let SaveParams { routine: draft } = parse_params(params)?;
                if draft.trigger.as_ref().is_some_and(|t| t.from == "anyone") {
                    self.require_personal_owner()?;
                }
                let Some(agent) = self.workspace.agent(&draft.agent_id) else {
                    return Err(RpcError::Failed("No such agent: a routine belongs to one".into()));
                };
                if agent.run_device() != here {
                    return Err(RpcError::Failed(format!(
                        "{} runs on another device, which keeps its routines",
                        agent.name
                    )));
                }
                let now = chrono::Local::now();
                let routine = Routine {
                    id: draft.id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                    agent_id: draft.agent_id,
                    title: draft.title,
                    prompt: draft.prompt,
                    schedule: draft.schedule,
                    trigger: draft.trigger,
                    max_runs_per_day: draft.max_runs_per_day,
                    overlap: draft.overlap,
                    target: draft.target,
                    enabled: draft.enabled,
                    next_run_at: None,
                    last_run_at: None,
                    last_error: None,
                    created_at: now.with_timezone(&chrono::Utc),
                };
                let routine = routines.save(routine, &now).map_err(RpcError::Failed)?;
                RpcReply::value(&json!({ "routine": routine }))
            }
            methods::DELETE_ROUTINE => {
                let p: One = parse_params(params)?;
                RpcReply::value(&json!({ "ok": routines.delete(&p.id, p.agent_id.as_deref()) }))
            }
            methods::RUN_ROUTINE => {
                let p: One = parse_params(params)?;
                let known = routines.get(&p.id).filter(|routine| p.agent_id.as_deref().is_none_or(|agent| routine.agent_id == agent));
                if known.is_none() {
                    return Err(RpcError::Failed("No such routine".into()));
                }
                routines.fire_manual(&p.id, |routine,id| {
                    crate::routines::deliver(&routines,&self.workspace, &self.doc_host, here, routine,id).map(Some)
                })
                    .map_err(RpcError::Failed)?;
                RpcReply::value(&json!({ "ok": true }))
            }
            _ => Err(RpcError::UnknownMethod(method.to_owned())),
        }
    }
}
