//! Transport: play, stop and seek the studio's playhead, for the human listening along. Agents
//! cannot hear playback; they render (render_and_analyze) to check the sound.

use crate::notation::{beats_per_bar, format_position, position_arg};
use crate::plan::{reply, Plan};
use crate::{args, Ctx, Tool, TransportAction, TransportStatus};
use serde_json::{json, Value};
use studio_core::{Beats, Command, Project, Source};

const POSITION: &str =
    "Beats from the song start (0 = bar 1) or \"bar.beat\", 1-based (\"9.1\" is bar 9)";

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "transport_status",
            description: "Whether the studio is playing and where the playhead is: `playing`, `position_beats` (from the song start) and `position` (\"bar.beat\", 1-based), plus the loop region if one is set. Only available when the MCP server runs inside the studio.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: |ctx, _| run(ctx, TransportAction::Status),
        },
        Tool {
            name: "play",
            description: "Start playback through the studio's audio output, so the human hears the project: from `from` if given, else from the playhead. Playback loops inside the loop region when one is set (set_loop sets one, e.g. around a section). Use it to present your work to the human; to check the sound yourself, render instead (render_and_analyze, analyze_mix). Logged as a play event. Returns the transport status.",
            input_schema: || json!({
                "type": "object",
                "properties": { "from": { "type": ["number", "string"], "description": POSITION } }
            }),
            call: play,
        },
        Tool {
            name: "stop",
            description: "Stop playback; the playhead stays where it stopped. Logged as a stop event. Returns the transport status.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: |ctx, _| run(ctx, TransportAction::Stop),
        },
        Tool {
            name: "set_loop",
            description: "Set the loop region playback cycles in, as one undoable step (an edit, so it works without the studio too): a `section` by marker name (from its marker to the next, as list_sections shows), or `from` with `to` or `bars`; `off: true` clears it. Positions are beats or \"bar.beat\". Examples: {\"section\": \"Chorus\"}, {\"from\": \"9.1\", \"bars\": 4}. Returns the loop as {from, to, bars} (null when off).",
            input_schema: || json!({ "type": "object", "properties": {
                "section": { "type": "string", "description": "Loop this section (marker name)" },
                "from": { "type": ["number", "string"], "description": POSITION },
                "to": { "type": ["number", "string"], "description": "End of the loop: beats or \"bar.beat\" (exclusive)" },
                "bars": { "type": "number", "description": "Or the loop's length in bars from `from`" },
                "off": { "type": "boolean", "description": "Clear the loop region" },
            } }),
            call: set_loop,
        },
        Tool {
            name: "seek",
            description: "Move the playhead to `to`, playing or not. Returns the transport status.",
            input_schema: || json!({
                "type": "object",
                "properties": { "to": { "type": ["number", "string"], "description": POSITION } },
                "required": ["to"]
            }),
            call: seek,
        },
    ]
}

fn bpb(ctx: &Ctx) -> f64 {
    beats_per_bar(ctx.session.project().time_signature)
}

fn play(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    if let Some(from) = position_arg(args, "from", bpb(ctx))? {
        transport(ctx, TransportAction::Seek(from))?;
    }
    run(ctx, TransportAction::Play)
}

fn seek(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let to = position_arg(args, "to", bpb(ctx))?.ok_or("seek needs `to`")?;
    run(ctx, TransportAction::Seek(to))
}

/// The span of the section `name` (case-insensitive): its marker to the next, the last one to the
/// song's end.
fn section_span(p: &Project, name: &str) -> Result<(Beats, Beats), String> {
    let mut markers: Vec<_> = p.markers.iter().collect();
    markers.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let i = markers
        .iter()
        .position(|m| m.name.trim().eq_ignore_ascii_case(name.trim()))
        .ok_or_else(|| {
            let names: Vec<&str> = markers.iter().map(|m| m.name.as_str()).collect();
            if names.is_empty() {
                format!("no section {name:?}: the song has no markers (set_sections makes them)")
            } else {
                format!("no section {name:?}; sections: {}", names.join(", "))
            }
        })?;
    let start = markers[i].beat;
    let end = markers.get(i + 1).map_or(p.length_beats(), |m| m.beat);
    if end <= start {
        return Err(format!(
            "section {name:?} is empty: nothing after its marker"
        ));
    }
    Ok((start, end))
}

fn loop_json(p: &Project) -> Value {
    let bpb = beats_per_bar(p.time_signature);
    p.loop_region.map_or(Value::Null, |(a, b)| {
        json!({
            "from": format_position(a, bpb),
            "to": format_position(b, bpb),
            "bars": ((b - a) / bpb * 100.0).round() / 100.0,
        })
    })
}

