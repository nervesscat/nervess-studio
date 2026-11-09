//! Audio clip editing: gain, fades and their curves, reverse, normalize, DC removal and the
//! clip gain envelope. All of it is non-destructive: the sample file is never changed.

use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{AudioClipPropsChange, ClipContent, Command, FadeCurve, GainPoint, Id, Project};

const CURVES: &str = "linear, equal_power, exponential, logarithmic or s_curve";

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "get_audio_clip",
            description: "An audio clip's playback settings: source, offset_seconds (where in the file it starts), gain_db, fade_in/fade_out (beats) with their curves, reversed, normalize (mode peak, rms or lufs, the target and the peak ceiling), remove_dc and the gain envelope as {at_seconds (into the clip), db}.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"], "description": "Clip id or name" },
            }, "required": ["clip"] }),
            call: get_audio_clip,
        },
        Tool {
            name: "edit_audio_clip",
            description: concat!(
                "Change how an audio clip plays its sample, in one undoable step; anything left out stays. ",
                "gain_db (clip gain, -144..24), offset_seconds (slip: where in the file the clip starts), ",
                "fade_in / fade_out (beats) and fade_in_curve / fade_out_curve (linear, equal_power, exponential, logarithmic, s_curve), ",
                "reverse (plays the same audio backwards), normalize: `normalize_mode` peak (the loudest sample to normalize_peak_db, default 0) or rms / lufs (the RMS level or EBU R128 integrated loudness to normalize_loudness_db, default -18, the peak kept under normalize_peak_db), remove_dc. ",
                "Nothing is written to the file. Answers the clip as get_audio_clip does."
            ),
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"], "description": "Clip id or name" },
                "gain_db": { "type": "number" },
                "offset_seconds": { "type": "number", "minimum": 0 },
                "fade_in": { "type": "number", "minimum": 0, "description": "Beats" },
                "fade_out": { "type": "number", "minimum": 0, "description": "Beats" },
                "fade_in_curve": { "type": "string", "enum": ["linear", "equal_power", "exponential", "logarithmic", "s_curve"] },
                "fade_out_curve": { "type": "string", "enum": ["linear", "equal_power", "exponential", "logarithmic", "s_curve"] },
                "reverse": { "type": "boolean" },
                "normalize": { "type": "boolean" },
                "normalize_peak_db": { "type": "number", "maximum": 0, "description": "Peak target (peak mode) or ceiling (rms, lufs), -60..0 dBFS" },
                "normalize_mode": { "type": "string", "enum": ["peak", "rms", "lufs"] },
                "normalize_loudness_db": { "type": "number", "maximum": 0, "description": "RMS dBFS or LUFS target of the rms and lufs modes, -60..0" },
                "remove_dc": { "type": "boolean" },
            }, "required": ["clip"] }),
            call: edit_audio_clip,
        },
        Tool {
            name: "set_clip_gain_envelope",
            description: "Draw an audio clip's gain envelope (replaces the old one; `points: []` clears it), one undoable step. Points are {at_seconds (time into the clip), db}; gain is linear between points and held before the first and after the last. The envelope stays with the audio when the clip is trimmed, split or slipped. Example: a dip for a breath {\"points\": [{\"at_seconds\": 1.2, \"db\": 0}, {\"at_seconds\": 1.3, \"db\": -12}, {\"at_seconds\": 1.6, \"db\": -12}, {\"at_seconds\": 1.7, \"db\": 0}]}.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"], "description": "Clip id or name" },
                "points": { "type": "array", "items": { "type": "object", "properties": {
                    "at_seconds": { "type": "number" },
                    "db": { "type": "number" },
                }, "required": ["at_seconds", "db"] } },
            }, "required": ["clip", "points"] }),
            call: set_clip_gain_envelope,
        },
    ]
}

