//! Instruments and effects: find them, read and set their parameters by name with range checks,
//! load presets, add, remove, bypass and reorder effects.

use crate::notation::f32_num;
use crate::plan::{reply, Plan};
use crate::resolve::{self, Slot};
use crate::tools::tracks::{note_preset, Loaded};
use crate::{args, catalog, Ctx, Tool};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use studio_core::{Command, Device, Id, Project};
use studio_device::{DeviceInfo, DeviceRole, ParamInfo, Unit};

const DEVICE_DOC: &str = "Device id, or a path: \"Bass\" (track Bass's instrument), \"Bass/Reverb\" or \"Bass/2\" (an effect on Bass by name, kind or 1-based position), \"master/Limiter\"";

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_devices",
            description: "Every instrument and effect you can add, in `devices`: kind (for create_track / add_effect), name, category, description, preset count and parameters (id, name, group, range, default, unit, choices). `brief: true` leaves the parameters out; filter by `role` or `category`.",
            input_schema: || json!({ "type": "object", "properties": {
                "role": { "type": "string", "enum": ["instrument", "effect"] },
                "category": { "type": "string" },
                "brief": { "type": "boolean" },
            } }),
            call: list_devices,
        },
        Tool {
            name: "find_devices",
            description: "Search instruments and effects by words (\"warm pad\", \"808\", \"tape echo\", \"fm bass\") over kind, name, category, description and preset names and tags. Best matches first, each with the presets that match.",
            input_schema: || json!({ "type": "object", "properties": {
                "query": { "type": "string" },
                "role": { "type": "string", "enum": ["instrument", "effect"] },
            }, "required": ["query"] }),
            call: find_devices,
        },
        Tool {
            name: "list_presets",
            description: "The presets of a device kind (or of a device in the project), with their tags; `tag` or `query` narrows them.",
            input_schema: || json!({ "type": "object", "properties": {
                "kind": { "type": "string", "description": "Device kind, e.g. synth.fm4" },
                "device": { "type": ["integer", "string"], "description": DEVICE_DOC },
                "query": { "type": "string", "description": "Words in the preset name or tags" },
            } }),
            call: list_presets,
        },
        Tool {
            name: "get_device",
            description: "A device in the project: where it is, kind, bypass, and every parameter with its current value (and choice label), default, range and unit; `changed_only: true` lists only those off their default.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"], "description": DEVICE_DOC },
                "changed_only": { "type": "boolean" },
            }, "required": ["device"] }),
            call: get_device,
        },
        Tool {
            name: "set_params",
            description: "Set a device's parameters in one undoable step. Keys are parameter ids or names (\"cutoff\", \"Filter Cutoff\"); values are numbers in the parameter's unit, or strings: a choice label (\"saw\"), \"on\"/\"off\", a percentage of the range (\"50%\"), or a number with a unit (\"-6dB\", \"2.5kHz\", \"120ms\", \"0.5s\", \"+7st\"). Out-of-range values are rejected with the range.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"], "description": DEVICE_DOC },
                "params": { "type": "object", "description": "{param: value}" },
            }, "required": ["device", "params"] }),
            call: set_params,
        },
        Tool {
            name: "apply_preset",
            description: "Load a preset into a device (by preset name; a unique part of the name works). Every parameter is reset to the device default first, then the preset's values applied. Undoable.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"], "description": DEVICE_DOC },
                "preset": { "type": "string" },
            }, "required": ["device", "preset"] }),
            call: apply_preset,
        },
        Tool {
            name: "add_effect",
            description: "Insert an effect on a track's chain (id or name) or on \"master\": `effect` is a kind (\"fx.delay\"), short name (\"delay\") or search words (\"tape echo\"). Optional preset, params (as in set_params), name and 1-based position (default: end of the chain). One undoable step; returns the device id.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"], "description": "Track id or name, or \"master\"" },
                "effect": { "type": "string" },
                "kind": { "type": "string", "description": "Same as `effect`" },
                "preset": { "type": "string" },
                "params": { "type": "object" },
                "name": { "type": "string" },
                "position": { "type": "integer", "minimum": 1 },
                "apply_taste": crate::tools::taste_apply::schema(),
            }, "required": ["track"] }),
            call: add_effect,
        },
        Tool {
            name: "edit_device",
            description: "Bypass or enable a device (`bypass`), move an effect to a 1-based `position` in its chain, or `remove` it (an instrument is cleared). One undoable step.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"], "description": DEVICE_DOC },
                "bypass": { "type": "boolean" },
                "position": { "type": "integer", "minimum": 1 },
                "remove": { "type": "boolean" },
            }, "required": ["device"] }),
            call: edit_device,
        },
        Tool {
            name: "set_device_data",
            description: "Set a device's string value, such as a sampler's \"sample\" (a WAV path); an empty value removes the key. Undoable.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"], "description": DEVICE_DOC },
                "key": { "type": "string" },
                "value": { "type": "string" },
            }, "required": ["device", "key", "value"] }),
            call: set_device_data,
        },
    ]
}

