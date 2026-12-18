pub mod link_api;
mod local;
mod cubicle;

use async_trait::async_trait;
use link_api::{BoxEndpoint, BoxLinks, BoxSeed};
use serde_json::{Value, json};
use std::{path::{Path, PathBuf}, sync::{Arc, Mutex}, time::Duration};
use wavex_proto::{BoxProvider, BoxSettings, BoxStep, Sandbox, CubicleState};
use crate::sandbox::{SandboxEdge, SandboxProvider, SandboxSpec};

const PORT: u16 = 49381;
const ENROLLMENT: &str = include_str!("enrollment.py");
const ENROLLMENT_CHECK: &str = "Wavex couldn't check whether the Box joined your workspace.";

fn enrollment_error(status: u64) -> Option<&'static str> {
    match status {
        10 => Some("The Box couldn't finish joining your workspace."),
        11 => Some("The workspace service was unavailable when the Box tried to join."),
        12 => Some("The workspace refused to let this Box join, so try again to renew its invitation."),
        13 => Some("The Box couldn't reach your workspace to join it."),
        _ => None,
    }
}

const SAVE: &str = "Wavex couldn't save the Box settings.";
const MISSING: &str = "The Box information is missing on this computer.";

fn scripts() -> [(&'static str, String); 3] {
    [
        ("/tmp/prepare", include_str!("prepare.sh").replace('\r',"")),
        ("/tmp/install", include_str!("install.sh").replace('\r',"")),
        ("/tmp/supervise.py", include_str!("supervise.py").replace('\r',"")),
    ]
}

fn private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    crate::runner::write_private_atomic(path, bytes).map_err(|_| SAVE.into())
}

pub(crate) fn cpu_limit() -> usize {
    (std::thread::available_parallelism().map_or(1, usize::from) / 2).max(1)
}

pub(crate) fn memory_limit() -> u64 {
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    let total = system.total_memory() >> 20;
    (total.saturating_sub((total / 8).max(1024)) / 256) * 256
}

fn carry(settings: &BoxSettings, provider: BoxProvider) -> (bool, bool) {
    let logins = provider == BoxProvider::Local || settings.carry_logins_to_cubicle;
    (settings.carry_env_files && logins, logins)
}

pub(crate) struct Runtime {
    root: PathBuf,
    edge: String,
    actions: crate::project_actions::ProjectActionsStore,
    build: tokio::sync::Mutex<()>,
    cancellation: Mutex<std::collections::HashMap<String, tokio_util::sync::CancellationToken>>,
    settings: Mutex<BoxSettings>,
    pub links: Arc<dyn BoxLinks>,
    pub cubicle: cubicle::Cubicle,
    pub progress: Mutex<(Option<BoxStep>, Option<String>)>,
    pub idle_names: Mutex<Vec<String>>,
}

