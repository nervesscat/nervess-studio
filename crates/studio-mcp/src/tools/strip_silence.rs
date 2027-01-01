//! Strip Silence: cut an audio clip into the parts that sound, removing the silence between
//! them, each kept part with short fades so its new edges do not click.

use super::slicing::{audio_clip, beat_at, clip_audio, RATE};
use crate::plan::{reply, Plan};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Beats, Command, Id};
use studio_engine::clip_audio::mono;
use studio_engine::silence::{sounding_regions, Settings};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "strip_silence",
        description: "Strip Silence on an audio clip, in one undoable step: the clip is cut into the parts that sound and the silence between them is removed. Below `threshold_db` (default -48 dBFS) for at least `min_silence_ms` (default 250) is silence; sounding parts shorter than `min_region_ms` (default 20) are dropped as clicks; `pre_pad_ms` (default 5) and `post_pad_ms` (default 50) are kept around each part so attacks and tails survive; each part gets `fade_ms` (default 5) fades. Good for cleaning up vocal, tom or guitar tracks. Answers the kept clips.",
        input_schema: || json!({ "type": "object", "properties": {
            "clip": { "type": ["integer", "string"], "description": "Audio clip id or name" },
            "threshold_db": { "type": "number", "maximum": 0 },
            "min_silence_ms": { "type": "number", "minimum": 1 },
            "min_region_ms": { "type": "number", "minimum": 0 },
            "pre_pad_ms": { "type": "number", "minimum": 0 },
            "post_pad_ms": { "type": "number", "minimum": 0 },
            "fade_ms": { "type": "number", "minimum": 0 },
        }, "required": ["clip"] }),
        call: strip_silence,
    }]
}

fn ms(a: &Value, key: &str, default: f64) -> Result<f64, String> {
    Ok(args::in_range(key, args::f64_or(a, key, default)?, 0.0, 60_000.0)? / 1000.0)
}

