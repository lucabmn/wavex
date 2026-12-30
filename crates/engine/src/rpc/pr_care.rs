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
    // The palette finds a pull request by its chat: only chats which have one, and only here.
    let list = || async {
        match rpc.handle(methods::LIST_PR_CARE,json!({})).await.unwrap() {
            RpcReply::Value(v) => v,
            RpcReply::Stream(_) => panic!("not a stream"),
        }
    };
    assert_eq!(list().await,json!([]));
    core.sessions.care().unwrap().link_for_test("author",json!({"repo":"fixture/repo","number":42,"title":"Fixture"}));
    core.sessions.care().unwrap().link_for_test("gone",json!({"repo":"fixture/repo","number":7}));
    let rows = list().await;
    assert_eq!((rows.as_array().unwrap().len(),&rows[0]["chatId"],&rows[0]["pr"]["number"]),(1,&json!("author"),&json!(42)));
    assert!(super::forwardable(methods::LIST_PR_CARE) && !super::peer_gate::passes(methods::LIST_PR_CARE));
    assert!(rpc.handle(methods::SET_PR_CARE_SETTINGS,json!({"wakeLimit":0})).await.is_err());
    rpc.handle(methods::SET_PR_CARE,json!({"chatId":"author","care":"off"})).await.unwrap();
    let target = json!({"repo":"fixture/repo","number":42});
    let watch = rpc.handle(methods::WATCH_PR_GUIDE,target.clone()).await.unwrap();
    assert!(super::member_gate::tests::first(watch).await.is_null());
    for name in [methods::START_PR_GUIDE,methods::CANCEL_PR_GUIDE,methods::WATCH_PR_GUIDE] {
        assert!(super::forwardable(name) && handles(name));
        for caller in [wavex_rpc::Caller::Agent { chat:Some("author".into()) },
            wavex_rpc::Caller::Peer { device:Some("other".into()),user:Some("different".into()),runner:false }] {
            let result = wavex_rpc::with_caller(caller,rpc.handle(name,target.clone())).await;
            assert!(result.is_err(),"{name}");
        }
    }
    for method in [methods::WATCH_PR_CARE,methods::WATCH_REVIEWS,methods::WATCH_PR_GUIDE] {
        assert!(super::forwardable(method) && super::is_stream_method(method));
        assert!(!super::peer_gate::passes(method) && !super::peer_gate::machine_passes(method));
    }
}

pub(super) fn handles(method: &str) -> bool {
    matches!(method,
        methods::WATCH_PR_CARE
        | methods::LIST_PR_CARE
        | methods::SET_PR_CARE
        | methods::GET_PR_CARE_SETTINGS
        | methods::SET_PR_CARE_SETTINGS
        | methods::START_PR_GUIDE
        | methods::CANCEL_PR_GUIDE
        | methods::WATCH_PR_GUIDE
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
