//! The audio a project plays (its media pool): which files the audio clips (and frozen tracks)
//! use, which of them are missing, and where a missing file may have gone, found by name in
//! folders the human points at. Relinking itself is a `Command::RelinkAudio`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use studio_core::{ClipContent, Project};

/// One file of the pool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaFile {
    /// As the project has it: relative to the project's folder, or absolute.
    pub source: String,
    /// Where that resolves to.
    pub path: PathBuf,
    pub exists: bool,
    /// Bytes on disk, when it exists.
    pub bytes: Option<u64>,
    /// How many clips play it (a frozen track counts as one).
    pub uses: usize,
    /// Names of the tracks that play it.
    pub tracks: Vec<String>,
}

/// `source` against the project's folder `base`.
pub fn resolve(base: &Path, source: &str) -> PathBuf {
    let p = Path::new(source);
    if p.is_relative() {
        base.join(p)
    } else {
        p.to_path_buf()
    }
}

/// Every audio file the project uses, by source.
pub fn pool(project: &Project, base: &Path) -> Vec<MediaFile> {
    let mut uses: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
    let track_name = |id| {
        project
            .tracks
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.name.clone())
            .unwrap_or_default()
    };
    let mut add = |source: &str, track: String| {
        let e = uses.entry(source.to_string()).or_default();
        e.0 += 1;
        if !track.is_empty() && !e.1.contains(&track) {
            e.1.push(track);
        }
    };
    for c in &project.clips {
        if let ClipContent::Audio { source, .. } = &c.content {
            add(source, track_name(c.track));
        }
    }
    for t in &project.tracks {
        if let Some(f) = &t.frozen {
            add(f, t.name.clone());
        }
    }
    uses.into_iter()
        .map(|(source, (n, tracks))| {
            let path = resolve(base, &source);
            let meta = std::fs::metadata(&path).ok().filter(|m| m.is_file());
            MediaFile {
                exists: meta.is_some(),
                bytes: meta.map(|m| m.len()),
                source,
                path,
                uses: n,
                tracks,
            }
        })
        .collect()
}

/// The files of the pool that are not where the project says.
pub fn missing(project: &Project, base: &Path) -> Vec<MediaFile> {
    pool(project, base)
        .into_iter()
        .filter(|m| !m.exists)
        .collect()
}

/// Where a missing file may be.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub source: String,
    /// Files with the same name (case aside), best first: same extension before another
    /// audio extension, then the shorter path.
    pub candidates: Vec<PathBuf>,
}

/// How deep [`search`] looks below each folder, and how many entries it reads at most.
pub const SEARCH_DEPTH: usize = 6;
pub const SEARCH_LIMIT: usize = 200_000;
const AUDIO_EXTS: [&str; 6] = ["wav", "wave", "flac", "aif", "aiff", "ogg"];

