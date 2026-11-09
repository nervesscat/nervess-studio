//! The previous versions of a project file: the backups its saves keep in
//! [`project::BACKUP_DIR`] next to it, listed with what each holds, and checked before one is
//! restored.

use crate::project;
use crate::summary::{summarize_file, Summary};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Version {
    /// The backup file.
    pub path: PathBuf,
    /// Unix seconds when the version it holds was replaced.
    pub at: u64,
    /// What it holds; `None` when it cannot be read.
    pub summary: Option<Summary>,
}

/// The previous versions of the project at `file`, newest first.
pub fn versions(file: &Path) -> Vec<Version> {
    project::backups(file)
        .into_iter()
        .map(|b| Version {
            summary: summarize_file(&b.path),
            path: b.path,
            at: b.at,
        })
        .collect()
}

/// Whether `backup` is one of the kept versions of `file`.
pub fn is_version_of(file: &Path, backup: &Path) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).ok();
    let Some(b) = canon(backup) else {
        return false;
    };
    project::backups(file)
        .iter()
        .any(|v| canon(&v.path).as_ref() == Some(&b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::Project;

    #[test]
    fn versions_are_listed_with_what_they_hold() {
        let dir = std::env::temp_dir().join(format!("nervess-versions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("Song.nervess");
        let mut p = Project {
            tempo_bpm: 90.0,
            ..Project::default()
        };
        project::save(&file, &p).unwrap();
        p.tempo_bpm = 128.0;
        project::save(&file, &p).unwrap();
        let v = versions(&file);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].summary.as_ref().unwrap().tempo_bpm, 90.0);
        assert!(is_version_of(&file, &v[0].path));
        assert!(!is_version_of(&file, &file), "the file itself is no backup");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
