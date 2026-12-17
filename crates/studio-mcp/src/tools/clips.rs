//! Clips: add patterns (with notes in compact text or step grids), move, resize, rename,
//! duplicate, repeat, remove, list.

use crate::notation::{
    self, beats_per_bar, format_notes, format_position, length_arg, position_arg, round_up_to_bar,
    specs,
};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{ClipContent, Command, Id, Project};

/// Most copies `repeat` and `duplicate_clip` make in one call.
const MAX_COPIES: u64 = 256;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "add_clip",
            description: concat!("Add a clip to a track (id or name) in one undoable step. MIDI notes come from `notes`: text like \"C4:1 E4:0.5 [C4 E4 G4]:2 r:1 G4:1/8*4@0.6\" (pitch:length; ", notation::lengths_doc!(), "; sticky lengths, [chord], r rest, - tie, @velocity (0..1 or MIDI 1..127), *repeat, beat= absolute position) or an array of {pitch, start, length, velocity} (velocity 0..1 or MIDI 1..127); or from `grid`: step rows like {\"kick\": \"x...x...x...x...\", \"hat\": \"..x...x...x...x.\"} (x hit, X accent, o ghost, . rest, - hold; one 16th per step unless `step`). `start` is beats or \"bar.beat\" (default: after the track's last clip); `length` defaults to the notes rounded up to whole bars; `repeat` places that many copies back to back. On an audio track give `source` (a WAV path) and `length` instead."),
            input_schema: clip_schema,
            call: add_clip,
        },
        Tool {
            name: "edit_clip",
            description: "Move (start, track), resize (length) or rename a clip (by id or name), in one undoable step. start is beats or \"bar.beat\"; length is beats or \"2 bars\".",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"], "description": "Clip id or name" },
                "start": { "type": ["number", "string"] },
                "track": { "type": ["integer", "string"], "description": "Move to this track" },
                "length": { "type": ["number", "string"] },
                "name": { "type": "string" },
            }, "required": ["clip"] }),
            call: edit_clip,
        },
        Tool {
            name: "duplicate_clip",
            description: "Copy a clip `times` times (default 1), back to back after it, or from `start` (beats or \"bar.beat\"). Returns the new clip ids. One undoable step.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"], "description": "Clip id or name" },
                "times": { "type": "integer", "minimum": 1 },
                "start": { "type": ["number", "string"], "description": "Where the first copy goes" },
            }, "required": ["clip"] }),
            call: duplicate_clip,
        },
        Tool {
            name: "remove_clips",
            description: "Remove clips by id or name (`clips`: a list), or every clip of a `track`. One undoable step.",
            input_schema: || json!({ "type": "object", "properties": {
                "clips": { "type": "array", "items": { "type": ["integer", "string"] } },
                "track": { "type": ["integer", "string"], "description": "Remove all of this track's clips" },
            } }),
            call: remove_clips,
        },
        Tool {
            name: "list_clips",
            description: "Clips in time order (all, or one track's): id, track, name, start (beats and \"bar.beat\"), length, note count; with `notes: true` also each clip's notes as compact text.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"] },
                "notes": { "type": "boolean" },
            } }),
            call: list_clips,
        },
    ]
}

/// The arguments of [`add_to_plan`], shared with `create_track`.
pub fn clip_schema() -> Value {
    json!({ "type": "object", "properties": {
        "track": { "type": ["integer", "string"], "description": "Track id or name" },
        "start": { "type": ["number", "string"], "description": "Beats, or \"bar.beat\" like \"5.1\" (1-based); default after the track's last clip" },
        "length": { "type": ["number", "string"], "description": "Beats, a note value (1/1 = 4 beats) or \"2 bars\"; default the notes rounded up to whole bars" },
        "name": { "type": "string" },
        "notes": { "type": ["string", "array"], "description": concat!("Note text like \"C4:1 E4:0.5 [C4 E4 G4]:2\" (pitch:length), or [{pitch, start, length, velocity}] (starts relative to the clip; velocity 0..1 or MIDI 1..127, above 1 divided by 127); ", notation::lengths_doc!()) },
        "grid": { "type": ["object", "string"], "description": "Step rows {\"kick\": \"x...x...\", \"C2\": \"x.x.\"}, or one row string with `pitch`" },
        "pitch": { "type": ["integer", "string"], "description": "Pitch of a single `grid` row" },
        "step": { "type": ["number", "string"], "description": "Grid step length: beats or a note value; default 1/16 (0.25 beats)" },
        "repeat": { "type": "integer", "minimum": 1, "description": "Copies back to back, including the first; default 1" },
        "source": { "type": "string", "description": "Audio clips only: WAV path" },
    }, "required": ["track"] })
}

/// Whether `a` asks for a clip (notes, a grid or an audio source).
pub fn has_content(a: &Value) -> bool {
    ["notes", "grid", "source"].iter().any(|k| args::has(a, k))
}

/// Where the next clip on a track goes: after its last clip.
fn next_start(p: &Project, track: Id) -> f64 {
    resolve::clips_of(p, track)
        .iter()
        .map(|c| c.start + c.length)
        .fold(0.0, f64::max)
}

