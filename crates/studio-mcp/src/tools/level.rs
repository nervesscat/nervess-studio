//! Clip gain riding: `level_clip` draws an audio clip's gain envelope so its level stays near a
//! target, the way a vocal rider or a careful engineer rides clip gain before compression.

use super::slicing::{audio_clip, clip_audio, RATE};
use crate::plan::{reply, Plan};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{ClipContent, Command, GainPoint};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "level_clip",
        description: "Ride an audio clip's gain: measure its RMS level in `window_ms` windows (default 400) and draw a gain envelope that brings each window toward `target_db` (dBFS RMS, default -20), boosting at most `max_boost_db` (default 6) and cutting at most `max_cut_db` (default 12). Windows quieter than `gate_db` (default -50) are left alone, so silence and breaths are not pulled up. Replaces the clip's gain envelope (the old one is not measured); one undoable step. Good for evening out a vocal or a dynamic part before compression. Answers the points drawn and the level range before and after.",
        input_schema: || json!({ "type": "object", "properties": {
            "clip": { "type": ["integer", "string"], "description": "Audio clip id or name" },
            "target_db": { "type": "number", "maximum": 0 },
            "window_ms": { "type": "number", "minimum": 50, "maximum": 5000 },
            "max_boost_db": { "type": "number", "minimum": 0, "maximum": 24 },
            "max_cut_db": { "type": "number", "minimum": 0, "maximum": 48 },
            "gate_db": { "type": "number", "maximum": 0 },
        }, "required": ["clip"] }),
        call: level_clip,
    }]
}

fn level_clip(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mut clip = audio_clip(ctx.session.project(), a)?;
    let target = args::in_range(
        "target_db",
        args::f64_or(a, "target_db", -20.0)?,
        -60.0,
        0.0,
    )?;
    let window = args::in_range(
        "window_ms",
        args::f64_or(a, "window_ms", 400.0)?,
        50.0,
        5000.0,
    )? / 1000.0;
    let boost = args::in_range(
        "max_boost_db",
        args::f64_or(a, "max_boost_db", 6.0)?,
        0.0,
        24.0,
    )?;
    let cut = args::in_range(
        "max_cut_db",
        args::f64_or(a, "max_cut_db", 12.0)?,
        0.0,
        48.0,
    )?;
    let gate = args::in_range("gate_db", args::f64_or(a, "gate_db", -50.0)?, -144.0, 0.0)?;
    let ClipContent::Audio {
        offset_seconds,
        props,
        ..
    } = &mut clip.content
    else {
        unreachable!()
    };
    let offset = *offset_seconds;
    // Measured without the envelope it replaces.
    props.gain_envelope.clear();
    let audio = clip_audio(ctx, &clip)?;
    let n = ((window * RATE as f64) as usize).max(1);
    let hop = (n / 2).max(1);
    let mut points: Vec<GainPoint> = Vec::new();
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    let (mut lo2, mut hi2) = (f64::MAX, f64::MIN);
    let mut start = 0;
    while start < audio.len() {
        let end = (start + n).min(audio.len());
        let sq: f64 = (start..end)
            .map(|i| {
                let (l, r) = (audio.left[i] as f64, audio.right[i] as f64);
                0.5 * (l * l + r * r)
            })
            .sum();
        let rms = (sq / (end - start) as f64).sqrt();
        let db = if rms > 1e-9 {
            20.0 * rms.log10()
        } else {
            -200.0
        };
        let centre = (start + end) as f64 / 2.0 / RATE as f64;
        if db > gate {
            let g = (target - db).clamp(-cut, boost);
            lo = lo.min(db);
            hi = hi.max(db);
            lo2 = lo2.min(db + g);
            hi2 = hi2.max(db + g);
            // Only where the gain moves: a steady part needs no points.
            let moved = points.last().is_none_or(|p| (p.db as f64 - g).abs() >= 0.5);
            if moved {
                points.push(GainPoint {
                    seconds: offset + centre,
                    db: g as f32,
                });
            }
        }
        if end == audio.len() {
            break;
        }
        start += hop;
    }
    if points.is_empty() {
        return Err(
            "the clip is below the gate throughout: nothing to level (lower `gate_db`)".into(),
        );
    }
    let count = points.len();
    let mut plan = Plan::new(ctx);
    plan.push(Command::SetClipGainEnvelope {
        clip: clip.id,
        points,
    })?;
    plan.commit(ctx)?;
    let r = |x: f64| (x * 10.0).round() / 10.0;
    Ok(reply(
        ctx,
        json!({
            "clip": clip.id,
            "points": count,
            "level_db_before": [r(lo), r(hi)],
            "level_db_after": [r(lo2), r(hi2)],
        }),
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::ClipContent;
    use studio_engine::Stereo;

    #[test]
    fn evens_out_a_loud_and_a_quiet_part() {
        let mut s = Studio::new();
        let dir = s.data_dir.join("projects");
        std::fs::create_dir_all(&dir).unwrap();
        // A sine at 0.4 for a second, then at 0.04 (20 dB down) for a second.
        let x: Vec<f32> = (0..96_000)
            .map(|i| {
                let amp = if i < 48_000 { 0.4 } else { 0.04 };
                amp * (i as f32 * 300.0 * std::f32::consts::TAU / 48_000.0).sin()
            })
            .collect();
        studio_engine::wav::write(
            &dir.join("vox.wav"),
            &Stereo {
                sample_rate: 48_000,
                left: x.clone(),
                right: x,
            },
        )
        .unwrap();
        s.ok("create_track", json!({ "name": "Vox", "kind": "audio" }));
        let v = s.ok(
            "add_clip",
            json!({ "track": "Vox", "start": 0, "length": 4, "source": "vox.wav" }),
        );
        let c = v["clip"]
            .as_u64()
            .or_else(|| v["clips"][0].as_u64())
            .unwrap();
        let v = s.ok(
            "level_clip",
            json!({ "clip": c, "target_db": -20, "max_boost_db": 12 }),
        );
        // Before: about -11 and -31 dBFS RMS; after: both within a few dB of -20.
        let before = v["level_db_before"].as_array().unwrap();
        assert!((before[1].as_f64().unwrap() + 11.0).abs() < 1.0, "{v}");
        let after = v["level_db_after"].as_array().unwrap();
        assert!(
            after[1].as_f64().unwrap() - after[0].as_f64().unwrap() < 9.0,
            "{v}"
        );
        let ClipContent::Audio { props, .. } = &s.project().clip(c).unwrap().content else {
            panic!()
        };
        let first = props.gain_envelope.first().unwrap();
        let last = props.gain_envelope.last().unwrap();
        assert!(
            (first.db + 9.0).abs() < 1.0,
            "the loud part comes down 9 dB: {first:?}"
        );
        assert!(
            (last.db - 11.0).abs() < 1.0,
            "the quiet part comes up 11 dB: {last:?}"
        );
        s.ok("undo", json!({}));
        let ClipContent::Audio { props, .. } = &s.project().clip(c).unwrap().content else {
            panic!()
        };
        assert!(props.gain_envelope.is_empty());
    }
}
