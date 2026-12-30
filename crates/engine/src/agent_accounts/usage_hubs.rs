//! Device-local CLIProxyAPI subscriptions and optional chat credentials.
mod chats;
pub(crate) use chats::{check_target, is_hub};
mod client;
mod models;
pub(crate) mod tunnel;
pub(super) use tunnel::Ports;
pub(crate) use tunnel::hold_for_run;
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

// Only the snapshot may be returned over RPC. Store the key with the snapshot in one atomic
// private file so an interrupted URL edit cannot associate a key with a new host.
#[derive(Clone, Serialize, Deserialize)]
struct Stored {
    #[serde(skip)]
    tunnel: Option<Arc<tunnel::Tunnel>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_id: Option<String>,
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
    ports: Option<Ports>,
    adding: Mutex<()>,
    client: reqwest::Client,
    entries: Mutex<Vec<Stored>>,
    active: Mutex<Option<Instant>>,
}

pub(crate) async fn share(
    accounts: &AgentAccounts,
    id: &str,
    here: &str,
    send: impl AsyncFnOnce(Value) -> std::result::Result<RpcReply, RpcError>,
) -> std::result::Result<RpcReply, RpcError> {
    let failed = |e: &str| RpcError::Failed(e.into());
    let hubs = hubs(accounts).await.map_err(failed)?;
    let (entry, guard) = hubs.acquire(id).await.map_err(failed)?;
    drop(guard);
    if entry.snapshot.via_device_id.is_some() {
        return Err(failed("Share the hub from the computer that runs it."));
    }
    tunnel::address(&entry.snapshot.url).map_err(failed)?;
    let key = entry.chat.as_ref().map(|c| &c.key).filter(|k| !k.is_empty());
    let payload = json!({
        "name":entry.snapshot.name, "url":entry.snapshot.url,
        "managementKey":entry.key, "clientKey":key,
        "useForChats":entry.snapshot.use_for_chats,
        "viaDeviceId":here, "sourceHubId":id,
    });
    let bad_reply = || failed("Could not share the hub. Check the connection on both computers.");
    let Ok(RpcReply::Value(reply)) = send(payload).await else { return Err(bad_reply()) };
    let snapshot: UsageHub = params(reply).map_err(|_| bad_reply())?;
    if snapshot.via_device_id.as_deref() != Some(here)
        || client::echoes(&json!(snapshot), &entry.key)
        || key.is_some_and(|k| client::echoes(&json!(snapshot), k))
    {
        return Err(bad_reply());
    }
    RpcReply::value(&snapshot)
}

pub(crate) async fn handle(
    accounts: &AgentAccounts,
    method: &str,
    params: Value,
) -> std::result::Result<RpcReply, RpcError> {
    let hubs = hubs(accounts).await.map_err(|e| RpcError::Failed(e.into()))?;
    let disabling = method == methods::REMOVE_USAGE_HUB
        || (method == methods::UPDATE_USAGE_HUB && params["useForChats"] == false);
    let mut restore = vec![];
    if disabling {
        let entries = hubs.entries.lock().await;
        if let Some(chat) = entries.iter().find(|e| params["id"] == e.snapshot.id)
            .and_then(|e| e.chat.as_ref())
        {
            restore.clone_from(&chat.active);
        }
    }
    let result = hubs.dispatch(method, params).await
        .map_err(|error| RpcError::Failed(error.into()))?;
    // The CLI's login may have disappeared while the hub was active.
    if !restore.is_empty() && let Ok(snapshot) = accounts.list(false).await {
        for harness in restore {
            if snapshot.accounts.iter().any(|a| a.harness == harness && a.active) {
                continue;
            }
            for row in snapshot.accounts.iter().filter(|a| {
                a.harness == harness && a.switchable && !is_hub(&a.id)
            }) {
                if accounts.activate(harness, &row.id).await.is_ok() {
                    break;
                }
            }
        }
    }
    Ok(result)
}

