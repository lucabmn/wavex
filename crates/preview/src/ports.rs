//! A port of one of the person's other devices, opened here: what listens on
//! that device's loopback answers at `localhost` on this one.

use crate::{
    login::Opener,
    mux::{BoxIo, Connector},
};
use std::{
    collections::HashMap,
    io::ErrorKind,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio_util::sync::CancellationToken;

pub const SERVICE_PREFIX: &str = "port:";

/// Below the 64 streams a peer connection carries, so a page that opens many
/// sockets still leaves room for a terminal.
const MAX_CONNECTIONS: usize = 48;
/// `localhost` is tried on IPv4 first, and on IPv6 this much later. Not after
/// IPv4 refused: Windows takes two seconds to say so.
const SECOND_FAMILY: Duration = Duration::from_millis(20);

pub fn service_id(port: u16) -> String {
    format!("{SERVICE_PREFIX}{port}")
}

/// Whether the device on the other end is one the person sits at, or a server
/// of theirs. A Box or a Cloud machine runs agents' work and is kept off this
/// computer's ports, though a connection to it carries streams both ways.
pub fn owners_device(peer: Option<&str>) -> bool {
    peer.is_some_and(|peer| {
        !peer.is_empty() && !wavex_proto::is_cloud_device(peer, "") && !wavex_proto::is_sandbox_device(peer)
    })
}

/// Connects to what listens on this device's loopback, on either family.
pub async fn connect_loopback(port: u16) -> std::io::Result<TcpStream> {
    let v4 = TcpStream::connect((Ipv4Addr::LOCALHOST, port));
    let v6 = async {
        tokio::time::sleep(SECOND_FAMILY).await;
        TcpStream::connect((Ipv6Addr::LOCALHOST, port)).await
    };
    let (socket, _) = futures::future::select_ok([
        Box::pin(v4) as futures::future::BoxFuture<'_, std::io::Result<TcpStream>>,
        Box::pin(v6),
    ])
    .await?;
    let _ = socket.set_nodelay(true);
    Ok(socket)
}

/// The side that has the port.
pub struct Host;

#[async_trait::async_trait]
impl Connector for Host {
    async fn connect(&self, service: &str) -> anyhow::Result<BoxIo> {
        self.connect_from(None, service).await
    }
    async fn connect_from(&self, peer: Option<&str>, service: &str) -> anyhow::Result<BoxIo> {
        anyhow::ensure!(
            owners_device(peer),
            "ports here are only reachable from the owner's devices"
        );
        let port = service
            .strip_prefix(SERVICE_PREFIX)
            .and_then(|port| port.parse::<u16>().ok())
            .filter(|port| *port > 0)
            .ok_or_else(|| anyhow::anyhow!("invalid port"))?;
        Ok(Box::new(connect_loopback(port).await?))
    }
}

/// Why a port could not be opened here.
#[derive(Debug)]
pub enum Refusal {
    /// The device could not be reached.
    Unreachable(anyhow::Error),
    /// The device answered, and nothing listens on the port there.
    Closed,
    /// No port could be opened on this computer.
    Local(std::io::Error),
}

/// One port of another device, listening here until the last holder lets go.
pub struct Forward {
    port: u16,
    stop: CancellationToken,
}

impl Drop for Forward {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Forward {
    /// The port to ask for on this computer: the same number, unless something
    /// here already has it.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// A private consumer needs neither the browser's origin nor a second address.
    pub fn private(open: Opener) -> std::io::Result<Self> {
        let listener = listen(Ipv4Addr::LOCALHOST.into(), 0)?;
        let port = listener.local_addr()?.port();
        let stop = CancellationToken::new();
        let slots = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
        tokio::spawn(serve(listener, open, slots, stop.clone()));
        Ok(Self { port, stop })
    }

    pub async fn bind(wanted: u16, open: Opener) -> std::io::Result<Self> {
        let (port, listeners) = match (!served_on_every_address(wanted)).then(|| loopback(wanted)) {
            Some(Ok(bound)) => bound,
            _ => any_loopback()?,
        };
        let stop = CancellationToken::new();
        let slots = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
        for listener in listeners {
            tokio::spawn(serve(listener, open.clone(), slots.clone(), stop.clone()));
        }
        Ok(Self { port, stop })
    }
}

/// Asks again a few times: in a burst the other side may still be clearing the
/// connections before this one away, and nothing has been sent yet.
async fn open_soon(open: &Opener) -> anyhow::Result<BoxIo> {
    for wait in [30, 120] {
        match open().await {
            Ok(remote) => return Ok(remote),
            Err(_) => tokio::time::sleep(Duration::from_millis(wait)).await,
        }
    }
    open().await
}

async fn serve(
    listener: TcpListener,
    open: Opener,
    slots: Arc<tokio::sync::Semaphore>,
    stop: CancellationToken,
) {
    loop {
        let accepted = async {
            let permit = slots.clone().acquire_owned().await.ok()?;
            Some((listener.accept().await, permit))
        };
        let (accepted, permit) = tokio::select! {
            _ = stop.cancelled() => return,
            accepted = accepted => match accepted {
                Some(accepted) => accepted,
                None => return,
            },
        };
        let Ok((mut browser, _)) = accepted else {
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };
        let _ = browser.set_nodelay(true);
        let (open, stop) = (open.clone(), stop.clone());
        tokio::spawn(async move {
            let _permit = permit;
            let carry = async {
                match open_soon(&open).await {
                    Ok(mut remote) => {
                        let _ = tokio::io::copy_bidirectional(&mut browser, &mut remote).await;
                    }
                    Err(error) => tracing::debug!(%error, "a forwarded port did not answer"),
                }
            };
            tokio::select! { _ = stop.cancelled() => {}, _ = carry => {} }
        });
    }
}

/// Whether a server here has the port on `0.0.0.0` or `::`. Windows and macOS
/// let a second one take `127.0.0.1` beside it, which would then answer in its
/// place. Asked by claiming the port the same way for a moment; one taken on
/// the loopback alone is noticed when that is bound.
fn served_on_every_address(port: u16) -> bool {
    let claim = |ip: IpAddr| -> std::io::Result<TcpSocket> {
        let socket = if ip.is_ipv4() { TcpSocket::new_v4()? } else { TcpSocket::new_v6()? };
        // Elsewhere this would allow exactly the doubling asked about.
        #[cfg(unix)]
        socket.set_reuseaddr(true)?;
        socket.bind(SocketAddr::new(ip, port))?;
        Ok(socket)
    };
    let taken = |claimed: std::io::Result<TcpSocket>| {
        claimed.is_err_and(|error| {
            matches!(error.kind(), ErrorKind::AddrInUse | ErrorKind::PermissionDenied)
        })
    };
    // One after the other: held together, the two collide where IPv6 covers both.
    taken(claim(Ipv4Addr::UNSPECIFIED.into())) || taken(claim(Ipv6Addr::UNSPECIFIED.into()))
}

fn listen(ip: IpAddr, port: u16) -> std::io::Result<TcpListener> {
    let socket = if ip.is_ipv4() { TcpSocket::new_v4()? } else { TcpSocket::new_v6()? };
    #[cfg(unix)]
    socket.set_reuseaddr(true)?;
    socket.bind(SocketAddr::new(ip, port))?;
    socket.listen(128)
}

/// Both families, so `localhost` reaches this whichever a browser tries first.
fn loopback(port: u16) -> std::io::Result<(u16, Vec<TcpListener>)> {
    let v4 = listen(Ipv4Addr::LOCALHOST.into(), port)?;
    let port = v4.local_addr()?.port();
    match listen(Ipv6Addr::LOCALHOST.into(), port) {
        Ok(v6) => Ok((port, vec![v4, v6])),
        Err(error) if matches!(error.kind(), ErrorKind::AddrInUse | ErrorKind::PermissionDenied) => Err(error),
        Err(_) => Ok((port, vec![v4])),
    }
}

fn any_loopback() -> std::io::Result<(u16, Vec<TcpListener>)> {
    let mut last = None;
    for _ in 0..8 {
        match loopback(0) {
            Ok(bound) => return Ok(bound),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or_else(|| ErrorKind::AddrInUse.into()))
}

/// The ports open here now, one listener each however many pages hold it.
#[derive(Clone, Default)]
pub(crate) struct Forwards(Arc<Mutex<HashMap<(String, u16), Weak<Forward>>>>);

impl Forwards {
    pub(crate) fn held(&self, device: &str, port: u16) -> Option<Arc<Forward>> {
        let mut held = self.0.lock().unwrap();
        held.retain(|_, forward| forward.strong_count() > 0);
        held.get(&(device.to_owned(), port))?.upgrade()
    }

    /// Keeps `made`, or the one another page opened in the meantime.
    pub(crate) fn keep(&self, device: &str, port: u16, made: Forward) -> Arc<Forward> {
        let mut held = self.0.lock().unwrap();
        let slot = held.entry((device.to_owned(), port)).or_default();
        if let Some(forward) = slot.upgrade() {
            return forward;
        }
        let made = Arc::new(made);
        *slot = Arc::downgrade(&made);
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::{Mux, PeerScoped, SocketTransport};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn server(ip: IpAddr) -> (u16, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind((ip, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let _ = socket.read_to_end(&mut request).await;
                    let _ = socket.write_all(format!("{port}:").as_bytes()).await;
                    let _ = socket.write_all(&request).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        (port, task)
    }

    /// Two devices: the returned end asks, and the other one knows it as `peer`.
    fn link(peer: &str, stop: &CancellationToken) -> Mux {
        let (a, b) = tokio::io::duplex(65_536);
        let (ar, aw) = tokio::io::split(a);
        let (br, bw) = tokio::io::split(b);
        Mux::start(
            Arc::new(SocketTransport::new(br, bw)),
            Arc::new(PeerScoped::new(peer, Arc::new(Host))),
            false,
            stop.child_token(),
        );
        Mux::start(Arc::new(SocketTransport::new(ar, aw)), Arc::new(Host), true, stop.child_token())
    }

    fn opener(mux: &Mux, port: u16) -> Opener {
        let mux = mux.clone();
        Arc::new(move || {
            let mux = mux.clone();
            Box::pin(async move { Ok(Box::new(mux.open(&service_id(port), false).await?) as BoxIo) })
        })
    }

    async fn ask(ip: IpAddr, port: u16, words: &[u8]) -> std::io::Result<Vec<u8>> {
        let round = async {
            let mut socket = TcpStream::connect((ip, port)).await?;
            socket.write_all(words).await?;
            socket.shutdown().await?;
            let mut reply = Vec::new();
            socket.read_to_end(&mut reply).await?;
            Ok(reply)
        };
        tokio::time::timeout(Duration::from_secs(10), round).await.expect("stalled")
    }

    #[tokio::test]
    async fn a_port_answers_on_either_family_and_stops_with_its_last_holder() {
        let stop = CancellationToken::new();
        for ip in [IpAddr::from(Ipv4Addr::LOCALHOST), Ipv6Addr::LOCALHOST.into()] {
            let (remote, _server) = server(ip).await;
            let mux = link("laptop", &stop);
            // The test's server has the number here too, so this is the other case below.
            let forward = Forward::bind(remote, opener(&mux, remote)).await.unwrap();
            assert_ne!(forward.port(), remote, "what runs here keeps its port");
            for here in [IpAddr::from(Ipv4Addr::LOCALHOST), Ipv6Addr::LOCALHOST.into()] {
                let reply = ask(here, forward.port(), b"hello").await.unwrap();
                assert_eq!(reply, format!("{remote}:hello").as_bytes(), "{ip} through {here}");
            }
            let big = vec![7u8; 1_000_003];
            let reply = ask(Ipv4Addr::LOCALHOST.into(), forward.port(), &big).await.unwrap();
            assert_eq!(reply.len(), big.len() + format!("{remote}:").len());
            let port = forward.port();
            drop(forward);
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(ask(Ipv4Addr::LOCALHOST.into(), port, b"x").await.is_err(), "still listening");
        }
        stop.cancel();
    }

    #[tokio::test]
    async fn a_server_found_only_on_ipv6_is_not_waited_for() {
        let (port, _server) = server(Ipv6Addr::LOCALHOST.into()).await;
        let started = std::time::Instant::now();
        connect_loopback(port).await.unwrap();
        assert!(started.elapsed() < Duration::from_millis(1_000), "{:?}", started.elapsed());
    }

    #[tokio::test]
    async fn the_same_number_is_kept_when_it_is_free() {
        let spare = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let wanted = spare.local_addr().unwrap().port();
        let never: Opener = Arc::new(|| Box::pin(async { anyhow::bail!("never dialed") }));
        drop(spare);
        assert_eq!(Forward::bind(wanted, never).await.unwrap().port(), wanted);
    }

    #[tokio::test]
    async fn a_server_on_every_address_is_not_shadowed() {
        for ip in [IpAddr::from(Ipv4Addr::UNSPECIFIED), Ipv6Addr::UNSPECIFIED.into()] {
            let here = TcpListener::bind((ip, 0)).await.unwrap();
            let port = here.local_addr().unwrap().port();
            assert!(served_on_every_address(port), "{ip}");
            drop(here);
            assert!(!served_on_every_address(port), "{ip} is free again");
        }
    }

    #[tokio::test]
    async fn only_the_owners_devices_reach_a_port() {
        let (port, _server) = server(Ipv4Addr::LOCALHOST.into()).await;
        let service = service_id(port);
        for peer in ["laptop", "531cafd3-8cc1-4bde-9c88-05d7c772cc72"] {
            assert!(Host.connect_from(Some(peer), &service).await.is_ok(), "{peer}");
        }
        for peer in [None, Some(""), Some("cloud-abc"), Some("sbx-abc")] {
            assert!(Host.connect_from(peer, &service).await.is_err(), "{peer:?}");
        }
        for service in ["port:", "port:0", "port:70000", "port:80/x", "port:127.0.0.1:80"] {
            assert!(Host.connect_from(Some("laptop"), service).await.is_err(), "{service}");
        }
    }

    #[tokio::test]
    async fn a_connection_refused_in_a_burst_is_asked_for_again() {
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = asked.clone();
        let open: Opener = Arc::new(move || {
            let nth = count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async move {
                anyhow::ensure!(nth == 1, "full");
                let (mut far, near) = tokio::io::duplex(64);
                far.write_all(b"ok").await?;
                Ok(Box::new(near) as BoxIo)
            })
        });
        let forward = Forward::bind(0, open).await.unwrap();
        assert_eq!(ask(Ipv4Addr::LOCALHOST.into(), forward.port(), b"").await.unwrap(), b"ok");
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn pages_share_one_listener() {
        let never: Opener = Arc::new(|| Box::pin(async { anyhow::bail!("never dialed") }));
        let forwards = Forwards::default();
        assert!(forwards.held("a", 3101).is_none());
        let first = forwards.keep("a", 3101, Forward::bind(0, never.clone()).await.unwrap());
        let second = forwards.keep("a", 3101, Forward::bind(0, never).await.unwrap());
        assert!(Arc::ptr_eq(&first, &second));
        assert!(forwards.held("b", 3101).is_none(), "another device's port is another port");
        drop(first);
        assert!(forwards.held("a", 3101).is_some());
        drop(second);
        assert!(forwards.held("a", 3101).is_none());
    }
}
