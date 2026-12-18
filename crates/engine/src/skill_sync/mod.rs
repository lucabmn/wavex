//! Personal skills. The registry carries version pointers only. Reconcile one key
//! at a time so memory is bounded by a pack, even on a large first sync.
mod disk;
mod index;
mod links;
mod pack;
#[cfg(test)]
mod tests;
use crate::{EngineProfile, WorkspaceHost, now_ms};
use index::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{Mutex, Notify, watch};
use tokio_util::sync::CancellationToken;
use wavex_rpc::{Caller, RpcError};

const KEEP: i64 = 30 * 86400 * 1000;

pub(crate) struct Skills {
    workspace: WorkspaceHost,
    user: String,
    reason: Option<&'static str>,
    home: PathBuf,
    roots: disk::Roots,
    dir: PathBuf,
    state: Mutex<State>,
    status: watch::Sender<Value>,
    http: reqwest::Client,
    pub stop: CancellationToken,
}

fn fail(s: &str) -> RpcError {
    RpcError::Failed(s.into())
}
fn personal(id: &str) -> bool {
    !wavex_proto::is_cloud_device(id, "")
        && !wavex_proto::is_enrolled_computer(id)
        && !wavex_proto::is_sandbox_device(id)
}
fn unavailable(profile: &EngineProfile, ws: &WorkspaceHost) -> Option<&'static str> {
    let id = ws.device_id();
    if wavex_proto::team::is_team_owner(profile.user_id()) || wavex_proto::is_enrolled_computer(id)
    {
        Some("team")
    } else if !personal(id)
        || crate::runner::session_machine()
        || crate::runner::is_cloud_platform()
    {
        Some("cloud")
    } else if profile.scope() == wavex_proto::WorkspaceScope::Local {
        Some("local")
    } else if ws.edge().is_none()
        || !crate::team_member::eligible(id, profile.org_id(), profile.user_id())
    {
        Some("signedOut")
    } else {
        None
    }
}

impl Skills {
    pub fn start(profile: &EngineProfile, workspace: WorkspaceHost) -> Arc<Self> {
        let reason = unavailable(profile, &workspace);
        let dir = profile.store_root().join("skill-sync");
        let home = crate::repos::session_home_dir().unwrap_or_default();
        let roots = wavex_harness::personal_skill_roots(&home)
            .into_iter()
            .map(|(k, p)| (k.to_owned(), p))
            .collect();
        let state: State = match fs::read(dir.join("state.json")) {
            Ok(data) => serde_json::from_slice(&data).unwrap_or_else(|_| State {
                disabled: true,
                ..Default::default()
            }),
            Err(e) => State {
                disabled: e.kind() != std::io::ErrorKind::NotFound,
                ..Default::default()
            },
        };
        let status = watch::Sender::new(
            json!({"enabled":!state.disabled,"available":reason.is_none(),"reason":reason,
            "lastSyncAt":state.last,"pending":0,"skills":[],"removed":[]}),
        );
        let this = Arc::new(Self {
            workspace,
            user: profile.user_id().into(),
            reason,
            home,
            roots,
            dir,
            state: Mutex::new(state),
            status,
            http: reqwest::Client::new(),
            stop: CancellationToken::new(),
        });
        if reason.is_none() {
            let weak = Arc::downgrade(&this);
            let stop = this.stop.clone();
            let mut rows = this.workspace.watch_skills();
            let wake = Arc::new(Notify::new());
            tokio::spawn(async move {
                let mut watches = BTreeMap::new();
                loop {
                    {
                        let Some(sync) = weak.upgrade() else { break };
                        for (root_id, path) in &sync.roots {
                            if path.is_dir() && disk::safe_root(path) {
                                watches.entry(path.clone()).or_insert_with(|| {
                                    let wake = wake.clone();
                                    let root_id = root_id.clone();
                                    let watched =
                                        fs::canonicalize(path).unwrap_or_else(|_| path.clone());
                                    crate::fs_watch::FsWatchHub::global().watch(
                                        path,
                                        notify::RecursiveMode::Recursive,
                                        move |event| {
                                            if !event.kind.is_access()
                                                && disk::relevant(&root_id, &watched, &event.paths)
                                            {
                                                wake.notify_one();
                                            }
                                        },
                                    )
                                });
                            } else {
                                watches.remove(path);
                            }
                        }
                        let mut state = sync.state.lock().await;
                        if let Err(e) = sync.pass(&mut state, None).await {
                            tracing::warn!(error=%e,"skill sync failed");
                        }
                    }
                    tokio::select! {
                        _=stop.cancelled()=>break,
                        _=wake.notified()=>{},
                        result=rows.changed()=>if result.is_err(){break},
                        _=tokio::time::sleep(Duration::from_secs(90))=>{},
                    }
                    tokio::time::sleep(Duration::from_millis(650)).await;
                    if stop.is_cancelled() {
                        break;
                    }
                }
            });
        }
        this
    }

