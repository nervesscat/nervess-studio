//! Editing operations: split and join clips; insert, remove, duplicate and move time across
//! every track, and whole sections by name. Each tool call is one undoable step.

use crate::notation::{beats_per_bar, format_position, length_arg, position_arg};
use crate::plan::{reply, Plan};
use crate::{resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, Id, Project};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "split_clip",
            description: "Cut a clip (id or name) in two at song position `at` (beats or \"bar.beat\"). The clip keeps the left part; the right part is a new clip, returned. MIDI notes after the cut move to it, a note across the cut is shortened; audio carries on in its sample. One undoable step.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"], "description": "Clip id or name" },
                "at": { "type": ["number", "string"], "description": "Song position inside the clip: beats or \"bar.beat\"" },
            }, "required": ["clip", "at"] }),
            call: split_clip,
        },
        Tool {
            name: "join_clips",
            description: "Join clips on one track (`clips`: ids or names, two or more) into the earliest one, spanning from the first start to the last end. MIDI notes keep their song positions; audio clips join when they are pieces of one take (as split_clip leaves them). One undoable step.",
            input_schema: || json!({ "type": "object", "properties": {
                "clips": { "type": "array", "items": { "type": ["integer", "string"] }, "minItems": 2 },
            }, "required": ["clips"] }),
            call: join_clips,
        },
        Tool {
            name: "insert_time",
            description: "Open a gap of `length` (beats or \"2 bars\") at `at` (beats or \"bar.beat\") across every track: clips, markers and the loop region after it move later; a clip across `at` is cut around the gap. One undoable step.",
            input_schema: || json!({ "type": "object", "properties": {
                "at": { "type": ["number", "string"] },
                "length": { "type": ["number", "string"] },
            }, "required": ["at", "length"] }),
            call: insert_time,
        },
        Tool {
            name: "remove_time",
            description: "Take out `start`..`end` (beats or \"bar.beat\") across every track: what lies inside goes, clips are cut at the edges, and the rest of the song moves earlier to close the gap. One undoable step.",
            input_schema: || json!({ "type": "object", "properties": {
                "start": { "type": ["number", "string"] },
                "end": { "type": ["number", "string"] },
            }, "required": ["start", "end"] }),
            call: remove_time,
        },
        Tool {
            name: "duplicate_time",
            description: "Repeat `start`..`end` (beats or \"bar.beat\") right after itself, `times` times (default 1), across every track: the song after it moves later and the clips and markers inside are copied into the gap. One undoable step.",
            input_schema: || json!({ "type": "object", "properties": {
                "start": { "type": ["number", "string"] },
                "end": { "type": ["number", "string"] },
                "times": { "type": "integer", "minimum": 1, "maximum": 64 },
            }, "required": ["start", "end"] }),
            call: duplicate_time,
        },
        Tool {
            name: "move_section",
            description: "Move a section (marker name like \"Chorus\" or marker id; it runs to the next marker) to start where `before` (another section) starts, or at `to` (beats or \"bar.beat\"), or to the end with `to: \"end\"`. Its clips and marker go with it, the gap closes and the song opens up where it lands. One undoable step. Answers the sections in their new order.",
            input_schema: || json!({ "type": "object", "properties": {
                "section": { "type": ["integer", "string"], "description": "Marker name or id" },
                "before": { "type": ["integer", "string"], "description": "Put it where this section starts" },
                "to": { "type": ["number", "string"], "description": "Or a song position, or \"end\"" },
            }, "required": ["section"] }),
            call: move_section,
        },
        Tool {
            name: "duplicate_section",
            description: "Repeat a section (marker name or id) right after itself `times` times (default 1), with its clips and marker; the rest of the song moves later. One undoable step. Answers the sections.",
            input_schema: || json!({ "type": "object", "properties": {
                "section": { "type": ["integer", "string"], "description": "Marker name or id" },
                "times": { "type": "integer", "minimum": 1, "maximum": 64 },
            }, "required": ["section"] }),
            call: duplicate_section,
        },
    ]
}

