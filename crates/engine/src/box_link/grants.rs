use super::*;
use crate::credentials::{Grant, GrantOutcome};
use serde_json::{Value, json};
use tokio::sync::watch;
use wavex_proto::VaultProvider as Provider;

#[async_trait::async_trait]
pub(crate) trait Source: Send + Sync {
    async fn active(&self) -> Vec<Grant>;
}

#[cfg(test)]
pub(super) struct Empty;
#[cfg(test)]
#[async_trait::async_trait]
impl Source for Empty {
    async fn active(&self) -> Vec<Grant> { Vec::new() }
}

fn expiry(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_i64() {
        return Some(if n < 10_000_000_000 { n.checked_mul(1000)? } else { n });
    }
    Some(chrono::DateTime::parse_from_rfc3339(v.as_str()?).ok()?.timestamp_millis())
}

// Only explicitly selected scalar fields cross the link, even when a CLI
// adds new fields or embeds another provider's credentials in its document.
pub(crate) fn project(provider: Provider, doc: &Value) -> Option<Grant> {
    use Provider::*;
    let (entry, field, keys): (&Value, &str, &[&str]) = match provider {
        Github => return None,
        Codex => (&doc["tokens"], "access_token", &[]),
        Claude => (&doc["claudeAiOauth"], "accessToken", &[]),
        Grok => (doc, "key", &["oidc_issuer", "oidc_client_id", "scope"]),
        XaiOauth => (&doc["tokens"], "access_token", &["token_type"]),
        Nous => (doc, "access_token", &["portal_base_url","inference_base_url","client_id","scope"]),
        Antigravity => (doc, "access_token", &["client_id","project_id","scopes"]),
        Muse => (&doc["providers"]["meta"], "access_token", &[]),
        Devin => (doc, "windsurf_api_key", &["api_server_url", "manager_server_url"]),
        Copilot => (doc, "access", &[]),
        CursorKey => (doc, "apiKey", &[]),
        AnthropicKey => (doc, "key", &["baseUrl"]),
        _ => (doc, "key", &[]),
    };
    let token = entry[field].as_str().filter(|s| !s.is_empty())?;
    let now = crate::now_ms();
    let expires = expiry(&entry["expires_at"]).or_else(|| expiry(&entry["expiresAt"]))
        .or_else(|| expiry(&entry["expiry"]))
        .or_else(|| expiry(&crate::credentials::jwt_payload(token)?["exp"]))
        .or_else(|| expiry(&doc["last_refresh"])?.checked_add(entry["expires_in"].as_i64()?.checked_mul(1000)?))
        .unwrap_or(now + 3_600_000);
    if expires <= now { return None; }
    let mut settings: std::collections::BTreeMap<String, String> = keys.iter()
        .filter_map(|k| Some((k.to_string(), entry[*k].as_str()?.to_owned()))).collect();
    if provider == Muse {
        let document = json!({"schema_version": doc["schema_version"].as_u64().unwrap_or(3),
            "providers":{"meta":{"mechanism":"oauth","access_token":token,"refresh_token":"","expires_at":expires/1000}}});
        settings.insert("document".into(), document.to_string());
    }
    let digest = ring::digest::digest(&ring::digest::SHA256, token.as_bytes());
    Some(Grant {
        provider: provider.as_str().into(), access_token: token.into(), expires_at: expires,
        account_id: entry["account_id"].as_str().map(str::to_owned),
        id_token: None, account: None, slot: None, settings,
        scopes: serde_json::from_value(entry["scopes"].clone()).ok(),
        subscription_type: entry["subscriptionType"].as_str().map(str::to_owned),
        generation: i64::from_be_bytes(digest.as_ref()[..8].try_into().ok()?),
    })
}

pub(super) async fn serve(mux: &Mux, source: Arc<dyn Source>, carry: bool) -> anyhow::Result<()> {
    loop {
        let grants = if carry {
            let source = source.clone();
            // Finish rotating a single-use token even if the link closes mid-request.
            tokio::spawn(async move { source.active().await }).await?
        } else { Vec::new() };
        let mut stream = mux.open("grants", false).await?;
        write_bytes(&mut stream, &serde_json::to_vec(&grants)?).await?;
        stream.shutdown().await?;
        anyhow::ensure!(timeout(Duration::from_secs(10), stream.read_u8()).await?? == 1, "The Box rejected its logins.");
        if !carry { std::future::pending::<()>().await; }
        sleep(Duration::from_secs(45)).await;
    }
}

#[derive(Clone)]
pub(crate) struct Parent(watch::Sender<Option<Vec<Grant>>>);

impl Parent {
    pub(crate) fn new() -> Self { Self(watch::channel(None).0) }

    #[cfg(test)]
    pub(crate) fn fixture(grants: Vec<Grant>) -> Self { Self(watch::channel(Some(grants)).0) }

    pub(super) async fn receive(&self, stream: &mut DuplexStream) -> anyhow::Result<()> {
        let grants = serde_json::from_slice(&read_bytes(stream, 1024*1024).await?)?;
        self.0.send_replace(Some(grants));
        Ok(())
    }

    pub(crate) async fn grant(&self, provider: Provider) -> GrantOutcome {
        let mut rx = self.0.subscribe();
        if provider != Provider::Github {
            let _ = timeout(Duration::from_secs(20), rx.wait_for(Option::is_some)).await;
            if let Some(grants) = rx.borrow().as_ref()
                && let Some(grant) = grants.iter().find(|g| g.provider == provider.as_str() && g.expires_at > crate::now_ms()) {
                return GrantOutcome::Granted(grant.clone());
            }
        }
        GrantOutcome::NotConnected("This login is unavailable in the Box.".into())
    }
}
