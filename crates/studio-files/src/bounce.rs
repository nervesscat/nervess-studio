//! Bounce the mix or per-track stems to WAV through the offline renderer.
//!
//! A stem is the mix with every other track muted, so it carries the track's own effects and
//! (unless `master_fx` is off) the master chain: the stems sum back to the mix as long as the
//! master chain is linear.

use crate::{io_err, Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use studio_core::{Beats, Id, Project};
use studio_engine::analysis::{analyze, Analysis};
use studio_engine::Stereo;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BitDepth {
    /// 16-bit integer, with TPDF dither.
    #[serde(rename = "16")]
    Int16,
    #[serde(rename = "24")]
    Int24,
    #[default]
    #[serde(rename = "32f")]
    Float32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct BounceOptions {
    pub sample_rate: u32,
    pub bit_depth: BitDepth,
    pub from_beats: Beats,
    /// End of the range; default the end of the last clip plus `tail_seconds`.
    pub to_beats: Option<Beats>,
    /// Release tail after the end of the arrangement, when `to_beats` is not given.
    pub tail_seconds: f64,
    /// Write the mix.
    pub mix: bool,
    /// Write one file per track. `tracks` limits which.
    pub stems: bool,
    pub tracks: Option<Vec<Id>>,
    /// Keep the master chain on the stems.
    pub master_fx: bool,
    /// Scale each file so its peak sits at this level (dBFS).
    pub normalize_db: Option<f32>,
    /// Where audio clips' relative sample paths resolve (the project's folder). Set by the
    /// caller, not by a request.
    #[serde(skip)]
    pub sample_dir: Option<std::path::PathBuf>,
}

impl Default for BounceOptions {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            bit_depth: BitDepth::default(),
            from_beats: 0.0,
            to_beats: None,
            tail_seconds: 2.0,
            mix: true,
            stems: false,
            tracks: None,
            master_fx: true,
            normalize_db: None,
            sample_dir: None,
        }
    }
}

/// One file written.
#[derive(Debug, Clone, Serialize)]
pub struct Bounced {
    pub path: PathBuf,
    /// The track of a stem; `None` for the mix.
    pub track: Option<Id>,
    pub name: String,
    pub analysis: Analysis,
}

/// Bounces to `path` (the mix) and, for stems, `<dir>/<stem> stems/NN <track>.wav` next to it.
/// The longest bounce, in seconds: a range past this is a mistake, not a song.
pub const MAX_SECONDS: f64 = 3600.0;

pub fn bounce(project: &Project, path: &Path, opts: &BounceOptions) -> Result<Vec<Bounced>> {
    let invalid = |reason: &str| Error::Invalid {
        path: path.to_path_buf(),
        reason: reason.into(),
    };
    if !(8_000..=192_000).contains(&opts.sample_rate) {
        return Err(invalid("sample rate must be 8000 to 192000"));
    }
    let from = opts.from_beats.max(0.0);
    let seconds = match opts.to_beats {
        Some(to) if to > from => project.beats_to_seconds(to - from),
        Some(_) => return Err(invalid("to_beats must be after from_beats")),
        None => {
            project.beats_to_seconds((project.length_beats() - from).max(0.0))
                + opts.tail_seconds.clamp(0.0, 60.0)
        }
    };
    if seconds <= 0.0 {
        return Err(invalid("nothing to bounce"));
    }
    if !seconds.is_finite() || seconds > MAX_SECONDS {
        return Err(invalid("a bounce is at most an hour long"));
    }
    // A folder (as a save dialog or an agent may give): the project's name inside it, not a
    // `<folder>.wav` next to it.
    let path = if path.is_dir() {
        path.join(format!("{}.wav", crate::project::file_stem(&project.name)))
    } else if path.extension().is_none() {
        path.with_extension("wav")
    } else {
        path.to_path_buf()
    };

    // A fresh syncer per render (it prepares the renderer incrementally), resolving relative
    // sample paths in the sample dir.
    let render = |p: &Project| {
        let mut syncer = studio_engine::Syncer::new(opts.sample_rate as f32);
        syncer.samples().set_base_dir(opts.sample_dir.clone());
        studio_engine::render_with(&mut syncer, p, from, Some(seconds))
    };
    let mut out = Vec::new();
    if opts.mix {
        let audio = render(project);
        out.push(write(&path, audio, None, &project.name, opts)?);
    }
    if opts.stems {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "bounce".into());
        let dir = path
            .parent()
            .unwrap_or(Path::new("."))
            .join(format!("{stem} stems"));
        let chosen = project.tracks.iter().filter(|t| {
            opts.tracks
                .as_ref()
                .map_or(!t.mute, |ids| ids.contains(&t.id))
        });
        for (i, track) in chosen.enumerate() {
            let mut solo = project.clone();
            for t in &mut solo.tracks {
                t.solo = false;
                t.mute = t.id != track.id;
            }
            if !opts.master_fx {
                solo.master.effects.iter_mut().for_each(|d| d.bypass = true);
            }
            let audio = render(&solo);
            let file = dir.join(format!(
                "{:02} {}.wav",
                i + 1,
                crate::project::file_stem(&track.name)
            ));
            out.push(write(&file, audio, Some(track.id), &track.name, opts)?);
        }
    }
    Ok(out)
}