fn role_arg(a: &Value) -> Result<Option<DeviceRole>, String> {
    match args::opt_str(a, "role")? {
        None => Ok(None),
        Some("instrument") => Ok(Some(DeviceRole::Instrument)),
        Some("effect") => Ok(Some(DeviceRole::Effect)),
        Some(r) => Err(format!("`role` is \"instrument\" or \"effect\", got {r:?}")),
    }
}

fn brief(i: &DeviceInfo) -> Value {
    json!({
        "kind": i.kind,
        "name": i.name,
        "role": i.role,
        "category": i.category,
        "description": i.description,
        "presets": catalog::presets(i.kind).len(),
    })
}

fn list_devices(_: &mut Ctx, a: &Value) -> Result<Value, String> {
    let role = role_arg(a)?;
    let category = args::opt_str(a, "category")?;
    let short = args::bool_or(a, "brief", false)?;
    let list: Vec<Value> = catalog::infos(role)
        .into_iter()
        .filter(|i| category.is_none_or(|c| i.category.eq_ignore_ascii_case(c)))
        .map(|i| {
            let mut v = brief(i);
            if !short {
                let mut params = serde_json::to_value(i.params).unwrap_or_default();
                for p in params.as_array_mut().into_iter().flatten() {
                    for k in ["min", "max", "default"] {
                        if let Some(x) = p.get(k).and_then(Value::as_f64) {
                            p[k] = json!(f32_num(x as f32));
                        }
                    }
                }
                v["params"] = params;
            }
            v
        })
        .collect();
    // An object: MCP's structuredContent must be a record, not an array.
    Ok(json!({ "devices": list }))
}

fn preset_matches(kind: &str, query: &str) -> Vec<&'static str> {
    let words: Vec<String> = query
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    catalog::presets(kind)
        .iter()
        .filter(|p| {
            let name = p.name.to_ascii_lowercase();
            words.iter().any(|w| {
                name.contains(w.as_str()) || p.tags.iter().any(|t| t.eq_ignore_ascii_case(w))
            })
        })
        .map(|p| p.name)
        .collect()
}

fn find_devices(_: &mut Ctx, a: &Value) -> Result<Value, String> {
    let query = args::str(a, "query")?;
    let role = role_arg(a)?;
    let mut found = catalog::search(role, query);
    if found.is_empty() {
        // No device matches every word: rank by any word instead.
        let mut any: BTreeMap<&str, (&'static DeviceInfo, u32)> = BTreeMap::new();
        for w in query.split_whitespace() {
            for (i, s) in catalog::search(role, w) {
                any.entry(i.kind).or_insert((i, 0)).1 += s;
            }
        }
        found = any.into_values().collect();
        found.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.kind.cmp(b.0.kind)));
    }
    let list: Vec<Value> = found
        .iter()
        .take(12)
        .map(|(i, score)| {
            let mut v = brief(i);
            v["score"] = json!(score);
            v["matching_presets"] = json!(preset_matches(i.kind, query));
            v
        })
        .collect();
    Ok(json!({ "query": query, "devices": list }))
}

fn list_presets(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let kind = match (
        args::opt_str(a, "kind")?,
        a.get("device").filter(|v| !v.is_null()),
    ) {
        (Some(k), _) => catalog::resolve_kind(None, k)?.kind,
        (None, Some(d)) => {
            let p = ctx.session.project();
            let id = resolve::device(p, d)?;
            let d = p.device(id).unwrap();
            catalog::info(&d.kind)
                .ok_or_else(|| format!("unknown device kind {}", d.kind))?
                .kind
        }
        (None, None) => return Err("give `kind` or `device`".into()),
    };
    let query = args::opt_str(a, "query")?;
    let names = query.map(|q| preset_matches(kind, q));
    let list: Vec<Value> = catalog::presets(kind)
        .iter()
        .filter(|p| names.as_ref().is_none_or(|n| n.contains(&p.name)))
        .map(|p| json!({ "name": p.name, "tags": p.tags }))
        .collect();
    Ok(json!({ "kind": kind, "presets": list }))
}

