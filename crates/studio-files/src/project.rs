//! Project documents: save/open as JSON with a format version, autosave, recent projects.
//!
//! A project file is `{"format": "nervess-studio", "version": N, "project": {...}}`. Files written
//! before the format had a header (a bare `Project`) open as version 0. Opening migrates older
//! versions forward; a file from a newer build is refused rather than half-read.

use crate::{io_err, now_secs, write_atomic, Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::Project;

pub const FORMAT: &str = "nervess-studio";
/// The format version this build writes. Bump it with a step in [`migrate`] when the saved shape
/// of the project changes in a way serde defaults cannot absorb.
pub const VERSION: u32 = 1;
/// The extension given to project files saved without one.
pub const EXTENSION: &str = "nervess";
/// How many recent projects are remembered.
pub const RECENT_LIMIT: usize = 10;

/// The project file as JSON text.
pub fn to_json(project: &Project) -> String {
    let doc = json!({ "format": FORMAT, "version": VERSION, "project": project });
    serde_json::to_string_pretty(&doc).unwrap_or_default()
}

/// Reads a project file's text (`path` is only for error messages).
pub fn from_json(path: &Path, text: &str) -> Result<Project> {
    let not_project = |reason: String| Error::NotAProject {
        path: path.to_path_buf(),
        reason,
    };
    let doc: Value = serde_json::from_str(text).map_err(|e| not_project(e.to_string()))?;
    let (version, project) = match doc.get("format") {
        Some(f) if f == FORMAT => {
            let version = doc
                .get("version")
                .and_then(Value::as_u64)
                .ok_or_else(|| not_project("no version".into()))? as u32;
            let project = doc
                .get("project")
                .cloned()
                .ok_or_else(|| not_project("no project".into()))?;
            (version, project)
        }
        Some(f) => return Err(not_project(format!("format {f}"))),
        // Before the header: the bare project.
        None if doc.get("tracks").is_some() => (0, doc),
        None => return Err(not_project("no format header".into())),
    };
    if version > VERSION {
        return Err(Error::TooNew {
            path: path.to_path_buf(),
            version,
        });
    }
    let project = migrate(project, version);
    serde_json::from_value(project).map_err(|e| not_project(e.to_string()))
}

/// Brings a saved project from `version` up to [`VERSION`], one step at a time.
fn migrate(project: Value, version: u32) -> Value {
    // 0 → 1: the header was added; the project itself is unchanged.
    let _ = version;
    project
}

/// Saves a project to `path` (atomically). Returns the path written.
pub fn save(path: &Path, project: &Project) -> Result<PathBuf> {
    let path = with_extension(path);
    write_atomic(&path, to_json(project).as_bytes())?;
    Ok(path)
}

pub fn open(path: &Path) -> Result<Project> {
    let text = std::fs::read_to_string(path).map_err(io_err(path))?;
    from_json(path, &text)
}

/// `path`, with [`EXTENSION`] added if it has none.
pub fn with_extension(path: &Path) -> PathBuf {
    if path.extension().is_some() {
        path.to_path_buf()
    } else {
        path.with_extension(EXTENSION)
    }
}

/// Names Windows reserves for devices, with or without an extension.
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// A file name made from a project name: letters, digits, `-`, `_` and spaces kept, and valid
/// on every platform (no Windows device names).
pub fn file_stem(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim();
    if s.is_empty() {
        return "Untitled".into();
    }
    let s: String = s.chars().take(80).collect();
    let s = s.trim_end().to_string();
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(&s)) {
        format!("{s}_")
    } else {
        s
    }
}

/// Where the autosave of a project goes: `<data>/autosave/<file stem or project name>.nervess`.
pub fn autosave_path(data_dir: &Path, path: Option<&Path>, project: &Project) -> PathBuf {
    let stem = path
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_stem(&project.name));
    data_dir
        .join("autosave")
        .join(format!("{stem}.{EXTENSION}"))
}

pub fn autosave(data_dir: &Path, path: Option<&Path>, project: &Project) -> Result<PathBuf> {
    let to = autosave_path(data_dir, path, project);
    write_atomic(&to, to_json(project).as_bytes())?;
    Ok(to)
}

/// The autosave of this project when it is newer than the saved file (or there is no saved
/// file): what the UI offers to recover after a crash.
pub fn recovery(data_dir: &Path, path: Option<&Path>, project: &Project) -> Option<FileEntry> {
    let auto = autosave_path(data_dir, path, project);
    let at = modified_secs(&auto)?;
    if path
        .and_then(modified_secs)
        .is_some_and(|saved| saved >= at)
    {
        return None;
    }
    Some(FileEntry {
        name: project.name.clone(),
        path: auto,
        at,
    })
}

