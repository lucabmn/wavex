use wavex_rpc::{methods, RpcError, RpcReply};
use super::EngineRpc;
use crate::pr_care::Service;

#[cfg(test)]
#[tokio::test]
async fn pr_care_rpc_stream_and_parentless_side_chat() {
    use serde_json::json;
    use wavex_rpc::RpcService;
    let (temp,core) = super::member_gate::tests::own_device();
    let rpc = core.rpc_service();
    let here = core.workspace.device_id();
    let root = temp.path().to_string_lossy().to_string();
    core.workspace.create_chat("author",None,Some(here),None,Some(root.clone())).unwrap();
    core.workspace.create_chat_hosted("review-test",None,Some(here),None,None,Some(root),None,
        Some(wavex_proto::ChildKind::Side)).unwrap();
    let chat = core.workspace.chat("review-test").unwrap().unwrap();
    assert!(chat.parent_chat_id.is_none());
    assert_eq!(chat.child_kind,Some(wavex_proto::ChildKind::Side));
    let watch = rpc.handle(methods::WATCH_PR_CARE,json!({"chatId":"author"})).await.unwrap();
    let item = super::member_gate::tests::first(watch).await;
    assert_eq!(item["care"],"ask");
    assert_eq!(item["wakeLimit"],5);
    assert!(rpc.handle(methods::SET_PR_CARE_SETTINGS,json!({"wakeLimit":0})).await.is_err());
    rpc.handle(methods::SET_PR_CARE,json!({"chatId":"author","care":"off"})).await.unwrap();
    for method in [methods::WATCH_PR_CARE,methods::WATCH_REVIEWS] {
        assert!(super::forwardable(method) && super::is_stream_method(method));
        assert!(!super::peer_gate::passes(method) && !super::peer_gate::machine_passes(method));
    }
}

pub(super) fn handles(method: &str) -> bool {
    matches!(method,
        methods::WATCH_PR_CARE
        | methods::SET_PR_CARE
        | methods::GET_PR_CARE_SETTINGS
        | methods::SET_PR_CARE_SETTINGS
        | methods::START_REVIEW
        | methods::CANCEL_REVIEW
        | methods::WATCH_REVIEWS
        | methods::TRIAGE_FINDING
        | methods::SEND_FINDINGS
        | methods::GET_REVIEW_SETTINGS
        | methods::SET_REVIEW_SETTINGS
    )
}

impl EngineRpc {
    pub(super) async fn pr_care(&self, method: &str, params: serde_json::Value) -> Result<RpcReply,RpcError> {
        let care = self.sessions.care().ok_or_else(|| RpcError::Failed("PR care unavailable on this device".into()))?;
        let service = Service {
            care: care.clone(), docs: self.doc_host.clone(),
            sessions: self.sessions.clone(), workspace: self.workspace.clone(),
        };
        service.handle(method,params).await.map_err(RpcError::Failed)
    }
}