fn unit_name(u: Unit) -> Value {
    serde_json::to_value(u).unwrap_or_default()
}

fn device_info(d: &Device) -> Result<&'static DeviceInfo, String> {
    catalog::info(&d.kind).ok_or_else(|| format!("device {} has an unknown kind {}", d.id, d.kind))
}

fn where_is(p: &Project, id: Id) -> Value {
    match resolve::locate(p, id) {
        Some(l) => {
            let owner = l.track.map_or("master".to_string(), |t| t.name.clone());
            match l.slot {
                Slot::Instrument => json!({ "track": owner, "slot": "instrument" }),
                Slot::Effect(i) => json!({ "track": owner, "slot": "effect", "position": i + 1 }),
            }
        }
        None => Value::Null,
    }
}

fn get_device(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let id = resolve::device_arg(p, a, "device")?;
    let d = p.device(id).unwrap();
    let info = device_info(d)?;
    let changed_only = args::bool_or(a, "changed_only", false)?;
    let params: Vec<Value> = info
        .params
        .iter()
        .filter_map(|pi| {
            let value = d.params.get(pi.id).copied().unwrap_or(pi.default);
            let changed = (value - pi.default).abs() > 1e-6;
            if changed_only && !changed {
                return None;
            }
            let mut v = json!({
                "id": pi.id,
                "name": pi.name,
                "value": f32_num(value),
                "default": f32_num(pi.default),
                "min": f32_num(pi.min),
                "max": f32_num(pi.max),
                "unit": unit_name(pi.unit),
            });
            if !pi.group.is_empty() {
                v["group"] = json!(pi.group);
            }
            if pi.unit == Unit::Choice {
                v["label"] = json!(pi.choices.get(value.round() as usize));
                v["choices"] = json!(pi.choices);
            }
            Some(v)
        })
        .collect();
    Ok(json!({
        "id": id,
        "kind": d.kind,
        "name": d.name,
        "device": info.name,
        "at": where_is(p, id),
        "bypass": d.bypass,
        "data": d.data,
        "params": params,
        "presets": catalog::presets(info.kind).iter().map(|p| p.name).collect::<Vec<_>>(),
    }))
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// A parameter of a device by id or name ("cutoff", "Filter Cutoff", "filter_cutoff").
pub fn param<'a>(info: &'a DeviceInfo, key: &str) -> Result<&'a ParamInfo, String> {
    let k = norm(key);
    info.params
        .iter()
        .find(|p| p.id == key)
        .or_else(|| {
            info.params
                .iter()
                .find(|p| norm(p.id) == k || norm(p.name) == k)
        })
        .or_else(|| {
            info.params
                .iter()
                .find(|p| norm(&format!("{}{}", p.group, p.name)) == k)
        })
        .ok_or_else(|| {
            format!(
                "{} has no parameter {key:?}; parameters: {}",
                info.kind,
                info.params
                    .iter()
                    .map(|p| p.id)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
}

fn range_text(p: &ParamInfo) -> String {
    if p.unit == Unit::Choice {
        return format!("one of {}", p.choices.join(", "));
    }
    let u = unit_name(p.unit);
    format!("{}..{} ({})", p.min, p.max, u.as_str().unwrap_or(""))
}

/// A parameter value from a number, bool or string (choice label, "on", "50%", "-6dB", "2kHz"...),
/// checked against the parameter's range.
pub fn param_value(p: &ParamInfo, v: &Value) -> Result<f32, String> {
    let bad = |what: String| format!("`{}`: {what}; expects {}", p.id, range_text(p));
    let x: f64 = match v {
        Value::Bool(b) => *b as u8 as f64,
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => {
            let t = s.trim().to_ascii_lowercase();
            if p.unit == Unit::Choice {
                if let Some(i) = p.choices.iter().position(|c| c.eq_ignore_ascii_case(&t)) {
                    return Ok(i as f32);
                }
                // Numbered labels ("5: 2>1 + 4>3"): the number alone picks its label.
                if let Some(i) = p
                    .choices
                    .iter()
                    .position(|c| c.split_once(':').is_some_and(|(n, _)| n.trim() == t))
                {
                    return Ok(i as f32);
                }
                let starts: Vec<usize> = (0..p.choices.len())
                    .filter(|i| p.choices[*i].to_ascii_lowercase().starts_with(&t))
                    .collect();
                if let [i] = starts.as_slice() {
                    return Ok(*i as f32);
                }
            }
            match t.as_str() {
                "on" | "true" | "yes" => 1.0,
                "off" | "false" | "no" => 0.0,
                _ => {
                    if let Some(pct) = t.strip_suffix('%') {
                        let pct: f64 = pct
                            .trim()
                            .parse()
                            .map_err(|_| bad(format!("{s:?} is not a percentage")))?;
                        p.min as f64 + (p.max - p.min) as f64 * pct / 100.0
                    } else {
                        with_unit(&t, p.unit).ok_or_else(|| bad(format!("{s:?} is not a value")))?
                    }
                }
            }
        }
        _ => return Err(bad(format!("{v} is not a value"))),
    };
    if !x.is_finite() {
        return Err(bad(format!("{v} is not a number")));
    }
    let x = x as f32;
    let eps = (p.max - p.min).abs() * 1e-6;
    if x < p.min - eps || x > p.max + eps {
        return Err(bad(format!("{v} is out of range")));
    }
    if p.unit == Unit::Choice && (x - x.round()).abs() > 1e-6 {
        return Err(bad(format!("{v} is not a choice index")));
    }
    Ok(x.clamp(p.min, p.max))
}

/// A number with an optional unit suffix, converted to the parameter's unit.
fn with_unit(t: &str, unit: Unit) -> Option<f64> {
    let t = t.trim().trim_start_matches('+');
    let split = t
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == 'e'))
        .unwrap_or(t.len());
    let (n, suffix) = t.split_at(split);
    let n: f64 = n.parse().ok()?;
    let mult = match (suffix.trim(), unit) {
        ("", _) => 1.0,
        ("khz" | "k", Unit::Hz) => 1000.0,
        ("hz", Unit::Hz) => 1.0,
        ("db", Unit::Db) => 1.0,
        ("ms", Unit::Ms) => 1.0,
        ("s" | "sec", Unit::Ms) => 1000.0,
        ("s" | "sec", Unit::Seconds) => 1.0,
        ("ms", Unit::Seconds) => 0.001,
        ("st" | "semi" | "semitones", Unit::Semitones) => 1.0,
        ("ct" | "cents", Unit::Cents) => 1.0,
        ("x" | ":1", Unit::Ratio) => 1.0,
        ("bpm", Unit::Bpm) => 1.0,
        _ => return None,
    };
    Some(n * mult)
}

