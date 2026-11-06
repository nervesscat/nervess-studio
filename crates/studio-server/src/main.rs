//! `nervess-studio`: the studio process. Holds the open session and serves:
//! - the UI's HTTP API under `/api` and live updates on `/ws`,
//! - the MCP server over streamable HTTP at `/mcp`, or over stdio with `--stdio`.
//!
//! Options: `--port <n>` (default 7340), `--data <dir>` (default ~/.local/share/nervess-studio),
//! `--project <file.json>` to open a project, `--stdio` for MCP on stdin/stdout.

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use studio_core::{Actor, Command, Project, Session, Source};
use studio_log::ActionLog;
use tokio::sync::broadcast;

struct Studio {
    session: Session,
    data_dir: PathBuf,
    /// MCP session id → client name.
    mcp_clients: HashMap<String, String>,
    next_mcp: u64,
}

#[derive(Clone)]
struct AppState {
    studio: Arc<Mutex<Studio>>,
    changes: broadcast::Sender<u64>,
}

impl AppState {
    fn changed(&self) {
        let rev = self.studio.lock().unwrap().session.revision();
        let _ = self.changes.send(rev);
    }
}

struct Args {
    port: u16,
    data: PathBuf,
    project: Option<PathBuf>,
    stdio: bool,
}

fn parse_args() -> Args {
    let mut a = Args {
        port: 7340,
        data: std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(".local/share/nervess-studio"))
            .unwrap_or_else(|| PathBuf::from(".nervess-studio")),
        project: None,
        stdio: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--port" => a.port = it.next().and_then(|v| v.parse().ok()).unwrap_or(a.port),
            "--data" => a.data = it.next().map(PathBuf::from).unwrap_or(a.data),
            "--project" => a.project = it.next().map(PathBuf::from),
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
    let studio = Studio {
        session,
        data_dir: args.data.clone(),
        mcp_clients: HashMap::new(),
        next_mcp: 1,
    };

    if args.stdio {
        return run_stdio(studio).await;
    }

    let (changes, _) = broadcast::channel(64);
    let state = AppState {
        studio: Arc::new(Mutex::new(studio)),
        changes,
    };
    let app = Router::new()
        .route("/api/project", get(get_project))
        .route("/api/commands", post(post_commands))
        .route("/api/undo", post(post_undo))
        .route("/api/redo", post(post_redo))
        .route("/api/devices", get(get_devices))
        .route("/api/actions", get(get_actions))
        .route("/api/render", post(post_render))
        .route("/ws", get(ws))
        .route(
            "/mcp",
            post(post_mcp).get(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        )
        .with_state(state);
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], args.port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!(
        "nervess-studio on http://{addr} (MCP at /mcp, data in {})",
        args.data.display()
    );
    axum::serve(listener, app).await?;
    Ok(())
}

/// MCP over stdin/stdout, one JSON-RPC message per line.
async fn run_stdio(mut studio: Studio) -> anyhow::Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    let mut actor = Actor::agent("mcp");
    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let mut ctx = studio_mcp::Ctx {
            session: &mut studio.session,
            actor: actor.clone(),
            data_dir: studio.data_dir.clone(),
        };
        let reply = studio_mcp::handle(&mut ctx, &msg);
        actor = ctx.actor;
        if let Some(r) = reply {
            out.write_all(format!("{r}\n").as_bytes()).await?;
            out.flush().await?;
        }
    }
    Ok(())
}

fn project_json(s: &Studio) -> Value {
    let mut v = serde_json::to_value(s.session.project()).unwrap_or(Value::Null);
    v["revision"] = json!(s.session.revision());
    v["can_undo"] = json!(s.session.can_undo());
    v["can_redo"] = json!(s.session.can_redo());
    v
}

async fn get_project(State(st): State<AppState>) -> Json<Value> {
    Json(project_json(&st.studio.lock().unwrap()))
}

#[derive(Deserialize)]
struct CommandsBody {
    commands: Vec<Command>,
}

