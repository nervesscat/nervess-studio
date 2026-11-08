//! `nervess analyze song.nervess --tracks`: each track rendered alone (through its groups and
//! the master, as a stem is) and measured against the whole mix.

use serde::Serialize;
use std::path::Path;
use studio_core::{Id, Project, TrackKind};
use studio_engine::analysis::{self, round1};

#[derive(Debug, Serialize)]
pub struct TrackLevels {
    pub track: Id,
    pub name: String,
    pub loudness_lufs: Option<f32>,
    pub peak_db: f32,
    /// Against the mix's loudness (LU): how much of the mix this track is.
    pub relative_lu: Option<f32>,
    pub dominant_bands: Vec<&'static str>,
}

pub fn measure(
    p: &Project,
    base: Option<&Path>,
    rate: u32,
    seconds: f64,
    mix_lufs: Option<f32>,
) -> Vec<TrackLevels> {
    p.tracks
        .iter()
        .filter(|t| !t.mute && !matches!(t.kind, TrackKind::Group))
        .map(|track| {
            let mut keep = vec![track.id];
            let mut g = track.group;
            while let Some(gid) = g {
                keep.push(gid);
                g = p.tracks.iter().find(|t| t.id == gid).and_then(|t| t.group);
            }
            let mut solo = p.clone();
            for t in &mut solo.tracks {
                t.solo = false;
                // Returns stay on, so a track's sends are heard as in the mix.
                t.mute = !(keep.contains(&t.id) || t.kind == TrackKind::Return);
            }
            let audio = crate::render::render_audio(&solo, base, rate, 0.0, seconds);
            let a = analysis::analyze(&audio);
            let bands = analysis::spectrum_bands(&audio);
            TrackLevels {
                track: track.id,
                name: track.name.clone(),
                loudness_lufs: a.loudness_lufs,
                peak_db: round1(a.peak_db),
                relative_lu: a.loudness_lufs.zip(mix_lufs).map(|(l, m)| round1(l - m)),
                dominant_bands: analysis::dominant_bands(&bands, 6.0),
            }
        })
        .collect()
}

pub fn markdown(rows: &[TrackLevels]) -> String {
    let mut s = String::from(
        "\n## Tracks\n\n| Track | LUFS | vs mix | Peak | Sits in |\n|---|---|---|---|---|\n",
    );
    let opt = |v: Option<f32>| v.map_or("-".to_string(), |v| v.to_string());
    for r in rows {
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            r.name,
            opt(r.loudness_lufs),
            opt(r.relative_lu),
            r.peak_db,
            r.dominant_bands.join(", ")
        ));
    }
    s
}