/// Parameter values from a `{param: value}` object, validated for `info`.
pub fn params_arg(info: &DeviceInfo, v: &Value) -> Result<BTreeMap<String, f32>, String> {
    let obj = v
        .as_object()
        .ok_or("`params` is an object like {\"cutoff\": 800, \"wave\": \"saw\"}")?;
    let mut out = BTreeMap::new();
    for (k, v) in obj {
        let p = param(info, k)?;
        out.insert(p.id.to_string(), param_value(p, v)?);
    }
    Ok(out)
}

fn set_params(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let id = resolve::device_arg(p, a, "device")?;
    let info = device_info(p.device(id).unwrap())?;
    let params = params_arg(info, a.get("params").unwrap_or(&Value::Null))?;
    if params.is_empty() {
        return Err("`params` is empty".into());
    }
    let mut plan = Plan::new(ctx);
    plan.push(Command::SetParams {
        device: id,
        params: params.clone(),
    })?;
    plan.commit(ctx)?;
    let set: BTreeMap<&String, f64> = params.iter().map(|(k, &v)| (k, f32_num(v))).collect();
    Ok(reply(ctx, json!({ "device": id, "set": set })))
}

fn push_preset(
    plan: &mut Plan,
    device: Id,
    info: &'static DeviceInfo,
    name: &str,
) -> Result<Loaded, String> {
    let p = catalog::preset(info.kind, name)?;
    plan.push(Command::SetParams {
        device,
        params: catalog::preset_params(info, p),
    })?;
    Ok(Some((device, info.kind, p.name)))
}

fn apply_preset(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let id = resolve::device_arg(p, a, "device")?;
    let info = device_info(p.device(id).unwrap())?;
    let mut plan = Plan::new(ctx);
    let loaded = push_preset(&mut plan, id, info, args::str(a, "preset")?)?;
    plan.commit(ctx)?;
    note_preset(ctx, loaded);
    let preset = loaded.map(|l| l.2);
    Ok(reply(ctx, json!({ "device": id, "preset": preset })))
}

