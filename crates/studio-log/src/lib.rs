//! The action log: every action on a session, by whom, from where, appended as one JSON line.
//! Agents read it back to learn the human's taste (what they keep, undo, tweak, solo, replay).

pub mod adjust;
pub mod brief;
pub mod cache;
pub mod corrections;
pub mod inbox;
pub mod privacy;
pub mod query;
pub mod replay;
pub mod suggest;
pub mod taste;
pub mod taste_md;

use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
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

/// The log rotates when it grows past this: 32 MiB.
pub const DEFAULT_CAP_BYTES: u64 = 32 * 1024 * 1024;

/// Rotated logs kept besides the live one: `actions.1.jsonl` (newest) to `actions.3.jsonl`.
pub const ROTATED_KEPT: usize = 3;

pub struct ActionLog {
    path: PathBuf,
    file: File,
    seq: u64,
    /// Bytes in the live file.
    size: u64,
    cap: u64,
    /// While this file exists nothing is recorded ([`privacy::pause`]).
    paused: PathBuf,
}

impl ActionLog {
    /// Opens (or creates) the log at `path`, continuing its sequence (from the live file, or
    /// the newest rotated one when the live file is empty). Rotates at [`DEFAULT_CAP_BYTES`].
    pub fn open(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let seq = std::iter::once(path.clone())
            .chain((1..=ROTATED_KEPT).map(|n| rotated_path(&path, n)))
            .find_map(|p| last_seq(&p))
            .unwrap_or(0);
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        let mut size = file.metadata()?.len();
        // A crash mid-write leaves the last line cut: end it, so the next entry starts a line of
        // its own instead of being glued to the fragment and lost with it.
        if size > 0 && !ends_with_newline(&path) {
            file.write_all(b"\n")?;
            size += 1;
        }
        Ok(Self {
            file,
            seq,
            size,
            cap: DEFAULT_CAP_BYTES,
            paused: privacy::paused_path(&path),
            path,
        })
    }

    /// Sets the size past which the log rotates.
    pub fn with_cap(mut self, bytes: u64) -> Self {
        self.cap = bytes.max(1);
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Moves the live file to `.1` (shifting older ones, dropping the oldest) and starts afresh.
    fn rotate(&mut self) -> std::io::Result<()> {
        let _ = std::fs::remove_file(rotated_path(&self.path, ROTATED_KEPT));
        for n in (1..ROTATED_KEPT).rev() {
            let from = rotated_path(&self.path, n);
            if from.exists() {
                std::fs::rename(&from, rotated_path(&self.path, n + 1))?;
            }
        }
        std::fs::rename(&self.path, rotated_path(&self.path, 1))?;
        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        self.size = 0;
        Ok(())
    }
}

impl ActionSink for ActionLog {
    fn record(&mut self, actor: &Actor, source: Source, action: &Action, project: &Project) {
        if self.paused.exists() {
            studio_errors::note_action_paused();
            return;
        }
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
        if let Ok(mut line) = serde_json::to_string(&entry) {
            line.push('\n');
            let len = line.len() as u64;
            if self.size > 0 && self.size + len > self.cap {
                // A forget may have shrunk the file under us since: rotate on its real size.
                self.size = self.file.metadata().map_or(self.size, |m| m.len());
                if self.size > 0 && self.size + len > self.cap {
                    let _ = self.rotate();
                }
            }
            // One write per entry: with append mode, a line never interleaves with another
            // writer's, and a crash cuts at most this one.
            if self.file.write_all(line.as_bytes()).is_ok() {
                self.size += len;
                studio_errors::note_action(self.seq);
            }
        }
    }
}

/// The entries whose seq is within `before` below and `after` above `seq`, oldest first.
pub fn around(entries: &[Entry], seq: u64, before: u64, after: u64) -> Vec<Entry> {
    let from = seq.saturating_sub(before);
    let to = seq.saturating_add(after);
    entries
        .iter()
        .filter(|e| (from..=to).contains(&e.seq))
        .cloned()
        .collect()
}

/// Reads every entry of a log file; unreadable lines (cut by a crash, not UTF-8, not an entry)
/// are skipped and reading goes on past them.
pub fn read_all(path: &Path) -> std::io::Result<Vec<Entry>> {
    let f = File::open(path)?;
    Ok(BufReader::new(f)
        .split(b'\n')
        .map_while(Result::ok)
        .filter_map(|l| serde_json::from_slice(&l).ok())
        .collect())
}

/// Whether a non-empty file's last byte is a newline (false when it cannot be read).
fn ends_with_newline(path: &Path) -> bool {
    let mut last = [0u8; 1];
    File::open(path)
        .and_then(|mut f| {
            f.seek(SeekFrom::End(-1))?;
            f.read_exact(&mut last)
        })
        .is_ok_and(|_| last[0] == b'\n')
}

/// `actions.jsonl` → `actions.<n>.jsonl`.
pub fn rotated_path(path: &Path, n: usize) -> PathBuf {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("actions");
    let name = match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => format!("{stem}.{n}.{ext}"),
        None => format!("{stem}.{n}"),
    };
    path.with_file_name(name)
}

