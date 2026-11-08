//! MIDI with hardware, for agents: the output ports, an external instrument on a track (a
//! hardware synth the track plays), MIDI clock out, each input's filter / remap / thru, and
//! the MIDI monitor (what the human's controllers are actually sending).

use crate::plan::{reply, Plan};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, Id, TrackKind};

/// The device kind of an external instrument (studio-synths `external.rs`).
const EXTERNAL: &str = "synth.external";

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_midi_outputs",
            description: "The studio's MIDI output ports (hardware synths, interfaces) by id, and which ones are in use (by an external instrument or MIDI clock). Read-only; only available inside the studio.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: |ctx, _| io(ctx, "outputs", &json!({})),
        },
        Tool {
            name: "set_external_instrument",
            description: "Make a track play a hardware synth over MIDI: its instrument becomes synth.external on output `port` (an id from list_midi_outputs), `channel` 1-16, optional `program` 1-128 and `bank` (0-16383, bank select MSB*128+LSB), `delay_ms` 0-500 to line the hardware up with the mix. One undo step. The track then makes no sound itself: the synth's audio comes back through an audio input.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"] },
                "port": { "type": "string" },
                "channel": { "type": "integer", "minimum": 1, "maximum": 16 },
                "program": { "type": "integer", "minimum": 1, "maximum": 128 },
                "bank": { "type": "integer", "minimum": 0, "maximum": 16383 },
                "delay_ms": { "type": "number", "minimum": 0, "maximum": 500 },
            }, "required": ["track", "port"] }),
            call: set_external_instrument,
        },
        Tool {
            name: "set_midi_clock_out",
            description: "Send MIDI clock (24 a beat, with Start / Stop / Song Position) to output `port`, so drum machines and sequencers follow the studio's tempo and transport; `port: null` stops. `mtc` (\"24\", \"25\", \"29.97\" or \"30\", or null to stop) also sends MIDI Time Code on the same output while the transport plays, for gear that follows timecode; it needs a clock port. Give `port`, `mtc`, or both. Only available inside the studio.",
            input_schema: || json!({ "type": "object", "properties": {
                "port": { "type": ["string", "null"] },
                "mtc": { "type": ["string", "null"], "enum": ["24", "25", "29.97", "30", null] },
            } }),
            call: set_midi_clock_out,
        },
        Tool {
            name: "set_midi_clock_in",
            description: "Follow an external clock master on MIDI input `port` (an id from list_inputs, connected): its Start / Continue start the transport where the master is (taking the master's tempo when it differs), Stop stops it, Song Position moves it. `port: null` goes back to the studio's own clock. `timecode: true` follows the master's MIDI Time Code instead of its clock (the transport plays where its timecode says, and seeks when it drifts; needs a port). Answers what the studio hears from the master (running, bpm, timecode). Only available inside the studio.",
            input_schema: || json!({ "type": "object", "properties": {
                "port": { "type": ["string", "null"] },
                "timecode": { "type": "boolean", "description": "Follow MIDI Time Code, not the clock (default false)" },
            }, "required": ["port"] }),
            call: set_midi_clock_in,
        },
        Tool {
            name: "set_input_route",
            description: "What a MIDI input (`id` from list_inputs) lets through before it plays: `channels` (1-16 let in, [] for all), `block` (kinds dropped: notes, cc, pitch_bend, pressure, program, system), `channel` (remap every message to 1-16, null to keep), `transpose` (-48..48 semitones), `thru` (an output port the input is echoed to, null for none). Fields left out are reset to pass-through. Only available inside the studio.",
            input_schema: || json!({ "type": "object", "properties": {
                "id": { "type": "string" },
                "channels": { "type": "array", "items": { "type": "integer" } },
                "block": { "type": "array", "items": { "enum": ["notes", "cc", "pitch_bend", "pressure", "program", "system"] } },
                "channel": { "type": ["integer", "null"] },
                "transpose": { "type": "integer" },
                "thru": { "type": ["string", "null"] },
            }, "required": ["id"] }),
            call: |ctx, a| io(ctx, "input_route", a),
        },
        Tool {
            name: "midi_monitor",
            description: "What the human's MIDI inputs sent lately: the last messages (up to 256), each with its port, time, raw bytes and decoded kind, channel and values; pass `since` (the `next` of a previous answer) for only newer ones. Use it to see what a controller's knob or pad sends before mapping it. Only available inside the studio.",
            input_schema: || json!({ "type": "object", "properties": {
                "since": { "type": "integer", "minimum": 0 },
            } }),
            call: |ctx, a| io(ctx, "monitor", a),
        },
    ]
}

