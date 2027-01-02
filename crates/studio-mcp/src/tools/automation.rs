//! Automation: read and write the breakpoint lanes that move a track's volume, pan or send
//! levels, the master volume or a device parameter over the arrangement, and draw LFO shapes and
//! ramps into them.
//!
//! A target is named the way the other tools name things: `track` + `target` ("volume", "pan",
//! or "send:<return>" for its send to a return track), `"target": "master_volume"`, or `device`
//! (or `track`, for its instrument) + `param`; an existing lane can also be given by its `lane`
//! id. Values are in the target's own units: dB for volumes and sends, -1..1 for pan, the
//! parameter's range for device params.

use crate::notation::{format_position, length_arg, num, parse_position, Bars};
use crate::plan::{reply, Plan};
use crate::tools::devices::{param, param_value};
use crate::{args, catalog, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{
    AutomationLane, AutomationPoint, AutomationTarget, Beats, Command, CurveShape, Id, Project,
};
use studio_device::{ParamInfo, Unit};

const TARGET_DOC: &str = "What to automate: `track` + `target` (\"volume\" in dB, \"pan\" -1..1, or \"send:<return track name or id>\" for the level in dB of the track's send to that return), `target: \"master_volume\"`, or `device` (id or path like \"Bass/Filter\"; or `track` alone for its instrument) + `param` (id or name). An existing lane can be given by `lane` id instead.";

/// Most points one call writes.
const MAX_POINTS: usize = 4096;

fn target_props() -> serde_json::Map<String, Value> {
    let v = json!({
        "track": { "type": ["integer", "string"], "description": "Track id or name (or \"master\" with target volume)" },
        "target": { "type": "string", "description": "\"volume\", \"pan\", \"master_volume\", or \"send:<return track>\" (the track's send to that return, in dB)" },
        "device": { "type": ["integer", "string"], "description": "Device id, or \"Bass\" (its instrument), \"Bass/Reverb\", \"master/Limiter\"" },
        "param": { "type": "string", "description": "Parameter id or name of the device" },
        "lane": { "type": "integer", "description": "An existing lane's id (from list_automation)" },
    });
    v.as_object().unwrap().clone()
}

fn schema(extra: Value, required: &[&str]) -> Value {
    let mut props = target_props();
    if let Value::Object(m) = extra {
        props.extend(m);
    }
    json!({ "type": "object", "properties": props, "required": required })
}

fn position_schema(what: &str) -> Value {
    json!({ "type": ["number", "string"], "description": format!("{what}: beats, or \"bar.beat\" like \"5.1\"") })
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_automation",
            description: "Every automation lane: id, what it moves (track, device and parameter by name, with unit and range), enabled, and its points (beat, \"bar.beat\", value, curve). Filter by `track` or `device`; `points: false` gives only counts and beat ranges.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"] },
                "device": { "type": ["integer", "string"] },
                "points": { "type": "boolean" },
            } }),
            call: list_automation,
        },
        Tool {
            name: "set_automation",
            description: concat!(
                "Create a target's automation lane or replace all its points, in one undoable step. ",
                "`points` is a list of {beat (beats or \"bar.beat\"), value (target units; for params also \"50%\", \"2kHz\"...), curve (-1..1 tension, 0 plain), shape (the segment to the next point: linear (default; curve >0 starts slow), exponential, s_curve, step, bezier)} or [beat, value] pairs; two points at the same beat make a step. ",
                "Values out of the target's range are rejected with the range. Before the first point and after the last the lane holds its value."
            ),
            input_schema: || schema(json!({
                "points": { "type": "array" },
                "enabled": { "type": "boolean" },
            }), &["points"]),
            call: set_automation,
        },
        Tool {
            name: "add_automation_points",
            description: "Add points to a target's lane (created if it has none), keeping the others; a point at a beat that already has one goes after it (a step). Points as in set_automation. One undoable step.",
            input_schema: || schema(json!({ "points": { "type": "array" } }), &["points"]),
            call: add_automation_points,
        },
        Tool {
            name: "clear_automation",
            description: "Remove a lane's points from `from` to `to` (inclusive; either end may be left open), or the whole lane when neither is given. One undoable step.",
            input_schema: || schema(json!({
                "from": position_schema("First beat to clear"),
                "to": position_schema("Last beat to clear"),
            }), &[]),
            call: clear_automation,
        },
        Tool {
            name: "enable_automation",
            description: "Turn a lane on or off (`enabled`). An off lane keeps its points while the target plays its own value. Undoable.",
            input_schema: || schema(json!({ "enabled": { "type": "boolean" } }), &["enabled"]),
            call: enable_automation,
        },
        Tool {
            name: "automate_lfo",
            description: concat!(
                "Draw an LFO into a target's lane between `from` and `to` (or `length`), replacing only the points in that range (the lane is created if needed). ",
                "`shape`: sine, triangle, saw_up, saw_down, square, random (sample and hold; `seed` makes it repeatable). ",
                "`rate` is the length of one cycle (beats, \"1/8\", \"1 bar\"); `min`/`max` are in target units (or strings like \"200Hz\", \"20%\") and clamped to the target's range; `phase` 0..1 shifts the start (0 starts at min, square starts at max). ",
                "Sines get `points_per_cycle` (4..64, default 8) curved segments; square and random are step pairs. One undoable step."
            ),
            input_schema: || schema(json!({
                "shape": { "type": "string", "enum": ["sine", "triangle", "saw_up", "saw_down", "square", "random"] },
                "from": position_schema("Start, default 0"),
                "to": position_schema("End"),
                "length": { "type": ["number", "string"], "description": "Instead of `to`: beats or \"4 bars\"" },
                "rate": { "type": ["number", "string"], "description": "Beats per cycle, or \"1/8\", \"1 bar\"" },
                "min": { "type": ["number", "string"] },
                "max": { "type": ["number", "string"] },
                "phase": { "type": "number", "minimum": 0, "maximum": 1 },
                "seed": { "type": "integer" },
                "points_per_cycle": { "type": "integer", "minimum": 4, "maximum": 64 },
            }), &["shape", "rate", "min", "max"]),
            call: automate_lfo,
        },
        Tool {
            name: "automate_ramp",
            description: "A fade or sweep: the target goes from `from_value` at `from` to `to_value` at `to` (or after `length`), with `curve` -1..1 (0 straight, >0 starts slow, <0 starts fast) and an optional `shape` (linear, exponential, s_curve, step, bezier; `curve` is then its tension). Values are in target units, clamped to its range. Replaces only the points in that range (the lane is created if needed). One undoable step.",
            input_schema: || schema(json!({
                "from": position_schema("Start, default 0"),
                "to": position_schema("End"),
                "length": { "type": ["number", "string"], "description": "Instead of `to`: beats or \"4 bars\"" },
                "from_value": { "type": ["number", "string"] },
                "to_value": { "type": ["number", "string"] },
                "curve": { "type": "number", "minimum": -1, "maximum": 1 },
                "shape": { "enum": ["linear", "exponential", "s_curve", "step", "bezier"] },
            }), &["from_value", "to_value"]),
            call: automate_ramp,
        },
    ]
}

