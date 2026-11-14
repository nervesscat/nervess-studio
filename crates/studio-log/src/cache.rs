//! Reading the log without reading all of it again: the latest entries from the file's tail
//! ([`read_tail`]), and every entry of the live log and its rotated files kept parsed in memory,
//! where a later call parses only what was appended since ([`with_rotated`]).
//!
//! The log only grows by appends between rotations; a rotation, a forget (which rewrites the
//! file) or anything else that changes what was already read is noticed (the file shrank, its
//! identity or the bytes just before the end of what was read changed) and the files are read
//! again from the start. Either way the entries are those [`read_all`] / [`read_all_rotated`]
//! give.

use crate::{read_all, rotated_path, Entry, ROTATED_KEPT};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Parses the readable lines of the file's last `window` bytes, oldest first. A window that
/// starts mid-file may cut its first line, so that line is skipped unless the window is the
/// whole file.
fn tail_window(f: &mut File, len: u64, window: u64) -> std::io::Result<Vec<Entry>> {
    let start = len.saturating_sub(window);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::with_capacity((len - start) as usize);
    (&mut *f).take(len - start).read_to_end(&mut buf)?;
    let mut lines = buf.split(|b| *b == b'\n');
    if start > 0 {
        lines.next();
    }
    Ok(lines
        .filter_map(|l| serde_json::from_slice(l).ok())
        .collect())
}

/// The last `n` readable entries of a log file, oldest first, as `read_all` would end with,
/// reading only as much of the file's tail as they need.
pub fn read_tail(path: &Path, n: usize) -> std::io::Result<Vec<Entry>> {
    read_tail_where(path, n, |_| true)
}

/// The last `n` readable entries of a log file that `keep` accepts, oldest first: what
/// `read_all` then filtering and taking the last `n` would give, reading only the tail it needs.
pub fn read_tail_where(
    path: &Path,
    n: usize,
    keep: impl Fn(&Entry) -> bool,
) -> std::io::Result<Vec<Entry>> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let mut window = 256 * 1024u64;
    loop {
        let start = len.saturating_sub(window);
        let kept: Vec<Entry> = tail_window(&mut f, len, window)?
            .into_iter()
            .filter(|e| keep(e))
            .collect();
        if kept.len() >= n || start == 0 {
            let from = kept.len().saturating_sub(n);
            return Ok(kept.into_iter().skip(from).collect());
        }
        window *= 4;
    }
}

/// The first `limit` readable entries newer than `after` (by seq), oldest first. Entries carry
/// increasing seqs, so the entries newer than `after` are the end of the file: reading stops at
/// the first entry that is not newer.
pub fn read_after(path: &Path, after: u64, limit: usize) -> std::io::Result<Vec<Entry>> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let mut window = 256 * 1024u64;
    loop {
        let entries = tail_window(&mut f, len, window)?;
        let start = len.saturating_sub(window);
        let reached = start == 0 || entries.iter().any(|e| e.seq <= after);
        if reached {
            return Ok(entries
                .into_iter()
                .filter(|e| e.seq > after)
                .take(limit)
                .collect());
        }
        window *= 4;
    }
}

/// How many bytes before the end of what was read are compared to notice a rewrite.
const CHECK: u64 = 256;

#[derive(Default)]
struct Cached {
    /// The rotated files' (length, modified) when read; their entries come first.
    rotated: Vec<Option<(u64, std::time::SystemTime)>>,
    /// The live file's identity and how far it was read (whole lines only).
    live_id: Option<(u64, u64)>,
    live_read: u64,
    /// The last `CHECK` bytes read from the live file.
    live_tail: Vec<u8>,
    entries: Vec<Entry>,
}

fn stamp(p: &Path) -> Option<(u64, std::time::SystemTime)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.len(), m.modified().ok()?))
}

#[cfg(unix)]
fn identity(m: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (m.dev(), m.ino())
}

#[cfg(not(unix))]
fn identity(m: &std::fs::Metadata) -> (u64, u64) {
    (
        0,
        m.created()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos() as u64),
    )
}

