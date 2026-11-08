//! Projects from other DAWs, whatever their format: one entry point for the CLI, the MCP tools
//! and the HTTP API. Each format's own module does the reading; this picks it by the file's
//! extension (or a name) and gives back the same summary for all.

use crate::{als, dawproject, flp, io_err, musicxml, musicxml_import, rpp, Error, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};
use studio_core::{Beats, Command, Project};

/// The project formats nervess-studio imports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// `.dawproject`: Bitwig, Studio One, Cubase and others.
    DawProject,
    /// `.flp`: FL Studio.
    Flp,
    /// `.musicxml` or compressed `.mxl`: a score (MuseScore, Sibelius, Dorico, Finale). Each
    /// part becomes a track with its notes as a MIDI clip.
    #[serde(rename = "musicxml")]
    MusicXml,
    /// `.als`: an Ableton Live set.
    Als,
    /// `.rpp`: REAPER.
    Rpp,
}

impl Format {
    pub const ALL: [Format; 5] = [
        Format::DawProject,
        Format::Flp,
        Format::MusicXml,
        Format::Als,
        Format::Rpp,
    ];

    pub fn extension(self) -> &'static str {
        match self {
            Format::DawProject => dawproject::EXTENSION,
            Format::Flp => flp::EXTENSION,
            Format::MusicXml => musicxml::EXTENSION,
            Format::Als => als::EXTENSION,
            Format::Rpp => rpp::EXTENSION,
        }
    }

    /// What people call it.
    pub fn label(self) -> &'static str {
        match self {
            Format::DawProject => "DAWproject",
            Format::Flp => "FL Studio project",
            Format::MusicXml => "MusicXML score",
            Format::Als => "Ableton Live set",
            Format::Rpp => "REAPER project",
        }
    }

    /// The format of a file, by its extension (`.mxl` is a MusicXML score too; a plain `.xml`
    /// is not picked up, since many XML files are not scores).
    pub fn of_path(path: &Path) -> Option<Format> {
        let ext = path.extension()?.to_str()?;
        if ext.eq_ignore_ascii_case(musicxml::COMPRESSED_EXTENSION) {
            return Some(Format::MusicXml);
        }
        Self::ALL
            .into_iter()
            .find(|f| f.extension().eq_ignore_ascii_case(ext))
    }

    /// A format by its extension or name (`flp`, `dawproject`, `fl studio`, `musicxml`...).
    pub fn named(name: &str) -> Option<Format> {
        let n = name.trim().trim_start_matches('.').to_ascii_lowercase();
        Self::ALL.into_iter().find(|f| {
            f.extension() == n
                || f.label().to_ascii_lowercase() == n
                || match f {
                    Format::Flp => n == "fl studio",
                    Format::MusicXml => n == "music xml" || n == musicxml::COMPRESSED_EXTENSION,
                    Format::Als => n == "ableton",
                    Format::Rpp => n == "reaper",
                    Format::DawProject => false,
                }
        })
    }
}

/// Where and how to import.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Where the clips start, in beats.
    pub at: Beats,
    /// Take the file's name, tempo, markers (and, where the format has it, master) too;
    /// default: when the project is empty and importing at beat 0.
    pub whole_project: Option<bool>,
    /// Where relative file references resolve (the imported file's folder).
    pub base_dir: Option<PathBuf>,
    /// Where audio embedded in the file is unpacked (formats that embed it).
    pub audio_dir: PathBuf,
}

/// What an import will do, the same for every format.
#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub format: Format,
    /// The commands that add the file, for one `Session::execute_batch` (one undo step).
    #[serde(skip)]
    pub commands: Vec<Command>,
    /// The application (and version) that saved it, when the file says.
    pub application: Option<String>,
    pub name: Option<String>,
    pub tempo_bpm: Option<f64>,
    pub tracks: usize,
    pub clips: usize,
    pub notes: usize,
    /// Plugins the file uses.
    pub plugins: Vec<String>,
    /// What could not be brought over, one line each.
    pub warnings: Vec<String>,
    /// Audio files the import unpacked.
    pub audio_files: Vec<PathBuf>,
    pub length_beats: Beats,
}