/// A resolved target with what it means to a human.
struct Target {
    target: AutomationTarget,
    label: String,
    unit: &'static str,
    min: f32,
    max: f32,
    param: Option<&'static ParamInfo>,
}

fn unit_str(u: Unit) -> &'static str {
    match u {
        Unit::Normal => "normal",
        Unit::Hz => "hz",
        Unit::Db => "db",
        Unit::Ms => "ms",
        Unit::Seconds => "seconds",
        Unit::Semitones => "semitones",
        Unit::Cents => "cents",
        Unit::Ratio => "ratio",
        Unit::Bpm => "bpm",
        Unit::Choice => "choice",
        Unit::Toggle => "toggle",
        Unit::Generic => "generic",
    }
}

fn track_name(p: &Project, id: Id) -> String {
    p.track(id)
        .map_or_else(|| format!("track {id}"), |t| t.name.clone())
}

/// What a target is, in human terms. Unknown kinds or params still describe themselves.
fn describe(p: &Project, t: &AutomationTarget) -> Target {
    let (label, unit, min, max, pi) = match t {
        AutomationTarget::TrackVolume { track } => (
            format!("{} volume", track_name(p, *track)),
            "db",
            -144.0,
            24.0,
            None,
        ),
        AutomationTarget::TrackPan { track } => (
            format!("{} pan", track_name(p, *track)),
            "pan",
            -1.0,
            1.0,
            None,
        ),
        AutomationTarget::MasterVolume => ("master volume".into(), "db", -144.0, 24.0, None),
        AutomationTarget::SendLevel { track, target } => (
            format!(
                "{} send → {}",
                track_name(p, *track),
                track_name(p, *target)
            ),
            "db",
            -144.0,
            24.0,
            None,
        ),
        AutomationTarget::DeviceParam { device, param: pid } => {
            let loc = resolve::locate(p, *device);
            let owner = loc.map_or("?".to_string(), |l| {
                l.track.map_or("master".to_string(), |t| t.name.clone())
            });
            let dname = loc.map_or(format!("device {device}"), |l| l.device.name.clone());
            let info = loc.and_then(|l| catalog::info(&l.device.kind));
            let pi = info.and_then(|i| i.params.iter().find(|q| q.id == pid));
            match pi {
                Some(q) => (
                    format!("{owner}/{dname}: {}", q.name),
                    unit_str(q.unit),
                    q.min,
                    q.max,
                    Some(q),
                ),
                None => (
                    format!("{owner}/{dname}: {pid}"),
                    "generic",
                    f32::MIN,
                    f32::MAX,
                    None,
                ),
            }
        }
    };
    Target {
        target: t.clone(),
        label,
        unit,
        min,
        max,
        param: pi,
    }
}

