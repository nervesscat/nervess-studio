//! Bounce in place: render some tracks over a span to a WAV under `<data>/samples/bounces` and
//! build the [`Command::BounceToTrack`] that puts it on a new audio track. The caller executes
//! the command (as whoever asked), so the edit is one undo step; the file stays on disk.

use crate::{io_err, Error, Result};
use std::path::{Path, PathBuf};
use studio_core::{Beats, Command, Id, Project};
use studio_engine::analysis::analyze;

/// The sample rate bounces are rendered at.
pub const SAMPLE_RATE: u32 = 48_000;

/// What to bounce.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub tracks: Vec<Id>,
    pub from_beats: Beats,
    pub to_beats: Beats,
    /// Release tail after `to_beats`, 0..60 seconds; the clip covers it.
    pub tail_seconds: f64,
    pub mute_sources: bool,
    pub name: Option<String>,
}

/// A rendered bounce, ready to execute.
#[derive(Debug, Clone)]
pub struct Bounced {
    /// The WAV written (absolute).
    pub path: PathBuf,
    pub seconds: f64,
    pub peak_db: f32,
    pub command: Command,
}

/// Renders `req` from `project` (audio clips resolve in `sample_dir`) to a new WAV in
/// `<data_dir>/samples/bounces` and answers the command that places it. Fails on unknown or no
/// tracks, a span that is not `0 <= from < to`, and a file that cannot be written.
pub fn bounce_in_place(
    project: &Project,
    req: &Request,
    data_dir: &Path,
    sample_dir: Option<PathBuf>,
) -> Result<Bounced> {
    let dir = std::path::absolute(data_dir)
        .unwrap_or_else(|_| data_dir.to_path_buf())
        .join("samples")
        .join("bounces");
    let invalid = |reason: String| Error::Invalid {
        path: dir.clone(),
        reason,
    };
    if req.tracks.is_empty() {
        return Err(invalid("no tracks to bounce".into()));
    }
    if let Some(t) = req.tracks.iter().find(|t| project.track(**t).is_none()) {
        return Err(invalid(format!("no track {t}")));
    }
    let (from, to) = (req.from_beats, req.to_beats);
    if !(from.is_finite() && to.is_finite() && from >= 0.0 && to > from) {
        return Err(invalid(format!(
            "the span must run forward from 0 or later (from {from} to {to})"
        )));
    }
    let tail = if req.tail_seconds.is_finite() {
        req.tail_seconds
            .clamp(0.0, studio_engine::MAX_BOUNCE_TAIL_SECONDS)
    } else {
        0.0
    };
    let mut syncer = studio_engine::Syncer::new(SAMPLE_RATE as f32);
    syncer.samples().set_base_dir(sample_dir);
    let audio =
        studio_engine::render_bounce(&mut syncer, project, &req.tracks, from, to - from, tail)
            .ok_or_else(|| invalid("nothing to bounce".into()))?;
    let length = project.seconds_to_beats(project.beats_to_seconds(to) + tail) - from;

    std::fs::create_dir_all(&dir).map_err(io_err(&dir))?;
    let stem = match req.tracks.as_slice() {
        [one] => project
            .track(*one)
            .map_or("bounce".into(), |t| t.name.clone()),
        _ => "bounce".into(),
    };
    let stem = format!("{}-{}", crate::project::file_stem(&stem), millis());
    let mut path = dir.join(format!("{stem}.wav"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}-{n}.wav"));
        n += 1;
    }
    studio_engine::wav::write(&path, &audio).map_err(|e| Error::Invalid {
        path: path.clone(),
        reason: e.to_string(),
    })?;
    let a = analyze(&audio);
    Ok(Bounced {
        command: Command::BounceToTrack {
            tracks: req.tracks.clone(),
            start: from,
            length,
            source: path.to_string_lossy().into_owned(),
            name: req.name.clone(),
            mute_sources: req.mute_sources,
        },
        path,
        seconds: a.seconds,
        peak_db: a.peak_db,
    })
}

fn millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, NoteSpec, Session, Source, TrackKind};

    #[test]
    fn writes_the_span_and_builds_a_command_that_plays_it() {
        let dir = std::env::temp_dir().join(format!("bip-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let me = Actor::human();
        let mut s = Session::new(Project::default());
        let mut run = |c: Command| s.execute(&me, Source::Ui, c).unwrap().created;
        let t = run(Command::AddTrack {
            name: "Lead".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        })[0];
        run(Command::SetInstrument {
            track: t,
            kind: "synth.basic".into(),
            name: None,
        });
        let c = run(Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 2.0,
            name: None,
        })[0];
        run(Command::AddNotes {
            clip: c,
            notes: vec![NoteSpec {
                pitch: 64,
                start: 0.0,
                length: 1.0,
                velocity: 0.9,
            }],
        });
        let req = Request {
            tracks: vec![t],
            from_beats: 0.0,
            to_beats: 1.0,
            tail_seconds: 0.25,
            mute_sources: true,
            name: None,
        };
        let b = bounce_in_place(s.project(), &req, &dir, None).unwrap();
        // 120 bpm: a beat is half a second, plus the tail; the clip covers both.
        assert!((b.seconds - 0.75).abs() < 1e-3, "{}", b.seconds);
        assert!(b.peak_db > -30.0);
        assert!(b
            .path
            .starts_with(std::path::absolute(&dir).unwrap().join("samples/bounces")));
        let Command::BounceToTrack { length, .. } = &b.command else {
            panic!("{:?}", b.command);
        };
        assert!((length - 1.5).abs() < 1e-9, "{length}");
        assert_eq!(studio_engine::wav::read(&b.path).unwrap().len(), 36_000);
        // A second bounce of the same never overwrites the first.
        let again = bounce_in_place(s.project(), &req, &dir, None).unwrap();
        assert_ne!(again.path, b.path);

        for bad in [
            Request {
                tracks: vec![],
                ..req.clone()
            },
            Request {
                tracks: vec![999],
                ..req.clone()
            },
            Request {
                to_beats: 0.0,
                ..req.clone()
            },
            Request {
                from_beats: -1.0,
                ..req.clone()
            },
        ] {
            assert!(
                bounce_in_place(s.project(), &bad, &dir, None).is_err(),
                "{bad:?}"
            );
        }
        std::fs::remove_dir_all(dir).ok();
    }
}
