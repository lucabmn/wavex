//! Sandbox machines on this computer (`wavex_proto::sandbox`).
//!
//! An agent whose place is a sandbox, at home on this device, gets a machine
//! of its own here. This module asks the edge for a one-time code that lets
//! the machine in as a device, has the provider make and start the machine
//! with that code, and records the machine as where the agent's runs happen.
//! What it made is kept in `sandboxes.json`, so a machine is found again
//! after a restart and one whose agent is gone is taken down, with what let
//! it in.
//!
//! What makes a machine is behind [`SandboxProvider`]. Where none is built
//! in for this platform, [`NoProvider`] says so and nothing is made.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
    },
};

use async_trait::async_trait;
use serde::Deserialize;
use tokio::sync::watch;
use wavex_proto::{Agent, AgentPlace, Sandbox, SandboxState, SandboxesState, sandbox_device_id};

use crate::{WorkspaceHost, now_ms};

/// What a provider needs to make one machine.
pub struct SandboxSpec {
    pub device_id: String,
    pub agent_id: String,
    /// `WAVEX_RUNNER_ENROLL` for the engine inside: good once, for a few
    /// minutes. Never logged.
    pub enroll: String,
    /// The agent's folder on this computer, mounted into the machine so that
    /// what the agent remembers outlives it.
    pub folder: PathBuf,
}

impl std::fmt::Debug for SandboxSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SandboxSpec")
            .field("device_id", &self.device_id)
            .field("agent_id", &self.agent_id)
            .field("enroll", &"<redacted>")
            .field("folder", &self.folder)
            .finish()
    }
}

/// What makes, starts, stops and deletes machines on this computer. Every
/// error is a sentence the person can read.
#[async_trait]
pub trait SandboxProvider: Send + Sync {
    /// A permanent reason this provider is unavailable, even before the first check.
    fn unsupported(&self) -> Option<&'static str> { None }
    /// Whether this computer can run a machine now, and if not, why.
    async fn check(&self) -> Result<(), String>;
    /// Makes the machine and starts it.
    async fn create(&self, spec: &SandboxSpec) -> Result<(), String>;
    /// Starts a machine that was stopped; one that runs already stays so.
    async fn start(&self, device_id: &str) -> Result<(), String>;
    /// Stops a machine and keeps its disk; one that is stopped stays so.
    async fn stop(&self, device_id: &str) -> Result<(), String>;
    async fn interrupt_seed(&self, _device_id: &str) {}
    /// Deletes a machine and its disk. One that is gone already is no error.
    async fn delete(&self, device_id: &str) -> Result<(), String>;
}

/// The provider of a build that has none for its platform.
pub struct NoProvider;

#[async_trait]
impl SandboxProvider for NoProvider {
    fn unsupported(&self) -> Option<&'static str> {
        Some("This version of Wavex can't run sandboxes on this computer yet")
    }
    async fn check(&self) -> Result<(), String> {
        Err(self.unsupported().unwrap().into())
    }
    async fn create(&self, _spec: &SandboxSpec) -> Result<(), String> {
        self.check().await
    }
    async fn start(&self, _device_id: &str) -> Result<(), String> {
        self.check().await
    }
    async fn stop(&self, _device_id: &str) -> Result<(), String> {
        Ok(())
    }
    async fn delete(&self, _device_id: &str) -> Result<(), String> {
        Ok(())
    }
}

/// A provider that makes nothing and remembers what it was asked: each
/// machine it was told to make, and whether it runs. For tests.
#[derive(Default)]
pub struct FakeProvider {
    pub machines: Mutex<BTreeMap<String, bool>>,
    pub hold_create: Mutex<Option<Arc<tokio::sync::Notify>>>,
    pub entered: tokio::sync::Notify,
    pub hold_seed: Mutex<Option<Arc<tokio::sync::Notify>>>,
    pub seeding: tokio::sync::Notify,
    pub starts: std::sync::atomic::AtomicUsize,
    /// The folder each machine was given.
    pub folders: Mutex<BTreeMap<String, PathBuf>>,
    /// Why this computer can't run one, when it can't.
    pub unavailable: Mutex<Option<String>>,
    /// Why the next `create` fails, when it does.
    pub fail_create: Mutex<Option<String>>,
}

#[async_trait]
impl SandboxProvider for FakeProvider {
    async fn check(&self) -> Result<(), String> {
        lock(&self.unavailable).clone().map_or(Ok(()), Err)
    }
    async fn create(&self, spec: &SandboxSpec) -> Result<(), String> {
        let hold = lock(&self.hold_create).clone();
        self.entered.notify_one();
        if let Some(release) = hold { release.notified().await; }
        if let Some(why) = lock(&self.fail_create).take() {
            return Err(why);
        }
        lock(&self.machines).insert(spec.device_id.clone(), true);
        lock(&self.folders).insert(spec.device_id.clone(), spec.folder.clone());
        let seed = lock(&self.hold_seed).clone();
        if let Some(release) = seed {
            std::fs::create_dir(&spec.folder).map_err(|e| e.to_string())?;
            self.seeding.notify_one();
            release.notified().await;
            return Err("The seed was cancelled.".into());
        }
        Ok(())
    }
    async fn start(&self, device_id: &str) -> Result<(), String> {
        self.starts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        match lock(&self.machines).get_mut(device_id) {
            Some(running) => {
                *running = true;
                Ok(())
            }
            None => Err("That machine is gone".into()),
        }
    }
    async fn stop(&self, device_id: &str) -> Result<(), String> {
        if let Some(running) = lock(&self.machines).get_mut(device_id) {
            *running = false;
        }
        Ok(())
    }
    async fn interrupt_seed(&self, _device_id: &str) {
        if let Some(seed) = lock(&self.hold_seed).as_ref() { seed.notify_one(); }
    }
    async fn delete(&self, device_id: &str) -> Result<(), String> {
        if lock(&self.hold_seed).is_some() && let Some(path) = lock(&self.folders).remove(device_id) {
            std::fs::remove_dir(path).map_err(|e| e.to_string())?;
        }
        lock(&self.machines).remove(device_id);
        Ok(())
    }
}

