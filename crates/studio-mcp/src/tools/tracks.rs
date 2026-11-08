//! Tracks: create one with its instrument, preset, mix and first pattern in one call; list them;
//! change or remove them.

use crate::notation::{beats_per_bar, format_position};
use crate::plan::{reply, Plan};
use crate::tools::{clips, taste_apply};
use crate::{args, catalog, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, Id, Project, Source, TrackKind};
use studio_device::DeviceRole;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "create_track",
            description: concat!("Create a track in one undoable step: its instrument (a kind like \"synth.fm4\", a short name like \"fm4\", or search words like \"drums\"), a preset, volume/pan, and optionally a first clip from `notes` (text like \"C4:1 E4:0.5 G4:0.5\", pitch:length as in add_clip; ", crate::notation::lengths_doc!(), ") or `grid` (step rows like {\"kick\": \"x...x...x...x...\"}). Returns the track id and the ids of what it made. Names are made unique (\"Bass 2\")."),
            input_schema: || {
                let mut s = clips::clip_schema();
                let p = s["properties"].as_object_mut().unwrap();
                p.remove("track");
                p.insert("name".into(), json!({ "type": "string", "description": "Track name; default the instrument's name" }));
                p.insert("kind".into(), json!({ "type": "string", "enum": ["instrument", "audio", "return"], "description": "Default instrument; a return track is an effect bus other tracks send to" }));
                p.insert("instrument".into(), json!({ "type": "string", "description": "Instrument kind, short name or search words (find_devices lists them)" }));
                p.insert("preset".into(), json!({ "type": "string", "description": "Preset name of the instrument" }));
                p.insert("clip_name".into(), json!({ "type": "string", "description": "Name of the first clip" }));
                strip_props(p);
                p.insert("color".into(), json!({ "type": "string", "description": "Hex colour, e.g. #4ea1d3" }));
                p.insert("index".into(), json!({ "type": "integer", "description": "Position in the track list; default last" }));
                p.insert("apply_taste".into(), taste_apply::schema());
                s["required"] = json!([]);
                s
            },
            call: create_track,
        },
        Tool {
            name: "list_tracks",
            description: "Every track in order: id, name, kind, instrument (id, kind, name), effects (id, kind, name, bypass), volume_db, pan, mute, solo, and its clips (count and bar range).",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: list_tracks,
        },
        Tool {
            name: "update_track",
            description: "Change a track (by id or name) in one undoable step: name, color, position (index), volume_db, pan (-1..1), mute, solo, armed, or swap its instrument (`instrument`, with an optional `preset`; a `preset` alone loads into the current instrument).",
            input_schema: || {
                let mut s = json!({ "type": "object", "properties": {
                    "track": { "type": ["integer", "string"], "description": "Track id or name" },
                    "name": { "type": "string" },
                    "color": { "type": "string" },
                    "index": { "type": "integer" },
                    "instrument": { "type": "string", "description": "New instrument: kind, short name or search words" },
                    "preset": { "type": "string" },
                }, "required": ["track"] });
                strip_props(s["properties"].as_object_mut().unwrap());
                s["properties"]["armed"] = json!({ "type": "boolean" });
                s
            },
            call: update_track,
        },
        Tool {
            name: "remove_track",
            description: "Remove a track (by id or name) with its clips. Undoable.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"], "description": "Track id or name" }
            }, "required": ["track"] }),
            call: remove_track,
        },
    ]
}

fn strip_props(p: &mut serde_json::Map<String, Value>) {
    p.insert(
        "volume_db".into(),
        json!({ "type": "number", "description": "Fader in dB, -144..24 (0 = unity)" }),
    );
    p.insert(
        "pan".into(),
        json!({ "type": "number", "description": "-1 (left) .. 1 (right)" }),
    );
    p.insert("mute".into(), json!({ "type": "boolean" }));
    p.insert("solo".into(), json!({ "type": "boolean" }));
}

/// `base`, or `base 2`, `base 3`... so that no track already has the name.
pub fn unique_name(p: &Project, base: &str) -> String {
    let taken = |n: &str| p.tracks.iter().any(|t| t.name.eq_ignore_ascii_case(n));
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|i| format!("{base} {i}"))
        .find(|n| !taken(n))
        .unwrap()
}

