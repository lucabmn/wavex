mod extras;
mod git;
pub(crate) mod grants;
mod seed;
mod wire;
#[cfg(test)]
mod tests;

use crate::boxes::link_api::{BoxEndpoint, BoxLinks, BoxSeed};
use std::{collections::HashMap, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream},
    net::{TcpListener, TcpStream},
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;
use wavex_preview::{PreviewService, mux::{BoxIo, Connector, Mux}};

async fn write_bytes(io: &mut impl wavex_preview::mux::Io, bytes: &[u8]) -> anyhow::Result<()> {
    io.write_u64(bytes.len() as u64).await?;
    io.write_all(bytes).await?;
    Ok(())
}

async fn read_bytes(io: &mut impl wavex_preview::mux::Io, max: u64) -> anyhow::Result<Vec<u8>> {
    let n = io.read_u64().await?;
    anyhow::ensure!(n <= max, "Box message too large.");
    let mut bytes = vec![0; n as usize];
    io.read_exact(&mut bytes).await?;
    Ok(bytes)
}

struct Session {
    notice: Option<String>,
    stop: CancellationToken,
    current: Option<Mux>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

type Sessions = Mutex<HashMap<String, Session>>;

pub struct Links {
    sessions: Arc<Sessions>,
    previews: PreviewService,
    source: Arc<dyn grants::Source>,
    home: PathBuf,
    data: PathBuf,
    login: Option<Arc<dyn git::Login>>,
}

impl Links {
    #[cfg(not(test))]
    pub fn new(previews: PreviewService, accounts: crate::AgentAccounts) -> Self {
        Self {
            sessions: Default::default(), previews, data: accounts.box_root(),
            source: accounts.box_source(), home: crate::repos::home_dir(),
            login: Some(Arc::new(git::SystemLogin)),
        }
    }

    #[cfg(test)]
    pub fn new(previews: PreviewService, _: crate::AgentAccounts) -> Self {
        Self {
            sessions: Default::default(), previews, source: Arc::new(grants::Empty),
            home: PathBuf::new(), data: PathBuf::new(), login: None,
        }
    }