fn curve_arg(a: &Value, key: &str) -> Result<Option<FadeCurve>, String> {
    match args::opt_str(a, key)? {
        None => Ok(None),
        Some(s) => serde_json::from_value(json!(s))
            .map(Some)
            .map_err(|_| format!("`{key}` must be {CURVES}, got {s:?}")),
    }
}

fn audio_clip(p: &Project, a: &Value) -> Result<Id, String> {
    let clip = resolve::clip_arg(p, a, "clip")?;
    match p.clip(clip).map(|c| &c.content) {
        Some(ClipContent::Audio { .. }) => Ok(clip),
        _ => Err(format!("clip {clip} is not an audio clip")),
    }
}

/// The clip's settings as the tools answer them.
pub fn describe(p: &Project, clip: Id) -> Value {
    let Some(c) = p.clip(clip) else {
        return Value::Null;
    };
    let ClipContent::Audio {
        source,
        offset_seconds,
        gain_db,
        fade_in_beats,
        fade_out_beats,
        props,
        warp,
    } = &c.content
    else {
        return Value::Null;
    };
    let envelope: Vec<Value> = props
        .gain_envelope
        .iter()
        .map(|g| json!({ "at_seconds": g.seconds - offset_seconds, "db": g.db }))
        .collect();
    json!({
        "clip": clip,
        "name": c.name,
        "source": source,
        "start": c.start,
        "length": c.length,
        "offset_seconds": offset_seconds,
        "gain_db": gain_db,
        "fade_in": fade_in_beats,
        "fade_in_curve": props.fade_in_curve,
        "fade_out": fade_out_beats,
        "fade_out_curve": props.fade_out_curve,
        "reversed": props.reversed,
        "normalize": props.normalize,
        "normalize_peak_db": props.normalize_peak_db,
        "normalize_mode": props.normalize_mode,
        "normalize_loudness_db": props.normalize_loudness_db,
        "remove_dc": props.remove_dc,
        "gain_envelope": envelope,
        // Tempo-following and pitch (null for a plain clip): get_warp has the markers.
        "warp": super::warp::brief(warp),
    })
}

fn get_audio_clip(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let clip = audio_clip(p, a)?;
    Ok(describe(p, clip))
}

fn edit_audio_clip(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let clip = audio_clip(ctx.session.project(), a)?;
    let mut plan = Plan::new(ctx);
    let (offset, gain, fi, fo) = (
        args::opt_f64(a, "offset_seconds")?,
        args::opt_f64(a, "gain_db")?,
        args::opt_f64(a, "fade_in")?,
        args::opt_f64(a, "fade_out")?,
    );
    if offset.is_some() || gain.is_some() || fi.is_some() || fo.is_some() {
        plan.push(Command::SetAudioClip {
            clip,
            offset_seconds: offset,
            gain_db: gain.map(|g| g as f32),
            fade_in_beats: fi,
            fade_out_beats: fo,
        })?;
    }
    let change = AudioClipPropsChange {
        fade_in_curve: curve_arg(a, "fade_in_curve")?,
        fade_out_curve: curve_arg(a, "fade_out_curve")?,
        reversed: args::opt_bool(a, "reverse")?,
        reverse_anchor: None,
        normalize: args::opt_bool(a, "normalize")?,
        normalize_peak_db: args::opt_f64(a, "normalize_peak_db")?.map(|v| v as f32),
        normalize_mode: match args::opt_str(a, "normalize_mode")? {
            None => None,
            Some(m) => Some(
                serde_json::from_value(json!(m))
                    .map_err(|_| format!("`normalize_mode` is peak, rms or lufs, got {m:?}"))?,
            ),
        },
        normalize_loudness_db: args::opt_f64(a, "normalize_loudness_db")?.map(|v| v as f32),
        remove_dc: args::opt_bool(a, "remove_dc")?,
    };
    if change != AudioClipPropsChange::default() {
        plan.push(Command::SetAudioClipProps { clip, change })?;
    }
    if plan.is_empty() {
        return Err("nothing to change: give gain_db, offset_seconds, fade_in, fade_out, a curve, reverse, normalize or remove_dc".into());
    }
    plan.commit(ctx)?;
    let out = describe(ctx.session.project(), clip);
    Ok(reply(ctx, out))
}

