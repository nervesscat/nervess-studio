//! Song-level tools: the song's settings in one call, and laying a loop out as a song structure
//! (intro, verse, drop...) with markers, so an agent can go from a 4-bar idea to a full track.

use crate::notation::{format_position, num, parse_length, position_arg, Bars};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Beats, ClipContent, Command, Id, NoteSpec, Project};

const EPS: f64 = 1e-6;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "set_song",
            description: "Set the song's settings in one undoable step; give only what changes. `name`; `tempo` in BPM (20..999); `time_signature` as \"3/4\", \"6/8\" or [3, 4]; `loop` as {\"from\": position, \"to\": position} (positions are beats from the start or \"bar.beat\", 1-based; \"17.1\" is the start of bar 17), or null to clear it. Returns the settings after the change.",
            input_schema: || json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "tempo": { "type": "number", "minimum": 20, "maximum": 999 },
                    "time_signature": { "type": ["string", "array"], "description": "\"4/4\", \"3/4\", \"7/8\" or [7, 8]" },
                    "loop": { "type": ["object", "null"], "properties": { "from": { "type": ["number", "string"] }, "to": { "type": ["number", "string"] } } },
                    "apply_taste": { "type": "boolean", "description": "Fill a tempo and time signature you leave out from the human's taste (their pins first); default false" }
                }
            }),
            call: set_song,
        },
        Tool {
            name: "arrange",
            description: "Lay out a song structure from existing material, in one undoable step. Each track's notes in the source range (`source_from`, default bar 1; `source_bars`, default the longest track's material rounded up to whole bars, at most 8) are the loop. `sections` is an ordered list, each {\"name\": \"Intro\", \"bars\": 8, \"tracks\": [...]}: tracks are names or ids, or objects {\"track\": \"Lead\", \"transpose\": 12, \"velocity\": 0.7} (transpose in semitones; velocity scales the loop's velocities, 0..2), or \"all\". Each section gets a marker with its name and, for each listed track, one clip named after the section holding the loop repeated to fill it. The song starts at `at` (default the source start, so the loop becomes the song's first section). With `replace` (default true) the clips of the arranged tracks that overlap the song's span are removed first, along with markers inside it; tracks named in no section are never touched. Tracks with no notes in the source range are an error. Returns the sections with their start bars and the clips made. Example: sections [{\"name\":\"Intro\",\"bars\":4,\"tracks\":[\"Drums\",\"Chords\"]},{\"name\":\"Main\",\"bars\":8,\"tracks\":\"all\"},{\"name\":\"Outro\",\"bars\":4,\"tracks\":[\"Chords\"]}].",
            input_schema: || json!({
                "type": "object",
                "properties": {
                    "sections": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "bars": { "type": "integer", "minimum": 1 },
                                "tracks": { "description": "\"all\", or a list of track names/ids or {track, transpose?, velocity?}" }
                            },
                            "required": ["bars", "tracks"]
                        }
                    },
                    "source_from": { "type": ["number", "string"], "description": "Start of the loop: beats or \"bar.beat\"; default bar 1" },
                    "source_bars": { "type": ["number", "string"], "description": "Loop length in bars (or a length like \"8 bars\")" },
                    "at": { "type": ["number", "string"], "description": "Where the song starts; default source_from" },
                    "replace": { "type": "boolean", "description": "Default true" }
                },
                "required": ["sections"]
            }),
            call: arrange,
        },
    ]
}

