//! Notes inside clips: read them as compact text, write, replace, remove and transform them.

use crate::notation::{
    self, beats_per_bar, format_notes, position_arg, round_up_to_bar, specs, Parsed,
};
use crate::plan::{reply, Plan};
use crate::{args, pitch, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{ClipContent, Command, Id, Note, NoteSpec, Project};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "get_notes",
            description: "A clip's notes (clip by id or name) as compact text (the same syntax add_clip takes, starts relative to the clip), with the clip's length; `ids: true` also lists each note with its id, name and velocity. `grid: true` also gives them as step-grid rows, the form add_notes/set_notes take as `grid`: {\"kick\": \"x...|x...\", \"C4\": \"x-..\"} (drum names on drum tracks, note names otherwise; `|` every bar; x/X/o or 1-9 for velocity, - holds), with `step` (default 1/16) and `off_grid`, how many notes start between steps (shown on the nearest).",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"] },
                "ids": { "type": "boolean" },
                "grid": { "type": "boolean", "description": "Also answer the notes as step-grid rows" },
                "step": { "type": ["number", "string"], "description": "Grid step: beats or a note value (1/16, 1/8t); default 1/16" },
            }, "required": ["clip"] }),
            call: get_notes,
        },
        Tool {
            name: "add_notes",
            description: concat!("Add notes to a MIDI clip, keeping the ones there. `notes` as text (\"C4:1 E4:0.5\", the syntax add_clip takes) or [{pitch, start, length, velocity}], or `grid` rows; `at` offsets them (beats or \"bar.beat\" inside the clip). Note ", notation::lengths_doc!(), ". The clip grows to whole bars if the notes run past its end (unless `grow: false`). Replies with `notes` (how many were written) and `count` (the clip's total)."),
            input_schema: || notes_schema(true),
            call: |ctx, a| write(ctx, a, false),
        },
        Tool {
            name: "set_notes",
            description: concat!("Replace every note of a MIDI clip with `notes` (text or array, as in add_notes) or `grid` rows, as one undoable step. Note ", notation::lengths_doc!(), ". The clip grows to whole bars if the notes run past its end (unless `grow: false`)."),
            input_schema: || notes_schema(false),
            call: |ctx, a| write(ctx, a, true),
        },
        Tool {
            name: "remove_notes",
            description: "Remove notes from a clip: by `ids`, or those matching `pitch` (name or number) and/or the range `from`..`to` (beats in the clip), or `all: true`.",
            input_schema: || {
                let mut s = filter_schema();
                s["properties"]["ids"] = json!({ "type": "array", "items": { "type": "integer" } });
                s["properties"]["all"] = json!({ "type": "boolean" });
                s
            },
            call: remove_notes,
        },
        Tool {
            name: "transform_notes",
            description: "Change a clip's notes in one undoable step, all of them or those matching the filter (pitch, pitch_min/pitch_max, from/to in beats): transpose (semitones), octave (+/- octaves), shift (beats, later/earlier), velocity (set: 0..1 or 1..127), velocity_scale (multiply), length (set: beats or a note value, 1/4 = 1 beat, 1/8 = 0.5, 1/16 = 0.25), length_scale (multiply), legato (each note lasts until the next start), reverse (mirror inside the clip). `all_named: true` edits every clip with that name (a pattern and its copies) in the same step.",
            input_schema: || {
                let mut s = filter_schema();
                let p = s["properties"].as_object_mut().unwrap();
                for (k, d) in [
                    ("transpose", "Semitones"),
                    ("octave", "Octaves"),
                    ("shift", "Beats, negative = earlier"),
                    ("velocity", "Set velocity: 0..1 or 1..127 (MIDI)"),
                    ("velocity_scale", "Multiply velocity"),
                    ("length_scale", "Multiply length"),
                ] {
                    p.insert(k.into(), json!({ "type": "number", "description": d }));
                }
                p.insert("length".into(), json!({ "type": ["number", "string"], "description": concat!("Set length; ", notation::lengths_doc!()) }));
                p.insert("legato".into(), json!({ "type": "boolean" }));
                p.insert("reverse".into(), json!({ "type": "boolean" }));
                p.insert("all_named".into(), json!({ "type": "boolean", "description": "Every clip with this name: the copies `repeat` and `duplicate_clip` make share it" }));
                s
            },
            call: transform_notes,
        },
    ]
}

