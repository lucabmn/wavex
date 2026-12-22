use super::*;
use crate::model_source::{ModelList, ModelSource};
use wavex_proto::{AgentAccount, AgentAuthKind, HarnessId, Model};

const NO_KEY: &str = "Add a key under access.api-keys in the hub's config";
const REFUSED: &str = "The hub refused the client key.";
const OFFLINE: &str = "The hub is unreachable.";
const INVALID: &str = "The hub did not return a valid model list.";
const UNAVAILABLE: &str =
    "This hub account is unavailable. Choose another account or enable it for chats.";
const LOCAL_ONLY: &str = "Hub accounts are unavailable on Boxes and Cloud machines.";
const POLL_MS: i64 = 30 * 60 * 1000;

pub(crate) fn check_target(device: &str) -> Result<()> {
    if wavex_proto::is_chat_machine(device)
        || crate::cloud_accounts::is_cloud_accounts_target(device)
    {
        return Err(LOCAL_ONLY);
    }
    Ok(())
}

pub(super) fn check_url(url: &str) -> Result<()> {
    if crate::runner::is_cloud_platform() || crate::runner::device_platform() == "sandbox" {
        return Err(LOCAL_ONLY);
    }
    crate::cloud_client::claude_base_url(true, Some(url))
        .ok()
        .flatten()
        .filter(|base| base == url)
        .map(|_| ())
        .ok_or("Use HTTPS for hub chats, or HTTP on localhost.")
}

pub(crate) fn is_hub(id: &str) -> bool {
    id.starts_with("hub-")
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Chat {
    pub(super) key: String,
    pub(super) models: ModelList,
    pub(super) active: Vec<HarnessId>,
}

fn family(id: &str) -> Option<HarnessId> {
    let name = id.rsplit('/').next()?.to_ascii_lowercase();
    if name.starts_with("claude") {
        Some(HarnessId::ClaudeCode)
    } else if name.starts_with("gpt") || name.starts_with("codex") {
        Some(HarnessId::Codex)
    } else {
        None
    }
}

impl Stored {
    fn account_id(&self, harness: HarnessId) -> String {
        format!("hub-{}-{}", harness.as_str(), self.snapshot.id)
    }

    fn supports(&self, harness: HarnessId) -> bool {
        self.chat.is_some()
            && (harness == HarnessId::ClaudeCode
                || (harness == HarnessId::Codex && self.ids(harness).next().is_some()))
    }

    fn ids(&self, harness: HarnessId) -> impl Iterator<Item = &String> {
        self.cached()
            .ids
            .iter()
            .filter(move |id| family(id) == Some(harness))
    }

    fn account(&self, harness: HarnessId) -> AgentAccount {
        let name = format!("CLIProxyAPI · {}", self.snapshot.name);
        AgentAccount {
            id: self.account_id(harness),
            harness,
            email: Some(name.clone()),
            display_name: Some(name),
            active: self
                .chat
                .as_ref()
                .is_some_and(|c| c.active.contains(&harness)),
            auth_kind: Some(AgentAuthKind::ApiKey),
            switchable: true,
            plan_label: None,
            usage_windows: vec![],
            codex_reset_credits: None,
            usage_fetched_at: None,
            usage_error: None,
            organization: None,
            saved_at: None,
            provider: None,
        }
    }

    async fn discover(&self, client: &reqwest::Client) -> Result<String> {
        for route in [
            "v8/management/config/access/api-keys",
            "v0/management/api-keys",
        ] {
            if self.snapshot.api.as_deref() == Some("v0") && route.starts_with("v8") {
                continue;
            }
            let response = client
                .get(format!("{}/{route}", self.snapshot.url))
                .bearer_auth(&self.key)
                .send()
                .await
                .map_err(|_| OFFLINE)?;
            if matches!(response.status().as_u16(), 404 | 405 | 501) {
                continue;
            }
            let data = client::body(response)
                .await
                .map_err(|e| if e == "unreachable" { OFFLINE } else { e })?;
            return data
                .get("api-keys")
                .unwrap_or(&data)
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::trim)
                .find(|key| !key.is_empty() && *key != self.key)
                .map(str::to_owned)
                .ok_or(NO_KEY);
        }
        Err(NO_KEY)
    }
}

#[async_trait::async_trait]
impl ModelSource for Stored {
    fn cached(&self) -> &ModelList {
        &self.chat.as_ref().expect("chat-enabled hub").models
    }

    async fn refresh(&mut self, client: &reqwest::Client) -> Result<()> {
        check_url(&self.snapshot.url)?;
        let chat = self.chat.as_mut().ok_or(UNAVAILABLE)?;
        let response = client
            .get(format!("{}/v1/models", self.snapshot.url))
            .bearer_auth(&chat.key)
            .send()
            .await
            .map_err(|_| OFFLINE)?;
        let data = client::body(response).await.map_err(|e| match e {
            "unauthorized" => REFUSED,
            "unreachable" => OFFLINE,
            _ => INVALID,
        })?;
        let mut ids = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for row in data["data"].as_array().ok_or(INVALID)? {
            let id = row["id"].as_str().ok_or(INVALID)?;
            if id.contains(&self.key)
                || id.contains(&chat.key)
                || id.starts_with('-')
                || id.chars().any(char::is_control)
                || !seen.insert(id)
            {
                continue;
            }
            ids.push(id.to_owned());
        }
        chat.models = ModelList {
            ids,
            fetched_at: now_ms(),
        };
        Ok(())
    }
}

