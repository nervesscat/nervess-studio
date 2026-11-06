//! `nervess-studio`: the studio process. Holds the open session and serves:
//! - the UI's HTTP API under `/api` and live updates on `/ws` ([`routes`], one module per area),
//! - the MCP server over streamable HTTP at `/mcp`, or over stdio with `--stdio`,
//! - the built UI at `/` when `ui/dist` exists.
//!
//! Options: `--port <n>` (default 7340), `--data <dir>` (default ~/.local/share/nervess-studio),
//! `--project <file.json>` to open a project, `--ui <dir>` for the built UI, `--stdio` for MCP on
//! stdin/stdout.

mod routes;
mod state;
mod stdio;
mod transport;

use state::{AppState, Studio};
use std::path::PathBuf;
use studio_core::{Project, Session};
use studio_log::ActionLog;

struct Args {
    port: u16,
    data: PathBuf,
    project: Option<PathBuf>,
    ui: Option<PathBuf>,
    stdio: bool,
}

fn default_data_dir() -> PathBuf {
    // Linux/macOS: ~/.local/share; Windows: %APPDATA%.
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".local/share/nervess-studio");
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("nervess-studio");
    }
    PathBuf::from(".nervess-studio")
}

fn parse_args() -> Args {
    let mut a = Args {
        port: 7340,
        data: default_data_dir(),
        project: None,
        ui: None,
        stdio: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--port" => a.port = it.next().and_then(|v| v.parse().ok()).unwrap_or(a.port),
            "--data" => a.data = it.next().map(PathBuf::from).unwrap_or(a.data),
            "--project" => a.project = it.next().map(PathBuf::from),
            "--ui" => a.ui = it.next().map(PathBuf::from),
            "--stdio" => a.stdio = true,
            _ => eprintln!("unknown argument {arg}"),
        }
    }
    a
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = parse_args();
    std::fs::create_dir_all(&args.data)?;
    let project = match &args.project {
        Some(p) => serde_json::from_str::<Project>(&std::fs::read_to_string(p)?)?,
        None => Project::default(),
    };
    let log = ActionLog::open(args.data.join("actions.jsonl"))?;
    let session = Session::new(project).with_sink(Box::new(log));
    let studio = Studio::new(session, args.data.clone());

    if args.stdio {
        return stdio::run(studio).await;
    }

    let ui_dir = routes::ui::find_ui_dir(args.ui);
    let state = AppState::new(studio, transport::Transport::new(), ui_dir.clone());
    tokio::spawn(transport::run(state.clone()));
    let app = routes::app(state);
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], args.port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!(
        "nervess-studio on http://{addr} (MCP at /mcp, data in {}, UI {})",
        args.data.display(),
        ui_dir.map_or("not built".into(), |d| d.display().to_string()),
    );
    axum::serve(listener, app).await?;
    Ok(())
}
