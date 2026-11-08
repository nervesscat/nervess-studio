//! `errors.jsonl`: one record per line, appended, rotated like the action log: when the live
//! file passes the cap it becomes `errors.1.jsonl` (older ones shift up, the oldest goes).

use crate::Record;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The live file rotates past this: 8 MiB.
pub const DEFAULT_CAP_BYTES: u64 = 8 * 1024 * 1024;
/// Rotated files kept besides the live one.
pub const ROTATED_KEPT: usize = 3;

pub struct ErrorFile {
    path: PathBuf,
    file: File,
    size: u64,
    cap: u64,
}

impl ErrorFile {
    pub fn open(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let size = file.metadata()?.len();
        Ok(Self {
            path,
            file,
            size,
            cap: DEFAULT_CAP_BYTES,
        })
    }

    pub fn with_cap(mut self, bytes: u64) -> Self {
        self.cap = bytes.max(1);
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends one record as one line (one write, so lines never interleave).
    pub fn append(&mut self, rec: &Record) -> std::io::Result<()> {
        let mut line = serde_json::to_string(rec).map_err(std::io::Error::other)?;
        line.push('\n');
        let len = line.len() as u64;
        if self.size > 0 && self.size + len > self.cap {
            self.rotate()?;
        }
        self.file.write_all(line.as_bytes())?;
        self.size += len;
        Ok(())
    }

    fn rotate(&mut self) -> std::io::Result<()> {
        let _ = std::fs::remove_file(rotated(&self.path, ROTATED_KEPT));
        for n in (1..ROTATED_KEPT).rev() {
            let from = rotated(&self.path, n);
            if from.exists() {
                std::fs::rename(&from, rotated(&self.path, n + 1))?;
            }
        }
        std::fs::rename(&self.path, rotated(&self.path, 1))?;
        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        self.size = 0;
        Ok(())
    }
}

/// `errors.jsonl` → `errors.1.jsonl`, `errors.2.jsonl`, …
pub fn rotated(path: &Path, n: usize) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{stem}.{n}.{ext}"))
}

/// Reads every record of a file; lines that do not parse (cut by a crash) are skipped.
pub fn read_file(path: &Path) -> std::io::Result<Vec<Record>> {
    let text = std::fs::read_to_string(path)?;
    Ok(text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect())
}

/// The records of the live file and the rotated ones, oldest first.
pub fn read_all(path: &Path) -> std::io::Result<Vec<Record>> {
    let mut out = Vec::new();
    for n in (1..=ROTATED_KEPT).rev() {
        if let Ok(mut v) = read_file(&rotated(path, n)) {
            out.append(&mut v);
        }
    }
    if let Ok(mut v) = read_file(path) {
        out.append(&mut v);
    }
    Ok(out)
}