fn notes_schema(with_at: bool) -> Value {
    let mut s = json!({ "type": "object", "properties": {
        "clip": { "type": ["integer", "string"], "description": "Clip id or name" },
        "notes": { "type": ["string", "array"], "description": concat!("Text like \"C4:1 E4:0.5 [C4 E4 G4]:2\" (pitch:length) or [{pitch, start, length, velocity}], velocity 0..1 or MIDI 1..127 (above 1 divided by 127); ", notation::lengths_doc!()) },
        "grid": { "type": ["object", "string"], "description": "Step rows {\"kick\": \"x...x...\"}, or one row string with `pitch`" },
        "pitch": { "type": ["integer", "string"] },
        "step": { "type": ["number", "string"], "description": "Grid step: beats or a note value; default 1/16 (0.25 beats)" },
        "grow": { "type": "boolean", "description": "Lengthen the clip to fit the notes; default true" },
    }, "required": ["clip"] });
    if with_at {
        s["properties"]["at"] =
            json!({ "type": ["number", "string"], "description": "Offset inside the clip" });
    }
    s
}

fn filter_schema() -> Value {
    json!({ "type": "object", "properties": {
        "clip": { "type": ["integer", "string"], "description": "Clip id or name" },
        "pitch": { "type": ["integer", "string"], "description": "Only this pitch" },
        "pitch_min": { "type": ["integer", "string"] },
        "pitch_max": { "type": ["integer", "string"] },
        "from": { "type": "number", "description": "Only notes starting at or after (beats in the clip)" },
        "to": { "type": "number", "description": "Only notes starting before" },
    }, "required": ["clip"] })
}

/// The notes of a MIDI clip.
pub fn midi_notes(p: &Project, clip: Id) -> Result<&[Note], String> {
    match &p
        .clip(clip)
        .ok_or_else(|| format!("no clip {clip}"))?
        .content
    {
        ClipContent::Midi { notes } => Ok(notes),
        ClipContent::Audio { .. } => Err(format!("clip {clip} is an audio clip, not MIDI")),
    }
}

/// Lengthens `clip` to whole bars when notes run to `end`; returns the new length.
pub fn grow(plan: &mut Plan, clip: Id, end: f64) -> Result<Option<f64>, String> {
    let p = plan.project();
    let length = p.clip(clip).map_or(0.0, |c| c.length);
    if end <= length + 1e-9 {
        return Ok(None);
    }
    let new = round_up_to_bar(end, beats_per_bar(p.time_signature));
    plan.push(Command::ResizeClip { clip, length: new })?;
    Ok(Some(new))
}

fn get_notes(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let clip = resolve::clip_arg(p, a, "clip")?;
    let notes = midi_notes(p, clip)?;
    let c = p.clip(clip).unwrap();
    let mut out = json!({
        "clip": clip,
        "name": c.name,
        "length": c.length,
        "count": notes.len(),
        "text": format_notes(&specs(notes)),
    });
    if args::bool_or(a, "grid", false)? {
        let bpb = beats_per_bar(p.time_signature);
        let step = notation::length_arg(a, "step", bpb)?.unwrap_or(0.25);
        if !(1.0 / 64.0..=4.0).contains(&step) {
            return Err(format!("`step` must be 1/64 to 4 beats, got {step}"));
        }
        if c.length / step > 4096.0 {
            return Err("that grid would be over 4096 steps; use a coarser `step`".into());
        }
        let drums = p.track(c.track).is_some_and(super::describe::is_drums);
        let (rows, off) = notation::format_grid(&specs(notes), c.length, step, bpb, drums);
        let grid: serde_json::Map<String, Value> =
            rows.into_iter().map(|(k, r)| (k, json!(r))).collect();
        out["grid"] = Value::Object(grid);
        out["step"] = json!(step);
        out["off_grid"] = json!(off);
    }
    if args::bool_or(a, "ids", false)? {
        let mut list: Vec<&Note> = notes.iter().collect();
        list.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
        out["notes"] = json!(list
            .iter()
            .map(|n| json!({ "id": n.id, "pitch": n.pitch, "name": pitch::name(n.pitch), "start": n.start, "length": n.length, "velocity": notation::f32_num(n.velocity) }))
            .collect::<Vec<_>>());
    }
    Ok(out)
}