/// Pushes the mixer settings found in `a` (volume_db, pan, mute, solo) for a track.
pub fn push_strip(plan: &mut Plan, track: Id, a: &Value) -> Result<(), String> {
    if let Some(v) = args::opt_f64(a, "volume_db")? {
        let v = args::in_range("volume_db", v, -144.0, 24.0)?;
        plan.push(Command::SetTrackVolume {
            track,
            volume_db: v as f32,
        })?;
    }
    if let Some(v) = args::opt_f64(a, "pan")? {
        let v = args::in_range("pan", v, -1.0, 1.0)?;
        plan.push(Command::SetTrackPan {
            track,
            pan: v as f32,
        })?;
    }
    if let Some(mute) = args::opt_bool(a, "mute")? {
        plan.push(Command::SetTrackMute { track, mute })?;
    }
    if let Some(solo) = args::opt_bool(a, "solo")? {
        plan.push(Command::SetTrackSolo { track, solo })?;
    }
    Ok(())
}

/// A loaded preset, for the taste log: device, kind, preset name.
pub type Loaded = Option<(Id, &'static str, &'static str)>;

/// Puts an instrument (and optionally a preset) on a track.
pub fn push_instrument(
    plan: &mut Plan,
    track: Id,
    query: &str,
    preset: Option<&str>,
) -> Result<(Value, Loaded), String> {
    let info = catalog::resolve_kind(Some(DeviceRole::Instrument), query)?;
    let device = plan.create(Command::SetInstrument {
        track,
        kind: info.kind.into(),
        name: Some(info.name.into()),
    })?;
    let mut out = json!({ "device": device, "kind": info.kind, "name": info.name });
    let mut loaded = None;
    if let Some(name) = preset {
        let p = catalog::preset(info.kind, name)?;
        plan.push(Command::SetParams {
            device,
            params: catalog::preset_params(info, p),
        })?;
        out["preset"] = json!(p.name);
        loaded = Some((device, info.kind, p.name));
    }
    Ok((out, loaded))
}

/// Logs a preset load for the taste profile.
pub fn note_preset(ctx: &mut Ctx, loaded: Loaded) {
    if let Some((device, kind, preset)) = loaded {
        let actor = ctx.actor.clone();
        ctx.session.note_event(
            &actor,
            Source::Mcp,
            "preset_load",
            json!({ "device": device, "kind": kind, "preset": preset }),
        );
    }
}

fn create_track(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let taste_args;
    let mut applied = json!({});
    let mut taste_params = None;
    let a = if taste_apply::wanted(a) {
        let (filled, what, params) = fill_from_taste(ctx, a)?;
        taste_args = filled;
        applied = what;
        taste_params = params;
        &taste_args
    } else {
        a
    };
    let kind = match args::opt_str(a, "kind")? {
        None | Some("instrument") => TrackKind::Instrument,
        Some("audio") => TrackKind::Audio,
        Some("return") => TrackKind::Return,
        Some(k) => {
            return Err(format!(
                "`kind` is \"instrument\", \"audio\" or \"return\", got {k:?}"
            ))
        }
    };
    let instrument = args::opt_str(a, "instrument")?;
    let preset = args::opt_str(a, "preset")?;
    if kind != TrackKind::Instrument && instrument.is_some() {
        return Err("only instrument tracks have an instrument".into());
    }
    if preset.is_some() && instrument.is_none() {
        return Err("`preset` needs an `instrument`".into());
    }
    let info = instrument
        .map(|q| catalog::resolve_kind(Some(DeviceRole::Instrument), q))
        .transpose()?;
    let base = match args::opt_str(a, "name")? {
        Some(n) if !n.trim().is_empty() => n.trim().to_string(),
        _ => info.map_or_else(
            || match kind {
                TrackKind::Instrument => "Track".to_string(),
                TrackKind::Audio => "Audio".to_string(),
                TrackKind::Return => "Return".to_string(),
                TrackKind::Group => "Group".to_string(),
            },
            |i| i.name.to_string(),
        ),
    };
    let name = unique_name(ctx.session.project(), &base);
    let mut plan = Plan::new(ctx);
    let track = plan.create(Command::AddTrack {
        name: name.clone(),
        kind,
        color: args::opt_str(a, "color")?.map(String::from),
        index: args::opt_u64(a, "index")?.map(|i| i as usize),
    })?;
    let mut out = json!({ "track": track, "name": name });
    let mut loaded = None;
    if let Some(info) = info {
        let (v, l) = push_instrument(&mut plan, track, info.kind, preset)?;
        if let (Some(params), Some(device)) = (
            taste_params.filter(|p: &std::collections::BTreeMap<String, f32>| {
                !p.is_empty() && preset.is_none()
            }),
            v["device"].as_u64(),
        ) {
            applied["params"] = json!(params);
            plan.push(Command::SetParams { device, params })?;
        }
        out["instrument"] = v;
        loaded = l;
    }
    push_strip(&mut plan, track, a)?;
    if clips::has_content(a) {
        let mut ca = a.clone();
        ca["name"] = a.get("clip_name").cloned().unwrap_or(Value::Null);
        out["clip"] = clips::add_to_plan(&mut plan, track, &ca)?;
    }
    if applied.as_object().is_some_and(|m| !m.is_empty()) {
        out["taste_applied"] = applied;
    }
    plan.commit(ctx)?;
    note_preset(ctx, loaded);
    Ok(reply(ctx, out))
}