fn set_song(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let mut applied = serde_json::Map::new();
    let filled;
    let args = if crate::tools::taste_apply::wanted(args) {
        let (tempo, ts) = crate::tools::taste_apply::Taste::load(ctx).song();
        let mut a = args.clone();
        if a.get("tempo").is_none_or(Value::is_null) {
            if let Some(t) = tempo {
                a["tempo"] = json!(t);
                applied.insert("tempo".into(), json!(t));
            }
        }
        if a.get("time_signature").is_none_or(Value::is_null) {
            if let Some(ts) = ts {
                a["time_signature"] = json!(ts);
                applied.insert("time_signature".into(), json!(ts));
            }
        }
        filled = a;
        &filled
    } else {
        args
    };
    let mut ruler = Bars::of(ctx.session.project());
    let mut commands = Vec::new();
    if let Some(name) = args::opt_str(args, "name")? {
        commands.push(Command::SetProjectName { name: name.into() });
    }
    if let Some(bpm) = args::opt_f64(args, "tempo")? {
        commands.push(Command::SetTempo {
            bpm: args::in_range("tempo", bpm, 20.0, 999.0)?,
        });
    }
    if let Some(ts) = args.get("time_signature").filter(|v| !v.is_null()) {
        let (numerator, denominator) = time_signature(ts)?;
        // Bar positions in `loop` count in the new meter.
        let mut p = ctx.session.project().clone();
        p.time_signature = (numerator, denominator);
        ruler = Bars::of(&p);
        commands.push(Command::SetTimeSignature {
            numerator,
            denominator,
        });
    }
    if let Some(l) = args.get("loop") {
        let region = if l.is_null() {
            None
        } else {
            let from = position_arg(l, "from", &ruler)?.ok_or("`loop` needs `from` and `to`")?;
            let to = position_arg(l, "to", &ruler)?.ok_or("`loop` needs `from` and `to`")?;
            if to <= from + EPS {
                return Err("`loop`: `to` must be after `from`".into());
            }
            Some((from, to))
        };
        commands.push(Command::SetLoopRegion { region });
    }
    if commands.is_empty() {
        return Err("set_song needs at least one of name, tempo, time_signature, loop".into());
    }
    crate::plan::run(ctx, commands)?;
    let p = ctx.session.project();
    let mut out = json!({
        "name": p.name,
        "tempo": p.tempo_bpm,
        "time_signature": format!("{}/{}", p.time_signature.0, p.time_signature.1),
        "loop": p.loop_region.map(|(a, b)| json!({ "from": format_position(a, &ruler), "to": format_position(b, &ruler) })),
    });
    if !applied.is_empty() {
        out["taste_applied"] = Value::Object(applied);
    }
    Ok(reply(ctx, out))
}

fn time_signature(v: &Value) -> Result<(u8, u8), String> {
    let parsed = match v {
        Value::String(s) => s
            .split_once('/')
            .and_then(|(n, d)| Some((n.trim().parse::<u8>().ok()?, d.trim().parse::<u8>().ok()?))),
        Value::Array(a) if a.len() == 2 => a[0]
            .as_u64()
            .zip(a[1].as_u64())
            .and_then(|(n, d)| Some((u8::try_from(n).ok()?, u8::try_from(d).ok()?))),
        _ => None,
    };
    match parsed {
        Some((n, d)) if (1..=32).contains(&n) && [1, 2, 4, 8, 16, 32].contains(&d) => Ok((n, d)),
        _ => Err(format!(
            "`time_signature` is like \"4/4\" or [7, 8] (1..32 over 1, 2, 4, 8, 16 or 32), got {v}"
        )),
    }
}

/// One track's part in one section.
struct Part {
    track: Id,
    transpose: i32,
    velocity: f32,
}

fn parts(p: &Project, v: &Value, all: &[Id]) -> Result<Vec<Part>, String> {
    let plain = |track| Part {
        track,
        transpose: 0,
        velocity: 1.0,
    };
    match v {
        Value::String(s) if s.eq_ignore_ascii_case("all") => {
            Ok(all.iter().map(|&t| plain(t)).collect())
        }
        Value::Array(items) => items
            .iter()
            .map(|item| {
                if let Some(obj) = item.as_object().filter(|o| o.contains_key("track")) {
                    let item = Value::Object(obj.clone());
                    let transpose = args::opt_i64(&item, "transpose")?.unwrap_or(0);
                    if transpose.abs() > 48 {
                        return Err(format!("`transpose` is -48..48 semitones, got {transpose}"));
                    }
                    let velocity = args::opt_f64(&item, "velocity")?.unwrap_or(1.0);
                    Ok(Part {
                        track: resolve::track(p, &item["track"])?,
                        transpose: transpose as i32,
                        velocity: args::in_range("velocity", velocity, 0.0, 2.0)? as f32,
                    })
                } else {
                    Ok(plain(resolve::track(p, item)?))
                }
            })
            .collect(),
        Value::Null => Err("each section needs `tracks`".into()),
        other => Ok(vec![plain(resolve::track(p, other)?)]),
    }
}

