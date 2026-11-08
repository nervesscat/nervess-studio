//! The project folder's audio pool: `<project folder>/Audio`. [`plan`] works out what
//! collecting the project's audio there takes (the files to copy and the `RelinkAudio`
//! commands that follow), [`copy`] copies them, and [`unused`] lists the files in the pool
//! that neither the project nor any of its kept versions plays, for a clean-up.

use crate::media::{self, MediaFile};
use crate::{io_err, project, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use studio_core::{Command, Project};

/// The pool folder next to a project file.
pub const POOL_DIR: &str = "Audio";

pub fn pool_dir(project_dir: &Path) -> PathBuf {
    project_dir.join(POOL_DIR)
}

/// One file to bring into the pool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Copy {
    /// As the clips have it now.
    pub source: String,
    pub from: PathBuf,
    pub to: PathBuf,
    /// The source the clips get: `Audio/<name>`.
    pub new_source: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Plan {
    pub copies: Vec<Copy>,
    /// Files already in the pool (nothing to do).
    pub in_pool: Vec<String>,
    /// Sources that are missing (left as they are).
    pub missing: Vec<String>,
}

impl Plan {
    pub fn bytes(&self) -> u64 {
        self.copies.iter().map(|c| c.bytes).sum()
    }

    /// The relinks that follow the copies, as one undo step's commands.
    pub fn commands(&self) -> Vec<Command> {
        self.copies
            .iter()
            .filter(|c| c.source != c.new_source)
            .map(|c| Command::RelinkAudio {
                from: c.source.clone(),
                to: c.new_source.clone(),
            })
            .collect()
    }
}

/// What collecting the project's audio into `<project_dir>/Audio` takes. Two files of the same
/// name from different places get distinct names (`kick 2.wav`).
pub fn plan(project: &Project, project_dir: &Path) -> Plan {
    let pool = pool_dir(project_dir);
    let canon_pool = std::fs::canonicalize(&pool).ok();
    let mut plan = Plan::default();
    let mut taken: BTreeSet<String> = std::fs::read_dir(&pool)
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().to_lowercase())
                .collect()
        })
        .unwrap_or_default();
    for MediaFile {
        source,
        path,
        exists,
        bytes,
        ..
    } in media::pool(project, project_dir)
    {
        if !exists {
            plan.missing.push(source);
            continue;
        }
        let inside = std::fs::canonicalize(&path)
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .is_some_and(|parent| Some(&parent) == canon_pool.as_ref());
        if inside {
            plan.in_pool.push(source);
            continue;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "audio.wav".into());
        let (stem, ext) = match name.rsplit_once('.') {
            Some((s, e)) => (s.to_string(), format!(".{e}")),
            None => (name.clone(), String::new()),
        };
        let mut candidate = name.clone();
        let mut n = 2;
        while taken.contains(&candidate.to_lowercase()) {
            candidate = format!("{stem} {n}{ext}");
            n += 1;
        }
        taken.insert(candidate.to_lowercase());
        plan.copies.push(Copy {
            to: pool.join(&candidate),
            new_source: format!("{POOL_DIR}/{candidate}"),
            from: path,
            source,
            bytes: bytes.unwrap_or(0),
        });
    }
    plan
}

/// Copies the plan's files into the pool (never over an existing file).
pub fn copy(plan: &Plan) -> Result<()> {
    for c in &plan.copies {
        if let Some(dir) = c.to.parent() {
            std::fs::create_dir_all(dir).map_err(io_err(dir))?;
        }
        if c.to.exists() {
            return Err(crate::Error::Invalid {
                path: c.to.clone(),
                reason: "already exists".into(),
            });
        }
        std::fs::copy(&c.from, &c.to).map_err(io_err(&c.from))?;
    }
    Ok(())
}

/// A file in the pool nothing plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unused {
    pub path: PathBuf,
    pub bytes: u64,
}