/// The edge's part: the code that lets a machine in, and taking back what
/// let it in (`edge/src/sandbox-routes.ts`).
#[async_trait]
pub trait SandboxEdge: Send + Sync {
    /// Asks for a machine `device_id` under this computer, for `agent_id`.
    /// The answer is its `WAVEX_RUNNER_ENROLL`.
    async fn issue(&self, device_id: &str, parent_device_id: &str, agent_id: &str) -> Result<String, String>;
    /// Removes the machine from the workspace: its tokens stop working and
    /// its connections close. One that is gone already is no error.
    async fn revoke(&self, device_id: &str) -> Result<(), String>;
}

/// The edge as the person signed in on this engine reaches it.
pub struct CloudEdge {
    scope: crate::WorkspaceScope,
    workspace: WorkspaceHost,
    auth: Arc<Mutex<Option<crate::auth::Auth>>>,
}

impl CloudEdge {
    pub(crate) fn new(
        scope: crate::WorkspaceScope,
        workspace: WorkspaceHost,
        auth: Arc<Mutex<Option<crate::auth::Auth>>>,
    ) -> Self {
        Self { scope, workspace, auth }
    }

    fn client(&self) -> Result<crate::cloud_client::CloudClient, String> {
        let auth = lock(&self.auth).clone();
        let client = crate::cloud_client::for_workspace(self.scope, &self.workspace, auth.as_ref());
        if client.is_available() {
            Ok(client)
        } else {
            Err("A sandbox joins your workspace as a device: sign in to Wavex to make one".into())
        }
    }
}

/// How long to wait before asking again for a Box the workspace couldn't
/// register just then, so a short outage doesn't fail the whole start.
const REGISTER_WAITS: [std::time::Duration; 4] = [
    std::time::Duration::from_secs(1),
    std::time::Duration::from_secs(2),
    std::time::Duration::from_secs(4),
    std::time::Duration::from_secs(8),
];

/// Registers a Box and answers its enrollment code. Asking again is safe:
/// a newer code takes the place of the one before.
async fn register_box(
    url: reqwest::Url,
    token: &str,
    device_id: &str,
    parent_device_id: &str,
    waits: &[std::time::Duration],
) -> Result<String, String> {
    let mut waits = waits.iter();
    let reply = loop {
        let sent = crate::runner::http_client().post(url.clone()).bearer_auth(token)
            .json(&serde_json::json!({"deviceId":device_id, "parentDeviceId":parent_device_id}))
            .send().await.and_then(reqwest::Response::error_for_status);
        let error = match sent {
            Ok(reply) => break reply,
            Err(error) => error,
        };
        let why = match error.status() {
            Some(status) if status.is_server_error() => "The workspace service is unavailable, so the Box couldn't join.",
            None => "Wavex couldn't reach your workspace to register this Box.",
            Some(_) => return Err("The workspace couldn't register this Box.".into()),
        };
        let Some(wait) = waits.next() else { return Err(why.into()) };
        tokio::time::sleep(*wait).await;
    };
    reply.json::<serde_json::Value>().await.ok()
        .and_then(|v| v["enroll"].as_str().map(str::to_owned))
        .ok_or_else(|| "The workspace didn't send an enrollment code.".into())
}

#[async_trait]
impl SandboxEdge for CloudEdge {
    async fn issue(&self, device_id: &str, parent_device_id: &str, agent_id: &str) -> Result<String, String> {
        if agent_id.is_empty() {
            self.client()?;
            let edge = self.workspace.edge().ok_or("Sign in to make a Box.")?;
            let mut url = reqwest::Url::parse(&edge.url).map_err(|_| "The workspace address is invalid.")?;
            url.path_segments_mut().map_err(|_| "The workspace address is invalid.")?
                .pop_if_empty().push("sandboxes").push(self.workspace.org_id());
            let token = edge.token.token().await.map_err(|_| "Sign in to make a Box.")?;
            return register_box(url, &token, device_id, parent_device_id, &REGISTER_WAITS).await;
        }
        self.client()?
            .issue_sandbox(device_id, parent_device_id, agent_id)
            .await
            .map_err(|error| error.to_string())
    }

    async fn revoke(&self, device_id: &str) -> Result<(), String> {
        self.client()?.revoke_sandbox(device_id).await.map_err(|error| error.to_string())
    }
}

/// What the person asks of one machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SandboxAction {
    Start,
    Stop,
    /// Tries again what failed: starting it, or making it.
    Retry,
}

#[derive(Clone)]
pub struct Sandboxes {
    inner: Arc<Inner>,
}

struct Inner {
    path: PathBuf,
    /// Where the agents' folders are kept on this computer.
    data_dir: PathBuf,
    device_id: String,
    provider: Arc<dyn SandboxProvider>,
    edge: Arc<dyn SandboxEdge>,
    records: Mutex<Vec<Sandbox>>,
    unavailable: Mutex<Option<String>>,
    changed: watch::Sender<SandboxesState>,
    locks: Mutex<BTreeMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>>,
    runtime: std::sync::OnceLock<Arc<crate::boxes::Runtime>>,
    idle: Mutex<BTreeMap<String, std::time::Instant>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether `agent` is one this computer runs a machine for.
fn wants_machine(agent: &Agent, device_id: &str) -> bool {
    agent.place == AgentPlace::Sandbox && agent.home_device_id == device_id
}

/// Names the workspace a list of sandboxes is of, without saying where it is
/// kept or whose it is.
fn scope_of(list: &Path) -> String {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(list.to_string_lossy().as_bytes());
    hash.iter().take(12).map(|byte| format!("{byte:02x}")).collect()
}

const REMOVING: &str = "Wavex will finish removing this Box when it can reach your workspace again.";

impl Sandboxes {
    pub fn open(
        store_root: &Path,
        data_dir: &Path,
        device_id: &str,
        provider: Arc<dyn SandboxProvider>,
        edge: Arc<dyn SandboxEdge>,
    ) -> Self {
        let path = store_root.join("sandboxes.json");
        let mut records: Vec<Sandbox> = std::fs::read(&path)
            .ok()
            .and_then(|bytes| match serde_json::from_slice(&bytes) {
                Ok(records) => Some(records),
                Err(error) => {
                    tracing::error!(%error, "sandboxes couldn't be read; starting with none");
                    None
                }
            })
            .unwrap_or_default();
        records.retain(|r| wavex_proto::valid_sandbox_device_id(&r.device_id));
        // Wavex stopped while one was being made: what exists of it is
        // unknown, so it is the person's to try again.
        for record in records.iter_mut().filter(|record| record.state == SandboxState::Creating) {
            record.state = SandboxState::Failed;
            record.error = Some("Wavex stopped while this Box was being made.".into());
        }
        for record in &mut records {
            record.step = None;
            if record.state == SandboxState::Running {
                record.state = SandboxState::Stopped;
            }
        }
        let unavailable = provider.unsupported().map(str::to_owned);
        Self {
            inner: Arc::new(Inner {
                path,
                data_dir: data_dir.to_owned(),
                device_id: device_id.to_owned(),
                provider,
                edge,
                changed: watch::channel(SandboxesState { unavailable: unavailable.clone(), sandboxes: records.clone() }).0,
                records: Mutex::new(records),
                unavailable: Mutex::new(unavailable),
                locks: Default::default(),
                runtime: Default::default(),
                idle: Default::default(),
            }),
        }
    }

