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
    #[serde(default)]
    target: RoutineTarget,
    #[serde(default = "on")]
    enabled: bool,
}

#[derive(Deserialize)]
struct SaveParams {
    routine: Draft,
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

    pub(super) fn routines(&self, method: &str, params: Value) -> Result<RpcReply, RpcError> {
        let Some(routines) = self.routines.clone() else {
            return Err(RpcError::Failed("This device keeps no routines".into()));
        };
        let here = self.doc_host.device_id();
        match method {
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
                routines
                    .fire_now(&p.id, |routine| crate::routines::deliver(&self.workspace, &self.doc_host, here, routine))
                    .map_err(RpcError::Failed)?;
                RpcReply::value(&json!({ "ok": true }))
            }
            _ => Err(RpcError::UnknownMethod(method.to_owned())),
        }
    }
}
