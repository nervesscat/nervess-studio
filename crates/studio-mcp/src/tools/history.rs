//! The undo history: what each undo step was, who made it, and going back or forward to any of
//! them in one call.

use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{History, Source};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "undo_history",
            description: "The undo history: every step that can be undone or redone (oldest first), each with a label, who made it (the human or an agent) and how many commands it holds, and `position`, how many steps are applied. A batch of commands, a preset or a fader drag is one step. Use it to see what the human changed since you last looked, or before jumping back.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: |ctx, _| Ok(history_json(&ctx.session.history())),
        },
        Tool {
            name: "jump_history",
            description: "Undoes or redoes until `position` steps of undo_history are applied: 0 undoes everything, a number past the end redoes everything. Each step on the way is logged as an undo or a redo.",
            input_schema: || json!({
                "type": "object",
                "properties": { "position": { "type": "integer", "minimum": 0 } },
                "required": ["position"]
            }),
            call: jump,
        },
    ]
}

fn history_json(h: &History) -> Value {
    let steps: Vec<Value> = h
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            json!({
                "position": i + 1,
                "label": s.label,
                "by": s.actor.name,
                "source": s.source,
                "commands": s.count,
                "done": i < h.position,
            })
        })
        .collect();
    json!({ "position": h.position, "steps": steps, "truncated": h.truncated })
}

fn jump(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let position = args::u64(a, "position")? as usize;
    let actor = ctx.actor.clone();
    let moved = ctx.session.jump(&actor, Source::Mcp, position);
    let mut out = history_json(&ctx.session.history());
    out["moved"] = json!(moved);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn lists_the_steps_and_jumps_back_and_forth() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.basic" }),
        );
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "set_tempo", "bpm": 90.0 }] }),
        );
        let h = s.ok("undo_history", json!({}));
        let n = h["position"].as_u64().unwrap();
        assert!(n >= 2, "{h}");
        let last = &h["steps"][n as usize - 1];
        assert_eq!(last["label"], "Set tempo");
        assert_eq!(last["by"], "test");

        let back = s.ok("jump_history", json!({ "position": 0 }));
        assert_eq!(
            (back["position"].clone(), back["moved"].clone()),
            (json!(0), json!(n))
        );
        assert!(s.project().tracks.is_empty());
        let again = s.ok("jump_history", json!({ "position": 1000 }));
        assert_eq!(again["position"], n);
        assert_eq!(s.project().tempo_bpm, 90.0);
        assert!(s.call("jump_history", json!({ "position": -1 })).is_err());
    }

    #[test]
    fn a_step_a_tool_makes_of_several_commands_is_named_after_it() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.basic" }),
        );
        let h = s.session.history();
        let step = h.steps.last().unwrap();
        assert!(step.count > 1, "{step:?}");
        assert_eq!(step.label, "Create track");
        assert!(step.named);
        // One command keeps its own name.
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "set_tempo", "bpm": 90.0 }] }),
        );
        assert_eq!(s.session.history().steps.last().unwrap().label, "Set tempo");
        assert_eq!(crate::plan::tool_label("compose_song"), "Compose song");
    }
}
