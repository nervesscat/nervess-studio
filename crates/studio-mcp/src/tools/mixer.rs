//! The mixer: volume, pan, mute, solo per track and the master, in one call for many tracks.

use crate::plan::{reply, Plan};
use crate::tools::tracks::push_strip;
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, TrackKind};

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
            description: "Set several channel strips in one undoable step: `tracks` is a list of {track (id or name), volume_db (-144..24), pan (-1..1), mute, solo, sends}; `sends` is a list of {to (a return or group track's id or name), level_db (-144..24; null removes the send), pre_fader (default false)}, and a return track is made with create_track kind \"return\"; `master_volume_db` sets the master fader (after the master effects, so a limiter there does not catch a boost); `unsolo_all: true` clears every solo first. Each track entry also takes the channel strip's own stages: `trim_db` (-24..24, input gain before the effects), `phase_invert` (flip polarity before the effects), `width` (0 mono .. 1 as is .. 2, after the effects) and `mono` (sum to mono after the width); `master: {mono}` puts the whole mix in mono, a mono compatibility check. A track entry's `delay_ms` (-100..100) nudges it in time: later when positive, earlier when negative (delay compensation holds the rest back), e.g. to line up a sample that speaks late.",
            input_schema: || json!({ "type": "object", "properties": {
                "tracks": { "type": "array", "items": { "type": "object", "properties": {
                    "track": { "type": ["integer", "string"] },
                    "volume_db": { "type": "number" },
                    "pan": { "type": "number" },
                    "delay_ms": { "type": "number", "description": "Track delay, -100..100 ms: later when positive, earlier when negative" },
                    "mute": { "type": "boolean" },
                    "solo": { "type": "boolean" },
                    "trim_db": { "type": "number", "description": "Input gain before the effects, -24..24" },
                    "phase_invert": { "type": "boolean" },
                    "width": { "type": "number", "description": "0 (mono) .. 1 (as is) .. 2" },
                    "mono": { "type": "boolean" },
                    "sends": { "type": "array", "items": { "type": "object", "properties": {
                        "to": { "type": ["integer", "string"], "description": "Return or group track id or name" },
                        "level_db": { "type": ["number", "null"], "description": "Send level; null removes the send" },
                        "pre_fader": { "type": "boolean", "description": "Tap before the fader and pan; default false" },
                    }, "required": ["to"] } },
                }, "required": ["track"] } },
                "master_volume_db": { "type": "number" },
                "master": { "type": "object", "properties": { "mono": { "type": "boolean", "description": "The whole mix in mono" } } },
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

/// A channel strip's own stages, as `get_mix` shows them.
fn strip(bus: &studio_core::Bus) -> Value {
    json!({ "trim_db": bus.trim_db, "phase_invert": bus.phase_invert, "width": bus.width, "mono": bus.mono })
}

/// The strip stages found in a `mix` track entry.
fn push_strip_stages(plan: &mut Plan, track: studio_core::Id, item: &Value) -> Result<(), String> {
    if let Some(v) = args::opt_f64(item, "trim_db")? {
        let trim_db = args::in_range("trim_db", v, -24.0, 24.0)? as f32;
        plan.push(Command::SetTrackTrim { track, trim_db })?;
    }
    if let Some(invert) = args::opt_bool(item, "phase_invert")? {
        plan.push(Command::SetTrackPhase { track, invert })?;
    }
    if let Some(v) = args::opt_f64(item, "width")? {
        let width = args::in_range("width", v, 0.0, 2.0)? as f32;
        plan.push(Command::SetTrackWidth { track, width })?;
    }
    if let Some(mono) = args::opt_bool(item, "mono")? {
        plan.push(Command::SetChannelMono {
            track: Some(track),
            mono,
        })?;
    }
    Ok(())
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
                "delay_ms": t.bus.delay_ms,
                "mute": t.mute,
                "solo": t.solo,
                "audible": !t.mute && (!any_solo || t.solo),
                "effects": chain(&t.bus.effects),
                "strip": strip(&t.bus),
                "return": t.kind == TrackKind::Return,
                "sends": t.sends.iter().map(|x| json!({
                    "to": x.target,
                    "to_name": p.track(x.target).map(|r| r.name.as_str()),
                    "level_db": x.level_db,
                    "pre_fader": x.pre_fader,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({
        "tracks": tracks,
        "master": {
            "volume_db": p.master.volume_db,
            "effects": chain(&p.master.effects),
            "mono": p.master.mono,
        },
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
            push_sends(&mut plan, track, item).map_err(|e| format!("tracks[{i}]: {e}"))?;
            push_strip_stages(&mut plan, track, item).map_err(|e| format!("tracks[{i}]: {e}"))?;
            if let Some(v) =
                args::opt_f64(item, "delay_ms").map_err(|e| format!("tracks[{i}]: {e}"))?
            {
                let lim = studio_core::MAX_TRACK_DELAY_MS as f64;
                let v = args::in_range("delay_ms", v, -lim, lim)
                    .map_err(|e| format!("tracks[{i}]: {e}"))?;
                plan.push(Command::SetTrackDelay {
                    track,
                    delay_ms: v as f32,
                })?;
            }
        }
    }
    if let Some(v) = args::opt_f64(a, "master_volume_db")? {
        let v = args::in_range("master_volume_db", v, -144.0, 24.0)?;
        plan.push(Command::SetMasterVolume {
            volume_db: v as f32,
        })?;
    }
    if let Some(mono) = a
        .get("master")
        .filter(|v| !v.is_null())
        .map(|m| args::opt_bool(m, "mono"))
        .transpose()
        .map_err(|e| format!("master: {e}"))?
        .flatten()
    {
        plan.push(Command::SetChannelMono { track: None, mono })?;
    }
    if plan.is_empty() {
        if unsolo_all {
            // Nothing was soloed: already the state asked for.
            let out = get_mix(ctx, &Value::Null)?;
            return Ok(json!({ "changes": 0, "mix": out }));
        }
        return Err(
            "nothing to change: give tracks, master_volume_db, master or unsolo_all".into(),
        );
    }
    let changes = plan.len();
    plan.commit(ctx)?;
    let out = get_mix(ctx, &Value::Null)?;
    Ok(reply(ctx, json!({ "changes": changes, "mix": out })))
}

/// The `sends` of one `mix` entry: set_send per return, or remove_send for a null level.
fn push_sends(plan: &mut Plan, track: studio_core::Id, item: &Value) -> Result<(), String> {
    let Some(list) = item.get("sends").filter(|v| !v.is_null()) else {
        return Ok(());
    };
    let list = list
        .as_array()
        .ok_or("`sends` is a list of {to, level_db, pre_fader}")?;
    for (j, send) in list.iter().enumerate() {
        let target = resolve::track_arg(plan.project(), send, "to")
            .map_err(|e| format!("sends[{j}]: {e}"))?;
        match send.get("level_db") {
            Some(Value::Null) => {
                plan.push(Command::RemoveSend { track, target })?;
            }
            level => {
                let level_db = match level {
                    Some(v) => v.as_f64().ok_or_else(|| {
                        format!("sends[{j}]: `level_db` must be a number or null")
                    })?,
                    None => 0.0,
                };
                let level_db = args::in_range("level_db", level_db, -144.0, 24.0)
                    .map_err(|e| format!("sends[{j}]: {e}"))?;
                let pre_fader = args::bool_or(send, "pre_fader", false)?;
                plan.push(Command::SetSend {
                    track,
                    target,
                    level_db: level_db as f32,
                    pre_fader,
                })?;
            }
        }
    }
    Ok(())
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
    #[test]
    fn mix_sets_and_removes_sends_to_a_return() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Pad", "instrument": "basic" }),
        );
        s.ok("create_track", json!({ "name": "Hall", "kind": "return" }));
        let v = s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Pad", "sends": [{ "to": "Hall", "level_db": -8 }] }] }),
        );
        let pad = &v["mix"]["tracks"][0];
        assert_eq!(pad["sends"][0]["to_name"], "Hall");
        assert_eq!(pad["sends"][0]["level_db"], -8.0);
        assert_eq!(v["mix"]["tracks"][1]["return"], true);
        assert!(s
            .call(
                "mix",
                json!({ "tracks": [{ "track": "Hall", "sends": [{ "to": "Pad" }] }] })
            )
            .is_err());
        let v = s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Pad", "sends": [{ "to": "Hall", "level_db": null }] }] }),
        );
        assert!(v["mix"]["tracks"][0]["sends"]
            .as_array()
            .unwrap()
            .is_empty());
    }

    #[test]
    fn mix_sets_the_strip_stages_and_master_mono() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Snare bottom", "instrument": "basic" }),
        );
        let v = s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Snare bottom", "phase_invert": true, "trim_db": -3, "width": 0.5, "mono": true }],
                    "master": { "mono": true } }),
        );
        let st = &v["mix"]["tracks"][0]["strip"];
        assert_eq!(st["phase_invert"], true);
        assert_eq!(st["trim_db"], -3.0);
        assert_eq!(st["width"], 0.5);
        assert_eq!(st["mono"], true);
        assert_eq!(v["mix"]["master"]["mono"], true);
        s.ok("undo", json!({}));
        assert!(!s.project().master.mono && !s.project().tracks[0].bus.phase_invert);
        assert!(s
            .call(
                "mix",
                json!({ "tracks": [{ "track": "Snare bottom", "width": 3 }] })
            )
            .unwrap_err()
            .contains("width"));
    }

    #[test]
    fn mix_nudges_a_track_in_time() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Snare", "instrument": "basic" }),
        );
        let v = s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Snare", "delay_ms": -4 }] }),
        );
        assert_eq!(v["mix"]["tracks"][0]["delay_ms"], -4.0);
        assert!(s
            .call(
                "mix",
                json!({ "tracks": [{ "track": "Snare", "delay_ms": 500 }] })
            )
            .unwrap_err()
            .contains("delay_ms"));
    }
}
