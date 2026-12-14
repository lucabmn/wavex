//! A reviewed change resolves aliases against the locked stores, never
//! against a previously published snapshot. Vault writes have no conditional
//! update API, so they remain available only in the ordinary settings flow.

use serde_json::{Value, json};
use wavex_proto::{McpChange, McpServersSnapshot, McpStorage};

use super::{
    LocalMcpServer, McpServers, VaultConnectionView, lock, requested_account_label,
    shown_to, strip_mcp_prefix,
};

#[derive(Default)]
pub(crate) struct ServerReview {
    pub id: Option<String>,
    pub snapshot: McpServersSnapshot,
    /// Input to the holder's private revision only. Never serialize this
    /// struct or return unredacted views to a peer.
    pub private: Value,
    pub can_approve: bool,
}

impl McpServers {
    /// A grant always names an exact id. A server edit can name an alias.
    /// The callback also covers an agent ACL write, under the same locks.
    pub(crate) fn review_server<R>(
        &self,
        change: Option<&McpChange>,
        grant: Option<&str>,
        apply: bool,
        check: impl FnOnce(&ServerReview) -> Result<R, String>,
    ) -> Result<R, String> {
        let vault = lock(&self.vault);
        let available = vault.client.is_some() && !vault.disabled;
        let (result, changed) = self.local_store.reviewed(|local| {
            let remote = if available {
                vault.connections.iter().map(VaultConnectionView::to_mcp_server_view).collect()
            } else {
                Vec::new()
            };
            let mut snapshot = self.snapshot_from(available, remote, local.iter().map(LocalMcpServer::to_view).collect());
            snapshot.requests.clear();
            let mut review = ServerReview::default();
            let mut replacement = None;
            if let Some(add @ McpChange::Add { .. }) = change {
                let req = self.upsert_for(add)?;
                let id = Self::allocate_server_id(&req, &req.name, &snapshot.servers)?;
                snapshot.servers.clear();
                snapshot.presets.retain(|p| Some(&p.id) == req.preset.as_ref());
                review.can_approve = (req.local_only || !available)
                    && !vault.connections.iter().any(|v| strip_mcp_prefix(&v.id) == id);
                review.private = json!([id, available, snapshot.presets]);
                review.id = Some(id.clone());
                replacement = Some(LocalMcpServer {
                    id, account_label: requested_account_label(&req)?.flatten(),
                    name: req.name.trim().to_owned(), preset: req.preset, transport: req.transport,
                    command: req.command, args: req.args, url: req.url, auth_kind: req.auth_kind,
                    enabled: true, ..Default::default()
                });
            } else {
                let key = match change {
                    Some(McpChange::Remove { server } | McpChange::SetEnabled { server, .. }) =>
                        strip_mcp_prefix(server.trim()),
                    _ => grant.ok_or("Missing MCP server")?,
                };
                let exact = snapshot.servers.iter().any(|s| s.id == key);
                snapshot.servers.retain(|s| {
                    if exact { s.id == key } else { grant.is_none() && s.agent_name.eq_ignore_ascii_case(key) }
                });
                snapshot.presets.clear();
                if let [server] = snapshot.servers.as_mut_slice() {
                    let id = &server.id;
                    let saved = local.iter().find(|s| s.id == *id);
                    let remote = vault.connections.iter().find(|v| strip_mcp_prefix(&v.id) == id);
                    // Token replacement, env/headers and arguments are covered
                    // by the store revision even when the public view is equal.
                    server.updated_at = 0;
                    server.last_error = None;
                    review.private = json!([
                        server, available,
                        saved.map(|s| (s.config_revision, s.oauth_generation)),
                        remote.map(|v| (v.config_revision, v.generation, &v.authorized_devices, &v.kind, &v.transport)),
                    ]);
                    review.id = Some(id.clone());
                    let opens_access = grant.is_some() || matches!(change, Some(McpChange::SetEnabled { enabled: true, .. }));
                    review.can_approve = server.storage == McpStorage::Local && remote.is_none()
                        && local.iter().filter(|s| s.id == *id).count() == 1
                        && (!opens_access || wavex_rpc::caller().is_local());
                    if let Some(McpChange::SetEnabled { enabled, .. }) = change {
                        replacement = saved.cloned().map(|mut s| { s.enabled = *enabled; s });
                    }
                }
            }
            review.snapshot = shown_to(&wavex_rpc::caller(), snapshot);
            let result = check(&review)?;
            if apply && change.is_some() {
                let id = review.id.filter(|_| review.can_approve).ok_or("Review this server in Wavex on its computer")?;
                Ok(((result, Some(id.clone())), Some((id, replacement))))
            } else {
                Ok(((result, None), None))
            }
        })?;
        drop(vault);
        if let Some(id) = changed {
            if matches!(change, Some(McpChange::Remove { .. })) {
                self.oauth_flows.cancel_for_server(&id);
                lock(&self.oauth_overrides).remove(&id);
            }
            self.invalidate_pool_server(&id);
        }
        Ok(result)
    }
}
