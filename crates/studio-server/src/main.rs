//! `nervess-studio`: the studio process (see the [`studio_server`] library).
//!
//! `--help` lists every option. Options: `--port <n>` (default 7340), `--data <dir>` (default: the platform's data dir, e.g.
//! ~/.local/share/nervess-studio), `--project <file>` to open a project, `--ui <dir>` for the
//! built UI, `--stdio` for MCP on stdin/stdout, `--no-audio` (or `NERVESS_STUDIO_NO_AUDIO=1`) to
//! play on a silent clock instead of the audio device, `--bind <ip>`, `--audio-device <name>`,
//! `--buffer-size <frames>`, `--plugin-path <dir>`, `--autosave <secs>` / `--no-autosave`, and
//! `--config <file>`. The config file (see [`studio_server::config`]) sets the same things;
//! flags win. The server log goes to stderr and to daily files in `--log-dir` (see
//! [`studio_server::logging`]).

use studio_server::cli::{self, Info};
use studio_server::{run, shutdown_signal, Options};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Started as the plugin scanner (`--scan-plugin`): scan one file and exit. Otherwise plugin
    // scans run this executable again, so a crashing plugin takes down only the scan.
    studio_host::scanner::serve_scans();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match cli::info_flag(&args) {
        Some(Info::Help) => {
            print!("{}", cli::HELP);
            return Ok(());
        }
        Some(Info::Version) => {
            println!("{}", cli::version());
            return Ok(());
        }
        Some(Info::PrintConfig) => {
            print!("{}", cli::config_toml(&load(args)));
            return Ok(());
        }
        None => {}
    }
    let opts = load(args);
    let _log = studio_server::logging::init(&opts.log_level, Some(&opts.log_dir()));
    run(&opts, |_| {}, shutdown_signal()).await
}

/// The options, or a one-line error and exit status 2 (a bad flag or config file).
fn load(args: Vec<String>) -> Options {
    Options::load(args).unwrap_or_else(|e| {
        eprintln!("nervess-studio: {e:#}");
        std::process::exit(2)
    })
}
