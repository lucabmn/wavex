#![cfg_attr(windows, windows_subsystem = "windows")]

use wavex_cli::{Engines, Launch};

fn main() -> anyhow::Result<()> {
    if let Some(result) = wavex_mcp::cli::try_fast_path() {
        return result;
    }
    match std::env::args().nth(1).as_deref() {
        Some("--noop-browser") => Ok(()),
        Some("mcp-proxy") => wavex_mcp::proxy::run(),
        Some("--version" | "-V") => {
            println!("wavex-engine {}", wavex_update::current_version());
            Ok(())
        }
        Some("--build-id") => {
            println!("{}", wavex_engine::build_id());
            Ok(())
        }
        None => wavex_app::background::run(),
        Some(_) => match wavex_cli::run(wavex_update::current_version(), Engines::InProcess) {
            Launch::Done(result) => result,
            Launch::Engine(command) => wavex_app::run_engine_command(command),
            Launch::Window { .. } => {
                anyhow::bail!("wavex-engine has no window: open the Wavex app")
            }
            #[cfg(target_os = "linux")]
            Launch::Appshot => anyhow::bail!("wavex-engine has no window: open the Wavex app"),
        },
    }
}