fn strip_silence(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let clip = audio_clip(ctx.session.project(), a)?;
    let settings = Settings {
        threshold_db: args::in_range(
            "threshold_db",
            args::f64_or(a, "threshold_db", -48.0)?,
            -144.0,
            0.0,
        )? as f32,
        min_silence_seconds: ms(a, "min_silence_ms", 250.0)?.max(0.001),
        min_region_seconds: ms(a, "min_region_ms", 20.0)?,
        pre_pad_seconds: ms(a, "pre_pad_ms", 5.0)?,
        post_pad_seconds: ms(a, "post_pad_ms", 50.0)?,
    };
    let fade = ms(a, "fade_ms", 5.0)?;
    let audio = clip_audio(ctx, &clip)?;
    let regions = sounding_regions(&mono(&audio), RATE, settings);
    if regions.is_empty() {
        return Err(
            "the clip is silent at that threshold: nothing would be left (lower `threshold_db`)"
                .into(),
        );
    }
    let whole = regions.len() == 1 && regions[0].start == 0 && regions[0].end >= audio.len();
    if whole {
        return Ok(
            json!({ "clips": [clip.id], "removed": 0, "note": "no silence long enough to strip" }),
        );
    }
    let p = ctx.session.project();
    let secs = |f: usize| f as f64 / RATE as f64;
    // Kept spans in song beats.
    let keep: Vec<(Beats, Beats)> = regions
        .iter()
        .map(|r| {
            (
                beat_at(p, &clip, secs(r.start)),
                beat_at(p, &clip, secs(r.end)),
            )
        })
        .collect();
    let end = clip.start + clip.length;
    // Where the clip's own fades reach to: what is kept of them stays.
    let (in_to, out_from) = match &clip.content {
        studio_core::ClipContent::Audio {
            fade_in_beats,
            fade_out_beats,
            ..
        } => (clip.start + fade_in_beats, end - fade_out_beats),
        _ => (clip.start, end),
    };
    let mut cuts: Vec<Beats> = keep
        .iter()
        .flat_map(|(a, b)| [*a, *b])
        .filter(|b| *b > clip.start + 1e-6 && *b < end - 1e-6)
        .collect();
    cuts.dedup_by(|x, y| (*x - *y).abs() < 1e-6);

    let mut plan = Plan::new(ctx);
    // Cut left to right; each piece is (id, start, end).
    let mut pieces: Vec<(Id, Beats, Beats)> = Vec::new();
    let mut current = clip.id;
    let mut from = clip.start;
    for at in cuts {
        let right = plan.create(Command::SplitClip { clip: current, at })?;
        pieces.push((current, from, at));
        current = right;
        from = at;
    }
    pieces.push((current, from, end));
    let mut kept = Vec::new();
    let mut removed = 0;
    for (id, a, b) in pieces {
        let mid = 0.5 * (a + b);
        if keep.iter().any(|(ka, kb)| mid > *ka && mid < *kb) {
            let p = plan.project();
            let beats = |t: Beats| p.seconds_to_beats(p.beats_to_seconds(t) + fade) - t;
            let fi = beats(a).min((b - a) / 2.0).max((in_to - a).min(b - a));
            let fo = beats(b).min((b - a) / 2.0).max((b - out_from).min(b - a));
            if fi > 0.0 || fo > 0.0 {
                plan.push(Command::SetAudioClip {
                    clip: id,
                    offset_seconds: None,
                    gain_db: None,
                    fade_in_beats: Some(fi),
                    fade_out_beats: Some(fo),
                })?;
            }
            kept.push(id);
        } else {
            plan.push(Command::RemoveClip { clip: id })?;
            removed += 1;
        }
    }
    plan.commit(ctx)?;
    Ok(reply(ctx, json!({ "clips": kept, "removed": removed })))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_engine::Stereo;

    #[test]
    fn strips_the_silence_between_phrases_in_one_step() {
        let mut s = Studio::new();
        let dir = s.data_dir.join("projects");
        std::fs::create_dir_all(&dir).unwrap();
        // Two phrases (0.2..0.6 s and 1.2..1.6 s) in 2 s of silence.
        let mut x = vec![0f32; 96_000];
        for (a, b) in [(9_600, 28_800), (57_600, 76_800)] {
            for n in a..b {
                x[n] = 0.4 * (n as f32 * 200.0 * std::f32::consts::TAU / 48_000.0).sin();
            }
        }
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
        let v = s.ok("strip_silence", json!({ "clip": c }));
        assert_eq!(v["clips"].as_array().unwrap().len(), 2, "{v}");
        let p = s.project();
        assert_eq!(p.clips.len(), 2);
        let mut spans: Vec<(f64, f64)> = p
            .clips
            .iter()
            .map(|c| (c.start, c.start + c.length))
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        // At 120 bpm: 0.195 s → 0.39 beats, 0.65 s → 1.3 beats.
        assert!(
            (spans[0].0 - 0.39).abs() < 0.02 && (spans[0].1 - 1.3).abs() < 0.02,
            "{spans:?}"
        );
        assert!((spans[1].0 - 2.39).abs() < 0.02, "{spans:?}");
        for c in &p.clips {
            let studio_core::ClipContent::Audio { fade_in_beats, .. } = &c.content else {
                panic!()
            };
            assert!(*fade_in_beats > 0.0);
        }
        s.ok("undo", json!({}));
        assert_eq!(s.project().clips.len(), 1);

        // The clip's own fades stay where they were: one of 1 beat still ends at beat 1.
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "set_audio_clip", "clip": c, "fade_in_beats": 1.0, "fade_out_beats": 1.5 }] }),
        );
        s.ok("strip_silence", json!({ "clip": c }));
        let p = s.project();
        for k in &p.clips {
            let studio_core::ClipContent::Audio {
                fade_in_beats: fi,
                fade_out_beats: fo,
                ..
            } = &k.content
            else {
                panic!()
            };
            if k.start < 1.0 {
                assert!((k.start + fi - 1.0).abs() < 1e-3, "{k:?}");
            } else {
                assert!((k.start + k.length - fo - 2.5).abs() < 1e-3, "{k:?}");
            }
        }
        s.ok("undo", json!({}));
        assert!(s
            .call("strip_silence", json!({ "clip": c, "threshold_db": 0 }))
            .is_err());
    }
}