/// The span of the section a marker starts (by id or name, case-insensitive): to the next
/// marker, the last one to the song's end.
fn section(p: &Project, v: Option<&Value>, key: &str) -> Result<(f64, f64, String), String> {
    let v = v.ok_or_else(|| format!("`{key}` is required"))?;
    let m = match v {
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
    })?;
    let (start, end) = p.section(m.id).unwrap();
    let end = end.unwrap_or_else(|| p.length_beats());
    if end <= start {
        return Err(format!("section \"{}\" is empty: nothing after it", m.name));
    }
    Ok((start, end, m.name.clone()))
}

fn move_section(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let bpb = beats_per_bar(p.time_signature);
    let (start, end, _) = section(p, a.get("section"), "section")?;
    let to = if a.get("before").is_some_and(|v| !v.is_null()) {
        section(p, a.get("before"), "before")?.0
    } else if a.get("to").and_then(Value::as_str) == Some("end") {
        p.length_beats().max(end)
    } else {
        required(position_arg(a, "to", bpb)?, "before` or `to")?
    };
    let mut plan = Plan::new(ctx);
    plan.push(Command::MoveTime { start, end, to })?;
    plan.commit(ctx)?;
    let out = json!({ "sections": super::sections::sections(ctx.session.project()) });
    Ok(reply(ctx, out))
}

fn duplicate_section(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let (start, end, _) = section(p, a.get("section"), "section")?;
    let times = crate::args::opt_u64(a, "times")?.unwrap_or(1);
    if !(1..=64).contains(&times) {
        return Err("`times` must be 1..64".into());
    }
    let d = end - start;
    let mut plan = Plan::new(ctx);
    for i in 0..times {
        let at = start + i as f64 * d;
        plan.push(Command::DuplicateTime {
            start: at,
            end: at + d,
        })?;
    }
    plan.commit(ctx)?;
    let out = json!({ "sections": super::sections::sections(ctx.session.project()) });
    Ok(reply(ctx, out))
}

fn required(v: Option<f64>, key: &str) -> Result<f64, String> {
    v.ok_or_else(|| format!("`{key}` is required"))
}

fn split_clip(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let bpb = beats_per_bar(p.time_signature);
    let clip = resolve::clip_arg(p, a, "clip")?;
    let at = required(position_arg(a, "at", bpb)?, "at")?;
    let mut plan = Plan::new(ctx);
    let right = plan.create(Command::SplitClip { clip, at })?;
    plan.commit(ctx)?;
    Ok(reply(
        ctx,
        json!({ "left": clip, "right": right, "at": format_position(at, bpb) }),
    ))
}

fn join_clips(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let list = a
        .get("clips")
        .and_then(Value::as_array)
        .ok_or("`clips` is a list of clip ids or names")?;
    let clips = list
        .iter()
        .map(|v| resolve::clip(p, v))
        .collect::<Result<Vec<Id>, _>>()?;
    let mut plan = Plan::new(ctx);
    plan.push(Command::JoinClips { clips })?;
    plan.commit(ctx)?;
    // The earliest clip is the one that remains.
    let p = ctx.session.project();
    let kept = list
        .iter()
        .filter_map(|v| resolve::clip(p, v).ok())
        .next()
        .ok_or("the joined clip is gone")?;
    let c = p.clip(kept).unwrap();
    let bpb = beats_per_bar(p.time_signature);
    let out = json!({ "clip": kept, "start": format_position(c.start, bpb), "length": c.length });
    Ok(reply(ctx, out))
}

fn insert_time(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let bpb = beats_per_bar(ctx.session.project().time_signature);
    let at = required(position_arg(a, "at", bpb)?, "at")?;
    let length = required(length_arg(a, "length", bpb)?, "length")?;
    let mut plan = Plan::new(ctx);
    plan.push(Command::InsertTime { at, length })?;
    plan.commit(ctx)?;
    Ok(reply(
        ctx,
        json!({ "at": format_position(at, bpb), "length": length }),
    ))
}

