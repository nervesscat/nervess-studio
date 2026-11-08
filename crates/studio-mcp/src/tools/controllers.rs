//! Controller lanes inside MIDI clips: pitch bend, aftertouch and control changes (mod wheel,
//! expression, cutoff, sustain...), read and drawn as points or shapes, one undo step each.

use crate::notation::{beats_per_bar, position_arg};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::controllers::cc_name;
use studio_core::{Beats, ClipContent, Command, ControlPoint, Controller};

/// Spacing of the points a sine or curve shape is drawn with, in beats.
const SHAPE_STEP: Beats = 1.0 / 16.0;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "get_controllers",
            description: "A MIDI clip's controller lanes (pitch bend, aftertouch, CCs such as mod wheel, expression, cutoff, sustain): each lane's `controller`, `name` and `points` [{beat, value}] in beats from the clip's start. Pitch bend is -1..1 (0 = centre), the rest 0..1. Values move in straight lines between points; two points on one beat are a step.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"], "description": "MIDI clip id or name" },
            }, "required": ["clip"] }),
            call: get_controllers,
        },
        Tool {
            name: "set_controller_lane",
            description: "Draw a controller curve into a MIDI clip, as one undoable step: pitch bend (-1..1), aftertouch or a CC (0..1). `controller`: \"pitch_bend\", \"aftertouch\", \"mod_wheel\", \"expression\", \"sustain\", \"cutoff\", \"resonance\", \"volume\", \"pan\", \"cc74\" or a CC number. Give `points` [{at, value}] (`at`: beats or \"bar.beat\" inside the clip) to replace the lane, or a `shape` over `start`..`end` (default the whole clip) that replaces only that span: \"ramp\" from `from` to `to`; \"curve\" the same eased by `power` (2 = slow start, 0.5 = fast start); \"sine\" around `centre` by ± `depth` for `cycles`; \"hold\" at `value`. `clear: true` removes the lane. Example, a two-beat bend up into the last bar: {\"clip\": \"Lead\", \"controller\": \"pitch_bend\", \"shape\": \"ramp\", \"start\": \"4.3\", \"end\": \"5.1\", \"from\": 0, \"to\": 1}.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"] },
                "controller": { "type": ["string", "integer"] },
                "points": { "type": "array", "items": { "type": "object", "properties": {
                    "at": { "type": ["number", "string"] }, "value": { "type": "number" } } } },
                "shape": { "type": "string", "enum": ["ramp", "curve", "sine", "hold"] },
                "start": { "type": ["number", "string"] },
                "end": { "type": ["number", "string"] },
                "from": { "type": "number" },
                "to": { "type": "number" },
                "power": { "type": "number" },
                "centre": { "type": "number" },
                "depth": { "type": "number" },
                "cycles": { "type": "number" },
                "value": { "type": "number" },
                "clear": { "type": "boolean" },
            }, "required": ["clip", "controller"] }),
            call: set_controller_lane,
        },
    ]
}

/// The controller a tool argument names.
pub fn parse_controller(v: &Value) -> Result<Controller, String> {
    if let Some(n) = v.as_u64() {
        return cc(n);
    }
    let s = v
        .as_str()
        .ok_or_else(|| format!("a controller is a name or a CC number, got {v}"))?;
    let s = s.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    Ok(match s.as_str() {
        "pitch_bend" | "pitchbend" | "bend" | "pitch" => Controller::PitchBend,
        "aftertouch" | "pressure" | "channel_pressure" => Controller::Aftertouch,
        "mod_wheel" | "modwheel" | "mod" | "modulation" => Controller::Cc { number: 1 },
        "breath" => Controller::Cc { number: 2 },
        "volume" => Controller::Cc { number: 7 },
        "pan" => Controller::Cc { number: 10 },
        "expression" => Controller::Cc { number: 11 },
        "sustain" | "sustain_pedal" | "damper" => Controller::Cc { number: 64 },
        "resonance" => Controller::Cc { number: 71 },
        "cutoff" | "brightness" => Controller::Cc { number: 74 },
        other => match other.strip_prefix("cc").map(str::parse::<u64>) {
            Some(Ok(n)) => cc(n)?,
            _ => return Err(format!("unknown controller {other:?}: try pitch_bend, aftertouch, mod_wheel, expression, sustain, cutoff or a CC number")),
        },
    })
}