/// Asks the studio around the session; an error without one.
fn io(ctx: &mut Ctx, what: &str, a: &Value) -> Result<Value, String> {
    let host = ctx
        .host
        .as_deref_mut()
        .ok_or("MIDI hardware is only available inside the studio")?;
    host.midi_io(what, a)
}

fn set_midi_clock_out(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    if a.get("port").is_none() && a.get("mtc").is_none() {
        return Err("give port (an output id, or null to stop the clock), mtc, or both".into());
    }
    let mut out = Value::Null;
    if a.get("port").is_some() {
        out = io(ctx, "clock_out", a)?;
    }
    if a.get("mtc").is_some() {
        out = io(ctx, "mtc_out", a)?;
    }
    Ok(out)
}

fn set_midi_clock_in(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let out = io(ctx, "clock_in", a)?;
    match a.get("timecode").and_then(Value::as_bool) {
        Some(follow) => io(ctx, "timecode_in", &json!({ "follow": follow })),
        None => Ok(out),
    }
}

fn set_external_instrument(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let track: Id = crate::resolve::track_arg(ctx.session.project(), a, "track")?;
    let port = args::str(a, "port")?.to_string();
    let channel = args::opt_f64(a, "channel")?.unwrap_or(1.0);
    if !(1.0..=16.0).contains(&channel) || channel.fract() != 0.0 {
        return Err(format!("channel {channel}: 1-16"));
    }
    let t = ctx
        .session
        .project()
        .track(track)
        .ok_or(format!("no track {track}"))?;
    if t.kind != TrackKind::Instrument {
        return Err("an external instrument goes on an instrument track".into());
    }
    let existing = t
        .instrument
        .as_ref()
        .filter(|d| d.kind == EXTERNAL)
        .map(|d| d.id);
    let mut params = vec![("channel".to_string(), channel as f32)];
    if let Some(p) = args::opt_f64(a, "program")? {
        params.push((
            "program".into(),
            args::in_range("program", p, 1.0, 128.0)? as f32,
        ));
    }
    if let Some(b) = args::opt_f64(a, "bank")? {
        params.push((
            "bank".into(),
            args::in_range("bank", b, 0.0, 16383.0)? as f32 + 1.0,
        ));
    }
    if let Some(d) = args::opt_f64(a, "delay_ms")? {
        params.push((
            "delay".into(),
            args::in_range("delay_ms", d, 0.0, 500.0)? as f32,
        ));
    }
    let mut plan = Plan::new(ctx);
    let device = match existing {
        Some(d) => d,
        None => plan.create(Command::SetInstrument {
            track,
            kind: EXTERNAL.into(),
            name: None,
        })?,
    };
    plan.push(Command::SetDeviceData {
        device,
        key: "port".into(),
        value: port.clone(),
    })?;
    for (param, value) in params {
        plan.push(Command::SetParam {
            device,
            param,
            value,
        })?;
    }
    plan.commit(ctx)?;
    Ok(reply(
        ctx,
        json!({ "track": track, "device": device, "port": port, "channel": channel }),
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn a_track_becomes_an_external_instrument_in_one_undo_step() {
        let mut s = Studio::new();
        let t = s.call("create_track", json!({ "name": "Juno" })).unwrap()["track"].clone();
        let v = s
            .call(
                "set_external_instrument",
                json!({ "track": t, "port": "Juno-106", "channel": 3, "program": 12, "bank": 1, "delay_ms": 8 }),
            )
            .unwrap();
        let d = s
            .project()
            .tracks
            .iter()
            .find(|x| x.name == "Juno")
            .unwrap()
            .instrument
            .clone()
            .unwrap();
        assert_eq!(d.kind, "synth.external");
        assert_eq!(d.data.get("port").map(String::as_str), Some("Juno-106"));
        assert_eq!(d.params.get("channel"), Some(&3.0));
        assert_eq!(d.params.get("program"), Some(&12.0));
        assert_eq!(d.params.get("bank"), Some(&2.0), "bank 1 is the param's 2");
        assert_eq!(d.params.get("delay"), Some(&8.0));
        assert_eq!(v["device"], json!(d.id));
        // Set again: the same device, a new port.
        s.call(
            "set_external_instrument",
            json!({ "track": t, "port": "Other" }),
        )
        .unwrap();
        let d2 = s.project().tracks[0].instrument.clone().unwrap();
        assert_eq!(d2.id, d.id);
        assert!(s
            .call(
                "set_external_instrument",
                json!({ "track": t, "port": "x", "channel": 17 })
            )
            .is_err());
        // Without the studio, the hardware tools answer an error.
        assert!(s.call("list_midi_outputs", json!({})).is_err());
        assert!(s.call("midi_monitor", json!({})).is_err());
        assert!(s
            .call("set_midi_clock_in", json!({ "port": "Keys" }))
            .is_err());
    }
}
