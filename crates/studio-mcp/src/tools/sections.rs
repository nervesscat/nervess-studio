//! The song's sections: markers laid out in one call and read back with their lengths (arrange.rs
//! builds a whole song structure from a loop; these only place and read the markers).

use crate::notation::{beats_per_bar, format_position, parse_position};
use crate::plan::{reply, Plan};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, Project};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "set_sections",
            description: "Lay out the song's sections in one undoable step: `sections` is a list of {name, bar (1-based) or at (beats or \"bar.beat\"), color?}; each starts a section that runs to the next (markers in the project). The existing markers are replaced unless `keep: true`. Answers the sections as list_sections does.",
            input_schema: || json!({ "type": "object", "properties": {
                "sections": { "type": "array", "items": { "type": "object", "properties": {
                    "name": { "type": "string" },
                    "bar": { "type": "integer", "minimum": 1, "description": "Bar the section starts on, 1-based" },
                    "at": { "type": ["number", "string"], "description": "Or a position: beats, or \"bar.beat\"" },
                    "color": { "type": "string", "description": "Hex colour, e.g. #e0a030" },
                }, "required": ["name"] } },
                "keep": { "type": "boolean", "description": "Keep the existing markers; default false" },
            }, "required": ["sections"] }),
            call: set_sections,
        },
        Tool {
            name: "list_sections",
            description: "The song's sections in order: name, marker id, start (\"bar.beat\" and beats), length in bars and seconds (to the next marker, the last one to the end of the song).",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: |ctx, _| Ok(json!({ "sections": sections(ctx.session.project()) })),
        },
    ]
}

/// The markers in time order, each with its length to the next one (the last to the song's end).
pub fn sections(p: &Project) -> Vec<Value> {
    let bpb = beats_per_bar(p.time_signature);
    let mut markers: Vec<_> = p.markers.iter().collect();
    markers.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let end = p.length_beats();
    markers
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let next = markers.get(i + 1).map_or(end.max(m.beat), |n| n.beat);
            let beats = (next - m.beat).max(0.0);
            json!({
                "id": m.id,
                "name": m.name,
                "start": format_position(m.beat, bpb),
                "start_beats": m.beat,
                "bars": (beats / bpb * 100.0).round() / 100.0,
                // Through the tempo map: a section after a tempo change lasts accordingly.
                "seconds": ((p.beats_to_seconds(m.beat + beats) - p.beats_to_seconds(m.beat)) * 10.0).round() / 10.0,
            })
        })
        .collect()
}

fn set_sections(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let bpb = beats_per_bar(ctx.session.project().time_signature);
    let list = a
        .get("sections")
        .and_then(Value::as_array)
        .ok_or("`sections` is a list of {name, bar or at, color?}")?;
    let mut plan = Plan::new(ctx);
    if !args::bool_or(a, "keep", false)? {
        let ids: Vec<_> = plan.project().markers.iter().map(|m| m.id).collect();
        for marker in ids {
            plan.push(Command::RemoveMarker { marker })?;
        }
    }
    for (i, s) in list.iter().enumerate() {
        let at = |e: String| format!("sections[{i}]: {e}");
        let name = args::str(s, "name").map_err(at)?.to_string();
        let beat = match (s.get("bar").and_then(Value::as_u64), s.get("at")) {
            (Some(bar), _) if bar >= 1 => (bar - 1) as f64 * bpb,
            (None, Some(v)) if !v.is_null() => parse_position(v, bpb).map_err(at)?,
            _ => return Err(at("give `bar` (1-based) or `at`".into())),
        };
        let color = args::opt_str(s, "color").map_err(at)?.map(str::to_string);
        plan.push(Command::AddMarker {
            beat,
            name: Some(name),
            color,
        })
        .map_err(at)?;
    }
    plan.commit(ctx)?;
    let out = json!({ "sections": sections(ctx.session.project()) });
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn lays_out_sections_replaces_them_and_undoes_in_one_step() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic", "notes": "C4:4", "repeat": 16 }),
        );
        let v = s.ok(
            "set_sections",
            json!({ "sections": [
                { "name": "Intro", "bar": 1 },
                { "name": "Verse", "bar": 5 },
                { "name": "Chorus", "at": "13.1", "color": "#e0a030" },
            ] }),
        );
        let secs = v["sections"].as_array().unwrap();
        assert_eq!(secs.len(), 3);
        assert_eq!(secs[1]["name"], "Verse");
        assert_eq!(secs[1]["start"], "5.1");
        assert_eq!(secs[1]["bars"], 8.0);
        // The last runs to the end of the song (16 bars).
        assert_eq!(secs[2]["bars"], 4.0);
        let v = s.ok(
            "set_sections",
            json!({ "sections": [{ "name": "All", "bar": 1 }] }),
        );
        assert_eq!(v["sections"].as_array().unwrap().len(), 1);
        s.ok("undo", json!({}));
        assert_eq!(s.project().markers.len(), 3);
        assert!(s
            .call("set_sections", json!({ "sections": [{ "name": "X" }] }))
            .unwrap_err()
            .contains("sections[0]"));
        let l = s.ok("list_sections", json!({}));
        assert_eq!(l["sections"][0]["name"], "Intro");
    }
}
