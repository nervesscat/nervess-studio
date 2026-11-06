//! Fades on many audio clips at once, and crossfades at edit points: the batch fade and
//! "create crossfade" of a professional DAW.

use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{AudioClipPropsChange, Beats, ClipContent, Command, FadeCurve, Id, Project};

const CURVE_ENUM: [&str; 5] = [
    "linear",
    "equal_power",
    "exponential",
    "logarithmic",
    "s_curve",
];

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "fade_clips",
            description: "Set fades on many audio clips at once, in one undoable step: `clips` (ids or names) or every audio clip on `track`. `fade_in` / `fade_out` in beats (each clamped to fit the clip), `curve` for both or `fade_in_curve` / `fade_out_curve` (linear, equal_power, exponential, logarithmic, s_curve). Left out stays as it is. Answers the clips changed.",
            input_schema: || json!({ "type": "object", "properties": {
                "clips": { "type": "array", "items": { "type": ["integer", "string"] } },
                "track": { "type": ["integer", "string"], "description": "Every audio clip on this track" },
                "fade_in": { "type": "number", "minimum": 0 },
                "fade_out": { "type": "number", "minimum": 0 },
                "curve": { "type": "string", "enum": CURVE_ENUM },
                "fade_in_curve": { "type": "string", "enum": CURVE_ENUM },
                "fade_out_curve": { "type": "string", "enum": CURVE_ENUM },
            } }),
            call: fade_clips,
        },
        Tool {
            name: "crossfade_clips",
            description: "Make a crossfade at the edit point between two audio clips on one track, in one undoable step: `clips` [left, right]. The left clip is lengthened and the right one starts earlier so they overlap by `length` beats (default 0.25) centred on the edit point (where the left ends, or the middle of an overlap they already have), and both fades span the overlap with `curve` (default equal_power; linear suits two parts of one take). The right clip cannot start before its file does, so the overlap may come out shorter. Answers the overlap made.",
            input_schema: || json!({ "type": "object", "properties": {
                "clips": { "type": "array", "items": { "type": ["integer", "string"] }, "minItems": 2, "maxItems": 2 },
                "length": { "type": "number", "minimum": 0.001, "description": "Overlap in beats" },
                "curve": { "type": "string", "enum": CURVE_ENUM },
            }, "required": ["clips"] }),
            call: crossfade_clips,
        },
    ]
}

fn curve(a: &Value, key: &str) -> Result<Option<FadeCurve>, String> {
    match args::opt_str(a, key)? {
        None => Ok(None),
        Some(s) => serde_json::from_value(json!(s)).map(Some).map_err(|_| {
            format!(
                "`{key}` must be one of {}, got {s:?}",
                CURVE_ENUM.join(", ")
            )
        }),
    }
}

fn clip_list(p: &Project, a: &Value) -> Result<Vec<Id>, String> {
    let list = a
        .get("clips")
        .and_then(Value::as_array)
        .ok_or("`clips` is a list of clip ids or names")?;
    list.iter().map(|v| resolve::clip(p, v)).collect()
}

fn is_audio(p: &Project, id: Id) -> bool {
    matches!(
        p.clip(id).map(|c| &c.content),
        Some(ClipContent::Audio { .. })
    )
}

