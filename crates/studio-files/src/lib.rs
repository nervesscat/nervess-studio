//! Files of nervess-studio: project documents (JSON with a format version, autosave, recent
//! projects), MIDI file import/export, audio samples, and bouncing the mix or per-track stems
//! to WAV.
//!
//! No HTTP here: `studio-server` and the MCP tools call into this crate.

pub mod bounce;
pub mod midi;
pub mod presets;
pub mod project;
pub mod recovery;
pub mod samples;

use std::path::{Path, PathBuf};

/// Every failure of this crate, with the file it concerns.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path}: not a nervess-studio project ({reason})")]
    NotAProject { path: PathBuf, reason: String },
    #[error(
        "{path} was saved by a newer nervess-studio (format {version}; this build reads up to {})",
        project::VERSION
    )]
    TooNew { path: PathBuf, version: u32 },
    #[error("{path}: {reason}")]
    Invalid { path: PathBuf, reason: String },
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Writes `bytes` to `path` atomically: a temporary file next to it, then a rename, so a crash
/// mid-write never leaves a half-written file behind. Creates the parent directory.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(io_err(dir))?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes).map_err(io_err(&tmp))?;
    std::fs::rename(&tmp, path).map_err(io_err(path))
}

pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