/// Every entry of the live log and its rotated files, oldest first. Missing files are skipped.
pub fn read_all_rotated(path: &Path) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for n in (1..=ROTATED_KEPT).rev() {
        if let Ok(mut e) = read_all(&rotated_path(path, n)) {
            out.append(&mut e);
        }
    }
    match read_all(path) {
        Ok(mut e) => out.append(&mut e),
        Err(e) if out.is_empty() => return Err(e),
        Err(_) => {}
    }
    Ok(out)
}

/// The seq of the last readable entry of a file, reading only its tail.
fn last_seq(path: &Path) -> Option<u64> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut window = 64 * 1024u64;
    loop {
        let start = len.saturating_sub(window);
        f.seek(SeekFrom::Start(start)).ok()?;
        let mut buf = Vec::new();
        (&mut f).take(len - start).read_to_end(&mut buf).ok()?;
        let text = String::from_utf8_lossy(&buf);
        // Skip the first line of a window that starts mid-file: it may be cut.
        let lines: Vec<&str> = text.lines().skip(usize::from(start > 0)).collect();
        let found = lines
            .iter()
            .rev()
            .find_map(|l| serde_json::from_str::<Entry>(l).ok())
            .map(|e| e.seq);
        if found.is_some() || start == 0 {
            return found;
        }
        window *= 4;
    }
}

pub(crate) fn now_ms() -> u64 {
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

    #[test]
    fn a_line_cut_by_a_crash_or_garbled_loses_only_itself() {
        let dir = std::env::temp_dir().join(format!("studio-log-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("actions.jsonl");
        let tempo = |path: &Path, bpm: f64| {
            let log = ActionLog::open(path).unwrap();
            let mut s = Session::new(Project::default()).with_sink(Box::new(log));
            s.execute(&Actor::human(), Source::Ui, Command::SetTempo { bpm })
                .unwrap();
        };
        tempo(&path, 90.0);
        tempo(&path, 91.0);
        // A crash cut the second entry mid-line, and a stray byte that is not UTF-8 landed in
        // the middle of the file.
        let text = std::fs::read(&path).unwrap();
        let first_end = text.iter().position(|b| *b == b'\n').unwrap() + 1;
        let mut bytes = text[..first_end].to_vec();
        bytes.extend_from_slice(b"\xff\xfe garbage\n");
        bytes.extend_from_slice(&text[first_end..text.len() - 10]);
        std::fs::write(&path, &bytes).unwrap();

        tempo(&path, 92.0);
        let entries = read_all(&path).unwrap();
        let bpms: Vec<f64> = entries
            .iter()
            .filter_map(|e| match &e.action {
                Action::Command { command, .. } => match command {
                    Command::SetTempo { bpm } => Some(*bpm),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        assert_eq!(bpms, [90.0, 92.0], "the cut entry is lost, nothing else");
        assert_eq!(entries.last().unwrap().seq, 2, "the sequence continues");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_log_shrunk_under_it_rotates_on_its_real_size() {
        let dir = std::env::temp_dir().join(format!("studio-log-shrunk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("actions.jsonl");
        // About two and a half entries fit.
        let mut s = Session::new(Project::default())
            .with_sink(Box::new(ActionLog::open(&path).unwrap().with_cap(525)));
        let h = Actor::human();
        s.execute(&h, Source::Ui, Command::SetTempo { bpm: 90.0 })
            .unwrap();
        let one = std::fs::metadata(&path).unwrap().len();
        assert!(one * 2 < 525 && one * 3 > 525, "entry size {one}");
        s.execute(&h, Source::Ui, Command::SetTempo { bpm: 91.0 })
            .unwrap();
        // Emptied in place, as a forget does.
        File::create(&path).unwrap();
        s.execute(&h, Source::Ui, Command::SetTempo { bpm: 92.0 })
            .unwrap();
        assert!(!rotated_path(&path, 1).exists(), "nothing to rotate yet");
        assert_eq!(read_all(&path).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rotation_keeps_three_files_and_the_sequence() {
        let dir = std::env::temp_dir().join(format!("studio-log-rot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("actions.jsonl");
        let log = ActionLog::open(&path).unwrap().with_cap(600);
        let mut s = Session::new(Project::default()).with_sink(Box::new(log));
        for i in 0..40 {
            s.execute(
                &Actor::human(),
                Source::Ui,
                Command::SetTempo {
                    bpm: 60.0 + i as f64,
                },
            )
            .unwrap();
        }
        drop(s);
        assert!(rotated_path(&path, 3).exists());
        assert!(!rotated_path(&path, 4).exists());
        assert!(std::fs::metadata(&path).unwrap().len() <= 600);
        let all = read_all_rotated(&path).unwrap();
        let seqs: Vec<u64> = all.iter().map(|e| e.seq).collect();
        assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "{seqs:?}");
        assert_eq!(*seqs.last().unwrap(), 40);
        assert!(seqs[0] > 1, "the oldest file was dropped");
        // Reopening continues from the tail, even right after a rotation left the file empty.
        assert_eq!(ActionLog::open(&path).unwrap().seq, 40);
        std::fs::write(&path, "").unwrap();
        assert_eq!(
            ActionLog::open(&path).unwrap().seq,
            last_seq(&rotated_path(&path, 1)).unwrap()
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
