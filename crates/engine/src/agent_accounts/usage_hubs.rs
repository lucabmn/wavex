//! Device-local CLIProxyAPI subscriptions and optional chat credentials.
mod chats;
pub(crate) use chats::{check_target, is_hub};
mod client;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio::time::Instant;
use wavex_proto::{
    AddUsageHubParams, ListUsageHubsParams, RemoveUsageHubParams, UpdateUsageHubParams, UsageHub,
    UseUsageHubResetParams,
};
use wavex_rpc::{RpcError, RpcReply, methods};

use super::{AgentAccounts, new_id, now_ms, write_file_atomic};

const STORAGE: &str = "Could not read or save usage hubs.";
const MISSING: &str = "This hub is no longer saved.";
const AUTO_MS: i64 = 300_000;
const FORCE_MS: i64 = 30_000;
const IDLE: Duration = Duration::from_secs(600);
const DEADLINE: Duration = Duration::from_secs(10);
type Result<T> = std::result::Result<T, &'static str>;

// Only snapshot may cross RPC. Store the key with the snapshot in one atomic
// private file so an interrupted URL edit cannot associate a key with a new host.
#[derive(Clone, Serialize, Deserialize)]
struct Stored {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chat: Option<chats::Chat>,
    key: String,
    snapshot: UsageHub,
    checked_at: i64,
    #[serde(skip)]
    gate: Arc<Mutex<()>>,
}

pub(super) struct Hubs {
    path: PathBuf,
    client: reqwest::Client,
    entries: Mutex<Vec<Stored>>,
    active: Mutex<Option<Instant>>,
}

pub(crate) async fn handle(
    accounts: &AgentAccounts,
    method: &str,
    params: Value,
) -> std::result::Result<RpcReply, RpcError> {
    hubs(accounts)
        .await
        .map_err(|e| RpcError::Failed(e.into()))?
        .dispatch(method, params)
        .await
        .map_err(|e| RpcError::Failed(e.into()))
}

async fn hubs(accounts: &AgentAccounts) -> Result<&Arc<Hubs>> {
    accounts
        .inner
        .hubs
        .get_or_try_init(|| async {
            let config = accounts.inner.config.clone();
            tokio::task::spawn_blocking(move || {
                let path = config
                    .private_root()
                    .map_err(|_| STORAGE)?
                    .join("usage-hubs.json");
                Hubs::open(path)
            })
            .await
            .map_err(|_| STORAGE)?
        })
        .await
}

// Never format a deserialization error containing the supplied input.
fn params<T: serde::de::DeserializeOwned>(data: Value) -> Result<T> {
    serde_json::from_value(data).map_err(|_| "Invalid usage hub parameters.")
}

impl Hubs {
    fn open(path: PathBuf) -> Result<Arc<Self>> {
        let entries = match std::fs::read(&path) {
            Ok(raw) => serde_json::from_slice(&raw).map_err(|_| STORAGE)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(_) => return Err(STORAGE),
        };
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(DEADLINE)
            .build()
            .map_err(|_| "unreachable")?;
        let hubs = Arc::new(Self {
            path,
            client,
            entries: Mutex::new(entries),
            active: Mutex::new(None),
        });
        hubs.poll_models();
        Ok(hubs)
    }

    async fn dispatch(self: &Arc<Self>, method: &str, data: Value) -> Result<RpcReply> {
        let hub = match method {
            methods::LIST_USAGE_HUBS => {
                let p: ListUsageHubsParams = params(data)?;
                if p.force {
                    self.refresh(true).await;
                }
                self.watch().await;
                let entries = self.entries.lock().await;
                let hubs: Vec<_> = entries.iter().map(|e| &e.snapshot).collect();
                return Ok(RpcReply::Value(json!({ "hubs": hubs })));
            }
            methods::ADD_USAGE_HUB => {
                let p: AddUsageHubParams = params(data)?;
                let url = client::normalize(&p.url)?;
                let mut entry = Stored {
                    chat: None,
                    key: p.management_key.trim().to_owned(),
                    snapshot: UsageHub {
                        use_for_chats: false,
                        id: new_id(),
                        name: p.name.unwrap_or_default(),
                        url,
                        state: "checking".into(),
                        api: None,
                        fetched_at: None,
                        accounts: vec![],
                        error: None,
                    },
                    checked_at: 0,
                    gate: Arc::default(),
                };
                self.validate(&mut entry, p.use_for_chats, p.client_key)
                    .await?;
                let hub = entry.snapshot.clone();
                self.commit(move |entries| entries.push(entry)).await?;
                self.watch().await;
                hub
            }
            methods::UPDATE_USAGE_HUB => {
                let p: UpdateUsageHubParams = params(data)?;
                let (mut entry, _guard) = self.acquire(&p.id).await?;
                if let Some(name) = p.name.clone() {
                    entry.snapshot.name = name;
                }
                let previous = entry.snapshot.url.clone();
                if let Some(url) = &p.url {
                    entry.snapshot.url = client::normalize(url)?;
                }
                let changed = previous != entry.snapshot.url;
                if let Some(key) = &p.management_key {
                    entry.key = key.trim().to_owned();
                } else if changed
                    && client::origin(&previous)? != client::origin(&entry.snapshot.url)?
                {
                    return Err("Enter a management key for the new hub address.");
                }
                if changed {
                    entry.snapshot.api = None;
                    entry.snapshot.accounts.clear();
                    entry.chat = None;
                }
                if p.use_for_chats == Some(false)
                    && p.url.is_none()
                    && p.management_key.is_none()
                    && p.name.is_none()
                {
                    entry.chat = None;
                    entry.snapshot.use_for_chats = false;
                } else {
                    self.validate(&mut entry, p.use_for_chats, p.client_key)
                        .await?;
                }
                self.replace(entry).await?
            }
            methods::REMOVE_USAGE_HUB => {
                let p: RemoveUsageHubParams = params(data)?;
                let (_, _guard) = self.acquire(&p.id).await?;
                self.commit(move |entries| entries.retain(|e| e.snapshot.id != p.id))
                    .await?;
                return Ok(RpcReply::Value(json!({})));
            }
            methods::USE_USAGE_HUB_RESET => {
                let p: UseUsageHubResetParams = params(data)?;
                let (mut entry, _guard) = self.acquire(&p.hub_id).await?;
                client::reset(&self.client, &mut entry, p).await?;
                self.replace(entry).await?
            }
            _ => return Err("Unknown usage hub method."),
        };
        RpcReply::value(&hub).map_err(|_| STORAGE)
    }