fn write(
    path: &Path,
    mut audio: Stereo,
    track: Option<Id>,
    name: &str,
    opts: &BounceOptions,
) -> Result<Bounced> {
    if let Some(target) = opts.normalize_db {
        let peak = audio
            .left
            .iter()
            .chain(&audio.right)
            .fold(0f32, |m, s| m.max(s.abs()));
        if peak > 1e-6 {
            let gain = 10f32.powf(target.min(0.0) / 20.0) / peak;
            audio
                .left
                .iter_mut()
                .chain(audio.right.iter_mut())
                .for_each(|s| *s *= gain);
        }
    }
    let analysis = analyze(&audio);
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(io_err(dir))?;
    }
    write_wav(path, &audio, opts.bit_depth).map_err(|e| Error::Invalid {
        path: path.to_path_buf(),
        reason: e.to_string(),
    })?;
    Ok(Bounced {
        path: path.to_path_buf(),
        track,
        name: name.into(),
        analysis,
    })
}

/// Writes stereo WAV at the given depth (integers clipped to full scale).
pub fn write_wav(
    path: &Path,
    audio: &Stereo,
    depth: BitDepth,
) -> std::result::Result<(), hound::Error> {
    let (bits, format) = match depth {
        BitDepth::Int16 => (16, hound::SampleFormat::Int),
        BitDepth::Int24 => (24, hound::SampleFormat::Int),
        BitDepth::Float32 => (32, hound::SampleFormat::Float),
    };
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: audio.sample_rate,
        bits_per_sample: bits,
        sample_format: format,
    };
    let mut w = hound::WavWriter::create(path, spec)?;
    let frames = audio.left.iter().zip(&audio.right);
    match depth {
        BitDepth::Float32 => {
            for (l, r) in frames {
                w.write_sample(*l)?;
                w.write_sample(*r)?;
            }
        }
        BitDepth::Int24 => {
            let full = 8_388_607.0;
            for (l, r) in frames {
                w.write_sample((l.clamp(-1.0, 1.0) * full).round() as i32)?;
                w.write_sample((r.clamp(-1.0, 1.0) * full).round() as i32)?;
            }
        }
        BitDepth::Int16 => {
            // TPDF dither: the sum of two uniform randoms, ±1 LSB.
            let mut seed = 0x2545_f491u32;
            let mut rand = move || {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed as f32 / u32::MAX as f32
            };
            let full = 32_767.0;
            for (l, r) in frames {
                for s in [*l, *r] {
                    let d = rand() - rand();
                    let v = (s.clamp(-1.0, 1.0) * full + d)
                        .round()
                        .clamp(-32_768.0, full);
                    w.write_sample(v as i16)?;
                }
            }
        }
    }
    w.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{apply, Command, NoteSpec, TrackKind};

    fn two_tracks() -> Project {
        let mut p = Project::default();
        p.tempo_bpm = 240.0;
        for pitch in [48, 72] {
            let track = apply(
                &mut p,
                &Command::AddTrack {
                    name: format!("T{pitch}"),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
            apply(
                &mut p,
                &Command::SetInstrument {
                    track,
                    kind: "synth.basic".into(),
                    name: None,
                },
            )
            .unwrap();
            let clip = apply(
                &mut p,
                &Command::AddMidiClip {
                    track,
                    start: 0.0,
                    length: 2.0,
                    name: None,
                },
            )
            .unwrap()
            .created[0];
            let notes = vec![NoteSpec {
                pitch,
                start: 0.0,
                length: 1.0,
                velocity: 0.9,
            }];
            apply(&mut p, &Command::AddNotes { clip, notes }).unwrap();
        }
        p
    }

    #[test]
    fn relative_sample_paths_resolve_in_the_sample_dir() {
        let dir = std::env::temp_dir().join(format!("studio-bounce-rel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("loops")).unwrap();
        let wave: Vec<f32> = (0..24_000)
            .map(|i| if (i / 40) % 2 == 0 { 0.5 } else { -0.5 })
            .collect();
        let sample = Stereo {
            sample_rate: 48_000,
            left: wave.clone(),
            right: wave,
        };
        write_wav(
            &dir.join("loops").join("sq.wav"),
            &sample,
            BitDepth::Float32,
        )
        .unwrap();
        let mut p = Project::default();
        apply(
            &mut p,
            &Command::AddTrack {
                name: "Loop".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )
        .unwrap();
        let track = p.tracks[0].id;
        apply(
            &mut p,
            &Command::AddAudioClip {
                track,
                start: 0.0,
                length: 1.0,
                source: "loops/sq.wav".into(),
                name: None,
            },
        )
        .unwrap();
        let mut opts = BounceOptions {
            to_beats: Some(1.0),
            ..Default::default()
        };
        let silent = bounce(&p, &dir.join("a.wav"), &opts).unwrap();
        assert!(
            silent[0].analysis.peak_db < -90.0,
            "no sample dir: not found"
        );
        opts.sample_dir = Some(dir.clone());
        let heard = bounce(&p, &dir.join("b.wav"), &opts).unwrap();
        assert!(heard[0].analysis.peak_db > -12.0, "{:?}", heard[0].analysis);
    }

    #[test]
    fn a_folder_gets_the_project_named_bounce_inside_it() {
        let dir = std::env::temp_dir().join(format!("studio-bounce-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut p = two_tracks();
        p.name = "Night Drive".into();
        let opts = BounceOptions {
            to_beats: Some(1.0),
            stems: true,
            ..Default::default()
        };
        let files = bounce(&p, &dir, &opts).unwrap();
        let mix = dir.join(format!("{}.wav", crate::project::file_stem(&p.name)));
        assert_eq!(files[0].path, mix);
        assert!(mix.is_file());
        assert!(files[1].path.starts_with(&dir), "{:?}", files[1].path);
        // Not a `<folder>.wav` beside it.
        assert!(!dir.with_extension("wav").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bounces_the_mix_and_one_stem_per_track() {
        let dir = std::env::temp_dir().join(format!("studio-bounce-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let opts = BounceOptions {
            to_beats: Some(2.0),
            stems: true,
            bit_depth: BitDepth::Int16,
            normalize_db: Some(-1.0),
            ..Default::default()
        };
        let files = bounce(&two_tracks(), &dir.join("song"), &opts).unwrap();
        assert_eq!(files.len(), 3);
        assert_eq!(files[0].path, dir.join("song.wav"));
        assert_eq!(files[1].path, dir.join("song stems").join("01 T48.wav"));
        for f in &files {
            let r = hound::WavReader::open(&f.path).unwrap();
            assert_eq!(r.spec().bits_per_sample, 16);
            // 2 beats at 240 bpm = 0.5 s.
            assert_eq!(r.duration(), 24_000);
            assert!(
                (f.analysis.peak_db + 1.0).abs() < 0.2,
                "{}: {}",
                f.name,
                f.analysis.peak_db
            );
        }
        let silent = Project::default();
        let tail = BounceOptions {
            tail_seconds: 0.25,
            ..Default::default()
        };
        assert!(bounce(&silent, &dir.join("x"), &tail).is_ok());
        assert!(bounce(
            &silent,
            &dir.join("y"),
            &BounceOptions {
                to_beats: Some(0.0),
                ..Default::default()
            }
        )
        .is_err());
    }
}