fn span(ctx: &Ctx, a: &Value) -> Result<(f64, f64, f64), String> {
    let bpb = beats_per_bar(ctx.session.project().time_signature);
    let start = required(position_arg(a, "start", bpb)?, "start")?;
    let end = required(position_arg(a, "end", bpb)?, "end")?;
    if end <= start {
        return Err("`end` must come after `start`".into());
    }
    Ok((start, end, bpb))
}

fn remove_time(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (start, end, bpb) = span(ctx, a)?;
    let mut plan = Plan::new(ctx);
    plan.push(Command::RemoveTime { start, end })?;
    plan.commit(ctx)?;
    let out = json!({ "removed": end - start, "from": format_position(start, bpb) });
    Ok(reply(ctx, out))
}

fn duplicate_time(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (start, end, bpb) = span(ctx, a)?;
    let times = crate::args::opt_u64(a, "times")?.unwrap_or(1);
    if !(1..=64).contains(&times) {
        return Err("`times` must be 1..64".into());
    }
    let d = end - start;
    let mut plan = Plan::new(ctx);
    let mut created = Vec::new();
    for i in 0..times {
        // Each copy repeats the original stretch, which the previous copy left in place.
        let at = start + i as f64 * d;
        let out = plan.push(Command::DuplicateTime {
            start: at,
            end: at + d,
        })?;
        created.extend(out.created);
    }
    plan.commit(ctx)?;
    let out = json!({ "created": created, "end": format_position(end + times as f64 * d, bpb) });
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    fn studio_with_clip() -> (Studio, u64) {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "synth.basic" }),
        );
        let v = s.ok(
            "add_clip",
            json!({ "track": "Keys", "start": 0, "length": 8, "notes": "C4:2 D4:2 E4:2 F4:2" }),
        );
        (s, v["clip"].as_u64().unwrap())
    }

    #[test]
    fn split_then_join_round_trips_the_notes() {
        let (mut s, clip) = studio_with_clip();
        let v = s.ok("split_clip", json!({ "clip": clip, "at": "2.1" }));
        let right = v["right"].as_u64().unwrap();
        assert_eq!(s.project().clips.len(), 2);
        assert_eq!(s.project().clip(right).unwrap().start, 4.0);
        s.ok("join_clips", json!({ "clips": [clip, right] }));
        let p = s.project();
        assert_eq!(p.clips.len(), 1);
        assert_eq!(p.clips[0].length, 8.0);
        assert!(s
            .call("split_clip", json!({ "clip": clip, "at": 9 }))
            .unwrap_err()
            .contains("inside"));
    }

    #[test]
    fn time_edits_move_the_song() {
        let (mut s, clip) = studio_with_clip();
        s.ok("insert_time", json!({ "at": 0, "length": "1 bar" }));
        assert_eq!(s.project().clip(clip).unwrap().start, 4.0);
        s.ok(
            "duplicate_time",
            json!({ "start": 4, "end": 12, "times": 2 }),
        );
        assert_eq!(s.project().length_beats(), 28.0);
        s.ok("remove_time", json!({ "start": 0, "end": "2.1" }));
        assert_eq!(s.project().length_beats(), 24.0);
        assert!(s
            .call("remove_time", json!({ "start": 4, "end": 4 }))
            .unwrap_err()
            .contains("after"));
    }

    #[test]
    fn sections_move_and_repeat_by_name() {
        let (mut s, _) = studio_with_clip();
        s.ok(
            "set_sections",
            json!({ "sections": [{ "name": "Verse", "bar": 1 }, { "name": "Chorus", "bar": 2 }] }),
        );
        let v = s.ok(
            "move_section",
            json!({ "section": "chorus", "before": "Verse" }),
        );
        let names: Vec<&str> = v["sections"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["Chorus", "Verse"]);
        let v = s.ok(
            "duplicate_section",
            json!({ "section": "Chorus", "times": 2 }),
        );
        assert_eq!(v["sections"].as_array().unwrap().len(), 4);
        assert_eq!(s.project().length_beats(), 16.0);
        let e = s.call("move_section", json!({ "section": "Bridge", "to": 0 }));
        assert!(e.unwrap_err().contains("Chorus"));
    }
}