/// `a` with what the agent left out filled from the human's taste (instrument, volume_db, pan),
/// what was filled, and the instrument's settled parameters (set unless a preset is loaded).
fn fill_from_taste(
    ctx: &Ctx,
    a: &Value,
) -> Result<
    (
        Value,
        Value,
        Option<std::collections::BTreeMap<String, f32>>,
    ),
    String,
> {
    let taste = taste_apply::Taste::load(ctx);
    let role = args::opt_str(a, "name")?.and_then(studio_log::taste::role_of);
    let t = taste.track(role);
    let mut filled = a.clone();
    let mut what = json!({});
    if let Some(r) = role {
        what["role"] = json!(r);
    }
    let instrument_track = matches!(args::opt_str(a, "kind")?, None | Some("instrument"));
    if instrument_track && args::opt_str(a, "instrument")?.is_none() {
        if let Some(i) = &t.instrument {
            filled["instrument"] = json!(i);
            what["instrument"] = json!(i);
        }
    }
    for (k, v) in [("volume_db", t.volume_db), ("pan", t.pan)] {
        if let (true, Some(v)) = (a.get(k).is_none_or(Value::is_null), v) {
            filled[k] = json!(v);
            what[k] = json!(v);
        }
    }
    let params = match args::opt_str(&filled, "instrument")? {
        Some(q) if instrument_track => catalog::resolve_kind(Some(DeviceRole::Instrument), q)
            .ok()
            .map(|i| taste.params(i.kind)),
        _ => None,
    };
    Ok((filled, what, params))
}

fn list_tracks(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let bpb = beats_per_bar(p.time_signature);
    let tracks: Vec<Value> = p
        .tracks
        .iter()
        .map(|t| {
            let clips = resolve::clips_of(p, t.id);
            let end = clips.iter().map(|c| c.start + c.length).reduce(f64::max);
            let range = match (clips.first(), end) {
                (Some(first), Some(end)) => {
                    json!([format_position(first.start, bpb), format_position(end, bpb)])
                }
                _ => Value::Null,
            };
            json!({
                "id": t.id,
                "name": t.name,
                "kind": t.kind,
                "group": t.group,
                "instrument": t.instrument.as_ref().map(|d| json!({ "id": d.id, "kind": d.kind, "name": d.name })),
                "effects": t.bus.effects.iter().map(|d| json!({ "id": d.id, "kind": d.kind, "name": d.name, "bypass": d.bypass })).collect::<Vec<_>>(),
                "volume_db": t.bus.volume_db,
                "pan": t.bus.pan,
                "mute": t.mute,
                "solo": t.solo,
                "clips": clips.len(),
                "range": range,
            })
        })
        .collect();
    Ok(json!({ "tracks": tracks, "revision": ctx.session.revision() }))
}

