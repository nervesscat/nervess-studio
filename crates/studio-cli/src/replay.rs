//! `nervess replay`: rebuild a project from an action log, up to any point, with
//! `studio_log::replay` (commands re-applied, undo and redo followed, snapshots taken).

use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::path::Path;
use studio_log::replay::Replay;
use studio_log::Entry;

#[derive(Debug, Default, Clone)]
pub struct Until {
    /// Stop after this entry (its `seq`).
    pub seq: Option<u64>,
    /// Stop before the first entry after this time (Unix ms).
    pub ms: Option<u64>,
    /// Only the last session: start from the last `session_start`.
    pub last_session: bool,
}

#[derive(Debug, Serialize)]
pub struct Summary {
    pub entries: usize,
    pub last_seq: Option<u64>,
    pub steps: usize,
    pub undone_steps: usize,
    /// Commands the replay could not reproduce (the log and the project drifted apart).
    pub drift: usize,
    pub tracks: usize,
    pub clips: usize,
}

pub fn read(path: &Path, rotated: bool) -> Result<Vec<Entry>> {
    let entries = if rotated {
        studio_log::read_all_rotated(path)
    } else {
        studio_log::read_all(path)
    }
    .with_context(|| format!("reading {}", path.display()))?;
    if entries.is_empty() {
        bail!("{}: no actions", path.display());
    }
    Ok(entries)
}

pub fn replay(entries: &[Entry], until: &Until) -> (Replay, Summary) {
    let start = if until.last_session {
        entries
            .iter()
            .rposition(|e| {
                matches!(&e.action, studio_core::Action::Event { what, .. } if what == "session_start")
            })
            .unwrap_or(0)
    } else {
        0
    };
    let mut r = Replay::new();
    let mut fed = 0;
    let mut last = None;
    for e in &entries[start..] {
        if until.seq.is_some_and(|s| e.seq > s) || until.ms.is_some_and(|m| e.at_ms > m) {
            break;
        }
        r.feed(e);
        fed += 1;
        last = Some(e.seq);
    }
    let summary = Summary {
        entries: fed,
        last_seq: last,
        steps: r.steps().len(),
        undone_steps: r.steps().iter().filter(|s| s.undone_by.is_some()).count(),
        drift: r.drift(),
        tracks: r.project().tracks.len(),
        clips: r.project().clips.len(),
    };
    (r, summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, Command, Project, Session, Source, TrackKind};

    #[test]
    fn replays_commands_and_undo_up_to_a_point() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("actions.jsonl");
        let log = studio_log::ActionLog::open(&path).unwrap();
        let mut s = Session::new(Project::default()).with_sink(Box::new(log));
        let human = Actor::human();
        for name in ["A", "B"] {
            // The log takes commands in the same millisecond as one batch.
            std::thread::sleep(std::time::Duration::from_millis(3));
            s.execute(
                &human,
                Source::Script,
                Command::AddTrack {
                    name: name.into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap();
        }
        s.undo(&human, Source::Script);
        drop(s);

        let entries = read(&path, false).unwrap();
        let (r, sum) = replay(&entries, &Until::default());
        assert_eq!(sum.tracks, 1, "the undo is followed");
        assert_eq!(sum.undone_steps, 1);
        assert_eq!(r.project().tracks[0].name, "A");

        let (_, sum) = replay(
            &entries,
            &Until {
                seq: Some(entries[1].seq),
                ..Default::default()
            },
        );
        assert_eq!(sum.tracks, 2, "before the undo");
    }
}
