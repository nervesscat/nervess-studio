//! `nervess-studio`: the studio process (see the [`studio_server`] library).
//!
//! Options: `--port <n>` (default 7340), `--data <dir>` (default: the platform's data dir, e.g.
//! ~/.local/share/nervess-studio), `--project <file>` to open a project, `--ui <dir>` for the
//! built UI, `--stdio` for MCP on stdin/stdout, `--no-audio` (or `NERVESS_STUDIO_NO_AUDIO=1`) to
//! play on a silent clock instead of the audio device.

use studio_server::{run, shutdown_signal, Options};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Started as the plugin scanner (`--scan-plugin`): scan one file and exit. Otherwise plugin
    // scans run this executable again, so a crashing plugin takes down only the scan.
    studio_host::scanner::serve_scans();
    let opts = Options::from_args(std::env::args().skip(1));
    run(&opts, |_| {}, shutdown_signal()).await
}