    fn operation(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = lock(&self.inner.locks);
        if let Some(existing) = locks.get(key).and_then(std::sync::Weak::upgrade) {
            return existing;
        }
        locks.retain(|_, entry| entry.strong_count() > 0);
        let mutex = Arc::new(tokio::sync::Mutex::new(()));
        locks.insert(key.to_owned(), Arc::downgrade(&mutex));
        mutex
    }

    fn machine(&self, id: &str) -> Arc<tokio::sync::Mutex<()>> {
        match self.get(id).and_then(|r| r.agent_id) {
            Some(agent) => self.operation(&format!("agent:{agent}")),
            None => self.operation(id),
        }
    }

    pub fn list(&self) -> Vec<Sandbox> {
        lock(&self.inner.records).clone()
    }

    pub fn state(&self) -> SandboxesState {
        SandboxesState { unavailable: lock(&self.inner.unavailable).clone(), sandboxes: self.list() }
    }

    pub fn watch(&self) -> watch::Receiver<SandboxesState> {
        self.inner.changed.subscribe()
    }

    fn get(&self, device_id: &str) -> Option<Sandbox> {
        self.list().into_iter().find(|record| record.device_id == device_id)
    }

    fn publish(&self) {
        self.inner.changed.send_replace(self.state());
    }

    fn update<T>(&self, change: impl FnOnce(&mut Vec<Sandbox>) -> T) -> T {
        let out = {
            let mut records = lock(&self.inner.records);
            let out = change(&mut records);
            let written = serde_json::to_vec_pretty(&*records).map_err(std::io::Error::other).and_then(|bytes| {
                let tmp = self.inner.path.with_extension("json.tmp");
                std::fs::write(&tmp, bytes)?;
                std::fs::rename(&tmp, &self.inner.path)
            });
            if let Err(error) = written {
                tracing::error!(%error, "sandboxes weren't saved");
            }
            out
        };
        self.publish();
        out
    }

    /// Writes how one machine stands now; `None` when it is no longer kept.
    fn set(&self, device_id: &str, state: SandboxState, error: Option<String>) -> Option<Sandbox> {
        self.update(|records| {
            let record = records.iter_mut().find(|record| record.device_id == device_id)?;
            record.state = state;
            record.step = None;
            record.error = error.or_else(|| (state == SandboxState::Running).then(|| self.runtime().ok()?.links.notice(device_id)).flatten());
            Some(record.clone())
        })
    }

    /// Brings the machines in line with `agents`. `complete` says the list
    /// is all there is: until the registry has loaded, an agent not in it
    /// may only not have been heard of, and its machine stays.
    pub async fn reconcile(&self, workspace: &WorkspaceHost, agents: &[Agent], complete: bool) {
        // A team's device makes no machine: it couldn't record where the
        // agent then runs, which is a team admin's to say.
        if workspace.team_device().is_some() {
            return;
        }
        let unavailable = self.inner.provider.check().await.err();
        if *lock(&self.inner.unavailable) != unavailable {
            *lock(&self.inner.unavailable) = unavailable.clone();
            self.publish();
        }
        if complete {
            for record in self.list() {
                if orphan_agent(&record, agents) {
                    let _one = self.machine(&record.device_id).lock_owned().await;
                    if self.get(&record.device_id).is_some() && workspace.agent(record.agent_id.as_deref().unwrap()).is_none() {
                        self.remove(workspace, &record).await;
                    }
                }
            }
        }
        if unavailable.is_some() {
            return;
        }
        let here = &self.inner.device_id;
        for agent in agents.iter().filter(|agent| wants_machine(agent, here)) {
            let _one = self.operation(&format!("agent:{}", agent.id)).lock_owned().await;
            let kept = self.list().into_iter().find(|record| record.agent_id.as_ref() == Some(&agent.id));
            match (kept, agent.archived) {
                // One that failed is the person's to try again.
                // A missing local record is not a new agent. Replacing an
                // assigned machine would leave its chats on the old one.
                (None, false) if agent.run_device_id.is_none() => {
                    self.provision(workspace, agent).await;
                }
                // An archived agent's machine rests until it is brought back.
                (Some(record), true) if record.state == SandboxState::Running => {
                    match self.inner.provider.stop(&record.device_id).await {
                        Ok(()) => self.set(&record.device_id, SandboxState::Stopped, None),
                        Err(error) => self.set(&record.device_id, SandboxState::Failed, Some(error)),
                    };
                }
                _ => {}
            }
        }
    }

