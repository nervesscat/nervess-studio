//! The mixer: volume, pan, mute, solo per track and the master, in one call for many tracks.

use crate::plan::{reply, Plan};
use crate::tools::tracks::push_strip;
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::Command;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "get_mix",
            description: "The mixer at a glance: each track's volume_db, pan, mute, solo and effect chain (name, kind, bypass), whether it is audible (solo and mute applied), and the master's volume and chain.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: get_mix,
        },
        Tool {
            name: "mix",
            description: "Set several channel strips in one undoable step: `tracks` is a list of {track (id or name), volume_db (-144..24), pan (-1..1), mute, solo}; `master_volume_db` sets the master fader (after the master effects, so a limiter there does not catch a boost); `unsolo_all: true` clears every solo first.",
            input_schema: || json!({ "type": "object", "properties": {
                "tracks": { "type": "array", "items": { "type": "object", "properties": {
                    "track": { "type": ["integer", "string"] },
                    "volume_db": { "type": "number" },
                    "pan": { "type": "number" },
                    "mute": { "type": "boolean" },
                    "solo": { "type": "boolean" },
                }, "required": ["track"] } },
                "master_volume_db": { "type": "number" },
                "unsolo_all": { "type": "boolean" },
            } }),
            call: mix,
        },
    ]
}

fn chain(effects: &[studio_core::Device]) -> Vec<Value> {
    effects
        .iter()
        .map(|d| json!({ "id": d.id, "name": d.name, "kind": d.kind, "bypass": d.bypass }))
        .collect()
}

fn get_mix(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let any_solo = p.tracks.iter().any(|t| t.solo);
    let tracks: Vec<Value> = p
        .tracks
        .iter()
        .map(|t| {
            json!({
                "id": t.id,
                "name": t.name,
                "volume_db": t.bus.volume_db,
                "pan": t.bus.pan,
                "mute": t.mute,
                "solo": t.solo,
                "audible": !t.mute && (!any_solo || t.solo),
                "effects": chain(&t.bus.effects),
            })
        })
        .collect();
    Ok(json!({
        "tracks": tracks,
        "master": { "volume_db": p.master.volume_db, "effects": chain(&p.master.effects) },
        "revision": ctx.session.revision(),
    }))
}

fn mix(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mut plan = Plan::new(ctx);
    let unsolo_all = args::bool_or(a, "unsolo_all", false)?;
    if unsolo_all {
        let soloed: Vec<_> = plan
            .project()
            .tracks
            .iter()
            .filter(|t| t.solo)
            .map(|t| t.id)
            .collect();
        for track in soloed {
            plan.push(Command::SetTrackSolo { track, solo: false })?;
        }
    }
    if let Some(list) = a.get("tracks").filter(|v| !v.is_null()) {
        let list = list
            .as_array()
            .ok_or("`tracks` is a list of {track, volume_db, pan, mute, solo}")?;
        for (i, item) in list.iter().enumerate() {
            let track = resolve::track_arg(plan.project(), item, "track")
                .map_err(|e| format!("tracks[{i}]: {e}"))?;
            push_strip(&mut plan, track, item).map_err(|e| format!("tracks[{i}]: {e}"))?;
        }
    }
    if let Some(v) = args::opt_f64(a, "master_volume_db")? {
        let v = args::in_range("master_volume_db", v, -144.0, 24.0)?;
        plan.push(Command::SetMasterVolume {
            volume_db: v as f32,
        })?;
    }
    if plan.is_empty() {
        if unsolo_all {
            // Nothing was soloed: already the state asked for.
            let out = get_mix(ctx, &Value::Null)?;
            return Ok(json!({ "changes": 0, "mix": out }));
        }
        return Err("nothing to change: give tracks, master_volume_db or unsolo_all".into());
    }
    let changes = plan.len();
    plan.commit(ctx)?;
    let out = get_mix(ctx, &Value::Null)?;
    Ok(reply(ctx, json!({ "changes": changes, "mix": out })))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn mix_many_tracks_in_one_undo_step() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Kick", "instrument": "basic" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "solo": true }),
        );
        let v = s.ok(
            "mix",
            json!({ "unsolo_all": true, "master_volume_db": -3,
                    "tracks": [{ "track": "kick", "volume_db": -4 }, { "track": "Bass", "pan": 0.2, "mute": true }] }),
        );
        assert_eq!(v["mix"]["tracks"][0]["audible"], true);
        assert_eq!(v["mix"]["tracks"][1]["audible"], false);
        assert_eq!(s.project().master.volume_db, -3.0);
        s.ok("undo", json!({}));
        assert!(s.project().tracks[1].solo);
        assert_eq!(s.project().tracks[0].bus.volume_db, 0.0);
        assert!(s
            .call(
                "mix",
                json!({ "tracks": [{ "track": "Kick", "volume_db": 99 }] })
            )
            .unwrap_err()
            .contains("tracks[0]"));
    }

    #[test]
    fn unsolo_all_with_nothing_soloed_is_not_an_error() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Kick", "instrument": "basic" }),
        );
        let revision = s.ok("get_project", json!({}))["revision"].clone();
        let v = s.ok("mix", json!({ "unsolo_all": true }));
        assert_eq!(v["changes"], 0);
        assert_eq!(s.ok("get_project", json!({}))["revision"], revision);
        assert!(s
            .call("mix", json!({}))
            .unwrap_err()
            .contains("nothing to change"));
    }
}
