//! Comping as agents see it: build one performance from the best parts of a clip's takes.

use crate::plan::reply;
use crate::{resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Clip, ClipContent, Command, CompSegment, Id, Project};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "comp_takes",
            description: "Comp a clip's recorded takes into one performance, as one undo step. `segments`: [{take, start, end}] where `take` is a take id, its name (\"Take 2\") or 1-based number, and start/end are beats from the clip's start (they must not overlap). A MIDI clip gets a \"Comp\" take that plays (comping again rewrites it); an audio clip is cut into one clip per segment, each keeping every take. See the takes with get_live_setup.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"] },
                "segments": { "type": "array", "items": { "type": "object", "properties": {
                    "take": { "type": ["integer", "string"] },
                    "start": { "type": "number" },
                    "end": { "type": "number" },
                }, "required": ["take", "start", "end"] } },
            }, "required": ["clip", "segments"] }),
            call: comp_takes,
        },
        Tool {
            name: "flatten_takes",
            description: "Commit what a clip plays (a chosen take or a comp) and drop all its takes, as one undo step.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"] },
            }, "required": ["clip"] }),
            call: flatten_takes,
        },
        Tool {
            name: "rename_take",
            description: "Rename one of a clip's takes (`take`: id, name or 1-based number), e.g. \"Keeper\".",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"] },
                "take": { "type": ["integer", "string"] },
                "name": { "type": "string" },
            }, "required": ["clip", "take", "name"] }),
            call: rename_take,
        },
    ]
}

/// A take by id, name or 1-based number.
fn take_of(clip: &Clip, v: &Value) -> Result<Id, String> {
    clip.takes
        .iter()
        .find(|t| v.as_u64() == Some(t.id))
        .or_else(|| {
            v.as_str()
                .and_then(|s| clip.takes.iter().find(|t| t.name.eq_ignore_ascii_case(s)))
        })
        .or_else(|| {
            v.as_u64()
                .filter(|n| *n >= 1)
                .and_then(|n| clip.takes.get(n as usize - 1))
        })
        .map(|t| t.id)
        .ok_or_else(|| {
            let names: Vec<_> = clip.takes.iter().map(|t| t.name.as_str()).collect();
            format!("no take {v}; takes: {}", names.join(", "))
        })
}

fn summary(p: &Project, c: &Clip) -> Value {
    json!({
        "clip": c.id,
        "start": c.start,
        "length": c.length,
        "active_take": c.active_take,
        "notes": match &c.content { ClipContent::Midi { notes } => Some(notes.len()), _ => None },
        "comp": c.takes.iter().find(|t| !t.comp.is_empty()).map(|t| t.comp.iter().map(|s| json!({
            "take": c.takes.iter().find(|x| x.id == s.take).map(|x| x.name.clone()),
            "start": s.start,
            "end": s.end,
        })).collect::<Vec<_>>()),
        "track": p.track(c.track).map(|t| t.name.clone()),
    })
}

fn flatten_takes(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let clip = resolve::clip_arg(ctx.session.project(), a, "clip")?;
    crate::plan::run(ctx, vec![Command::FlattenTakes { clip }])?;
    let p = ctx.session.project();
    let c = p.clip(clip).ok_or("no such clip")?;
    Ok(reply(ctx, json!({ "clips": [summary(p, c)] })))
}

fn rename_take(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let clip_id = resolve::clip_arg(p, a, "clip")?;
    let clip = p.clip(clip_id).ok_or("no such clip")?;
    let take = take_of(clip, a.get("take").ok_or("missing argument `take`")?)?;
    let name = crate::args::str(a, "name")?.to_string();
    crate::plan::run(
        ctx,
        vec![Command::RenameTake {
            clip: clip_id,
            take,
            name,
        }],
    )?;
    let c = ctx.session.project().clip(clip_id);
    Ok(reply(
        ctx,
        json!({ "takes": c.map(|c| c.takes.iter().map(|t| json!({ "id": t.id, "name": t.name })).collect::<Vec<_>>()) }),
    ))
}

fn comp_takes(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let clip_id = resolve::clip_arg(p, a, "clip")?;
    let clip = p.clip(clip_id).ok_or("no such clip")?;
    if clip.takes.is_empty() {
        return Err(format!("clip {:?} has no takes", clip.name));
    }
    let raw = a
        .get("segments")
        .and_then(Value::as_array)
        .ok_or("missing argument `segments` (array of {take, start, end})")?;
    let mut segments = Vec::with_capacity(raw.len());
    for s in raw {
        let num = |k: &str| {
            s.get(k)
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("each segment needs a number `{k}`"))
        };
        segments.push(CompSegment {
            take: take_of(clip, s.get("take").ok_or("each segment needs a `take`")?)?,
            start: num("start")?,
            end: num("end")?,
        });
    }
    let out = crate::plan::run(
        ctx,
        vec![Command::CompTakes {
            clip: clip_id,
            segments,
        }],
    )?;
    let p = ctx.session.project();
    let clips: Vec<Value> = match p.clip(clip_id) {
        Some(c) => vec![summary(p, c)],
        None => out
            .iter()
            .flat_map(|o| o.created.iter())
            .filter_map(|id| p.clip(*id))
            .map(|c| summary(p, c))
            .collect(),
    };
    Ok(reply(ctx, json!({ "clips": clips })))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::{Actor, Command, NoteSpec, RecordMode, Source};

    #[test]
    fn comp_takes_picks_parts_by_take_name_and_number() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic" }),
        );
        let t = s.project().tracks[0].id;
        let n = |pitch, start| NoteSpec {
            pitch,
            start,
            length: 0.5,
            velocity: 0.8,
        };
        s.session
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::RecordMidi {
                    track: t,
                    start: 0.0,
                    length: 4.0,
                    mode: RecordMode::Overdub,
                    takes: vec![vec![n(60, 0.0), n(62, 2.0)], vec![n(72, 0.0), n(74, 2.0)]],
                },
            )
            .unwrap();
        let clip = s.project().clips[0].id;
        let out = s.ok(
            "comp_takes",
            json!({ "clip": clip, "segments": [
                { "take": "take 2", "start": 0, "end": 2 },
                { "take": 1, "start": 2, "end": 4 },
            ] }),
        );
        assert_eq!(out["clips"][0]["notes"], 2);
        assert_eq!(out["clips"][0]["comp"][0]["take"], "Take 2");
        assert!(s
            .call(
                "comp_takes",
                json!({ "clip": clip, "segments": [{ "take": "Take 9", "start": 0, "end": 1 }] })
            )
            .unwrap_err()
            .contains("takes:"));
        let out = s.ok(
            "rename_take",
            json!({ "clip": clip, "take": 1, "name": "Keeper" }),
        );
        assert_eq!(out["takes"][0]["name"], "Keeper");
        s.ok("flatten_takes", json!({ "clip": clip }));
        assert!(s.project().clips[0].takes.is_empty());
    }
}