fn set_clip_gain_envelope(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let clip = audio_clip(p, a)?;
    let Some(ClipContent::Audio { offset_seconds, .. }) = p.clip(clip).map(|c| &c.content) else {
        unreachable!()
    };
    let offset = *offset_seconds;
    let raw: Vec<Value> = args::req(a, "points", "array of {at_seconds, db}")?;
    let mut points = Vec::with_capacity(raw.len());
    for (i, pt) in raw.iter().enumerate() {
        let at = args::f64(pt, "at_seconds").map_err(|e| format!("points[{i}]: {e}"))?;
        let db = args::f64(pt, "db").map_err(|e| format!("points[{i}]: {e}"))?;
        points.push(GainPoint {
            seconds: offset + at,
            db: db as f32,
        });
    }
    let mut plan = Plan::new(ctx);
    plan.push(Command::SetClipGainEnvelope { clip, points })?;
    plan.commit(ctx)?;
    let out = describe(ctx.session.project(), clip);
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    fn audio_clip(s: &mut Studio) -> u64 {
        s.ok("create_track", json!({ "name": "Vox", "kind": "audio" }));
        let v = s.ok(
            "add_clip",
            json!({ "track": "Vox", "start": 0, "length": 4, "source": "vox.wav" }),
        );
        v["clip"]
            .as_u64()
            .or_else(|| v["clips"][0].as_u64())
            .unwrap()
    }

    #[test]
    fn edits_curves_reverse_and_normalize_in_one_step() {
        let mut s = Studio::new();
        let c = audio_clip(&mut s);
        let v = s.ok(
            "edit_audio_clip",
            json!({ "clip": c, "gain_db": -3, "fade_in": 1, "fade_in_curve": "s_curve",
                    "reverse": true, "normalize": true, "normalize_peak_db": -1 }),
        );
        assert_eq!(v["fade_in_curve"], "s_curve");
        assert_eq!(v["reversed"], true);
        assert_eq!(v["normalize_peak_db"], -1.0);
        let v = s.ok(
            "edit_audio_clip",
            json!({ "clip": c, "normalize_mode": "lufs", "normalize_loudness_db": -14 }),
        );
        assert_eq!(v["normalize_mode"], "lufs");
        assert_eq!(v["normalize_loudness_db"], -14.0);
        s.ok("undo", json!({}));
        assert_eq!(v["gain_db"], -3.0);
        // One undo step takes it all back.
        s.ok("undo", json!({}));
        let v = s.ok("get_audio_clip", json!({ "clip": c }));
        assert_eq!(v["reversed"], false);
        assert_eq!(v["gain_db"], 0.0);
        let e = s
            .call(
                "edit_audio_clip",
                json!({ "clip": c, "fade_out_curve": "wobbly" }),
            )
            .unwrap_err();
        assert!(e.contains("s_curve"), "{e}");
        assert!(s.call("edit_audio_clip", json!({ "clip": c })).is_err());
    }

    #[test]
    fn the_envelope_is_in_seconds_into_the_clip() {
        let mut s = Studio::new();
        let c = audio_clip(&mut s);
        s.ok(
            "edit_audio_clip",
            json!({ "clip": c, "offset_seconds": 2.0 }),
        );
        let v = s.ok(
            "set_clip_gain_envelope",
            json!({ "clip": c, "points": [{ "at_seconds": 1.0, "db": -6 }, { "at_seconds": 0.5, "db": 0 }] }),
        );
        assert_eq!(v["gain_envelope"][0]["at_seconds"], 0.5);
        assert_eq!(v["gain_envelope"][1]["db"], -6.0);
        let v = s.ok("set_clip_gain_envelope", json!({ "clip": c, "points": [] }));
        assert_eq!(v["gain_envelope"].as_array().unwrap().len(), 0);
    }
}
