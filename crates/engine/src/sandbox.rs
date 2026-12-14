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
        atomic::{AtomicBool, Ordering},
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
    /// Whether this computer can run a machine now, and if not, why.
    async fn check(&self) -> Result<(), String>;
    /// Makes the machine and starts it.
    async fn create(&self, spec: &SandboxSpec) -> Result<(), String>;
    /// Starts a machine that was stopped; one that runs already stays so.
    async fn start(&self, device_id: &str) -> Result<(), String>;
    /// Stops a machine and keeps its disk; one that is stopped stays so.
    async fn stop(&self, device_id: &str) -> Result<(), String>;
    /// Deletes a machine and its disk. One that is gone already is no error.
    async fn delete(&self, device_id: &str) -> Result<(), String>;
}

/// The provider of a build that has none for its platform.
pub struct NoProvider;

#[async_trait]
impl SandboxProvider for NoProvider {
    async fn check(&self) -> Result<(), String> {
        Err("This version of Wavex can't run sandboxes on this computer yet".into())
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
        if let Some(why) = lock(&self.fail_create).take() {
            return Err(why);
        }
        lock(&self.machines).insert(spec.device_id.clone(), true);
        lock(&self.folders).insert(spec.device_id.clone(), spec.folder.clone());
        Ok(())
    }
    async fn start(&self, device_id: &str) -> Result<(), String> {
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
    async fn delete(&self, device_id: &str) -> Result<(), String> {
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

#[async_trait]
impl SandboxEdge for CloudEdge {
    async fn issue(&self, device_id: &str, parent_device_id: &str, agent_id: &str) -> Result<String, String> {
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
    /// One change to the machines at a time: two reconciles side by side
    /// would each make an agent its machine.
    working: tokio::sync::Mutex<()>,
    /// Whether the machines kept as running were started since this engine
    /// did: a computer that restarted took them down with it.
    started: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether `agent` is one this computer runs a machine for.
fn wants_machine(agent: &Agent, device_id: &str) -> bool {
    agent.place == AgentPlace::Sandbox && agent.home_device_id == device_id
}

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
        // Wavex stopped while one was being made: what exists of it is
        // unknown, so it is the person's to try again.
        for record in records.iter_mut().filter(|record| record.state == SandboxState::Creating) {
            record.state = SandboxState::Failed;
            record.error = Some("Wavex stopped while this sandbox was being made".into());
        }
        Self {
            inner: Arc::new(Inner {
                path,
                data_dir: data_dir.to_owned(),
                device_id: device_id.to_owned(),
                provider,
                edge,
                changed: watch::channel(SandboxesState { unavailable: None, sandboxes: records.clone() }).0,
                records: Mutex::new(records),
                unavailable: Mutex::new(None),
                working: tokio::sync::Mutex::new(()),
                started: AtomicBool::new(false),
            }),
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
            record.error = error;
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
        let _one = self.inner.working.lock().await;
        let unavailable = self.inner.provider.check().await.err();
        if *lock(&self.inner.unavailable) != unavailable {
            *lock(&self.inner.unavailable) = unavailable.clone();
            self.publish();
        }
        if complete {
            for record in self.list() {
                if !agents.iter().any(|agent| agent.id == record.agent_id) {
                    self.remove(workspace, &record).await;
                }
            }
        }
        if unavailable.is_some() {
            return;
        }
        let here = &self.inner.device_id;
        // A computer that restarted took its machines down with it.
        if !self.inner.started.swap(true, Ordering::SeqCst) {
            for record in self.list().into_iter().filter(|record| record.state == SandboxState::Running) {
                let rests = agents.iter().any(|agent| agent.id == record.agent_id && agent.archived);
                if !rests && let Err(error) = self.inner.provider.start(&record.device_id).await {
                    self.set(&record.device_id, SandboxState::Failed, Some(error));
                }
            }
        }
        for agent in agents.iter().filter(|agent| wants_machine(agent, here)) {
            let kept = self.list().into_iter().find(|record| record.agent_id == agent.id);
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
                agent_id: agent.id.clone(),
                state: SandboxState::Creating,
                error: None,
                created_at: now_ms(),
            })
        });
        let made = async {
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
        let _ = self.inner.provider.delete(&record.device_id).await;
        match self.inner.edge.revoke(&record.device_id).await {
            Ok(()) => {
                tracing::info!(sandbox = %record.device_id, "sandbox: removed");
                // A device nobody can reach any more is no device: its row
                // goes with it, from every list.
                if let Err(error) = workspace.delete_device(&record.device_id) {
                    tracing::warn!(sandbox = %record.device_id, %error, "sandbox: its device row stayed");
                }
                self.update(|records| records.retain(|kept| kept.device_id != record.device_id));
            }
            Err(error) => {
                tracing::warn!(sandbox = %record.device_id, %error, "sandbox: the edge wasn't told it is gone");
                self.set(&record.device_id, SandboxState::Failed, Some(error));
            }
        }
    }

    /// What the person asks of one machine.
    pub async fn act(&self, workspace: &WorkspaceHost, device_id: &str, action: SandboxAction) -> Result<Sandbox, String> {
        let _one = self.inner.working.lock().await;
        let record = self.get(device_id).ok_or("This computer runs no such sandbox")?;
        let gone = || "That sandbox is gone".to_owned();
        match action {
            SandboxAction::Stop => {
                self.inner.provider.stop(device_id).await?;
                self.set(device_id, SandboxState::Stopped, None).ok_or_else(gone)
            }
            SandboxAction::Start | SandboxAction::Retry => {
                let agent = workspace.agent(&record.agent_id).ok_or("Its agent is gone")?;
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
        Sandbox { device_id: device.into(), agent_id: "research".into(), state, error: None, created_at: 1 }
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
        assert_eq!(listed[0], kept[0]);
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