    pub fn authorize(&self, p: &Value) -> Result<(), RpcError> {
        let target = p
            .get("targetDeviceId")
            .and_then(Value::as_str)
            .unwrap_or(self.workspace.device_id());
        let allowed = match wavex_rpc::caller() {
            Caller::Local => {
                target == self.workspace.device_id() || (self.reason.is_none() && personal(target))
            }
            Caller::Peer {
                user: Some(user),
                device,
                runner: false,
            } => {
                self.reason.is_none()
                    && user == self.user
                    && device.as_deref().is_none_or(personal)
                    && target == self.workspace.device_id()
            }
            _ => false,
        };
        if allowed {
            Ok(())
        } else {
            Err(fail("Only your personal devices can manage skills."))
        }
    }

    fn key<'a>(&self, s: &'a str) -> Option<(&'a str, &'a str)> {
        disk::key(&self.roots, s)
    }

    fn entries(&self) -> BTreeMap<String, Entry> {
        self.workspace
            .request_transaction(|doc| doc.skill_entries())
            .into_iter()
            .filter_map(|(id, v)| {
                let mut e: Entry = serde_json::from_value(v).ok()?;
                self.key(&e.key)?;
                if id != row_id(&e.key) || !e.valid() {
                    return None;
                }
                e.remember(None);
                Some((e.key.clone(), e))
            })
            .collect()
    }

    fn device(&self, id: &str) -> Value {
        let name = self
            .workspace
            .read_devices()
            .unwrap_or_default()
            .into_iter()
            .find(|d| d.id == id)
            .map(|d| d.name);
        json!({"id":id,"name":name.as_deref().unwrap_or(id)})
    }

    fn save(&self, state: &State) -> Result<(), RpcError> {
        crate::runner::write_private_atomic(
            &self.dir.join("state.json"),
            &serde_json::to_vec(state).unwrap(),
        )
        .map_err(|_| fail("Could not save skill sync settings."))
    }

    pub async fn call(&self, p: Value) -> Result<Value, RpcError> {
        let action = p["action"]
            .as_str()
            .ok_or_else(|| fail("Choose a skill sync action."))?;
        let status = || self.status.borrow().clone();
        if action == "status" {
            return Ok(status());
        }
        if self.reason.is_some() {
            return Err(fail("Skill sync is unavailable on this device."));
        }
        let key = || {
            p["key"]
                .as_str()
                .filter(|s| self.key(s).is_some())
                .ok_or_else(|| fail("Choose a valid skill."))
        };
        let flag = |name: &str| {
            p[name]
                .as_bool()
                .ok_or_else(|| fail("Choose whether to enable this setting."))
        };
        if action == "versions" {
            let entries = self.entries();
            let e = entries.get(key()?);
            let versions: Vec<_> = e.into_iter().flat_map(Entry::all).map(|v| json!({
                "id":v.id,"savedAt":v.saved_at,"savedOn":self.device(&v.device),"size":v.size,"files":v.files,
                "current":e.and_then(Entry::id)==Some(&v.id)
            })).collect();
            return Ok(json!({"versions":versions}));
        }
        let mut state = self.state.lock().await;
        let mut restore = None;
        match action {
            "syncNow" => {}
            "setEnabled" => state.disabled = !flag("enabled")?,
            "setLocalOnly" => {
                if flag("localOnly")? {
                    state.local.insert(key()?.into());
                } else {
                    state.local.remove(key()?);
                }
            }
            "restore" => {
                let k = key()?;
                if state.disabled || state.local.contains(k) {
                    return Err(fail("Enable sync for this skill before restoring it."));
                }
                let id = p["version"]
                    .as_str()
                    .ok_or_else(|| fail("Choose a version to restore."))?;
                restore = Some((k, id));
            }
            _ => return Err(fail("Unknown skill sync action.")),
        }
        self.save(&state)?;
        self.pass(&mut state, restore).await?;
        Ok(status())
    }

    async fn transfer(&self, id: &str, body: Option<Vec<u8>>) -> anyhow::Result<Vec<u8>> {
        let edge = self.workspace.edge().unwrap();
        let token = edge
            .token
            .token()
            .await
            .map_err(|_| anyhow::anyhow!("offline"))?;
        let url = format!("{}/skills/blobs/{id}", edge.url.trim_end_matches('/'));
        let get = body.is_none();
        let req = match body {
            Some(data) => self.http.put(url).body(data),
            None => self.http.get(url),
        };
        let mut response = req
            .header("x-wavex-skill-owner", self.user.as_str())
            .bearer_auth(token)
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("offline"))?;
        anyhow::ensure!(response.status().as_u16() != 507, "quota");
        anyhow::ensure!(
            response.status().is_success(),
            "Skill transfer failed (HTTP {}).",
            response.status()
        );
        let mut data = vec![];
        if get {
            while let Some(chunk) = response.chunk().await? {
                anyhow::ensure!(
                    data.len() + chunk.len() <= pack::MAX_PACK,
                    "The downloaded skill is too large."
                );
                data.extend_from_slice(&chunk);
            }
            anyhow::ensure!(
                pack::hash(&data) == id,
                "The downloaded skill failed verification."
            );
        }
        Ok(data)
    }

    fn commit(&self, e: &Entry) -> anyhow::Result<()> {
        let value = serde_json::to_value(e)?;
        anyhow::ensure!(
            serde_json::to_vec(&value)?.len() < 15000,
            "The skill history is too large."
        );
        self.workspace
            .request_transaction(|doc| doc.put_skill(&row_id(&e.key), value))?;
        Ok(())
    }

    async fn pass(&self, state: &mut State, restore: Option<(&str, &str)>) -> Result<(), RpcError> {
        let roots = self.roots.clone();
        let trash = self.dir.join("trash");
        let (on_disk, mut dependencies) = tokio::task::spawn_blocking(move || {
            disk::prune(&trash);
            disk::keys(&roots)
        })
        .await
        .map_err(|_| fail("Could not scan skill folders."))?;
        let mut entries = self.entries();
        let mut keys = on_disk.clone();
        keys.extend(entries.keys().cloned());
        keys.extend(state.bases.keys().cloned());
        let online = self.workspace.registry_synced() && self.workspace.connected();
        if let Some(edge) = self.workspace.edge()
            && matches!(edge.bearer().await, Err(wavex_rpc::TokenError::SignedOut))
        {
            self.status.send_replace(
                json!({"enabled":!state.disabled,"available":false,"reason":"signedOut",
                "lastSyncAt":state.last,"pending":0,"skills":[],"removed":[]}),
            );
            return Ok(());
        }
        if let Some((key, id)) = restore {
            if !online {
                return Err(fail("Connect to restore this skill."));
            }
            if !entries
                .get(key)
                .is_some_and(|e| e.all().any(|v| v.id == id))
            {
                return Err(fail("This skill version is no longer available."));
            }
        }
        let mut rows = vec![];
        let mut removed = vec![];
        let mut pending = 0;
        let mut restore_failed = false;
        state.cache.retain(|k, _| on_disk.contains(k));
        for (key, e) in &entries {
            if let Some(target) = &e.target {
                dependencies.insert(key.clone(), target.clone());
            }
        }
        for key in links::ordered(keys, &dependencies) {
            if self.stop.is_cancelled() {
                return Err(fail("Skill sync stopped."));
            }
            let Some((root, name)) = self.key(&key) else {
                continue;
            };
            let dir = &self.roots[root];
            let path = dir.join(name);
            let short = dir
                .strip_prefix(&self.home)
                .map(|p| format!("~/{}", p.to_string_lossy().replace('\\', "/")))
                .unwrap_or_else(|_| dir.display().to_string());
            let mut row = json!({"key":key,"root":root,"name":name,"rootPath":short,"path":path,"size":0,"files":0,
                "changedAt":0,"changedOn":null,"versions":0,"detail":null,"message":null,"state":"waiting"});
            let mut entry = entries.remove(&key);
            let mut base = state.bases.get(&key).cloned().unwrap_or_default();
            let local_only = state.local.contains(&key);
            let request = restore.filter(|(k, _)| *k == key).map(|(_, id)| id);
            let p = path.clone();
            let modes = base.modes.clone();
            // A differently cased name or a Windows short name can address a
            // different key, including a hidden folder. Trust exact directory entries only.
            let listed = on_disk.contains(&key);
            let roots = self.roots.clone();
            let mut cached = state.cache.remove(&key);
            let inspected = tokio::task::spawn_blocking(move || {
                if !listed && fs::symlink_metadata(&p).is_ok() {
                    return Err("unreadable");
                }
                let local = disk::inspect(&roots, &p, &modes, &mut cached)?;
                let dangling =
                    if let Some(target) = local.as_ref().and_then(|v| v.target.as_deref()) {
                        cached = None;
                        links::resolve(&roots, &p, target)
                            .map_err(|_| "link")?
                            .is_none()
                    } else {
                        false
                    };
                Ok((local, cached, dangling))
            })
            .await
            .unwrap_or(Err("unreadable"));
            let mut dangling = false;
            let inspected = inspected.map(|(local, cached, missing)| {
                if let Some(cached) = cached {
                    state.cache.insert(key.clone(), cached);
                }
                dangling = missing;
                local
            });
            let missing_tool = !dir.parent().is_some_and(Path::is_dir)
                && !matches!(root, "agents" | "claude" | "codex");
            let mut present = true;
            if let Ok(local) = &inspected {
                present = local.is_some();
                if let Some(pack) = local {
                    row["size"] = json!(pack.size);
                    row["files"] = json!(pack.files);
                    row["changedAt"] = json!(pack.time);
                    row["changedOn"] = self.device(self.workspace.device_id());
                    base.missing_since = None;
                } else if base.id.is_some() && !missing_tool && !local_only {
                    base.missing_since.get_or_insert_with(now_ms);
                }
            }
            if local_only {
                row["state"] = json!("localOnly");
            } else if let Err(detail) = inspected {
                row["state"] = json!("skipped");
                row["detail"] = json!(detail);
            } else if dangling
                && inspected
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .is_some_and(|p| base.id.as_ref() != Some(&p.id))
            {
                row["state"] = json!("skipped");
                row["detail"] = json!("link");
            } else if dangling
                && request.is_none()
                && (entry.is_none() || entry.as_ref().and_then(Entry::id) == base.id.as_deref())
            {
                row["detail"] = json!("link");
            } else if missing_tool && entry.as_ref().and_then(Entry::id).is_some() {
                row["detail"] = json!("toolMissing");
            } else if !online {
                row["detail"] = json!("offline");
            } else if !state.disabled {
                let local = inspected.unwrap();
                let before = local.as_ref().map(|p| p.id.clone());
                let result = self
                    .reconcile(&key, &path, local, &mut base, &mut entry, request, &mut row)
                    .await;
                match result {
                    Ok(()) => {
                        present = base.id.is_some();
                        row["state"] = json!("synced");
                        if before != base.id {
                            state.cache.remove(&key);
                            row["size"] = json!(0);
                            row["files"] = json!(0);
                        }
                    }
                    Err(e) => {
                        let message = e.to_string();
                        match message.as_str() {
                            "link" => row["detail"] = json!("link"),
                            "offline" => row["detail"] = json!("offline"),
                            "quota" => {
                                row["state"] = json!("error");
                                row["detail"] = json!("quota");
                            }
                            _ => {
                                row["state"] = json!("error");
                                row["detail"] = json!("failed");
                                row["message"] = json!(message);
                            }
                        }
                    }
                }
            }
            if request.is_some() && row["state"] != "synced" {
                restore_failed = true;
            }
            if !local_only && !state.disabled {
                state.bases.insert(key.clone(), base);
            }
            if let Some(e) = entry {
                row["versions"] = json!(e.versions.len());
                if !present && e.current.is_none() {
                    if e.changed_at >= now_ms() - KEEP && !e.versions.is_empty() && !local_only {
                        removed.push(json!({"key":key,"root":root,"name":name,"removedAt":e.changed_at,"removedOn":self.device(&e.changed_on)}));
                    }
                    if row["state"] != "error" {
                        continue;
                    }
                }
                if !present || row["state"] == "synced" {
                    row["changedAt"] = json!(e.changed_at);
                    row["changedOn"] = self.device(&e.changed_on);
                    if let Some(v) = e.current {
                        row["size"] = json!(v.size);
                        row["files"] = json!(v.files);
                    }
                }
            } else if !present {
                continue;
            }
            if !state.disabled && (row["state"] == "waiting" || row["state"] == "error") {
                pending += 1;
            }
            rows.push(row);
        }
        if online && !state.disabled && pending == 0 {
            state.last = Some(now_ms());
        }
        self.save(state)?;
        self.status.send_replace(
            json!({"enabled":!state.disabled,"available":true,"reason":null,
            "lastSyncAt":state.last,"pending":pending,"skills":rows,"removed":removed}),
        );
        if restore_failed {
            return Err(fail("Could not restore this skill. Check its sync status."));
        }
        Ok(())
    }

    fn progress(&self, row: &Value, state: &str) {
        self.status.send_modify(|s| {
            let rows = s["skills"].as_array_mut().unwrap();
            let mut item = row.clone();
            item["state"] = json!(state);
            if let Some(old) = rows.iter_mut().find(|r| r["key"] == row["key"]) {
                *old = item;
            } else {
                rows.push(item);
            }
            s["pending"] = json!(s["pending"].as_u64().unwrap_or(0).max(1));
        });
    }

    async fn reconcile(
        &self,
        key: &str,
        path: &Path,
        local: Option<pack::Pack>,
        base: &mut Base,
        remote: &mut Option<Entry>,
        restore: Option<&str>,
        row: &mut Value,
    ) -> anyhow::Result<()> {
        let device = self.workspace.device_id();
        let time = local
            .as_ref()
            .map(|p| p.time)
            .or(base.missing_since)
            .unwrap_or_else(now_ms);
        let id = local.as_ref().map(|p| p.id.as_str());
        let action = plan(base, id, time, remote.as_ref(), device);
        let mut next = remote.clone().unwrap_or_else(|| Entry {
            key: key.into(),
            changed_at: time,
            changed_on: device.into(),
            current: None,
            target: None,
            versions: vec![],
        });
        let mut selected = restore
            .and_then(|id| next.all().find(|v| v.id == id))
            .cloned();
        // Avoid repeated HTTP transfers while a target is missing. Only use
        // the hint if it encodes exactly the content addressed by this head.
        if matches!(action, Plan::Apply | Plan::KeepThenApply)
            && restore.is_none()
            && let Some(target) = &next.target
            && next.id() == Some(pack::hash(&links::encode(target)).as_str())
        {
            anyhow::ensure!(links::resolve(&self.roots, path, target)?.is_some(), "link");
        }
        if matches!(action, Plan::Publish | Plan::KeepThenApply) {
            let version = if let Some(p) = &local {
                self.progress(row, "uploading");
                let data = if let Some(data) = &p.data {
                    data.clone()
                } else {
                    // A cached digest can still need publishing after an offline edit.
                    let path = path.to_owned();
                    let modes = base.modes.clone();
                    let fresh = tokio::task::spawn_blocking(move || pack::read(&path, &modes))
                        .await?
                        .map_err(|_| anyhow::anyhow!("The skill could not be read."))?;
                    anyhow::ensure!(fresh.id == p.id, "The skill changed before upload.");
                    fresh.data.unwrap()
                };
                self.transfer(&p.id, Some(data)).await?;
                Some(Version {
                    id: p.id.clone(),
                    saved_at: time,
                    device: device.into(),
                    size: p.size,
                    files: p.files,
                    retired: None,
                })
            } else {
                None
            };
            if action == Plan::Publish && restore.is_none() {
                let old = std::mem::replace(&mut next.current, version);
                // A normal edit can preserve an old mtime (copy, checkout, clock skew).
                // Advance past the head we actually observed, never past an unseen edit.
                next.changed_at = remote
                    .as_ref()
                    .map_or(time, |e| time.max(e.changed_at.saturating_add(1)));
                next.changed_on = device.into();
                next.target = local.as_ref().and_then(|p| p.target.clone());
                next.remember(old);
            } else {
                next.remember(version);
            }
        }
        if let Some(ref mut version) = selected {
            version.saved_at = now_ms().max(next.changed_at.saturating_add(1));
            version.device = device.into();
            version.retired = None;
            next.changed_at = version.saved_at;
            next.changed_on = device.into();
            let old = next.current.replace(version.clone());
            next.remember(old);
        }
        let apply = id != next.id();
        let data = if apply && let Some(hash) = next.id() {
            self.progress(row, "downloading");
            Some(self.transfer(hash, None).await?)
        } else {
            None
        };
        if let Some(bytes) = &data {
            let target = links::decode(bytes)?;
            if let Some(target) = target {
                anyhow::ensure!(links::resolve(&self.roots, path, target)?.is_some(), "link");
            }
            next.target = target.map(str::to_owned);
        } else if restore.is_some() {
            next.target = local.as_ref().and_then(|p| p.target.clone());
        }
        if self.stop.is_cancelled() {
            anyhow::bail!("Skill sync stopped.")
        }
        if remote.as_ref() != Some(&next) && (action != Plan::Same || restore.is_some()) {
            self.commit(&next)?;
            *remote = Some(next.clone());
        }
        let modes = if apply {
            let path = path.to_owned();
            let trash = self.dir.join("trash");
            let roots = self.roots.clone();
            let modes = base.modes.clone();
            let before = id.map(str::to_owned);
            tokio::task::spawn_blocking(move || {
                disk::install(&roots, &path, &trash, before.as_deref(), &modes, data)
            })
            .await??
        } else {
            local.map(|p| p.modes).unwrap_or_default()
        };
        *base = Base {
            id: next.id().map(str::to_owned),
            modes,
            missing_since: None,
            deleted_at: remote
                .as_ref()
                .filter(|e| e.current.is_none())
                .map(|e| e.changed_at),
        };
        Ok(())
    }
}
