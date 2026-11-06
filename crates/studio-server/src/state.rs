//! The studio's shared state: the open session plus what every route and socket reaches.

use crate::transport::Audio;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use studio_core::{Actor, Project, Session, Source};
use tokio::sync::broadcast;

pub struct Studio {
    pub session: Session,
    pub data_dir: PathBuf,
    /// MCP session id → client name.
    pub mcp_clients: HashMap<String, String>,
    pub next_mcp: u64,
    /// The file the project was opened from or last saved to; `None` for a new project.
    pub path: Option<PathBuf>,
    /// The session revision when the project was last saved or loaded.
    pub saved_revision: u64,
    /// The session revision last autosaved.
    pub autosaved_revision: u64,
}

impl Studio {
    pub fn new(session: Session, data_dir: PathBuf) -> Self {
        Self {
            session,
            data_dir,
            mcp_clients: HashMap::new(),
            next_mcp: 1,
            path: None,
            saved_revision: 0,
            autosaved_revision: 0,
        }
    }

    /// Whether the project changed since it was last saved or loaded.
    pub fn dirty(&self) -> bool {
        self.session.revision() != self.saved_revision
    }

    /// Replaces the project (new, open) and logs `project_loaded` with the full project, so the
    /// action log can always be replayed from a known state.
    pub fn load(&mut self, project: Project, path: Option<PathBuf>, actor: &Actor, source: Source) {
        self.session.load(project);
        self.path = path;
        self.saved_revision = self.session.revision();
        self.autosaved_revision = self.saved_revision;
        let detail = json!({ "project": self.session.project(), "path": self.path });
        self.session
            .note_event(actor, source, "project_loaded", detail);
    }

    /// `{path, name, dirty, revision}`: the file status the UI shows in its title bar.
    pub fn file_json(&self) -> Value {
        json!({
            "path": self.path,
            "name": self.session.project().name,
            "dirty": self.dirty(),
            "revision": self.session.revision(),
        })
    }

    /// The project as the UI receives it: the model plus revision and undo state.
    pub fn project_json(&self) -> Value {
        let mut v = serde_json::to_value(self.session.project()).unwrap_or(Value::Null);
        v["revision"] = json!(self.session.revision());
        v["can_undo"] = json!(self.session.can_undo());
        v["can_redo"] = json!(self.session.can_redo());
        v["file"] = json!({ "path": self.path, "dirty": self.dirty() });
        v
    }
}

#[derive(Clone)]
pub struct AppState {
    pub studio: Arc<Mutex<Studio>>,
    /// The transport and the realtime engine it drives. Lock order: `studio` before `audio`.
    pub audio: Arc<Mutex<Audio>>,
    /// Project changes: the new revision. Each socket then sends the whole project.
    pub changes: broadcast::Sender<u64>,
    /// Live messages for every socket, already serialised: transport position, meters.
    pub live: broadcast::Sender<Arc<str>>,
    /// The built UI (`ui/dist`), served at `/` when present.
    pub ui_dir: Option<PathBuf>,
}

impl AppState {
    pub fn new(studio: Studio, mut audio: Audio, ui_dir: Option<PathBuf>) -> Self {
        audio.set_project(studio.session.project());
        Self {
            studio: Arc::new(Mutex::new(studio)),
            audio: Arc::new(Mutex::new(audio)),
            changes: broadcast::channel(64).0,
            live: broadcast::channel(256).0,
            ui_dir,
        }
    }

    /// Call after anything that changed the project: the engine plays the new project and
    /// every socket gets it.
    pub fn changed(&self) {
        let rev = {
            let s = self.studio.lock().unwrap();
            self.audio.lock().unwrap().set_project(s.session.project());
            s.session.revision()
        };
        let _ = self.changes.send(rev);
    }

    /// Call after the project was replaced (new, open, recover): the transport stops, lets
    /// every note go and goes back to the start, then as [`AppState::changed`].
    pub fn loaded(&self) {
        let status = {
            let mut a = self.audio.lock().unwrap();
            a.stop();
            a.panic();
            a.seek(0.0)
        };
        self.broadcast(&crate::transport::transport_msg(status));
        self.changed();
    }

    /// Sends a live message (`{type: ...}`) to every socket.
    pub fn broadcast(&self, msg: &Value) {
        let _ = self.live.send(msg.to_string().into());
    }
}
