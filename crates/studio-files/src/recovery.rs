//! Crash recovery: autosaves that remember which file they belong to, and a marker that says
//! whether the last session ended cleanly.
//!
//! Every autosave `<data>/autosave/<stem>.nervess` gets a sidecar `<stem>.meta.json`
//! ([`AutosaveMeta`]) naming the project file it was taken from (or none, for a project never
//! saved). A session writes `<data>/autosave/running.json` when it starts and removes it when it
//! stops cleanly; a marker found at start means the last session did not stop (a crash, a kill,
//! a power cut), and it is kept as `crashed.json` until the human has dealt with the unsaved
//! work.
//!
//! [`unsaved_work`] lists the autosaves newer than the file they belong to (or with no file):
//! what "recover unsaved work?" offers.

use crate::project::{self, EXTENSION};
use crate::{io_err, now_secs, write_atomic, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use studio_core::Project;

const RUNNING: &str = "running.json";
const CRASHED: &str = "crashed.json";

fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("autosave")
}

/// What an autosave knows about where it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutosaveMeta {
    /// The project file the autosaved project belongs to; `None` when it was never saved.
    pub source: Option<PathBuf>,
    pub name: String,
    /// Unix seconds when the autosave was written.
    pub at: u64,
    pub tracks: usize,
    pub clips: usize,
}

fn meta_path(autosave: &Path) -> PathBuf {
    autosave.with_extension("meta.json")
}

/// Writes the sidecar of the autosave at `autosave`. Called by [`project::autosave`].
pub(crate) fn write_meta(autosave: &Path, source: Option<&Path>, project: &Project) -> Result<()> {
    let meta = AutosaveMeta {
        source: source.map(|p| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())),
        name: project.name.clone(),
        at: now_secs(),
        tracks: project.tracks.len(),
        clips: project.clips.len(),
    };
    let text = serde_json::to_string_pretty(&meta).unwrap_or_default();
    write_atomic(&meta_path(autosave), text.as_bytes())
}

/// The sidecar of an autosave, if it has one.
pub fn meta(autosave: &Path) -> Option<AutosaveMeta> {
    let text = std::fs::read_to_string(meta_path(autosave)).ok()?;
    serde_json::from_str(&text).ok()
}

/// The previous session, as its marker recorded it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionMarker {
    pub pid: u32,
    /// Unix seconds when that session started.
    pub started: u64,
}

/// Marks a session as running. Returns the marker of a previous session that never stopped
/// cleanly, if there was one; it is kept (see [`crashed`]) until [`dismiss_crash`].
pub fn begin_session(data_dir: &Path) -> Result<Option<SessionMarker>> {
    let running = dir(data_dir).join(RUNNING);
    let previous = std::fs::read_to_string(&running)
        .ok()
        .map(|t| serde_json::from_str(&t).unwrap_or(SessionMarker { pid: 0, started: 0 }));
    if previous.is_some() {
        let crashed = dir(data_dir).join(CRASHED);
        std::fs::rename(&running, &crashed).map_err(io_err(&crashed))?;
    }
    let me = SessionMarker {
        pid: std::process::id(),
        started: now_secs(),
    };
    write_atomic(
        &running,
        serde_json::to_string(&me).unwrap_or_default().as_bytes(),
    )?;
    Ok(previous)
}

/// The session stopped cleanly: removes its marker.
pub fn end_session(data_dir: &Path) {
    let _ = std::fs::remove_file(dir(data_dir).join(RUNNING));
}

/// The session before this one that did not stop cleanly, until it is dismissed.
pub fn crashed(data_dir: &Path) -> Option<SessionMarker> {
    let text = std::fs::read_to_string(dir(data_dir).join(CRASHED)).ok()?;
    Some(serde_json::from_str(&text).unwrap_or(SessionMarker { pid: 0, started: 0 }))
}

/// Forgets that the last session crashed (the human has seen what it left).
pub fn dismiss_crash(data_dir: &Path) {
    let _ = std::fs::remove_file(dir(data_dir).join(CRASHED));
}

/// An autosave holding work its project file does not have.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unsaved {
    /// The autosave file: open it to recover.
    pub autosave: PathBuf,
    /// The project file it belongs to; `None` for a project never saved.
    pub source: Option<PathBuf>,
    pub name: String,
    /// Unix seconds when it was autosaved.
    pub at: u64,
    /// Unix seconds when the project file was last written, if it exists.
    pub saved_at: Option<u64>,
    pub tracks: usize,
    pub clips: usize,
}

