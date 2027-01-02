//! The studio's shared state: the open session plus what every route and socket reaches.

use crate::transport::Audio;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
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
    /// Where this project autosaves while it has no file: chosen once, free of other autosaves
    /// (see [`Studio::autosave_target`]).
    pub untitled_autosave: Option<PathBuf>,
    /// Unix seconds of the last autosave of this project since it was loaded or saved.
    pub autosaved_at: Option<u64>,
    /// Unix milliseconds when the project was opened, whatever it has been called since.
    pub opened_at_ms: u64,
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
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
            untitled_autosave: None,
            autosaved_at: None,
            opened_at_ms: now_ms(),
        }
    }

    /// Where the project autosaves: next to its file's name in `<data>/autosave`, or, while it
    /// has none, a name of its own that no other untitled project's autosave has.
    pub fn autosave_target(&mut self) -> PathBuf {
        match &self.path {
            Some(p) => studio_files::project::autosave_path(
                &self.data_dir,
                Some(p),
                self.session.project(),
            ),
            None => self
                .untitled_autosave
                .get_or_insert_with(|| {
                    studio_files::project::free_autosave_path(
                        &self.data_dir,
                        self.session.project(),
                    )
                })
                .clone(),
        }
    }

    /// Whether the project changed since it was last saved or loaded. Undoing (or redoing) back
    /// to the saved state is not a change.
    pub fn dirty(&self) -> bool {
        self.session.revision() != self.saved_revision
            && !self.session.is_state_of(self.saved_revision)
    }

    /// Replaces the project (new, open) and logs `project_loaded` with the full project, so the
    /// action log can always be replayed from a known state.
    pub fn load(&mut self, project: Project, path: Option<PathBuf>, actor: &Actor, source: Source) {
        self.session.load(project);
        self.path = path;
        self.saved_revision = self.session.revision();
        self.opened();
        let detail = json!({ "project": self.session.project(), "path": self.path });
        self.session
            .note_event(actor, source, "project_loaded", detail);
    }

    /// Another project has taken the place of the open one, whoever opened it (the UI through
    /// [`Studio::load`], an agent through its tools): what was kept of the old one's autosave is
    /// forgotten, or the new one would be written over the old one's unsaved work.
    pub fn opened(&mut self) {
        self.autosaved_revision = self.saved_revision;
        self.untitled_autosave = None;
        self.autosaved_at = None;
        self.opened_at_ms = now_ms();
    }

    /// Where audio clips' relative sample paths resolve: next to the project's file, else in
    /// `<data>/projects` (where a relative save would put it), as the waveform peaks resolve them.
    pub fn sample_dir(&self) -> PathBuf {
        self.path
            .as_deref()
            .and_then(std::path::Path::parent)
            .filter(|d| !d.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.data_dir.join("projects"))
    }

    /// The project was autosaved at `revision`, just now.
    pub fn mark_autosaved(&mut self, revision: u64) {
        self.autosaved_revision = revision;
        self.autosaved_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs());
    }

    /// `{path, name, dirty, revision, autosaved_at}`: the file status the UI shows in its title
    /// bar (`autosaved_at`: unix seconds of the last autosave of these changes, or null).
    pub fn file_json(&self) -> Value {
        json!({
            "path": self.path,
            "name": self.session.project().name,
            "dirty": self.dirty(),
            "revision": self.session.revision(),
            "autosaved_at": if self.dirty() { self.autosaved_at } else { None },
        })
    }

    /// The project as the UI receives it: the model plus revision and undo state.
    pub fn project_json(&self) -> Value {
        let mut v = serde_json::to_value(self.session.project()).unwrap_or(Value::Null);
        v["revision"] = json!(self.session.revision());
        v["can_undo"] = json!(self.session.can_undo());
        v["can_redo"] = json!(self.session.can_redo());
        v["undo_label"] = json!(self.session.undo_label());
        v["redo_label"] = json!(self.session.redo_label());
        v["file"] =
            json!({ "path": self.path, "dirty": self.dirty(), "opened_at_ms": self.opened_at_ms });
        v
    }
}

/// A mutex that a panic does not poison. A handler that panics while it holds the studio is
/// answered with a 500 (`routes::errors`); with a plain mutex every later request would then
/// panic too. The state stays usable: commands replace the project only once they all applied.
///
/// `lock()` answers a `Result` that cannot fail, so call sites read like a `std` mutex's.
#[derive(Default)]
pub struct Shared<T>(Mutex<T>);

impl<T> Shared<T> {
    pub fn new(value: T) -> Self {
        Self(Mutex::new(value))
    }

    pub fn lock(&self) -> Result<MutexGuard<'_, T>, Infallible> {
        Ok(self.0.lock().unwrap_or_else(|poisoned| {
            self.0.clear_poison();
            poisoned.into_inner()
        }))
    }
}

#[derive(Clone)]
pub struct AppState {
    pub studio: Arc<Shared<Studio>>,
    /// The transport and the realtime engine it drives. Lock order: `studio` before `audio`.
    pub audio: Arc<Shared<Audio>>,
    /// Project changes: the new revision. Each socket then sends the whole project.
    pub changes: broadcast::Sender<u64>,
    /// Live messages for every socket, already serialised: transport position, meters.
    pub live: broadcast::Sender<Arc<str>>,
    /// The built UI (`ui/dist`), served at `/` when present.
    pub ui_dir: Option<PathBuf>,
    /// Live input: MIDI and audio inputs, recording, MIDI learn (`studio-io`).
    pub io: Arc<crate::io::Io>,
}

impl AppState {
    pub fn new(studio: Studio, mut audio: Audio, ui_dir: Option<PathBuf>) -> Self {
        audio.set_sample_dir(Some(studio.sample_dir()));
        let audio = Arc::new(Shared::new(audio));
        let io = crate::io::Io::new(audio.clone(), &studio.data_dir);
        Self::with_io(studio, audio, io, ui_dir)
    }

    /// With live input on given ports (tests use fakes).
    pub fn with_io(
        studio: Studio,
        audio: Arc<Shared<Audio>>,
        io: crate::io::Io,
        ui_dir: Option<PathBuf>,
    ) -> Self {
        audio.lock().unwrap().set_project(studio.session.project());
        io.set_project(studio.session.project());
        Self {
            studio: Arc::new(Shared::new(studio)),
            audio,
            changes: broadcast::channel(64).0,
            live: broadcast::channel(256).0,
            ui_dir,
            io: Arc::new(io),
        }
    }

    /// Call after anything that changed the project: the engine plays the new project and
    /// every socket gets it.
    pub fn changed(&self) {
        let rev = {
            let s = self.studio.lock().unwrap();
            {
                let mut a = self.audio.lock().unwrap();
                a.set_sample_dir(Some(s.sample_dir()));
                a.set_project(s.session.project());
            }
            // Never with the audio lock held: live input takes its own lock, then the audio
            // lock (its clock and its notes), so holding both the other way round deadlocks the
            // studio the moment an edit lands while the input loop reads the clock.
            self.io.set_project(s.session.project());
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

#[cfg(test)]
mod shared_tests {
    use super::Shared;

    #[test]
    fn a_panic_while_locked_does_not_poison_it() {
        let m = std::sync::Arc::new(Shared::new(1));
        let m2 = m.clone();
        let r = std::thread::spawn(move || {
            let mut g = m2.lock().unwrap();
            *g = 2;
            panic!("while locked");
        })
        .join();
        assert!(r.is_err());
        *m.lock().unwrap() += 1;
        assert_eq!(*m.lock().unwrap(), 3);
    }
}