fn cc(n: u64) -> Result<Controller, String> {
    if n > 127 {
        return Err(format!("CC numbers are 0..127, got {n}"));
    }
    Ok(Controller::Cc { number: n as u8 })
}

fn controller_json(c: Controller) -> Value {
    let name = match c {
        Controller::Cc { number } => cc_name(number)
            .map(str::to_string)
            .unwrap_or_else(|| format!("CC{number}")),
        other => other.label(),
    };
    json!({ "controller": c, "name": name })
}

fn get_controllers(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let id = resolve::clip_arg(p, a, "clip")?;
    let clip = p.clip(id).ok_or("no such clip")?;
    if !matches!(clip.content, ClipContent::Midi { .. }) {
        return Err(format!(
            "clip {id} is audio: controller lanes are for MIDI clips"
        ));
    }
    let lanes: Vec<Value> = clip
        .controllers
        .iter()
        .map(|l| {
            let mut v = controller_json(l.controller);
            v["points"] = json!(l.points);
            v
        })
        .collect();
    Ok(reply(
        ctx,
        json!({ "clip": id, "length": clip.length, "lanes": lanes }),
    ))
}

/// The points a shape draws over `start..end`.
fn shape_points(
    a: &Value,
    shape: &str,
    start: Beats,
    end: Beats,
    (lo, hi): (f32, f32),
) -> Result<Vec<ControlPoint>, String> {
    let value = |key: &str, default: f32| -> Result<f32, String> {
        let v = args::opt_f64(a, key)?.map_or(default, |v| v as f32);
        if !(lo..=hi).contains(&v) {
            return Err(format!("`{key}` {v} outside {lo}..{hi}"));
        }
        Ok(v)
    };
    let pt = |beat: Beats, value: f32| ControlPoint {
        beat,
        value: value.clamp(lo, hi),
    };
    let steps = (((end - start) / SHAPE_STEP).ceil() as usize).max(1);
    Ok(match shape {
        "ramp" => vec![pt(start, value("from", lo)?), pt(end, value("to", hi)?)],
        "hold" => {
            let v = value("value", hi)?;
            vec![pt(start, v), pt(end, v)]
        }
        "curve" => {
            let (from, to) = (value("from", lo)?, value("to", hi)?);
            let power = args::f64_or(a, "power", 2.0)?;
            if !(power > 0.0 && power.is_finite()) {
                return Err("`power` must be above 0".into());
            }
            (0..=steps)
                .map(|i| {
                    let t = i as f64 / steps as f64;
                    let eased = t.powf(power) as f32;
                    pt(start + (end - start) * t, from + (to - from) * eased)
                })
                .collect()
        }
        "sine" => {
            let centre = value("centre", (lo + hi) / 2.0)?;
            let depth = args::f64_or(a, "depth", ((hi - lo) / 2.0) as f64)? as f32;
            let cycles = args::f64_or(a, "cycles", 1.0)?;
            if !(cycles > 0.0 && cycles <= 256.0) {
                return Err("`cycles` must be in 0..256".into());
            }
            let steps = steps.max((cycles * 16.0).ceil() as usize);
            (0..=steps)
                .map(|i| {
                    let t = i as f64 / steps as f64;
                    let s = (t * cycles * std::f64::consts::TAU).sin() as f32;
                    pt(start + (end - start) * t, centre + depth * s)
                })
                .collect()
        }
        other => {
            return Err(format!(
                "unknown shape {other:?}: ramp, curve, sine or hold"
            ))
        }
    })
}