fn write(ctx: &mut Ctx, a: &Value, replace: bool) -> Result<Value, String> {
    let p = ctx.session.project();
    let bpb = beats_per_bar(p.time_signature);
    let clip = resolve::clip_arg(p, a, "clip")?;
    midi_notes(p, clip)?;
    let Parsed { mut notes, .. } =
        notation::notes_arg(a, bpb)?.ok_or("give `notes` (text or array) or `grid`")?;
    if let Some(at) = position_arg(a, "at", bpb)? {
        for n in &mut notes {
            n.start += at;
        }
    }
    let end = notes.iter().map(|n| n.start + n.length).fold(0.0, f64::max);
    let count = notes.len();
    let mut plan = Plan::new(ctx);
    plan.push(if replace {
        Command::SetNotes { clip, notes }
    } else {
        Command::AddNotes { clip, notes }
    })?;
    // `notes` as in add_clip and the writers; `written` kept for older clients.
    let mut out = json!({ "clip": clip, "notes": count, "written": count });
    if args::bool_or(a, "grow", true)? {
        if let Some(len) = grow(&mut plan, clip, end)? {
            out["clip_length"] = json!(len);
        }
    }
    plan.commit(ctx)?;
    let total = midi_notes(ctx.session.project(), clip)?.len();
    out["count"] = json!(total);
    Ok(reply(ctx, out))
}

/// The note filter of [`filter_schema`].
struct Filter {
    pitch: Option<u8>,
    min: u8,
    max: u8,
    from: f64,
    to: f64,
}

impl Filter {
    fn from_args(a: &Value) -> Result<Self, String> {
        let p = |k: &str| -> Result<Option<u8>, String> {
            match a.get(k) {
                None | Some(Value::Null) => Ok(None),
                Some(v) => notation::pitch_value(v)
                    .map(Some)
                    .map_err(|e| format!("`{k}`: {e}")),
            }
        };
        Ok(Self {
            pitch: p("pitch")?,
            min: p("pitch_min")?.unwrap_or(0),
            max: p("pitch_max")?.unwrap_or(127),
            from: args::opt_f64(a, "from")?.unwrap_or(f64::NEG_INFINITY),
            to: args::opt_f64(a, "to")?.unwrap_or(f64::INFINITY),
        })
    }

    fn is_set(a: &Value) -> bool {
        ["pitch", "pitch_min", "pitch_max", "from", "to"]
            .iter()
            .any(|k| args::has(a, k))
    }

    fn matches(&self, n: &Note) -> bool {
        self.pitch.is_none_or(|p| n.pitch == p)
            && (self.min..=self.max).contains(&n.pitch)
            && n.start >= self.from - 1e-9
            && n.start < self.to - 1e-9
    }
}

