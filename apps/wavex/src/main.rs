use wavex_cli::{Engines, Launch};

fn main() -> anyhow::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("mcp-proxy") {
        return wavex_mcp::proxy::run();
    }
    if let Some(result) = wavex_mcp::cli::try_fast_path() {
        return result;
    }
    match wavex_cli::run(wavex_update::current_version(), Engines::InProcess) {
        Launch::Done(result) => result,
        Launch::Engine(command) => wavex_app::run_engine_command(command),
        #[cfg(target_os = "linux")]
        Launch::Appshot => anyhow::bail!("Appshots are the desktop app's: open Wavex and use its shortcut"),
        Launch::Window { .. } => anyhow::bail!(
            "this `wavex` has no window: open the Wavex app, or run `wavex headless` for the engine alone"
        ),
    }
}
