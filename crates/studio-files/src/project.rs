//! Project documents: save/open as JSON with a format version, autosave, recent projects.
//!
//! A project file is `{"format": "nervess-studio", "version": N, "saved_with": "nervess-studio
//! 0.1.0", "project": {...}}` (`saved_with`, the build that wrote it, since 0.1.0; for people
//! and error messages, never for deciding how to read the file). Files written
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
/// The build that writes project files, as their header's `saved_with` says.
pub const SAVED_WITH: &str = concat!("nervess-studio ", env!("CARGO_PKG_VERSION"));
/// The extension given to project files saved without one.
pub const EXTENSION: &str = "nervess";
/// How many recent projects are remembered.
pub const RECENT_LIMIT: usize = 10;
/// The folder next to a project file that keeps its previous versions.
pub const BACKUP_DIR: &str = "Backup";
/// How many previous versions of each project are kept there, unless [`set_backup_limit`] says
/// otherwise.
pub const BACKUP_LIMIT: usize = 10;
/// The most versions a project may keep.
pub const BACKUP_MAX: usize = 100;

static KEEP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(BACKUP_LIMIT);

/// How many previous versions [`save`] keeps (0: none), at most [`BACKUP_MAX`]. The studio sets
/// it from its settings.
pub fn set_backup_limit(n: usize) {
    KEEP.store(n.min(BACKUP_MAX), std::sync::atomic::Ordering::Relaxed);
}

pub fn backup_limit() -> usize {
    KEEP.load(std::sync::atomic::Ordering::Relaxed)
}

/// The project file as JSON text.
pub fn to_json(project: &Project) -> String {
    let doc = json!({
        "format": FORMAT,
        "version": VERSION,
        "saved_with": SAVED_WITH,
        "project": project,
    });
    serde_json::to_string_pretty(&doc).unwrap_or_default()
}

/// Reads a project file's text (`path` is only for error messages).
pub fn from_json(path: &Path, text: &str) -> Result<Project> {
    let not_project = |reason: String| Error::NotAProject {
        path: path.to_path_buf(),
        reason,
    };
    let doc: Value = serde_json::from_str(text).map_err(|e| not_project(e.to_string()))?;
    let written_by = saved_with(&doc);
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
            saved_with: written_by,
        });
    }
    let project = migrate(project, version);
    serde_json::from_value(project).map_err(|e| not_project(e.to_string()))
}

/// The build a file's header says wrote it.
pub fn saved_with(doc: &Value) -> Option<String> {
    doc.get("saved_with")
        .and_then(Value::as_str)
        .map(String::from)
}

/// Brings a saved project from `version` up to [`VERSION`], one step at a time.
fn migrate(project: Value, version: u32) -> Value {
    // 0 → 1: the header was added; the project itself is unchanged.
    let _ = version;
    project
}

/// Saves a project to `path` (atomically). Returns the path written.
///
/// The version it replaces is kept first in [`BACKUP_DIR`] next to it, as
/// `<name> [YYYY-MM-DD HHMMSS].nervess` (UTC), the last [`backup_limit`] of them. A backup that
/// cannot be written does not stop the save.
pub fn save(path: &Path, project: &Project) -> Result<PathBuf> {
    save_keeping(path, project, backup_limit())
}

/// [`save`], keeping the last `keep` versions (0: no backup; older ones beyond stay until a
/// save that keeps some).
pub fn save_keeping(path: &Path, project: &Project, keep: usize) -> Result<PathBuf> {
    let path = with_extension(path);
    let text = to_json(project);
    if let Err(e) = backup(&path, &text, keep) {
        eprintln!("no backup of {}: {e}", path.display());
    }
    write_atomic(&path, text.as_bytes())?;
    // Temporary files of saves that were killed before their rename.
    crate::atomic::clean_leftovers(&path, LEFTOVER_AGE);
    Ok(path)
}

/// How old a temporary file of an earlier save must be before a save deletes it: a save of the
/// same file running right now (another window, the CLI) keeps its own.
const LEFTOVER_AGE: std::time::Duration = std::time::Duration::from_secs(600);

/// Copies the file at `path` into its backup folder, unless it is missing or already `text`.
fn backup(path: &Path, text: &str, keep: usize) -> Result<()> {
    if keep == 0 {
        return Ok(());
    }
    let Ok(old) = std::fs::read(path) else {
        return Ok(());
    };
    if old == text.as_bytes() {
        return Ok(());
    }
    let (Some(dir), Some(stem)) = (path.parent(), path.file_stem()) else {
        return Ok(());
    };
    let stem = stem.to_string_lossy();
    let dir = dir.join(BACKUP_DIR);
    let to = dir.join(format!("{stem} [{}].{EXTENSION}", timestamp(now_secs())));
    write_atomic(&to, &old)?;
    let mut kept = backup_paths(path);
    kept.reverse(); // oldest first
    while kept.len() > keep {
        let _ = std::fs::remove_file(kept.remove(0));
    }
    Ok(())
}