/// The entries of `bytes` (whole log lines) that parse and whose line contains `needle`.
fn parse_lines<'a>(bytes: &'a [u8], needle: &'a [u8]) -> impl Iterator<Item = Entry> + 'a {
    bytes
        .split(|b| *b == b'\n')
        .filter(move |l| l.windows(needle.len()).any(|w| w == needle))
        .filter_map(|l| serde_json::from_slice::<Entry>(l).ok())
}

impl Cached {
    fn reload(&mut self, path: &Path, needle: &[u8]) {
        *self = Cached::default();
        for n in (1..=ROTATED_KEPT).rev() {
            let p = rotated_path(path, n);
            self.rotated.push(stamp(&p));
            if let Ok(bytes) = std::fs::read(&p) {
                self.entries.extend(parse_lines(&bytes, needle));
            }
        }
        self.read_live(path, needle);
    }

    /// Parses what the live file gained since it was last read. Returns false when what was
    /// read before is no longer there as it was (the caller then reloads).
    fn read_live(&mut self, path: &Path, needle: &[u8]) -> bool {
        let Ok(mut f) = File::open(path) else {
            return self.live_read == 0;
        };
        let Ok(meta) = f.metadata() else {
            return false;
        };
        let id = identity(&meta);
        if self.live_id.is_some_and(|i| i != id) || meta.len() < self.live_read {
            return false;
        }
        self.live_id = Some(id);
        if self.live_read > 0 {
            let from = self.live_read.saturating_sub(CHECK);
            let mut tail = vec![0; (self.live_read - from) as usize];
            if f.seek(SeekFrom::Start(from)).is_err()
                || f.read_exact(&mut tail).is_err()
                || tail != self.live_tail
            {
                return false;
            }
        }
        let mut buf = Vec::new();
        if f.seek(SeekFrom::Start(self.live_read)).is_err() || f.read_to_end(&mut buf).is_err() {
            return false;
        }
        // Only whole lines: a line being written now is read next time.
        let Some(end) = buf.iter().rposition(|b| *b == b'\n') else {
            return true;
        };
        let whole = &buf[..=end];
        self.entries.extend(parse_lines(whole, needle));
        self.live_read += whole.len() as u64;
        let keep = (whole.len() as u64).min(CHECK) as usize;
        let mut t = std::mem::take(&mut self.live_tail);
        t.extend_from_slice(&whole[whole.len() - keep..]);
        let drop = t.len().saturating_sub(CHECK as usize);
        t.drain(..drop);
        self.live_tail = t;
        true
    }

    fn rotated_unchanged(&self, path: &Path) -> bool {
        (1..=ROTATED_KEPT)
            .rev()
            .zip(&self.rotated)
            .all(|(n, s)| stamp(&rotated_path(path, n)) == *s)
            && self.rotated.len() == ROTATED_KEPT
    }
}