impl Hubs {
    pub(super) async fn configure_chat(
        &self,
        entry: &mut Stored,
        key: Option<String>,
    ) -> Result<()> {
        if !entry.snapshot.use_for_chats {
            entry.chat = None;
            return Ok(());
        }
        let key = match (key.as_deref().map(str::trim), &entry.chat) {
            (Some(key), _) if !key.is_empty() => key.to_owned(),
            (None, Some(chat)) => chat.key.clone(),
            _ => entry.discover(&self.client).await?,
        };
        if key == entry.key || reqwest::header::HeaderValue::from_str(&key).is_err() {
            return Err(REFUSED);
        }
        if client::echoes(&json!(entry.snapshot), &key) {
            return Err("Remove the client key from the hub details.");
        }
        entry.chat.get_or_insert_with(Chat::default).key = key;
        entry.refresh(&self.client).await
    }

    // One writer per hub, shared with address edits and usage refreshes.
    async fn current(self: &Arc<Self>, id: &str, max_age: i64) -> Result<Stored> {
        let (mut entry, _guard) = self.acquire(id).await?;
        if entry.chat.is_none() {
            return Err(UNAVAILABLE);
        }
        if !(0..max_age).contains(&now_ms().saturating_sub(entry.cached().fetched_at)) {
            match entry.refresh(&self.client).await {
                Ok(()) => {
                    self.replace(entry.clone()).await?;
                }
                Err(OFFLINE) if entry.cached().fetched_at > 0 => {}
                Err(e) => return Err(e),
            }
        }
        Ok(entry)
    }

    pub(super) async fn refresh_models(self: &Arc<Self>, max_age: i64) {
        let ids: Vec<_> = self
            .entries
            .lock()
            .await
            .iter()
            .filter(|e| {
                e.chat.is_some()
                    && !(0..max_age).contains(&now_ms().saturating_sub(e.cached().fetched_at))
            })
            .map(|e| e.snapshot.id.clone())
            .collect();
        join_all(ids.iter().map(|id| self.current(id, max_age))).await;
    }

    pub(super) fn poll_models(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            // At startup only fetch stale lists. Subsequent polls run every
            // half hour even when the previous attempt failed.
            let mut max_age = POLL_MS;
            while let Some(hubs) = weak.upgrade() {
                hubs.refresh_models(max_age).await;
                drop(hubs);
                max_age = 0;
                tokio::time::sleep(Duration::from_millis(POLL_MS as u64)).await;
            }
        });
    }

    async fn select(self: &Arc<Self>, harness: HarnessId, account: Option<&str>) -> Result<()> {
        let entries = self.entries.lock().await;
        if let Some(id) = account
            && !entries
                .iter()
                .any(|e| e.supports(harness) && e.account_id(harness) == id)
        {
            return Err(UNAVAILABLE);
        }
        if account.is_none()
            && !entries
                .iter()
                .any(|e| e.chat.as_ref().is_some_and(|c| c.active.contains(&harness)))
        {
            return Ok(());
        }
        drop(entries);
        let selected = account.map(str::to_owned);
        self.commit(move |entries| {
            for entry in entries {
                let active = selected
                    .as_ref()
                    .is_some_and(|id| *id == entry.account_id(harness));
                if let Some(chat) = &mut entry.chat {
                    chat.active.retain(|h| *h != harness);
                    if active {
                        chat.active.push(harness);
                    }
                }
            }
        })
        .await
    }
}

impl AgentAccounts {
    async fn saved_hubs(&self) -> Result<Option<&Arc<Hubs>>> {
        if let Some(hubs) = self.inner.hubs.get() {
            return Ok(Some(hubs));
        }
        if !self
            .inner
            .config
            .root_dir()
            .join("usage-hubs.json")
            .exists()
        {
            return Ok(None);
        }
        hubs(self).await.map(Some)
    }

    pub(crate) async fn start_hub_models(&self) {
        let _ = self.saved_hubs().await;
    }

    pub(in crate::agent_accounts) async fn has_codex_hub(&self) -> bool {
        let Ok(Some(hubs)) = self.saved_hubs().await else {
            return false;
        };
        hubs.entries
            .lock()
            .await
            .iter()
            .any(|entry| entry.supports(HarnessId::Codex))
    }

    pub(crate) async fn refresh_hub_models(&self) {
        if let Ok(Some(hubs)) = self.saved_hubs().await {
            hubs.refresh_models(0).await;
        }
    }

