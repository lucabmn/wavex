use super::*;
use ring::{hmac, rand::{SecureRandom, SystemRandom}};
use wavex_preview::{mux::{SocketTransport, Transport}, ws_transport};

type Channel = Arc<dyn Transport>;

fn socket(stream: TcpStream) -> anyhow::Result<Channel> {
    stream.set_nodelay(true)?;
    let (rx, tx) = stream.into_split();
    Ok(Arc::new(SocketTransport::new(rx, tx)))
}

async fn authenticate(channel: &Channel, secret: &[u8; 32], parent: bool) -> anyhow::Result<()> {
    let mut nonce = [0; 32];
    SystemRandom::new().fill(&mut nonce).map_err(|_| anyhow::anyhow!("Randomness unavailable."))?;
    channel.send(&nonce).await?;
    let other = channel.receive().await?;
    anyhow::ensure!(other.len() == 32, "Invalid Box challenge.");
    let (host, guest) = if parent { (&nonce[..], &other[..]) } else { (&other[..], &nonce[..]) };
    let proof = |role: bool| [b"wavex-box-v1".as_slice(), &[role as u8], host, guest].concat();
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    channel.send(hmac::sign(&key, &proof(parent)).as_ref()).await?;
    let response = channel.receive().await?;
    hmac::verify(&key, &proof(!parent), &response)
        .map_err(|_| anyhow::anyhow!("Box authentication failed."))
}

struct Refuse;

#[async_trait::async_trait]
impl Connector for Refuse {
    async fn connect(&self, _: &str) -> anyhow::Result<BoxIo> {
        anyhow::bail!("A Box cannot open a stream on its parent.")
    }
}

pub(super) async fn dial(endpoint: &BoxEndpoint, secret: &[u8; 32], stop: &CancellationToken) -> anyhow::Result<Mux> {
    timeout(Duration::from_secs(10), async {
        let channel: Channel = match endpoint {
            BoxEndpoint::Tcp(address) => {
                anyhow::ensure!(address.ip().is_loopback(), "A local Box must use loopback.");
                socket(TcpStream::connect(address).await?)?
            }
            BoxEndpoint::WebSocket { url, headers } => Arc::new(ws_transport::connect(url, headers).await?),
        };
        authenticate(&channel, secret, true).await?;
        Ok(Mux::start(channel, Arc::new(Refuse), true, stop.child_token()))
    }).await?
}

pub(super) async fn accept(stream: TcpStream, secret: &[u8; 32], guest: Arc<dyn Connector>, stop: CancellationToken) -> anyhow::Result<Mux> {
    timeout(Duration::from_secs(5), async {
        let mut first = [0];
        anyhow::ensure!(stream.peek(&mut first).await? == 1, "The parent disconnected.");
        let channel: Channel = match first[0] {
            b'G' => Arc::new(ws_transport::accept(stream).await?),
            0 => socket(stream)?,
            _ => anyhow::bail!("Invalid Box handshake."),
        };
        authenticate(&channel, secret, false).await?;
        Ok(Mux::start(channel, guest, false, stop))
    }).await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hostile_guest_cannot_open_even_a_websocket() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = CancellationToken::new();
        for key in [1, 2] {
            let client = BoxEndpoint::Tcp(addr);
            let (host, guest) = tokio::join!(dial(&client, &[1; 32], &stop), async {
                accept(listener.accept().await.unwrap().0, &[key; 32], Arc::new(Refuse), stop.child_token()).await
            });
            if key == 2 {
                assert!(host.is_err() && guest.is_err());
                continue;
            }
            let (host, guest) = (host.unwrap(), guest.unwrap());
            for service in ["seed", "grants", "tcp:22", "health", "../../file"] {
                for ws in [false, true] {
                    assert!(guest.open(service, ws).await.is_err());
                }
            }
            assert!(!host.is_closed());
            host.close();
        }
    }
}
