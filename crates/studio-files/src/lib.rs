//! Files of nervess-studio: project documents (JSON with a format version, autosave, recent
//! projects), MIDI file import/export, Ableton Live set import, audio samples, and bouncing
//! the mix or per-track stems to WAV.
//!
//! No HTTP here: `studio-server` and the MCP tools call into this crate.

pub mod als;
pub mod atomic;
pub mod bounce;
pub mod bounce_in_place;
pub mod browse;
pub mod consolidate;
pub mod dawproject;
pub mod flp;
pub mod interchange;
pub mod media;
pub mod midi;
pub mod musicxml;
pub mod musicxml_import;
pub mod paths;
pub mod presets;
pub mod project;
pub mod recovery;
pub mod rpp;
pub mod samples;
pub mod summary;
pub mod track_presets;
pub mod versions;

use std::path::{Path, PathBuf};

/// Every failure of this crate, with the file it concerns.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    // Not named `source`: thiserror would make that field the error's source, and the CLI
    // prints the chain too, so the message would show the OS error twice.
    #[error("{path}: {io}")]
    Io { path: PathBuf, io: std::io::Error },
    #[error("{path}: not a nervess-studio project ({reason})")]
    NotAProject { path: PathBuf, reason: String },
    #[error(
        "{path} was saved by {} (format {version}); this build ({}) reads up to format {}: update nervess-studio to open it",
        saved_with.as_deref().unwrap_or("a newer nervess-studio"),
        project::SAVED_WITH,
        project::VERSION
    )]
    TooNew {
        path: PathBuf,
        version: u32,
        /// The build that wrote the file, as its header says (`saved_with`).
        saved_with: Option<String>,
    },
    #[error("{path}: {reason}")]
    Invalid { path: PathBuf, reason: String },
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |io| Error::Io {
        path: path.to_path_buf(),
        io,
    }
}

/// Writes `bytes` to `path` crash-safely: a temporary file next to it, flushed to the disk, then
/// a rename, so neither a crash nor a power cut mid-write ever leaves a half-written file
/// behind. Creates the parent directory. See [`atomic`].
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    atomic::write(path, bytes).map_err(io_err(path))
}

pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error as _;

    #[test]
    fn a_missing_file_says_the_os_error_once() {
        let path = Path::new("nope.nervess");
        let err = std::fs::read_to_string(path)
            .map_err(io_err(path))
            .unwrap_err();
        let text = err.to_string();
        assert_eq!(text.matches("No such file").count(), 1, "{text}");
        assert!(
            err.source().is_none(),
            "the OS error is in the message, not the chain"
        );
    }
}