static CACHE: Mutex<Option<HashMap<(PathBuf, &'static [u8]), Cached>>> = Mutex::new(None);

/// Runs `f` on the entries of the live log at `path` and its rotated files, oldest first, as
/// [`crate::read_all_rotated`] gives them, but only those whose line contains `needle` (a
/// substring every entry `f` reads has in its JSON; the others are never parsed). Parses only
/// what was appended since the last call.
pub fn with_rotated<R>(path: &Path, needle: &'static [u8], f: impl FnOnce(&[Entry]) -> R) -> R {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let c = cache
        .get_or_insert_with(HashMap::new)
        .entry((path.to_path_buf(), needle))
        .or_default();
    if c.rotated.is_empty() || !c.rotated_unchanged(path) || !c.read_live(path, needle) {
        c.reload(path, needle);
    }
    f(&c.entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{read_all_rotated, ActionLog};
    use serde_json::json;
    use studio_core::{Actor, Command, Project, Session, Source};

    fn dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("studio-log-cache-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn edits(path: &Path, cap: u64, n: usize) {
        let log = ActionLog::open(path).unwrap().with_cap(cap);
        let mut s = Session::new(Project::default()).with_sink(Box::new(log));
        for i in 0..n {
            s.execute(
                &Actor::human(),
                Source::Ui,
                Command::SetTempo {
                    bpm: 90.0 + (i % 500) as f64,
                },
            )
            .unwrap();
        }
    }

    #[test]
    fn the_tail_is_the_end_of_read_all() {
        let path = dir("tail").join("actions.jsonl");
        edits(&path, u64::MAX, 3000);
        let all = read_all(&path).unwrap();
        for n in [0, 1, 400, 2999, 3000, 5000] {
            let tail = read_tail(&path, n).unwrap();
            assert_eq!(tail, all[all.len().saturating_sub(n)..], "n = {n}");
        }
    }

    #[test]
    fn after_and_filtered_tails_are_slices_of_read_all() {
        let path = dir("after").join("actions.jsonl");
        edits(&path, u64::MAX, 3000);
        let all = read_all(&path).unwrap();
        for after in [0, 1, 1500, 2999, 3000, 9000] {
            for limit in [0, 1, 400, 5000] {
                let want: Vec<Entry> = all
                    .iter()
                    .filter(|e| e.seq > after)
                    .take(limit)
                    .cloned()
                    .collect();
                assert_eq!(
                    read_after(&path, after, limit).unwrap(),
                    want,
                    "after {after} limit {limit}"
                );
            }
        }
        let tail = read_tail_where(&path, 7, |e| e.seq % 2 == 0).unwrap();
        let even: Vec<Entry> = all.iter().filter(|e| e.seq % 2 == 0).cloned().collect();
        let want = even[even.len() - 7..].to_vec();
        assert_eq!(tail, want);
    }

    #[test]
    fn the_inbox_answers_equal_the_requests_of_the_whole_log() {
        use crate::inbox::{read, requests};
        let path = dir("inbox").join("actions.jsonl");
        let post = |n: usize, cap: u64| {
            let log = ActionLog::open(&path).unwrap().with_cap(cap);
            let mut s = Session::new(Project::default()).with_sink(Box::new(log));
            for i in 0..n {
                let id = i as u64 + 1;
                let at = Actor::human();
                s.note_event(
                    &at,
                    Source::Api,
                    "agent_request",
                    json!({ "id": id, "text": "darker" }),
                );
                if i % 3 == 0 {
                    s.note_event(&at, Source::Api, "render", json!({ "seconds": 1 }));
                }
                s.note_event(
                    &Actor::agent("bot"),
                    Source::Api,
                    "agent_request_handled",
                    json!({ "id": id, "reply": "done", "by": "bot" }),
                );
            }
        };
        let check = |what: &str| {
            let want = requests(&read_all_rotated(&path).unwrap());
            assert_eq!(read(&path), want, "{what}");
        };
        post(10, 4096);
        check("first read");
        post(7, 4096);
        check("appended");
        post(300, 4096);
        check("rotated");
        std::fs::write(&path, b"").unwrap();
        check("emptied");
        post(3, 4096);
        check("written again");
    }

    #[test]
    fn the_cache_follows_appends_rotations_and_rewrites() {
        let path = dir("cache").join("actions.jsonl");
        let check = |what: &str| {
            let want: Vec<Entry> = read_all_rotated(&path)
                .unwrap()
                .into_iter()
                .filter(|e| serde_json::to_string(e).unwrap().contains("SetTempo"))
                .collect();
            with_rotated(&path, b"SetTempo", |got| {
                assert_eq!(got, &want[..], "{what}")
            });
        };
        edits(&path, 4096, 10);
        check("first read");
        edits(&path, 4096, 7);
        check("appended");
        edits(&path, 4096, 200);
        check("rotated");
        // A forget rewrites the live file in place, shorter.
        std::fs::write(&path, b"").unwrap();
        check("emptied");
        edits(&path, 4096, 3);
        check("written again");
    }
}
