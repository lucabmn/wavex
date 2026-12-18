use crate::mux::Transport;
use futures::{SinkExt, StreamExt, stream::{SplitSink, SplitStream}};
use tokio::{io::{AsyncRead, AsyncWrite}, net::TcpStream, sync::Mutex};
use tokio_tungstenite::{WebSocketStream, tungstenite::{Message, client::IntoClientRequest, protocol::WebSocketConfig}};

struct Socket<S> {
    tx: Mutex<SplitSink<WebSocketStream<S>, Message>>,
    rx: Mutex<SplitStream<WebSocketStream<S>>>,
}

fn config() -> WebSocketConfig {
    WebSocketConfig {
        max_frame_size: Some(8197),
        max_message_size: Some(8197),
        ..Default::default()
    }
}

fn wrap<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(ws: WebSocketStream<S>) -> impl Transport {
    let (tx, rx) = ws.split();
    Socket { tx: Mutex::new(tx), rx: Mutex::new(rx) }
}

pub async fn accept(socket: TcpStream) -> anyhow::Result<impl Transport> {
    Ok(wrap(tokio_tungstenite::accept_async_with_config(socket, Some(config())).await?))
}

pub async fn connect(url: &str, headers: &[(String, String)]) -> anyhow::Result<impl Transport> {
    use tokio_tungstenite::tungstenite::http::HeaderName;
    let mut request = url.into_client_request()?;
    anyhow::ensure!(request.uri().scheme_str() == Some("wss"), "The Box needs a secure connection.");
    for (name, value) in headers {
        let mut header = value.parse::<tokio_tungstenite::tungstenite::http::HeaderValue>()?;
        header.set_sensitive(true);
        request.headers_mut().insert(HeaderName::from_bytes(name.as_bytes())?, header);
    }
    let (ws, _) = tokio_tungstenite::connect_async_with_config(request, Some(config()), true).await?;
    Ok(wrap(ws))
}

#[async_trait::async_trait]
impl<S: AsyncRead + AsyncWrite + Unpin + Send + 'static> Transport for Socket<S> {
    async fn send(&self, bytes: &[u8]) -> anyhow::Result<()> {
        self.tx.lock().await.send(Message::Binary(bytes.to_vec())).await?;
        Ok(())
    }

    async fn receive(&self) -> anyhow::Result<Vec<u8>> {
        let mut rx = self.rx.lock().await;
        while let Some(message) = rx.next().await {
            match message? {
                Message::Binary(bytes) => return Ok(bytes),
                Message::Ping(_) | Message::Pong(_) => continue,
                _ => break,
            }
        }
        anyhow::bail!("The Box connection closed.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::Catalog, discovery::Listener, mux::{self, BoxIo, Connector, Mux}, peer::Peers, proxy};
    use std::{sync::Arc, path::PathBuf};
    use tokio::net::TcpListener;
    use tokio_util::sync::CancellationToken;

    struct Backend(u16);
    #[async_trait::async_trait]
    impl Connector for Backend {
        async fn connect(&self, service: &str) -> anyhow::Result<BoxIo> {
            anyhow::ensure!(service.starts_with(&format!("tcp:{}:", self.0)), "Wrong service.");
            Ok(Box::new(TcpStream::connect(("127.0.0.1", self.0)).await?))
        }
    }

    #[tokio::test]
    async fn box_link_websocket_upgrade_through_panel_url() -> anyhow::Result<()> {
        let home = tempfile::tempdir()?;
        let guest = Catalog::open(home.path().join("guest"), "guest".into(), "guest".into())?;
        let catalog = Catalog::open(home.path().join("host"), "host".into(), "host".into())?;
        let stop = CancellationToken::new();
        let backend = TcpListener::bind("127.0.0.1:0").await?;
        let address = backend.local_addr()?;
        guest.replace_local(vec![(PathBuf::from("project"), Listener {
            pid: 1, parent: 0, cwd: "project".into(), args: vec!["vite".into()],
            started_at: 1, address, wavex_owned:true, origin:None, chat_id:None,
            signing_in:false, test_run:false,
        })])?;
        catalog.set_remote("guest",guest.local_services())?;
        let echo = tokio::spawn(async move {
            let mut socket = tokio_tungstenite::accept_async(backend.accept().await?.0).await?;
            let msg = socket.next().await.unwrap()?;
            socket.send(msg).await?;
            anyhow::Ok(())
        });
        let channel = TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("ws://{}", channel.local_addr()?);
        let (client, server) = tokio::join!(tokio_tungstenite::connect_async(url),
            async { accept(channel.accept().await.unwrap().0).await });
        let handler = Arc::new(Backend(address.port()));
        let direct = Mux::start(Arc::new(wrap(client?.0)), handler.clone(), true, stop.child_token());
        let _guest = Mux::start(Arc::new(server?), handler.clone(), false, stop.child_token());
        catalog.set_box_link("guest",Some(direct.clone()));
        let (mut peers, _outgoing) = Peers::new("host".into(), handler.clone(), stop.child_token());
        peers.set_ice_servers(Vec::new())?;
        let router = proxy::Router { catalog:catalog.clone(), local:mux::local(handler,stop.child_token()), peers };
        let (port, _) = proxy::serve(router, 0, stop.child_token()).await?;
        catalog.set_proxy_status(port,None);
        let stream = TcpStream::connect(("127.0.0.1",port)).await?;
        let url = format!("ws://guest.project.localhost:{port}/hmr");
        let (mut socket, _) = tokio_tungstenite::client_async(url, stream).await?;
        assert_eq!(direct.tcp_connections(),1);
        let msg = Message::Text("reload".into());
        socket.send(msg.clone()).await?;
        assert_eq!(socket.next().await.unwrap()?, msg);
        echo.await??;
        stop.cancel();
        Ok(())
    }
}
