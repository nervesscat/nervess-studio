//! Linked clips: copies of a pattern that share their notes, so one edit changes every copy
//! ("make the bass line in every chorus a fifth higher"), and making one copy unique again.

use crate::notation::{beats_per_bar, format_position, position_arg};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{links, Command, Id, Project};

const MAX_COPIES: u64 = 256;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "link_clips",
            description: "Link clips into one pattern, in one undoable step: they all take the first clip's notes (or audio settings), and from then on an edit to any of them (notes, transpose, quantize, humanize, audio gain and fades) is an edit to all; each keeps its own place, length and name. `clips` is a list of ids or names (two or more, all MIDI or all audio), or give `clip` as a name with `all_named: true` to link every clip of that name (the copies duplicate_clip and repeat make). A clip already linked brings its whole group. Cutting a linked clip (split, trimming its start, a time edit across it) makes the parts unique. Answers the link group's clips.",
            input_schema: || json!({ "type": "object", "properties": {
                "clips": { "type": "array", "items": { "type": ["integer", "string"] }, "minItems": 2 },
                "clip": { "type": ["integer", "string"], "description": "With all_named: a clip name" },
                "all_named": { "type": "boolean" },
            } }),
            call: link_clips,
        },
        Tool {
            name: "duplicate_linked",
            description: "Make `times` linked copies (default 1, at most 256) of a clip (id or name), end to end from `start` (beats or \"bar.beat\"; default right after the clip), in one undoable step. The copies and the original share their notes: edit one and they all change. Answers the copies and where the last one ends.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"] },
                "times": { "type": "integer", "minimum": 1, "maximum": 256 },
                "start": { "type": ["number", "string"] },
            }, "required": ["clip"] }),
            call: duplicate_linked,
        },
        Tool {
            name: "make_clip_unique",
            description: "Take a linked clip (id) out of its pattern: it keeps the notes it has, and edits to it no longer reach the other copies (nor theirs it). One undoable step. Answers the clips still linked to the ones it left.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"] },
            }, "required": ["clip"] }),
            call: make_clip_unique,
        },
    ]
}

/// The clips linked with `clip`, itself included, in song order.
fn group(p: &Project, clip: Id) -> Vec<Value> {
    let mut ids = links::siblings(p, clip);
    if !ids.is_empty() {
        ids.push(clip);
    }
    let bpb = beats_per_bar(p.time_signature);
    let mut clips: Vec<_> = ids.iter().filter_map(|id| p.clip(*id)).collect();
    clips.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.track.cmp(&b.track)));
    clips
        .iter()
        .map(|c| json!({ "id": c.id, "track": c.track, "name": c.name, "start": format_position(c.start, bpb) }))
        .collect()
}

fn link_clips(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let ids: Vec<Id> = match a.get("clips").filter(|v| !v.is_null()) {
        Some(list) => list
            .as_array()
            .ok_or("`clips` is a list of clip ids or names")?
            .iter()
            .map(|v| resolve::clip(p, v))
            .collect::<Result<_, _>>()?,
        None => match (
            a.get("clip").and_then(Value::as_str),
            args::opt_bool(a, "all_named")?,
        ) {
            (Some(name), Some(true)) => p
                .clips
                .iter()
                .filter(|c| c.name.eq_ignore_ascii_case(name.trim()))
                .map(|c| c.id)
                .collect(),
            _ => {
                return Err(
                    "give `clips` (two or more), or `clip` as a name with `all_named: true`".into(),
                )
            }
        },
    };
    if ids.len() < 2 {
        return Err("linking takes two clips or more".into());
    }
    let mut plan = Plan::new(ctx);
    plan.push(Command::LinkClips { clips: ids.clone() })?;
    plan.commit(ctx)?;
    let out = json!({ "linked": group(ctx.session.project(), ids[0]) });
    Ok(reply(ctx, out))
}

fn duplicate_linked(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let bpb = beats_per_bar(p.time_signature);
    let clip = resolve::clip_arg(p, a, "clip")?;
    let c = p.clip(clip).unwrap();
    let times = args::opt_u64(a, "times")?.unwrap_or(1);
    if !(1..=MAX_COPIES).contains(&times) {
        return Err(format!("`times` must be 1..{MAX_COPIES}"));
    }
    let first = position_arg(a, "start", bpb)?.unwrap_or(c.start + c.length);
    let length = c.length;
    let mut plan = Plan::new(ctx);
    let mut ids = vec![clip];
    for i in 0..times {
        ids.push(plan.create(Command::DuplicateClip {
            clip,
            start: Some(first + i as f64 * length),
            track: None,
        })?);
    }
    plan.push(Command::LinkClips { clips: ids.clone() })?;
    plan.commit(ctx)?;
    let end = format_position(first + times as f64 * length, bpb);
    Ok(reply(ctx, json!({ "clips": &ids[1..], "end": end })))
}

fn make_clip_unique(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let clip = resolve::clip_arg(p, a, "clip")?;
    let left = links::siblings(p, clip);
    let mut plan = Plan::new(ctx);
    plan.push(Command::MakeClipUnique { clip })?;
    plan.commit(ctx)?;
    let p = ctx.session.project();
    let still = left.first().map(|id| group(p, *id)).unwrap_or_default();
    Ok(reply(ctx, json!({ "clip": clip, "still_linked": still })))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::ClipContent;

    fn pitches(s: &Studio, clip: u64) -> Vec<u8> {
        match &s.project().clip(clip).unwrap().content {
            ClipContent::Midi { notes } => notes.iter().map(|n| n.pitch).collect(),
            _ => panic!("expected MIDI"),
        }
    }

    #[test]
    fn linked_copies_follow_an_edit_and_a_unique_one_does_not() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "synth.basic" }),
        );
        let v = s.ok(
            "add_clip",
            json!({ "track": "Bass", "start": 0, "length": 4, "notes": "C2:2 G2:2" }),
        );
        let a = v["clip"].as_u64().unwrap();
        let v = s.ok("duplicate_linked", json!({ "clip": a, "times": 3 }));
        let copies: Vec<u64> = v["clips"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_u64().unwrap())
            .collect();
        assert_eq!(copies.len(), 3);
        assert_eq!(v["end"], "5.1");
        let v = s.ok("make_clip_unique", json!({ "clip": copies[2] }));
        assert_eq!(v["still_linked"].as_array().unwrap().len(), 3);
        // An edit through a copy reaches the original and the other copy, not the unique one.
        s.ok(
            "transform_notes",
            json!({ "clip": copies[0], "transpose": 7 }),
        );
        assert_eq!(pitches(&s, a), vec![43, 50]);
        assert_eq!(pitches(&s, copies[1]), vec![43, 50]);
        assert_eq!(pitches(&s, copies[2]), vec![36, 43]);
        let err = s.call("link_clips", json!({ "clips": [a] })).unwrap_err();
        assert!(err.contains("two"), "{err}");
        let v = s.ok("link_clips", json!({ "clips": [copies[2], a] }));
        assert_eq!(v["linked"].as_array().unwrap().len(), 4);
        assert_eq!(pitches(&s, a), vec![36, 43], "the first clip's notes win");
        // Every copy shares the name; an edit by name moves the pattern once, not once a copy.
        let name = s.project().clip(a).unwrap().name.clone();
        s.ok(
            "transform_notes",
            json!({ "clip": name, "all_named": true, "transpose": 1 }),
        );
        assert_eq!(pitches(&s, copies[1]), vec![37, 44]);
    }
}