/// Adds a clip (and its notes and copies) to a plan, from [`clip_schema`] arguments.
pub fn add_to_plan(plan: &mut Plan, track: Id, a: &Value) -> Result<Value, String> {
    let p = plan.project();
    let bpb = beats_per_bar(p.time_signature);
    let parsed = notation::notes_arg(a, bpb)?;
    let start = position_arg(a, "start", bpb)?.unwrap_or_else(|| next_start(p, track));
    let given = length_arg(a, "length", bpb)?;
    let name = args::opt_str(a, "name")?.map(String::from);
    let repeat = args::opt_u64(a, "repeat")?.unwrap_or(1);
    if !(1..=MAX_COPIES).contains(&repeat) {
        return Err(format!("`repeat` must be 1..{MAX_COPIES}"));
    }
    let mut out = json!({});
    let (clip, length) = if let Some(source) = args::opt_str(a, "source")? {
        let length = given.ok_or("an audio clip needs `length`")?;
        let clip = plan.create(Command::AddAudioClip {
            track,
            start,
            length,
            source: source.to_string(),
            name,
        })?;
        (clip, length)
    } else {
        let end = parsed.as_ref().map_or(0.0, |p| p.end);
        let length = given.unwrap_or_else(|| round_up_to_bar(end, bpb));
        let clip = plan.create(Command::AddMidiClip {
            track,
            start,
            length,
            name,
        })?;
        if let Some(parsed) = parsed.filter(|p| !p.notes.is_empty()) {
            let last = parsed
                .notes
                .iter()
                .map(|n| n.start + n.length)
                .fold(0.0, f64::max);
            if last > length + 1e-9 {
                out["warning"] = json!(format!(
                    "notes run to beat {} but the clip is {} beats long; the rest is not played",
                    notation::num(last),
                    notation::num(length)
                ));
            }
            out["notes"] = json!(parsed.notes.len());
            plan.push(Command::AddNotes {
                clip,
                notes: parsed.notes,
            })?;
        }
        (clip, length)
    };
    let mut ids = vec![clip];
    for i in 1..repeat {
        ids.push(plan.create(Command::DuplicateClip {
            clip,
            start: Some(start + i as f64 * length),
            track: None,
        })?);
    }
    out["clip"] = json!(clip);
    out["start"] = json!(format_position(start, bpb));
    out["length"] = json!(length);
    if repeat > 1 {
        out["copies"] = json!(ids);
        out["end"] = json!(format_position(start + repeat as f64 * length, bpb));
    }
    Ok(out)
}

fn add_clip(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let track = resolve::track_arg(ctx.session.project(), a, "track")?;
    let mut plan = Plan::new(ctx);
    let out = add_to_plan(&mut plan, track, a)?;
    plan.commit(ctx)?;
    Ok(reply(ctx, out))
}

fn edit_clip(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let bpb = beats_per_bar(p.time_signature);
    let clip = resolve::clip_arg(p, a, "clip")?;
    let current = p.clip(clip).unwrap().start;
    let start = position_arg(a, "start", bpb)?;
    let track = match a.get("track") {
        None | Some(Value::Null) => None,
        Some(v) => Some(resolve::track(p, v)?),
    };
    let mut plan = Plan::new(ctx);
    if start.is_some() || track.is_some() {
        plan.push(Command::MoveClip {
            clip,
            start: start.unwrap_or(current),
            track,
        })?;
    }
    if let Some(length) = length_arg(a, "length", bpb)? {
        plan.push(Command::ResizeClip { clip, length })?;
    }
    if let Some(name) = args::opt_str(a, "name")? {
        plan.push(Command::RenameClip {
            clip,
            name: name.to_string(),
        })?;
    }
    if plan.is_empty() {
        return Err("nothing to change: give start, track, length or name".into());
    }
    plan.commit(ctx)?;
    let c = ctx.session.project().clip(clip).unwrap();
    let out = json!({ "clip": clip, "track": c.track, "start": format_position(c.start, bpb), "length": c.length, "name": c.name });
    Ok(reply(ctx, out))
}

fn duplicate_clip(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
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
    let mut ids = Vec::new();
    for i in 0..times {
        ids.push(plan.create(Command::DuplicateClip {
            clip,
            start: Some(first + i as f64 * length),
            track: None,
        })?);
    }
    plan.commit(ctx)?;
    let end = format_position(first + times as f64 * length, bpb);
    Ok(reply(ctx, json!({ "clips": ids, "end": end })))
}

fn remove_clips(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let mut ids: Vec<Id> = Vec::new();
    if let Some(list) = a.get("clips").filter(|v| !v.is_null()) {
        let list = list
            .as_array()
            .ok_or("`clips` is a list of clip ids or names")?;
        for v in list {
            ids.push(resolve::clip(p, v)?);
        }
    }
    if let Some(t) = a.get("track").filter(|v| !v.is_null()) {
        let t = resolve::track(p, t)?;
        ids.extend(resolve::clips_of(p, t).iter().map(|c| c.id));
    }
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Err("no clips to remove: give `clips` or a `track` that has clips".into());
    }
    let mut plan = Plan::new(ctx);
    for &clip in &ids {
        plan.push(Command::RemoveClip { clip })?;
    }
    plan.commit(ctx)?;
    Ok(reply(ctx, json!({ "removed": ids })))
}

