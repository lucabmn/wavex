pub mod cli;
pub mod http;
mod jsonrpc;
pub mod pool;
pub mod proxy;
pub mod relay;
mod tools;
mod transcript;
mod wavex;

pub use http::{ExternalMcpProxy, ExternalProxyRequest, ExternalProxyResponse};
pub use jsonrpc::{cli_instructions, serve_stdio};
pub use pool::{
    ExternalMcpPool, PoolFuture, PooledCallResult, PooledServerInfo, PooledToolSchema,
    PooledToolSummary,
};
pub use tools::{
    AuthenticatedToolDispatch, BlockingWaitObserver, ListedTool, ToolDef, ToolDispatchObserver,
    Reporter, Tools,
};
pub use transcript::{RenderOptions, RenderedMessage, render_entries};
pub use tools::member::{MEMBER_THREAD_ENV, NOTE as MEMBER_THREAD_NOTE};
pub use wavex::{Delegation, Origin, Wavex};

#[derive(Debug, Clone)]
pub struct McpConfig {
    pub ipc_port: u16,
    pub data_dir: Option<std::path::PathBuf>,
    pub origin: Origin,
}

impl McpConfig {
    pub fn from_env() -> Self {
        let ipc_port = std::env::var("WAVEX_IPC_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(27754);
        Self {
            ipc_port,
            data_dir: std::env::var_os("WAVEX_DATA_DIR")
                .filter(|dir| !dir.is_empty())
                .map(std::path::PathBuf::from),
            origin: Origin::from_env(),
        }
    }
}

pub async fn run(config: McpConfig) -> anyhow::Result<()> {
    let wavex = Wavex::new(config.ipc_port, config.data_dir, config.origin);
    let tools = Tools::new(std::sync::Arc::new(wavex));
    serve_stdio(std::sync::Arc::new(tools)).await
}
