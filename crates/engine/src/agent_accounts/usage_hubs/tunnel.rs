use super::*;
use wavex_preview::{login::Opener, ports::Forward};
use wavex_proto::{Device, capabilities};

pub(crate) const PRIVATE: &str = "Only your own computers can share a hub.";
pub(super) const DOWN: &str = "unreachable";
type Online = Arc<dyn Fn() -> bool + Send + Sync>;
pub(in crate::agent_accounts) type Ports = Arc<dyn Fn(&str, u16) -> Result<(String, Opener, Online)> + Send + Sync>;

fn personal(id: &str, platform: &str) -> bool {
    crate::cloud_agents::personal_device(id, platform)
        && !matches!(platform, "sandbox" | "ios" | "android" | "guest" | "team")
        && !crate::cloud_accounts::is_cloud_accounts_target(id)
}

pub(crate) fn peer<'a>(devices: &'a [Device], here: &str, id: &str) -> Result<&'a Device> {
    devices.iter().find(|d| d.id == id && id != here && personal(id, &d.platform))
        .ok_or(PRIVATE)
}

pub(crate) fn authorize(
    owner: &str,
    here: &str,
    devices: &[Device],
    caller: &wavex_rpc::Caller,
    via: Option<&str>,
) -> Result<()> {
    if owner.trim().is_empty() || wavex_proto::team::is_team_owner(owner)
        || !personal(here, &crate::runner::device_platform())
    {
        return Err(PRIVATE);
    }
    match caller {
        wavex_rpc::Caller::Local => Ok(()),
        wavex_rpc::Caller::Peer { device: Some(id), user: Some(user), runner: false }
            if user == owner && via.is_none_or(|source| source == id) =>
        {
            peer(devices, here, id).map(|_| ())
        }
        _ => Err(PRIVATE),
    }
}

impl AgentAccounts {
    pub(crate) fn install_hub_ports(&self, workspace: &crate::WorkspaceHost, previews: wavex_preview::PreviewService) {
        if workspace.team_device().is_some() || wavex_proto::team::is_team_owner(workspace.owner())
            || !personal(workspace.device_id(), &crate::runner::device_platform())
        {
            return;
        }
        let devices = workspace.watch_devices();
        let here = workspace.device_id().to_owned();
        let _ = self.inner.hub_ports.set(Arc::new(move |id, port| {
            let rows = devices.borrow();
            let device = peer(&rows, &here, id).map_err(|_| "unsupported")?;
            if !device.supports(capabilities::DEVICE_PORTS_V1) {
                return Err("unsupported");
            }
            // Only consult presence after a failed connection. A stale
            // heartbeat must never prevent reaching a live port.
            let online: Online = {
                let (devices, id) = (devices.clone(), id.to_owned());
                Arc::new(move || devices.borrow().iter().find(|d| d.id == id)
                    .and_then(|d| d.last_seen_at)
                    .is_some_and(|at| (chrono::Utc::now() - at).num_seconds() <= wavex_proto::PLACEMENT_ONLINE_SECS))
            };
            let (id, previews) = (id.to_owned(), previews.clone());
            let (devices, here) = (devices.clone(), here.clone());
            Ok((device.name.clone(), Arc::new(move || {
                let allowed = peer(&devices.borrow(), &here, &id)
                    .is_ok_and(|d| d.supports(capabilities::DEVICE_PORTS_V1));
                let (id, previews) = (id.clone(), previews.clone());
                Box::pin(async move {
                    anyhow::ensure!(allowed, "Device unavailable");
                    previews.open_device_port(&id, port).await
                })
            }), online))
        }));
    }
}

pub(super) fn address(url: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(url).map_err(|_| "unsupported")?;
    if !matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
        || !matches!(url.scheme(), "http" | "https")
        || url.port_or_known_default().unwrap_or_default() == 0
    {
        return Err("unsupported");
    }
    Ok(url)
}

pub(super) struct Tunnel {
    name: String,
    url: String,
    online: Online,
    _forward: Forward,
}

tokio::task_local! {
    static RUN: std::cell::RefCell<Option<Arc<Tunnel>>>;
}

// A running CLI may connect again even after the hub is edited or removed.
pub(crate) async fn hold_for_run<F: std::future::Future>(run: F) -> F::Output {
    RUN.scope(Default::default(), run).await
}

impl Stored {
    pub(super) fn connect(&mut self, hubs: &Hubs) -> Result<()> {
        let Some(id) = &self.snapshot.via_device_id else { return Ok(()) };
        if self.tunnel.is_none() {
            let mut url = address(&self.snapshot.url)?;
            let (name, open, online) = hubs.ports.as_ref().ok_or("unsupported")?(id, url.port_or_known_default().unwrap())?;
            let forward = Forward::private(open).map_err(|_| DOWN)?;
            url.set_host(Some("127.0.0.1")).map_err(|_| DOWN)?;
            url.set_port(Some(forward.port())).map_err(|_| DOWN)?;
            self.tunnel = Some(Arc::new(Tunnel {
                name,
                url: url.as_str().trim_end_matches('/').into(),
                online,
                _forward: forward,
            }));
        }
        Ok(())
    }

    pub(super) fn endpoint(&self) -> &str {
        match &self.snapshot.via_device_id {
            None => &self.snapshot.url,
            Some(_) => self.tunnel.as_ref().map_or("", |t| &t.url),
        }
    }

    pub(super) fn run_url(&self) -> String {
        let _ = RUN.try_with(|held| held.replace(self.tunnel.clone()));
        self.endpoint().to_owned()
    }

    pub(super) fn failure(&self, error: &'static str) -> &'static str {
        match error {
            DOWN if self.tunnel.as_ref().is_some_and(|t| !(t.online)()) => "offline",
            PRIVATE => "unsupported",
            _ => error,
        }
    }

    pub(super) fn message(&self, error: &str) -> String {
        let detail = match error {
            "no_client_key" => "Add a client key in the hub settings.",
            "client_key_refused" => "The hub refused the client key.",
            "unauthorized" => "The hub refused the management key.",
            "unreachable" => "Cannot reach the hub. Check CLIProxyAPI.",
            "offline" => "The computer running the hub is offline.",
            "no_models" => "The hub returned no usable models for chats.",
            "unsupported" => "This device or address cannot be used for hub chats.",
            _ => error,
        };
        let Some(id) = &self.snapshot.via_device_id else { return detail.into() };
        let name = self.tunnel.as_ref().map(|t| t.name.as_str())
            .filter(|s| !s.trim().is_empty() && !s.contains(&self.key)
                && !self.chat.as_ref().is_some_and(|c| !c.key.is_empty() && s.contains(&c.key)))
            .unwrap_or(id);
        format!("{name}: {detail}")
    }
}