fn update_track(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let track = resolve::track_arg(ctx.session.project(), a, "track")?;
    let mut plan = Plan::new(ctx);
    let mut out = json!({ "track": track });
    if let Some(name) = args::opt_str(a, "name")? {
        plan.push(Command::RenameTrack {
            track,
            name: name.to_string(),
        })?;
    }
    if let Some(color) = args::opt_str(a, "color")? {
        plan.push(Command::SetTrackColor {
            track,
            color: color.to_string(),
        })?;
    }
    if let Some(index) = args::opt_u64(a, "index")? {
        plan.push(Command::MoveTrack {
            track,
            index: index as usize,
        })?;
    }
    if let Some(armed) = args::opt_bool(a, "armed")? {
        plan.push(Command::SetTrackArmed { track, armed })?;
    }
    push_strip(&mut plan, track, a)?;
    let preset = args::opt_str(a, "preset")?;
    let mut loaded = None;
    if let Some(q) = args::opt_str(a, "instrument")? {
        let (v, l) = push_instrument(&mut plan, track, q, preset)?;
        out["instrument"] = v;
        loaded = l;
    } else if let Some(name) = preset {
        let t = plan.project().track(track).unwrap();
        let d = t
            .instrument
            .as_ref()
            .ok_or_else(|| format!("track {:?} has no instrument to load a preset into", t.name))?;
        let info = catalog::info(&d.kind).ok_or_else(|| format!("unknown device {}", d.kind))?;
        let p = catalog::preset(info.kind, name)?;
        let device = d.id;
        plan.push(Command::SetParams {
            device,
            params: catalog::preset_params(info, p),
        })?;
        out["preset"] = json!(p.name);
        loaded = Some((device, info.kind, p.name));
    }
    if plan.is_empty() {
        return Err("nothing to change: give name, color, index, volume_db, pan, mute, solo, armed, instrument or preset".into());
    }
    out["changes"] = json!(plan.len());
    plan.commit(ctx)?;
    note_preset(ctx, loaded);
    Ok(reply(ctx, out))
}

fn remove_track(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let track = resolve::track_arg(p, a, "track")?;
    let name = p.track(track).map(|t| t.name.clone()).unwrap_or_default();
    let clips = resolve::clips_of(p, track).len();
    let mut plan = Plan::new(ctx);
    plan.push(Command::RemoveTrack { track })?;
    plan.commit(ctx)?;
    Ok(reply(
        ctx,
        json!({ "removed": track, "name": name, "clips_removed": clips }),
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn create_track_with_pattern_is_one_undo_step() {
        let mut s = Studio::new();
        let v = s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "volume_db": -6, "notes": "C2:1/8*8" }),
        );
        let t = s.project().track(v["track"].as_u64().unwrap()).unwrap();
        assert_eq!(t.instrument.as_ref().unwrap().kind, "synth.basic");
        assert_eq!(t.bus.volume_db, -6.0);
        assert_eq!(s.project().clips.len(), 1);
        assert_eq!(s.project().clips[0].length, 4.0, "rounded up to a bar");
        let again = s.ok("create_track", json!({ "name": "bass" }));
        assert_eq!(again["name"], "bass 2");
        s.ok("undo", json!({}));
        s.ok("undo", json!({}));
        assert!(s.project().tracks.is_empty() && s.project().clips.is_empty());
        assert!(s
            .call("create_track", json!({ "instrument": "nope-synth" }))
            .unwrap_err()
            .contains("no instrument"));
        assert!(s
            .call("create_track", json!({ "pan": 3 }))
            .unwrap_err()
            .contains("pan"));
    }

    #[test]
    fn update_and_remove_by_name() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.basic" }),
        );
        s.ok(
            "update_track",
            json!({ "track": "lead", "name": "Hook", "pan": -0.5, "mute": true }),
        );
        let t = &s.project().tracks[0];
        assert_eq!((t.name.as_str(), t.bus.pan, t.mute), ("Hook", -0.5, true));
        let list = s.ok("list_tracks", json!({}));
        assert_eq!(list["tracks"][0]["instrument"]["kind"], "synth.basic");
        s.ok("remove_track", json!({ "track": "Hook" }));
        assert!(s.project().tracks.is_empty());
    }
}
