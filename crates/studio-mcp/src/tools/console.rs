//! The console: input trim, polarity, stereo width, solo safe, fader link groups, VCA faders,
//! the pan law and mixer scenes. Each call is one undoable step.

use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, Id, PanLaw, Project};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "get_console",
            description: "The console beyond levels and pans: the pan law; per track its input trim_db, phase_invert, stereo width (0 mono, 1 as is, 2 wide), solo_safe, link group (A-Z or null) and VCA; the VCA faders (id, name, volume_db, mute, tracks); and the stored mixer scenes (id, name).",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: get_console,
        },
        Tool {
            name: "set_console",
            description: "Set console strips in one undoable step: `tracks` is a list of {track (id or name), trim_db (-24..24, before the inserts), phase_invert, width (0..2, after the inserts), solo_safe (other solos never silence it), link (a letter A-Z, or null to unlink: linked faders, mutes and solos move together in the mixer), vca (a VCA's id or name, or null)}; `pan_law` is one of compensated (default: centre at unity), minus3, minus4_5, minus6 or balance.",
            input_schema: || json!({ "type": "object", "properties": {
                "tracks": { "type": "array", "items": { "type": "object", "properties": {
                    "track": { "type": ["integer", "string"] },
                    "trim_db": { "type": "number" },
                    "phase_invert": { "type": "boolean" },
                    "width": { "type": "number" },
                    "solo_safe": { "type": "boolean" },
                    "link": { "type": ["string", "null"], "description": "A-Z, or null" },
                    "vca": { "type": ["integer", "string", "null"] },
                }, "required": ["track"] } },
                "pan_law": { "type": "string", "enum": ["compensated", "minus3", "minus4_5", "minus6", "balance"] },
            } }),
            call: set_console,
        },
        Tool {
            name: "vca",
            description: "VCA faders: a VCA adds its level to every track on it (and its mute mutes them) without moving their faders, so the balance stays. `action` create (with optional name and tracks), set (vca, and any of name, volume_db -144..24, mute, tracks to put on it), or remove (vca; its tracks keep their faders).",
            input_schema: || json!({ "type": "object", "properties": {
                "action": { "type": "string", "enum": ["create", "set", "remove"] },
                "vca": { "type": ["integer", "string"], "description": "Id or name (set, remove)" },
                "name": { "type": "string" },
                "volume_db": { "type": "number" },
                "mute": { "type": "boolean" },
                "tracks": { "type": "array", "items": { "type": ["integer", "string"] } },
            }, "required": ["action"] }),
            call: vca,
        },
        Tool {
            name: "mixer_scene",
            description: "Mixer scenes: snapshots of every level, pan, mute, solo, trim, polarity, width, send, VCA and the master level (not the effects). `action` save (a new scene, optional name; or over an existing `scene`), recall (scene: sets the console back in one undo step), rename (scene, name), remove (scene), or list.",
            input_schema: || json!({ "type": "object", "properties": {
                "action": { "type": "string", "enum": ["save", "recall", "rename", "remove", "list"] },
                "scene": { "type": ["integer", "string"], "description": "Id or name" },
                "name": { "type": "string" },
            }, "required": ["action"] }),
            call: mixer_scene,
        },
    ]
}

fn law_name(law: PanLaw) -> &'static str {
    match law {
        PanLaw::Compensated => "compensated",
        PanLaw::Minus3 => "minus3",
        PanLaw::Minus4_5 => "minus4_5",
        PanLaw::Minus6 => "minus6",
        PanLaw::Balance => "balance",
    }
}

fn letter(link: Option<u8>) -> Value {
    link.map_or(Value::Null, |l| json!(((b'A' + l) as char).to_string()))
}

fn get_console(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let tracks: Vec<Value> = p
        .tracks
        .iter()
        .map(|t| {
            json!({
                "id": t.id,
                "name": t.name,
                "trim_db": t.bus.trim_db,
                "phase_invert": t.bus.phase_invert,
                "width": t.bus.width,
                "solo_safe": t.solo_safe,
                "link": letter(t.link),
                "vca": t.vca,
            })
        })
        .collect();
    let vcas: Vec<Value> = p
        .vcas
        .iter()
        .map(|v| {
            json!({
                "id": v.id,
                "name": v.name,
                "volume_db": v.volume_db,
                "mute": v.mute,
                "tracks": p.tracks.iter().filter(|t| t.vca == Some(v.id)).map(|t| t.id).collect::<Vec<_>>(),
            })
        })
        .collect();
    let scenes: Vec<Value> = p
        .scenes
        .iter()
        .map(|s| json!({ "id": s.id, "name": s.name }))
        .collect();
    Ok(json!({
        "pan_law": law_name(p.pan_law),
        "tracks": tracks,
        "vcas": vcas,
        "scenes": scenes,
        "revision": ctx.session.revision(),
    }))
}