/// The target named by the arguments (see [`TARGET_DOC`]).
fn target_arg(p: &Project, a: &Value) -> Result<Target, String> {
    if let Some(lane) = args::opt_u64(a, "lane")? {
        let l = p
            .automation_lane(lane)
            .ok_or_else(|| format!("no automation lane {lane}; see list_automation"))?;
        return Ok(describe(p, &l.target));
    }
    let kind = args::opt_str(a, "target")?.map(|s| s.trim().to_ascii_lowercase());
    if args::has(a, "device") || args::has(a, "param") {
        let key = args::opt_str(a, "param")?
            .ok_or("missing argument `param` (parameter id or name of the device)")?;
        let device = if args::has(a, "device") {
            resolve::device_arg(p, a, "device")?
        } else {
            let tid =
                resolve::track_arg(p, a, "track").map_err(|e| format!("{e} (or give `device`)"))?;
            p.track(tid)
                .and_then(|t| t.instrument.as_ref())
                .map(|d| d.id)
                .ok_or_else(|| {
                    format!(
                        "track {:?} has no instrument; give `device` for an effect",
                        track_name(p, tid)
                    )
                })?
        };
        let d = p.device(device).unwrap();
        let info = catalog::info(&d.kind)
            .ok_or_else(|| format!("device {} has an unknown kind {}", d.id, d.kind))?;
        let pi = param(info, key)?;
        return Ok(describe(
            p,
            &AutomationTarget::DeviceParam {
                device,
                param: pi.id.to_string(),
            },
        ));
    }
    let track_is_master = a
        .get("track")
        .and_then(Value::as_str)
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("master"))
        && !p
            .tracks
            .iter()
            .any(|t| t.name.eq_ignore_ascii_case("master"));
    let target = match kind.as_deref() {
        Some("master_volume") => AutomationTarget::MasterVolume,
        Some("volume") if track_is_master => AutomationTarget::MasterVolume,
        Some(k @ ("volume" | "pan")) => {
            let track = resolve::track_arg(p, a, "track")?;
            if k == "volume" {
                AutomationTarget::TrackVolume { track }
            } else {
                AutomationTarget::TrackPan { track }
            }
        }
        Some(k) if k.starts_with("send:") => {
            let track = resolve::track_arg(p, a, "track")?;
            // The name as given, after "send:" (names are matched as the other tools do).
            let raw = args::opt_str(a, "target")?.unwrap_or_default();
            let name = raw.trim()["send:".len()..].trim();
            let ret = resolve::track(p, &json!(name))?;
            let t = p.track(track).unwrap();
            if !t.sends.iter().any(|s| s.target == ret) {
                return Err(format!(
                    "track {:?} has no send to {:?}; add one with set_send first",
                    t.name,
                    track_name(p, ret)
                ));
            }
            AutomationTarget::SendLevel { track, target: ret }
        }
        Some(k) => {
            return Err(format!(
                "`target` is \"volume\", \"pan\", \"send:<return track>\" or \"master_volume\" (or give `device` + `param`), got {k:?}"
            ))
        }
        None => return Err(format!("no target given. {TARGET_DOC}")),
    };
    Ok(describe(p, &target))
}

fn range_text(t: &Target) -> String {
    format!("{}..{} ({})", t.min, t.max, t.unit)
}

/// A value for the target. Strict: out of range is an error.
fn value(t: &Target, v: &Value) -> Result<f32, String> {
    if let Some(pi) = t.param {
        return param_value(pi, v);
    }
    let x = match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let s = s.trim().to_ascii_lowercase();
            s.strip_suffix("db").unwrap_or(&s).trim().parse().ok()
        }
        _ => None,
    }
    .filter(|x| x.is_finite())
    .ok_or_else(|| format!("{v} is not a value for {}", t.label))? as f32;
    if x < t.min || x > t.max {
        return Err(format!(
            "{} for {} is out of range {}",
            num(x as f64),
            t.label,
            range_text(t)
        ));
    }
    Ok(x)
}

/// A value for the target, clamped into its range. Returns whether it was clamped.
fn value_clamped(t: &Target, a: &Value, key: &str) -> Result<(f32, bool), String> {
    let v = a
        .get(key)
        .filter(|v| !v.is_null())
        .ok_or_else(|| format!("missing argument `{key}` (value in {})", range_text(t)))?;
    if let Some(x) = v.as_f64().filter(|x| x.is_finite()) {
        let c = (x as f32).clamp(t.min, t.max);
        return Ok((c, (c as f64 - x).abs() > 1e-6));
    }
    value(t, v)
        .map(|x| (x, false))
        .map_err(|e| format!("`{key}`: {e}"))
}

fn points_arg(t: &Target, a: &Value, ruler: &Bars) -> Result<Vec<AutomationPoint>, String> {
    let list = a
        .get("points")
        .and_then(Value::as_array)
        .ok_or("`points` is a list of {beat, value, curve?} or [beat, value] pairs")?;
    if list.len() > MAX_POINTS {
        return Err(format!("at most {MAX_POINTS} points per call"));
    }
    let mut out = Vec::with_capacity(list.len());
    for (i, item) in list.iter().enumerate() {
        let at = |e: String| format!("points[{i}]: {e}");
        let (b, v, c, sh) = match item {
            Value::Array(pair) if pair.len() == 2 || pair.len() == 3 => {
                (&pair[0], &pair[1], pair.get(2), None)
            }
            Value::Object(o) => (
                o.get("beat").ok_or_else(|| at("missing `beat`".into()))?,
                o.get("value").ok_or_else(|| at("missing `value`".into()))?,
                o.get("curve"),
                o.get("shape"),
            ),
            _ => {
                return Err(at(
                    "a point is {beat, value, curve?} or [beat, value]".into()
                ))
            }
        };
        let beat = parse_position(b, ruler).map_err(at)?;
        let value = value(t, v).map_err(at)?;
        let curve = match c.filter(|c| !c.is_null()) {
            None => 0.0,
            Some(c) => c
                .as_f64()
                .filter(|x| (-1.0..=1.0).contains(x))
                .ok_or_else(|| at(format!("curve must be -1..1, got {c}")))?
                as f32,
        };
        let shape = shape_arg(sh).map_err(at)?;
        out.push(AutomationPoint {
            beat,
            value,
            curve,
            shape,
        });
    }
    Ok(out)
}

