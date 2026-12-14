use wavex_cli::EngineCommand;

use crate::{auth_cli, engine_config_from_env, ipc_cli, mcp_cli, plugin_cli};

pub fn run_engine_command(command: EngineCommand) -> anyhow::Result<()> {
    match command {
        EngineCommand::Headless => {
            crate::crash::install_panic_hook();
            let config = engine_config_from_env();
            let runtime = tokio::runtime::Runtime::new()?;
            runtime.block_on(async {
                crate::crash::maybe_spawn_startup_upload(
                    config.data_dir.clone(),
                    config.edge_url.clone(),
                );
                let engine = wavex_engine::Engine::new(config);
                engine.run().await
            })
        }
        EngineCommand::Login(code) => {
            let runtime = tokio::runtime::Runtime::new()?;
            match code {
                Some(code) => runtime.block_on(auth_cli::login_with_code(engine_config_from_env(), &code)),
                None => runtime.block_on(auth_cli::login(engine_config_from_env())),
            }
        }
        EngineCommand::Logout => {
            let runtime = tokio::runtime::Runtime::new()?;
            runtime.block_on(auth_cli::logout(engine_config_from_env()))
        }
        EngineCommand::Status => {
            let runtime = tokio::runtime::Runtime::new()?;
            runtime.block_on(auth_cli::status(engine_config_from_env()))
        }
        EngineCommand::Sync => {
            let runtime = tokio::runtime::Runtime::new()?;
            let config = engine_config_from_env();
            runtime.block_on(ipc_cli::sync_cli(config.ipc_port, &config.data_dir))
        }
        EngineCommand::Quiesce => {
            let runtime = tokio::runtime::Runtime::new()?;
            let config = engine_config_from_env();
            runtime.block_on(ipc_cli::quiesce_cli(config.ipc_port, &config.data_dir))
        }
        EngineCommand::Mcp => crate::run_mcp(),
        EngineCommand::McpPool(args) => wavex_mcp::cli::run_mcp_command(&args),
        EngineCommand::Tool(args) => wavex_mcp::cli::run_tool_command(&args),
        EngineCommand::McpServers(command) => {
            let runtime = tokio::runtime::Runtime::new()?;
            let config = engine_config_from_env();
            runtime.block_on(mcp_cli::run(command, config.ipc_port, &config.data_dir))
        }
        EngineCommand::Plugin(command) => {
            let runtime = tokio::runtime::Runtime::new()?;
            let config = engine_config_from_env();
            runtime.block_on(plugin_cli::run(command, config.ipc_port, &config.data_dir))
        }
        EngineCommand::Template(command) => {
            let runtime = tokio::runtime::Runtime::new()?;
            let config = engine_config_from_env();
            runtime.block_on(plugin_cli::run_template(
                command,
                config.ipc_port,
                &config.data_dir,
            ))
        }
        EngineCommand::Engine => crate::background::run(),
        EngineCommand::DiscoverModels(harness) => {
            let runtime = tokio::runtime::Runtime::new()?;
            runtime.block_on(wavex_engine::sign_in_catalog::print_discovered(&harness))
        }
    }
}