/// The backups of the project at `path`, newest first; `name` is the backup's file stem
/// (`<name> [YYYY-MM-DD HHMMSS]`), `at` when it was written.
pub fn backups(path: &Path) -> Vec<FileEntry> {
    backup_paths(path)
        .into_iter()
        .map(|path| FileEntry {
            name: path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            at: modified_secs(&path).unwrap_or(0),
            path,
        })
        .collect()
}

fn backup_paths(path: &Path) -> Vec<PathBuf> {
    let path = with_extension(path);
    let (Some(dir), Some(stem)) = (path.parent(), path.file_stem()) else {
        return Vec::new();
    };
    let prefix = format!("{} [", stem.to_string_lossy());
    let suffix = format!("].{EXTENSION}");
    let Ok(entries) = std::fs::read_dir(dir.join(BACKUP_DIR)) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy())
                .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(&suffix))
        })
        .collect();
    // The timestamp sorts as text.
    out.sort();
    out.reverse();
    out
}

/// `YYYY-MM-DD HHMMSS` (UTC) for Unix seconds.
fn timestamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}{:02}{:02}",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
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

/// Where the autosave of a project goes: `<data>/autosave/<file stem or project name>.nervess`,
/// with a number when another song has that one: two files called `Song` in two folders, or an
/// unsaved project of that name, each keep their unsaved work.
pub fn autosave_path(data_dir: &Path, path: Option<&Path>, project: &Project) -> PathBuf {
    let dir = data_dir.join("autosave");
    let stem = path
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_stem(&project.name));
    let Some(path) = path else {
        return dir.join(format!("{stem}.{EXTENSION}"));
    };
    let source = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let named = |n: u32| match n {
        1 => dir.join(format!("{stem}.{EXTENSION}")),
        n => dir.join(format!("{stem} {n}.{EXTENSION}")),
    };
    // The one this file has already; one from before the sidecars is taken to be its own.
    let own = |p: &PathBuf| {
        p.exists() && crate::recovery::meta(p).is_none_or(|m| m.source.as_ref() == Some(&source))
    };
    (1..100)
        .map(named)
        .find(own)
        .or_else(|| (1..100).map(named).find(|p| !p.exists()))
        .unwrap_or_else(|| named(1))
}

pub fn autosave(data_dir: &Path, path: Option<&Path>, project: &Project) -> Result<PathBuf> {
    autosave_at(&autosave_path(data_dir, path, project), path, project)
}

/// An autosave path for a project with no file that no other autosave has:
/// `<data>/autosave/<name>.nervess`, else `<name> 2.nervess`, `<name> 3.nervess`, ... So two
/// untitled projects in a row never write over each other's unsaved work.
pub fn free_autosave_path(data_dir: &Path, project: &Project) -> PathBuf {
    let stem = file_stem(&project.name);
    let dir = data_dir.join("autosave");
    let mut to = dir.join(format!("{stem}.{EXTENSION}"));
    let mut n = 2;
    while to.exists() {
        to = dir.join(format!("{stem} {n}.{EXTENSION}"));
        n += 1;
    }
    to
}

/// Writes the autosave of `project` (from the file `path`, if any) to `to`, with its sidecar.
pub fn autosave_at(to: &Path, path: Option<&Path>, project: &Project) -> Result<PathBuf> {
    let to = to.to_path_buf();
    write_atomic(&to, to_json(project).as_bytes())?;
    crate::recovery::write_meta(&to, path, project)?;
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
    // Lists written before paths were kept plain may hold verbatim (`\\?\`) Windows paths.
    list.into_iter()
        .map(|mut e| {
            e.path = crate::paths::plain(e.path);
            e
        })
        .filter(|e| e.path.is_file())
        .collect()
}