fn remove_notes(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let clip = resolve::clip_arg(p, a, "clip")?;
    let notes = midi_notes(p, clip)?;
    let ids: Vec<Id> = if let Some(ids) = args::opt::<Vec<Id>>(a, "ids")? {
        ids
    } else if Filter::is_set(a) {
        let f = Filter::from_args(a)?;
        notes
            .iter()
            .filter(|n| f.matches(n))
            .map(|n| n.id)
            .collect()
    } else if args::bool_or(a, "all", false)? {
        notes.iter().map(|n| n.id).collect()
    } else {
        return Err("say which notes: `ids`, a filter (pitch, pitch_min, pitch_max, from, to) or `all: true`".into());
    };
    let removed = notes.iter().filter(|n| ids.contains(&n.id)).count();
    let mut plan = Plan::new(ctx);
    plan.push(Command::RemoveNotes { clip, notes: ids })?;
    plan.commit(ctx)?;
    let left = midi_notes(ctx.session.project(), clip)?.len();
    Ok(reply(
        ctx,
        json!({ "clip": clip, "removed": removed, "count": left }),
    ))
}

fn transform_notes(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let bpb = beats_per_bar(p.time_signature);
    let clips = resolve::clips_arg(p, a, "clip")?;
    let f = Filter::from_args(a)?;
    let semis = args::opt_i64(a, "transpose")?
        .unwrap_or(0)
        .saturating_add(args::opt_i64(a, "octave")?.unwrap_or(0).saturating_mul(12));
    let shift = args::opt_f64(a, "shift")?.unwrap_or(0.0);
    let velocity = args::opt_f64(a, "velocity")?
        .map(|v| crate::notation::velocity_value(v).map_err(|e| format!("`velocity`: {e}")))
        .transpose()?;
    let vscale = args::opt_f64(a, "velocity_scale")?;
    let length = notation::length_arg(a, "length", bpb)?;
    let lscale = args::opt_f64(a, "length_scale")?;
    if lscale.is_some_and(|s| s <= 0.0) {
        return Err("`length_scale` must be more than 0".into());
    }
    let legato = args::bool_or(a, "legato", false)?;
    let reverse = args::bool_or(a, "reverse", false)?;

    let mut edits = Vec::with_capacity(clips.len());
    let mut changed = 0;
    for &clip in &clips {
        let clip_len = p.clip(clip).unwrap().length;
        let notes = midi_notes(p, clip)?;

        let selected: Vec<bool> = notes.iter().map(|n| f.matches(n)).collect();
        let mut starts: Vec<f64> = notes
            .iter()
            .zip(&selected)
            .filter(|(_, s)| **s)
            .map(|(n, _)| n.start)
            .collect();
        starts.sort_by(f64::total_cmp);
        starts.dedup_by(|a, b| (*a - *b).abs() < 1e-9);

        let mut out: Vec<NoteSpec> = Vec::with_capacity(notes.len());
        for (n, sel) in notes.iter().zip(&selected) {
            let mut s = NoteSpec {
                pitch: n.pitch,
                start: n.start,
                length: n.length,
                velocity: n.velocity,
            };
            if *sel {
                changed += 1;
                let pitch = s.pitch as i64 + semis;
                if !(0..=127).contains(&pitch) {
                    return Err(format!(
                        "transposing {} by {semis} leaves the MIDI range",
                        pitch::name(n.pitch)
                    ));
                }
                s.pitch = pitch as u8;
                if legato {
                    if let Some(next) = starts.iter().find(|t| **t > n.start + 1e-9) {
                        s.length = next - n.start;
                    } else {
                        s.length = (clip_len - n.start).max(s.length.min(clip_len));
                    }
                }
                if let Some(l) = length {
                    s.length = l;
                }
                if let Some(k) = lscale {
                    s.length *= k;
                }
                if reverse {
                    s.start = (clip_len - (s.start + s.length)).max(0.0);
                }
                s.start += shift;
                if s.start < 0.0 {
                    return Err(format!(
                        "shifting by {shift} moves a note before the clip start"
                    ));
                }
                if let Some(v) = velocity {
                    s.velocity = v as f32;
                }
                if let Some(k) = vscale {
                    s.velocity = (s.velocity * k as f32).clamp(0.0, 1.0);
                }
            }
            out.push(s);
        }
        edits.push((clip, out));
    }
    if changed == 0 {
        return Err("no notes match the filter".into());
    }
    let mut plan = Plan::new(ctx);
    for (clip, notes) in edits {
        plan.push(Command::SetNotes { clip, notes })?;
    }
    plan.commit(ctx)?;
    let clip = clips[0];
    let text = format_notes(&specs(midi_notes(ctx.session.project(), clip)?));
    let mut v = json!({ "clip": clip, "changed": changed, "text": text });
    if clips.len() > 1 {
        v["clips"] = json!(clips);
    }
    Ok(reply(ctx, v))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::{ClipContent, Note};

    fn notes_of(s: &Studio, clip: u64) -> Vec<Note> {
        match &s.project().clip(clip).unwrap().content {
            ClipContent::Midi { notes } => notes.clone(),
            _ => panic!("not a MIDI clip"),
        }
    }

    fn clip(s: &mut Studio, notes: &str) -> u64 {
        let v = s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": notes }),
        );
        v["clip"]["clip"].as_u64().unwrap()
    }

    #[test]
    fn grids_read_back_and_write_again() {
        let mut s = Studio::new();
        let rows = json!({
            "kick": "x...X...x..o....|x.......x.......",
            "hat": "..x...x...3...x-|..x...x...x...x.",
        });
        let v = s.ok(
            "create_track",
            json!({ "name": "Drums", "instrument": "drums", "grid": rows }),
        );
        let drums = v["clip"]["clip"].as_u64().unwrap();
        let g = s.ok("get_notes", json!({ "clip": drums, "grid": true }));
        assert_eq!(g["grid"], rows, "{g}");
        assert_eq!(
            (g["step"].clone(), g["off_grid"].clone()),
            (json!(0.25), json!(0))
        );
        // The rows written back are the same notes.
        let before = s.ok("get_notes", json!({ "clip": drums }))["text"].clone();
        s.ok("set_notes", json!({ "clip": drums, "grid": g["grid"] }));
        assert_eq!(s.ok("get_notes", json!({ "clip": drums }))["text"], before);

        // A melodic track names rows by note; eighth steps; an off-grid note is counted.
        let lead = clip(&mut s, "C4:0.5 E4:1 0.75=G4:0.25");
        let g = s.ok(
            "get_notes",
            json!({ "clip": lead, "grid": true, "step": "1/8" }),
        );
        assert_eq!(g["grid"]["C4"], "x.......", "{g}");
        assert_eq!(g["grid"]["E4"], ".x-.....", "{g}");
        assert_eq!(g["off_grid"], 1, "{g}");
        assert!(s
            .call(
                "get_notes",
                json!({ "clip": lead, "grid": true, "step": 0 })
            )
            .is_err());
    }

    #[test]
    fn all_named_edits_a_pattern_and_its_copies_in_one_step() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C4 E4", "clip_name": "Riff" }),
        );
        s.ok("duplicate_clip", json!({ "clip": "Riff", "times": 2 }));
        let e = s
            .call("transform_notes", json!({ "clip": "Riff", "transpose": 2 }))
            .unwrap_err();
        assert!(
            e.contains("3 clips are named") && e.contains("all_named"),
            "{e}"
        );
        let v = s.ok(
            "transform_notes",
            json!({ "clip": "riff", "all_named": true, "transpose": 2 }),
        );
        assert_eq!(v["changed"], 6);
        let ids: Vec<u64> = v["clips"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_u64().unwrap())
            .collect();
        assert_eq!(ids.len(), 3);
        for c in &ids {
            assert_eq!(s.ok("get_notes", json!({ "clip": c }))["text"], "D4 F#4");
        }
        let v = s.ok(
            "humanize",
            json!({ "clip": "Riff", "all_named": true, "seed": 1 }),
        );
        assert_eq!(v["clips"].as_array().unwrap().len(), 3);
        s.ok("undo", json!({}));
        s.ok("undo", json!({}));
        for c in &ids {
            assert_eq!(s.ok("get_notes", json!({ "clip": c }))["text"], "C4 E4");
        }
    }

    #[test]
    fn write_read_and_grow() {
        let mut s = Studio::new();
        let c = clip(&mut s, "C4 D4 E4 F4");
        assert_eq!(
            s.ok("get_notes", json!({ "clip": c }))["text"],
            "C4 D4 E4 F4"
        );
        let v = s.ok("add_notes", json!({ "clip": c, "notes": "G4:2", "at": 4 }));
        assert_eq!(v["clip_length"], 8.0);
        assert_eq!(v["count"], 5);
        assert_eq!(v["notes"], 1, "how many were written, as add_clip says it");
        assert_eq!(v["written"], 1);
        s.ok(
            "set_notes",
            json!({ "clip": c, "notes": [{ "pitch": "A3", "start": 0, "length": "1/8" }] }),
        );
        let g = s.ok("get_notes", json!({ "clip": c, "ids": true }));
        assert_eq!(g["text"], "A3:0.5");
        assert_eq!(g["notes"][0]["name"], "A3");
        s.ok("remove_notes", json!({ "clip": c, "all": true }));
        assert_eq!(s.ok("get_notes", json!({ "clip": c }))["count"], 0);
        assert!(s.call("remove_notes", json!({ "clip": c })).is_err());
    }

    #[test]
    fn execute_note_velocities_accept_midi_and_unit_scales() {
        let mut s = Studio::new();
        let c = clip(&mut s, "C4:4");
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "add_notes", "clip": c, "notes": [
                { "pitch": 61, "start": 0.0, "length": 1.0, "velocity": 100 },
                { "pitch": 63, "start": 0.0, "length": 1.0, "velocity": 0.5 },
                { "pitch": 65, "start": 0.0, "length": 1.0, "velocity": 127 },
                { "pitch": 66, "start": 0.0, "length": 1.0, "velocity": 1 },
                { "pitch": 68, "start": 0.0, "length": 1.0, "velocity": 0 },
            ] }] }),
        );
        let notes = notes_of(&s, c);
        let vel =
            |notes: &[Note], pitch: u8| notes.iter().find(|n| n.pitch == pitch).unwrap().velocity;
        for (pitch, want) in [
            (61, 100.0 / 127.0),
            (63, 0.5),
            (65, 1.0),
            (66, 1.0),
            (68, 0.0),
        ] {
            let got = vel(&notes, pitch);
            assert!(
                (got as f64 - want).abs() < 1e-6,
                "pitch {pitch}: {got} != {want}"
            );
        }
        // update_note and set_notes take both scales too.
        let id = notes.iter().find(|n| n.pitch == 61).unwrap().id;
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "update_note", "clip": c, "note": id, "velocity": 64 }] }),
        );
        let notes = notes_of(&s, c);
        assert!((vel(&notes, 61) as f64 - 64.0 / 127.0).abs() < 1e-6);
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "set_notes", "clip": c, "notes": [
                { "pitch": 60, "start": 0.0, "length": 1.0, "velocity": 64 },
                { "pitch": 62, "start": 0.0, "length": 1.0, "velocity": 0.25 },
            ] }] }),
        );
        let notes = notes_of(&s, c);
        assert_eq!(notes.len(), 2);
        assert!((vel(&notes, 60) as f64 - 64.0 / 127.0).abs() < 1e-6);
        assert!((vel(&notes, 62) as f64 - 0.25).abs() < 1e-6);
        // record_midi's takes take both scales too.
        let track = s.project().tracks[0].id;
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "record_midi", "track": track, "start": 8.0, "length": 4.0,
                "takes": [[{ "pitch": 72, "start": 0.0, "length": 1.0, "velocity": 100 }]] }] }),
        );
        let rec = s
            .project()
            .clips
            .iter()
            .find(|x| x.start == 8.0)
            .expect("a recorded clip");
        let ClipContent::Midi { notes: recorded } = &rec.content else {
            panic!()
        };
        assert!(
            (recorded[0].velocity as f64 - 100.0 / 127.0).abs() < 1e-6,
            "{recorded:?}"
        );
    }

    #[test]
    fn execute_note_velocities_outside_both_scales_are_refused() {
        let mut s = Studio::new();
        let c = clip(&mut s, "C4:4");
        for bad in [json!(128), json!(-1), json!(127.5)] {
            let e = s
                .call(
                    "execute",
                    json!({ "commands": [{ "type": "add_notes", "clip": c, "notes": [
                        { "pitch": 60, "start": 0.0, "length": 1.0, "velocity": bad }
                    ] }] }),
                )
                .unwrap_err();
            assert!(e.contains("0..1 or 1..127"), "{bad}: {e}");
        }
        let id = notes_of(&s, c)[0].id;
        let e = s
            .call(
                "execute",
                json!({ "commands": [{ "type": "update_note", "clip": c, "note": id, "velocity": 128 }] }),
            )
            .unwrap_err();
        assert!(e.contains("0..1 or 1..127"), "{e}");
        let track = s.project().tracks[0].id;
        let e = s
            .call(
                "execute",
                json!({ "commands": [{ "type": "record_midi", "track": track, "start": 8.0, "length": 4.0,
                    "takes": [[{ "pitch": 60, "start": 0.0, "length": 1.0, "velocity": -1 }]] }] }),
            )
            .unwrap_err();
        assert!(e.contains("0..1 or 1..127"), "{e}");
        // A value that is not a number is left to serde, which says what it wanted.
        let e = s
            .call(
                "execute",
                json!({ "commands": [{ "type": "add_notes", "clip": c, "notes": [
                    { "pitch": 60, "start": 0.0, "length": 1.0, "velocity": "loud" }
                ] }] }),
            )
            .unwrap_err();
        assert!(e.contains("bad commands"), "{e}");
        assert_eq!(notes_of(&s, c).len(), 1, "nothing changed");
    }

    #[test]
    fn transform_velocity_accepts_midi_and_unit_scales() {
        let mut s = Studio::new();
        let c = clip(&mut s, "C4 E4");
        s.ok("transform_notes", json!({ "clip": c, "velocity": 100 }));
        let notes = notes_of(&s, c);
        assert_eq!(notes.len(), 2);
        assert!(
            notes
                .iter()
                .all(|n| (n.velocity as f64 - 100.0 / 127.0).abs() < 1e-6),
            "{notes:?}"
        );
        s.ok("transform_notes", json!({ "clip": c, "velocity": 0.5 }));
        assert!(notes_of(&s, c)
            .iter()
            .all(|n| (n.velocity - 0.5).abs() < 1e-6));
        for bad in [128.0, -1.0] {
            let e = s
                .call("transform_notes", json!({ "clip": c, "velocity": bad }))
                .unwrap_err();
            assert!(e.contains("0..1 or 1..127"), "{bad}: {e}");
        }
    }

    #[test]
    fn transforms_with_filters() {
        let mut s = Studio::new();
        let c = clip(&mut s, "C4:0.5 E4 G4 C5");
        let v = s.ok(
            "transform_notes",
            json!({ "clip": c, "transpose": 2, "pitch_max": "G4", "velocity": 0.5 }),
        );
        assert_eq!(v["changed"], 3);
        assert_eq!(v["text"], "D4:0.5@0.5 F#4@0.5 A4@0.5 C5");
        let v = s.ok("transform_notes", json!({ "clip": c, "legato": true }));
        assert!(v["text"].as_str().unwrap().ends_with("C5:2.5"), "{v}");
        assert!(s
            .call("transform_notes", json!({ "clip": c, "octave": 10 }))
            .unwrap_err()
            .contains("MIDI range"));
        s.ok(
            "transform_notes",
            json!({ "clip": c, "pitch": "C5", "shift": -0.5 }),
        );
        s.ok("undo", json!({}));
        assert!(s
            .call(
                "transform_notes",
                json!({ "clip": c, "pitch": "B0", "shift": 1 })
            )
            .unwrap_err()
            .contains("no notes"));
    }
}
