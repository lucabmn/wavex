use super::*;
use crate::model_source::{ModelList, ModelSource};
use wavex_proto::{AgentAccount, AgentAuthKind, HarnessId, Model};

const NO_KEY: &str = "no_client_key";
const REFUSED: &str = "client_key_refused";
const UNREACHABLE: &str = "unreachable";
const INVALID: &str = "no_models";
const UNAVAILABLE: &str =
    "This hub account is unavailable. Choose another account or enable it for chats.";
const LOCAL_ONLY: &str = "Hub accounts are unavailable on Boxes and Cloud machines.";
const POLL_MS: i64 = 30 * 60 * 1000;

pub(super) fn code(error: &str) -> &'static str {
    match error {
        NO_KEY => NO_KEY,
        REFUSED => REFUSED,
        "unauthorized" => "unauthorized",
        UNREACHABLE => UNREACHABLE,
        "offline" => "offline",
        INVALID => INVALID,
        _ => "unsupported",
    }
}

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
    #[serde(default)]
    pub(super) order: std::collections::HashMap<HarnessId, u64>,
    #[serde(default)]
    pub(super) manual: bool,
}

const HARNESSES: [HarnessId; 2] = [HarnessId::ClaudeCode, HarnessId::Codex];

// Native selection stays in the CLI's own persistent login store. Each hub
// remembers its place above that login, including across restart.
fn restore(entries: &mut [Stored], harness: HarnessId) {
    let last = entries.iter().filter_map(|e| e.chat.as_ref()?.order.get(&harness)).max().copied();
    for chat in entries.iter_mut().filter_map(|e| e.chat.as_mut()) {
        chat.active.retain(|h| *h != harness);
        if last.is_some() && chat.order.get(&harness).copied() == last {
            chat.active.push(harness);
        }
    }
}

fn select(entries: &mut [Stored], harness: HarnessId, account: Option<&str>) {
    let next = entries.iter().filter_map(|e| e.chat.as_ref()?.order.get(&harness))
        .max().copied().unwrap_or(0) + 1;
    for entry in entries.iter_mut() {
        let id = entry.account_id(harness);
        if let Some(chat) = &mut entry.chat {
            if account.is_none() {
                chat.order.remove(&harness);
            } else if account == Some(id.as_str()) {
                chat.order.insert(harness, next);
            }
        }
    }
    restore(entries, harness);
}

pub(super) fn remove(entries: &mut Vec<Stored>, id: &str) {
    entries.retain(|e| e.snapshot.id != id);
    for harness in HARNESSES {
        restore(entries, harness);
    }
}

pub(super) fn upsert(entries: &mut Vec<Stored>, mut entry: Stored) {
    let id = entry.snapshot.id.clone();
    let mut activate = entry.snapshot.chat_harnesses.clone();
    if let Some(old) = entries.iter_mut().find(|e| e.snapshot.id == id) {
        activate.retain(|h| !old.supports(*h));
        if let (Some(next), Some(previous)) = (&mut entry.chat, &old.chat) {
            next.order.clone_from(&previous.order);
            if entry.snapshot.chat_error.is_none() {
                next.order.retain(|h, _| entry.snapshot.chat_harnesses.contains(h));
            }
        }
        *old = entry;
    } else {
        entries.push(entry);
    }
    for harness in HARNESSES {
        if activate.contains(&harness) {
            let account = entries.iter().find(|e| e.snapshot.id == id).unwrap().account_id(harness);
            select(entries, harness, Some(&account));
        } else {
            restore(entries, harness);
        }
    }
}

impl Stored {
    fn account_id(&self, harness: HarnessId) -> String {
        format!("hub-{}-{}", harness.as_str(), self.snapshot.id)
    }

    fn supports(&self, harness: HarnessId) -> bool {
        self.chat.is_some() && self.ids(harness).next().is_some()
    }

    fn ids(&self, harness: HarnessId) -> impl Iterator<Item = &String> {
        self.cached()
            .ids
            .iter()
            .filter(move |id| models::family(id) == harness)
    }

