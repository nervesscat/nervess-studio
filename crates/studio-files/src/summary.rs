//! A project at a glance, for lists of files (recent projects, backups, templates): name, tempo,
//! length, what it holds, and a tiny thumbnail of the arrangement.

use crate::project;
use serde::{Deserialize, Serialize};
use std::path::Path;
use studio_core::Project;

/// At most this many tracks are drawn in a thumbnail.
pub const THUMB_TRACKS: usize = 16;
/// At most this many clips per track are drawn.
pub const THUMB_CLIPS: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub name: String,
    pub tempo_bpm: f64,
    pub time_signature: (u8, u8),
    pub tracks: usize,
    pub clips: usize,
    /// The end of the last clip.
    pub length_beats: f64,
    /// The same, in seconds through the tempo map.
    pub duration_secs: f64,
    /// One row per track (the first [`THUMB_TRACKS`]), top to bottom.
    pub thumbnail: Vec<ThumbRow>,
}

/// A track in a thumbnail: its colour and where its clips are, as `[start, end]` fractions of
/// the arrangement's length.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThumbRow {
    pub color: String,
    pub clips: Vec<[f32; 2]>,
}

pub fn summarize(p: &Project) -> Summary {
    let length = p.length_beats();
    let thumbnail = p
        .tracks
        .iter()
        .take(THUMB_TRACKS)
        .map(|t| ThumbRow {
            color: t.color.clone(),
            clips: p
                .clips
                .iter()
                .filter(|c| c.track == t.id && length > 0.0)
                .take(THUMB_CLIPS)
                .map(|c| {
                    [
                        (c.start / length).clamp(0.0, 1.0) as f32,
                        ((c.start + c.length) / length).clamp(0.0, 1.0) as f32,
                    ]
                })
                .collect(),
        })
        .collect();
    Summary {
        name: p.name.clone(),
        tempo_bpm: p.tempo_bpm,
        time_signature: p.time_signature,
        tracks: p.tracks.len(),
        clips: p.clips.len(),
        length_beats: length,
        duration_secs: p.beats_to_seconds(length),
        thumbnail,
    }
}

/// The summary of the project file at `path`, or `None` when it cannot be read.
pub fn summarize_file(path: &Path) -> Option<Summary> {
    project::open(path).ok().map(|p| summarize(&p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{apply, Command, TrackKind};

    #[test]
    fn a_summary_says_how_long_and_draws_where_the_clips_are() {
        let mut p = Project {
            tempo_bpm: 120.0,
            ..Project::default()
        };
        let t = apply(
            &mut p,
            &Command::AddTrack {
                name: "Bass".into(),
                kind: TrackKind::Instrument,
                color: Some("#ff0000".into()),
                index: None,
            },
        )
        .unwrap()
        .created[0];
        for start in [0.0, 8.0] {
            apply(
                &mut p,
                &Command::AddMidiClip {
                    track: t,
                    start,
                    length: 8.0,
                    name: None,
                },
            )
            .unwrap();
        }
        let s = summarize(&p);
        assert_eq!((s.tracks, s.clips), (1, 2));
        assert_eq!(s.length_beats, 16.0);
        assert!((s.duration_secs - 8.0).abs() < 1e-9, "{}", s.duration_secs);
        assert_eq!(s.thumbnail.len(), 1);
        assert_eq!(s.thumbnail[0].color, "#ff0000");
        assert_eq!(s.thumbnail[0].clips, vec![[0.0, 0.5], [0.5, 1.0]]);

        let empty = summarize(&Project::default());
        assert_eq!(empty.duration_secs, 0.0);
    }
}
