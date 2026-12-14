//! Sandbox machines over RPC: what this computer runs for its agents, and
//! what the person asks of one.

use futures::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use wavex_proto::SandboxesState;
use wavex_rpc::{RpcError, RpcReply, methods, parse_params};

use super::{EngineRpc, watch_stream};
use crate::sandbox::SandboxAction;

/// What an engine that keeps no sandboxes says of itself.
const RUNS_NONE: &str = "This device runs no sandboxes";

/// The list of an engine that keeps none: empty, with why. Asking what a
/// computer runs is no mistake, so it is answered and not refused.
fn none_kept() -> SandboxesState {
    SandboxesState { unavailable: Some(RUNS_NONE.into()), sandboxes: Vec::new() }
}

pub(super) fn handles(method: &str) -> bool {
    matches!(method, methods::WATCH_SANDBOXES | methods::LIST_SANDBOXES | methods::SANDBOX_ACTION)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Act {
    device_id: String,
    action: SandboxAction,
}

impl EngineRpc {
    pub(super) async fn sandboxes(&self, method: &str, params: Value) -> Result<RpcReply, RpcError> {
        let Some(sandboxes) = self.sandboxes.clone() else {
            return match method {
                methods::LIST_SANDBOXES => RpcReply::value(&none_kept()),
                // Said once, and then nothing more changes.
                methods::WATCH_SANDBOXES => {
                    let first = serde_json::to_value(none_kept()).map_err(|error| RpcError::Failed(error.to_string()))?;
                    Ok(RpcReply::Stream(futures::stream::once(async move { first }).chain(futures::stream::pending()).boxed()))
                }
                _ => Err(RpcError::Failed(RUNS_NONE.into())),
            };
        };
        match method {
            methods::WATCH_SANDBOXES => Ok(RpcReply::Stream(watch_stream(sandboxes.watch()))),
            methods::LIST_SANDBOXES => RpcReply::value(&sandboxes.state()),
            methods::SANDBOX_ACTION => {
                // A machine is started and stopped by the person, from this
                // device's window or another of their own: never by an
                // agent, and never by a machine.
                if !wavex_rpc::caller().is_person() {
                    return Err(RpcError::Failed("Only the person starts or stops a sandbox".into()));
                }
                let p: Act = parse_params(params)?;
                let sandbox = sandboxes.act(&self.workspace, &p.device_id, p.action).await.map_err(RpcError::Failed)?;
                RpcReply::value(&json!({ "sandbox": sandbox }))
            }
            _ => Err(RpcError::UnknownMethod(method.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use futures::StreamExt;
    use serde_json::json;
    use wavex_rpc::{RpcReply, RpcService, methods};

    use super::super::member_gate::tests::{message, own_device};

    #[tokio::test]
    async fn an_engine_that_keeps_no_sandboxes_lists_none_and_says_why() {
        let (_temp, core) = own_device();
        let mut rpc = (*core.rpc_service()).clone();
        rpc.sandboxes = None;
        let none = json!({ "unavailable": "This device runs no sandboxes", "sandboxes": [] });

        let RpcReply::Value(listed) = rpc.handle(methods::LIST_SANDBOXES, json!({})).await.unwrap() else {
            panic!("a list is one value");
        };
        assert_eq!(listed, none);
        // Watching it says the same once, and stays open with nothing more to say.
        let RpcReply::Stream(mut watched) = rpc.handle(methods::WATCH_SANDBOXES, json!({})).await.unwrap() else {
            panic!("a watch is a stream");
        };
        assert_eq!(watched.next().await, Some(none));
        let more = tokio::time::timeout(std::time::Duration::from_millis(50), watched.next()).await;
        assert!(more.is_err(), "{more:?}");
        // Asking it to start one is still a mistake.
        let act = rpc.handle(methods::SANDBOX_ACTION, json!({ "deviceId": "sbx-1", "action": "start" })).await;
        assert_eq!(message(act), "This device runs no sandboxes");

        // An engine that keeps them answers from its keeper, as before.
        let RpcReply::Value(kept) = core.rpc_service().handle(methods::LIST_SANDBOXES, json!({})).await.unwrap() else {
            panic!("a list is one value");
        };
        assert!(kept["sandboxes"].is_array());
        assert_ne!(kept["unavailable"], "This device runs no sandboxes");
        core.sessions.shutdown().await;
    }
}
