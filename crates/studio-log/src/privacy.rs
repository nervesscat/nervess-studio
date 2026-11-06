//! Privacy controls over the action log: pause logging, and forget a time range.
//!
//! **Pausing** is a marker file next to the log (`actions.paused` for `actions.jsonl`): while it
//! exists [`crate::ActionLog`] records nothing. A file rather than a flag on the log so that
//! anything with the data folder (the server, an MCP tool, the human with a file manager) can
//! pause and see whether logging is paused, and so a pause survives a restart.
//!
//! **Forgetting** drops every entry in a time range from the live log and its rotated files.
//! Files are rewritten in place (truncated, not replaced), so an [`crate::ActionLog`] that has
//! the live file open keeps appending to it. Sequence numbers are left as they were: the gap
//! shows that something was forgotten, not what.
//!
//! Both leave the shadow replay ([`crate::replay`]) out of step with the project: commands it
//! never saw. So resuming and forgetting are logged as events carrying the project as it is
//! now (`logging_resumed`, `log_forgotten`: `detail.project`), which the replay resets to.

use crate::{read_all, rotated_path, Entry, ROTATED_KEPT};
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use studio_core::{Actor, Session, Source};

/// Logged before the marker is written: the last entry before the gap.
pub const PAUSED_EVENT: &str = "logging_paused";
/// Logged once the marker is gone, with `detail.project`.
pub const RESUMED_EVENT: &str = "logging_resumed";
/// Logged after a forget, with `detail.project` and the range, never the content.
pub const FORGOTTEN_EVENT: &str = "log_forgotten";

/// `actions.jsonl` → `actions.paused`.
pub fn paused_path(log: &Path) -> PathBuf {
    log.with_extension("paused")
}

pub fn is_paused(log: &Path) -> bool {
    paused_path(log).exists()
}

/// Stops logging until [`resume`]. Idempotent.
pub fn pause(log: &Path) -> std::io::Result<()> {
    if let Some(dir) = log.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(paused_path(log), b"logging paused\n")
}

/// Logging records again. Idempotent.
pub fn resume(log: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(paused_path(log)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// What a forget removed.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Forgotten {
    pub entries: usize,
    pub first_seq: Option<u64>,
    pub last_seq: Option<u64>,
}

/// Removes every entry with `since_ms <= at_ms <= until_ms` from the log at `log` and its
/// rotated files. Files with nothing in the range are left untouched. Unreadable lines are kept.
pub fn forget(log: &Path, since_ms: u64, until_ms: u64) -> std::io::Result<Forgotten> {
    let mut out = Forgotten::default();
    if since_ms > until_ms {
        return Ok(out);
    }
    let files =
        std::iter::once(log.to_path_buf()).chain((1..=ROTATED_KEPT).map(|n| rotated_path(log, n)));
    for path in files {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut kept = Vec::new();
        let mut dropped = 0;
        for line in text.lines() {
            let forget = serde_json::from_str::<Entry>(line)
                .ok()
                .filter(|e| (since_ms..=until_ms).contains(&e.at_ms));
            match forget {
                Some(e) => {
                    dropped += 1;
                    out.first_seq = Some(out.first_seq.map_or(e.seq, |s| s.min(e.seq)));
                    out.last_seq = Some(out.last_seq.map_or(e.seq, |s| s.max(e.seq)));
                }
                None => kept.push(line),
            }
        }
        if dropped == 0 {
            continue;
        }
        // In place: File::create truncates the same file, so open appenders stay valid.
        let mut w = BufWriter::new(File::create(&path)?);
        for line in kept {
            writeln!(w, "{line}")?;
        }
        w.flush()?;
        out.entries += dropped;
    }
    Ok(out)
}

/// Pauses or resumes logging for `session`, whose sink is the log at `log`, logging the change:
/// `logging_paused` while it is still recorded, `logging_resumed` with the project once it is
/// recorded again. Returns whether logging is now paused.
pub fn set_paused(
    session: &mut Session,
    actor: &Actor,
    source: Source,
    log: &Path,
    paused: bool,
) -> std::io::Result<bool> {
    match (paused, is_paused(log)) {
        (true, false) => {
            session.note_event(actor, source, PAUSED_EVENT, json!({}));
            pause(log)?;
        }
        (false, true) => {
            resume(log)?;
            // The project changed unlogged while paused: give the replay a fresh start.
            let detail = json!({ "project": session.project() });
            session.note_event(actor, source, RESUMED_EVENT, detail);
        }
        _ => {}
    }
    Ok(is_paused(log))
}

/// What a forget of a range would remove, without removing anything.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Preview {
    pub entries: usize,
    /// `command`, `undo`, `event`... → entries.
    pub by_action: BTreeMap<&'static str, usize>,
    pub first_seq: Option<u64>,
    pub last_seq: Option<u64>,
}

