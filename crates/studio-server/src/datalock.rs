//! One studio per data dir: two processes appending to the same action log and autosaves would
//! interleave and overwrite each other. [`DataLock::acquire`] takes an exclusive OS lock on
//! `studio.lock` in the data dir (released when the process ends, even if it crashes) and
//! writes who holds it, so a second studio can say which one is in the way.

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
}
