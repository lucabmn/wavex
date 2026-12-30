use super::{EngineRpc, watch_stream};
use futures::StreamExt;
use serde_json::Value;
use wavex_rpc::{RpcError, RpcReply, methods, parse_params};

pub(super) fn handles(method: &str) -> bool {
    matches!(method, methods::GET_PROJECT_ENVIRONMENT | methods::SET_PROJECT_ENVIRONMENT
        | methods::SUGGEST_PROJECT_ENVIRONMENT | methods::WATCH_CHAT_ENVIRONMENT | methods::RESOLVE_CHAT_ENVIRONMENT)
}

impl EngineRpc {
    pub(super) fn routed_environment(&self, method: &str, mut params: Value) -> Value {
        if handles(method) && params["targetDeviceId"].is_null() && wavex_rpc::caller().is_local() {
            let device = if matches!(method, methods::WATCH_CHAT_ENVIRONMENT | methods::RESOLVE_CHAT_ENVIRONMENT) {
                params["chatId"].as_str().and_then(|id| self.workspace.chat(id).ok().flatten()).map(|c| c.device_id)
            } else {
                params["spaceId"].as_str().and_then(|id| self.workspace.space(id).ok().flatten()).map(|s| s.device_id)
            };
            if let Some(device) = device.filter(|d| !d.is_empty()) {
                params["targetDeviceId"] = Value::String(device);
            }
        }
        params
    }

    pub(super) async fn environment(&self, method: &str, params: Value) -> Result<RpcReply,RpcError> {
        let worker = self.doc_host.preparation().ok_or_else(|| RpcError::Failed("Preparation unavailable".into()))?;
        let here = self.doc_host.device_id();
        if matches!(method, methods::WATCH_CHAT_ENVIRONMENT | methods::RESOLVE_CHAT_ENVIRONMENT) {
            let chat = params["chatId"].as_str().ok_or_else(|| RpcError::Failed("Missing chatId".into()))?.to_owned();
            if !self.workspace.is_host(&chat) {
                return Err(RpcError::Failed("Ask the chat's device".into()));
            }
            if method == methods::WATCH_CHAT_ENVIRONMENT {
                let stream = watch_stream(worker.envs.watch()).map(move |_| worker.envs.view(&chat));
                return Ok(RpcReply::Stream(stream.boxed()));
            }
            worker.resolve(&chat,params["action"].as_str().unwrap_or("")).map_err(RpcError::Failed)?;
            return RpcReply::value(&worker.envs.view(&chat));
        }
        let space = params["spaceId"].as_str().unwrap_or("");
        let project = self.workspace.space(space).ok().flatten().filter(|s| s.device_id == here)
            .ok_or_else(|| RpcError::Failed("Ask the project's device".into()))?;
        if wavex_proto::is_sandbox_device(here) {
            return Err(RpcError::Failed("A Box prepares its own checkout".into()));
        }
        match method {
            methods::SUGGEST_PROJECT_ENVIRONMENT => {
                let value = tokio::task::spawn_blocking(move || crate::environment::suggest(project.path.as_ref()))
                    .await.map_err(|e| RpcError::Failed(e.to_string()))?.map_err(RpcError::Failed)?;
                RpcReply::value(&value)
            }
            methods::GET_PROJECT_ENVIRONMENT => RpcReply::value(&worker.envs.get(space)),
            methods::SET_PROJECT_ENVIRONMENT => {
                let env = parse_params(params["environment"].clone())?;
                worker.envs.set(space,env).map_err(RpcError::Failed)?;
                RpcReply::value(&worker.envs.get(space))
            }
            _ => Err(RpcError::UnknownMethod(method.into())),
        }
    }
}

