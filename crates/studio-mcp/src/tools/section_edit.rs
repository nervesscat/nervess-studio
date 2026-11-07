//! Section edits that complete move_section and duplicate_section: take a section out of the
//! song with its time (the rest closes up), or rename it. One undoable step each; both answer the
//! sections as they are after the edit.

use crate::plan::{reply, Plan};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, Marker, Project};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "remove_section",
            description: "Take a section (marker name like \"Bridge\" or marker id; it runs to the next marker, the last to the song's end) out of the song in one undoable step: its clips (cut at its edges) and its marker go, and everything after it moves earlier to close the gap. Answers the sections left.",
            input_schema: || json!({ "type": "object", "properties": {
                "section": { "type": ["integer", "string"], "description": "Marker name or id" },
            }, "required": ["section"] }),
            call: remove_section,
        },
        Tool {
            name: "rename_section",
            description: "Rename a section (its marker, by name or id) in one undoable step. Answers the sections.",
            input_schema: || json!({ "type": "object", "properties": {
                "section": { "type": ["integer", "string"], "description": "Marker name or id" },
                "name": { "type": "string" },
            }, "required": ["section", "name"] }),
            call: rename_section,
        },
    ]
}

/// The marker a section is named by (id, or name case-insensitively).
fn marker<'a>(p: &'a Project, v: Option<&Value>) -> Result<&'a Marker, String> {
    let v = v.ok_or("`section` is required")?;
    match v {
        Value::Number(n) => n.as_u64().and_then(|id| p.marker(id)),
        Value::String(s) => p
            .markers
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(s.trim())),
        _ => None,
    }
    .ok_or_else(|| {
        let names: Vec<&str> = p.markers.iter().map(|m| m.name.as_str()).collect();
        format!("no section {v} (sections: {})", names.join(", "))
    })
}

fn sections_reply(ctx: &Ctx) -> Value {
    reply(
        ctx,
        json!({ "sections": super::sections::sections(ctx.session.project()) }),
    )
}

fn remove_section(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let m = marker(p, a.get("section"))?;
    let (start, end) = p.section(m.id).unwrap();
    let end = end.unwrap_or_else(|| p.length_beats());
    let mut plan = Plan::new(ctx);
    if end > start {
        plan.push(Command::RemoveTime { start, end })?;
    } else {
        // An empty last section: only its marker goes.
        plan.push(Command::RemoveMarker { marker: m.id })?;
    }
    plan.commit(ctx)?;
    Ok(sections_reply(ctx))
}

fn rename_section(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let m = marker(p, a.get("section"))?.id;
    let name = args::str(a, "name")?.trim().to_string();
    if name.is_empty() {
        return Err("a section needs a name".into());
    }
    let mut plan = Plan::new(ctx);
    plan.push(Command::RenameMarker { marker: m, name })?;
    plan.commit(ctx)?;
    Ok(sections_reply(ctx))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn a_removed_section_takes_its_time_and_a_renamed_one_keeps_it() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "synth.basic", "notes": "C4:4", "repeat": 3 }),
        );
        s.ok(
            "set_sections",
            json!({ "sections": [{ "name": "Intro", "bar": 1 }, { "name": "Bridge", "bar": 2 }, { "name": "Outro", "bar": 3 }] }),
        );
        let v = s.ok("remove_section", json!({ "section": "bridge" }));
        let names: Vec<&str> = v["sections"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Intro", "Outro"]);
        assert_eq!(v["sections"][1]["start"], "2.1", "the outro closed up");
        assert_eq!(s.project().length_beats(), 8.0);
        let v = s.ok(
            "rename_section",
            json!({ "section": "Outro", "name": "Coda" }),
        );
        assert_eq!(v["sections"][1]["name"], "Coda");
        assert!(s
            .call("remove_section", json!({ "section": "Verse" }))
            .unwrap_err()
            .contains("Intro"));
        assert!(s
            .call("rename_section", json!({ "section": "Coda", "name": " " }))
            .is_err());
    }
}