/// The notes of `track` that start in `[from, from + len)`, relative to `from`, cut at the end.
fn loop_notes(p: &Project, track: Id, from: Beats, len: Beats) -> Vec<NoteSpec> {
    let mut out = Vec::new();
    for c in resolve::clips_of(p, track) {
        let ClipContent::Midi { notes } = &c.content else {
            continue;
        };
        for n in notes.iter().filter(|n| n.start < c.length - EPS) {
            let at = c.start + n.start - from;
            if at > -EPS && at < len - EPS {
                out.push(NoteSpec {
                    pitch: n.pitch,
                    start: at.max(0.0),
                    length: n.length.min(c.length - n.start).min(len - at),
                    velocity: n.velocity,
                });
            }
        }
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
    out
}

/// End of the last note of `track` from `from` on, relative to `from`.
fn material_end(p: &Project, track: Id, from: Beats) -> Beats {
    loop_notes(p, track, from, f64::MAX / 4.0)
        .iter()
        .map(|n| n.start + n.length)
        .fold(0.0, f64::max)
}

fn arrange(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let ruler = Bars::of(p);
    let sections = args
        .get("sections")
        .and_then(Value::as_array)
        .filter(|s| !s.is_empty())
        .ok_or("`sections` is a non-empty list of {name, bars, tracks}")?;
    let source = position_arg(args, "source_from", &ruler)?.unwrap_or(0.0);
    let at = position_arg(args, "at", &ruler)?.unwrap_or(source);
    let replace = args::bool_or(args, "replace", true)?;
    // A bar of the loop that is arranged.
    let bpb = ruler.len_at(source);

    // Every track a section names, in project order.
    let all: Vec<Id> = p.tracks.iter().map(|t| t.id).collect();
    let mut plan_sections = Vec::new();
    let mut used: Vec<Id> = Vec::new();
    let mut ends = at;
    for (i, s) in sections.iter().enumerate() {
        let bars = args::opt_u64(s, "bars")?
            .filter(|b| (1..=512).contains(b))
            .ok_or_else(|| format!("section {}: `bars` is a whole number 1..512", i + 1))?;
        let name = args::opt_str(s, "name")?
            .map(str::to_string)
            .unwrap_or_else(|| format!("Section {}", i + 1));
        let ps = parts(p, s.get("tracks").unwrap_or(&Value::Null), &all)
            .map_err(|e| format!("section {name:?}: {e}"))?;
        for part in &ps {
            if !used.contains(&part.track) {
                used.push(part.track);
            }
        }
        let start = ends;
        ends = ruler.after(start, bars as f64);
        plan_sections.push((name, ends - start, ps));
    }
    used.sort_by_key(|id| all.iter().position(|t| t == id));

    let source_len = match args.get("source_bars").filter(|v| !v.is_null()) {
        Some(Value::Number(n)) => {
            let bars = n.as_f64().unwrap_or(0.0);
            args::in_range("source_bars", bars, 0.25, 64.0)? * bpb
        }
        Some(Value::String(s)) => parse_length(s, bpb)?,
        Some(v) => return Err(format!("`source_bars` is a number of bars, got {v}")),
        None => {
            let end = used
                .iter()
                .map(|&t| material_end(p, t, source))
                .fold(0.0, f64::max);
            ((end / bpb - EPS).ceil().clamp(1.0, 8.0)) * bpb
        }
    };
    let loops: Vec<(Id, Vec<NoteSpec>)> = used
        .iter()
        .map(|&t| (t, loop_notes(p, t, source, source_len)))
        .collect();
    if let Some((t, _)) = loops.iter().find(|(_, n)| n.is_empty()) {
        let name = p.track(*t).map_or("?", |t| t.name.as_str());
        return Err(format!(
            "track {name:?} has no notes from {} for {} bars to arrange; write its loop first",
            format_position(source, &ruler),
            num(source_len / bpb)
        ));
    }
    let song_len: Beats = plan_sections.iter().map(|(_, len, _)| len).sum();
    let end = at + song_len;

    let mut plan = Plan::new(ctx);
    if replace {
        let doomed: Vec<Id> = p
            .clips
            .iter()
            .filter(|c| {
                used.contains(&c.track) && c.start < end - EPS && c.start + c.length > at + EPS
            })
            .map(|c| c.id)
            .collect();
        for clip in doomed {
            plan.push(Command::RemoveClip { clip })?;
        }
        let markers: Vec<Id> = p
            .markers
            .iter()
            .filter(|m| m.beat > at - EPS && m.beat < end - EPS)
            .map(|m| m.id)
            .collect();
        for marker in markers {
            plan.push(Command::RemoveMarker { marker })?;
        }
    }
    let mut out_sections = Vec::new();
    let mut start = at;
    for (name, len, ps) in &plan_sections {
        plan.push(Command::AddMarker {
            beat: start,
            name: Some(name.clone()),
            color: None,
        })?;
        let mut clips = Vec::new();
        for part in ps {
            let notes = &loops.iter().find(|(t, _)| *t == part.track).unwrap().1;
            let mut tiled = Vec::new();
            let mut offset = 0.0;
            while offset < len - EPS {
                for n in notes {
                    let s = offset + n.start;
                    if s >= len - EPS {
                        continue;
                    }
                    let pitch = (n.pitch as i32 + part.transpose).clamp(0, 127) as u8;
                    tiled.push(NoteSpec {
                        pitch,
                        start: s,
                        length: n.length.min(len - s),
                        velocity: (n.velocity * part.velocity).clamp(0.01, 1.0),
                    });
                }
                offset += source_len;
            }
            let clip = plan.create(Command::AddMidiClip {
                track: part.track,
                start,
                length: *len,
                name: Some(name.clone()),
            })?;
            plan.push(Command::AddNotes {
                clip,
                notes: tiled.clone(),
            })?;
            let track = plan.project().track(part.track).map(|t| t.name.clone());
            clips.push(json!({ "track": track, "clip": clip, "notes": tiled.len() }));
        }
        out_sections.push(json!({
            "name": name,
            "start": format_position(start, &ruler),
            "bars": num(ruler.between(start, start + len)),
            "clips": clips,
        }));
        start += len;
    }
    plan.commit(ctx)?;
    Ok(reply(
        ctx,
        json!({
            "source": { "from": format_position(source, &ruler), "bars": num(source_len / bpb) },
            "sections": out_sections,
            "song_bars": num(ruler.between(at, end)),
            "ends": format_position(end, &ruler),
        }),
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::ClipContent;

    #[test]
    fn set_song_changes_settings_in_one_step() {
        let mut s = Studio::new();
        let v = s.ok(
            "set_song",
            json!({ "name": "Night", "tempo": 98, "time_signature": "3/4", "loop": { "from": "2.1", "to": "4.1" } }),
        );
        assert_eq!(v["tempo"], 98.0);
        assert_eq!(v["time_signature"], "3/4");
        assert_eq!(s.project().loop_region, Some((3.0, 9.0)));
        assert!(s.call("set_song", json!({})).is_err());
        assert!(s
            .call("set_song", json!({ "time_signature": "5/3" }))
            .is_err());
        assert!(s.call("set_song", json!({ "tempo": 5 })).is_err());
        s.ok("undo", json!({}));
        assert_eq!(s.project().tempo_bpm, 120.0);
        assert_eq!(s.project().name, studio_core::Project::default().name);
    }

    #[test]
    fn arranges_a_loop_into_sections() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Drums", "instrument": "synth.drums" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.mono" }),
        );
        s.ok(
            "write_drums",
            json!({ "track": "Drums", "genre": "house", "bars": 2, "fill": false }),
        );
        s.ok(
            "add_clip",
            json!({ "track": "Lead", "notes": "C4:1 E4 G4 C5", "length": "1 bar" }),
        );
        let drum_notes = |s: &Studio| -> usize {
            s.project()
                .clips
                .iter()
                .filter(|c| c.track == s.project().tracks[0].id)
                .map(|c| match &c.content {
                    ClipContent::Midi { notes } => notes.len(),
                    _ => 0,
                })
                .sum()
        };
        let loop_hits = drum_notes(&s);

        let v = s.ok(
            "arrange",
            json!({ "sections": [
                { "name": "Intro", "bars": 2, "tracks": ["Drums"] },
                { "name": "Main", "bars": 4, "tracks": ["Drums", { "track": "Lead", "transpose": 12, "velocity": 0.5 }] },
                { "name": "Outro", "bars": 2, "tracks": "all" }
            ] }),
        );
        assert_eq!(v["source"]["bars"], "2", "{v}");
        assert_eq!(v["song_bars"], "8");
        assert_eq!(v["sections"][1]["start"], "3.1");
        let p = s.project();
        assert_eq!(p.markers.len(), 3);
        // Drums: 2 + 4 + 2 bars of the 2-bar loop = 4 loops, the old clip replaced.
        assert_eq!(drum_notes(&s), loop_hits * 4);
        // The lead loop is 1 bar of notes inside a 2-bar source: once per 2 bars, an octave up.
        let lead = p.tracks[1].id;
        let main = p
            .clips
            .iter()
            .find(|c| c.track == lead && c.name == "Main")
            .unwrap();
        let ClipContent::Midi { notes } = &main.content else {
            panic!()
        };
        assert_eq!(notes.len(), 8);
        assert_eq!(notes[0].pitch, 72);
        assert!((notes[0].velocity - 0.4).abs() < 1e-6);
        assert!(p.clips.iter().filter(|c| c.track == lead).count() == 2);

        // One undo step brings the loop back.
        s.ok("undo", json!({}));
        assert_eq!(s.project().markers.len(), 0);
        assert_eq!(drum_notes(&s), loop_hits);

        let err = s
            .call(
                "arrange",
                json!({ "sections": [{ "bars": 2, "tracks": ["Nope"] }] }),
            )
            .unwrap_err();
        assert!(err.contains("Nope"), "{err}");
        s.ok(
            "create_track",
            json!({ "name": "Empty", "instrument": "synth.mono" }),
        );
        let err = s
            .call(
                "arrange",
                json!({ "sections": [{ "bars": 2, "tracks": "all" }] }),
            )
            .unwrap_err();
        assert!(err.contains("Empty"), "{err}");
    }
}