fn set_controller_lane(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let id = resolve::clip_arg(p, a, "clip")?;
    let clip = p.clip(id).ok_or("no such clip")?;
    if !matches!(clip.content, ClipContent::Midi { .. }) {
        return Err(format!(
            "clip {id} is audio: controller lanes are for MIDI clips"
        ));
    }
    let controller = parse_controller(a.get("controller").unwrap_or(&Value::Null))?;
    let bpb = beats_per_bar(p.time_signature);
    let (lo, hi) = controller.range();
    let existing: Vec<ControlPoint> = clip
        .controllers
        .iter()
        .find(|l| l.controller == controller)
        .map(|l| l.points.clone())
        .unwrap_or_default();
    let length = clip.length;

    let points = if args::bool_or(a, "clear", false)? {
        Vec::new()
    } else if let Some(list) = a.get("points").and_then(Value::as_array) {
        let mut out = Vec::with_capacity(list.len());
        for (i, item) in list.iter().enumerate() {
            let beat = position_arg(item, "at", bpb)?
                .or(args::opt_f64(item, "beat")?)
                .ok_or_else(|| format!("point {i} needs `at`"))?;
            let value = args::f64(item, "value").map_err(|e| format!("point {i}: {e}"))? as f32;
            out.push(ControlPoint { beat, value });
        }
        out
    } else if let Some(shape) = args::opt_str(a, "shape")? {
        let start = position_arg(a, "start", bpb)?.unwrap_or(0.0).max(0.0);
        let end = position_arg(a, "end", bpb)?.unwrap_or(length);
        if !(end > start) {
            return Err(format!("`end` ({end}) must come after `start` ({start})"));
        }
        let drawn = shape_points(a, shape, start, end, (lo, hi))?;
        // The rest of the lane stays: what was before the span, then the shape, then after.
        let mut out: Vec<ControlPoint> = existing
            .iter()
            .filter(|p| p.beat < start)
            .copied()
            .collect();
        out.extend(drawn);
        out.extend(existing.iter().filter(|p| p.beat > end).copied());
        out
    } else {
        return Err("give `points`, a `shape` or `clear: true`".into());
    };

    let count = points.len();
    let mut plan = Plan::new(ctx);
    plan.push(Command::SetControllerLane {
        clip: id,
        controller,
        points,
    })?;
    plan.commit(ctx)?;
    let mut v = controller_json(controller);
    v["clip"] = json!(id);
    v["points"] = json!(count);
    Ok(reply(ctx, v))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::Controller;

    fn studio_with_clip() -> Studio {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.poly" }),
        );
        s.ok(
            "add_clip",
            json!({ "track": "Lead", "name": "Riff", "notes": "C4:4" }),
        );
        s
    }

    #[test]
    fn shapes_draw_into_a_span_and_undo_in_one_step() {
        let mut s = studio_with_clip();
        s.ok(
            "set_controller_lane",
            json!({ "clip": "Riff", "controller": "mod_wheel", "points": [{ "at": 0, "value": 0.5 }] }),
        );
        let r = s.ok(
            "set_controller_lane",
            json!({ "clip": "Riff", "controller": "cc1", "shape": "ramp", "start": 1, "end": 2, "from": 0, "to": 1 }),
        );
        assert_eq!(r["name"], "Mod wheel");
        let lane = &s.project().clips[0].controllers[0];
        assert_eq!(lane.controller, Controller::Cc { number: 1 });
        assert_eq!(lane.value_at(0.0), 0.5, "the point before the span stays");
        assert_eq!(lane.value_at(1.5), 0.5);
        assert_eq!(lane.value_at(3.0), 1.0);

        let got = s.ok("get_controllers", json!({ "clip": "Riff" }));
        assert_eq!(got["lanes"][0]["points"].as_array().unwrap().len(), 3);

        s.ok(
            "set_controller_lane",
            json!({ "clip": "Riff", "controller": "bend", "shape": "sine", "cycles": 2, "depth": 0.5 }),
        );
        let bend = &s.project().clips[0].controllers[0];
        assert_eq!(bend.controller, Controller::PitchBend);
        assert!(bend.points.iter().all(|p| p.value.abs() <= 0.5 + 1e-6));
        s.ok("undo", json!({}));
        assert_eq!(s.project().clips[0].controllers.len(), 1);
    }

    #[test]
    fn bad_values_and_names_are_errors() {
        let mut s = studio_with_clip();
        for args in [
            json!({ "clip": "Riff", "controller": "pitch_bend", "points": [{ "at": 0, "value": 3 }] }),
            json!({ "clip": "Riff", "controller": "wobble", "clear": true }),
            json!({ "clip": "Riff", "controller": 300, "clear": true }),
            json!({ "clip": "Riff", "controller": "cutoff", "shape": "ramp", "start": 3, "end": 1 }),
        ] {
            assert!(
                s.call("set_controller_lane", args.clone()).is_err(),
                "{args}"
            );
        }
        s.ok(
            "set_controller_lane",
            json!({ "clip": "Riff", "controller": "sustain", "shape": "hold", "value": 1 }),
        );
        s.ok(
            "set_controller_lane",
            json!({ "clip": "Riff", "controller": 64, "clear": true }),
        );
        assert!(s.project().clips[0].controllers.is_empty());
    }
}