    /// Makes `agent` its machine, and records it as where the agent runs.
    async fn provision(&self, workspace: &WorkspaceHost, agent: &Agent) -> Option<Sandbox> {
        if workspace.team_device().is_some() {
            return None;
        }
        let device_id = sandbox_device_id(&uuid::Uuid::new_v4().to_string())?;
        self.update(|records| {
            records.push(Sandbox {
                device_id: device_id.clone(),
                agent_id: Some(agent.id.clone()),
                chat_id: None, space_id: None, provider: wavex_proto::BoxProvider::Local,
                step: Some(wavex_proto::BoxStep::Runtime),
                state: SandboxState::Creating,
                error: None,
                created_at: now_ms(),
            })
        });
        let made = async {
            if let Ok(rt) = self.runtime() {
                rt.prepare(&|step| self.step(&device_id,step)).await?;
                self.step(&device_id,BoxStep::Machine);
            }
            let folder = crate::agents::ensure_workspace(&self.inner.data_dir, &agent.id)
                .map_err(|error| format!("Couldn't make {}'s folder: {error}", agent.name))?;
            let enroll = self.inner.edge.issue(&device_id, &self.inner.device_id, &agent.id).await?;
            let spec = SandboxSpec { device_id: device_id.clone(), agent_id: agent.id.clone(), enroll, folder };
            self.inner.provider.create(&spec).await?;
            workspace
                .set_agent_run_device(&agent.id, Some(&device_id))
                .map_err(|error| error.to_string())?
                .ok_or_else(|| format!("{} was deleted meanwhile", agent.name))?;
            Ok::<_, String>(())
        }
        .await;
        match made {
            Ok(()) => {
                tracing::info!(sandbox = %device_id, agent = %agent.id, "sandbox: made");
                self.set(&device_id, SandboxState::Running, None)
            }
            Err(error) => {
                tracing::warn!(sandbox = %device_id, agent = %agent.id, %error, "sandbox: couldn't be made");
                // Nothing of a machine that never ran is left behind, here
                // or at the edge.
                let _ = self.inner.provider.delete(&device_id).await;
                let _ = self.inner.edge.revoke(&device_id).await;
                let _ = workspace.delete_device(&device_id);
                self.set(&device_id, SandboxState::Failed, Some(error))
            }
        }
    }

    /// Takes a machine down for good: the machine, what let it in, its
    /// device row, and the record. A machine the edge couldn't be told about
    /// stays kept as failed, so that the next reconcile tries again.
    async fn remove(&self, workspace: &WorkspaceHost, record: &Sandbox) {
        let id = &record.device_id;
        if !self.pending_removal(id) {
            if let Err(error) = self.erase(record).await {
                self.set(id, SandboxState::Failed, Some(error));
                return;
            }
            if record.chat_id.is_some() && crate::runner::write_private_atomic(&self.removal_path(id), b"1").is_err() {
                tracing::warn!(sandbox = %id, "Couldn't save the pending Box removal");
            }
        }
        match self.inner.edge.revoke(id).await {
            Ok(()) => {
                tracing::info!(sandbox = %record.device_id, "sandbox: removed");
                // A device nobody can reach any more is no device: its row
                // goes with it, from every list.
                if let Err(error) = workspace.delete_device(&record.device_id) {
                    tracing::warn!(sandbox = %record.device_id, %error, "sandbox: its device row stayed");
                }
                self.update(|records| records.retain(|kept| kept.device_id != record.device_id));
                if record.chat_id.is_some() {
                    let _ = std::fs::remove_file(self.removal_path(id));
                }
            }
            Err(_) => {
                tracing::warn!(sandbox = %id, "The workspace couldn't confirm removal of the Box");
                self.set(id, SandboxState::Failed, Some(REMOVING.into()));
            }
        }
    }

    fn removal_path(&self, id: &str) -> PathBuf {
        debug_assert!(wavex_proto::valid_sandbox_device_id(id));
        self.inner.path.with_file_name(format!("{id}.pending-revoke"))
    }

    pub(crate) fn pending_removal(&self, id: &str) -> bool {
        wavex_proto::valid_sandbox_device_id(id) && self.removal_path(id).is_file()
    }

    /// What the person asks of one machine.
    pub async fn act(&self, workspace: &WorkspaceHost, device_id: &str, action: SandboxAction) -> Result<Sandbox, String> {
        let _one = self.machine(device_id).lock_owned().await;
        self.act_locked(workspace, device_id, action).await
    }

    async fn act_locked(&self, workspace: &WorkspaceHost, device_id: &str, action: SandboxAction) -> Result<Sandbox, String> {
        let record = self.get(device_id).ok_or("This computer runs no such sandbox")?;
        if self.pending_removal(device_id) { return Err(REMOVING.into()); }
        if record.chat_id.is_some() {
            return self.chat_action(workspace, record, action).await;
        }
        let gone = || "That sandbox is gone".to_owned();
        match action {
            SandboxAction::Stop => {
                self.inner.provider.stop(device_id).await?;
                self.set(device_id, SandboxState::Stopped, None).ok_or_else(gone)
            }
            SandboxAction::Start | SandboxAction::Retry => {
                let agent = workspace.agent(record.agent_id.as_deref().ok_or("This Box has no agent.")?).ok_or("Its agent is gone")?;
                if agent.archived {
                    return Err(format!("{} is archived: bring it back first", agent.name));
                }
                // A machine the agent never ran on was never made whole:
                // trying again makes a new one.
                if !wants_machine(&agent, &self.inner.device_id)
                    || agent.run_device_id.as_deref().is_some_and(|assigned| assigned != device_id)
                {
                    return Err(gone());
                }
                if agent.run_device_id.is_none() {
                    self.remove(workspace, &record).await;
                    if self.get(device_id).is_some() {
                        return Err("The sandbox that failed couldn't be cleared away yet: try again".into());
                    }
                    let made = self.provision(workspace, &agent).await.ok_or_else(gone)?;
                    return match made.state {
                        SandboxState::Failed => Err(made.error.unwrap_or_else(|| "The sandbox couldn't be made".into())),
                        _ => Ok(made),
                    };
                }
                match self.inner.provider.start(device_id).await {
                    Ok(()) => self.set(device_id, SandboxState::Running, None).ok_or_else(gone),
                    Err(error) => {
                        self.set(device_id, SandboxState::Failed, Some(error.clone()));
                        Err(error)
                    }
                }
            }
        }
    }