/// Reads a project of `format` into commands that add it to `project`.
pub fn import(format: Format, project: &Project, bytes: &[u8], opts: &Options) -> Result<Summary> {
    Ok(match format {
        Format::DawProject => {
            let o = dawproject::ImportOptions {
                audio_dir: opts.audio_dir.clone(),
                base_dir: opts.base_dir.clone(),
                at: opts.at,
                whole_project: opts.whole_project,
            };
            let i = dawproject::import(project, bytes, &o)?;
            Summary {
                format,
                commands: i.commands,
                application: i.application,
                name: i.name,
                tempo_bpm: i.tempo_bpm,
                tracks: i.tracks,
                clips: i.clips,
                notes: i.notes,
                plugins: i.plugins,
                warnings: i.warnings,
                audio_files: i.audio_files,
                length_beats: i.length_beats,
            }
        }
        Format::MusicXml => {
            let o = musicxml_import::ImportOptions {
                at: opts.at,
                whole_project: opts.whole_project,
                instrument: None,
            };
            let i = musicxml_import::import(project, bytes, &o)?;
            Summary {
                format,
                commands: i.commands,
                application: i.application,
                name: i.name,
                tempo_bpm: i.tempo_bpm,
                tracks: i.tracks,
                clips: i.tracks,
                notes: i.notes,
                plugins: Vec::new(),
                warnings: i.warnings,
                audio_files: Vec::new(),
                length_beats: i.length_beats,
            }
        }
        Format::Flp => {
            let o = flp::ImportOptions {
                at: opts.at,
                whole_project: opts.whole_project,
                base_dir: opts.base_dir.clone(),
                instrument: None,
            };
            let i = flp::import(project, bytes, &o)?;
            Summary {
                format,
                commands: i.commands,
                application: i.version.map(|v| format!("FL Studio {v}")),
                name: i.name,
                tempo_bpm: i.tempo_bpm,
                tracks: i.tracks,
                clips: i.clips,
                notes: i.notes,
                plugins: i.plugins,
                warnings: i.warnings,
                audio_files: Vec::new(),
                length_beats: i.length_beats,
            }
        }
        Format::Als | Format::Rpp => {
            let (i, application) = if format == Format::Als {
                let o = als::ImportOptions {
                    base_dir: opts.base_dir.clone(),
                    at: opts.at,
                    whole_project: opts.whole_project,
                    instrument: None,
                };
                let i = als::import(project, bytes, &o)?;
                let app = i.application.clone();
                (
                    (i.commands, i.name, i.tempo_bpm, i.tracks, i.clips, i.notes),
                    (app, i.plugins, i.warnings, i.audio_files, i.length_beats),
                )
            } else {
                let o = rpp::ImportOptions {
                    base_dir: opts.base_dir.clone(),
                    at: opts.at,
                    whole_project: opts.whole_project,
                    instrument: None,
                };
                let i = rpp::import(project, bytes, &o)?;
                let app = i.application.clone();
                (
                    (i.commands, i.name, i.tempo_bpm, i.tracks, i.clips, i.notes),
                    (app, i.plugins, i.warnings, i.audio_files, i.length_beats),
                )
            };
            let (commands, name, tempo_bpm, tracks, clips, notes) = i;
            let (application, plugins, warnings, audio_files, length_beats) = application;
            Summary {
                format,
                commands,
                application,
                name,
                tempo_bpm,
                tracks,
                clips,
                notes,
                plugins,
                warnings,
                audio_files,
                length_beats,
            }
        }
    })
}

/// [`import`] from a file, its format from its extension; relative references resolve
/// against its folder unless `opts.base_dir` says otherwise.
pub fn import_file(project: &Project, path: &Path, opts: &Options) -> Result<Summary> {
    let format = Format::of_path(path).ok_or_else(|| Error::Invalid {
        path: path.to_path_buf(),
        reason: format!(
            "not a project this studio imports ({})",
            Format::ALL
                .iter()
                .map(|f| format!(".{}", f.extension()))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    })?;
    let bytes = std::fs::read(path).map_err(io_err(path))?;
    let mut opts = opts.clone();
    if opts.base_dir.is_none() {
        opts.base_dir = path.parent().map(Path::to_path_buf);
    }
    import(format, project, &bytes, &opts).map_err(|e| match e {
        Error::Invalid { reason, .. } => Error::Invalid {
            path: path.to_path_buf(),
            reason,
        },
        e => e,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{apply, TrackKind};

    #[test]
    fn formats_by_extension_and_name() {
        assert_eq!(
            Format::of_path(Path::new("a/Song.DAWPROJECT")),
            Some(Format::DawProject)
        );
        assert_eq!(Format::of_path(Path::new("beat.flp")), Some(Format::Flp));
        assert_eq!(Format::of_path(Path::new("beat.mid")), None);
        assert_eq!(Format::named(".flp"), Some(Format::Flp));
        assert_eq!(Format::named("FL Studio"), Some(Format::Flp));
        assert_eq!(Format::named("dawproject"), Some(Format::DawProject));
        assert_eq!(Format::named("wav"), None);
        assert_eq!(Format::of_path(Path::new("Set.als")), Some(Format::Als));
        assert_eq!(Format::named("reaper"), Some(Format::Rpp));
        assert_eq!(
            Format::of_path(Path::new("score.MUSICXML")),
            Some(Format::MusicXml)
        );
        assert_eq!(
            Format::of_path(Path::new("score.mxl")),
            Some(Format::MusicXml)
        );
        assert_eq!(Format::of_path(Path::new("layout.xml")), None);
        assert_eq!(Format::named("MusicXML"), Some(Format::MusicXml));
        assert_eq!(Format::named("mxl"), Some(Format::MusicXml));
    }

    #[test]
    fn imports_a_score_through_the_one_entry_point() {
        let score = br#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>Lead</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
    <attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
    <note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration><type>whole</type></note>
  </measure></part>
</score-partwise>"#;
        let s = import(
            Format::MusicXml,
            &Project::default(),
            score,
            &Options::default(),
        )
        .unwrap();
        assert_eq!(s.format, Format::MusicXml);
        assert_eq!(s.tracks, 1);
        assert_eq!(s.clips, 1);
        assert_eq!(s.notes, 1);
        assert!(import(
            Format::MusicXml,
            &Project::default(),
            b"<nope/>",
            &Options::default()
        )
        .is_err());
    }

    #[test]
    fn imports_a_dawproject_through_the_one_entry_point() {
        let dir = std::env::temp_dir().join(format!("nervess-interchange-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = Project::default();
        apply(
            &mut p,
            &Command::AddTrack {
                name: "Pad".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap();
        let file = dir.join("pad.dawproject");
        dawproject::export_file(&p, None, &file).unwrap();
        let opts = Options {
            audio_dir: dir.join("audio"),
            ..Default::default()
        };
        let s = import_file(&Project::default(), &file, &opts).unwrap();
        assert_eq!(s.format, Format::DawProject);
        assert_eq!(s.tracks, 1);
        assert!(s.application.unwrap().starts_with("nervess-studio"));
        assert!(import_file(&Project::default(), &dir.join("x.wav"), &opts).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
