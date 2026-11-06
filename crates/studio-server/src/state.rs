//! The studio's shared state: the open session plus what every route and socket reaches.

use crate::transport::Transport;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use studio_core::Session;
use tokio::sync::broadcast;

pub struct Studio {
    pub session: Session,
    pub data_dir: PathBuf,
    /// MCP session id → client name.
    pub mcp_clients: HashMap<String, String>,
    pub next_mcp: u64,
}

impl Studio {
    pub fn new(session: Session, data_dir: PathBuf) -> Self {
        Self {
            session,
            data_dir,
            mcp_clients: HashMap::new(),
            next_mcp: 1,
        }
    }

    /// The project as the UI receives it: the model plus revision and undo state.
    pub fn project_json(&self) -> Value {
        let mut v = serde_json::to_value(self.session.project()).unwrap_or(Value::Null);
        v["revision"] = json!(self.session.revision());
        v["can_undo"] = json!(self.session.can_undo());
        v["can_redo"] = json!(self.session.can_redo());
        v
    }
}

#[derive(Clone)]
pub struct AppState {
    pub studio: Arc<Mutex<Studio>>,
    pub transport: Arc<Mutex<Transport>>,
    /// Project changes: the new revision. Each socket then sends the whole project.
    pub changes: broadcast::Sender<u64>,
    /// Live messages for every socket, already serialised: transport position, meters.
    pub live: broadcast::Sender<Arc<str>>,
    /// The built UI (`ui/dist`), served at `/` when present.
    pub ui_dir: Option<PathBuf>,
}

impl AppState {
    pub fn new(studio: Studio, transport: Transport, ui_dir: Option<PathBuf>) -> Self {
        Self {
            studio: Arc::new(Mutex::new(studio)),
            transport: Arc::new(Mutex::new(transport)),
            changes: broadcast::channel(64).0,
            live: broadcast::channel(256).0,
            ui_dir,
        }
    }

    /// Call after anything that changed the project: every socket gets the new project.
    pub fn changed(&self) {
        let rev = self.studio.lock().unwrap().session.revision();
        let _ = self.changes.send(rev);
    }

    /// Sends a live message (`{type: ...}`) to every socket.
    pub fn broadcast(&self, msg: &Value) {
        let _ = self.live.send(msg.to_string().into());
    }
}