    pub(in crate::agent_accounts) async fn append_hubs(&self, accounts: &mut Vec<AgentAccount>) {
        let Ok(Some(hubs)) = self.saved_hubs().await else {
            return;
        };
        for entry in hubs
            .entries
            .lock()
            .await
            .iter()
            .filter(|e| e.chat.is_some())
        {
            for harness in [HarnessId::ClaudeCode, HarnessId::Codex] {
                if entry.supports(harness) {
                    let row = entry.account(harness);
                    if row.active {
                        for other in accounts.iter_mut().filter(|a| a.harness == harness) {
                            other.active = false;
                        }
                    }
                    accounts.push(row);
                }
            }
        }
    }

    pub(in crate::agent_accounts) async fn select_hub(
        &self,
        harness: HarnessId,
        account: Option<&str>,
    ) -> std::result::Result<(), crate::EngineError> {
        if !matches!(harness, HarnessId::ClaudeCode | HarnessId::Codex) && account.is_none() {
            return Ok(());
        }
        let result = match self.saved_hubs().await {
            Ok(Some(hubs)) => hubs.select(harness, account).await,
            Ok(None) if account.is_none() => Ok(()),
            Ok(None) => Err(UNAVAILABLE),
            Err(e) => Err(e),
        };
        result.map_err(|e| crate::EngineError::Other(e.into()))
    }

    async fn selected_hub(
        &self,
        harness: HarnessId,
        account: Option<&str>,
        age: Option<i64>,
    ) -> Result<Option<Stored>> {
        if !matches!(harness, HarnessId::ClaudeCode | HarnessId::Codex)
            || account.is_some_and(|id| !is_hub(id))
        {
            return Ok(None);
        }
        let Some(hubs) = self.saved_hubs().await? else {
            return if account.is_some() {
                Err(UNAVAILABLE)
            } else {
                Ok(None)
            };
        };
        let entries = hubs.entries.lock().await;
        let Some(entry) = entries.iter().find(|e| {
            e.chat.as_ref().is_some_and(|c| {
                account.map_or_else(
                    || c.active.contains(&harness),
                    |id| e.account_id(harness) == id,
                )
            })
        }) else {
            return if account.is_some() {
                Err(UNAVAILABLE)
            } else {
                Ok(None)
            };
        };
        let mut entry = entry.clone();
        drop(entries);
        if let Some(age) = age {
            entry = hubs.current(&entry.snapshot.id, age).await?;
        }
        Ok(Some(entry))
    }

    /// ListModels hook. Some(empty) must never fall back to a native catalog.
    pub(crate) async fn hub_models(
        &self,
        harness: HarnessId,
        account: Option<&str>,
    ) -> Result<Option<Vec<Model>>> {
        let Some(entry) = self.selected_hub(harness, account, Some(0)).await? else {
            return Ok(None);
        };
        let models = entry
            .ids(harness)
            .enumerate()
            .map(|(i, id)| Model {
                id: id.clone(),
                label: id.clone(),
                default: i == 0,
                provider: None,
                description: None,
                reasoning_levels: vec![],
                options: vec![],
            })
            .collect();
        Ok(Some(models))
    }

    pub(in crate::agent_accounts) async fn hub_credential(
        &self,
        harness: HarnessId,
        account: Option<&str>,
    ) -> Option<String> {
        let entry = self.selected_hub(harness, account, None).await.ok()??;
        let key = &entry.chat.as_ref()?.key;
        Some(super::super::pins::fingerprint(
            &entry.account_id(harness),
            &format!("{}\0{key}", entry.snapshot.url),
        ))
    }

    pub(in crate::agent_accounts) async fn prepare_hub(
        &self,
        harness: HarnessId,
        account: Option<&str>,
        request: &mut wavex_proto::RunRequest,
    ) -> Result<bool> {
        let Some(entry) = self.selected_hub(harness, account, Some(AUTO_MS)).await? else {
            return Ok(false);
        };
        check_url(&entry.snapshot.url)?;
        if let Some(model) = request.model.as_ref().filter(|s| !s.is_empty()) {
            if !entry.ids(harness).any(|id| id == model) {
                return Err("This model is unavailable on the hub. Choose a model from the hub.");
            }
        } else {
            request.model = entry.ids(harness).next().cloned();
        }
        if request.model.is_none() {
            return Err("The hub offers no models for this agent.");
        }
        request.model_options.clear();
        let key = entry.chat.ok_or(UNAVAILABLE)?.key;
        let url = entry.snapshot.url;
        request
            .env
            .retain(|name, _| !wavex_harness::hub_conflict(name));
        if harness == HarnessId::ClaudeCode {
            request.env.insert("ANTHROPIC_AUTH_TOKEN".into(), key);
            request.env.insert("ANTHROPIC_BASE_URL".into(), url);
        } else {
            request.env.insert("WAVEX_CLIPROXYAPI_KEY".into(), key);
            request
                .env
                .insert("WAVEX_CLIPROXYAPI_URL".into(), format!("{url}/v1"));
        }
        Ok(true)
    }
}
