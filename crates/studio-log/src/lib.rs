//! The action log: every action on a session, by whom, from where, appended as one JSON line.
//! Agents read it back to learn the human's taste (what they keep, undo, tweak, solo, replay).

pub mod replay;

use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use studio_core::{Action, ActionSink, Actor, Project, Source};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Sequence number within the log, from 1.
    pub seq: u64,
    /// Unix time in milliseconds.
    pub at_ms: u64,
    pub actor: Actor,
    pub source: Source,
    #[serde(flatten)]
    pub action: Action,
    /// Project name and tempo at the time, for context when reading the log later.
    pub project: String,
    pub tempo_bpm: f64,
}

pub struct ActionLog {
    path: PathBuf,
    file: File,
    seq: u64,
}

impl ActionLog {
    /// Opens (or creates) the log at `path`, continuing its sequence.
    pub fn open(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let seq = read_all(&path)
            .map(|e| e.last().map_or(0, |e| e.seq))
            .unwrap_or(0);
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(Self { path, file, seq })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl ActionSink for ActionLog {
    fn record(&mut self, actor: &Actor, source: Source, action: &Action, project: &Project) {
        self.seq += 1;
        let entry = Entry {
            seq: self.seq,
            at_ms: now_ms(),
            actor: actor.clone(),
            source,
            action: action.clone(),
            project: project.name.clone(),
            tempo_bpm: project.tempo_bpm,
        };
        if let Ok(line) = serde_json::to_string(&entry) {
            let _ = writeln!(self.file, "{line}");
        }
    }
}

/// Reads every entry of a log file; unreadable lines are skipped.
pub fn read_all(path: &Path) -> std::io::Result<Vec<Entry>> {
    let f = File::open(path)?;
    Ok(BufReader::new(f)
        .lines()
        .map_while(Result::ok)
        .filter_map(|l| serde_json::from_str(&l).ok())
        .collect())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Command, Session};

    #[test]
    fn actions_are_appended_and_read_back() {
        let dir = std::env::temp_dir().join(format!("studio-log-test-{}", std::process::id()));
        let path = dir.join("actions.jsonl");
        let _ = std::fs::remove_file(&path);
        let log = ActionLog::open(&path).unwrap();
        let mut s = Session::new(Project::default()).with_sink(Box::new(log));
        s.execute(&Actor::human(), Source::Ui, Command::SetTempo { bpm: 98.0 })
            .unwrap();
        s.undo(&Actor::agent("claude"), Source::Mcp);
        drop(s);
        let entries = read_all(&path).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].seq, 1);
        assert!(matches!(entries[1].action, Action::Undo));
        assert_eq!(entries[1].actor.name, "claude");
        // Reopening continues the sequence.
        let log = ActionLog::open(&path).unwrap();
        assert_eq!(log.seq, 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