    async fn validate(
        &self,
        entry: &mut Stored,
        enabled: Option<bool>,
        key: Option<String>,
    ) -> Result<()> {
        if entry.key.is_empty() || reqwest::header::HeaderValue::from_str(&entry.key).is_err() {
            return Err("unauthorized");
        }
        let hub = &mut entry.snapshot;
        hub.name = hub.name.trim().to_owned();
        if hub.name.is_empty() {
            hub.name = client::origin(&hub.url)?;
        }
        if hub.name.contains(&entry.key) || hub.url.contains(&entry.key) {
            return Err("Remove the management key from the name or address.");
        }
        hub.use_for_chats = enabled.unwrap_or(hub.use_for_chats);
        if hub.use_for_chats {
            chats::check_url(&hub.url)?;
        }
        self.read(entry).await.map_err(|e| match e {
            "unreachable" if entry.snapshot.use_for_chats => "The hub is unreachable.",
            _ => e,
        })?;
        self.configure_chat(entry, key).await
    }

    async fn read(&self, entry: &mut Stored) -> Result<()> {
        entry.checked_at = now_ms();
        let snapshot = tokio::time::timeout(DEADLINE, client::read(&self.client, entry))
            .await
            .map_err(|_| "unreachable")??;
        entry.snapshot = snapshot;
        Ok(())
    }

    // Serialize mutations per hub, never hold the registry lock across HTTP.
    async fn acquire(&self, id: &str) -> Result<(Stored, tokio::sync::OwnedMutexGuard<()>)> {
        let gate = self
            .entries
            .lock()
            .await
            .iter()
            .find(|e| e.snapshot.id == id)
            .ok_or(MISSING)?
            .gate
            .clone();
        let guard = gate.lock_owned().await;
        let entry = self
            .entries
            .lock()
            .await
            .iter()
            .find(|e| e.snapshot.id == id)
            .ok_or(MISSING)?
            .clone();
        Ok((entry, guard))
    }

    async fn commit(
        self: &Arc<Self>,
        change: impl FnOnce(&mut Vec<Stored>) + Send + 'static,
    ) -> Result<()> {
        let hubs = self.clone();
        tokio::task::spawn_blocking(move || {
            let mut entries = hubs.entries.blocking_lock();
            let mut next = entries.clone();
            change(&mut next);
            let bytes = serde_json::to_vec(&next).map_err(|_| STORAGE)?;
            write_file_atomic(&hubs.path, &bytes, true).map_err(|_| STORAGE)?;
            *entries = next;
            Ok(())
        })
        .await
        .map_err(|_| STORAGE)?
    }

    async fn replace(self: &Arc<Self>, entry: Stored) -> Result<UsageHub> {
        let snapshot = entry.snapshot.clone();
        self.commit(move |entries| {
            if let Some(old) = entries
                .iter_mut()
                .find(|e| e.snapshot.id == entry.snapshot.id)
            {
                // Selection can change while HTTP is in flight.
                let mut entry = entry;
                if let (Some(next), Some(previous)) = (&mut entry.chat, &old.chat) {
                    next.active.clone_from(&previous.active);
                }
                *old = entry;
            }
        })
        .await?;
        Ok(snapshot)
    }

    async fn refresh(self: &Arc<Self>, force: bool) {
        let gap = if force { FORCE_MS } else { AUTO_MS };
        let due = |e: &Stored| !(0..gap).contains(&(now_ms().saturating_sub(e.checked_at)));
        let ids: Vec<_> = self
            .entries
            .lock()
            .await
            .iter()
            .filter(|e| due(e))
            .map(|e| e.snapshot.id.clone())
            .collect();
        join_all(ids.into_iter().map(|id| async move {
            let Ok((mut entry, _guard)) = self.acquire(&id).await else {
                return;
            };
            if !due(&entry) {
                return;
            }
            if let Err(error) = self.read(&mut entry).await {
                entry.snapshot.state = "failed".into();
                entry.snapshot.error = Some(error.into());
            }
            if self.replace(entry).await.is_err() {
                tracing::warn!("Could not persist usage hub refresh");
            }
        }))
        .await;
    }

    async fn watch(self: &Arc<Self>) {
        if self.entries.lock().await.is_empty()
            || self.active.lock().await.replace(Instant::now()).is_some()
        {
            return;
        }
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(hubs) = weak.upgrade() {
                let mut active = hubs.active.lock().await;
                if active.is_none_or(|last| last.elapsed() >= IDLE) {
                    *active = None;
                    return;
                }
                drop(active);
                hubs.refresh(false).await;
                drop(hubs);
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        });
    }
}