fn fade_clips(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let ids: Vec<Id> = if args::has(a, "clips") {
        let ids = clip_list(p, a)?;
        if let Some(id) = ids.iter().find(|id| !is_audio(p, **id)) {
            return Err(format!("clip {id} is not an audio clip"));
        }
        ids
    } else if args::has(a, "track") {
        let t = resolve::track_arg(p, a, "track")?;
        p.clips
            .iter()
            .filter(|c| c.track == t && is_audio(p, c.id))
            .map(|c| c.id)
            .collect()
    } else {
        return Err("give `clips` or `track`".into());
    };
    if ids.is_empty() {
        return Err("no audio clips to fade".into());
    }
    let fi = args::opt_f64(a, "fade_in")?;
    let fo = args::opt_f64(a, "fade_out")?;
    let both = curve(a, "curve")?;
    let fic = curve(a, "fade_in_curve")?.or(both);
    let foc = curve(a, "fade_out_curve")?.or(both);
    if fi.is_none() && fo.is_none() && fic.is_none() && foc.is_none() {
        return Err("nothing to change: give fade_in, fade_out or a curve".into());
    }
    let mut plan = Plan::new(ctx);
    for id in &ids {
        let len = plan.project().clip(*id).map(|c| c.length).unwrap_or(0.0);
        let (fi, fo) = match (fi, fo) {
            (Some(i), Some(o)) if i + o > len => {
                // Both asked for and too long together: shared out in proportion.
                let k = len / (i + o);
                (Some(i * k), Some(o * k))
            }
            (i, o) => (i.map(|v| v.min(len)), o.map(|v| v.min(len))),
        };
        if fi.is_some() || fo.is_some() {
            plan.push(Command::SetAudioClip {
                clip: *id,
                offset_seconds: None,
                gain_db: None,
                fade_in_beats: fi,
                fade_out_beats: fo,
            })?;
        }
        if fic.is_some() || foc.is_some() {
            plan.push(Command::SetAudioClipProps {
                clip: *id,
                change: AudioClipPropsChange {
                    fade_in_curve: fic,
                    fade_out_curve: foc,
                    ..Default::default()
                },
            })?;
        }
    }
    plan.commit(ctx)?;
    Ok(reply(ctx, json!({ "clips": ids })))
}

