//! One studio per data dir: two processes appending to the same action log and autosaves would
//! interleave and overwrite each other. [`DataLock::acquire`] takes an exclusive OS lock on
//! `studio.lock` in the data dir (released when the process ends, even if it crashes) and
//! writes who holds it, so a second studio can say which one is in the way.
//!
//! The lock file is also how clients find a running studio: while the lock is held, the file
//! reads `pid <n> on http://<host>:<port>` (the address the studio's HTTP server listens on;
//! the desktop app's port is only fixed when it can take 7340, so this is the truth), or
//! `pid <n> MCP over stdio`. [`holder`] reads it, and only believes it while the lock is held:
//! a crashed studio leaves its text behind, but not its lock.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// The lock file's name in the data dir.
pub const FILE: &str = "studio.lock";

/// Held for as long as the studio runs; dropping it lets another studio use the data dir.
#[derive(Debug)]
pub struct DataLock {
    file: File,
    path: PathBuf,
}

impl DataLock {
    /// Locks `data_dir` (creating it) for this process; `what` (e.g. the address served) is
    /// written into the lock file next to the pid. Fails when another studio holds it.
    pub fn acquire(data_dir: &Path, what: &str) -> anyhow::Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        let path = data_dir.join(FILE);
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                let mut holder = String::new();
                let _ = file.read_to_string(&mut holder);
                let holder = holder.trim();
                anyhow::bail!(
                    "another nervess studio is using {} ({}): stop it, or start this one with \
                     another --data dir",
                    data_dir.display(),
                    if holder.is_empty() {
                        "pid unknown"
                    } else {
                        holder
                    },
                );
            }
            Err(TryLockError::Error(e)) => {
                // A filesystem without locks: carry on rather than refuse to start.
                tracing::warn!("cannot lock {}: {e}", path.display());
            }
        }
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
        writeln!(file, "pid {} {what}", std::process::id())?;
        file.flush()?;
        Ok(Self { file, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// A studio that holds a data dir's lock right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub pid: Option<u32>,
    /// The base URL of its HTTP server (`http://127.0.0.1:7340`); `None` for a studio serving
    /// MCP over stdio, which cannot be reached by anyone else.
    pub url: Option<String>,
    /// The lock file's text, for messages.
    pub text: String,
}

/// Who holds `data_dir`'s lock, or `None` when nobody does (no lock file, or a stale one).
pub fn holder(data_dir: &Path) -> Option<Holder> {
    let mut file = OpenOptions::new()
        .read(true)
        .open(data_dir.join(FILE))
        .ok()?;
    // A read-only handle can take a shared lock, which conflicts with the holder's exclusive one.
    match file.try_lock_shared() {
        Ok(()) => {
            let _ = file.unlock();
            return None;
        }
        Err(TryLockError::WouldBlock) => {}
        // A filesystem without locks cannot tell a live studio from a stale file.
        Err(TryLockError::Error(_)) => return None,
    }
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    Some(parse_holder(&text))
}

fn parse_holder(text: &str) -> Holder {
    let text = text.trim();
    let pid = text
        .strip_prefix("pid ")
        .and_then(|r| r.split_whitespace().next())
        .and_then(|p| p.parse().ok());
    let url = text
        .split_whitespace()
        .find(|w| w.starts_with("http://"))
        .map(str::to_string);
    Holder {
        pid,
        url,
        text: text.to_string(),
    }
}

impl Drop for DataLock {
    fn drop(&mut self) {
        let _ = self.file.set_len(0);
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_holder_at_a_time() {
        let dir = std::env::temp_dir().join(format!("studio-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = DataLock::acquire(&dir, "http://127.0.0.1:7340").unwrap();
        let held = std::fs::read_to_string(first.path()).unwrap();
        assert!(held.contains(&std::process::id().to_string()), "{held}");
        let e = DataLock::acquire(&dir, "x").unwrap_err().to_string();
        assert!(
            e.contains("another nervess studio") && e.contains("127.0.0.1:7340"),
            "{e}"
        );
        drop(first);
        DataLock::acquire(&dir, "again").expect("free after the first let go");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_holder_is_only_believed_while_the_lock_is_held() {
        let dir = std::env::temp_dir().join(format!("studio-holder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(holder(&dir), None, "no file");
        let lock = DataLock::acquire(&dir, "on http://127.0.0.1:7341").unwrap();
        let h = holder(&dir).expect("held");
        assert_eq!(h.pid, Some(std::process::id()));
        assert_eq!(h.url.as_deref(), Some("http://127.0.0.1:7341"));
        drop(lock);
        assert_eq!(holder(&dir), None, "released");
        // What a crashed studio leaves behind: its text, without its lock.
        std::fs::write(dir.join(FILE), "pid 1 on http://127.0.0.1:7341\n").unwrap();
        assert_eq!(holder(&dir), None, "stale");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stdio_studio_has_no_address() {
        let h = parse_holder("pid 42 MCP over stdio\n");
        assert_eq!((h.pid, h.url), (Some(42), None));
    }
}