#[cfg(test)]
#[tokio::test]
async fn environment_owner_and_personal_device_only() {
    use serde_json::json;
    use wavex_rpc::{Caller, RpcService, with_caller};
    let (temp,core) = super::member_gate::tests::own_device();
    let rpc = core.rpc_service();
    let here = core.workspace.device_id();
    core.workspace.create_space("project", here, &temp.path().to_string_lossy(), None, false).unwrap();
    let p = json!({"spaceId":"project","environment":{"copy":[".env"]}});
    for method in [methods::GET_PROJECT_ENVIRONMENT, methods::SET_PROJECT_ENVIRONMENT,
        methods::SUGGEST_PROJECT_ENVIRONMENT, methods::WATCH_CHAT_ENVIRONMENT, methods::RESOLVE_CHAT_ENVIRONMENT,
        methods::LIST_ROUTINE_RUNS, methods::WATCH_ROUTINE_RUNS, methods::CHECK_ROUTINE_TRIGGER] {
        assert!(super::forwardable(method));
        assert!(!wavex_rpc::agent_allowed(method));
        assert!(!super::peer_gate::passes(method) && !super::peer_gate::machine_passes(method));
        assert!(with_caller(Caller::Agent { chat: None }, rpc.handle(method,p.clone())).await.is_err());
    }
    assert!(super::is_stream_method(methods::WATCH_CHAT_ENVIRONMENT));
    assert!(super::is_stream_method(methods::WATCH_ROUTINE_RUNS));
    rpc.handle(methods::SET_PROJECT_ENVIRONMENT,p).await.unwrap();
    let worker = core.doc_host.preparation().unwrap();
    let other = "remote";
    core.workspace.create_space(other,"peer","repo",None,false).unwrap();
    assert_eq!(rpc.routed_environment(methods::GET_PROJECT_ENVIRONMENT,json!({"spaceId":other}))["targetDeviceId"],"peer");
    assert_eq!(json!(worker.envs.get("project"))["copy"],json!([".env"]));
    let p = json!({"routine":{"trigger":{"kind":"github","repo":"org/project","events":["comment"],"from":"anyone"}}});
    let result = with_caller(Caller::Agent { chat: None },rpc.handle(methods::SAVE_ROUTINE,p)).await;
    assert!(matches!(result,Err(RpcError::Failed(e)) if e.contains("owner")));
}

#[cfg(test)]
#[tokio::test]
async fn preparing_keeps_messages_and_blocks_immediate_send() {
    use serde_json::json;
    let (temp,core) = super::member_gate::tests::own_device();
    let here = core.workspace.device_id();
    let root = temp.path().to_string_lossy().to_string();
    core.workspace.create_space("project",here,&root,None,false).unwrap();
    core.workspace.create_chat("pending",Some("project"),Some(here),None,Some(root.clone())).unwrap();
    let worker = core.doc_host.preparation().unwrap();
    worker.envs.set("project",serde_json::from_value(json!({"copy":[".env"]})).unwrap()).unwrap();
    assert!(worker.plan("pending","request","project",&root,&root,false).unwrap());
    assert_eq!(worker.envs.view("pending")["state"],"preparing");
    let handle = core.doc_host.open("pending").unwrap();
    let id = core.doc_host.queue_message_with_behavior("pending","Also check this",vec![],false).unwrap();
    core.doc_host.drain_queue(&handle).await;
    assert!(!core.doc_host.send_queued_now("pending",&id).await.unwrap());
    assert!(!core.doc_host.steer_queued_now("pending",&id).await.unwrap());
    assert_eq!(handle.watch_queue().borrow()[0].id,id);
    core.doc_host.queue_command("pending",wavex_doc::SessionCommandPayload::Steer {
        prompt:"Next message".into(), message_id:Some("second".into()),
    }).unwrap();
    core.doc_host.drain_commands(&handle).await;
    assert_eq!(handle.watch_queue().borrow()[1].text,"Next message");
    worker.start("pending");
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        let mut changes = worker.envs.watch();
        while worker.envs.view("pending")["state"] == "preparing" { changes.changed().await.unwrap(); }
    }).await.unwrap();
    assert_eq!(worker.envs.view("pending")["state"],"failed");
    assert_eq!(handle.watch_queue().borrow()[0].text,"Also check this");
    assert!(worker.envs.blocked("pending"));
}