    async fn start(&self, device: &str, endpoint: BoxEndpoint, secret: [u8;32], carry: bool, seed: Option<BoxSeed>) -> Result<(), String> {
        let stop = CancellationToken::new();
        let guard = stop.clone().drop_guard();
        let catalog = self.previews.catalog().clone();
        {
            let mut sessions = self.sessions.lock().unwrap();
            sessions.insert(device.into(), Session { notice: None, stop: stop.clone(), current: None });
            catalog.set_box_link(device, None);
        }
        let cancelled = "The Box connection was cancelled.";
        let setup = async {
            let mux = timeout(Duration::from_secs(90), async {
                loop {
                    if let Ok(link) = wire::dial(&endpoint, &secret, &stop).await { break link; }
                    sleep(Duration::from_secs(1)).await;
                }
            }).await.map_err(|_| "Could not connect to the Box. Try starting it again.")?;
            let saved = self.data.join(device).join("git-hosts");
            let persist = self.data.is_absolute() && wavex_proto::valid_sandbox_device_id(device);
            let result = if let Some(seed) = &seed {
                let result = timeout(Duration::from_secs(900), seed::send(&mux, seed, &self.home, self.login.as_deref()))
                    .await.map_err(|_| "Copying the project to the Box took too long.")?
                    .map_err(seed::explain)?;
                if persist {
                    let bytes = serde_json::to_vec(&result.hosts).map_err(|_| "Could not save the project remote hosts.")?;
                    tokio::task::spawn_blocking(move || crate::runner::write_private_atomic(&saved, &bytes))
                        .await.map_err(|_| "Could not save the project remote hosts.")?
                        .map_err(|_| "Could not save the project remote hosts.")?;
                }
                result
            } else {
                let mut result = seed::Outcome::default();
                if carry && persist && let Ok(bytes) = tokio::fs::read(saved).await {
                    result.hosts = serde_json::from_slice(&bytes).unwrap_or_default();
                }
                result
            };
            Ok::<_,String>((mux,result))
        };
        let (mux,result) = tokio::select! {
            _ = stop.cancelled() => return Err(cancelled.into()),
            result = setup => result?,
        };
        {
            let mut sessions = self.sessions.lock().unwrap();
            let session = sessions.get_mut(device).filter(|_| !stop.is_cancelled()).ok_or(cancelled)?;
            session.current = Some(mux.clone());
            session.notice = result.notice();
            catalog.set_box_link(device, Some(mux.clone()));
            guard.disarm();
        }
        let sessions = Arc::downgrade(&self.sessions);
        let source = self.source.clone();
        let login = if carry { self.login.clone() } else { None };
        let device = device.to_owned();
        let mut git_due = tokio::time::Instant::now();
        if seed.is_some() { git_due += git::GIT_INTERVAL; }
        tokio::spawn(async move {
            let mut link = mux;
            let run = async {
                let mut delay = 1;
                loop {
                    let started = tokio::time::Instant::now();
                    tokio::select! {
                        _ = link.closed() => {}
                        _ = grants::serve(&link, source.clone(), carry) => {}
                        _ = git::refresh(&link, &result.hosts, login.as_deref(), &mut git_due) => {}
                        _ = heartbeat(&link) => {}
                    }
                    link.close();
                    if started.elapsed() > Duration::from_secs(90) { delay = 1; }
                    loop {
                        sleep(Duration::from_secs(delay)).await;
                        delay = (2 * delay).min(60);
                        if let Ok(next) = wire::dial(&endpoint, &secret, &stop).await {
                            let Some(sessions) = sessions.upgrade() else { return };
                            let mut sessions = sessions.lock().unwrap();
                            let Some(session) = sessions.get_mut(&device).filter(|_| !stop.is_cancelled()) else { return };
                            link = next;
                            session.current = Some(link.clone());
                            catalog.set_box_link(&device, Some(link.clone()));
                            break;
                        }
                    }
                }
            };
            tokio::select! { _ = stop.cancelled() => {}, _ = run => {} }
        });
        Ok(())
    }
}

async fn heartbeat(mux: &Mux) -> anyhow::Result<()> {
    loop {
        sleep(Duration::from_secs(15)).await;
        let mut ping = mux.open("health", false).await?;
        ping.shutdown().await?;
        anyhow::ensure!(timeout(Duration::from_secs(10), ping.read_u8()).await?? == 1, "The Box stopped answering.");
    }
}

#[async_trait::async_trait]
impl BoxLinks for Links {
    async fn seed(&self, device: &str, endpoint: BoxEndpoint, secret: [u8;32], seed: BoxSeed) -> Result<(), String> {
        self.start(device, endpoint, secret, seed.carry_logins, Some(seed)).await
    }

    async fn attach(&self, device: &str, endpoint: BoxEndpoint, secret: [u8;32], carry: bool) -> Result<(), String> {
        self.start(device, endpoint, secret, carry, None).await
    }

    async fn detach(&self, device: &str) {
        let mut sessions = self.sessions.lock().unwrap();
        if let Some(session) = sessions.remove(device) {
            session.stop.cancel();
            self.previews.catalog().set_box_link(device, None);
        }
    }

    fn notice(&self, device: &str) -> Option<String> {
        self.sessions.lock().unwrap().get(device)?.notice.clone()
    }