fn modified_secs(path: &Path) -> Option<u64> {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
}

/// A file in a listing (recent projects, autosaves).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: PathBuf,
    /// The project's name when it was last opened or saved.
    pub name: String,
    /// Unix time in seconds: last opened/saved (recent) or written (autosave).
    pub at: u64,
}

/// The autosaves, newest first.
pub fn autosaves(data_dir: &Path) -> Vec<FileEntry> {
    let Ok(dir) = std::fs::read_dir(data_dir.join("autosave")) else {
        return Vec::new();
    };
    let mut out: Vec<FileEntry> = dir
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == EXTENSION))
        .map(|e| {
            let path = e.path();
            let at = modified_secs(&path).unwrap_or(0);
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            FileEntry { path, name, at }
        })
        .collect();
    out.sort_by(|a, b| b.at.cmp(&a.at));
    out
}

fn recent_file(data_dir: &Path) -> PathBuf {
    data_dir.join("recent.json")
}

/// Recent projects, most recent first; files that no longer exist are left out.
pub fn recent(data_dir: &Path) -> Vec<FileEntry> {
    let list: Vec<FileEntry> = std::fs::read_to_string(recent_file(data_dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    list.into_iter().filter(|e| e.path.is_file()).collect()
}

/// Puts `path` at the top of the recent projects.
pub fn add_recent(data_dir: &Path, path: &Path, name: &str) -> Result<()> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut list = recent(data_dir);
    list.retain(|e| e.path != path);
    list.insert(
        0,
        FileEntry {
            path,
            name: name.into(),
            at: now_secs(),
        },
    );
    list.truncate(RECENT_LIMIT);
    let text = serde_json::to_string_pretty(&list).unwrap_or_default();
    write_atomic(&recent_file(data_dir), text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{apply, Command, TrackKind};

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("studio-files-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample() -> Project {
        let mut p = Project::default();
        apply(
            &mut p,
            &Command::AddTrack {
                name: "Bass".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap();
        p.name = "Song".into();
        p.tempo_bpm = 97.0;
        p
    }

    #[test]
    fn saves_and_opens_with_a_header() {
        let dir = tmp_dir("roundtrip");
        let p = sample();
        let path = save(&dir.join("song"), &p).unwrap();
        assert_eq!(path, dir.join("song.nervess"));
        let text = std::fs::read_to_string(&path).unwrap();
        let doc: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(doc["format"], FORMAT);
        assert_eq!(doc["version"], VERSION);
        assert_eq!(open(&path).unwrap(), p);

        add_recent(&dir, &path, "Song").unwrap();
        add_recent(&dir, &path, "Song").unwrap();
        let r = recent(&dir);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].name, "Song");
    }

    #[test]
    fn opens_bare_projects_and_refuses_newer_ones() {
        let p = sample();
        let bare = serde_json::to_string(&p).unwrap();
        assert_eq!(from_json(Path::new("old.json"), &bare).unwrap(), p);

        let newer = json!({ "format": FORMAT, "version": VERSION + 1, "project": p }).to_string();
        assert!(matches!(
            from_json(Path::new("new.nervess"), &newer),
            Err(Error::TooNew { .. })
        ));
        assert!(from_json(Path::new("x.json"), r#"{"hello": 1}"#).is_err());
    }

    #[test]
    fn autosaves_by_file_or_project_name() {
        let dir = tmp_dir("autosave");
        let p = sample();
        let a = autosave(&dir, None, &p).unwrap();
        assert_eq!(a, dir.join("autosave").join("Song.nervess"));
        let b = autosave(&dir, Some(Path::new("/x/My Mix.nervess")), &p).unwrap();
        assert_eq!(b, dir.join("autosave").join("My Mix.nervess"));
        assert_eq!(autosaves(&dir).len(), 2);
        assert_eq!(open(&b).unwrap(), p);
    }

    #[test]
    fn file_stems_are_valid_everywhere() {
        assert_eq!(file_stem("My Song: v2/final?"), "My Song_ v2_final_");
        assert_eq!(file_stem("  "), "Untitled");
        assert_eq!(file_stem("con"), "con_");
        assert_eq!(file_stem("COM1"), "COM1_");
        assert_eq!(file_stem("Console"), "Console");
        assert_eq!(file_stem(&"a".repeat(100)).len(), 80);
    }
}
