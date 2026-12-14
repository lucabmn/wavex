//! The person's own servers over RPC: computers without a screen, added to
//! the account with a short code that `wavex login --code` trades on the
//! server. The edge keeps them; this device asks it as the person signed in
//! here.

use serde::Deserialize;
use serde_json::{Value, json};
use wavex_rpc::{RpcError, RpcReply, methods, parse_params};

use super::EngineRpc;

pub(super) fn handles(method: &str) -> bool {
    matches!(method, methods::LIST_SERVERS | methods::ADD_SERVER | methods::REMOVE_SERVER)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Add {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Remove {
    device_id: String,
}

impl EngineRpc {
    pub(super) async fn servers(&self, method: &str, params: Value) -> Result<RpcReply, RpcError> {
        // A server is another computer on the account, with a computer's
        // say there: only the person lets one in or sends one away, never
        // an agent and never a machine.
        if !wavex_rpc::caller().is_person() {
            return Err(RpcError::Failed("Only the person adds or removes a server".into()));
        }
        let cloud = self.cloud();
        let failed = |error: crate::EngineError| RpcError::Failed(error.to_string());
        match method {
            methods::LIST_SERVERS => RpcReply::value(&json!({ "servers": cloud.servers().await.map_err(failed)? })),
            methods::ADD_SERVER => {
                let p: Add = if params.is_null() { Add::default() } else { parse_params(params)? };
                let name = p.name.as_deref().map(str::trim).filter(|name| !name.is_empty());
                if name.is_some_and(|name| name.chars().count() > wavex_proto::MAX_SERVER_NAME_CHARS) {
                    return Err(RpcError::BadParams(format!(
                        "A server's name is at most {} characters",
                        wavex_proto::MAX_SERVER_NAME_CHARS
                    )));
                }
                RpcReply::value(&cloud.add_server(name).await.map_err(failed)?)
            }
            methods::REMOVE_SERVER => {
                let p: Remove = parse_params(params)?;
                if !wavex_proto::is_server_device(&p.device_id) {
                    return Err(RpcError::BadParams(format!("{} isn't a server added with a code", p.device_id)));
                }
                cloud.remove_server(&p.device_id).await.map_err(failed)?;
                // Its device goes with it, on or off: signed out, it can't
                // stay one, and waiting for it to go quiet would have the
                // person remove it twice. As with any device removed, its
                // chats stay readable and its agents keep it as their home
                // until the person gives them another. This engine's own
                // row is not its to take.
                if p.device_id != self.workspace.device_id() {
                    self.workspace.delete_device(&p.device_id).map_err(failed)?;
                }
                RpcReply::value(&json!({}))
            }
            _ => Err(RpcError::UnknownMethod(method.to_owned())),
        }
    }
}
