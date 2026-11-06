//! `nervess recordings`: the WAV files in a recordings folder, which of the given projects use
//! each (as a clip or as one of a clip's takes), and, with `--prune`, deleting the ones none of
//! them uses (loop passes and takes that were thrown away).

use serde::Serialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use studio_core::{ClipContent, Project};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub file: PathBuf,
    pub bytes: u64,
    /// Names of the projects (their files) that use it.
    pub used_by: Vec<String>,
}

fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Every audio file `p` plays or keeps as a take, resolved against `project_dir`.
pub fn used_sources(p: &Project, project_dir: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    for c in &p.clips {
        for content in std::iter::once(&c.content).chain(c.takes.iter().map(|t| &t.content)) {
            if let ClipContent::Audio { source, .. } = content {
                let path = Path::new(source);
                let path = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    project_dir.join(path)
                };
                out.insert(canonical(&path));
            }
        }
    }
    out
}

/// The WAV files directly in `dir`, sorted, with who uses them.
pub fn scan(dir: &Path, projects: &[(String, BTreeSet<PathBuf>)]) -> std::io::Result<Vec<Row>> {
    let mut rows = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let path = e.path();
        let wav = path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("wav"));
        if !wav || !e.file_type()?.is_file() {
            continue;
        }
        let c = canonical(&path);
        rows.push(Row {
            bytes: e.metadata()?.len(),
            used_by: projects
                .iter()
                .filter(|(_, used)| used.contains(&c))
                .map(|(n, _)| n.clone())
                .collect(),
            file: path,
        });
    }
    rows.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(rows)
}

fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

pub fn markdown(rows: &[Row], pruned: bool) -> String {
    let unused: Vec<&Row> = rows.iter().filter(|r| r.used_by.is_empty()).collect();
    let mut s = String::from("| file | size | used by |\n|---|---|---|\n");
    for r in rows {
        let name = r.file.file_name().unwrap_or_default().to_string_lossy();
        let by = if r.used_by.is_empty() {
            if pruned { "deleted" } else { "—" }.to_string()
        } else {
            r.used_by.join(", ")
        };
        s += &format!("| {name} | {} | {by} |\n", mb(r.bytes));
    }
    let size: u64 = unused.iter().map(|r| r.bytes).sum();
    s += &format!(
        "\n{} files, {} unused ({}){}\n",
        rows.len(),
        unused.len(),
        mb(size),
        if pruned { ", deleted" } else { "" }
    );
    s
}

/// Deletes the rows no project uses; returns how many were deleted.
pub fn prune(rows: &[Row]) -> std::io::Result<usize> {
    let mut n = 0;
    for r in rows.iter().filter(|r| r.used_by.is_empty()) {
        std::fs::remove_file(&r.file)?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, AudioTake, Command, RecordMode, Session, Source, TrackKind};

    #[test]
    fn takes_count_as_used_and_prune_deletes_only_the_rest() {
        let dir = std::env::temp_dir().join(format!("nervess-recs-{}", std::process::id()));
        let recs = dir.join("recordings");
        std::fs::create_dir_all(&recs).unwrap();
        for f in ["a.wav", "b.wav", "c.wav", "notes.txt"] {
            std::fs::write(recs.join(f), b"RIFF").unwrap();
        }
        let mut s = Session::new(Project::default());
        let me = Actor::human();
        let t = s
            .execute(
                &me,
                Source::Ui,
                Command::AddTrack {
                    name: "Vox".into(),
                    kind: TrackKind::Audio,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        // a.wav plays (relative to the project); b.wav is a take of the same clip (absolute).
        for (source, mode) in [
            (
                recs.join("b.wav").to_string_lossy().into_owned(),
                RecordMode::Overdub,
            ),
            ("recordings/a.wav".to_string(), RecordMode::Overdub),
        ] {
            s.execute(
                &me,
                Source::Ui,
                Command::RecordAudio {
                    track: t,
                    start: 0.0,
                    length: 4.0,
                    source,
                    mode,
                    takes: vec![
                        AudioTake {
                            offset_seconds: 0.0,
                        },
                        AudioTake {
                            offset_seconds: 1.0,
                        },
                    ],
                },
            )
            .unwrap();
        }
        let used = used_sources(s.project(), &dir);
        let rows = scan(&recs, &[("song.json".into(), used)]).unwrap();
        let names: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.file.file_name().unwrap().to_string_lossy().into_owned(),
                    r.used_by.len(),
                )
            })
            .collect();
        assert_eq!(
            names,
            [
                ("a.wav".into(), 1),
                ("b.wav".into(), 1),
                ("c.wav".into(), 0)
            ]
        );
        assert!(markdown(&rows, false).contains("3 files, 1 unused"));
        assert_eq!(prune(&rows).unwrap(), 1);
        assert!(!recs.join("c.wav").exists() && recs.join("a.wav").exists());
        assert!(
            recs.join("notes.txt").exists(),
            "only WAV files are touched"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
