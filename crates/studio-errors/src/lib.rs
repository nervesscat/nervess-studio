//! The dev error log: every warning, error and panic the studio raises, one JSON line each in
//! `<data>/logs/errors.jsonl`, linked to the action log (the seq of the last entry written when
//! it happened). Developers and agents read it back to debug; nothing in the normal UI shows it.
//!
//! - [`open`] starts the file and [`install_panic_hook`] catches panics on every thread; the
//!   server's logging ([`studio_server`]'s `logging::init`) does both and adds [`ErrorLayer`],
//!   which turns `tracing` warnings and errors from the studio's crates into records.
//! - [`report`] appends a [`Record`] from any thread that may block briefly (not the audio thread).
//! - The action log calls [`note_action`] after each entry it writes and [`note_action_paused`]
//!   while it is paused, so a record carries the seq it came after.

pub mod audio;
pub mod file;
pub mod layer;
pub mod query;
pub mod record;

pub use audio::{spawn_drainer, Kind as AudioKind, Sender as AudioSender};
pub use file::ErrorFile;
pub use layer::{install_panic_hook, source_for_target, ErrorLayer};
pub use query::default_path;
pub use record::{Level, Record, Source};

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SINK: Mutex<Option<ErrorFile>> = Mutex::new(None);
/// Seq of the last action-log entry written in this process; 0 when there is none.
static ACTION_SEQ: AtomicU64 = AtomicU64::new(0);
static ACTION_PAUSED: AtomicBool = AtomicBool::new(false);
static SESSION: OnceLock<String> = OnceLock::new();

/// Starts appending records to `path` (usually `<data>/logs/errors.jsonl`). A second call
/// replaces the file.
pub fn open(path: &Path) -> std::io::Result<()> {
    let file = ErrorFile::open(path)?;
    *lock_sink() = Some(file);
    Ok(())
}

/// Stops appending (records are then dropped).
pub fn close() {
    *lock_sink() = None;
}

/// Whether [`open`] has been called (and not [`close`]d).
pub fn is_open() -> bool {
    lock_sink().is_some()
}

fn lock_sink() -> MutexGuard<'static, Option<ErrorFile>> {
    SINK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Appends a record. Failures to write are dropped: the error log must never take the studio
/// down with it.
pub fn report(rec: Record) {
    if let Some(file) = lock_sink().as_mut() {
        let _ = file.append(&rec);
    }
}

/// The action log wrote entry `seq`.
pub fn note_action(seq: u64) {
    ACTION_SEQ.store(seq, Ordering::Relaxed);
    ACTION_PAUSED.store(false, Ordering::Relaxed);
}

/// The action log is paused: nothing is recorded after the last seq.
pub fn note_action_paused() {
    ACTION_PAUSED.store(true, Ordering::Relaxed);
}

/// (seq of the last action-log entry, whether it is paused) as a record would link them now.
pub fn action_link() -> (Option<u64>, bool) {
    let seq = ACTION_SEQ.load(Ordering::Relaxed);
    let seq = (seq > 0).then_some(seq);
    (seq, seq.is_some() && ACTION_PAUSED.load(Ordering::Relaxed))
}

/// Identifies this run of the studio: start time and process id.
pub fn session() -> &'static str {
    SESSION.get_or_init(|| format!("{:x}-{:x}", record::now_ms(), std::process::id()))
}

#[cfg(test)]
pub(crate) fn test_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_link_to_the_action_log_and_survive_rotation() {
        let _g = test_lock();
        let dir = std::env::temp_dir().join(format!("errlog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("errors.jsonl");
        open(&path).unwrap();
        note_action(41);
        report(Record::new(Level::Error, Source::Files, "save failed"));
        note_action_paused();
        report(Record::new(
            Level::Error,
            Source::Files,
            "save failed again",
        ));
        note_action(42);
        let recs = file::read_all(&path).unwrap();
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].action_seq, Some(41));
        assert!(!recs[0].action_paused);
        assert_eq!(recs[1].action_seq, Some(41));
        assert!(recs[1].action_paused);
        assert_eq!(recs[0].session, session());
        close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_file_rotates_past_its_cap() {
        let dir = std::env::temp_dir().join(format!("errlog-rot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("errors.jsonl");
        let mut f = ErrorFile::open(&path).unwrap().with_cap(600);
        for i in 0..20 {
            f.append(&Record::new(Level::Warn, Source::Other, format!("n {i}")))
                .unwrap();
        }
        assert!(file::rotated(&path, 1).exists());
        let all = file::read_all(&path).unwrap();
        assert!(!all.is_empty() && all.len() <= 20);
        assert_eq!(all.last().unwrap().message, "n 19");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