    /// Keeps the machines in line with the agents for as long as the engine
    /// runs.
    pub(crate) fn spawn(self, workspace: WorkspaceHost, doc_host: &crate::DocHost) {
        doc_host.spawn_worker(async move {
            let mut agents = workspace.watch_agents();
            let mut heard = false;
            loop {
                let known = agents.borrow_and_update().clone();
                heard |= !known.agents.is_empty();
                self.reconcile(&workspace, &known.agents, heard).await;
                if agents.changed().await.is_err() {
                    return;
                }
            }
        });
    }
}

/// An edge that lets every machine in and remembers which, for tests.
#[derive(Default)]
pub struct FakeEdge {
    pub issued: Mutex<Vec<(String, String, String)>>,
    pub revoked: Mutex<Vec<String>>,
    /// Why the edge can't be reached, when it can't.
    pub down: Mutex<Option<String>>,
}

#[async_trait]
impl SandboxEdge for FakeEdge {
    async fn issue(&self, device_id: &str, parent_device_id: &str, agent_id: &str) -> Result<String, String> {
        if let Some(why) = lock(&self.down).clone() {
            return Err(why);
        }
        lock(&self.issued).push((device_id.to_owned(), parent_device_id.to_owned(), agent_id.to_owned()));
        Ok(format!("org.user.{device_id}.code"))
    }
    async fn revoke(&self, device_id: &str) -> Result<(), String> {
        if let Some(why) = lock(&self.down).clone() {
            return Err(why);
        }
        lock(&self.revoked).push(device_id.to_owned());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(device: &str, state: SandboxState) -> Sandbox {
        Sandbox { device_id: device.into(), agent_id: Some("research".into()), chat_id: None, space_id: None, provider: wavex_proto::BoxProvider::Local, step: None, state, error: None, created_at: 1 }
    }

    #[test]
    fn a_spec_never_prints_what_lets_the_machine_in() {
        let spec = SandboxSpec {
            device_id: "sbx-1".into(),
            agent_id: "research".into(),
            enroll: "org.user.sbx-1.the-secret-code".into(),
            folder: PathBuf::from("agents/research"),
        };
        let printed = format!("{spec:?}");
        assert!(printed.contains("sbx-1") && !printed.contains("the-secret-code"), "{printed}");
    }

    #[tokio::test]
    async fn what_was_made_is_found_again_and_one_cut_off_while_being_made_is_failed() {
        let temp = tempfile::tempdir().unwrap();
        let kept = vec![record("sbx-up", SandboxState::Running), record("sbx-half", SandboxState::Creating)];
        std::fs::write(temp.path().join("sandboxes.json"), serde_json::to_vec(&kept).unwrap()).unwrap();
        let sandboxes = Sandboxes::open(
            temp.path(),
            temp.path(),
            "desk",
            Arc::new(FakeProvider::default()),
            Arc::new(FakeEdge::default()),
        );
        let listed = sandboxes.list();
        assert_eq!(listed[0].state, SandboxState::Stopped);
        assert_eq!(listed[1].state, SandboxState::Failed);
        assert!(listed[1].error.as_deref().is_some_and(|why| why.contains("stopped while")), "{listed:?}");
        assert_eq!(sandboxes.watch().borrow().sandboxes.len(), 2);

        // A file that isn't one starts with none rather than not at all.
        std::fs::write(temp.path().join("sandboxes.json"), b"{").unwrap();
        let fresh =
            Sandboxes::open(temp.path(), temp.path(), "desk", Arc::new(NoProvider), Arc::new(FakeEdge::default()));
        assert!(fresh.list().is_empty());
    }

    #[tokio::test]
    async fn a_build_without_a_provider_says_so_and_makes_nothing() {
        assert!(NoProvider.check().await.unwrap_err().contains("can't run sandboxes"));
        assert!(NoProvider.delete("sbx-1").await.is_ok() && NoProvider.stop("sbx-1").await.is_ok());
        assert!(NoProvider.start("sbx-1").await.is_err());
    }
}

#[cfg(test)]
mod boxes_tests {
    use super::*;
    use wavex_proto::BoxProvider;

