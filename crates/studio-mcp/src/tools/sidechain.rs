//! Sidechains: key an effect from another track's signal, and the classic move built on it,
//! ducking one track under another (the bass under the kick, a pad under the vocal), set up and
//! measured in one undo step.

use super::analysis::db;
use super::render::{range, SAMPLE_RATE};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use studio_core::{Command, Id, Project, Source, TrackKind};
use studio_engine::analysis::{rms_envelope, spectrum_bands, to_db};
use studio_engine::Stereo;

/// Key threshold this far under the key's peak, so every hit opens it and the bleed does not.
const THRESHOLD_UNDER_PEAK_DB: f32 = 15.0;
/// Key low-pass for a low key (kick, 808): only the thump triggers.
const LOW_KEY_LPF_HZ: f32 = 150.0;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "set_sidechain",
            description: "Key an effect (`device`: id or path like \"Bass/Compressor\") from another track's signal (`source`: track id or name; taken after its effects, before its fader), or back to its own input with `source: null`. Compressors, gates, the ducker, the multiband and dynamic EQs listen to a key; other effects ignore it. One undoable step.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"], "description": "Device id or path" },
                "source": { "type": ["integer", "string", "null"], "description": "Key track id or name; null for none" },
            }, "required": ["device", "source"] }),
            call: set_sidechain,
        },
        Tool {
            name: "duck",
            description: "Duck `track` under `key` (e.g. the bass under the kick) in ONE undo step: an fx.ducker named \"Duck <key>\" at the end of the track's chain (reused if there), keyed from the key track, its threshold set 15 dB under the key's measured peak so every hit triggers, the key low-passed at 150 Hz when the key is a low part (kick, 808), with `depth_db` (default -8), `attack_ms` (default 1), `hold_ms` (default 10) and `release_ms` (default 120; longer pumps more). Then measures what it does: the track's level with and without the ducking while both play, `average_reduction_db` and `max_reduction_db` (per 10 ms).",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"], "description": "The track that ducks" },
                "key": { "type": ["integer", "string"], "description": "The track it ducks under" },
                "depth_db": { "type": "number", "description": "-60..0, default -8" },
                "attack_ms": { "type": "number", "description": "0..50, default 1" },
                "hold_ms": { "type": "number", "description": "0..500, default 10" },
                "release_ms": { "type": "number", "description": "10..2000, default 120" },
                "from_beats": { "type": "number", "description": "Where to measure from, default 0" },
                "seconds": { "type": "number", "description": "How long to measure; default to the end plus a 2 s tail" },
            }, "required": ["track", "key"] }),
            call: duck,
        },
    ]
}

fn set_sidechain(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let device = resolve::device_arg(p, a, "device")?;
    let source = match a.get("source") {
        None => return Err("`source` is a track id or name, or null".into()),
        Some(Value::Null) => None,
        Some(v) => Some(resolve::track(p, v)?),
    };
    let owner = resolve::locate(p, device).and_then(|l| l.track.map(|t| t.id));
    if let (Some(s), Some(o)) = (source, owner) {
        if s == o {
            return Err(
                "an effect cannot be keyed from its own track: that is its own input".into(),
            );
        }
    }
    let mut plan = Plan::new(ctx);
    plan.push(Command::SetSidechain { device, source })?;
    plan.commit(ctx)?;
    let p = ctx.session.project();
    Ok(reply(
        ctx,
        json!({
            "device": device,
            "source": source,
            "source_name": source.and_then(|s| p.track(s)).map(|t| t.name.clone()),
        }),
    ))
}

/// Only `keep` (and their groups) audible, without the master chain.
fn only(p: &Project, keep: &[Id]) -> Project {
    let mut keep = keep.to_vec();
    let mut i = 0;
    while i < keep.len() {
        if let Some(g) = p.track(keep[i]).and_then(|t| t.group) {
            if !keep.contains(&g) {
                keep.push(g);
            }
        }
        i += 1;
    }
    let mut p = p.clone();
    for t in &mut p.tracks {
        t.solo = false;
        t.mute = !keep.contains(&t.id);
    }
    p.master.effects.clear();
    p.master.volume_db = 0.0;
    p
}

fn minus(a: &Stereo, b: &Stereo) -> Stereo {
    Stereo {
        sample_rate: a.sample_rate,
        left: a.left.iter().zip(&b.left).map(|(x, y)| x - y).collect(),
        right: a.right.iter().zip(&b.right).map(|(x, y)| x - y).collect(),
    }
}

