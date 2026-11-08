//! `nervess convert` between project formats: nervess projects (`.nervess`), DAWproject
//! (`.dawproject`: Bitwig, Studio One, Cubase, ...) both ways, other DAWs' projects in (FL
//! Studio `.flp`, see `studio_files::interchange`), and out to a standard MIDI file or a
//! MusicXML score. Audio files cannot be told apart from projects by `convert`'s audio path,
//! so it asks [`handles`] first.

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{Actor, Command, Project, Session, Source};
use studio_files::interchange::{self, Format as Foreign};
use studio_files::{dawproject, midi, musicxml, project as doc};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Format {
    Nervess,
    /// A project another DAW wrote (DAWproject reads and writes).
    Foreign(Foreign),
    Midi,
    MusicXml,
}

fn format(path: &Path) -> Option<Format> {
    if let Some(f) = Foreign::of_path(path) {
        // A score is read (imported) and written (exported) by the same variant.
        return Some(match f {
            Foreign::MusicXml => Format::MusicXml,
            f => Format::Foreign(f),
        });
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        e if e == doc::EXTENSION || e == "json" => Some(Format::Nervess),
        "mid" | "midi" => Some(Format::Midi),
        e if e == musicxml::EXTENSION || e == "xml" => Some(Format::MusicXml),
        _ => None,
    }
}

/// Whether `input → output` is a project conversion (rather than audio).
pub fn handles(input: &Path, output: &Path) -> bool {
    matches!(
        format(input),
        Some(Format::Nervess | Format::Foreign(_) | Format::MusicXml)
    ) || matches!(
        format(output),
        Some(Format::Foreign(Foreign::DawProject) | Format::MusicXml)
    )
}

