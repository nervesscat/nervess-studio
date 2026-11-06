//! The project's file, as both the HTTP routes (`routes/files.rs`) and the MCP tools change it:
//! the same steps for new, open and save, so the two behave identically.
//!
//! [`Files`] borrows the file state of a [`Studio`] apart from its session, so an MCP call can
//! hold the session (in its `Ctx`) and the file state at once. The file I/O itself
//! (`studio_files::project::{open, save}`) is left to the caller: the HTTP routes run it off
//! the async threads, the MCP while it holds the studio.

use crate::state::Studio;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{Actor, Project, Session, Source};
use studio_files::project as files;

/// A path from a request: absolute as given, relative inside `<data>/projects`.
pub fn resolve(data_dir: &Path, path: &str) -> PathBuf {
    let p = PathBuf::from(path.trim());
    if p.is_absolute() {
        p
    } else {
        data_dir.join("projects").join(p)
    }
}

/// A project file to open: `path` resolved, with the extension added when only that exists.
pub fn resolve_existing(data_dir: &Path, path: &str) -> PathBuf {
    let path = resolve(data_dir, path);
    let with_ext = files::with_extension(&path);
    if !path.exists() && with_ext.is_file() {
        with_ext
    } else {
        path
    }
}

/// `{path, name, dirty, revision}`: the file status the UI shows in its title bar.
pub fn status(session: &Session, path: Option<&Path>, saved_revision: u64) -> Value {
    json!({
        "path": path,
        "name": session.project().name,
        "dirty": session.revision() != saved_revision,
        "revision": session.revision(),
    })
}

/// A new, empty project, named `name` when one is given.
pub fn new_project(name: Option<&str>) -> Project {
    let mut project = Project::default();
    if let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) {
        project.name = name.into();
    }
    project
}

/// The file state of a studio, borrowed apart from its session ([`Studio::files`]).
pub struct Files<'a> {
    pub data_dir: &'a Path,
    /// The file the project was opened from or last saved to; `None` for a new project.
    pub path: &'a mut Option<PathBuf>,
    /// The session revision when the project was last saved or loaded.
    pub saved_revision: &'a mut u64,
    /// The session revision last autosaved.
    pub autosaved_revision: &'a mut u64,
}

impl Files<'_> {
    pub fn dirty(&self, session: &Session) -> bool {
        session.revision() != *self.saved_revision
    }

    pub fn status(&self, session: &Session) -> Value {
        status(session, self.path.as_deref(), *self.saved_revision)
    }

    /// Autosaves the open project if it has unsaved changes (before it is replaced, at shutdown).
    pub fn autosave_if_dirty(&mut self, session: &Session) {
        if !self.dirty(session) || *self.autosaved_revision == session.revision() {
            return;
        }
        match files::autosave(self.data_dir, self.path.as_deref(), session.project()) {
            Ok(_) => *self.autosaved_revision = session.revision(),
            Err(e) => eprintln!("autosave failed: {e}"),
        }
    }

    /// Replaces the project and logs `project_loaded` with the full project, so the action log
    /// can always be replayed from a known state.
    pub fn load(
        &mut self,
        session: &mut Session,
        project: Project,
        path: Option<PathBuf>,
        actor: &Actor,
        source: Source,
    ) {
        session.load(project);
        *self.path = path;
        *self.saved_revision = session.revision();
        *self.autosaved_revision = session.revision();
        let detail = json!({ "project": session.project(), "path": self.path });
        session.note_event(actor, source, "project_loaded", detail);
    }

    /// New or open: autosaves unsaved changes, loads `project` (from `path`, which goes to the
    /// top of the recent projects) and answers the file status.
    pub fn replace(
        &mut self,
        session: &mut Session,
        project: Project,
        path: Option<PathBuf>,
        actor: &Actor,
        source: Source,
    ) -> Value {
        self.autosave_if_dirty(session);
        let name = project.name.clone();
        self.load(session, project, path.clone(), actor, source);
        if let Some(path) = path {
            if let Err(e) = files::add_recent(self.data_dir, &path, &name) {
                eprintln!("recent projects: {e}");
            }
        }
        self.status(session)
    }

    /// After the project at `revision`, named `name`, was written to `path`: that is now its
    /// file, it goes to the top of the recent projects, and the save is logged as an event (it is
    /// not an edit). Edits made while writing keep the project dirty. Answers the file status.
    pub fn saved(
        &mut self,
        session: &mut Session,
        path: PathBuf,
        revision: u64,
        name: &str,
        actor: &Actor,
        source: Source,
    ) -> Value {
        *self.path = Some(path.clone());
        *self.saved_revision = revision;
        if let Err(e) = files::add_recent(self.data_dir, &path, name) {
            eprintln!("recent projects: {e}");
        }
        session.note_event(actor, source, "project_saved", json!({ "path": path }));
        self.status(session)
    }
}

/// The MCP's file tools: the same steps as the HTTP routes, run while the MCP holds the studio.
impl studio_mcp::ProjectFiles for Files<'_> {
    fn status(&self, session: &Session) -> Value {
        Files::status(self, session)
    }

    fn new_project(
        &mut self,
        session: &mut Session,
        actor: &Actor,
        name: Option<&str>,
    ) -> Result<Value, String> {
        Ok(self.replace(session, new_project(name), None, actor, Source::Mcp))
    }

    fn open(&mut self, session: &mut Session, actor: &Actor, path: &str) -> Result<Value, String> {
        let found = resolve_existing(self.data_dir, path);
        let project = files::open(&found).map_err(|e| e.to_string())?;
        Ok(self.replace(session, project, Some(found), actor, Source::Mcp))
    }

    fn save(
        &mut self,
        session: &mut Session,
        actor: &Actor,
        path: Option<&str>,
    ) -> Result<Value, String> {
        let path = match path {
            Some(p) if p.trim().is_empty() => return Err("path is empty".into()),
            Some(p) => resolve(self.data_dir, p),
            None => self
                .path
                .clone()
                .ok_or("the project has no file yet: save it with a path")?,
        };
        let written = files::save(&path, session.project()).map_err(|e| e.to_string())?;
        let name = session.project().name.clone();
        let revision = session.revision();
        Ok(self.saved(session, written, revision, &name, actor, Source::Mcp))
    }

    fn recent(&self) -> Value {
        json!(files::recent(self.data_dir))
    }
}

impl Studio {
    /// The session and the file state, borrowed apart.
    pub fn files(&mut self) -> (&mut Session, Files<'_>) {
        (
            &mut self.session,
            Files {
                data_dir: &self.data_dir,
                path: &mut self.path,
                saved_revision: &mut self.saved_revision,
                autosaved_revision: &mut self.autosaved_revision,
            },
        )
    }
}