/// Looks for each of `sources` by file name in `folders` (and their subfolders, up to
/// [`SEARCH_DEPTH`]). A file of the same stem with another audio extension counts too, after
/// exact names.
pub fn search(sources: &[String], folders: &[PathBuf]) -> Vec<Found> {
    let wanted: Vec<(String, String, String)> = sources
        .iter()
        .map(|s| {
            let p = Path::new(s);
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let stem = p
                .file_stem()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            (s.clone(), name, stem)
        })
        .collect();
    let mut hits: Vec<Vec<(u8, PathBuf)>> = vec![Vec::new(); wanted.len()];
    let mut read = 0usize;
    let mut seen = std::collections::HashSet::new();
    let mut stack: Vec<(PathBuf, usize)> = folders.iter().map(|f| (f.clone(), 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        let Ok(canon) = std::fs::canonicalize(&dir) else {
            continue;
        };
        if !seen.insert(canon) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            read += 1;
            if read > SEARCH_LIMIT {
                break;
            }
            let path = e.path();
            let Ok(kind) = e.file_type() else { continue };
            let fname = e.file_name().to_string_lossy().to_lowercase();
            if kind.is_dir() {
                if depth < SEARCH_DEPTH && !fname.starts_with('.') {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            let p = Path::new(&fname);
            let ext = p
                .extension()
                .map(|x| x.to_string_lossy().into_owned())
                .unwrap_or_default();
            let stem = p
                .file_stem()
                .map(|x| x.to_string_lossy().into_owned())
                .unwrap_or_default();
            for (i, (_, name, wstem)) in wanted.iter().enumerate() {
                if &fname == name {
                    hits[i].push((0, path.clone()));
                } else if &stem == wstem && AUDIO_EXTS.contains(&ext.as_str()) {
                    hits[i].push((1, path.clone()));
                }
            }
        }
        if read > SEARCH_LIMIT {
            break;
        }
    }
    wanted
        .into_iter()
        .zip(hits)
        .map(|((source, _, _), mut h)| {
            h.sort_by(|a, b| {
                (a.0, a.1.as_os_str().len(), &a.1).cmp(&(b.0, b.1.as_os_str().len(), &b.1))
            });
            h.dedup_by(|a, b| a.1 == b.1);
            Found {
                source,
                candidates: h.into_iter().map(|(_, p)| p).collect(),
            }
        })
        .collect()
}

/// The source to relink to for a file found at `found`: relative to the project's folder when
/// it is inside it, else absolute.
pub fn source_for(base: &Path, found: &Path) -> String {
    match found.strip_prefix(base) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.to_string_lossy().replace('\\', "/"),
        _ => found.to_string_lossy().into_owned(),
    }
}

/// Where to look by default for a project at `base`: its folder and the one above it, the
/// data dir's projects and samples, and the user's music folder.
pub fn default_folders(base: &Path, data_dir: &Path) -> Vec<PathBuf> {
    let mut v = vec![base.to_path_buf()];
    if let Some(up) = base.parent().filter(|p| !p.as_os_str().is_empty()) {
        v.push(up.to_path_buf());
    }
    v.push(data_dir.join("projects"));
    v.push(data_dir.join("samples"));
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home = PathBuf::from(home);
        v.push(home.join("Music"));
    }
    v.into_iter().filter(|d| d.is_dir()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{apply, Command, TrackKind};

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nervess-media-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn with_clips(sources: &[&str]) -> Project {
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
                    source: s.to_string(),
                    name: None,
                },
            )
            .unwrap();
        }
        p
    }

    #[test]
    fn the_pool_counts_uses_and_finds_what_is_missing() {
        let d = tmp("pool");
        std::fs::create_dir_all(d.join("samples")).unwrap();
        std::fs::write(d.join("samples/kick.wav"), b"RIFF").unwrap();
        let p = with_clips(&["samples/kick.wav", "samples/kick.wav", "vox.wav"]);
        let pool = pool(&p, &d);
        assert_eq!(pool.len(), 2);
        let kick = pool
            .iter()
            .find(|m| m.source == "samples/kick.wav")
            .unwrap();
        assert!(kick.exists);
        assert_eq!(kick.uses, 2);
        assert_eq!(kick.tracks, ["Loops"]);
        let gone = missing(&p, &d);
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].source, "vox.wav");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn search_finds_by_name_then_by_stem() {
        let d = tmp("search");
        std::fs::create_dir_all(d.join("a/deep/er")).unwrap();
        std::fs::write(d.join("a/deep/er/Vox.WAV"), b"x").unwrap();
        std::fs::write(d.join("a/vox.flac"), b"x").unwrap();
        std::fs::write(d.join("a/vox.txt"), b"x").unwrap();
        let found = search(
            &["old/place/vox.wav".into(), "none.wav".into()],
            &[d.clone()],
        );
        assert_eq!(found[0].candidates.len(), 2, "{found:?}");
        assert!(
            found[0].candidates[0].ends_with("a/deep/er/Vox.WAV"),
            "the exact name first"
        );
        assert!(found[0].candidates[1].ends_with("a/vox.flac"));
        assert!(found[1].candidates.is_empty());
        assert_eq!(source_for(&d, &d.join("a/vox.flac")), "a/vox.flac");
        assert_eq!(
            source_for(Path::new("/elsewhere"), &d.join("a/vox.flac")),
            d.join("a/vox.flac").to_string_lossy()
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