/// The autosaves newer than their project file (or with none), newest first.
pub fn unsaved_work(data_dir: &Path) -> Vec<Unsaved> {
    let mut out: Vec<Unsaved> = project::autosaves(data_dir)
        .into_iter()
        .filter_map(|entry| {
            let meta = meta(&entry.path);
            let source = meta.as_ref().and_then(|m| m.source.clone());
            let saved_at = source.as_deref().and_then(modified_secs);
            if saved_at.is_some_and(|saved| saved >= entry.at) {
                return None;
            }
            Some(Unsaved {
                name: meta
                    .as_ref()
                    .map_or_else(|| entry.name.clone(), |m| m.name.clone()),
                tracks: meta.as_ref().map_or(0, |m| m.tracks),
                clips: meta.as_ref().map_or(0, |m| m.clips),
                autosave: entry.path,
                source,
                at: entry.at,
                saved_at,
            })
        })
        .collect();
    out.sort_by(|a, b| b.at.cmp(&a.at));
    out
}

/// Whether `path` is an autosave in this data dir (and nothing else may be discarded).
pub fn is_autosave(data_dir: &Path, path: &Path) -> bool {
    let (Ok(d), Ok(p)) = (
        std::fs::canonicalize(dir(data_dir)),
        std::fs::canonicalize(path),
    ) else {
        return false;
    };
    p.parent() == Some(d.as_path()) && p.extension().is_some_and(|x| x == EXTENSION)
}

/// Deletes an autosave and its sidecar.
pub fn discard(data_dir: &Path, autosave: &Path) -> Result<()> {
    if !is_autosave(data_dir, autosave) {
        return Err(crate::Error::Invalid {
            path: autosave.to_path_buf(),
            reason: "not an autosave of this studio".into(),
        });
    }
    std::fs::remove_file(autosave).map_err(io_err(autosave))?;
    let _ = std::fs::remove_file(meta_path(autosave));
    Ok(())
}

/// How often the studio autosaves (see `studio-server`'s autosave loop). Kept in
/// `<data>/autosave/settings.json`; `NERVESS_AUTOSAVE_INTERVAL` and `NERVESS_AUTOSAVE_IDLE`
/// (seconds) override it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    /// At most this long between autosaves while there are unsaved changes.
    pub interval_secs: u64,
    /// Autosave this long after the last edit (0: only on the interval).
    pub idle_secs: u64,
    /// How many previous versions each save keeps next to the project (0: none).
    pub backups_keep: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            backups_keep: project::BACKUP_LIMIT,
            interval_secs: 120,
            idle_secs: 10,
        }
    }
}

impl Settings {
    /// Shortest and longest interval accepted.
    pub const MIN_INTERVAL: u64 = 1;
    pub const MAX_INTERVAL: u64 = 3600;

    /// Values clamped to what makes sense.
    pub fn clamped(self) -> Self {
        Self {
            enabled: self.enabled,
            interval_secs: self
                .interval_secs
                .clamp(Self::MIN_INTERVAL, Self::MAX_INTERVAL),
            idle_secs: self.idle_secs.min(Self::MAX_INTERVAL),
            backups_keep: self.backups_keep.min(project::BACKUP_MAX),
        }
    }
}

/// Where the autosave settings are kept.
pub fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("autosave").join("settings.json")
}

fn defaults() -> &'static Mutex<HashMap<PathBuf, Settings>> {
    static D: OnceLock<Mutex<HashMap<PathBuf, Settings>>> = OnceLock::new();
    D.get_or_init(Default::default)
}

/// The settings a data dir has until someone changes them (the server's config file and
/// `--autosave` set these).
pub fn set_default_settings(data_dir: &Path, s: Settings) {
    if let Ok(mut d) = defaults().lock() {
        d.insert(data_dir.to_path_buf(), s.clamped());
    }
}