/// `None` for the master chain, else the track.
fn chain_owner(p: &Project, v: &Value) -> Result<Option<Id>, String> {
    let master = v.is_null()
        || v.as_str().is_some_and(|s| {
            s.trim().eq_ignore_ascii_case("master")
                && !p
                    .tracks
                    .iter()
                    .any(|t| t.name.eq_ignore_ascii_case("master"))
        });
    if master {
        Ok(None)
    } else {
        resolve::track(p, v).map(Some)
    }
}

fn add_effect(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let track = chain_owner(p, a.get("track").unwrap_or(&Value::Null))?;
    // `kind` reads as well as `effect`: create_track and list_devices call it a kind.
    let query = match args::opt_str(a, "effect")? {
        Some(e) => e,
        None => args::opt_str(a, "kind")?.ok_or(
            "missing argument `effect` (an effect kind such as \"fx.reverb\", or search words)",
        )?,
    };
    let info = catalog::resolve_kind(Some(DeviceRole::Effect), query)?;
    let index = match args::opt_u64(a, "position")? {
        Some(0) => return Err("`position` starts at 1".into()),
        Some(n) => Some(n as usize - 1),
        None => None,
    };
    let name = args::opt_str(a, "name")?.unwrap_or(info.name).to_string();
    let mut plan = Plan::new(ctx);
    let device = plan.create(Command::AddEffect {
        track,
        kind: info.kind.into(),
        name: Some(name.clone()),
        index,
    })?;
    let mut loaded = None;
    if let Some(preset) = args::opt_str(a, "preset")? {
        loaded = push_preset(&mut plan, device, info, preset)?;
    }
    let given = a.get("params").filter(|v| !v.is_null());
    // Taste sets what the agent left out, unless a preset says how the device should sound.
    let mut from_taste = None;
    // The agent's params by their ids (it may name them as the device shows them).
    let given = given.map(|v| params_arg(info, v)).transpose()?;
    let merged = if crate::tools::taste_apply::wanted(a) && loaded.is_none() {
        let taken: std::collections::BTreeMap<String, f32> =
            crate::tools::taste_apply::Taste::load(ctx)
                .params(info.kind)
                .into_iter()
                .filter(|(k, _)| given.as_ref().is_none_or(|g| !g.contains_key(k)))
                .collect();
        if !taken.is_empty() {
            from_taste = Some(json!(taken));
        }
        let mut all = taken;
        all.extend(given.unwrap_or_default());
        Some(all).filter(|m| !m.is_empty())
    } else {
        given
    };
    if let Some(params) = merged {
        plan.push(Command::SetParams { device, params })?;
    }
    let at = where_is(plan.project(), device);
    plan.commit(ctx)?;
    note_preset(ctx, loaded);
    let mut out = json!({ "device": device, "kind": info.kind, "name": name, "at": at, "preset": loaded.map(|l| l.2) });
    if let Some(t) = from_taste {
        out["taste_applied"] = json!({ "params": t });
    }
    Ok(reply(ctx, out))
}

fn edit_device(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let device = resolve::device_arg(p, a, "device")?;
    let mut plan = Plan::new(ctx);
    if let Some(bypass) = args::opt_bool(a, "bypass")? {
        plan.push(Command::SetBypass { device, bypass })?;
    }
    if let Some(pos) = args::opt_u64(a, "position")? {
        if pos == 0 {
            return Err("`position` starts at 1".into());
        }
        if matches!(
            resolve::locate(plan.project(), device).map(|l| l.slot),
            Some(Slot::Instrument)
        ) {
            return Err("an instrument has no chain position; move effects".into());
        }
        plan.push(Command::MoveEffect {
            device,
            index: pos as usize - 1,
        })?;
    }
    let remove = args::bool_or(a, "remove", false)?;
    if remove {
        plan.push(Command::RemoveDevice { device })?;
    }
    if plan.is_empty() {
        return Err("nothing to change: give bypass, position or remove".into());
    }
    let at = where_is(plan.project(), device);
    plan.commit(ctx)?;
    Ok(reply(
        ctx,
        json!({ "device": device, "removed": remove, "at": at }),
    ))
}

