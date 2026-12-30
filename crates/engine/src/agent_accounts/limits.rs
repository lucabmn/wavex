use super::{AgentAccounts, AgentAccountsConfig, lock, now_ms, usage_hubs, write_file_atomic};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::watch;
use wavex_proto::{AccountPolicy, AgentAccount, ChatLimit, HarnessId, LimitState, NextAccount, OnLimit};

const UNKNOWN_RESET_MS: i64 = 5 * 60_000;
const FILE: &str = "limits.json";
const STORAGE: &str = "Could not save account and limit settings.";
pub(crate) const CHANGED: &str = "This chat has already moved on.";

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Pending {
    pub view: ChatLimit,
    pub message: String,
    pub model: Option<String>,
    pub token: String,
    #[serde(default)]
    pub tried: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Block {
    since: i64,
    reset: Option<i64>,
}

impl Block {
    fn until(&self) -> i64 {
        self.reset.unwrap_or_else(|| self.since.saturating_add(UNKNOWN_RESET_MS))
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Data {
    policies: Vec<AccountPolicy>,
    blocked: HashMap<HarnessId, HashMap<String, Block>>,
    pending: HashMap<String, Pending>,
}

#[derive(Default)]
pub(super) struct Store {
    data: Mutex<Data>,
    watches: Mutex<HashMap<String, watch::Sender<Option<ChatLimit>>>>,
}

impl Store {
    pub(super) fn load(config: &AgentAccountsConfig) -> Self {
        let mut data: Data = std::fs::read(config.root_dir().join(FILE)).ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        data.pending.retain(|_, p| p.view.state != LimitState::Switched || !p.tried.is_empty());
        Self { data: Mutex::new(data), ..Self::default() }
    }
}

fn label(row: &AgentAccount) -> String {
    row.display_name.clone().or_else(|| row.email.clone()).unwrap_or_else(|| row.id.clone())
}

fn exhausted(row: &AgentAccount, now: i64) -> Option<Option<i64>> {
    let mut windows = row.usage_windows.iter()
        .filter(|w| w.used_fraction >= 1.0)
        .map(|w| w.resets_at.map(|t| t.timestamp_millis()))
        .filter(|at| at.is_none_or(|t| t > now)).peekable();
    windows.peek()?;
    Some(windows.flatten().max())
}

fn ordered(rows: &mut [AgentAccount], order: &[String]) {
    // The account list already has saved order, including unlisted connections.
    rows.sort_by_key(|row| order.iter().position(|id| id == &row.id).unwrap_or(usize::MAX));
}

pub(crate) struct Accounts(std::sync::Weak<super::Inner>);

impl Accounts {
    pub(crate) fn upgrade(&self) -> Option<AgentAccounts> {
        self.0.upgrade().map(|inner| AgentAccounts { inner })
    }
}

impl AgentAccounts {
    pub(crate) fn weak_accounts(&self) -> Accounts {
        Accounts(std::sync::Arc::downgrade(&self.inner))
    }

    fn change_limits<T>(&self, chat: Option<&str>, update: impl FnOnce(&mut Data) -> Result<T, String>) -> Result<T, String> {
        let store = &self.inner.limits;
        let mut current = lock(&store.data);
        let mut next = current.clone();
        let result = update(&mut next)?;
        let file = self.inner.config.private_root().map_err(|_| STORAGE)?.join(FILE);
        let bytes = serde_json::to_vec(&next).map_err(|_| STORAGE)?;
        write_file_atomic(&file, &bytes, true).map_err(|_| STORAGE)?;
        *current = next;
        if let Some(chat) = chat {
            let mut watches = lock(&store.watches);
            watches.retain(|_, tx| tx.receiver_count() > 0);
            if let Some(tx) = watches.get(chat) {
                tx.send_replace(current.pending.get(chat).map(|p| p.view.clone()));
            }
        }
        Ok(result)
    }

    pub(crate) fn policies(&self) -> Vec<AccountPolicy> {
        lock(&self.inner.limits.data).policies.clone()
    }

    pub(crate) fn set_policy(
        &self, harness: HarnessId, order: Option<Vec<String>>, on_limit: Option<OnLimit>,
    ) -> Result<AccountPolicy, String> {
        self.change_limits(None, |data| {
            let at = data.policies.iter().position(|p| p.harness == harness).unwrap_or_else(|| {
                data.policies.push(AccountPolicy { harness, order: vec![], on_limit: OnLimit::Ask });
                data.policies.len() - 1
            });
            let policy = &mut data.policies[at];
            if let Some(order) = order {
                policy.order.clear();
                for id in order {
                    if !id.trim().is_empty() && !policy.order.contains(&id) {
                        policy.order.push(id);
                    }
                }
            }
            if let Some(action) = on_limit {
                policy.on_limit = action;
            }
            Ok(policy.clone())
        })
    }

    pub(crate) fn watch_limit(&self, chat: &str) -> watch::Receiver<Option<ChatLimit>> {
        let store = &self.inner.limits;
        let data = lock(&store.data);
        lock(&store.watches).entry(chat.to_owned()).or_insert_with(|| {
            watch::channel(data.pending.get(chat).map(|p| p.view.clone())).0
        }).subscribe()
    }

    pub(crate) fn limit(&self, chat: &str) -> Option<Pending> {
        lock(&self.inner.limits.data).pending.get(chat).cloned()
    }

    pub(crate) fn wake_due(&self, now: i64) -> Vec<Pending> {
        lock(&self.inner.limits.data).pending.values().filter(|p| {
            p.view.state == LimitState::Waiting && p.view.wait_until.is_some_and(|t| t <= now)
        }).cloned().collect()
    }

    pub(crate) fn hold_after_rewind(&self, chat: &str) -> Result<(),String> {
        if self.limit(chat).is_none() { return Ok(()) }
        self.change_limits(Some(chat), |data| {
            if let Some(row) = data.pending.get_mut(chat) {
                row.token = super::new_id();
                row.message.clear();
                row.view.state = LimitState::Asking;
                row.view.wait_until = None;
            }
            Ok(())
        })
    }

    pub(crate) fn cancel_limit(&self, chat: &str) {
        if self.forget_limit(chat).is_err() {
            tracing::warn!("Could not clear the pending chat limit");
        }
    }

    pub(crate) fn forget_limit(&self, chat: &str) -> Result<(), String> {
        if self.limit(chat).is_none() { return Ok(()) }
        self.change_limits(Some(chat), |data| {
            data.pending.remove(chat);
            Ok(())
        })
    }

    pub(crate) fn transition(&self, pending: &Pending, state: LimitState, next: Option<NextAccount>) -> Result<(), String> {
        let chat = &pending.view.chat_id;
        self.change_limits(Some(chat), |data| {
            let row = data.pending.get_mut(chat).filter(|p| p.token == pending.token).ok_or(CHANGED)?;
            row.token = super::new_id();
            row.view.state = state;
            row.view.next = next;
            row.view.wait_until = match state {
                LimitState::Waiting => Some(row.view.resets_at.ok_or("The reset time is unknown.")?.saturating_add(5_000)),
                _ => None,
            };
            Ok(())
        })
    }

    pub(crate) fn blocked(&self, harness: HarnessId, account: &str) -> Option<Option<i64>> {
        lock(&self.inner.limits.data).blocked.get(&harness)?.get(account)
            .filter(|b| b.until() > now_ms()).map(|b| b.reset)
    }

    pub(crate) fn limit_success(&self, chat: &str, harness: HarnessId, account: &str) {
        let switched = |p: &Pending| p.view.state == LimitState::Switched && p.view.harness == harness
            && p.view.next.as_ref().is_some_and(|next| next.account_id == account);
        if self.blocked(harness, account).is_none() && !self.limit(chat).as_ref().is_some_and(switched) {
            return;
        }
        let result = self.change_limits(None, |data| {
            if let Some(map) = data.blocked.get_mut(&harness) {
                map.remove(account);
            }
            if let Some(p) = data.pending.get_mut(chat).filter(|p| switched(p)) {
                p.tried.clear();
            }
            Ok(())
        });
        if result.is_err() {
            tracing::warn!("Could not clear the account limit after a successful turn");
        }
    }

    pub(super) fn reconcile_limits(&self, rows: &[AgentAccount]) {
        let recovered = |data: &Data, row: &AgentAccount| {
            data.blocked.get(&row.harness).and_then(|b| b.get(&row.id)).is_some_and(|b| {
                b.reset.is_none() && row.usage_error.is_none()
                    && (usage_hubs::is_hub(&row.id) || !row.usage_windows.is_empty())
                    && row.usage_fetched_at.is_some_and(|at| at > b.since)
                    && exhausted(row, now_ms()).is_none()
            })
        };
        let changed = {
            let data = lock(&self.inner.limits.data);
            rows.iter().any(|row| recovered(&data, row))
        };
        if changed {
            let _ = self.change_limits(None, |data| {
                for row in rows {
                    if recovered(data, row) && let Some(map) = data.blocked.get_mut(&row.harness) {
                        map.remove(&row.id);
                    }
                }
                Ok(())
            });
        }
    }

    pub(crate) fn policy(&self, harness: HarnessId) -> Option<AccountPolicy> {
        self.policies().into_iter().find(|p| p.harness == harness)
    }

    pub(crate) async fn active_id(&self, harness: HarnessId, chat: &str) -> Option<String> {
        if let Some(id) = self.pin_reader()(harness, chat) {
            return Some(id);
        }
        if let Some(id) = self.active_hub_id(harness).await {
            return Some(id);
        }
        if self.watch_snapshots().borrow().is_none()
            && lock(&self.inner.limits.data).blocked.get(&harness).is_some_and(|b| !b.is_empty())
        {
            let _ = self.list(false).await;
        }
        self.watch_snapshots().borrow().as_ref()?.accounts.iter()
            .find(|a| a.harness == harness && a.active && !usage_hubs::is_hub(&a.id)).map(|a| a.id.clone())
    }

    async fn connections(&self, harness: HarnessId) -> Vec<AgentAccount> {
        let snapshot = self.watch_snapshots().borrow().clone();
        let mut rows = match snapshot {
            Some(snapshot) => snapshot.accounts,
            None => self.list(false).await.unwrap_or_default().accounts,
        };
        rows.retain(|r| r.harness == harness && !usage_hubs::is_hub(&r.id));
        self.append_hubs(&mut rows).await;
        rows.retain(|r| r.harness == harness);
        self.reconcile_limits(&rows);
        if let Some(policy) = self.policy(harness) {
            ordered(&mut rows, &policy.order);
        }
        rows
    }

    fn deprioritized(&self, row: &AgentAccount, now: i64) -> bool {
        if let Some(block) = lock(&self.inner.limits.data).blocked.get(&row.harness).and_then(|b| b.get(&row.id)) {
            if block.until() > now {
                return true;
            }
            if row.usage_fetched_at.is_none_or(|at| at <= block.until()) {
                return false;
            }
        }
        match exhausted(row, now) {
            Some(None) => row.usage_fetched_at.is_some_and(|at| now.saturating_sub(at) < UNKNOWN_RESET_MS),
            Some(Some(_)) => true,
            None => false,
        }
    }

    pub(crate) async fn candidate(
        &self, harness: HarnessId, model: Option<&str>, tried: &[String], selected: Option<&str>,
    ) -> Option<NextAccount> {
        let mut rows = self.connections(harness).await;
        rows.retain(|row| row.switchable && match selected {
            Some(id) => row.id == id,
            None => !tried.contains(&row.id),
        });
        // Only attempts on this message exclude a connection. A provider may
        // accept a new request even while its last reading still shows full.
        let now = now_ms();
        rows.sort_by_cached_key(|row| self.deprioritized(row, now));
        for row in rows {
            if let Some(model) = self.model_for_account(harness, &row.id, model).await {
                return Some(NextAccount { label: label(&row), account_id: row.id, model });
            }
        }
        None
    }

    pub(crate) async fn record_limit(
        &self, chat: &str, harness: HarnessId, account: Option<String>,
        model: Option<String>, message: String, unsent: bool, reset: Option<i64>,
    ) -> Result<Pending, String> {
        let rows = self.connections(harness).await;
        let row = rows.iter().find(|a| account.as_ref().map_or(a.active, |id| id == &a.id));
        let account_id = account.or_else(|| row.map(|a| a.id.clone())).unwrap_or_else(|| "live".into());
        let model = match model {
            Some(id) => Some(id),
            None => self.model_for_account(harness, &account_id, None).await,
        };
        let resets_at = reset.filter(|t| *t > now_ms())
            .or_else(|| row.and_then(|a| exhausted(a, now_ms()).flatten()));
        let mut tried = self.limit(chat)
            .filter(|p| p.message == message && p.view.harness == harness)
            .map(|p| p.tried).unwrap_or_default();
        if !tried.contains(&account_id) {
            tried.push(account_id.clone());
        }
        let mut pending = Pending {
            view: ChatLimit {
                chat_id: chat.to_owned(), harness, account_id: account_id.clone(),
                account_label: row.map(label).unwrap_or_else(|| harness.as_str().to_owned()),
                resets_at, next: None, state: LimitState::Asking, wait_until: None, unsent,
            },
            message, model, token: super::new_id(), tried,
        };
        self.change_limits(None, |data| {
            let blocked = data.blocked.entry(harness).or_default();
            let since = now_ms();
            blocked.retain(|_, b| b.until() > since);
            blocked.insert(account_id.clone(), Block { since, reset: resets_at });
            Ok(())
        })?;
        pending.view.next = self.candidate(harness, pending.model.as_deref(), &pending.tried, None).await;
        Ok(pending)
    }

    pub(crate) fn publish_limit(&self, pending: &Pending) -> Result<(), String> {
        let chat = &pending.view.chat_id;
        self.change_limits(Some(chat), |data| {
            data.pending.insert(chat.clone(), pending.clone());
            Ok(())
        })
    }
}

#[tokio::test]
async fn an_undated_limit_affects_order_for_only_five_minutes() {
    let dir = tempfile::tempdir().unwrap();
    let accounts = AgentAccounts::new(AgentAccountsConfig::isolated(dir.path()));
    let mut snapshot = wavex_proto::AgentAccountsSnapshot::default();
    let h = HarnessId::ClaudeCode;
    for id in ["first", "second"] {
        snapshot.accounts.push(serde_json::from_value(serde_json::json!({
            "id":id, "harness":"claude-code", "active":false, "switchable":true, "usageError":"unavailable"
        })).unwrap());
    }
    accounts.published(Ok(snapshot)).unwrap();
    accounts.record_limit("chat", h, Some("first".into()), None, "message".into(), true, None).await.unwrap();
    assert_eq!(accounts.candidate(h, None, &[], None).await.unwrap().account_id, "second");
    accounts.change_limits(None, |data| {
        data.blocked.get_mut(&h).unwrap().get_mut("first").unwrap().since -= 300_000;
        Ok(())
    }).unwrap();
    assert_eq!(accounts.blocked(h, "first"), None);
    assert_eq!(accounts.candidate(h, None, &[], None).await.unwrap().account_id, "first");
}
