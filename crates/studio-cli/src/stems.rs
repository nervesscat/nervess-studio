//! `nervess stems`: a folder of stems (WAV or FLAC) into a new project, one audio track per
//! file, each clip from beat 0 for the file's length, through commands as every edit is.

use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};
use studio_core::{Actor, Command, Project, Session, Source, TrackKind};

#[derive(Debug, Serialize)]
pub struct Imported {
    pub track: String,
    pub source: String,
    pub seconds: f64,
    pub length_beats: f64,
}

/// "03 Bass" and "03_bass" become "Bass" and "bass": numbering from a bounce is dropped.
pub fn track_name(file: &Path) -> String {
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let trimmed = stem.trim_start_matches(|c: char| c.is_ascii_digit());
    let trimmed = trimmed.trim_start_matches([' ', '_', '-', '.']);
    if trimmed.is_empty() {
        stem
    } else {
        trimmed.to_string()
    }
}

/// How the project refers to `file`: relative to the project's folder when inside it.
fn source_for(file: &Path, project_dir: &Path) -> String {
    let abs = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    let dir = std::path::absolute(project_dir).unwrap_or_else(|_| project_dir.to_path_buf());
    abs.strip_prefix(&dir)
        .map(Path::to_path_buf)
        .unwrap_or(abs)
        .to_string_lossy()
        .replace('\\', "/")
}

pub fn import(
    files: &[PathBuf],
    project_path: &Path,
    name: &str,
    tempo: f64,
) -> Result<(Project, Vec<Imported>)> {
    if files.is_empty() {
        bail!("no stems to import");
    }
    let dir = project_path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_path_buf();
    let mut session = Session::new(Project::default());
    let actor = Actor::human();
    let mut commands = vec![
        Command::SetProjectName { name: name.into() },
        Command::SetTempo { bpm: tempo },
    ];
    let mut imported = Vec::new();
    // Track ids come from a scratch copy, as the MIDI import does.
    let mut scratch = Project::default();
    for c in &commands {
        studio_core::apply(&mut scratch, c).map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    for file in files {
        let audio = crate::analyse::read_audio(file)?;
        let seconds = audio.seconds();
        if seconds <= 0.0 {
            bail!("{}: no audio", file.display());
        }
        // The engine plays WAV: a FLAC stem is decoded to a WAV next to the project.
        let wav = if file
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("flac"))
        {
            let stem = project_path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "project".into());
            let out = dir
                .join(format!("{stem} samples"))
                .join(file.with_extension("wav").file_name().unwrap_or_default());
            std::fs::create_dir_all(out.parent().unwrap())?;
            studio_engine::wav::write(&out, &audio)
                .with_context(|| format!("writing {}", out.display()))?;
            out
        } else {
            file.clone()
        };
        let source = source_for(&wav, &dir);
        let name = track_name(file);
        let add = Command::AddTrack {
            name: name.clone(),
            kind: TrackKind::Audio,
            color: None,
            index: None,
        };
        let track = studio_core::apply(&mut scratch, &add)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .created[0];
        let length = seconds * tempo / 60.0;
        let clip = Command::AddAudioClip {
            track,
            start: 0.0,
            length,
            source: source.clone(),
            name: Some(name.clone()),
        };
        studio_core::apply(&mut scratch, &clip).map_err(|e| anyhow::anyhow!("{e}"))?;
        commands.push(add);
        commands.push(clip);
        imported.push(Imported {
            track: name,
            source,
            seconds: (seconds * 1000.0).round() / 1000.0,
            length_beats: (length * 1000.0).round() / 1000.0,
        });
    }
    session
        .execute_batch(&actor, Source::Script, commands)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok((session.project().clone(), imported))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounce_numbering_is_dropped_from_names() {
        assert_eq!(track_name(Path::new("stems/03 Bass.wav")), "Bass");
        assert_eq!(track_name(Path::new("01_kick.flac")), "kick");
        assert_eq!(track_name(Path::new("Vox.wav")), "Vox");
        assert_eq!(track_name(Path::new("2024.wav")), "2024");
    }
}