/// A segment's `shape` given as a name (absent or null: linear).
fn shape_arg(v: Option<&Value>) -> Result<CurveShape, String> {
    match v.filter(|v| !v.is_null()) {
        None => Ok(CurveShape::Linear),
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| format!("shape is linear, exponential, s_curve, step or bezier, got {v}")),
    }
}

fn point_json(q: &AutomationPoint, ruler: &Bars) -> Value {
    let mut v = json!({ "beat": q.beat, "at": format_position(q.beat, ruler), "value": q.value });
    if q.curve != 0.0 {
        v["curve"] = json!(q.curve);
    }
    if !q.shape.is_linear() {
        v["shape"] = json!(q.shape);
    }
    v
}

fn target_json(t: &Target) -> Value {
    let mut v = serde_json::to_value(&t.target).unwrap_or_default();
    v["label"] = json!(t.label);
    v["unit"] = json!(t.unit);
    if t.min > f32::MIN {
        v["min"] = json!(t.min);
        v["max"] = json!(t.max);
    }
    if let AutomationTarget::DeviceParam { device, .. } = &t.target {
        v["device"] = json!(device);
    }
    v
}

fn lane_json(p: &Project, l: &AutomationLane, with_points: bool) -> Value {
    let ruler = Bars::of(p);
    let t = describe(p, &l.target);
    let mut v = json!({
        "id": l.id,
        "target": target_json(&t),
        "enabled": l.enabled,
        "count": l.points.len(),
    });
    if let (Some(a), Some(b)) = (l.points.first(), l.points.last()) {
        v["range"] = json!([
            format_position(a.beat, &ruler),
            format_position(b.beat, &ruler)
        ]);
    }
    if with_points {
        v["points"] = l.points.iter().map(|q| point_json(q, &ruler)).collect();
    }
    v
}

fn list_automation(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let track = if args::has(a, "track") {
        Some(resolve::track_arg(p, a, "track")?)
    } else {
        None
    };
    let device = if args::has(a, "device") {
        Some(resolve::device_arg(p, a, "device")?)
    } else {
        None
    };
    let with_points = args::bool_or(a, "points", true)?;
    let lanes: Vec<Value> = p
        .automation
        .iter()
        .filter(|l| {
            let (lt, ld) = match &l.target {
                AutomationTarget::TrackVolume { track }
                | AutomationTarget::TrackPan { track }
                | AutomationTarget::SendLevel { track, .. } => (Some(*track), None),
                AutomationTarget::MasterVolume => (None, None),
                AutomationTarget::DeviceParam { device, .. } => (
                    resolve::locate(p, *device).and_then(|x| x.track.map(|t| t.id)),
                    Some(*device),
                ),
            };
            track.is_none_or(|t| lt == Some(t)) && device.is_none_or(|d| ld == Some(d))
        })
        .map(|l| lane_json(p, l, with_points))
        .collect();
    Ok(json!({ "lanes": lanes, "revision": ctx.session.revision() }))
}

/// Writes `points` as the lane's points, creating the lane if the target has none.
/// Returns (lane id, created).
fn write_lane(
    plan: &mut Plan,
    target: &AutomationTarget,
    points: Vec<AutomationPoint>,
) -> Result<(Id, bool), String> {
    match plan.project().lane_for(target).map(|l| l.id) {
        Some(lane) => {
            plan.push(Command::SetAutomationPoints { lane, points })?;
            Ok((lane, false))
        }
        None => {
            let lane = plan.create(Command::AddAutomationLane {
                target: target.clone(),
                points,
            })?;
            Ok((lane, true))
        }
    }
}