fn crossfade_clips(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let ids = clip_list(p, a)?;
    let [x, y] = ids[..] else {
        return Err("`clips` is two clips: [left, right]".into());
    };
    if !(is_audio(p, x) && is_audio(p, y)) {
        return Err("both clips must be audio clips".into());
    }
    let (ca, cb) = (p.clip(x).unwrap().clone(), p.clip(y).unwrap().clone());
    if ca.track != cb.track {
        return Err("the clips must be on one track".into());
    }
    let (left, right) = if ca.start <= cb.start {
        (ca, cb)
    } else {
        (cb, ca)
    };
    let length = args::in_range("length", args::f64_or(a, "length", 0.25)?, 0.001, 64.0)?;
    let curve = curve(a, "curve")?.unwrap_or(FadeCurve::EqualPower);
    let left_end = left.start + left.length;
    // The edit point: where the left one ends, or the middle of an overlap they already have.
    let edit: Beats = if left_end > right.start {
        0.5 * (right.start + left_end.min(right.start + right.length))
    } else {
        left_end
    };
    if (right.start - left_end) > 1e-6 {
        return Err("the clips do not meet: move them together first (a crossfade needs them to touch or overlap)".into());
    }
    let half = 0.5 * length;
    let mut plan = Plan::new(ctx);
    // The left clip runs on past the edit point; the right one starts before it.
    let new_left_end = (edit + half).min(right.start + right.length);
    let new_right_start = (edit - half).max(left.start);
    if new_left_end > left_end {
        plan.push(Command::ResizeClip {
            clip: left.id,
            length: new_left_end - left.start,
        })?;
    }
    if new_right_start < right.start {
        plan.push(Command::TrimClipStart {
            clip: right.id,
            start: new_right_start,
        })?;
    }
    let (ls, le) = {
        let c = plan.project().clip(left.id).unwrap();
        (c.start, c.start + c.length)
    };
    let (rs, rl) = {
        let c = plan.project().clip(right.id).unwrap();
        (c.start, c.length)
    };
    let overlap = (le - rs).max(0.0);
    if overlap <= 1e-6 {
        return Err(
            "no room for a crossfade: the right clip already starts at its file's start".into(),
        );
    }
    plan.push(Command::SetAudioClip {
        clip: left.id,
        offset_seconds: None,
        gain_db: None,
        fade_in_beats: None,
        fade_out_beats: Some(overlap.min(le - ls)),
    })?;
    plan.push(Command::SetAudioClip {
        clip: right.id,
        offset_seconds: None,
        gain_db: None,
        fade_in_beats: Some(overlap.min(rl)),
        fade_out_beats: None,
    })?;
    for (id, change) in [
        (
            left.id,
            AudioClipPropsChange {
                fade_out_curve: Some(curve),
                ..Default::default()
            },
        ),
        (
            right.id,
            AudioClipPropsChange {
                fade_in_curve: Some(curve),
                ..Default::default()
            },
        ),
    ] {
        plan.push(Command::SetAudioClipProps { clip: id, change })?;
    }
    plan.commit(ctx)?;
    Ok(reply(
        ctx,
        json!({ "left": left.id, "right": right.id, "from": rs, "to": le, "overlap": overlap }),
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::{ClipContent, FadeCurve};

    fn setup() -> (Studio, u64, u64) {
        let mut s = Studio::new();
        s.ok("create_track", json!({ "name": "Gtr", "kind": "audio" }));
        let a = s.ok(
            "add_clip",
            json!({ "track": "Gtr", "start": 0, "length": 4, "source": "a.wav" }),
        );
        let b = s.ok(
            "add_clip",
            json!({ "track": "Gtr", "start": 4, "length": 4, "source": "a.wav" }),
        );
        let id = |v: &serde_json::Value| {
            v["clip"]
                .as_u64()
                .or_else(|| v["clips"][0].as_u64())
                .unwrap()
        };
        let (a, b) = (id(&a), id(&b));
        // The right clip plays from 2 s into its file, so it has audio before its start.
        s.ok(
            "edit_audio_clip",
            json!({ "clip": b, "offset_seconds": 2.0 }),
        );
        (s, a, b)
    }

    fn fades(s: &Studio, c: u64) -> (f64, f64, FadeCurve, FadeCurve) {
        match &s.project().clip(c).unwrap().content {
            ClipContent::Audio {
                fade_in_beats,
                fade_out_beats,
                props,
                ..
            } => (
                *fade_in_beats,
                *fade_out_beats,
                props.fade_in_curve,
                props.fade_out_curve,
            ),
            _ => panic!(),
        }
    }

    #[test]
    fn fades_every_clip_on_a_track_in_one_step() {
        let (mut s, a, b) = setup();
        s.ok(
            "fade_clips",
            json!({ "track": "Gtr", "fade_in": 0.5, "fade_out": 1, "curve": "s_curve" }),
        );
        for c in [a, b] {
            assert_eq!(
                fades(&s, c),
                (0.5, 1.0, FadeCurve::SCurve, FadeCurve::SCurve)
            );
        }
        // Too long together: shared out to fit.
        s.ok(
            "fade_clips",
            json!({ "clips": [a], "fade_in": 6, "fade_out": 2 }),
        );
        let (i, o, ..) = fades(&s, a);
        assert!((i - 3.0).abs() < 1e-9 && (o - 1.0).abs() < 1e-9);
        s.ok("undo", json!({}));
        s.ok("undo", json!({}));
        assert_eq!(fades(&s, a).0, 0.0);
        assert!(s.call("fade_clips", json!({ "track": "Gtr" })).is_err());
    }

    #[test]
    fn crossfades_butted_clips_at_the_edit_point() {
        let (mut s, a, b) = setup();
        let v = s.ok("crossfade_clips", json!({ "clips": [b, a], "length": 1 }));
        assert_eq!(v["overlap"], 1.0, "{v}");
        let p = s.project();
        let (ca, cb) = (p.clip(a).unwrap(), p.clip(b).unwrap());
        assert_eq!((ca.start, ca.length), (0.0, 4.5));
        assert_eq!((cb.start, cb.length), (3.5, 4.5));
        // The audio of the right clip stays where it was in time: 0.25 s earlier in its file.
        let ClipContent::Audio { offset_seconds, .. } = &cb.content else {
            panic!()
        };
        assert!((offset_seconds - 1.75).abs() < 1e-9);
        let (_, out, _, out_curve) = fades(&s, a);
        let (fin, _, in_curve, _) = fades(&s, b);
        assert_eq!((out, fin), (1.0, 1.0));
        assert_eq!(
            (out_curve, in_curve),
            (FadeCurve::EqualPower, FadeCurve::EqualPower)
        );
        s.ok("undo", json!({}));
        assert_eq!(s.project().clip(a).unwrap().length, 4.0);
        // Apart clips are refused.
        s.ok("edit_clip", json!({ "clip": b, "start": 6 }));
        assert!(s
            .call("crossfade_clips", json!({ "clips": [a, b] }))
            .is_err());
    }
}
