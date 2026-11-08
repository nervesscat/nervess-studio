//! Audio quantize: find the transients (attacks) of an audio clip's sample and pin each to the
//! nearest line of a grid with warp markers, so a loosely played part lands on the beat. The
//! transients are the engine's (`studio_engine::transients`, the detector slicing uses); within
//! one grid cell only the strongest is kept, so two hits never fight over a line.

use super::warp::{audio_clip, audio_of, describe};
use crate::plan::{reply, Plan};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use std::path::Path;
use studio_core::{warp::snap_clip_beat, Command};
use studio_engine::transients::{detect, Settings};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "quantize_audio",
        description: "Quantize an audio clip: find its transients (drum hits, plucks, note attacks) and pin each to the nearest line of the `grid` (beats of the arrangement, default 0.25 = sixteenths) with a warp marker, in one undoable step; the audio between is stretched to fit. `strength` 0..1 (default 1) moves each hit that part of the way, like MIDI quantize. `sensitivity` 0..1 (default 0.5) finds more (higher) or fewer (lower) transients. The clip's existing markers are replaced, and warp is turned on (give the sample's `original_bpm` first with warp_clip if the clip's speed is off). Answers the transients found and the clip's warp as get_warp does. Example: {\"clip\": \"Break\", \"grid\": 0.5}.",
        input_schema: || json!({ "type": "object", "properties": {
            "clip": { "type": ["integer", "string"], "description": "Audio clip id or name" },
            "grid": { "type": "number", "description": "Grid in beats, default 0.25" },
            "strength": { "type": "number", "description": "0..1, default 1" },
            "sensitivity": { "type": "number", "description": "0..1, default 0.5" },
        }, "required": ["clip"] }),
        call: quantize_audio,
    }]
}

/// A transient in the clip's sample: seconds in, and how clearly it stands out.
struct Hit {
    seconds: f64,
    strength: f32,
}