/// The files in `<project_dir>/Audio` that neither `project` nor any kept version of `file`
/// (its backups) plays.
pub fn unused(project: &Project, file: Option<&Path>, project_dir: &Path) -> Vec<Unused> {
    let mut used: BTreeSet<PathBuf> = BTreeSet::new();
    let mut mark = |p: &Project| {
        for m in media::pool(p, project_dir) {
            if let Ok(c) = std::fs::canonicalize(&m.path) {
                used.insert(c);
            }
        }
    };
    mark(project);
    if let Some(f) = file {
        if let Ok(p) = project::open(f) {
            mark(&p);
        }
        for b in project::backups(f) {
            if let Ok(p) = project::open(&b.path) {
                mark(&p);
            }
        }
    }
    let Ok(dir) = std::fs::read_dir(pool_dir(project_dir)) else {
        return Vec::new();
    };
    let mut out: Vec<Unused> = dir
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| std::fs::canonicalize(e.path()).is_ok_and(|c| !used.contains(&c)))
        .map(|e| Unused {
            bytes: e.metadata().map_or(0, |m| m.len()),
            path: e.path(),
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Deletes the given files, which must be among [`unused`]'s answer.
pub fn remove_unused(
    project: &Project,
    file: Option<&Path>,
    project_dir: &Path,
    paths: &[PathBuf],
) -> Result<u64> {
    let list = unused(project, file, project_dir);
    let mut freed = 0;
    for p in paths {
        let Some(u) = list.iter().find(|u| &u.path == p) else {
            return Err(crate::Error::Invalid {
                path: p.clone(),
                reason: "not an unused file of this project's audio pool".into(),
            });
        };
        std::fs::remove_file(&u.path).map_err(io_err(&u.path))?;
        freed += u.bytes;
    }
    Ok(freed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{apply, TrackKind};

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nervess-pool-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn with_clips(sources: &[String]) -> Project {
        let mut p = Project::default();
        let t = apply(
            &mut p,
            &Command::AddTrack {
                name: "Loops".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
        for (i, s) in sources.iter().enumerate() {
            apply(
                &mut p,
                &Command::AddAudioClip {
                    track: t,
                    start: i as f64 * 4.0,
                    length: 4.0,
                    source: s.clone(),
                    name: None,
                },
            )
            .unwrap();
        }
        p
    }

    #[test]
    fn collecting_copies_outside_files_in_and_relinks_them() {
        let d = tmp("collect");
        let song = d.join("song");
        let elsewhere = d.join("elsewhere");
        std::fs::create_dir_all(song.join("Audio")).unwrap();
        std::fs::create_dir_all(elsewhere.join("b")).unwrap();
        std::fs::write(song.join("Audio/kick.wav"), b"in").unwrap();
        std::fs::write(elsewhere.join("kick.wav"), b"other kick").unwrap();
        std::fs::write(elsewhere.join("b/vox.wav"), b"vox").unwrap();
        let mut p = with_clips(&[
            "Audio/kick.wav".into(),
            elsewhere.join("kick.wav").to_string_lossy().into(),
            "../elsewhere/b/vox.wav".into(),
            "gone.wav".into(),
        ]);
        let plan = plan(&p, &song);
        assert_eq!(plan.in_pool, ["Audio/kick.wav"]);
        assert_eq!(plan.missing, ["gone.wav"]);
        assert_eq!(plan.copies.len(), 2);
        let names: Vec<&str> = plan.copies.iter().map(|c| c.new_source.as_str()).collect();
        assert!(names.contains(&"Audio/kick 2.wav"), "{names:?}");
        assert!(names.contains(&"Audio/vox.wav"));
        assert_eq!(plan.bytes(), 13);
        copy(&plan).unwrap();
        for c in plan.commands() {
            apply(&mut p, &c).unwrap();
        }
        let after = super::plan(&p, &song);
        assert!(after.copies.is_empty(), "{after:?}");
        assert_eq!(after.in_pool.len(), 3);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn unused_files_are_the_ones_nothing_plays_not_even_a_backup() {
        let d = tmp("unused");
        std::fs::create_dir_all(d.join("Audio")).unwrap();
        for f in ["a.wav", "b.wav", "c.wav"] {
            std::fs::write(d.join("Audio").join(f), b"x").unwrap();
        }
        let file = d.join("Song.nervess");
        // A kept version plays b.wav; the project now plays a.wav.
        project::save(&file, &with_clips(&["Audio/b.wav".into()])).unwrap();
        project::save(
            &file,
            &with_clips(&["Audio/a.wav".into(), "Audio/a.wav".into()]),
        )
        .unwrap();
        let now = with_clips(&["Audio/a.wav".into()]);
        let list = unused(&now, Some(&file), &d);
        assert_eq!(list.len(), 1, "{list:?}");
        assert!(list[0].path.ends_with("Audio/c.wav"));
        assert!(remove_unused(&now, Some(&file), &d, &[d.join("Audio/a.wav")]).is_err());
        assert_eq!(
            remove_unused(&now, Some(&file), &d, &[list[0].path.clone()]).unwrap(),
            1
        );
        assert!(!d.join("Audio/c.wav").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