async fn hubs(accounts: &AgentAccounts) -> Result<&Arc<Hubs>> {
    accounts
        .inner
        .hubs
        .get_or_try_init(|| async {
            let config = accounts.inner.config.clone();
            let ports = accounts.inner.hub_ports.get().cloned();
            tokio::task::spawn_blocking(move || {
                let path = config
                    .private_root()
                    .map_err(|_| STORAGE)?
                    .join("usage-hubs.json");
                Hubs::with_ports(path, ports)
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
    #[cfg(test)]
    fn open(path: PathBuf) -> Result<Arc<Self>> {
        Self::with_ports(path, None)
    }

    fn with_ports(path: PathBuf, ports: Option<Ports>) -> Result<Arc<Self>> {
        let mut entries: Vec<Stored> = match std::fs::read(&path) {
            Ok(raw) => serde_json::from_slice(&raw).map_err(|_| STORAGE)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(_) => return Err(STORAGE),
        };
        for entry in &mut entries {
            if let Some(error) = &mut entry.snapshot.chat_error {
                *error = chats::code(error).into();
            }
            if let Some(chat) = &mut entry.chat {
                for harness in &chat.active {
                    chat.order.entry(*harness).or_insert(1);
                }
                if entry.snapshot.chat_error.is_none() && entry.snapshot.chat_harnesses.is_empty() {
                    entry.snapshot.chat_harnesses = chat.models.ids.iter()
                        .map(|id| models::family(id)).fold(Vec::new(), |mut list, h| {
                            if !list.contains(&h) { list.push(h); }
                            list
                        });
                }
            }
        }
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(DEADLINE)
            .build()
            .map_err(|_| "unreachable")?;
        let hubs = Arc::new(Self {
            path,
            ports,
            adding: Mutex::new(()),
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
                let _adding = self.adding.lock().await;
                let source_id = data["sourceHubId"].as_str().map(str::to_owned);
                let p: AddUsageHubParams = params(data)?;
                let url = client::normalize(&p.url).map_err(|_| "unsupported")?;
                let existing = if let Some(device) = &p.via_device_id {
                    tunnel::address(&url)?;
                    self.entries.lock().await.iter().find(|e| {
                        e.snapshot.via_device_id.as_ref() == Some(device)
                            && (e.snapshot.url == url || (source_id.is_some() && e.source_id == source_id))
                    }).map(|e| e.snapshot.id.clone())
                } else {
                    None
                };
                let previous = match &existing {
                    Some(id) => Some(self.acquire(id).await?),
                    None => None,
                };
                let mut entry = Stored {
                    source_id,
                    tunnel: None,
                    chat: None,
                    key: p.management_key.trim().to_owned(),
                    snapshot: UsageHub {
                        use_for_chats: false,
                        chat_error: None,
                        chat_harnesses: vec![],
                        via_device_id: p.via_device_id,
                        id: existing.unwrap_or_else(new_id),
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
                if let Some((old, _)) = &previous {
                    entry.gate = old.gate.clone();
                    if old.snapshot.url == entry.snapshot.url {
                        entry.tunnel.clone_from(&old.tunnel);
                    }
                }
                self.validate(&mut entry, p.use_for_chats, p.client_key).await?;
                let hub = self.replace(entry).await?;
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
                    entry.snapshot.url = client::normalize(url).map_err(|_| "unsupported")?;
                    if entry.snapshot.via_device_id.is_some() {
                        tunnel::address(&entry.snapshot.url)?;
                    }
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
                    entry.tunnel = None;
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
                    entry.snapshot.chat_harnesses.clear();
                    entry.snapshot.chat_error = None;
                } else {
                    self.validate(&mut entry, p.use_for_chats, p.client_key)
                        .await?;
                }
                self.replace(entry).await?
            }
            methods::REMOVE_USAGE_HUB => {
                let p: RemoveUsageHubParams = params(data)?;
                let (_, _guard) = self.acquire(&p.id).await?;
                self.commit(move |entries| chats::remove(entries, &p.id))
                    .await?;
                return Ok(RpcReply::Value(json!({})));
            }
            methods::USE_USAGE_HUB_RESET => {
                let p: UseUsageHubResetParams = params(data)?;
                let (mut entry, _guard) = self.acquire(&p.hub_id).await?;
                entry.connect(self)?;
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
        if key.as_deref().map(str::trim).into_iter()
            .chain(entry.chat.as_ref().map(|c| c.key.as_str()))
            .any(|k| !k.is_empty() && (hub.name.contains(k) || hub.url.contains(k)))
        {
            return Err("Remove the client key from the name or address.");
        }
        hub.use_for_chats = enabled.unwrap_or(hub.use_for_chats);
        if let Some(device) = &hub.via_device_id
            && (device.contains(&entry.key) || device.is_empty())
        {
            return Err("unsupported");
        }
        self.read(entry).await?;
        self.configure_chat(entry, key).await
    }

    async fn read(&self, entry: &mut Stored) -> Result<()> {
        entry.checked_at = now_ms();
        entry.connect(self).map_err(|error| entry.failure(error))?;
        let snapshot = tokio::time::timeout(DEADLINE, client::read(&self.client, entry))
            .await
            .unwrap_or(Err("unreachable"))
            .map_err(|error| entry.failure(error))?;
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
        if client::echoes(&json!(snapshot), &entry.key)
            || entry.chat.as_ref().is_some_and(|chat| {
                !chat.key.is_empty() && client::echoes(&json!(snapshot), &chat.key)
            })
        {
            return Err("The hub returned private credentials.");
        }
        self.commit(move |entries| chats::upsert(entries, entry)).await?;
        Ok(snapshot)
    }

    async fn refresh(self: &Arc<Self>, force: bool) {
        let gap = if force { FORCE_MS } else { AUTO_MS };
        let due = |e: &Stored| {
            (force && e.snapshot.chat_error.is_some())
                || !(0..gap).contains(&(now_ms().saturating_sub(e.checked_at)))
        };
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
                if entry.snapshot.via_device_id.is_some() && entry.snapshot.use_for_chats {
                    entry.snapshot.chat_error = Some(chats::code(error).into());
                    entry.snapshot.chat_harnesses.clear();
                }
            } else if entry.snapshot.use_for_chats {
                if self.configure_chat(&mut entry, None).await.is_err() {
                    return;
                }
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