fn quantize_audio(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let clip = audio_clip(p, a)?;
    let grid = args::f64_or(a, "grid", 0.25)?;
    if !(grid.is_finite() && grid > 0.0) {
        return Err("`grid` is in beats, above 0".into());
    }
    let strength = args::in_range("strength", args::f64_or(a, "strength", 1.0)?, 0.0, 1.0)?;
    let sensitivity = args::in_range(
        "sensitivity",
        args::f64_or(a, "sensitivity", 0.5)?,
        0.0,
        1.0,
    )?;
    let (start, source, offset, warp) = audio_of(p, clip);
    let length = p.clip(clip).map_or(0.0, |c| c.length);
    let path = Path::new(source.trim());
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        ctx.data_dir.join(path)
    };
    let audio = studio_engine::wav::read(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    // The map the clip plays with now (as if warped, without its markers: they are replaced).
    let mut plain = warp.clone();
    plain.markers.clear();
    plain.original_bpm = plain.original_bpm.or(Some(p.tempo_at(start)));
    // (With markers, the offset already follows them: it is what plays at the clip's start.)
    let map = plain.map(offset, p.tempo_bpm);
    let (from, to) = (map.seconds_at(0.0), map.seconds_at(length));
    // The strongest transient in each grid cell of the clip.
    let mut chosen: Vec<(Hit, f64, f64)> = Vec::new();
    let rate = audio.sample_rate.max(1) as f64;
    let settings = Settings {
        sensitivity: sensitivity as f32,
        ..Settings::default()
    };
    for t in detect(
        &studio_engine::clip_audio::mono(&audio),
        audio.sample_rate,
        settings,
    ) {
        let seconds = t.frame as f64 / rate;
        if seconds < from || seconds >= to {
            continue;
        }
        let beat = map.beat_at(seconds);
        let target = snap_clip_beat(beat, start, grid);
        match chosen.last_mut() {
            Some(last) if (last.2 - target).abs() < 1e-9 => {
                if t.strength > last.0.strength {
                    *last = (
                        Hit {
                            seconds,
                            strength: t.strength,
                        },
                        beat,
                        target,
                    );
                }
            }
            _ => chosen.push((
                Hit {
                    seconds,
                    strength: t.strength,
                },
                beat,
                target,
            )),
        }
    }
    let mut plan = Plan::new(ctx);
    if !warp.enabled || warp.original_bpm.is_none() {
        plan.push(Command::SetAudioWarp {
            clip,
            enabled: Some(true),
            original_bpm: plain.original_bpm,
            mode: None,
        })?;
    }
    let old: Vec<_> = warp.markers.iter().map(|m| m.id).collect();
    for marker in old {
        plan.push(Command::RemoveWarpMarker { clip, marker })?;
    }
    let mut found = Vec::new();
    // (sample seconds, beat) of every marker, in sample order.
    let mut pins: Vec<(f64, f64)> = Vec::new();
    for (t, beat, target) in &chosen {
        let to_beat = beat + strength * (target - beat);
        pins.push((t.seconds, to_beat));
        found.push(json!({
            "sample_seconds": (t.seconds * 1000.0).round() / 1000.0,
            "from_beat": (beat * 1000.0).round() / 1000.0,
            "to_beat": (to_beat * 1000.0).round() / 1000.0,
        }));
    }
    // The clip's edges stay where they play (unless a hit is pinned there), so the stretch of
    // the first and last hits does not run on and drag the clip's start and end along.
    let sample_end = audio.seconds();
    let near =
        |pins: &[(f64, f64)], beat: f64| pins.iter().any(|&(_, b)| (b - beat).abs() < grid / 2.0);
    if from >= 0.0 && !near(&pins, 0.0) {
        pins.insert(0, (from, 0.0));
    }
    if to <= sample_end && !near(&pins, length) {
        pins.push((to, length));
    }
    for (sample_seconds, beat) in pins {
        plan.push(Command::AddWarpMarker {
            clip,
            sample_seconds,
            beat: Some(beat),
            snap: None,
        })?;
    }
    plan.commit(ctx)?;
    let mut out = describe(ctx.session.project(), clip);
    out["transients"] = json!(found);
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Studio;
    use studio_core::{Actor, ClipContent, Source, TrackKind};
    use studio_engine::Stereo;

    const SR: u32 = 48_000;

    /// Short noise bursts at these seconds, over `len` seconds.
    fn hits(at: &[f64], len: f64) -> Stereo {
        let mut left = vec![0.0f32; (len * SR as f64) as usize];
        let mut seed = 1u32;
        for &t in at {
            let s = (t * SR as f64) as usize;
            for (k, x) in left[s..].iter_mut().take(2400).enumerate() {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
                *x = noise * 0.8 * (-(k as f32) / 400.0).exp();
            }
        }
        Stereo {
            sample_rate: SR,
            right: left.clone(),
            left,
        }
    }

    #[test]
    fn quantizes_late_and_early_hits_onto_the_grid_in_one_step() {
        let mut s = Studio::new();
        std::fs::create_dir_all(&s.data_dir).unwrap();
        // At 120 bpm (the project's), eighths are 0.25 s: hits played a little off.
        let at = [0.0, 0.27, 0.48, 0.77, 1.0];
        studio_engine::wav::write(&s.data_dir.join("loose.wav"), &hits(&at, 1.5)).unwrap();
        let me = Actor::human();
        let t = s
            .session
            .execute(
                &me,
                Source::Ui,
                Command::AddTrack {
                    name: "Perc".into(),
                    kind: TrackKind::Audio,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        let c = s
            .session
            .execute(
                &me,
                Source::Ui,
                Command::AddAudioClip {
                    track: t,
                    start: 0.0,
                    length: 3.0,
                    source: "loose.wav".into(),
                    name: None,
                },
            )
            .unwrap()
            .created[0];
        let v = s.ok("quantize_audio", json!({ "clip": c, "grid": 0.5 }));
        assert_eq!(v["warp"], true);
        assert_eq!(v["transients"].as_array().unwrap().len(), 5, "{v}");
        // The five hits on the grid; the clip's end (beat 3, 1.5 s, inside the sample) pinned.
        let markers = v["markers"].as_array().unwrap();
        let beats: Vec<f64> = markers
            .iter()
            .map(|m| m["beat"].as_f64().unwrap())
            .collect();
        assert_eq!(beats, [0.0, 0.5, 1.0, 1.5, 2.0, 3.0], "{v}");
        // The clip still starts on the first hit.
        assert!(v["offset_seconds"].as_f64().unwrap() < 0.01, "{v}");
        // Half strength: half way there.
        let v = s.ok(
            "quantize_audio",
            json!({ "clip": c, "grid": 0.5, "strength": 0.5 }),
        );
        let from = v["transients"][1]["from_beat"].as_f64().unwrap();
        let to = v["transients"][1]["to_beat"].as_f64().unwrap();
        assert!((to - (from + 0.5) / 2.0).abs() < 1e-3, "{from} -> {to}");
        // One undo step takes the whole quantize back.
        s.ok("undo", json!({}));
        let ClipContent::Audio { warp, .. } = &s.project().clip(c).unwrap().content else {
            panic!()
        };
        assert_eq!(warp.markers.len(), 6);
        std::fs::remove_dir_all(&s.data_dir).ok();
    }
}