/// Puts `path` at the top of the recent projects.
pub fn add_recent(data_dir: &Path, path: &Path, name: &str) -> Result<()> {
    let path = crate::paths::canonical(path);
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

/// Takes `path` off the recent projects (the file itself stays), or clears the list when
/// `path` is `None`.
pub fn forget_recent(data_dir: &Path, path: Option<&Path>) -> Result<()> {
    let mut list = recent(data_dir);
    match path {
        Some(p) => {
            let p = crate::paths::canonical(p);
            list.retain(|e| e.path != p);
        }
        None => list.clear(),
    }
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
    fn recent_projects_can_be_forgotten() {
        let dir = tmp_dir("forget-recent");
        let (a, b) = (dir.join("a.nervess"), dir.join("b.nervess"));
        for f in [&a, &b] {
            save(f, &sample()).unwrap();
            add_recent(&dir, f, "x").unwrap();
        }
        assert_eq!(recent(&dir).len(), 2);
        forget_recent(&dir, Some(&a)).unwrap();
        let left: Vec<_> = recent(&dir).into_iter().map(|e| e.path).collect();
        assert_eq!(left, [crate::paths::canonical(&b)]);
        assert!(a.is_file(), "the file itself stays");
        forget_recent(&dir, None).unwrap();
        assert!(recent(&dir).is_empty());
    }

    #[test]
    fn the_number_of_versions_kept_is_a_setting() {
        let dir = tmp_dir("keep");
        let path = dir.join("Kept.nervess");
        let mut p = sample();
        save_keeping(&path, &p, 2).unwrap();
        let bdir = dir.join(BACKUP_DIR);
        std::fs::create_dir_all(&bdir).unwrap();
        for i in 0..5 {
            std::fs::write(
                bdir.join(format!("Kept [2000-01-01 0000{i:02}].nervess")),
                "{}",
            )
            .unwrap();
        }
        p.tempo_bpm = 101.0;
        save_keeping(&path, &p, 2).unwrap();
        assert_eq!(backups(&path).len(), 2, "the newest two");
        p.tempo_bpm = 104.0;
        save_keeping(&path, &p, 0).unwrap();
        assert_eq!(backups(&path).len(), 2, "0 makes no new backup");
        assert_eq!(open(&path).unwrap().tempo_bpm, 104.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn timestamps_are_utc_dates() {
        assert_eq!(timestamp(0), "1970-01-01 000000");
        assert_eq!(timestamp(951_782_400), "2000-02-29 000000");
        assert_eq!(timestamp(1_793_983_845), "2026-11-06 165045");
    }

    #[test]
    fn saving_over_a_file_keeps_the_last_versions_as_backups() {
        let dir = tmp_dir("backups");
        let path = dir.join("Song.nervess");
        let mut p = sample();
        save(&path, &p).unwrap();
        assert!(backups(&path).is_empty(), "nothing replaced yet");
        save(&path, &p).unwrap();
        assert!(
            backups(&path).is_empty(),
            "the same content is not backed up"
        );
        p.tempo_bpm = 99.0;
        save(&path, &p).unwrap();
        let b = backups(&path);
        assert_eq!(b.len(), 1);
        assert_eq!(
            open(&b[0].path).unwrap().tempo_bpm,
            sample().tempo_bpm,
            "the old version"
        );
        assert_eq!(open(&path).unwrap().tempo_bpm, 99.0);
        // Older backups beyond the limit go; other projects' backups stay.
        let bdir = dir.join(BACKUP_DIR);
        for i in 0..BACKUP_LIMIT + 3 {
            std::fs::write(
                bdir.join(format!("Song [2000-01-01 0000{i:02}].nervess")),
                "{}",
            )
            .unwrap();
        }
        std::fs::write(bdir.join("Other [2000-01-01 000000].nervess"), "{}").unwrap();
        p.tempo_bpm = 100.0;
        save(&path, &p).unwrap();
        let b = backups(&path);
        assert_eq!(b.len(), BACKUP_LIMIT);
        assert_eq!(
            open(&b[0].path).unwrap().tempo_bpm,
            99.0,
            "the newest is kept"
        );
        assert!(bdir.join("Other [2000-01-01 000000].nervess").is_file());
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
        assert_eq!(doc["saved_with"], SAVED_WITH);
        assert!(SAVED_WITH.starts_with("nervess-studio 0."));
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
            Err(Error::TooNew {
                saved_with: None,
                ..
            })
        ));
        // The error names the build that wrote the file, when the file says.
        let newer = json!({
            "format": FORMAT,
            "version": VERSION + 1,
            "saved_with": "nervess-studio 9.1.0",
            "project": p,
        });
        let e = from_json(Path::new("new.nervess"), &newer.to_string()).unwrap_err();
        let msg = e.to_string();
        assert!(msg.contains("saved by nervess-studio 9.1.0"), "{msg}");
        assert!(msg.contains(SAVED_WITH), "{msg}");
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
    fn files_of_one_name_in_two_folders_have_an_autosave_each() {
        let dir = tmp_dir("autosave-twins");
        let p = sample();
        let sketch = autosave(&dir, None, &p).unwrap();
        let one = autosave(&dir, Some(Path::new("/one/Song.nervess")), &p).unwrap();
        let two = autosave(&dir, Some(Path::new("/two/Song.nervess")), &p).unwrap();
        assert_eq!(autosaves(&dir).len(), 3);
        assert!(sketch != one && one != two);
        // Each goes on with its own, also when one before it is gone.
        crate::recovery::discard(&dir, &sketch).unwrap();
        let again = autosave(&dir, Some(Path::new("/two/Song.nervess")), &p).unwrap();
        assert_eq!(again, two);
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