impl Runtime {
    pub fn new(data: &Path, edge: String, actions: crate::project_actions::ProjectActionsStore, links: Arc<dyn BoxLinks>) -> Self {
        let root = data.join("boxes");
        let settings = std::fs::read(root.join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or(BoxSettings { cpus: cpu_limit().min(4), memory_mb: 4096, idle_minutes: 30,
                carry_env_files: true, carry_logins_to_cubicle: false });
        Self { actions, cancellation: Default::default(), cubicle: cubicle::Cubicle::new(root.join("cubicle")), root, edge, links, settings: Mutex::new(settings),
            build: Default::default(), progress: Default::default(), idle_names: Default::default() }
    }

    fn cancellation(&self, id: &str) -> tokio_util::sync::CancellationToken {
        self.cancellation.lock().unwrap().entry(id.into()).or_default().clone()
    }

    pub fn deleting(&self, id: &str) -> bool { self.cancellation(id).is_cancelled() }

    pub fn finish_delete(&self, id: &str) {
        self.cancellation.lock().unwrap().remove(id);
    }

    pub fn settings(&self) -> BoxSettings { self.settings.lock().unwrap().clone() }

    pub fn configure(&self, settings: BoxSettings) -> Result<(), String> {
        let limit = memory_limit();
        if settings.memory_mb > limit {
            return Err(format!("Choose at most {limit} MB to leave enough memory for this computer."));
        }
        if !(1..=cpu_limit()).contains(&settings.cpus) || settings.memory_mb < 512 || settings.idle_minutes == 0 {
            return Err(format!("Choose 1 to {} CPUs, at least 512 MB and at least one idle minute.", cpu_limit()));
        }
        let mut current = self.settings.lock().unwrap();
        private(&self.root.join("settings.json"), &serde_json::to_vec(&settings).map_err(|_| SAVE)?)?;
        *current = settings;
        Ok(())
    }

    fn memory(&self, mb: u64) -> Result<(), String> {
        let mut system = sysinfo::System::new();
        system.refresh_memory();
        if (system.available_memory() >> 20) < mb.saturating_add(512) {
            let names = self.idle_names.lock().unwrap().join(", ");
            return Err(if names.is_empty() { "There isn't enough free memory for another Box.".into() }
                else { format!("There isn't enough free memory. Stop an idle Box first. Idle Boxes include {names}.") });
        }
        Ok(())
    }

    pub fn dir(&self, id: &str) -> PathBuf {
        assert!(wavex_proto::valid_sandbox_device_id(id));
        self.root.join(id)
    }

    pub fn remember(&self, id: &str, carry: bool) -> Result<(), String> {
        private(&self.dir(id).join("changes"), &[carry as u8])
    }

    pub fn seeded(&self, id: &str) -> bool { self.dir(id).join("ready").is_file() }

    fn logins(&self, provider: BoxProvider) -> bool {
        carry(&self.settings(), provider).1
    }

    async fn endpoint(&self, id: &str, provider: BoxProvider) -> Result<BoxEndpoint, String> {
        if provider == BoxProvider::Cubicle { return self.cubicle.preview(id).await; }
        let port = std::fs::read_to_string(self.dir(id).join("port")).ok()
            .and_then(|s| s.parse::<u16>().ok()).ok_or(MISSING)?;
        Ok(BoxEndpoint::Tcp(([127,0,0,1],port).into()))
    }

    pub async fn make(&self, record: &Sandbox, enroll: String, project: Option<BoxSeed>,
        agent: Option<(&Path, &str)>, progress: &(dyn Fn(BoxStep) + Sync)) -> Result<(), String> {
        use ring::rand::{SystemRandom, SecureRandom};
        let id = &record.device_id;
        let mut secret = [0;32];
        SystemRandom::new().fill(&mut secret).map_err(|_| "Couldn't secure this Box.")?;
        private(&self.dir(id).join("link"), &secret)?;
        let origin = match record.provider {
            BoxProvider::Local => local::edge(&self.edge)?,
            BoxProvider::Cubicle => self.edge.clone(),
        };
        let mut vars = json!({"WAVEX_RUNNER_ENROLL":enroll,"WAVEX_EDGE_URL":origin,
            "WAVEX_BOX_LINK_PORT":PORT.to_string(),"WAVEX_CLOUD_ACCOUNT":id});
        if let Some(seed) = &project {
            if let Some(space) = &record.space_id {
                let setup = self.actions.setup_action(space,&seed.space_path).map_err(|_| "Couldn't read the project setup action.")?;
                vars["setup"] = json!(setup);
            }
            vars["WAVEX_CLOUD_CHAT"] = json!(record.chat_id);
            vars["WAVEX_CLOUD_PATH"] = json!(seed.guest_path);
            if let Some(branch) = &seed.branch { vars["WAVEX_CLOUD_BRANCH"] = json!(branch); }
        }
        let session = serde_json::to_vec(&vars).map_err(|_| SAVE)?;
        progress(BoxStep::Machine);
        match record.provider {
            BoxProvider::Local => {
                if record.state == wavex_proto::SandboxState::Creating || !self.local_exists(id).await? {
                    let port = std::net::TcpListener::bind(("127.0.0.1",0)).and_then(|s| s.local_addr())
                        .map_err(|_| "No local port is available for this Box.")?.port();
                    private(&self.dir(id).join("port"),port.to_string().as_bytes())?;
                    self.local_create(id,port,agent).await?;
                }
                self.local_install_session(id, &session, &secret).await?;
                private(&self.dir(id).join("provisioned"), b"1")?;
                self.local_start(id).await?;
            }
            BoxProvider::Cubicle => {
                let path = self.cubicle.create(id,&session,&secret,&self.edge).await?;
                private(&self.dir(id).join("provisioned"), b"1")?;
                self.cubicle.launch(&path).await?;
            }
        }
        self.seed(record, project, secret, progress).await
    }

    // Older versions launched the supervisor before writing the host marker.
    pub async fn recover_provisioned(&self, record: &Sandbox) -> Result<bool, String> {
        let id = &record.device_id;
        let found = match record.provider {
            BoxProvider::Local => self.local_provisioned(id).await?,
            BoxProvider::Cubicle => self.cubicle.provisioned(id).await?,
        };
        if found { private(&self.dir(id).join("provisioned"), b"1")?; }
        Ok(found)
    }

    pub async fn retry_seed(&self, record: &Sandbox, project: BoxSeed, edge: &dyn SandboxEdge, parent: &str,
        progress: &(dyn Fn(BoxStep) + Sync)) -> Result<(), String> {
        let id = &record.device_id;
        let key = std::fs::read(self.dir(id).join("link")).map_err(|_| MISSING)?.try_into().map_err(|_| MISSING)?;
        match record.provider {
            BoxProvider::Local => self.local_retry(id, edge, parent).await?,
            BoxProvider::Cubicle => self.cubicle.retry(id, edge, parent).await?,
        }
        self.seed(record, Some(project), key, progress).await
    }

    async fn seed(&self, record: &Sandbox, project: Option<BoxSeed>, secret: [u8;32],
        progress: &(dyn Fn(BoxStep) + Sync)) -> Result<(), String> {
        let id = &record.device_id;
        let cancellation = self.cancellation(id);
        tokio::select! {
            biased;
            _ = cancellation.cancelled() => return Err("The Box was deleted.".into()),
            result = self.connect(record, project, secret, progress) => {
                if let Err(error) = result {
                    let check = async {
                        match record.provider {
                            BoxProvider::Local => self.local_enrollment(id).await,
                            BoxProvider::Cubicle => self.cubicle.enrollment(id).await,
                        }
                    };
                    let status = tokio::select! {
                        _ = cancellation.cancelled() => return Err("The Box was deleted.".into()),
                        result = tokio::time::timeout(Duration::from_secs(10), check) => result.ok().and_then(Result::ok),
                    };
                    return Err(status.and_then(enrollment_error).map(str::to_owned).unwrap_or(error));
                }
            },
        }
        private(&self.dir(id).join("ready"), b"1")
    }

    async fn connect(&self, record: &Sandbox, project: Option<BoxSeed>, secret: [u8;32],
        progress: &(dyn Fn(BoxStep) + Sync)) -> Result<(), String> {
        let id = &record.device_id;
        progress(BoxStep::Engine);
        let endpoint = self.endpoint(id,record.provider).await?;
        if let Some(mut seed) = project {
            progress(BoxStep::Project);
            seed.carry_changes = std::fs::read(self.dir(id).join("changes")).map_err(|_| MISSING)? == [1];
            (seed.carry_env, seed.carry_logins) = carry(&self.settings(), record.provider);
            self.links.seed(id,endpoint,secret,seed).await?;
        } else {
            self.links.attach(id,endpoint,secret,true).await?;
        }
        Ok(())
    }

    pub async fn resume(&self, id: &str, provider: BoxProvider, start: bool) -> Result<(), String> {
        let key = std::fs::read(self.dir(id).join("link")).map_err(|_| MISSING)?.try_into().map_err(|_| MISSING)?;
        if start {
            match provider {
                BoxProvider::Local => self.local_start(id).await?,
                BoxProvider::Cubicle => self.cubicle.start(id).await?,
            }
        }
        self.links.attach(id,self.endpoint(id,provider).await?,key,self.logins(provider)).await
    }

    pub async fn halt(&self, id: &str, provider: BoxProvider, delete: bool) -> Result<(), String> {
        match provider {
            BoxProvider::Local if delete => self.local_delete(id).await?,
            BoxProvider::Local => self.local_stop(id).await?,
            BoxProvider::Cubicle => self.cubicle.halt(id,delete).await?,
        }
        self.links.detach(id).await;
        if delete && self.dir(id).exists() {
            std::fs::remove_dir_all(self.dir(id)).map_err(|_| SAVE)?;
        }
        Ok(())
    }
}

#[async_trait]
impl SandboxProvider for Runtime {
    async fn interrupt_seed(&self, id: &str) {
        self.cancellation(id).cancel();
        self.links.detach(id).await;
    }