fn rms_db(a: &Stereo) -> f32 {
    let n = a.len().max(1) as f64;
    let s: f64 = a
        .left
        .iter()
        .zip(&a.right)
        .map(|(l, r)| ((l * l + r * r) * 0.5) as f64)
        .sum();
    to_db((s / n).sqrt() as f32)
}

fn peak_db(a: &Stereo) -> f32 {
    to_db(
        a.left
            .iter()
            .chain(&a.right)
            .fold(0f32, |m, x| m.max(x.abs())),
    )
}

fn sounding(p: &Project, id: Id) -> Result<(), String> {
    match p.track(id).map(|t| t.kind) {
        Some(TrackKind::Instrument | TrackKind::Audio) => Ok(()),
        Some(_) => Err("only instrument and audio tracks can duck or key".into()),
        None => Err(format!("no track {id}")),
    }
}

fn duck(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (from, seconds) = range(a)?;
    let p = ctx.session.project();
    let track = resolve::track_arg(p, a, "track")?;
    let key = resolve::track_arg(p, a, "key")?;
    if track == key {
        return Err("a track cannot duck under itself".into());
    }
    sounding(p, track)?;
    sounding(p, key)?;
    let depth = args::f64_or(a, "depth_db", -8.0)?.clamp(-60.0, 0.0) as f32;
    let attack = args::f64_or(a, "attack_ms", 1.0)?.clamp(0.0, 50.0) as f32;
    let hold = args::f64_or(a, "hold_ms", 10.0)?.clamp(0.0, 500.0) as f32;
    let release = args::f64_or(a, "release_ms", 120.0)?.clamp(10.0, 2000.0) as f32;
    let key_name = p.track(key).map(|t| t.name.clone()).unwrap_or_default();
    let track_name = p.track(track).map(|t| t.name.clone()).unwrap_or_default();

    // The key as the sidechain hears it: after its effects, before its fader.
    let mut key_alone = only(p, &[key]);
    if let Some(t) = key_alone.track_mut(key) {
        t.bus.volume_db = 0.0;
        t.bus.pan = 0.0;
    }
    let key_audio = studio_engine::render(&key_alone, SAMPLE_RATE, from, seconds);
    let secs = key_audio.seconds();
    let key_peak = peak_db(&key_audio);
    if key_peak <= -100.0 {
        return Err(format!(
            "{key_name} is silent in that range: nothing to duck under"
        ));
    }
    let low_key = spectrum_bands(&key_audio)
        .into_iter()
        .max_by(|x, y| x.rms_db.total_cmp(&y.rms_db))
        .is_some_and(|b| matches!(b.name, "sub" | "bass"));
    let key_lpf = if low_key { LOW_KEY_LPF_HZ } else { 20_000.0 };
    // A low-passed key peaks lower than the full one; a low key loses little.
    let threshold = (key_peak - THRESHOLD_UNDER_PEAK_DB).clamp(-60.0, 0.0);

    let name = format!("Duck {key_name}");
    let mut plan = Plan::new(ctx);
    let existing = plan.project().track(track).and_then(|t| {
        t.bus
            .effects
            .iter()
            .find(|d| d.kind == "fx.ducker" && d.name == name)
            .map(|d| d.id)
    });
    let ducker = match existing {
        Some(d) => d,
        None => plan.create(Command::AddEffect {
            track: Some(track),
            kind: "fx.ducker".into(),
            name: Some(name.clone()),
            index: None,
        })?,
    };
    let params = BTreeMap::from([
        ("mode".to_string(), 0.0),
        ("threshold".to_string(), threshold),
        ("key_lpf".to_string(), key_lpf),
        ("depth".to_string(), depth),
        ("attack".to_string(), attack),
        ("hold".to_string(), hold),
        ("release".to_string(), release),
        ("mix".to_string(), 1.0),
    ]);
    plan.push(Command::SetParams {
        device: ducker,
        params: params.clone(),
    })?;
    plan.push(Command::SetSidechain {
        device: ducker,
        source: Some(key),
    })?;

    // What it does: the track's part of (track + key), ducked and not.
    let both = only(plan.project(), &[track, key]);
    let mut undocked = both.clone();
    for d in undocked
        .track_mut(track)
        .into_iter()
        .flat_map(|t| t.bus.effects.iter_mut())
    {
        if d.id == ducker {
            d.bypass = true;
        }
    }
    let key_part =
        studio_engine::render(&only(plan.project(), &[key]), SAMPLE_RATE, from, Some(secs));
    let ducked = minus(
        &studio_engine::render(&both, SAMPLE_RATE, from, Some(secs)),
        &key_part,
    );
    let dry = minus(
        &studio_engine::render(&undocked, SAMPLE_RATE, from, Some(secs)),
        &key_part,
    );
    let window = SAMPLE_RATE as usize / 100;
    let (we, wd) = (rms_envelope(&ducked, window), rms_envelope(&dry, window));
    let max_reduction = wd
        .iter()
        .zip(&we)
        .filter(|(d, _)| **d > -80.0)
        .map(|(d, e)| d - e)
        .fold(0f32, f32::max);
    let average = rms_db(&dry) - rms_db(&ducked);

    plan.commit(ctx)?;
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "seconds": secs, "tool": "duck" }),
    );
    let out = json!({
        "device": ducker,
        "track": track_name,
        "key": key_name,
        "params": params,
        "key_peak_db": db(key_peak),
        "key_low_passed": low_key,
        "average_reduction_db": db(average.max(0.0)),
        "max_reduction_db": db(max_reduction),
        "undo": "One undo step.",
    });
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    fn studio() -> Studio {
        let mut s = Studio::new();
        s.ok("create_track", json!({ "name": "Kick", "instrument": "basic", "notes": "C1:0.25 r:0.75 C1:0.25 r:0.75 C1:0.25 r:0.75 C1:0.25" }));
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "notes": "C2:4" }),
        );
        s
    }

    #[test]
    fn the_bass_ducks_under_the_kick_in_one_undo_step() {
        let mut s = studio();
        let before = s.project().clone();
        let v = s.ok(
            "duck",
            json!({ "track": "Bass", "key": "Kick", "seconds": 2.0 }),
        );
        assert_eq!(v["key_low_passed"], true, "{v}");
        assert!(v["max_reduction_db"].as_f64().unwrap() > 4.0, "{v}");
        assert!(v["average_reduction_db"].as_f64().unwrap() > 0.5, "{v}");
        let bass = s
            .project()
            .tracks
            .iter()
            .find(|t| t.name == "Bass")
            .unwrap();
        let d = bass.bus.effects.last().unwrap();
        assert_eq!(d.kind, "fx.ducker");
        assert_eq!(d.name, "Duck Kick");
        assert_eq!(d.sidechain, Some(before.tracks[0].id));
        // Again with another depth: the same ducker, retuned.
        s.ok(
            "duck",
            json!({ "track": "Bass", "key": "Kick", "depth_db": -12.0, "seconds": 2.0 }),
        );
        let bass = s
            .project()
            .tracks
            .iter()
            .find(|t| t.name == "Bass")
            .unwrap();
        assert_eq!(bass.bus.effects.len(), 1);
        assert_eq!(bass.bus.effects[0].params["depth"], -12.0);
        s.ok("undo", json!({}));
        s.ok("undo", json!({}));
        assert_eq!(s.project(), &before);
        assert!(s
            .call("duck", json!({ "track": "Bass", "key": "Bass" }))
            .is_err());
    }

    #[test]
    fn set_sidechain_keys_and_unkeys_a_compressor() {
        let mut s = studio();
        s.ok(
            "add_effect",
            json!({ "track": "Bass", "effect": "fx.compressor" }),
        );
        let kick = s.project().tracks[0].id;
        let v = s.ok(
            "set_sidechain",
            json!({ "device": "Bass/Compressor", "source": "Kick" }),
        );
        assert_eq!(v["source_name"], "Kick");
        assert_eq!(s.project().tracks[1].bus.effects[0].sidechain, Some(kick));
        s.ok(
            "set_sidechain",
            json!({ "device": "Bass/Compressor", "source": null }),
        );
        assert_eq!(s.project().tracks[1].bus.effects[0].sidechain, None);
        assert!(s
            .call(
                "set_sidechain",
                json!({ "device": "Bass/Compressor", "source": "Bass" })
            )
            .is_err());
        assert!(s
            .call("set_sidechain", json!({ "device": "Bass/Compressor" }))
            .is_err());
    }
}