/// The settings in effect: the defaults ([`set_default_settings`], else [`Settings::default`]),
/// then the settings file's values, then the environment's overrides. Also makes
/// [`project::save`] keep `backups_keep` versions.
pub fn load_settings(data_dir: &Path) -> Settings {
    let base = defaults()
        .lock()
        .ok()
        .and_then(|d| d.get(data_dir).copied())
        .unwrap_or_default();
    let file: Option<serde_json::Value> = std::fs::read_to_string(settings_path(data_dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    let mut s = base;
    if let Some(f) = file {
        if let Some(v) = f.get("enabled").and_then(|v| v.as_bool()) {
            s.enabled = v;
        }
        if let Some(v) = f.get("interval_secs").and_then(|v| v.as_u64()) {
            s.interval_secs = v;
        }
        if let Some(v) = f.get("idle_secs").and_then(|v| v.as_u64()) {
            s.idle_secs = v;
        }
        if let Some(v) = f.get("backups_keep").and_then(|v| v.as_u64()) {
            s.backups_keep = v as usize;
        }
    }
    let env = |k: &str| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
    };
    if let Some(v) = env("NERVESS_AUTOSAVE_INTERVAL") {
        s.interval_secs = v;
    }
    if let Some(v) = env("NERVESS_AUTOSAVE_IDLE") {
        s.idle_secs = v;
    }
    let s = s.clamped();
    // Saves keep as many versions as the settings say.
    project::set_backup_limit(s.backups_keep);
    s
}

pub fn save_settings(data_dir: &Path, s: Settings) -> Result<Settings> {
    let s = s.clamped();
    let text = serde_json::to_string_pretty(&s).unwrap_or_default();
    write_atomic(&settings_path(data_dir), text.as_bytes())?;
    Ok(load_settings(data_dir))
}

fn modified_secs(path: &Path) -> Option<u64> {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{apply, Command, TrackKind};

    #[test]
    fn defaults_hold_until_the_file_says_otherwise() {
        let d = tmp("defaults");
        set_default_settings(
            &d,
            Settings {
                interval_secs: 30,
                ..Settings::default()
            },
        );
        if std::env::var("NERVESS_AUTOSAVE_INTERVAL").is_err() {
            assert_eq!(load_settings(&d).interval_secs, 30);
            write_atomic(&settings_path(&d), br#"{"interval_secs": 90}"#).unwrap();
            assert_eq!(load_settings(&d).interval_secs, 90);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn settings_round_trip_and_clamp() {
        let d = tmp("settings");
        let _ = std::fs::remove_dir_all(&d);
        let back = save_settings(
            &d,
            Settings {
                enabled: false,
                interval_secs: 0,
                idle_secs: 99_999,
                ..Settings::default()
            },
        )
        .unwrap();
        if std::env::var("NERVESS_AUTOSAVE_INTERVAL").is_err() {
            assert_eq!(back.interval_secs, Settings::MIN_INTERVAL);
        }
        if std::env::var("NERVESS_AUTOSAVE_IDLE").is_err() {
            assert_eq!(back.idle_secs, Settings::MAX_INTERVAL);
        }
        assert!(!back.enabled);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nervess-recovery-{tag}-{}-{}",
            std::process::id(),
            now_secs()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn song(name: &str) -> Project {
        let mut p = Project {
            name: name.into(),
            ..Project::default()
        };
        apply(
            &mut p,
            &Command::AddTrack {
                name: "Lead".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap();
        p
    }

    #[test]
    fn a_marker_left_running_reads_as_a_crash_until_dismissed() {
        let d = tmp("marker");
        assert_eq!(begin_session(&d).unwrap(), None);
        end_session(&d);
        assert_eq!(begin_session(&d).unwrap(), None, "a clean stop is no crash");
        // No end_session: the process died.
        let prev = begin_session(&d).unwrap().expect("the crash is seen");
        assert_eq!(prev.pid, std::process::id());
        assert!(crashed(&d).is_some());
        end_session(&d);
        assert!(crashed(&d).is_some(), "kept until the human dismisses it");
        dismiss_crash(&d);
        assert!(crashed(&d).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn unsaved_work_is_autosaves_newer_than_their_file() {
        let d = tmp("unsaved");
        let file = d.join("projects").join("Song.nervess");
        project::save(&file, &song("Song")).unwrap();
        // Autosaved after the save: unsaved work, from that file.
        let auto = project::autosave(&d, Some(&file), &song("Song")).unwrap();
        let untitled = project::autosave(&d, None, &song("Sketch")).unwrap();
        // Make the file clearly older than its autosave.
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let work = unsaved_work(&d);
        assert_eq!(work.len(), 2, "{work:?}");
        let from_file = work.iter().find(|w| w.autosave == auto).unwrap();
        assert_eq!(
            from_file.source.as_deref(),
            Some(std::path::absolute(&file).unwrap().as_path())
        );
        assert_eq!(from_file.tracks, 1);
        assert!(from_file.saved_at.is_some());
        let sketch = work.iter().find(|w| w.autosave == untitled).unwrap();
        assert_eq!(sketch.source, None);
        assert_eq!(sketch.name, "Sketch");

        // Saved again later: no longer unsaved.
        project::save(&file, &song("Song v2")).unwrap();
        let future = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(future)
            .unwrap();
        let work = unsaved_work(&d);
        assert_eq!(work.len(), 1);
        assert_eq!(work[0].autosave, untitled);

        discard(&d, &untitled).unwrap();
        assert!(unsaved_work(&d).is_empty());
        assert!(!untitled.exists() && !meta_path(&untitled).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_autosaves_can_be_discarded() {
        let d = tmp("discard");
        let file = d.join("projects").join("Keep.nervess");
        project::save(&file, &song("Keep")).unwrap();
        assert!(discard(&d, &file).is_err());
        assert!(file.exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
