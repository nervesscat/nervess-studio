//! A folder as the Open and Save dialogs show it: its subfolders and project files, so the same
//! dialog works in a browser (which cannot see the disk) and in the desktop shell.

use crate::project::EXTENSION;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Folder,
    Project,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
    /// Bytes (projects only).
    pub bytes: Option<u64>,
    /// Unix seconds last modified.
    pub modified: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Listing {
    pub dir: PathBuf,
    /// `None` at a root.
    pub parent: Option<PathBuf>,
    /// Folders first, then projects, each by name (case aside). Hidden entries are left out.
    pub entries: Vec<Entry>,
}

/// At most this many entries are listed.
pub const LIMIT: usize = 2000;

fn modified(m: &std::fs::Metadata) -> Option<u64> {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
}

/// The folders and `.nervess` files in `dir`.
pub fn list(dir: &Path) -> std::io::Result<Listing> {
    let dir = crate::paths::plain(std::fs::canonicalize(dir)?);
    let mut entries: Vec<Entry> = Vec::new();
    for e in std::fs::read_dir(&dir)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = e.path();
        // Follows links, so a linked folder is a folder.
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        let kind = if meta.is_dir() {
            Kind::Folder
        } else if path.extension().is_some_and(|x| x == EXTENSION) {
            Kind::Project
        } else {
            continue;
        };
        entries.push(Entry {
            bytes: (kind == Kind::Project).then_some(meta.len()),
            modified: modified(&meta),
            name,
            path,
            kind,
        });
        if entries.len() >= LIMIT {
            break;
        }
    }
    entries.sort_by(|a, b| {
        (a.kind != Kind::Folder, a.name.to_lowercase())
            .cmp(&(b.kind != Kind::Folder, b.name.to_lowercase()))
    });
    Ok(Listing {
        parent: dir.parent().map(Path::to_path_buf),
        dir,
        entries,
    })
}

/// A named starting point in the dialogs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    pub path: PathBuf,
}

/// The studio's projects folder, the home folder and its Music and Documents, and the folders
/// of recent projects; those that exist, without repeats.
pub fn places(data_dir: &Path) -> Vec<Place> {
    let mut v = vec![Place {
        name: "Projects".into(),
        path: data_dir.join("projects"),
    }];
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home = PathBuf::from(home);
        for (name, p) in [
            ("Home", home.clone()),
            ("Music", home.join("Music")),
            ("Documents", home.join("Documents")),
            ("Desktop", home.join("Desktop")),
        ] {
            v.push(Place {
                name: name.into(),
                path: p,
            });
        }
    }
    for r in crate::project::recent(data_dir) {
        if let Some(dir) = r.path.parent() {
            v.push(Place {
                name: dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| dir.display().to_string()),
                path: dir.to_path_buf(),
            });
        }
    }
    let mut seen = std::collections::HashSet::new();
    v.into_iter()
        .filter(|p| p.path.is_dir())
        .filter(|p| seen.insert(std::fs::canonicalize(&p.path).unwrap_or(p.path.clone())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_lists_subfolders_then_projects() {
        let d = std::env::temp_dir().join(format!("nervess-browse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Beats")).unwrap();
        std::fs::create_dir_all(d.join(".hidden")).unwrap();
        std::fs::write(d.join("b song.nervess"), b"{}").unwrap();
        std::fs::write(d.join("A song.nervess"), b"{}").unwrap();
        std::fs::write(d.join("notes.txt"), b"").unwrap();
        let l = list(&d).unwrap();
        let names: Vec<&str> = l.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Beats", "A song.nervess", "b song.nervess"]);
        assert_eq!(l.entries[1].bytes, Some(2));
        assert!(l.parent.is_some());
        assert!(list(&d.join("nope")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