fn set_loop(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let bpb = beats_per_bar(p.time_signature);
    let off = args::bool_or(a, "off", false)?;
    let section = args::opt_str(a, "section")?;
    let from = position_arg(a, "from", bpb)?;
    let to = position_arg(a, "to", bpb)?;
    let bars = args::opt_f64(a, "bars")?;
    let region = match (off, section, from) {
        (true, None, None) if to.is_none() && bars.is_none() => None,
        (true, ..) => return Err("`off` clears the loop; give it alone".into()),
        (false, Some(name), None) if to.is_none() && bars.is_none() => Some(section_span(p, name)?),
        (false, Some(_), _) => {
            return Err("give `section` alone, or `from` with `to` or `bars`".into())
        }
        (false, None, Some(from)) => {
            let end = match (to, bars) {
                (Some(to), None) => to,
                (None, Some(bars)) if bars.is_finite() && bars > 0.0 => from + bars * bpb,
                (None, Some(bars)) => {
                    return Err(format!("`bars` must be more than 0, got {bars}"))
                }
                _ => return Err("give `to` or `bars` with `from`".into()),
            };
            if end <= from {
                return Err(format!(
                    "the loop must end after it starts ({} to {})",
                    format_position(from, bpb),
                    format_position(end, bpb)
                ));
            }
            Some((from, end))
        }
        (false, None, None) => {
            return Err("give `section`, `from` with `to` or `bars`, or `off: true`".into())
        }
    };
    if region == p.loop_region {
        return Ok(json!({ "loop": loop_json(p), "changed": false }));
    }
    let mut plan = Plan::new(ctx);
    plan.push(Command::SetLoopRegion { region })?;
    plan.commit(ctx)?;
    let out = json!({ "loop": loop_json(ctx.session.project()), "changed": true });
    Ok(reply(ctx, out))
}

fn transport(ctx: &mut Ctx, action: TransportAction) -> Result<TransportStatus, String> {
    let host = ctx.host.as_mut().ok_or(
        "no transport here: this MCP server is not running inside the studio (render_and_analyze still works)",
    )?;
    host.transport(ctx.session.project(), action)
}

/// Runs `action`, logs a play or stop that changed the state, and answers the status.
fn run(ctx: &mut Ctx, action: TransportAction) -> Result<Value, String> {
    let before = transport(ctx, TransportAction::Status)?.playing;
    let s = transport(ctx, action)?;
    if before != s.playing {
        // Same shape as the UI's events: a play records the loop region it listens to.
        let (what, detail) = if s.playing {
            let loop_region = ctx.session.project().loop_region;
            (
                "play",
                json!({ "position_beats": s.position_beats, "loop_region": loop_region }),
            )
        } else {
            ("stop", json!({ "position_beats": s.position_beats }))
        };
        let actor = ctx.actor.clone();
        ctx.session.note_event(&actor, Source::Mcp, what, detail);
    }
    let p = ctx.session.project();
    let bpb = beats_per_bar(p.time_signature);
    Ok(json!({
        "playing": s.playing,
        "position_beats": s.position_beats,
        "position": format_position(s.position_beats, bpb),
        "loop": loop_json(p),
    }))
}

#[cfg(test)]
mod tests {
    use crate::testing::{FakeHost, Studio};
    use serde_json::json;

    #[test]
    fn plays_seeks_and_stops_through_the_host() {
        let mut s = Studio::new();
        assert!(s
            .call("play", json!({}))
            .unwrap_err()
            .contains("no transport"));
        s.host = Some(FakeHost::default());
        let v = s.ok("play", json!({ "from": "3.1" }));
        assert_eq!(v["playing"], true);
        assert_eq!(v["position_beats"], 8.0);
        assert_eq!(v["position"], "3.1");
        let v = s.ok("seek", json!({ "to": 2 }));
        assert_eq!(
            (v["playing"].clone(), v["position"].clone()),
            (json!(true), json!("1.3"))
        );
        assert!(s.call("seek", json!({})).is_err());
        assert_eq!(s.ok("stop", json!({}))["playing"], false);
        assert_eq!(s.ok("transport_status", json!({}))["playing"], false);
    }

    #[test]
    fn sets_the_loop_around_a_section_or_a_span() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Pad", "instrument": "basic", "notes": "C4:16" }),
        );
        s.ok(
            "set_sections",
            json!({ "sections": [{ "name": "Verse", "bar": 1 }, { "name": "Chorus", "bar": 3 }] }),
        );
        let v = s.ok("set_loop", json!({ "section": "chorus" }));
        assert_eq!(
            v["loop"],
            json!({ "from": "3.1", "to": "5.1", "bars": 2.0 }),
            "{v}"
        );
        assert_eq!(s.project().loop_region, Some((8.0, 16.0)));

        s.ok("set_loop", json!({ "from": "2.1", "bars": 1 }));
        assert_eq!(s.project().loop_region, Some((4.0, 8.0)));
        s.ok("set_loop", json!({ "from": 0, "to": "1.3" }));
        assert_eq!(s.project().loop_region, Some((0.0, 2.0)));
        let again = s.ok("set_loop", json!({ "from": 0, "to": 2 }));
        assert_eq!(again["changed"], false);
        s.ok("undo", json!({}));
        assert_eq!(s.project().loop_region, Some((4.0, 8.0)));
        assert_eq!(
            s.ok("set_loop", json!({ "off": true }))["loop"],
            json!(null)
        );
        assert_eq!(s.project().loop_region, None);

        for bad in [
            json!({}),
            json!({ "section": "Bridge" }),
            json!({ "from": 4 }),
            json!({ "from": 4, "to": 2 }),
            json!({ "from": 4, "bars": 0 }),
            json!({ "section": "Verse", "from": 0, "to": 4 }),
            json!({ "off": true, "from": 0 }),
        ] {
            assert!(s.call("set_loop", bad.clone()).is_err(), "{bad}");
        }
    }
}
