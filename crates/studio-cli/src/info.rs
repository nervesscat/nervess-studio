//! The parts of `nervess info` about the song's shape: its sections with bars and times, and
//! counts of what it holds.

use serde_json::{json, Value};
use studio_core::{ClipContent, Project};

/// Beats in one bar of the project's time signature.
pub fn beats_per_bar(p: &Project) -> f64 {
    let (n, d) = p.time_signature;
    n.max(1) as f64 * 4.0 / d.max(1) as f64
}

/// `m:ss.s` for seconds.
pub fn clock(seconds: f64) -> String {
    let m = (seconds / 60.0).floor();
    format!("{}:{:04.1}", m as u64, seconds - m * 60.0)
}

pub fn sections(p: &Project) -> Vec<Value> {
    let bar = beats_per_bar(p);
    crate::render::sections(p)
        .into_iter()
        .map(|(name, from, to)| {
            let (a, b) = (p.beats_to_seconds(from), p.beats_to_seconds(to));
            json!({
                "name": name,
                "from_beats": from,
                "to_beats": to,
                "start_bar": (from / bar).floor() as u64 + 1,
                "bars": ((to - from) / bar * 100.0).round() / 100.0,
                "start": clock(a),
                "seconds": ((b - a) * 100.0).round() / 100.0,
            })
        })
        .collect()
}

pub fn totals(p: &Project) -> Value {
    let notes: usize = p
        .clips
        .iter()
        .map(|c| match &c.content {
            ClipContent::Midi { notes } => notes.len(),
            _ => 0,
        })
        .sum();
    let audio = p
        .clips
        .iter()
        .filter(|c| matches!(c.content, ClipContent::Audio { .. }))
        .count();
    let devices = p.master.effects.len()
        + p.tracks
            .iter()
            .map(|t| t.bus.effects.len() + t.instrument.is_some() as usize)
            .sum::<usize>();
    json!({
        "tracks": p.tracks.len(),
        "clips": p.clips.len(),
        "audio_clips": audio,
        "notes": notes,
        "devices": devices,
        "bars": ((p.length_beats() / beats_per_bar(p)) * 100.0).round() / 100.0,
    })
}

pub fn sections_markdown(p: &Project) -> String {
    let rows = sections(p);
    if rows.is_empty() {
        return String::new();
    }
    let mut s =
        String::from("\n| Section | Bar | Bars | Start | Seconds |\n|---|---|---|---|---|\n");
    for r in rows {
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            r["name"].as_str().unwrap_or(""),
            r["start_bar"],
            r["bars"],
            r["start"].as_str().unwrap_or(""),
            r["seconds"]
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{apply, Command};

    #[test]
    fn sections_in_bars_and_time() {
        let mut p = Project::default();
        for c in [
            Command::AddMarker {
                beat: 0.0,
                name: Some("Intro".into()),
                color: None,
            },
            Command::AddMarker {
                beat: 16.0,
                name: Some("Verse".into()),
                color: None,
            },
        ] {
            apply(&mut p, &c).unwrap();
        }
        // No clips: the last section has no length, so only the intro counts.
        let s = sections(&p);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0]["bars"], 4.0);
        assert_eq!(s[0]["start"], "0:00.0");
        assert_eq!(s[0]["seconds"], 8.0);
        assert_eq!(clock(75.25), "1:15.2");
    }
}
