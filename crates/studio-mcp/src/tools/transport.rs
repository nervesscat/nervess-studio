//! Transport: play, stop and seek the studio's playhead, for the human listening along. Agents
//! cannot hear playback; they render (render_and_analyze) to check the sound.

use crate::notation::{beats_per_bar, format_position, position_arg};
use crate::{Ctx, Tool, TransportAction, TransportStatus};
use serde_json::{json, Value};
use studio_core::Source;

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
            description: "Start playback through the studio's audio output, so the human hears the project: from `from` if given, else from the playhead. Playback loops inside the loop region when one is set (execute SetLoopRegion to set one). Use it to present your work to the human; to check the sound yourself, render instead (render_and_analyze, analyze_mix). Logged as a play event. Returns the transport status.",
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
        "loop": p.loop_region.map(|(a, b)| json!({
            "from": format_position(a, bpb),
            "to": format_position(b, bpb),
        })),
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
}
