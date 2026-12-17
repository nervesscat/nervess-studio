//! Live tools: what the realtime engine is doing right now. `get_meters` reads its meters (while
//! the transport plays or notes sound); `audition` plays notes on a track's instrument for the
//! human listening along. Agents cannot hear; to check a sound, render it.

use crate::notation::parse_pitch;
use crate::{Ctx, MeterLevel, Tool};
use serde_json::{json, Value};
use studio_core::Source;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "get_meters",
            description: "The realtime engine's meters right now: peak and RMS in dBFS per track and for the master (null while silent), whether the transport plays, and whether the master clipped since the last get_meters. Meaningful while playing (play) or while notes sound; for a measured mix, render instead (analyze_mix). Only available when the MCP server runs inside the studio.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: get_meters,
        },
        Tool {
            name: "audition",
            description: "Play notes on a track's instrument now, through the studio's audio output, for the human to hear: a chord or a single note, released after `seconds`. Use it to let the human hear a sound or voicing you propose. Logged as an audition event. Only available when the studio has its realtime engine.",
            input_schema: || json!({
                "type": "object",
                "properties": {
                    "track": { "type": "integer", "description": "Track id (with an instrument)" },
                    "pitches": {
                        "type": "array",
                        "items": { "type": ["integer", "string"] },
                        "minItems": 1, "maxItems": 16,
                        "description": "MIDI note numbers or names like \"C4\", \"F#3\""
                    },
                    "velocity": { "type": "number", "description": "0..1 or MIDI 1..127; default 0.8" },
                    "seconds": { "type": "number", "exclusiveMinimum": 0, "maximum": 10, "description": "How long the notes are held; default 1" }
                },
                "required": ["track", "pitches"]
            }),
            call: audition,
        },
    ]
}

fn level(l: &MeterLevel) -> Value {
    let r = |x: Option<f64>| x.map(|x| (x * 10.0).round() / 10.0);
    json!({ "peak_db": r(l.peak_db), "rms_db": r(l.rms_db) })
}

fn get_meters(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let host = ctx.host.as_mut().ok_or(
        "no live meters here: this MCP server is not running inside the studio (render_and_analyze still works)",
    )?;
    let m = host.meters()?;
    let p = ctx.session.project();
    let tracks: Vec<Value> = m
        .tracks
        .iter()
        .filter_map(|(id, l)| {
            let t = p.track(*id)?;
            let mut v = level(l);
            v["track"] = json!(id);
            v["name"] = json!(t.name);
            Some(v)
        })
        .collect();
    Ok(json!({
        "playing": m.playing,
        "tracks": tracks,
        "master": level(&m.master),
        "clipped": m.clipped,
    }))
}

fn audition(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let track = args
        .get("track")
        .and_then(Value::as_u64)
        .ok_or("track: a track id")?;
    let pitches: Vec<u8> = args
        .get("pitches")
        .and_then(Value::as_array)
        .ok_or("pitches: a list of MIDI note numbers or note names")?
        .iter()
        .map(|p| match p {
            Value::String(s) => parse_pitch(s),
            _ => p
                .as_u64()
                .filter(|p| *p <= 127)
                .map(|p| p as u8)
                .ok_or_else(|| format!("pitch {p}: 0 to 127 or a name like \"C4\"")),
        })
        .collect::<Result<_, _>>()?;
    if pitches.is_empty() || pitches.len() > 16 {
        return Err("pitches: 1 to 16 notes".into());
    }
    let velocity = match args.get("velocity").filter(|v| !v.is_null()) {
        None => 0.8,
        Some(v) => {
            let n = v
                .as_f64()
                .filter(|n| n.is_finite())
                .ok_or_else(|| format!("velocity: a number 0..1 or 1..127, got {v}"))?;
            crate::notation::velocity_value(n).map_err(|e| format!("velocity: {e}"))? as f64
        }
    };
    let seconds = args.get("seconds").and_then(Value::as_f64).unwrap_or(1.0);
    if !(seconds > 0.0 && seconds <= 10.0) {
        return Err("seconds: above 0, up to 10".into());
    }
    let t = ctx
        .session
        .project()
        .track(track)
        .ok_or(format!("no track {track}"))?;
    if t.instrument.is_none() {
        return Err(format!("track {track} ({}) has no instrument", t.name));
    }
    let host = ctx
        .host
        .as_mut()
        .ok_or("no audio output here: this MCP server is not running inside the studio")?;
    host.audition(track, &pitches, velocity as f32, seconds)?;
    let actor = ctx.actor.clone();
    let detail =
        json!({ "track": track, "pitches": pitches, "velocity": velocity, "seconds": seconds });
    ctx.session
        .note_event(&actor, Source::Mcp, "audition", detail.clone());
    Ok(detail)
}

#[cfg(test)]
mod tests {
    use crate::testing::{FakeHost, Studio};
    use serde_json::json;

    #[test]
    fn meters_and_auditions_go_through_the_host() {
        let mut s = Studio::new();
        let track = s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.basic" }),
        )["track"]
            .as_u64()
            .unwrap();
        assert!(s
            .call("get_meters", json!({}))
            .unwrap_err()
            .contains("no live"));
        assert!(s
            .call("audition", json!({ "track": track, "pitches": [60] }))
            .is_err());
        s.host = Some(FakeHost::default());
        let m = s.ok("get_meters", json!({}));
        assert_eq!(m["tracks"][0]["track"], track);
        assert_eq!(m["tracks"][0]["name"], "Lead");
        assert_eq!(m["master"]["peak_db"], -6.0);
        assert_eq!(m["clipped"], false);

        let v = s.ok(
            "audition",
            json!({ "track": track, "pitches": ["C4", 64, "G4"], "seconds": 0.5 }),
        );
        assert_eq!(v["pitches"], json!([60, 64, 67]));
        assert_eq!(
            s.host.as_ref().unwrap().auditions,
            [(track, vec![60, 64, 67], 0.8, 0.5)]
        );
        for bad in [
            json!({ "track": track, "pitches": [] }),
            json!({ "track": track, "pitches": [128] }),
            json!({ "track": track, "pitches": [60], "seconds": 0 }),
            json!({ "track": track, "pitches": [60], "velocity": 128 }),
            json!({ "track": track, "pitches": [60], "velocity": -1 }),
            json!({ "track": 999, "pitches": [60] }),
        ] {
            assert!(s.call("audition", bad.clone()).is_err(), "{bad}");
        }
        assert_eq!(s.host.as_ref().unwrap().auditions.len(), 1);

        // Audition velocity takes 0..1 or MIDI 1..127 (divided by 127).
        let v = s.ok(
            "audition",
            json!({ "track": track, "pitches": [60], "velocity": 100, "seconds": 0.25 }),
        );
        let want = 100.0 / 127.0;
        assert!((v["velocity"].as_f64().unwrap() - want).abs() < 1e-6, "{v}");
        assert!((s.host.as_ref().unwrap().auditions[1].2 as f64 - want).abs() < 1e-6);
    }
}