    /// A workspace that answers each request with the next of `replies`.
    async fn workspace_answering(replies: Vec<(u16, &'static str)>) -> (reqwest::Url, Arc<std::sync::atomic::AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/sandboxes/org", listener.local_addr().unwrap()).parse().unwrap();
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = asked.clone();
        tokio::spawn(async move {
            for (status, body) in replies {
                let (mut stream, _) = listener.accept().await.unwrap();
                let (mut request, mut buf) = (Vec::new(), [0; 4096]);
                while !request.ends_with(b"}") {
                    let n = stream.read(&mut buf).await.unwrap();
                    if n == 0 { break; }
                    request.extend_from_slice(&buf[..n]);
                }
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let reply = format!("HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                stream.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        (url, asked)
    }

    #[tokio::test]
    async fn a_short_outage_of_the_workspace_does_not_fail_a_new_box() {
        use std::{sync::atomic::Ordering::SeqCst, time::Duration};
        let waits = [Duration::from_millis(5); 2];
        let (url, asked) = workspace_answering(vec![(503, "{}"), (502, "{}"), (200, r#"{"enroll":"code"}"#)]).await;
        assert_eq!(register_box(url, "t", "sbx-a", "desk", &waits).await.unwrap(), "code");
        assert_eq!(asked.load(SeqCst), 3);

        // One that lasts is said, and a refusal isn't asked again.
        let (url, asked) = workspace_answering(vec![(503, "{}"); 3]).await;
        assert!(register_box(url, "t", "sbx-a", "desk", &waits).await.unwrap_err().contains("unavailable"));
        assert_eq!(asked.load(SeqCst), 3);
        let (url, asked) = workspace_answering(vec![(403, "{}"); 3]).await;
        assert!(register_box(url, "t", "sbx-a", "desk", &waits).await.is_err());
        assert_eq!(asked.load(SeqCst), 1);
    }

    #[test]
    fn only_a_deleted_owner_releases_a_chat_box() {
        let old: Sandbox = serde_json::from_str(r#"{"deviceId":"sbx-a","agentId":"a","state":"running","createdAt":1}"#).unwrap();
        assert_eq!(old.provider, BoxProvider::Local);
        let chat = Sandbox { agent_id: None, chat_id: Some("chat".into()), ..old.clone() };
        assert!(!orphan_agent(&chat, &[]));
        assert!(orphan_agent(&old, &[]));
        assert!(!orphan_agent(&Sandbox { agent_id: Some("a".into()), ..chat }, &[]));
    }

    #[tokio::test]
    async fn recovery_never_boots_a_machine() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("sandboxes.json"),
            r#"[{"deviceId":"sbx-a","chatId":"a","state":"running","createdAt":1}]"#).unwrap();
        let machines = Arc::new(FakeProvider::default());
        let keeper = Sandboxes::open(dir.path(), dir.path(), "parent", machines.clone(), Arc::new(FakeEdge::default()));
        assert_eq!(keeper.list()[0].state, SandboxState::Stopped);
        assert!(lock(&machines.machines).is_empty());
    }
}

use wavex_proto::{BoxProvider, BoxStep, BoxesState, LocalBoxes, BoxProgress};
use crate::boxes::{Runtime, link_api::BoxSeed};

fn orphan_agent(record: &Sandbox, agents: &[Agent]) -> bool {
    record.chat_id.is_none() && record.agent_id.as_ref().is_some_and(|id| !agents.iter().any(|a| &a.id == id))
}

impl Sandboxes {
    pub(crate) fn install(&self, runtime: Arc<Runtime>, workspace: &WorkspaceHost, docs: &crate::DocHost) {
        let _ = self.inner.runtime.set(runtime);
        docs.set_boxes(self.clone());
        if let Ok(devices) = workspace.read_devices()
            && let Some(mut own) = devices.into_iter().find(|d| d.id == self.inner.device_id)
        {
            for capability in [wavex_proto::BOXES_CAPABILITY, wavex_proto::BOX_RELAY_CAPABILITY, wavex_proto::SANDBOX_CAPABILITY] {
                if !own.supports(capability) { own.capabilities.push(capability.into()); }
            }
            workspace.upsert_device_row(&own);
        }
        let keeper = self.clone();
        let ws = workspace.clone();
        docs.spawn_worker(async move {
            let mut chats = ws.watch_chats();
            let mut previous = chats.borrow_and_update().clone();
            let mut timer = tokio::time::interval(std::time::Duration::from_secs(30));
            let recovery = keeper.clone();
            tokio::spawn(async move { recovery.recover().await });
            loop {
                tokio::select! {
                    _ = timer.tick() => {}
                    result = chats.changed() => if result.is_err() { break; },
                }
                let current = chats.borrow_and_update().clone();
                for chat in &current {
                    if !chat.archived && wavex_proto::is_sandbox_device(&chat.device_id)
                        && previous.iter().any(|p| p.id == chat.id && p.last_message_at < chat.last_message_at)
                    {
                        keeper.wake(&ws,&chat.id);
                    }
                }
                previous = current;
                keeper.maintain(&ws).await;
            }
        });
    }

    pub(crate) fn runtime(&self) -> Result<&Arc<Runtime>, String> {
        self.inner.runtime.get().ok_or_else(|| "Sign in on a personal computer to use Boxes.".into())
    }

    pub(crate) fn boxes(&self) -> Result<BoxesState, String> {
        let rt = self.runtime()?;
        let (step,error) = lock(&rt.progress).clone();
        let unavailable = rt.available().err();
        Ok(BoxesState {
            scope: scope_of(&self.inner.path),
            local: LocalBoxes {
                max_cpus: crate::boxes::cpu_limit(),
                max_memory_mb: crate::boxes::memory_limit(),
                available: unavailable.is_none(), reason: unavailable.or(error), prepared: rt.prepared(),
                preparing: step.map(|step| BoxProgress { step, done: None, total: None }),
            },
            cubicle: rt.cubicle.state(), settings: rt.settings(), boxes: self.list(),
        })
    }

    pub(crate) async fn configure(&self, settings: wavex_proto::BoxSettings) -> Result<(), String> {
        let rt = self.runtime()?;
        let changed = rt.settings().carry_logins_to_cubicle != settings.carry_logins_to_cubicle;
        rt.configure(settings)?;
        self.publish();
        if changed {
            let running: Vec<_> = self.list().into_iter()
                .filter(|r| r.provider == BoxProvider::Cubicle && matches!(r.state, SandboxState::Running | SandboxState::Creating))
                .collect();
            for record in &running {
                if record.state == SandboxState::Running { rt.links.detach(&record.device_id).await; }
            }
            for record in running {
                let id = &record.device_id;
                let _guard = self.machine(id).lock_owned().await;
                if !self.get(id).is_some_and(|r| r.state == SandboxState::Running) { continue; }
                if let Err(error) = rt.resume(id,record.provider,false).await {
                    self.set(id,SandboxState::Failed,Some(error));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn changed(&self) { self.publish(); }

    pub(crate) fn prepare(&self) -> Result<(), String> {
        let rt = self.runtime()?.clone();
        {
            let mut status = lock(&rt.progress);
            if status.0.is_some() { return Ok(()); }
            *status = (Some(BoxStep::Runtime),None);
        }
        self.publish();
        let keeper = self.clone();
        tokio::spawn(async move {
            let result = rt.prepare(&|step| {
                *lock(&rt.progress) = (Some(step),None);
                keeper.publish();
            }).await;
            *lock(&rt.progress) = (None,result.err());
            keeper.publish();
        });
        Ok(())
    }

    fn step(&self, id: &str, step: BoxStep) {
        self.update(|records| {
            if let Some(record) = records.iter_mut().find(|r| r.device_id == id) {
                record.step = Some(step);
                record.state = SandboxState::Creating;
                record.error = None;
            }
        });
    }

    pub(crate) fn record_chat(&self, ws: &WorkspaceHost, record: Sandbox, carry: bool) -> Result<(), String> {
        let id = record.device_id.clone();
        if let Ok(rt) = self.runtime() { rt.remember(&id,carry)?; }
        {
            let mut records = lock(&self.inner.records);
            if records.iter().any(|r| r.chat_id == record.chat_id || r.device_id == id) {
                return Err("A Box is already registered for this chat.".into());
            }
            let mut next = records.clone();
            next.push(record.clone());
            let bytes = serde_json::to_vec_pretty(&next).map_err(|_| "Couldn't record this Box.")?;
            crate::runner::write_private_atomic(&self.inner.path,&bytes)
                .map_err(|_| "Couldn't save the Box. Check the available disk space.")?;
            *records = next;
        }
        self.publish();
        let ws = ws.clone();
        let keeper = self.clone();
        tokio::spawn(async move {
            let _guard = keeper.machine(&id).lock_owned().await;
            if keeper.get(&id).is_some_and(|r| r.state == SandboxState::Creating) {
                let _ = keeper.chat_action(&ws,record,SandboxAction::Start).await;
            }
        });
        Ok(())
    }

    async fn create_chat_box(&self, ws: &WorkspaceHost, record: &Sandbox) -> Result<(), String> {
        let rt = self.runtime()?;
        let id = &record.device_id;
        let space = ws.space(record.space_id.as_deref().ok_or("Choose a project.")?).ok().flatten()
            .filter(|s| s.device_id == self.inner.device_id).ok_or("The project isn't on the computer the Box is for.")?;
        let progress = |step| self.step(id,step);
        if rt.deleting(id) { return Err("The Box was deleted.".into()); }
        let provisioned = rt.dir(id).join("provisioned").is_file();
        if !provisioned && record.provider == BoxProvider::Local { rt.prepare(&progress).await?; }
        if rt.deleting(id) { return Err("The Box was deleted.".into()); }
        let chat = ws.chat(record.chat_id.as_deref().ok_or("Choose a chat.")?).ok().flatten()
            .filter(|c| &c.device_id == id && !c.archived).ok_or("This chat is no longer active.")?;
        let seed = BoxSeed { space_path: space.path.into(), branch: chat.branch, carry_changes: false,
            carry_env: false, carry_logins: false,
            guest_path: chat.cwd.ok_or("The Box has no project folder.")? };
        if provisioned || (record.state != SandboxState::Creating && rt.recover_provisioned(record).await?) {
            return rt.retry_seed(record,seed,self.inner.edge.as_ref(),&self.inner.device_id,&progress).await;
        }
        let enroll = self.inner.edge.issue(id,&self.inner.device_id,"").await?;
        if rt.deleting(id) { return Err("The Box was deleted.".into()); }
        rt.make(record,enroll,Some(seed),None,&progress).await
    }

    async fn chat_action(&self, ws: &WorkspaceHost, record: Sandbox, action: SandboxAction) -> Result<Sandbox,String> {
        let id = &record.device_id;
        let rt = self.runtime().ok();
        let result = async {
            if action == SandboxAction::Stop {
                match rt {
                    Some(rt) => rt.halt(id,record.provider,false).await?,
                    None => self.inner.provider.stop(id).await?,
                }
                return Ok(SandboxState::Stopped);
            }
            if !ws.chat(record.chat_id.as_deref().ok_or("The chat is missing.")?).ok().flatten()
                .is_some_and(|c| &c.device_id == id && !c.archived) {
                return Err("Bring the chat back before starting this Box.".to_owned());
            }
            let Some(rt) = rt else {
                if record.state == SandboxState::Creating {
                    let enroll = self.inner.edge.issue(id, &self.inner.device_id, "").await?;
                    self.inner.provider.create(&SandboxSpec {
                        device_id: id.clone(), agent_id: String::new(), enroll, folder: self.inner.data_dir.join(id),
                    }).await?;
                } else {
                    self.inner.provider.start(id).await?;
                }
                return Ok(SandboxState::Running);
            };
            if rt.seeded(id) {
                self.step(id,BoxStep::Engine);
                rt.resume(id,record.provider,true).await?;
            } else {
                if record.state == SandboxState::Failed && action != SandboxAction::Retry {
                    return Err("Retry making this Box first.".into());
                }
                self.create_chat_box(ws,&record).await?;
            }
            lock(&self.inner.idle).insert(id.clone(),std::time::Instant::now());
            Ok(SandboxState::Running)
        }.await;
        match result {
            Ok(state) => self.set(id,state,None).ok_or_else(|| "This Box is gone.".into()),
            Err(error) => {
                if let Some(rt) = rt && action != SandboxAction::Stop && !rt.seeded(id) && !rt.deleting(id) {
                    let _ = rt.halt(id,record.provider,false).await;
                }
                self.set(id,SandboxState::Failed,Some(error.clone()));
                Err(error)
            }
        }
    }

    async fn erase(&self, record: &Sandbox) -> Result<(),String> {
        if record.provider == BoxProvider::Cubicle {
            self.runtime()?.halt(&record.device_id,record.provider,true).await
        } else {
            self.inner.provider.delete(&record.device_id).await
        }
    }

    pub(crate) async fn delete_box(&self, ws: &WorkspaceHost, id: &str) -> Result<(),String> {
        let record = self.get(id).ok_or("There is no such Box any more.")?;
        if let Some(agent) = record.agent_id.as_deref() && ws.agent(agent).is_some() {
            return Err("Delete the agent to remove its Box.".into());
        }
        self.inner.provider.interrupt_seed(id).await;
        let _guard = self.machine(id).lock_owned().await;
        if let Some(current) = self.get(id) {
            self.remove(ws,&current).await;
        }
        if let Ok(rt) = self.runtime() { rt.finish_delete(id); }
        lock(&self.inner.idle).remove(id);
        if let Some(kept) = self.get(id) { return Err(kept.error.unwrap_or_else(|| "Couldn't remove this Box.".into())); }
        Ok(())
    }

    /// Whether `id` is a Box kept here that isn't running, so nobody is there
    /// to be reached yet.
    pub(crate) fn is_away(&self, id: &str) -> bool {
        self.get(id).is_some_and(|r| r.state != SandboxState::Running)
    }

    /// Whether a chat, or the one it stands beside, is in a Box kept here.
    pub(crate) fn keeps_chat(&self, ws: &WorkspaceHost, chat: &str) -> bool {
        ws.chat(chat).ok().flatten().is_some_and(|chat| self.get(&chat.device_id).is_some())
    }

    pub(crate) fn wake(&self, ws: &WorkspaceHost, chat: &str) {
        let Some(chat) = ws.chat(chat).ok().flatten() else { return };
        let id = chat.device_id;
        let Some(record) = self.get(&id) else { return };
        lock(&self.inner.idle).insert(id.clone(),std::time::Instant::now());
        if record.state != SandboxState::Stopped && !(record.provider == BoxProvider::Cubicle && record.state == SandboxState::Running) { return; }
        let keeper = self.clone();
        let ws = ws.clone();
        tokio::spawn(async move { keeper.wake_once(&ws, &id).await });
    }

    pub(crate) async fn wake_once(&self, ws: &WorkspaceHost, id: &str) {
        let _ = self.wake_for_action(ws, id).await;
    }

    pub(crate) async fn wake_for_action(&self, ws: &WorkspaceHost, id: &str) -> Result<bool, String> {
        let _guard = self.machine(id).lock_owned().await;
        let record = self.get(id).ok_or("There is no such Box any more.")?;
        if self.pending_removal(id) || self.runtime().is_ok_and(|rt| rt.deleting(id)) {
            return Err("This Box is being removed.".into());
        }
        let paused = match (record.provider, record.state, self.runtime()) {
            (BoxProvider::Cubicle, SandboxState::Running, Ok(rt)) => match rt.cubicle.running(id).await {
                Ok(running) => !running,
                Err(_) => {
                    self.publish();
                    return Err("Wavex couldn't check whether this Box is running.".into());
                }
            },
            _ => false,
        };
        let start = paused || record.state == SandboxState::Stopped;
        if start {
            self.act_locked(ws, id, SandboxAction::Start).await
                .map_err(|_| "Wavex couldn't start this Box to run the action.")?;
        } else if record.state != SandboxState::Running {
            return Err("This Box isn't ready to run project actions.".into());
        }
        lock(&self.inner.idle).insert(id.to_owned(), std::time::Instant::now());
        Ok(start)
    }

    async fn recover(&self) {
        let Ok(rt) = self.runtime() else { return };
        for r in self.list().into_iter().filter(|r| r.state == SandboxState::Stopped && rt.seeded(&r.device_id)) {
            let id = &r.device_id;
            let _guard = self.machine(id).lock_owned().await;
            if !self.get(id).is_some_and(|r| r.state == SandboxState::Stopped) { continue; }
            let running = match r.provider {
                BoxProvider::Local => rt.local_running(id).await,
                BoxProvider::Cubicle => rt.cubicle.running(id).await,
            };
            if running.is_err() { self.publish(); }
            if running == Ok(true) {
                match rt.resume(id,r.provider,false).await {
                    Ok(()) => self.set(id,SandboxState::Running,None),
                    Err(error) => self.set(id,SandboxState::Failed,Some(error)),
                };
            }
        }
    }

    pub(crate) async fn maintain(&self, ws: &WorkspaceHost) {
        use std::time::{Instant,Duration};
        let runtime = self.runtime().ok();
        let sessions = ws.read_sessions();
        let mut idle = Vec::new();
        for r in self.list() {
            let id = &r.device_id;
            let chat = r.chat_id.as_deref().and_then(|c| ws.chat(c).ok().flatten());
            if self.pending_removal(id) {
                let Ok(guard) = self.machine(id).try_lock_owned() else { continue };
                let keeper = self.clone();
                let ws = ws.clone();
                tokio::spawn(async move {
                    let _guard = guard;
                    if keeper.get(&r.device_id).is_some() {
                        keeper.remove(&ws, &r).await;
                    }
                });
                continue;
            }
            let Some(rt) = runtime else { continue };
            if chat.is_none() && r.chat_id.as_deref().is_some_and(|c| ws.chat_deleted(c)) {
                if rt.deleting(id) { continue; }
                let keeper = self.clone();
                let ws = ws.clone();
                tokio::spawn(async move {
                    let _ = keeper.delete_box(&ws, &r.device_id).await;
                });
                continue;
            }
            let Ok(guard) = self.machine(id).try_lock_owned() else { continue };
            let Some(r) = self.get(id) else { continue };
            if r.state != SandboxState::Running { continue; }
            let archived = chat.as_ref().is_some_and(|c| c.archived);
            let busy = rt.links.active_connections(id) > 0 || sessions.as_ref().map_or(true,|rows| rows.iter().any(|s|
                &s.device_id == id && (s.status == wavex_proto::SessionStatus::Working || s.running_subagents > 0
                    || s.terminal_activity.is_some() || !s.background_tasks.is_empty())));
            if busy && !archived {
                lock(&self.inner.idle).insert(id.clone(),Instant::now());
                continue;
            }
            let elapsed = lock(&self.inner.idle).entry(id.clone()).or_insert_with(Instant::now).elapsed();
            if archived || elapsed >= Duration::from_secs(60 * u64::from(rt.settings().idle_minutes)) {
                let keeper = self.clone();
                let rt = rt.clone();
                tokio::spawn(async move {
                    let _guard = guard;
                    let id = &r.device_id;
                    if !archived && r.provider == BoxProvider::Local && !rt.quiesce(id).await {
                        lock(&keeper.inner.idle).insert(id.clone(), Instant::now());
                        return;
                    }
                    match rt.halt(id, r.provider, false).await {
                        Ok(()) => { keeper.set(id, SandboxState::Stopped, None); }
                        Err(_) => keeper.publish(),
                    }
                });
            } else if r.provider == BoxProvider::Local {
                idle.push(chat.and_then(|c| c.title).or(r.agent_id).unwrap_or_else(|| id.clone()));
            }
        }
        if let Some(rt) = runtime { *lock(&rt.idle_names) = idle; }
    }
}