/// Converts a project file. Audio a `.dawproject` carries is unpacked next to a `.nervess`
/// output, into `<output stem> audio/`, and the clips refer to it relative to the project.
pub fn convert(input: &Path, output: &Path, force: bool) -> Result<Value> {
    let readable = || {
        let mut exts = vec![format!(".{}", doc::EXTENSION)];
        exts.extend(Foreign::ALL.iter().map(|f| format!(".{}", f.extension())));
        exts.join(", ")
    };
    let from = format(input)
        .with_context(|| format!("{}: not a project ({})", input.display(), readable()))?;
    let to = format(output).with_context(|| {
        format!(
            "{}: write .{}, .{}, .mid or .{}",
            output.display(),
            doc::EXTENSION,
            dawproject::EXTENSION,
            musicxml::EXTENSION
        )
    })?;
    match (from, to) {
        (Format::Midi, _) => {
            bail!("MIDI files become projects with `nervess midi`, not `convert`")
        }
        (_, Format::Foreign(f)) if f != Foreign::DawProject => {
            bail!(
                "{} files are read, not written; write .{}",
                f.label(),
                dawproject::EXTENSION
            )
        }
        _ => {}
    }
    if output.exists() && !force {
        bail!("{} exists (--force to replace it)", output.display());
    }
    let out_dir = output
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let out_dir = std::path::absolute(&out_dir).unwrap_or(out_dir);
    let stem = output
        .file_stem()
        .map_or("project".into(), |s| s.to_string_lossy().into_owned());

    // Where the project's relative audio sources resolve.
    let mut base = input
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let mut warnings: Vec<String> = Vec::new();
    let mut scratch: Option<PathBuf> = None;
    let project = match from {
        Format::Nervess => doc::open(input)?,
        _ => {
            // Audio goes next to the new project, or to a scratch folder when it only passes
            // through (to DAWproject, MIDI or MusicXML).
            let audio_dir = if to == Format::Nervess {
                out_dir.join(format!("{stem} audio"))
            } else {
                let d = std::env::temp_dir().join(format!(
                    "nervess-convert-{}-{}",
                    std::process::id(),
                    stem
                ));
                scratch = Some(d.clone());
                d
            };
            let opts = interchange::Options {
                audio_dir,
                whole_project: Some(true),
                ..Default::default()
            };
            let import = interchange::import_file(&Project::default(), input, &opts)?;
            warnings.extend(import.warnings);
            let mut commands = Vec::new();
            if import.name.is_none() {
                let name = input
                    .file_stem()
                    .map_or("Untitled".into(), |s| s.to_string_lossy().into_owned());
                commands.push(Command::SetProjectName { name });
            }
            for mut cmd in import.commands {
                if let Command::AddAudioClip { source, .. } = &mut cmd {
                    if to == Format::Nervess {
                        if let Ok(rel) = Path::new(source.as_str()).strip_prefix(&out_dir) {
                            *source = rel.to_string_lossy().into_owned();
                        }
                    }
                }
                commands.push(cmd);
            }
            let mut session = Session::new(Project::default());
            session
                .execute_batch(&Actor::human(), Source::Script, commands)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            if to == Format::Nervess {
                base = out_dir.clone();
            }
            session.project().clone()
        }
    };

    let saved = match to {
        Format::Nervess => doc::save(output, &project)?,
        Format::Foreign(_) => {
            let report = dawproject::export_file(&project, Some(&base), output)?;
            warnings.extend(report.warnings);
            warnings.extend(
                report
                    .missing
                    .iter()
                    .map(|m| format!("audio file {m:?} not found; its clips refer to it")),
            );
            output.to_path_buf()
        }
        Format::Midi => {
            midi::export_file(&project, None, output)?;
            output.to_path_buf()
        }
        Format::MusicXml => {
            musicxml::export_file(&project, &musicxml::ExportOptions::default(), output)?;
            output.to_path_buf()
        }
    };
    if let Some(d) = scratch {
        let _ = std::fs::remove_dir_all(d);
    }
    let notes: usize = project
        .clips
        .iter()
        .map(|c| match &c.content {
            studio_core::ClipContent::Midi { notes } => notes.len(),
            _ => 0,
        })
        .sum();
    Ok(json!({
        "saved": saved,
        "name": project.name,
        "tempo_bpm": project.tempo_bpm,
        "tracks": project.tracks.len(),
        "clips": project.clips.len(),
        "notes": notes,
        "warnings": warnings,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{apply, NoteSpec, TrackKind};

    #[test]
    fn nervess_to_dawproject_and_back() {
        let dir = std::env::temp_dir().join(format!("nervess-cli-convert-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut p = Project::default();
        let t = apply(
            &mut p,
            &Command::AddTrack {
                name: "Keys".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
        let c = apply(
            &mut p,
            &Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 4.0,
                name: None,
            },
        )
        .unwrap()
        .created[0];
        apply(
            &mut p,
            &Command::AddNotes {
                clip: c,
                notes: vec![NoteSpec {
                    pitch: 64,
                    start: 1.0,
                    length: 1.0,
                    velocity: 0.7,
                }],
            },
        )
        .unwrap();
        let src = doc::save(&dir.join("song.nervess"), &p).unwrap();
        let dp = dir.join("song.dawproject");
        assert!(handles(&src, &dp));
        assert!(!handles(Path::new("a.wav"), Path::new("b.flac")));
        let v = convert(&src, &dp, false).unwrap();
        assert_eq!(v["tracks"], 1);
        assert!(
            convert(&src, &dp, false).is_err(),
            "no overwrite without --force"
        );
        let back = dir.join("back.nervess");
        let v = convert(&dp, &back, false).unwrap();
        assert_eq!(v["notes"], 1);
        let q = doc::open(&back).unwrap();
        assert_eq!(q.tracks[0].name, "Keys");
        let mid = dir.join("song.mid");
        convert(&dp, &mid, false).unwrap();
        assert!(mid.is_file());
        let score = dir.join("song.musicxml");
        assert!(handles(&src, &score));
        convert(&src, &score, false).unwrap();
        assert!(std::fs::read_to_string(&score)
            .unwrap()
            .contains("score-partwise"));
        // Other DAWs' formats are read, not written.
        assert!(convert(&src, &dir.join("song.flp"), false).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
