//! Normalizing many audio clips at once through their clip gain: each to the target, or all
//! together by one gain so their balance stays (the loudest reaches the target).

use super::slicing::clip_audio;
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{ClipContent, Command, Id};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "normalize_clips",
        description: "Normalize audio clips through their clip gain, in one undoable step: `clips` (ids or names) or every audio clip on `track`. `measure` peak (default), rms (dBFS) or lufs (EBU R128 integrated) of what each clip plays (fades, reverse and envelope included, its gain and normalize left out); `target_db` (default -1 for peak, -18 for rms and lufs). `together: true` moves every clip by one gain so the loudest reaches the target and their balance stays; otherwise each clip goes to the target on its own (matching levels, e.g. dialogue or samples from different sources). Answers each clip's level and new gain.",
        input_schema: || json!({ "type": "object", "properties": {
            "clips": { "type": "array", "items": { "type": ["integer", "string"] } },
            "track": { "type": ["integer", "string"] },
            "measure": { "type": "string", "enum": ["peak", "rms", "lufs"] },
            "target_db": { "type": "number", "maximum": 0 },
            "together": { "type": "boolean" },
        } }),
        call: normalize_clips,
    }]
}

fn normalize_clips(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let is_audio = |id: &Id| {
        matches!(
            p.clip(*id).map(|c| &c.content),
            Some(ClipContent::Audio { .. })
        )
    };
    let ids: Vec<Id> = if let Some(list) = a.get("clips").and_then(Value::as_array) {
        let ids = list
            .iter()
            .map(|v| resolve::clip(p, v))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(id) = ids.iter().find(|id| !is_audio(id)) {
            return Err(format!("clip {id} is not an audio clip"));
        }
        ids
    } else if args::has(a, "track") {
        let t = resolve::track_arg(p, a, "track")?;
        p.clips
            .iter()
            .filter(|c| c.track == t)
            .map(|c| c.id)
            .filter(|id| is_audio(id))
            .collect()
    } else {
        return Err("give `clips` or `track`".into());
    };
    if ids.is_empty() {
        return Err("no audio clips to normalize".into());
    }
    let measure = args::opt_str(a, "measure")?.unwrap_or("peak");
    let default_target = match measure {
        "peak" => -1.0,
        "rms" | "lufs" => -18.0,
        m => return Err(format!("`measure` is peak, rms or lufs, got {m:?}")),
    };
    let target = args::in_range(
        "target_db",
        args::f64_or(a, "target_db", default_target)?,
        -60.0,
        0.0,
    )?;
    let together = args::bool_or(a, "together", false)?;

    // Each clip's level as it plays at 0 dB clip gain, without its own normalize.
    let mut levels = Vec::with_capacity(ids.len());
    for id in &ids {
        let mut c = p.clip(*id).unwrap().clone();
        let ClipContent::Audio { gain_db, props, .. } = &mut c.content else {
            unreachable!()
        };
        let old_gain = *gain_db as f64;
        *gain_db = 0.0;
        props.normalize = false;
        let audio = clip_audio(ctx, &c)?;
        let level = match measure {
            "peak" => {
                let peak = audio
                    .left
                    .iter()
                    .chain(&audio.right)
                    .fold(0f32, |m, x| m.max(x.abs()));
                (peak > 1e-9).then(|| 20.0 * (peak as f64).log10())
            }
            "rms" => {
                let n = (2 * audio.len()).max(1) as f64;
                let sq: f64 = audio
                    .left
                    .iter()
                    .chain(&audio.right)
                    .map(|x| (*x as f64).powi(2))
                    .sum();
                let rms = (sq / n).sqrt();
                (rms > 1e-9).then(|| 20.0 * rms.log10())
            }
            _ => studio_engine::loudness::measure(&audio)
                .integrated
                .map(|l| l as f64),
        };
        levels.push((*id, old_gain, level));
    }
    let shift = if together {
        let loudest = levels
            .iter()
            .filter_map(|(_, g, l)| l.map(|l| l + g))
            .fold(f64::MIN, f64::max);
        if loudest == f64::MIN {
            return Err(
                "the clips are silent (or too short to measure): nothing to normalize".into(),
            );
        }
        Some(target - loudest)
    } else {
        None
    };
    let mut plan = Plan::new(ctx);
    let mut out = Vec::new();
    for (id, old, level) in levels {
        let new = match (shift, level) {
            (Some(s), _) => old + s,
            (None, Some(l)) => target - l,
            // Silent or unmeasurable on its own: left as it is.
            (None, None) => old,
        };
        let new = new.clamp(-144.0, 24.0);
        if (new - old).abs() > 1e-6 {
            plan.push(Command::SetAudioClip {
                clip: id,
                offset_seconds: None,
                gain_db: Some(new as f32),
                fade_in_beats: None,
                fade_out_beats: None,
            })?;
        }
        let r = |x: f64| (x * 100.0).round() / 100.0;
        out.push(json!({ "clip": id, "level_db": level.map(r), "gain_db": r(new) }));
    }
    plan.commit(ctx)?;
    Ok(reply(
        ctx,
        json!({ "measure": measure, "target_db": target, "clips": out }),
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_engine::Stereo;

    fn sine_file(s: &Studio, name: &str, amp: f32) {
        let dir = s.data_dir.join("projects");
        std::fs::create_dir_all(&dir).unwrap();
        let x: Vec<f32> = (0..96_000)
            .map(|i| amp * (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin())
            .collect();
        studio_engine::wav::write(
            &dir.join(name),
            &Stereo {
                sample_rate: 48_000,
                left: x.clone(),
                right: x,
            },
        )
        .unwrap();
    }

    fn setup() -> (Studio, u64, u64) {
        let mut s = Studio::new();
        // -6 dBFS and -26 dBFS peaks.
        sine_file(&s, "loud.wav", 0.5);
        sine_file(&s, "quiet.wav", 0.05);
        s.ok("create_track", json!({ "name": "Dx", "kind": "audio" }));
        let id = |v: serde_json::Value| {
            v["clip"]
                .as_u64()
                .or_else(|| v["clips"][0].as_u64())
                .unwrap()
        };
        let a = id(s.ok(
            "add_clip",
            json!({ "track": "Dx", "start": 0, "length": 4, "source": "loud.wav" }),
        ));
        let b = id(s.ok(
            "add_clip",
            json!({ "track": "Dx", "start": 4, "length": 4, "source": "quiet.wav" }),
        ));
        (s, a, b)
    }

    fn gain(s: &Studio, c: u64) -> f32 {
        match &s.project().clip(c).unwrap().content {
            studio_core::ClipContent::Audio { gain_db, .. } => *gain_db,
            _ => panic!(),
        }
    }

    #[test]
    fn each_to_the_target_or_together_keeping_the_balance() {
        let (mut s, a, b) = setup();
        s.ok("normalize_clips", json!({ "track": "Dx" }));
        // Peak to -1: +5 dB and +25 dB.
        assert!((gain(&s, a) - 5.0).abs() < 0.1, "{}", gain(&s, a));
        assert_eq!(gain(&s, b), 24.0, "+25 dB, clamped at +24");
        s.ok("undo", json!({}));
        s.ok(
            "normalize_clips",
            json!({ "clips": [a, b], "together": true, "target_db": -3 }),
        );
        // One shift of +3 dB for both: the 20 dB between them stays.
        assert!((gain(&s, a) - 3.0).abs() < 0.1);
        assert!((gain(&s, b) - 3.0).abs() < 0.1);
        s.ok("undo", json!({}));
        let v = s.ok(
            "normalize_clips",
            json!({ "clips": [a], "measure": "rms", "target_db": -20 }),
        );
        // A 0.5 sine is -9 dBFS RMS: -11 dB.
        assert!((gain(&s, a) + 11.0).abs() < 0.1, "{v}");
        assert!(s.call("normalize_clips", json!({})).is_err());
    }
}