/// The lane's current points outside `from..=to`, merged with `new` (sorted, stable).
/// Expects `new` to start at `from`.
fn splice(
    p: &Project,
    target: &AutomationTarget,
    from: Beats,
    to: Beats,
    new: Vec<AutomationPoint>,
) -> Vec<AutomationPoint> {
    let mut out: Vec<AutomationPoint> = p
        .lane_for(target)
        .map(|l| {
            l.points
                .iter()
                .filter(|q| q.beat < from || q.beat > to)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    // The segment into the new range is a plain line, not the old shape's curve.
    if let Some(q) = out.iter_mut().rev().find(|q| q.beat < from) {
        q.curve = 0.0;
    }
    out.extend(new);
    out.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    out
}

fn done(
    ctx: &mut Ctx,
    plan: Plan,
    lane: Id,
    created: bool,
    mut extra: Value,
) -> Result<Value, String> {
    plan.commit(ctx)?;
    let p = ctx.session.project();
    let l = p.automation_lane(lane).ok_or("the lane is gone")?;
    let mut v = lane_json(p, l, false);
    v["created"] = json!(created);
    if let Value::Object(m) = extra.take() {
        for (k, x) in m {
            v[k] = x;
        }
    }
    Ok(reply(ctx, json!({ "lane": v })))
}

fn set_automation(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mut plan = Plan::new(ctx);
    let ruler = Bars::of(plan.project());
    let t = target_arg(plan.project(), a)?;
    let points = points_arg(&t, a, &ruler)?;
    let (lane, created) = write_lane(&mut plan, &t.target, points)?;
    if let Some(enabled) = args::opt_bool(a, "enabled")? {
        if plan.project().automation_lane(lane).map(|l| l.enabled) != Some(enabled) {
            plan.push(Command::SetAutomationEnabled { lane, enabled })?;
        }
    }
    done(ctx, plan, lane, created, Value::Null)
}

fn add_automation_points(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mut plan = Plan::new(ctx);
    let ruler = Bars::of(plan.project());
    let t = target_arg(plan.project(), a)?;
    let points = points_arg(&t, a, &ruler)?;
    if points.is_empty() {
        return Err("no points given".into());
    }
    let added = points.len();
    let (lane, created) = match plan.project().lane_for(&t.target).map(|l| l.id) {
        Some(lane) => {
            for point in points {
                plan.push(Command::AddAutomationPoint { lane, point })?;
            }
            (lane, false)
        }
        None => write_lane(&mut plan, &t.target, points)?,
    };
    done(ctx, plan, lane, created, json!({ "added": added }))
}

fn existing_lane(p: &Project, t: &Target) -> Result<Id, String> {
    p.lane_for(&t.target)
        .map(|l| l.id)
        .ok_or_else(|| format!("{} has no automation lane", t.label))
}

fn clear_automation(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mut plan = Plan::new(ctx);
    let p = plan.project();
    let ruler = Bars::of(p);
    let t = target_arg(p, a)?;
    let lane = existing_lane(p, &t)?;
    let from = crate::notation::position_arg(a, "from", &ruler)?;
    let to = crate::notation::position_arg(a, "to", &ruler)?;
    if from.is_none() && to.is_none() {
        plan.push(Command::RemoveAutomationLane { lane })?;
        plan.commit(ctx)?;
        return Ok(reply(
            ctx,
            json!({ "removed_lane": lane, "target": t.label }),
        ));
    }
    let (from, to) = (from.unwrap_or(0.0), to.unwrap_or(f64::MAX));
    if to < from {
        return Err(format!(
            "`to` ({}) is before `from` ({})",
            num(to),
            num(from)
        ));
    }
    let before = p.automation_lane(lane).map_or(0, |l| l.points.len());
    plan.push(Command::RemoveAutomationPoints { lane, from, to })?;
    let after = plan
        .project()
        .automation_lane(lane)
        .map_or(0, |l| l.points.len());
    done(ctx, plan, lane, false, json!({ "removed": before - after }))
}

fn enable_automation(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mut plan = Plan::new(ctx);
    let t = target_arg(plan.project(), a)?;
    let lane = existing_lane(plan.project(), &t)?;
    let enabled =
        args::opt_bool(a, "enabled")?.ok_or("missing argument `enabled` (true or false)")?;
    plan.push(Command::SetAutomationEnabled { lane, enabled })?;
    done(ctx, plan, lane, false, Value::Null)
}

/// `from` (default 0) and `to` (or `from + length`), in beats.
fn range_arg(a: &Value, ruler: &Bars) -> Result<(Beats, Beats), String> {
    let from = crate::notation::position_arg(a, "from", ruler)?.unwrap_or(0.0);
    let to = match (
        crate::notation::position_arg(a, "to", ruler)?,
        length_arg(a, "length", ruler.len_at(from))?,
    ) {
        (Some(to), _) => to,
        (None, Some(len)) => from + len,
        (None, None) => return Err("give `to` or `length`".into()),
    };
    if to <= from {
        return Err(format!(
            "`to` ({}) must be after `from` ({})",
            num(to),
            num(from)
        ));
    }
    Ok((from, to))
}

/// The shapes [`lfo_points`] draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Sine,
    Triangle,
    SawUp,
    SawDown,
    Square,
    Random,
}

impl Shape {
    pub fn parse(s: &str) -> Result<Self, String> {
        Ok(
            match s
                .trim()
                .to_ascii_lowercase()
                .replace([' ', '-'], "_")
                .as_str()
            {
                "sine" | "sin" => Shape::Sine,
                "triangle" | "tri" => Shape::Triangle,
                "saw_up" | "saw" | "ramp_up" => Shape::SawUp,
                "saw_down" | "ramp_down" => Shape::SawDown,
                "square" | "pulse" => Shape::Square,
                "random" | "s&h" | "sample_and_hold" | "sh" => Shape::Random,
                _ => {
                    return Err(format!(
                        "`shape` is sine, triangle, saw_up, saw_down, square or random, got {s:?}"
                    ))
                }
            },
        )
    }

    /// Spacing of breakpoints in cycles, and whether the shape jumps at them.
    fn grid(self, points_per_cycle: u32) -> (f64, bool) {
        match self {
            Shape::Sine => (1.0 / points_per_cycle as f64, false),
            Shape::Triangle => (0.5, false),
            Shape::SawUp | Shape::SawDown | Shape::Random => (1.0, true),
            Shape::Square => (0.5, true),
        }
    }
}

/// An LFO's parameters for [`lfo_points`].
#[derive(Debug, Clone, Copy)]
pub struct Lfo {
    pub shape: Shape,
    /// Beats per cycle.
    pub rate: Beats,
    pub min: f32,
    pub max: f32,
    /// Start offset in cycles (0..1).
    pub phase: f64,
    pub seed: u64,
    /// Sine only.
    pub points_per_cycle: u32,
}

fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

impl Lfo {
    /// The shape at `x` cycles, 0..1 (0 is `min`).
    fn unit(&self, x: f64) -> f64 {
        let f = x - x.floor();
        match self.shape {
            Shape::Sine => 0.5 - 0.5 * (std::f64::consts::TAU * x).cos(),
            Shape::Triangle => 1.0 - (2.0 * f - 1.0).abs(),
            Shape::SawUp => f,
            Shape::SawDown => 1.0 - f,
            Shape::Square => {
                if f < 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
            Shape::Random => {
                let cycle = x.floor() as i64 as u64;
                (splitmix(self.seed ^ splitmix(cycle)) >> 11) as f64 / (1u64 << 53) as f64
            }
        }
    }

    fn val(&self, u: f64) -> f32 {
        self.min + (self.max - self.min) * u as f32
    }
}

/// The curve (`t^(4^c)`) whose midpoint matches a segment whose normalised midpoint is `m`.
fn fit_curve(m: f64) -> f32 {
    if !(1e-6..1.0 - 1e-6).contains(&m) {
        return 0.0;
    }
    let c = ((m.ln() / 0.5f64.ln()).ln() / 4f64.ln()).clamp(-1.0, 1.0);
    if c.abs() < 0.01 {
        0.0
    } else {
        c as f32
    }
}

/// Breakpoints drawing `lfo` from `from` to `to` beats: continuous shapes get a point per grid
/// step (sine segments curved to follow the wave), jumping shapes a pair of points at each jump
/// (the old value, then the new one, at the same beat). The first point is at `from`, the last
/// at `to`.
pub fn lfo_points(lfo: &Lfo, from: Beats, to: Beats) -> Result<Vec<AutomationPoint>, String> {
    if !(lfo.rate > 0.0 && lfo.rate.is_finite()) {
        return Err("`rate` must be more than 0 beats".into());
    }
    if to.is_nan() || from.is_nan() || to <= from {
        return Err("the range is empty".into());
    }
    let (step, jumps) = lfo.shape.grid(lfo.points_per_cycle.clamp(4, 64));
    let x0 = lfo.phase;
    let x1 = lfo.phase + (to - from) / lfo.rate;
    let per_point = if jumps { 2.0 } else { 1.0 };
    if (x1 - x0) / step * per_point > MAX_POINTS as f64 {
        return Err(format!(
            "that is more than {MAX_POINTS} points: use a slower rate or a shorter range"
        ));
    }
    let beat = |x: f64| from + (x - x0) * lfo.rate;
    const EPS: f64 = 1e-9;
    // Breakpoints in cycles: the ends and every grid line strictly between.
    let mut xs = vec![x0];
    let mut k = (x0 / step + EPS).floor() + 1.0;
    while k * step < x1 - EPS {
        xs.push(k * step);
        k += 1.0;
    }
    xs.push(x1);
    let mut out = Vec::with_capacity(xs.len() * 2);
    let last = xs.len() - 1;
    for (i, &x) in xs.iter().enumerate() {
        let b = beat(x).min(to);
        let left = lfo.val(lfo.unit(x - EPS));
        let right = lfo.val(lfo.unit(x));
        if i == last {
            out.push(AutomationPoint {
                beat: to,
                value: if jumps { left } else { right },
                curve: 0.0,
                shape: CurveShape::Linear,
            });
        } else if i > 0 && jumps {
            out.push(AutomationPoint {
                beat: b,
                value: left,
                curve: 0.0,
                shape: CurveShape::Linear,
            });
            out.push(AutomationPoint {
                beat: b,
                value: right,
                curve: 0.0,
                shape: CurveShape::Linear,
            });
        } else {
            out.push(AutomationPoint {
                beat: b,
                value: right,
                curve: 0.0,
                shape: CurveShape::Linear,
            });
        }
        if lfo.shape == Shape::Sine && i < last {
            let (ua, ub) = (lfo.unit(x), lfo.unit(xs[i + 1]));
            let um = lfo.unit((x + xs[i + 1]) / 2.0);
            if (ub - ua).abs() > 1e-9 {
                out.last_mut().unwrap().curve = fit_curve((um - ua) / (ub - ua));
            }
        }
    }
    Ok(out)
}

/// Rounds values for stepped params (choices, toggles).
fn snap(t: &Target, points: &mut [AutomationPoint]) {
    if t.param
        .is_some_and(|p| matches!(p.unit, Unit::Choice | Unit::Toggle))
    {
        for q in points {
            q.value = q.value.round();
            q.curve = 0.0;
        }
    }
}

fn automate_lfo(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mut plan = Plan::new(ctx);
    let p = plan.project();
    let ruler = Bars::of(p);
    let t = target_arg(p, a)?;
    let shape = Shape::parse(args::str(a, "shape")?)?;
    let (from, to) = range_arg(a, &ruler)?;
    let rate = length_arg(a, "rate", ruler.len_at(from))?
        .ok_or("missing argument `rate` (beats per cycle)")?;
    let (min, c1) = value_clamped(&t, a, "min")?;
    let (max, c2) = value_clamped(&t, a, "max")?;
    let phase = args::f64_or(a, "phase", 0.0)?;
    let phase = args::in_range("phase", phase, 0.0, 1.0)?;
    let seed = args::opt_u64(a, "seed")?.unwrap_or(1);
    let ppc = args::opt_u64(a, "points_per_cycle")?.unwrap_or(8);
    let ppc = args::in_range("points_per_cycle", ppc as f64, 4.0, 64.0)? as u32;
    let lfo = Lfo {
        shape,
        rate,
        min,
        max,
        phase,
        seed,
        points_per_cycle: ppc,
    };
    let mut new = lfo_points(&lfo, from, to)?;
    snap(&t, &mut new);
    let n = new.len();
    let points = splice(p, &t.target, from, to, new);
    let (lane, created) = write_lane(&mut plan, &t.target, points)?;
    let mut extra = json!({
        "drawn": n,
        "cycles": num((to - from) / rate),
        "min": min,
        "max": max,
    });
    if c1 || c2 {
        extra["clamped_to"] = json!(range_text(&t));
    }
    done(ctx, plan, lane, created, extra)
}

fn automate_ramp(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mut plan = Plan::new(ctx);
    let p = plan.project();
    let ruler = Bars::of(p);
    let t = target_arg(p, a)?;
    let (from, to) = range_arg(a, &ruler)?;
    let (v0, c1) = value_clamped(&t, a, "from_value")?;
    let (v1, c2) = value_clamped(&t, a, "to_value")?;
    let curve = args::f64_or(a, "curve", 0.0)?;
    let curve = args::in_range("curve", curve, -1.0, 1.0)? as f32;
    let shape = shape_arg(a.get("shape"))?;
    let mut new = vec![
        AutomationPoint {
            beat: from,
            value: v0,
            curve,
            shape,
        },
        AutomationPoint {
            beat: to,
            value: v1,
            curve: 0.0,
            shape: CurveShape::Linear,
        },
    ];
    snap(&t, &mut new);
    let points = splice(p, &t.target, from, to, new);
    let (lane, created) = write_lane(&mut plan, &t.target, points)?;
    let mut extra = json!({ "from_value": v0, "to_value": v1 });
    if c1 || c2 {
        extra["clamped_to"] = json!(range_text(&t));
    }
    done(ctx, plan, lane, created, extra)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Studio;

    fn lfo(shape: Shape) -> Lfo {
        Lfo {
            shape,
            rate: 4.0,
            min: -1.0,
            max: 1.0,
            phase: 0.0,
            seed: 7,
            points_per_cycle: 8,
        }
    }

    /// The engine's interpolation, to check what the points draw.
    fn at(pts: &[AutomationPoint], beat: f64) -> f32 {
        let i = pts.partition_point(|p| p.beat <= beat);
        if i == 0 {
            return pts[0].value;
        }
        if i == pts.len() {
            return pts[i - 1].value;
        }
        let (a, b) = (&pts[i - 1], &pts[i]);
        let t = (((beat - a.beat) / (b.beat - a.beat)) as f32).powf(4f32.powf(a.curve));
        a.value + (b.value - a.value) * t
    }

    #[test]
    fn lfo_shapes_stay_in_range_and_follow_the_wave() {
        for shape in [
            Shape::Sine,
            Shape::Triangle,
            Shape::SawUp,
            Shape::SawDown,
            Shape::Square,
            Shape::Random,
        ] {
            let pts = lfo_points(&lfo(shape), 2.0, 18.0).unwrap();
            assert_eq!(pts[0].beat, 2.0, "{shape:?}");
            assert_eq!(pts.last().unwrap().beat, 18.0, "{shape:?}");
            assert!(pts.windows(2).all(|w| w[0].beat <= w[1].beat), "{shape:?}");
            assert!(
                pts.iter().all(|q| (-1.0..=1.0).contains(&q.value)),
                "{shape:?}"
            );
        }
        // Sine: 8 curved points per cycle closely follow the real wave.
        let s = lfo(Shape::Sine);
        let pts = lfo_points(&s, 0.0, 8.0).unwrap();
        assert_eq!(pts.len(), 17);
        for i in 0..80 {
            let b = i as f64 * 0.1;
            let want = s.val(s.unit(b / 4.0));
            assert!(
                (at(&pts, b) - want).abs() < 0.05,
                "beat {b}: {} vs {want}",
                at(&pts, b)
            );
        }
        // Square: high then low, each edge a step pair.
        let pts = lfo_points(&lfo(Shape::Square), 0.0, 8.0).unwrap();
        assert_eq!(
            pts.iter().map(|q| q.value).collect::<Vec<_>>(),
            vec![1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0]
        );
        assert_eq!(at(&pts, 1.0), 1.0);
        assert_eq!(at(&pts, 3.0), -1.0);
        // Saw up rises over each cycle and drops at its end.
        let pts = lfo_points(&lfo(Shape::SawUp), 0.0, 8.0).unwrap();
        assert_eq!(pts[0].value, -1.0);
        assert!((at(&pts, 3.99) - 1.0).abs() < 0.01);
        assert_eq!(at(&pts, 4.0), -1.0);
        // Random is repeatable per seed and varies between cycles.
        let a = lfo_points(&lfo(Shape::Random), 0.0, 32.0).unwrap();
        assert_eq!(a, lfo_points(&lfo(Shape::Random), 0.0, 32.0).unwrap());
        let mut values: Vec<f32> = a.iter().map(|q| q.value).collect();
        values.dedup();
        assert!(values.len() >= 6, "{values:?}");
        assert!(lfo_points(
            &Lfo {
                rate: 0.001,
                ..lfo(Shape::Sine)
            },
            0.0,
            64.0
        )
        .is_err());
    }

    #[test]
    fn tools_write_lanes_that_undo() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic" }),
        );
        let v = s.ok(
            "automate_lfo",
            json!({ "track": "bass", "param": "Cutoff", "shape": "sine", "from": "2.1", "length": "2 bars",
                    "rate": "1 bar", "min": 200, "max": 99999 }),
        );
        assert_eq!(v["lane"]["created"], true, "{v}");
        assert_eq!(v["lane"]["clamped_to"], "20..20000 (hz)");
        let lane = &s.project().automation[0];
        assert_eq!(lane.points.first().unwrap().beat, 4.0);
        assert_eq!(lane.points.last().unwrap().beat, 12.0);
        assert!(lane
            .points
            .iter()
            .all(|q| (200.0..=20_000.0).contains(&q.value)));

        // A ramp replaces only its range; list describes the lane in human terms.
        s.ok(
            "automate_ramp",
            json!({ "device": "Bass", "param": "cutoff", "from": 6, "to": 8, "from_value": 500, "to_value": 900 }),
        );
        let l = s.ok("list_automation", json!({ "track": "Bass" }));
        assert_eq!(
            l["lanes"][0]["target"]["label"], "Bass/Basic: Cutoff",
            "{l}"
        );
        assert_eq!(l["lanes"][0]["target"]["unit"], "hz");
        let pts = &s.project().automation[0].points;
        assert!(pts.iter().any(|q| q.beat == 6.0 && q.value == 500.0));
        assert!(pts.iter().all(|q| !(q.beat > 6.0 && q.beat < 8.0)));
        assert_eq!(pts.last().unwrap().beat, 12.0);

        s.ok("set_automation", json!({ "track": "Bass", "target": "volume", "points": [[0, -12], { "beat": "2.1", "value": "-3dB", "curve": 0.5 }] }));
        s.ok(
            "enable_automation",
            json!({ "track": "Bass", "target": "volume", "enabled": false }),
        );
        assert_eq!(s.project().automation.len(), 2);
        assert!(!s.project().automation[1].enabled);
        assert!(s
            .call(
                "set_automation",
                json!({ "track": "Bass", "target": "pan", "points": [[0, 3]] })
            )
            .unwrap_err()
            .contains("out of range"));
        assert!(s
            .call(
                "set_automation",
                json!({ "track": "Bass", "param": "nope", "points": [] })
            )
            .unwrap_err()
            .contains("no parameter"));

        s.ok(
            "clear_automation",
            json!({ "track": "Bass", "target": "volume" }),
        );
        assert_eq!(s.project().automation.len(), 1);
        for _ in 0..4 {
            s.ok("undo", json!({}));
        }
        // Undo took back the clear, enable, volume lane and ramp; one more removes the LFO lane.
        assert_eq!(s.project().automation.len(), 1);
        s.ok("undo", json!({}));
        assert!(s.project().automation.is_empty());
    }

    #[test]
    fn a_send_is_a_target_by_its_return_name() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Pad", "instrument": "basic" }),
        );
        s.ok("create_track", json!({ "name": "Hall", "kind": "return" }));
        // No send yet: the error says how to make one.
        let e = s
            .call(
                "set_automation",
                json!({ "track": "Pad", "target": "send:Hall", "points": [[0, -30]] }),
            )
            .unwrap_err();
        assert!(e.contains("set_send"), "{e}");
        s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Pad", "sends": [{ "to": "Hall", "level_db": -8 }] }] }),
        );
        s.ok(
            "automate_ramp",
            json!({ "track": "Pad", "target": "send: hall", "from": 0, "to": 8, "from_value": -40, "to_value": 0 }),
        );
        let (pad, hall) = (s.project().tracks[0].id, s.project().tracks[1].id);
        let lane = &s.project().automation[0];
        assert_eq!(
            lane.target,
            AutomationTarget::SendLevel {
                track: pad,
                target: hall
            }
        );
        assert_eq!(lane.points.first().unwrap().value, -40.0);
        let l = s.ok("list_automation", json!({ "track": "Pad" }));
        let t = &l["lanes"][0]["target"];
        assert_eq!(t["type"], "send_level", "{l}");
        assert_eq!(t["label"], "Pad send → Hall");
        assert_eq!(t["unit"], "db");
        assert!(s
            .call(
                "set_automation",
                json!({ "track": "Pad", "target": "send:Hall", "points": [[0, 30]] })
            )
            .unwrap_err()
            .contains("out of range"));
        // Removing the send takes its lane; undo brings both back.
        s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Pad", "sends": [{ "to": "Hall", "level_db": null }] }] }),
        );
        assert!(s.project().automation.is_empty());
        s.ok("undo", json!({}));
        assert_eq!(s.project().automation.len(), 1);
    }

    #[test]
    fn points_and_ramps_take_a_segment_shape() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic" }),
        );
        s.ok(
            "set_automation",
            json!({ "track": "Bass", "target": "volume",
                    "points": [{ "beat": 0, "value": -12, "shape": "s_curve" }, [4, 0]] }),
        );
        let lane = &s.project().automation[0];
        assert_eq!(lane.points[0].shape, CurveShape::SCurve);
        assert_eq!(lane.points[1].shape, CurveShape::Linear);
        let l = s.ok("list_automation", json!({ "track": "Bass" }));
        assert_eq!(l["lanes"][0]["points"][0]["shape"], "s_curve", "{l}");
        assert!(l["lanes"][0]["points"][1].get("shape").is_none());
        s.ok(
            "automate_ramp",
            json!({ "device": "Bass", "param": "cutoff", "from": 0, "to": 4,
                    "from_value": 500, "to_value": 900, "shape": "exponential" }),
        );
        let ramp = s.project().automation.last().unwrap();
        assert_eq!(ramp.points[0].shape, CurveShape::Exponential);
        let bad = s.call(
            "automate_ramp",
            json!({ "device": "Bass", "param": "cutoff", "from": 0, "to": 4,
                    "from_value": 500, "to_value": 900, "shape": "wobbly" }),
        );
        assert!(bad.unwrap_err().contains("s_curve"));
    }
}
