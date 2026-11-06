//! MCP tools that need the running studio rather than the project: the realtime transport,
//! the live meters and auditioning notes on the engine. Served over HTTP `/mcp` next to
//! studio-mcp's tools (which work on the session alone, so they also run over stdio).

use crate::state::AppState;
use serde_json::{json, Value};
use std::time::Duration;
use studio_core::{Actor, Source};
use studio_engine::analysis::to_db;

/// The tool definitions, as `tools/list` lists them.
pub fn list() -> Vec<Value> {
    vec![
        json!({
            "name": "transport",
            "description": "Play, stop, toggle or seek the studio's realtime transport (what the human hears), or just read it. Returns {playing, position_beats}. To judge how something sounds, prefer render_and_analyze: this is for playing to the human.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["play", "stop", "toggle", "seek", "status"], "description": "Default status" },
                    "beats": { "type": "number", "minimum": 0, "description": "Where to seek to (action seek)" },
                },
            },
        }),
        json!({
            "name": "get_meters",
            "description": "The live meters of the realtime engine right now: peak and RMS in dBFS per track and for the master, and whether the master clipped since the last call. Meaningful while the transport plays or notes sound.",
            "inputSchema": { "type": "object", "properties": {} },
        }),
        json!({
            "name": "audition",
            "description": "Play notes on a track's instrument now, through the realtime engine, for the human to hear (a chord or a single note), released after `seconds`.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "track": { "type": "integer" },
                    "pitches": { "type": "array", "items": { "type": "integer", "minimum": 0, "maximum": 127 }, "minItems": 1, "maxItems": 16 },
                    "velocity": { "type": "number", "minimum": 0, "maximum": 1, "description": "Default 0.8" },
                    "seconds": { "type": "number", "exclusiveMinimum": 0, "maximum": 10, "description": "Default 1" },
                },
                "required": ["track", "pitches"],
            },
        }),
    ]
}

pub fn handles(name: &str) -> bool {
    matches!(name, "transport" | "get_meters" | "audition")
}

fn db(x: f32) -> f64 {
    (f64::from(to_db(x)) * 10.0).round() / 10.0
}

/// Runs a tool for `actor`; `Err` is the error text the agent sees.
pub fn call(st: &AppState, actor: &Actor, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "transport" => transport(st, actor, args),
        "get_meters" => Ok(meters(st)),
        "audition" => audition(st, actor, args),
        _ => Err(format!("unknown tool {name}")),
    }
}

fn transport(st: &AppState, actor: &Actor, args: &Value) -> Result<Value, String> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("status");
    let (before, after) = {
        let mut a = st.audio.lock().unwrap();
        let before = a.is_playing();
        let after = match action {
            "play" => a.play(),
            "stop" => a.stop(),
            "toggle" => a.toggle(),
            "status" => a.status(),
            "seek" => match args.get("beats").and_then(Value::as_f64) {
                Some(b) if b.is_finite() && b >= 0.0 => a.seek(b),
                _ => return Err("seek needs beats ≥ 0".into()),
            },
            other => {
                return Err(format!(
                    "unknown action {other}: play, stop, toggle, seek, status"
                ))
            }
        };
        (before, after)
    };
    if before != after.playing {
        let what = if after.playing { "play" } else { "stop" };
        st.studio.lock().unwrap().session.note_event(
            actor,
            Source::Mcp,
            what,
            json!({ "position_beats": after.position_beats }),
        );
    }
    if action != "status" {
        st.broadcast(&crate::transport::transport_msg(after));
    }
    Ok(json!(after))
}

fn meters(st: &AppState) -> Value {
    let monitor = st.audio.lock().unwrap().monitor();
    let levels = monitor.meters().levels();
    monitor.meters().reset_clip();
    let names: std::collections::HashMap<_, _> = {
        let s = st.studio.lock().unwrap();
        s.session
            .project()
            .tracks
            .iter()
            .map(|t| (t.id, t.name.clone()))
            .collect()
    };
    let level = |l: &studio_engine::renderer::Level| json!({ "peak_db": l.peak.map(db), "rms_db": l.rms.map(db) });
    let tracks: Vec<Value> = levels
        .tracks
        .iter()
        .filter(|(id, _)| names.contains_key(id))
        .map(|(id, l)| {
            let mut v = level(l);
            v["track"] = json!(id);
            v["name"] = json!(names[id]);
            v
        })
        .collect();
    json!({
        "playing": monitor.transport().playing,
        "tracks": tracks,
        "master": level(&levels.master),
        "clipped": levels.clipped,
    })
}

fn audition(st: &AppState, actor: &Actor, args: &Value) -> Result<Value, String> {
    let track = args
        .get("track")
        .and_then(Value::as_u64)
        .ok_or("track: a track id")?;
    let pitches: Vec<u8> = args
        .get("pitches")
        .and_then(Value::as_array)
        .ok_or("pitches: a list of MIDI note numbers")?
        .iter()
        .map(|p| p.as_u64().filter(|p| *p <= 127).map(|p| p as u8))
        .collect::<Option<_>>()
        .ok_or("pitches: 0 to 127")?;
    if pitches.is_empty() || pitches.len() > 16 {
        return Err("pitches: 1 to 16 notes".into());
    }
    let velocity = args.get("velocity").and_then(Value::as_f64).unwrap_or(0.8);
    let seconds = args.get("seconds").and_then(Value::as_f64).unwrap_or(1.0);
    if !(0.0..=1.0).contains(&velocity) || !(seconds > 0.0 && seconds <= 10.0) {
        return Err("velocity 0 to 1, seconds above 0 up to 10".into());
    }
    {
        let mut s = st.studio.lock().unwrap();
        let t = s
            .session
            .project()
            .track(track)
            .ok_or(format!("no track {track}"))?;
        if t.instrument.is_none() {
            return Err(format!("track {track} has no instrument"));
        }
        s.session.note_event(
            actor,
            Source::Mcp,
            "audition",
            json!({ "track": track, "pitches": pitches, "velocity": velocity, "seconds": seconds }),
        );
    }
    {
        let mut a = st.audio.lock().unwrap();
        for &p in &pitches {
            a.note_on(track, p, velocity as f32);
        }
    }
    let st = st.clone();
    let release = pitches.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs_f64(seconds)).await;
        let mut a = st.audio.lock().unwrap();
        for p in release {
            a.note_off(track, p);
        }
    });
    Ok(json!({ "track": track, "pitches": pitches, "seconds": seconds }))
}
