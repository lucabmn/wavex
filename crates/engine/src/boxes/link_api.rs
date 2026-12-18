use std::{net::SocketAddr, path::PathBuf};
use async_trait::async_trait;

#[derive(Clone)]
pub enum BoxEndpoint {
    Tcp(SocketAddr),
    WebSocket { url: String, headers: Vec<(String, String)> },
}

#[derive(Clone)]
pub struct BoxSeed {
    pub space_path: PathBuf,
    pub branch: Option<String>,
    pub carry_changes: bool,
    pub carry_env: bool,
    pub carry_logins: bool,
    pub guest_path: String,
}

#[async_trait]
pub trait BoxLinks: Send + Sync {
    async fn seed(&self, device_id: &str, endpoint: BoxEndpoint, secret: [u8; 32], seed: BoxSeed) -> Result<(), String>;
    async fn attach(&self, device_id: &str, endpoint: BoxEndpoint, secret: [u8; 32], carry_logins: bool) -> Result<(), String>;
    async fn detach(&self, device_id: &str);
    fn notice(&self, _device: &str) -> Option<String> { None }
    fn active_connections(&self, device_id: &str) -> usize;
}