/// A VCA by id or (case-insensitive) name.
fn vca_id(p: &Project, v: &Value) -> Result<Id, String> {
    if let Some(id) = v.as_u64() {
        return p
            .vca(id)
            .map(|v| v.id)
            .ok_or_else(|| format!("no VCA {id}"));
    }
    let name = v.as_str().ok_or("a VCA is its id or name")?;
    p.vcas
        .iter()
        .find(|x| x.name.eq_ignore_ascii_case(name))
        .map(|x| x.id)
        .ok_or_else(|| format!("no VCA named {name:?}"))
}

/// A scene by id or (case-insensitive) name.
fn scene_id(p: &Project, v: &Value) -> Result<Id, String> {
    if let Some(id) = v.as_u64() {
        return p
            .scenes
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.id)
            .ok_or_else(|| format!("no mixer scene {id}"));
    }
    let name = v.as_str().ok_or("a scene is its id or name")?;
    p.scenes
        .iter()
        .find(|x| x.name.eq_ignore_ascii_case(name))
        .map(|x| x.id)
        .ok_or_else(|| format!("no mixer scene named {name:?}"))
}

fn link_arg(v: &Value) -> Result<Option<u8>, String> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) => {
            let c = s.trim().to_ascii_uppercase();
            match c.as_bytes() {
                [b] if b.is_ascii_uppercase() => Ok(Some(b - b'A')),
                _ => Err(format!("`link` is a letter A-Z or null, not {s:?}")),
            }
        }
        _ => Err("`link` is a letter A-Z or null".into()),
    }
}

fn set_console(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mut plan = Plan::new(ctx);
    if let Some(law) = args::opt::<PanLaw>(a, "pan_law")? {
        plan.push(Command::SetPanLaw { law })?;
    }
    if let Some(list) = a.get("tracks").filter(|v| !v.is_null()) {
        let list = list.as_array().ok_or("`tracks` is a list of strips")?;
        for (i, item) in list.iter().enumerate() {
            let at = |e: String| format!("tracks[{i}]: {e}");
            let track = resolve::track_arg(plan.project(), item, "track").map_err(at)?;
            if let Some(v) = args::opt_f64(item, "trim_db").map_err(at)? {
                let trim_db = args::in_range("trim_db", v, -24.0, 24.0).map_err(at)? as f32;
                plan.push(Command::SetTrackTrim { track, trim_db })?;
            }
            if let Some(invert) = args::opt_bool(item, "phase_invert").map_err(at)? {
                plan.push(Command::SetTrackPhase { track, invert })?;
            }
            if let Some(v) = args::opt_f64(item, "width").map_err(at)? {
                let width = args::in_range("width", v, 0.0, 2.0).map_err(at)? as f32;
                plan.push(Command::SetTrackWidth { track, width })?;
            }
            if let Some(safe) = args::opt_bool(item, "solo_safe").map_err(at)? {
                plan.push(Command::SetTrackSoloSafe { track, safe })?;
            }
            if let Some(v) = item.get("link") {
                let link = link_arg(v).map_err(at)?;
                plan.push(Command::SetTrackLink { track, link })?;
            }
            if let Some(v) = item.get("vca") {
                let vca = match v {
                    Value::Null => None,
                    v => Some(vca_id(plan.project(), v).map_err(at)?),
                };
                plan.push(Command::SetTrackVca { track, vca })?;
            }
        }
    }
    if plan.is_empty() {
        return Err("nothing to change: give tracks or pan_law".into());
    }
    let changes = plan.len();
    plan.commit(ctx)?;
    let out = get_console(ctx, &Value::Null)?;
    Ok(reply(ctx, json!({ "changes": changes, "console": out })))
}

fn track_list(p: &Project, a: &Value) -> Result<Vec<Id>, String> {
    match a.get("tracks").filter(|v| !v.is_null()) {
        None => Ok(Vec::new()),
        Some(Value::Array(list)) => list
            .iter()
            .enumerate()
            .map(|(i, v)| resolve::track(p, v).map_err(|e| format!("tracks[{i}]: {e}")))
            .collect(),
        Some(_) => Err("`tracks` is a list of track ids or names".into()),
    }
}

fn vca(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mut plan = Plan::new(ctx);
    let action = args::str(a, "action")?;
    let tracks = track_list(plan.project(), a)?;
    let id = match action {
        "create" => {
            let name = args::opt_str(a, "name")?.map(str::to_string);
            let id = plan.create(Command::AddVca { name, tracks })?;
            push_vca_settings(&mut plan, id, a)?;
            id
        }
        "set" => {
            let id = vca_id(plan.project(), a.get("vca").ok_or("`vca` is required")?)?;
            if let Some(name) = args::opt_str(a, "name")? {
                plan.push(Command::RenameVca {
                    vca: id,
                    name: name.to_string(),
                })?;
            }
            for track in tracks {
                plan.push(Command::SetTrackVca {
                    track,
                    vca: Some(id),
                })?;
            }
            push_vca_settings(&mut plan, id, a)?;
            id
        }
        "remove" => {
            let id = vca_id(plan.project(), a.get("vca").ok_or("`vca` is required")?)?;
            plan.push(Command::RemoveVca { vca: id })?;
            id
        }
        other => return Err(format!("unknown action {other:?}: create, set or remove")),
    };
    if plan.is_empty() {
        return Err("nothing to change".into());
    }
    plan.commit(ctx)?;
    let out = get_console(ctx, &Value::Null)?;
    Ok(reply(ctx, json!({ "vca": id, "console": out })))
}