fn list_clips(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let bpb = beats_per_bar(p.time_signature);
    let with_notes = args::bool_or(a, "notes", false)?;
    let only = match a.get("track") {
        None | Some(Value::Null) => None,
        Some(v) => Some(resolve::track(p, v)?),
    };
    let mut clips: Vec<_> = p
        .clips
        .iter()
        .filter(|c| only.is_none_or(|t| c.track == t))
        .collect();
    clips.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.track.cmp(&b.track)));
    let list: Vec<Value> = clips
        .iter()
        .map(|c| {
            let track = p.track(c.track).map(|t| t.name.as_str()).unwrap_or("");
            let mut v = json!({
                "id": c.id,
                "track": c.track,
                "track_name": track,
                "name": c.name,
                "start": c.start,
                "at": format_position(c.start, bpb),
                "length": c.length,
            });
            match &c.content {
                ClipContent::Midi { notes } => {
                    v["notes"] = json!(notes.len());
                    if with_notes {
                        v["text"] = json!(format_notes(&specs(notes)));
                    }
                }
                ClipContent::Audio {
                    source,
                    gain_db,
                    warp,
                    ..
                } => {
                    v["source"] = json!(source);
                    v["gain_db"] = json!(gain_db);
                    if let Some(w) = super::warp::brief(warp) {
                        v["warp"] = w;
                    }
                }
            }
            v
        })
        .collect();
    Ok(json!({ "clips": list, "revision": ctx.session.revision() }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::ClipContent;

    #[test]
    fn grid_clip_repeats_and_lists() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Drums", "instrument": "synth.basic" }),
        );
        let v = s.ok(
            "add_clip",
            json!({ "track": "Drums", "start": "2.1", "repeat": 3,
                    "grid": { "kick": "x...x...x...x...", "hat": "..x...x...x...x." } }),
        );
        assert_eq!(v["copies"].as_array().unwrap().len(), 3);
        assert_eq!(v["end"], "5.1");
        let clips = &s.project().clips;
        assert_eq!(clips.len(), 3);
        assert_eq!(clips[0].start, 4.0);
        assert_eq!(clips[2].start, 12.0);
        let ClipContent::Midi { notes } = &clips[1].content else {
            panic!()
        };
        assert_eq!(notes.len(), 8);
        let next = s.ok("add_clip", json!({ "track": "Drums", "notes": "C4" }));
        assert_eq!(next["start"], "5.1", "goes after the last clip");
        let list = s.ok("list_clips", json!({ "track": "drums", "notes": true }));
        assert_eq!(list["clips"][3]["text"], "C4");
        s.ok("undo", json!({}));
        s.ok("undo", json!({}));
        assert!(s.project().clips.is_empty());
    }

    #[test]
    fn clip_notes_take_unit_and_midi_velocities() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic" }),
        );
        let text = s.ok(
            "add_clip",
            json!({ "track": "Lead", "notes": "C4:1@100 D4:1@0.5" }),
        );
        let a = text["clip"].as_u64().unwrap();
        let notes_a = |s: &Studio, id: u64| match &s.project().clip(id).unwrap().content {
            ClipContent::Midi { notes } => notes.clone(),
            _ => panic!(),
        };
        let n = notes_a(&s, a);
        assert!((n[0].velocity as f64 - 100.0 / 127.0).abs() < 1e-6, "{n:?}");
        assert!((n[1].velocity as f64 - 0.5).abs() < 1e-6, "{n:?}");
        let arr = s.ok(
            "add_clip",
            json!({ "track": "Lead", "notes": [
                { "pitch": "E4", "start": 0, "length": 1, "velocity": 100 },
                { "pitch": "F4", "start": 0, "length": 1, "velocity": 0.25 },
            ] }),
        );
        let b = arr["clip"].as_u64().unwrap();
        let n = notes_a(&s, b);
        assert!((n[0].velocity as f64 - 100.0 / 127.0).abs() < 1e-6, "{n:?}");
        assert!((n[1].velocity as f64 - 0.25).abs() < 1e-6, "{n:?}");
    }

    #[test]
    fn edit_duplicate_remove() {
        let mut s = Studio::new();
        let t = s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic", "notes": "[C4 E4 G4]:4", "clip_name": "Chords" }),
        );
        let clip = t["clip"]["clip"].as_u64().unwrap();
        s.ok(
            "edit_clip",
            json!({ "clip": "chords", "start": "3.1", "length": "2 bars" }),
        );
        let c = s.project().clip(clip).unwrap();
        assert_eq!((c.start, c.length), (8.0, 8.0));
        let d = s.ok("duplicate_clip", json!({ "clip": clip, "times": 2 }));
        assert_eq!(d["end"], "9.1");
        s.ok("remove_clips", json!({ "track": "Keys" }));
        assert!(s.project().clips.is_empty());
        assert!(s.call("edit_clip", json!({ "clip": 999 })).is_err());
    }
}