    async fn check(&self) -> Result<(), String> { self.available() }
    async fn create(&self, spec: &SandboxSpec) -> Result<(), String> {
        if !self.prepared() { self.prepare(&|_| {}).await?; }
        let record = Sandbox { device_id: spec.device_id.clone(), agent_id: Some(spec.agent_id.clone()),
            chat_id: None, space_id: None, provider: BoxProvider::Local, state: wavex_proto::SandboxState::Creating,
            step: None, error: None, created_at: crate::now_ms() };
        self.make(&record,spec.enroll.clone(),None,Some((&spec.folder,&spec.agent_id)),&|_| {}).await
    }
    async fn start(&self, id: &str) -> Result<(), String> { self.resume(id,BoxProvider::Local,true).await }
    async fn stop(&self, id: &str) -> Result<(), String> { self.halt(id,BoxProvider::Local,false).await }
    async fn delete(&self, id: &str) -> Result<(), String> { self.halt(id,BoxProvider::Local,true).await }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct PendingSeed {
        entered: tokio::sync::Notify,
        detached: std::sync::atomic::AtomicBool,
    }

    #[async_trait]
    impl BoxLinks for PendingSeed {
        async fn seed(&self, _: &str, _: BoxEndpoint, _: [u8; 32], _: BoxSeed) -> Result<(), String> {
            self.entered.notify_one();
            std::future::pending().await
        }
        async fn attach(&self, _: &str, _: BoxEndpoint, _: [u8; 32], _: bool) -> Result<(), String> {
            unreachable!()
        }
        async fn detach(&self, _: &str) {
            self.detached.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        fn active_connections(&self, _: &str) -> usize { 0 }
    }