    fn account(&self, harness: HarnessId) -> AgentAccount {
        let name = format!("CLIProxyAPI · {}", self.snapshot.name);
        // A pool has room while any enabled upstream account has room.
        let now = now_ms();
        let upstreams = self.snapshot.accounts.iter().filter(|a| a.harness == Some(harness) && !a.disabled);
        let full = |w: &wavex_proto::AgentUsageWindow| w.used_fraction >= 1.0
            && w.resets_at.is_none_or(|t| t.timestamp_millis() > now);
        let blocked: Option<Vec<_>> = upstreams.clone().map(|a| {
            a.usage_windows.iter().filter(|w| full(w)).max_by_key(|w| w.resets_at).cloned()
        }).collect();
        let usage_windows = blocked.unwrap_or_default().into_iter()
            .min_by_key(|w| (w.resets_at.is_none(), w.resets_at)).into_iter().collect();
        // Only a successful reading with room can clear an undated 429.
        let usage_fetched_at = upstreams.filter(|a| a.usage_error.is_none()
            && !a.usage_windows.is_empty() && !a.usage_windows.iter().any(full))
            .filter_map(|a| a.usage_fetched_at).max();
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
            usage_windows,
            codex_reset_credits: None,
            usage_fetched_at,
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
            let response = client
                .get(format!("{}/{route}", self.endpoint()))
                .bearer_auth(&self.key)
                .send()
                .await
                .map_err(|_| UNREACHABLE)?;
            if matches!(response.status().as_u16(), 404 | 405 | 501) {
                continue;
            }
            let data = client::body(response).await.map_err(|error| match error {
                "unreachable" => UNREACHABLE,
                "unauthorized" => "unauthorized",
                _ => NO_KEY,
            })?;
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
        let url = self.endpoint().to_owned();
        check_url(&url)?;
        let chat = self.chat.as_mut().ok_or(UNAVAILABLE)?;
        let response = client
            .get(format!("{url}/v1/models"))
            .bearer_auth(&chat.key)
            .send()
            .await
            .map_err(|_| UNREACHABLE)?;
        let data = client::body(response).await.map_err(|e| match e {
            "unauthorized" => REFUSED,
            "unreachable" => UNREACHABLE,
            _ => INVALID,
        })?;
        let mut ids = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for row in data["data"].as_array().ok_or(INVALID)? {
            let id = row["id"].as_str().ok_or(INVALID)?;
            if id.trim().is_empty()
                || id.contains(&self.key)
                || id.contains(&chat.key)
                || id.starts_with('-')
                || id.chars().any(char::is_control)
                || !seen.insert(id)
            {
                continue;
            }
            ids.push(id.to_owned());
        }
        if ids.is_empty() {
            return Err(INVALID);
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
        entry.snapshot.chat_harnesses.clear();
        entry.snapshot.chat_error = None;
        if !entry.snapshot.use_for_chats {
            entry.chat = None;
            return Ok(());
        }
        let chat = entry.chat.get_or_insert_with(Chat::default);
        if let Some(key) = key {
            let key = key.trim();
            if !key.is_empty() && client::echoes(&json!(entry.snapshot), key) {
                return Err("Remove the client key from the hub details.");
            }
            if key != chat.key {
                chat.models = ModelList::default();
            }
            chat.key = key.to_owned();
            chat.manual = !key.is_empty();
        }
        let outcome = self.fetch_chat(entry).await;
        let chat = entry.chat.as_ref().unwrap();
        if !chat.key.is_empty() && client::echoes(&json!(entry.snapshot), &chat.key) {
            return Err("Remove the client key from the hub details.");
        }
        if let Err(error) = outcome {
            entry.snapshot.chat_error = Some(code(entry.failure(error)).into());
        } else {
            entry.snapshot.chat_harnesses = HARNESSES.into_iter()
                .filter(|h| entry.supports(*h)).collect();
        }
        Ok(())
    }

    async fn fetch_chat(&self, entry: &mut Stored) -> Result<()> {
        entry.connect(self)?;
        check_url(entry.endpoint()).map_err(|_| "unsupported")?;
        if entry.chat.as_ref().unwrap().key.is_empty() {
            let key = entry.discover(&self.client).await?;
            entry.chat.as_mut().unwrap().key = key;
        }
        let chat = entry.chat.as_ref().unwrap();
        if chat.key == entry.key || reqwest::header::HeaderValue::from_str(&chat.key).is_err() {
            return Err(REFUSED);
        }
        let manual = chat.manual;
        let outcome = entry.refresh(&self.client).await;
        if outcome == Err(REFUSED) && !manual {
            entry.chat.as_mut().unwrap().key.clear();
        }
        outcome
    }

    // One writer per hub, shared with address edits and usage refreshes.
    async fn current(self: &Arc<Self>, id: &str, max_age: i64) -> std::result::Result<Stored, String> {
        let (mut entry, _guard) = self.acquire(id).await?;
        if !entry.snapshot.use_for_chats {
            return Err(UNAVAILABLE.into());
        }
        if entry.snapshot.via_device_id.is_some()
            || entry.snapshot.chat_error.is_some()
            || entry.chat.is_none()
            || !(0..max_age).contains(&now_ms().saturating_sub(entry.cached().fetched_at))
        {
            self.configure_chat(&mut entry, None).await?;
            self.replace(entry.clone()).await?;
            if let Some(error) = &entry.snapshot.chat_error {
                if entry.snapshot.via_device_id.is_none() && error == UNREACHABLE && entry.cached().fetched_at > 0 {
                    return Ok(entry);
                }
                return Err(entry.message(error));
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
                e.snapshot.use_for_chats && (e.chat.is_none() || e.snapshot.chat_error.is_some()
                    || !(0..max_age).contains(&now_ms().saturating_sub(e.cached().fetched_at)))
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
        self.commit(move |entries| select(entries, harness, selected.as_deref()))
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
                if entry.supports(harness) || entry.chat.as_ref().is_some_and(|c| c.active.contains(&harness)) {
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

    pub(in crate::agent_accounts) async fn active_hub_id(&self, harness: HarnessId) -> Option<String> {
        self.selected_hub(harness, None, None).await.ok()?.map(|entry| entry.account_id(harness))
    }

    async fn selected_hub(
        &self,
        harness: HarnessId,
        account: Option<&str>,
        age: Option<i64>,
    ) -> std::result::Result<Option<Stored>, String> {
        if !matches!(harness, HarnessId::ClaudeCode | HarnessId::Codex)
            || account.is_some_and(|id| !is_hub(id))
        {
            return Ok(None);
        }
        let Some(hubs) = self.saved_hubs().await? else {
            return if account.is_some() {
                Err(UNAVAILABLE.into())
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
                Err(UNAVAILABLE.into())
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
    ) -> std::result::Result<Option<Vec<Model>>, String> {
        let Some(entry) = self.selected_hub(harness, account, Some(0)).await? else {
            return Ok(None);
        };
        let (hosted, catalog) = self.catalog(harness).await;
        Ok(Some(models::rows(harness, entry.ids(harness), hosted.as_ref(), &catalog)))
    }

    pub(in crate::agent_accounts) async fn model_for_account(
        &self, harness: HarnessId, account: &str, model: Option<&str>,
    ) -> Option<String> {
        let (hosted, catalog) = self.catalog(harness).await;
        let models = if is_hub(account) {
            let entry = self.selected_hub(harness, Some(account), Some(AUTO_MS)).await.ok()??;
            if entry.snapshot.chat_error.is_some() {
                return None;
            }
            models::rows(harness, entry.ids(harness), hosted.as_ref(), &catalog)
        } else {
            catalog
        };
        let row = match model.filter(|s| !s.is_empty()) {
            Some(id) => models::resolve(&models, id, hosted.as_ref())?,
            None => models.iter().find(|m| m.default).or_else(|| models.first())?,
        };
        Some(row.id.clone())
    }

    async fn catalog(&self, harness: HarnessId) -> (Option<crate::hosted_models::HostedHarness>, Vec<Model>) {
        let root = self.inner.config.data_dir.clone();
        let hosted = crate::hosted_models::HostedModels::shared(&root).for_harness(harness);
        let live = tokio::task::spawn_blocking(move || crate::model_catalogs::last_live(&root, harness))
            .await.unwrap_or_default();
        let catalog = models::catalog(harness, hosted.as_ref(), live);
        (hosted, catalog)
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
            &format!("{:?}\0{}\0{key}", entry.snapshot.via_device_id, entry.snapshot.url),
        ))
    }

    pub(in crate::agent_accounts) async fn prepare_hub(
        &self,
        harness: HarnessId,
        account: Option<&str>,
        request: &mut wavex_proto::RunRequest,
    ) -> std::result::Result<bool, String> {
        let Some(entry) = self.selected_hub(harness, account, Some(AUTO_MS)).await? else {
            if matches!(harness, HarnessId::ClaudeCode | HarnessId::Codex)
                && let Some(id) = &request.model
                && (id.contains('/') || id.ends_with("[1m]") || self.saved_hubs().await?.is_some())
            {
                let (hosted, catalog) = self.catalog(harness).await;
                if let Some(native) = models::resolve(&catalog, id, hosted.as_ref()) {
                    request.model = Some(native.id.clone());
                }
            }
            return Ok(false);
        };
        let url = entry.run_url();
        check_url(&url)?;
        let (hosted, catalog) = self.catalog(harness).await;
        let rows = models::rows(harness, entry.ids(harness), hosted.as_ref(), &catalog);
        let model = match request.model.as_deref().filter(|s| !s.is_empty()) {
            Some(id) => models::resolve(&rows, id, hosted.as_ref())
                .ok_or("This model is unavailable on the hub. Choose a model from the hub.")?,
            None => rows.iter().find(|row| row.default)
                .ok_or("The hub offers no models for this agent.")?,
        };
        request.model = Some(model.id.clone());
        request.reasoning = request.reasoning.filter(|level| model.reasoning_levels.contains(level));
        request.model_options.retain(|key, value| model.options.iter().any(|option| {
            option.id == *key && (option.choices.iter().any(|choice| value.as_str() == Some(&choice.id))
                || (value.is_boolean() && matches!(key.as_str(), "thinking" | "fastMode")))
        }));
        let key = entry.chat.ok_or(UNAVAILABLE)?.key;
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