async fn post_commands(State(st): State<AppState>, Json(body): Json<CommandsBody>) -> Response {
    let res = {
        let mut s = st.studio.lock().unwrap();
        s.session
            .execute_batch(&Actor::human(), Source::Ui, body.commands)
    };
    match res {
        Ok(outcomes) => {
            st.changed();
            Json(json!({ "outcomes": outcomes })).into_response()
        }
        Err(e) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn post_undo(State(st): State<AppState>) -> Json<Value> {
    let done = st
        .studio
        .lock()
        .unwrap()
        .session
        .undo(&Actor::human(), Source::Ui);
    st.changed();
    Json(json!({ "undone": done }))
}

async fn post_redo(State(st): State<AppState>) -> Json<Value> {
    let done = st
        .studio
        .lock()
        .unwrap()
        .session
        .redo(&Actor::human(), Source::Ui);
    st.changed();
    Json(json!({ "redone": done }))
}

async fn get_devices() -> Json<Value> {
    Json(serde_json::to_value(studio_engine::device_infos()).unwrap_or(Value::Null))
}

#[derive(Deserialize)]
struct ActionsQuery {
    limit: Option<usize>,
}

async fn get_actions(State(st): State<AppState>, Query(q): Query<ActionsQuery>) -> Json<Value> {
    let path = st.studio.lock().unwrap().data_dir.join("actions.jsonl");
    let entries = studio_log::read_all(&path).unwrap_or_default();
    let start = entries.len().saturating_sub(q.limit.unwrap_or(200));
    Json(serde_json::to_value(&entries[start..]).unwrap_or(Value::Null))
}

#[derive(Deserialize)]
struct RenderBody {
    from_beats: Option<f64>,
    seconds: Option<f64>,
}

async fn post_render(State(st): State<AppState>, Json(body): Json<RenderBody>) -> Json<Value> {
    let project = st.studio.lock().unwrap().session.project().clone();
    let analysis = tokio::task::spawn_blocking(move || {
        let audio = studio_engine::render(
            &project,
            48_000,
            body.from_beats.unwrap_or(0.0),
            body.seconds,
        );
        studio_engine::analysis::analyze(&audio)
    })
    .await
    .ok();
    Json(serde_json::to_value(analysis).unwrap_or(Value::Null))
}

async fn ws(State(st): State<AppState>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| ws_session(st, socket))
}

/// Sends the project on connect and again after every change.
async fn ws_session(st: AppState, mut socket: WebSocket) {
    let mut rx = st.changes.subscribe();
    loop {
        let msg = json!({ "type": "project", "project": project_json(&st.studio.lock().unwrap()) });
        if socket
            .send(Message::Text(msg.to_string().into()))
            .await
            .is_err()
        {
            return;
        }
        tokio::select! {
            r = rx.recv() => if matches!(r, Err(broadcast::error::RecvError::Closed)) { return },
            m = socket.recv() => if m.is_none_or(|m| m.is_err()) { return },
        }
    }
}

async fn post_mcp(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(msg): Json<Value>,
) -> Response {
    let sid = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let (reply, new_sid, edited) = {
        let mut s = st.studio.lock().unwrap();
        let name = sid
            .as_ref()
            .and_then(|id| s.mcp_clients.get(id))
            .cloned()
            .unwrap_or_else(|| "mcp".into());
        let rev = s.session.revision();
        let data_dir = s.data_dir.clone();
        let mut ctx = studio_mcp::Ctx {
            session: &mut s.session,
            actor: Actor::agent(name),
            data_dir,
        };
        let reply = studio_mcp::handle(&mut ctx, &msg);
        let actor_name = ctx.actor.name.clone();
        let mut new_sid = None;
        if msg.get("method").and_then(Value::as_str) == Some("initialize") {
            let id = format!("s{}", s.next_mcp);
            s.next_mcp += 1;
            s.mcp_clients.insert(id.clone(), actor_name);
            new_sid = Some(id);
        }
        (reply, new_sid, s.session.revision() != rev)
    };
    if edited {
        st.changed();
    }
    let mut resp = match reply {
        Some(r) => Json(r).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    };
    if let Some(id) = new_sid.and_then(|id| HeaderValue::from_str(&id).ok()) {
        resp.headers_mut().insert("mcp-session-id", id);
    }
    resp
}