pub fn preview(log: &Path, since_ms: u64, until_ms: u64) -> Preview {
    let found = in_range(log, since_ms, until_ms);
    let mut by_action = BTreeMap::new();
    for e in &found {
        *by_action
            .entry(crate::query::action_name(&e.action))
            .or_default() += 1;
    }
    Preview {
        entries: found.len(),
        by_action,
        first_seq: found.iter().map(|e| e.seq).min(),
        last_seq: found.iter().map(|e| e.seq).max(),
    }
}

/// [`forget`] for a running session: also drops a saved `taste.md` next to the log (it may
/// hold what was forgotten) and logs `log_forgotten` with the range, the count and the project
/// (never what was forgotten).
pub fn forget_for(
    session: &mut Session,
    actor: &Actor,
    source: Source,
    log: &Path,
    since_ms: u64,
    until_ms: u64,
) -> std::io::Result<Forgotten> {
    let gone = forget(log, since_ms, until_ms)?;
    if let Some(dir) = log.parent() {
        let _ = std::fs::remove_file(dir.join("taste.md"));
    }
    let detail = json!({
        "since_ms": since_ms,
        "until_ms": until_ms,
        "entries": gone.entries,
        "project": session.project(),
    });
    session.note_event(actor, source, FORGOTTEN_EVENT, detail);
    Ok(gone)
}

/// Entries of the log in a time range, for showing what a forget would remove.
pub fn in_range(log: &Path, since_ms: u64, until_ms: u64) -> Vec<Entry> {
    let mut all = Vec::new();
    for n in (1..=ROTATED_KEPT).rev() {
        all.extend(read_all(&rotated_path(log, n)).unwrap_or_default());
    }
    all.extend(read_all(log).unwrap_or_default());
    all.retain(|e| (since_ms..=until_ms).contains(&e.at_ms));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{read_all_rotated, ActionLog};
    use serde_json::json;
    use studio_core::{Actor, Command, Project, Session, Source};

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("studio-log-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn tempo(s: &mut Session, bpm: f64) {
        s.execute(&Actor::human(), Source::Ui, Command::SetTempo { bpm })
            .unwrap();
    }

    #[test]
    fn nothing_is_recorded_while_paused_and_the_sequence_continues() {
        let d = dir("pause");
        let path = d.join("actions.jsonl");
        let mut s =
            Session::new(Project::default()).with_sink(Box::new(ActionLog::open(&path).unwrap()));
        tempo(&mut s, 100.0);
        pause(&path).unwrap();
        assert!(is_paused(&path));
        tempo(&mut s, 110.0);
        s.note_event(&Actor::human(), Source::Ui, "play", json!({}));
        resume(&path).unwrap();
        resume(&path).unwrap();
        assert!(!is_paused(&path));
        tempo(&mut s, 120.0);
        let e = read_all(&path).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].seq, e[1].seq), (1, 2));
        assert_eq!(e[1].tempo_bpm, 120.0);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn forget_drops_a_range_in_every_file_and_the_open_log_keeps_appending() {
        let d = dir("forget");
        let path = d.join("actions.jsonl");
        let mut s = Session::new(Project::default())
            .with_sink(Box::new(ActionLog::open(&path).unwrap().with_cap(1500)));
        for i in 0..12 {
            tempo(&mut s, 60.0 + i as f64);
        }
        let all = read_all_rotated(&path).unwrap();
        assert!(
            rotated_path(&path, 1).exists(),
            "the test spans rotated files"
        );
        // Rewrite timestamps so the range is deterministic: entry i at i seconds.
        for p in std::iter::once(path.clone()).chain((1..=3).map(|n| rotated_path(&path, n))) {
            let Ok(es) = read_all(&p) else { continue };
            let text: String = es
                .into_iter()
                .map(|mut e| {
                    e.at_ms = e.seq * 1000;
                    serde_json::to_string(&e).unwrap() + "\n"
                })
                .collect();
            std::fs::OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(&p)
                .unwrap()
                .write_all(text.as_bytes())
                .unwrap();
        }
        let n = all.len() as u64;
        let first = all[0].seq;
        // Everything but the first and the last entry.
        let (lo, hi) = ((first + 1) * 1000, (first + n - 2) * 1000);
        let shown = in_range(&path, lo, hi);
        let gone = forget(&path, lo, hi).unwrap();
        assert_eq!(gone.entries, shown.len());
        assert_eq!(gone.first_seq, Some(first + 1));
        assert_eq!(gone.entries as u64, n - 2);
        assert!(forget(&path, hi + 1, lo).unwrap().entries == 0);
        // The open log appends after the rewrite, to the same file.
        tempo(&mut s, 150.0);
        let left = read_all_rotated(&path).unwrap();
        assert_eq!(left.len(), all.len() - gone.entries + 1);
        assert!(left
            .iter()
            .all(|e| !(lo..=hi).contains(&e.at_ms) || e.tempo_bpm == 150.0));
        assert_eq!(left.last().unwrap().tempo_bpm, 150.0);
        assert_eq!(left.last().unwrap().seq, all.last().unwrap().seq + 1);
        let _ = std::fs::remove_dir_all(d);
    }
}
