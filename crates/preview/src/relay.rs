//! A Box of another of the person's computers, reached through that computer.
//! A Box keeps off private networks, so a direct connection to it seldom
//! works; the computer that keeps it has a link to it already.

use crate::{
    catalog::Catalog,
    login,
    mux::{BoxIo, Connector, Stream},
    peer::Peers,
    ports::owners_device,
};

pub const SERVICE_PREFIX: &str = "box:";

/// Which computer keeps a Box and passes its connections on, if another does.
pub type Keepers = std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Opens `target` (`tcp:<port>…`, as on a Box's own link) in a Box: over the
/// link where this computer keeps it, else through the one that does. None
/// where neither is so, and the device has to be reached directly.
pub(crate) async fn open(
    catalog: &Catalog,
    peers: &Peers,
    device: &str,
    target: &str,
    websocket: bool,
) -> Option<anyhow::Result<Stream>> {
    if let Some(link) = catalog.box_link(device) {
        return Some(link.open(target, websocket).await);
    }
    let keeper = catalog.box_keeper(device)?;
    Some(peers.open(&keeper, &format!("{SERVICE_PREFIX}{device}:{target}"), websocket).await)
}

/// The side that keeps the Box.
pub(crate) struct Host(pub Catalog);

fn parse(service: &str) -> Option<(&str, &str)> {
    let (device, target) = service.strip_prefix(SERVICE_PREFIX)?.split_once(':')?;
    let port = target.strip_prefix("tcp:")?.split(':').next()?;
    (wavex_proto::valid_sandbox_device_id(device) && port.parse::<u16>().is_ok_and(|port| port > 0))
        .then_some((device, target))
}

#[async_trait::async_trait]
impl Connector for Host {
    async fn connect(&self, service: &str) -> anyhow::Result<BoxIo> {
        self.connect_from(None, service).await
    }
    async fn connect_from(&self, peer: Option<&str>, service: &str) -> anyhow::Result<BoxIo> {
        anyhow::ensure!(owners_device(peer), "Boxes here are only reachable from the owner's devices");
        let (device, target) = parse(service).ok_or_else(|| anyhow::anyhow!("invalid Box service"))?;
        // A sign-in's callback names the device it is for, and the Box goes by that name.
        let callback = target.splitn(3, ':').nth(2).is_some_and(|id| id.starts_with(login::SERVICE_PREFIX));
        anyhow::ensure!(
            !callback || target.rsplit_once(':').map(|(_, owner)| owner) == peer,
            "this sign-in callback belongs to another device"
        );
        let link = self.0.box_link(device).ok_or_else(|| anyhow::anyhow!("The Box isn't running."))?;
        Ok(Box::new(link.open(target, false).await?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::{Mux, SocketTransport};
    use std::sync::{Arc, Mutex};
    use tokio::io::AsyncReadExt;
    use tokio_util::sync::CancellationToken;

    #[derive(Default)]
    struct Guest(Mutex<Vec<String>>);
    #[async_trait::async_trait]
    impl Connector for Guest {
        async fn connect(&self, service: &str) -> anyhow::Result<BoxIo> {
            self.0.lock().unwrap().push(service.to_owned());
            let (mut far, near) = tokio::io::duplex(64);
            tokio::spawn(async move { tokio::io::AsyncWriteExt::write_all(&mut far, b"from the Box").await });
            Ok(Box::new(near))
        }
    }

    #[tokio::test]
    async fn the_owners_devices_reach_a_box_through_its_computer_and_nobody_else_does() {
        let home = tempfile::tempdir().unwrap();
        let catalog = Catalog::open(home.path().join("p"), "desk".into(), "desk".into()).unwrap();
        let (stop, guest) = (CancellationToken::new(), Arc::new(Guest::default()));
        let (a, b) = tokio::io::duplex(65_536);
        let (ar, aw) = tokio::io::split(a);
        let (br, bw) = tokio::io::split(b);
        let link = Mux::start(Arc::new(SocketTransport::new(ar, aw)), guest.clone(), true, stop.child_token());
        let _far = Mux::start(Arc::new(SocketTransport::new(br, bw)), guest.clone(), false, stop.child_token());
        catalog.set_box_link("sbx-1", Some(link));
        let host = Host(catalog.clone());

        let mut said = String::new();
        host.connect_from(Some("laptop"), "box:sbx-1:tcp:5173").await.unwrap().read_to_string(&mut said).await.unwrap();
        assert_eq!(said, "from the Box");
        for service in ["box:sbx-1:tcp:5173:svc-1", "box:sbx-1:tcp:99:agent-login:l1:laptop"] {
            assert!(host.connect_from(Some("laptop"), service).await.is_ok(), "{service}");
        }
        for peer in [None, Some(""), Some("cloud-a"), Some("sbx-1"), Some("sbx-2")] {
            assert!(host.connect_from(peer, "box:sbx-1:tcp:5173").await.is_err(), "{peer:?}");
        }
        for service in [
            "box:sbx-2:tcp:5173", "box:laptop:tcp:5173", "box:sbx-1:tcp:0", "box:sbx-1:tcp:x", "box:sbx-1:seed",
            "box:sbx-1:grants", "box:sbx-1:health", "box:sbx-1", "box:sbx-1:tcp:99:agent-login:l1:phone",
        ] {
            assert!(host.connect_from(Some("laptop"), service).await.is_err(), "{service}");
        }
        assert_eq!(guest.0.lock().unwrap().len(), 3, "nothing refused reached the Box");
        stop.cancel();
    }
}
