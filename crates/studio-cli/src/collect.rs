//! `nervess collect`: a project and every audio file it plays, copied into one folder that
//! opens anywhere: the files go to `samples/` and the clips are relinked to them with
//! `RelinkAudio` (one undo step, like any edit).

use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use studio_core::{Actor, ClipContent, Command, Project, Session, Source};

#[derive(Debug, Serialize)]
pub struct Collected {
    pub project: PathBuf,
    /// Source as the project had it -> where it is now (relative to the folder).
    pub files: BTreeMap<String, String>,
    pub bytes: u64,
    /// Sources that were not found (left as they were).
    pub missing: Vec<String>,
}

pub fn collect(
    project: &Project,
    project_path: &Path,
    out_dir: &Path,
    allow_missing: bool,
) -> Result<Collected> {
    let base = project_path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut sources: Vec<String> = project
        .clips
        .iter()
        .filter_map(|c| match &c.content {
            ClipContent::Audio { source, .. } => Some(source.clone()),
            _ => None,
        })
        .collect();
    sources.sort();
    sources.dedup();

    let resolve = |s: &str| {
        let p = Path::new(s);
        if p.is_relative() {
            base.join(p)
        } else {
            p.to_path_buf()
        }
    };
    let missing: Vec<String> = sources
        .iter()
        .filter(|s| !resolve(s).is_file())
        .cloned()
        .collect();
    if !missing.is_empty() && !allow_missing {
        bail!(
            "missing audio files: {} (--allow-missing collects the rest)",
            missing.join(", ")
        );
    }

    let samples = out_dir.join("samples");
    std::fs::create_dir_all(&samples).with_context(|| format!("creating {}", samples.display()))?;
    let mut taken: BTreeMap<String, ()> = BTreeMap::new();
    let mut files = BTreeMap::new();
    let mut commands = Vec::new();
    let mut bytes = 0;
    for s in sources.iter().filter(|s| !missing.contains(s)) {
        let from = resolve(s);
        let stem = from
            .file_stem()
            .map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_else(|| "sample".into());
        let ext = from
            .extension()
            .map(|x| format!(".{}", x.to_string_lossy()))
            .unwrap_or_default();
        let mut name = format!("{stem}{ext}");
        let mut n = 2;
        while taken.contains_key(&name.to_ascii_lowercase()) {
            name = format!("{stem} {n}{ext}");
            n += 1;
        }
        taken.insert(name.to_ascii_lowercase(), ());
        bytes += std::fs::copy(&from, samples.join(&name))
            .with_context(|| format!("copying {}", from.display()))?;
        let to = format!("samples/{name}");
        if *s != to {
            commands.push(Command::RelinkAudio {
                from: s.clone(),
                to: to.clone(),
            });
        }
        files.insert(s.clone(), to);
    }
    let mut session = Session::new(project.clone());
    if !commands.is_empty() {
        session
            .execute_batch(&Actor::human(), Source::Script, commands)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    let file = project_path
        .file_name()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("project.nervess"));
    let saved = studio_files::project::save(&out_dir.join(file), session.project())?;
    Ok(Collected {
        project: saved,
        files,
        bytes,
        missing,
    })
}