    fn runtime(root: &Path, links: Arc<PendingSeed>) -> Runtime {
        Runtime::new(root, String::new(), crate::project_actions::ProjectActionsStore::open(root).unwrap(), links)
    }

    #[test]
    fn boxes_reject_memory_above_the_advertised_limit() {
        let temp = tempfile::tempdir().unwrap();
        let rt = runtime(temp.path(), Default::default());
        let mut settings = rt.settings();
        settings.memory_mb = memory_limit() + 1;
        assert!(rt.configure(settings).unwrap_err().contains(&memory_limit().to_string()));
        assert!(!rt.root.join("settings.json").exists());
    }

    #[tokio::test]
    async fn boxes_cancel_in_flight_or_not_yet_started_seeding() {
        let temp = tempfile::tempdir().unwrap();
        let links = Arc::new(PendingSeed::default());
        let rt = runtime(temp.path(), links.clone());
        let record: Sandbox = serde_json::from_str(
            r#"{"deviceId":"sbx-seed","chatId":"chat","state":"creating","createdAt":1}"#
        ).unwrap();
        let id = &record.device_id;
        rt.remember(id, false).unwrap();
        private(&rt.dir(id).join("port"), b"5001").unwrap();
        let project = BoxSeed { space_path: temp.path().into(), branch: None, carry_changes: false,
            carry_env: false, carry_logins: false, guest_path: "/home/wavex/project".into() };
        tokio::time::timeout(Duration::from_secs(2), async {
            let (result, ()) = tokio::join!(
                rt.seed(&record, Some(project.clone()), [0;32], &|_| {}),
                async {
                    links.entered.notified().await;
                    rt.interrupt_seed(id).await;
                }
            );
            assert!(result.is_err());
            assert!(rt.seed(&record, Some(project), [0;32], &|_| {}).await.is_err());
        }).await.unwrap();
        assert!(links.detached.load(std::sync::atomic::Ordering::SeqCst));
        assert!(!rt.seeded(id));
        rt.delete(id).await.unwrap();
        assert!(!rt.dir(id).exists());
    }

    #[test]
    fn boxes_require_both_permissions_before_sending_env_files_to_cubicle() {
        for env in [true, false] {
            for consent in [true, false] {
                let settings = BoxSettings {
                    cpus: 1, memory_mb: 1024, idle_minutes: 30,
                    carry_env_files: env, carry_logins_to_cubicle: consent,
                };
                assert_eq!(carry(&settings, BoxProvider::Local), (env, true));
                assert_eq!(carry(&settings, BoxProvider::Cubicle), (env && consent, consent));
            }
        }
    }
}