fn push_vca_settings(plan: &mut Plan, vca: Id, a: &Value) -> Result<(), String> {
    if let Some(v) = args::opt_f64(a, "volume_db")? {
        let volume_db = args::in_range("volume_db", v, -144.0, 24.0)? as f32;
        plan.push(Command::SetVcaVolume { vca, volume_db })?;
    }
    if let Some(mute) = args::opt_bool(a, "mute")? {
        plan.push(Command::SetVcaMute { vca, mute })?;
    }
    Ok(())
}

fn mixer_scene(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let action = args::str(a, "action")?;
    if action == "list" {
        return get_console(ctx, &Value::Null).map(|v| json!({ "scenes": v["scenes"] }));
    }
    let mut plan = Plan::new(ctx);
    let scene = |plan: &Plan| -> Result<Id, String> {
        scene_id(plan.project(), a.get("scene").ok_or("`scene` is required")?)
    };
    let name = args::opt_str(a, "name")?.map(str::to_string);
    let id = match action {
        "save" => match a.get("scene").filter(|v| !v.is_null()) {
            Some(v) => {
                let id = scene_id(plan.project(), v)?;
                plan.push(Command::SaveMixerScene {
                    name,
                    scene: Some(id),
                })?;
                id
            }
            None => plan.create(Command::SaveMixerScene { name, scene: None })?,
        },
        "recall" => {
            let id = scene(&plan)?;
            plan.push(Command::RecallMixerScene { scene: id })?;
            id
        }
        "rename" => {
            let id = scene(&plan)?;
            let name = name.ok_or("`name` is required")?;
            plan.push(Command::RenameMixerScene { scene: id, name })?;
            id
        }
        "remove" => {
            let id = scene(&plan)?;
            plan.push(Command::RemoveMixerScene { scene: id })?;
            id
        }
        other => {
            return Err(format!(
                "unknown action {other:?}: save, recall, rename, remove or list"
            ))
        }
    };
    plan.commit(ctx)?;
    let scenes = get_console(ctx, &Value::Null)?["scenes"].clone();
    Ok(reply(ctx, json!({ "scene": id, "scenes": scenes })))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn console_strips_vcas_and_scenes() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Kick", "instrument": "basic" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Snare", "instrument": "basic" }),
        );
        let v = s.ok(
            "set_console",
            json!({ "pan_law": "minus3", "tracks": [
                { "track": "kick", "trim_db": -3, "phase_invert": true, "link": "b" },
                { "track": "Snare", "width": 0.5, "solo_safe": true, "link": "B" },
            ] }),
        );
        assert_eq!(v["console"]["pan_law"], "minus3");
        assert_eq!(v["console"]["tracks"][0]["link"], "B");
        assert_eq!(s.project().tracks[1].bus.width, 0.5);
        assert!(s
            .call(
                "set_console",
                json!({ "tracks": [{ "track": "Kick", "link": "AB" }] })
            )
            .is_err());

        let v = s.ok(
            "vca",
            json!({ "action": "create", "name": "Drums", "tracks": ["Kick", "Snare"], "volume_db": -4 }),
        );
        let vca = v["vca"].as_u64().unwrap();
        assert_eq!(s.project().vca(vca).unwrap().volume_db, -4.0);
        assert_eq!(s.project().tracks[0].bus.volume_db, 0.0);
        s.ok(
            "vca",
            json!({ "action": "set", "vca": "drums", "mute": true }),
        );
        assert!(s.project().vca(vca).unwrap().mute);

        s.ok("mixer_scene", json!({ "action": "save", "name": "Verse" }));
        s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Kick", "volume_db": -12 }] }),
        );
        let v = s.ok(
            "mixer_scene",
            json!({ "action": "recall", "scene": "verse" }),
        );
        assert_eq!(v["scenes"][0]["name"], "Verse");
        assert_eq!(s.project().tracks[0].bus.volume_db, 0.0);
        s.ok("undo", json!({}));
        assert_eq!(s.project().tracks[0].bus.volume_db, -12.0);
        s.ok("vca", json!({ "action": "remove", "vca": vca }));
        assert!(s.project().tracks.iter().all(|t| t.vca.is_none()));
    }
}