    fn active_connections(&self, device: &str) -> usize {
        self.sessions.lock().unwrap().get(device)
            .and_then(|s| s.current.clone()).map_or(0, |mux| mux.tcp_connections())
    }
}

struct Guest {
    previews: PreviewService,
    home: PathBuf,
    target: PathBuf,
    parent: grants::Parent,
    installing: tokio::sync::Mutex<()>,
}

#[async_trait::async_trait]
impl Connector for Guest {
    async fn connect(&self, service: &str) -> anyhow::Result<BoxIo> {
        if let Some(target) = service.strip_prefix("tcp:") {
            if let Ok(port) = target.parse::<u16>() {
                return Ok(Box::new(wavex_preview::ports::connect_loopback(port).await?));
            }
            return self.previews.box_socket(target).await;
        }
        anyhow::bail!("Unknown Box service.")
    }
}

impl Guest {
    async fn git_credentials(&self, stream: &mut DuplexStream) -> anyhow::Result<u8> {
        let data = read_bytes(stream, 4*1024*1024).await?;
        let _lock = self.installing.lock().await;
        let home = self.home.clone();
        tokio::task::spawn_blocking(move || git::update(&home, serde_json::from_slice(&data)?)).await??;
        Ok(1)
    }
}

struct GuestConnector(Arc<Guest>);

#[async_trait::async_trait]
impl Connector for GuestConnector {
    async fn connect(&self, service: &str) -> anyhow::Result<BoxIo> {
        let guest = self.0.clone();
        if !matches!(service, "seed" | "grants" | "grants:git" | "health") {
            return guest.connect(service).await;
        }
        let (client, mut server) = tokio::io::duplex(65536);
        let service = service.to_owned();
        tokio::spawn(async move {
            if service == "seed" {
                let _lock = guest.installing.lock().await;
                let (status, skipped) = seed::receive(&mut server, &guest.home, &guest.target).await.unwrap_or((0,None));
                let _ = server.write_u8(status).await;
                if let Some(index) = skipped { let _ = server.write_u32(index).await; }
                let _ = server.shutdown().await;
                return;
            }
            let result = match service.as_str() {
                "grants" => guest.parent.receive(&mut server).await.map(|_| 1),
                "grants:git" => guest.git_credentials(&mut server).await,
                _ => Ok(1),
            };
            let _ = server.write_u8(result.unwrap_or(0)).await;
            let _ = server.shutdown().await;
        });
        Ok(Box::new(client))
    }
}

pub(crate) use grants::Parent;

#[cfg(not(test))]
pub(crate) fn listen(previews: PreviewService, broker: &crate::credentials::CredentialBroker) {
    let Some(parent) = broker.parent() else { return };
    let Some(port) = std::env::var("WAVEX_BOX_LINK_PORT").ok().and_then(|s| s.parse::<u16>().ok()) else { return };
    let Some(file) = std::env::var_os("WAVEX_BOX_LINK_SECRET_FILE") else { return };
    let guest = Arc::new(GuestConnector(Arc::new(Guest {
        previews, home: broker.config().home.clone(),
        target: std::env::var_os("WAVEX_CLOUD_PATH").map(PathBuf::from).unwrap_or_default(),
        parent, installing: Default::default(),
    })));
    tokio::spawn(async move {
        let Ok(bytes) = std::fs::read(file) else { return };
        let Ok(secret) = <[u8;32]>::try_from(bytes) else { return };
        let Ok(listener) = TcpListener::bind(("0.0.0.0", port)).await else { return };
        serve(listener, secret, guest, CancellationToken::new()).await;
    });
}

async fn serve(listener: TcpListener, secret: [u8;32], guest: Arc<dyn Connector>, stop: CancellationToken) {
    let slots = Arc::new(tokio::sync::Semaphore::new(16));
    let active = Arc::new(Mutex::new(None::<Mux>));
    loop {
        let accepted = tokio::select! { _ = stop.cancelled() => return, v = listener.accept() => v };
        let (stream, _) = match accepted {
            Ok(pair) => pair,
            Err(error) => {
                tracing::warn!(%error, "Could not accept a Box connection. Retrying.");
                sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        let active = active.clone();
        let Ok(slot) = slots.clone().try_acquire_owned() else { continue };
        let guest = guest.clone();
        let stop = stop.child_token();
        tokio::spawn(async move {
            let connection = wire::accept(stream, &secret, guest, stop).await;
            drop(slot);
            if let Ok(link) = connection {
                if let Some(old) = active.lock().unwrap().replace(link) { old.close(); }
            }
        });
    }
}