fn set_device_data(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let device = resolve::device_arg(ctx.session.project(), a, "device")?;
    let key = args::str(a, "key")?.to_string();
    let value = args::str(a, "value")?.to_string();
    let mut plan = Plan::new(ctx);
    plan.push(Command::SetDeviceData { device, key, value })?;
    plan.commit(ctx)?;
    Ok(reply(ctx, json!({ "device": device })))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn numbered_choice_labels_take_their_number() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "synth.dx" }),
        );
        let algo =
            |s: &Studio| s.project().tracks[0].instrument.as_ref().unwrap().params["algorithm"];
        // "1" is algorithm 1, not the second label, though "10: ..." to "19: ..." start with it too.
        s.ok(
            "set_params",
            json!({ "device": "Keys", "params": { "algorithm": "1" } }),
        );
        assert_eq!(algo(&s), 0.0);
        s.ok(
            "set_params",
            json!({ "device": "Keys", "params": { "algorithm": "32" } }),
        );
        assert_eq!(algo(&s), 31.0);
        s.ok(
            "set_params",
            json!({ "device": "Keys", "params": { "algorithm": "5: 2>1 + 4>3 + 6>5" } }),
        );
        assert_eq!(algo(&s), 4.0);
        s.ok(
            "set_params",
            json!({ "device": "Keys", "params": { "algorithm": 2 } }),
        );
        assert_eq!(algo(&s), 2.0);
    }

    #[test]
    fn params_by_name_with_ranges_and_presets() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.basic" }),
        );
        let d = s.ok("get_device", json!({ "device": "Lead" }));
        let params = d["params"].as_array().unwrap();
        let first = &params[0];
        let id = first["id"].as_str().unwrap().to_string();
        let max = first["max"].as_f64().unwrap();
        let err = s
            .call(
                "set_params",
                json!({ "device": "Lead", "params": { &id: max + 1000.0 } }),
            )
            .unwrap_err();
        assert!(err.contains("out of range"), "{err}");
        s.ok(
            "set_params",
            json!({ "device": "Lead", "params": { &id: "100%" } }),
        );
        let dev = s.project().tracks[0].instrument.as_ref().unwrap();
        assert_eq!(crate::notation::f32_num(dev.params[&id]), max);
        // Values echo without f32 noise (0.2, not 0.20000000298023224).
        let p = params
            .iter()
            .find(|p| {
                p["unit"] != "choice"
                    && p["min"].as_f64() <= Some(0.2)
                    && p["max"].as_f64() >= Some(0.2)
            })
            .expect("a parameter that takes 0.2");
        let pid = p["id"].as_str().unwrap();
        let v = s.ok(
            "set_params",
            json!({ "device": "Lead", "params": { pid: 0.2 } }),
        );
        assert_eq!(v["set"][pid].to_string(), "0.2");
        let d = s.ok("get_device", json!({ "device": "Lead" }));
        let got = d["params"]
            .as_array()
            .unwrap()
            .iter()
            .find(|q| q["id"] == pid)
            .unwrap();
        assert_eq!(got["value"].to_string(), "0.2");
        assert!(s
            .call(
                "set_params",
                json!({ "device": "Lead", "params": { "nope": 1 } })
            )
            .unwrap_err()
            .contains("no parameter"));
        // Choice params take labels.
        if let Some(c) = params.iter().find(|p| p["unit"] == "choice") {
            let label = c["choices"].as_array().unwrap().last().unwrap().clone();
            s.ok(
                "set_params",
                json!({ "device": "Lead", "params": { c["name"].as_str().unwrap(): label } }),
            );
        }
        let presets = s.ok("list_presets", json!({ "kind": "synth.basic" }));
        if let Some(p) = presets["presets"].as_array().unwrap().first() {
            s.ok(
                "apply_preset",
                json!({ "device": "Lead", "preset": p["name"] }),
            );
        }
    }

    #[test]
    fn effects_on_tracks_and_master() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Drums", "instrument": "basic" }),
        );
        let fx = s.ok(
            "add_effect",
            json!({ "track": "Drums", "effect": "bitcrush" }),
        );
        assert_eq!(fx["at"]["position"], 1);
        let m = s.ok(
            "add_effect",
            json!({ "track": "master", "effect": "fx.bitcrush", "name": "Crush" }),
        );
        assert_eq!(m["at"]["track"], "master");
        s.ok(
            "edit_device",
            json!({ "device": "master/crush", "bypass": true }),
        );
        assert!(s.project().master.effects[0].bypass);
        s.ok(
            "edit_device",
            json!({ "device": "Drums/1", "remove": true }),
        );
        assert!(s.project().tracks[0].bus.effects.is_empty());
        let found = s.ok("find_devices", json!({ "query": "bitcrush" }));
        assert_eq!(found["devices"][0]["kind"], "fx.bitcrush");
        assert!(s
            .call("add_effect", json!({ "track": "Drums", "effect": "zzzz" }))
            .is_err());
    }
}
