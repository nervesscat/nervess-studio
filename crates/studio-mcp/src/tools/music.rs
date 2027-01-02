//! Music helpers as tools: scales, chords, progressions, arpeggios, drum patterns, bass lines,
//! humanise, quantise, transpose (built on [`crate::theory`]).

use crate::notation::{self, format_notes, length_arg, position_arg, round_up_to_bar, specs, Bars};
use crate::plan::{reply, Plan};
use crate::theory::chord::{voice, Voicing};
use crate::theory::lines::{self, Span, ARP_MODES, BASS_STYLES, CHORD_RHYTHMS};
use crate::theory::progression::{self, diatonic, roman_label, NAMED};
use crate::theory::rhythm::{self, DRUMS};
use crate::theory::scale::{parse_key, Key, SCALES};
use crate::tools::notes::{grow, midi_notes};
use crate::tools::{clips, tracks};
use crate::{args, catalog, pitch, resolve, Ctx, Tool};
use serde_json::{json, Map, Value};
use studio_core::{Command, Id, NoteSpec};
use studio_device::DeviceRole;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "scale_info",
            description: "A key's scale notes and its diatonic chords (triads and sevenths with roman numerals and notes), plus the scales, named progressions, chord rhythms, bass styles, arp modes and drum genres the music tools know. Keys look like \"C minor\", \"F# dorian\", \"Am\", \"Eb\".",
            input_schema: || json!({ "type": "object", "properties": {
                "key": { "type": "string", "description": "Default C major" },
            } }),
            call: scale_info,
        },
        Tool {
            name: "progression_info",
            description: "Resolve a progression without writing it: each chord's name, notes and voiced MIDI pitches. Progressions are roman numerals (\"ii7 V7 Imaj7\", \"i bVI bIII bVII\", \"V/V\"), degrees (\"1 5 6 4\", \"27 57 17\" for sevenths), chord symbols (\"Am F C G7/B\") or a name (pop, axis, jazz_251, blues, andalusian, epic_minor, canon, lofi, house...); \"I:2bars\" gives one chord its own length.",
            input_schema: || json!({ "type": "object", "properties": {
                "key": { "type": "string" },
                "progression": { "type": "string" },
                "octave": { "type": "integer", "description": "Default 4" },
                "voicing": { "type": "string", "enum": ["close", "open", "spread"] },
            }, "required": ["progression"] }),
            call: progression_info,
        },
        Tool {
            name: "write_chords",
            description: "Write a chord progression as a clip, voice-led, in a rhythm. Target: `clip` (its notes are replaced), or `track` (id or name; created with `instrument` if it does not exist), or a new track. One chord per `beats_per_chord` (default one bar). `rhythm`: sustain, half, quarters, eighths, offbeats, stabs, charleston, syncopated, or a grid like \"x..x..x.\" (16th steps). Also octave (4), voicing (close/open/spread), humanize (0..1), start, repeat, name. One undoable step.",
            input_schema: || writer_schema(&[
                ("key", json!({ "type": "string" })),
                ("progression", json!({ "type": "string" })),
                ("beats_per_chord", json!({ "type": ["number", "string"], "description": "Beats, a note value (1/1 = 4 beats) or \"2 bars\"; default one bar" })),
                ("rhythm", json!({ "type": "string" })),
                ("octave", json!({ "type": "integer" })),
                ("voicing", json!({ "type": "string", "enum": ["close", "open", "spread"] })),
                ("voice_lead", json!({ "type": "boolean", "description": "Default true" })),
            ], &["progression"]),
            call: write_chords,
        },
        Tool {
            name: "write_bassline",
            description: "Write a bass line for a progression (see progression_info for the syntax), roots in `octave` (default 2). `style`: root, pulse, offbeat, octave, root_fifth, walking, arp, funk, 808. Target as in write_chords. One undoable step.",
            input_schema: || writer_schema(&[
                ("key", json!({ "type": "string" })),
                ("progression", json!({ "type": "string" })),
                ("beats_per_chord", json!({ "type": ["number", "string"], "description": "Beats or \"2 bars\"; default one bar" })),
                ("style", json!({ "type": "string" })),
                ("octave", json!({ "type": "integer" })),
            ], &["progression"]),
            call: write_bassline,
        },
        Tool {
            name: "write_arpeggio",
            description: "Arpeggiate a progression: `mode` up, down, updown, downup, random, played, converge; `rate` per note (beats or a note value: 1/8 = 0.5 beats; default 1/16 = 0.25); `octaves` (1..4); `gate` 0..1 (default 0.8); `octave` (default 4); `seed` for random. Target as in write_chords. One undoable step.",
            input_schema: || writer_schema(&[
                ("key", json!({ "type": "string" })),
                ("progression", json!({ "type": "string" })),
                ("beats_per_chord", json!({ "type": ["number", "string"], "description": "Beats or \"2 bars\"; default one bar" })),
                ("mode", json!({ "type": "string" })),
                ("rate", json!({ "type": ["number", "string"], "description": concat!("Length of each note; ", notation::lengths_doc!(), "; default 1/16") })),
                ("octaves", json!({ "type": "integer" })),
                ("gate", json!({ "type": "number" })),
                ("octave", json!({ "type": "integer" })),
                ("seed", json!({ "type": "integer" })),
            ], &["progression"]),
            call: write_arpeggio,
        },
        Tool {
            name: "write_drums",
            description: "Write a genre drum pattern (GM drum notes: kick 36, snare 38, clap 39, hats 42/46...): house, techno, hiphop, trap, dnb, breakbeat, rock, disco, funk, reggaeton, garage, lofi, synthwave, dubstep, afrobeats. `bars` (default 4), `fill` on the last bar of every `phrase` bars (default true, phrase 4), `swing` (default the genre's), humanize. Target as in write_chords; a new track is called Drums with a drum-kit instrument. Returns the grid it wrote and the genre's usual tempo.",
            input_schema: || writer_schema(&[
                ("genre", json!({ "type": "string" })),
                ("bars", json!({ "type": "integer", "minimum": 1 })),
                ("fill", json!({ "type": "boolean" })),
                ("phrase", json!({ "type": "integer", "minimum": 1 })),
                ("swing", json!({ "type": "number" })),
            ], &["genre"]),
            call: write_drums,
        },
        Tool {
            name: "humanize",
            description: "Loosen a clip's notes (or every clip on `track`): random timing up to `timing` beats (default 0.015) and velocity up to `velocity` (default 0.08) either way, repeatable with `seed`. `clip` may also be a list, or a name with `all_named: true` for a pattern and all its copies. Undoable (one step for all the clips).",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": clip_targets(),
                "track": { "type": ["integer", "string"], "description": "Instead of `clip`: every note clip on this track" },
                "all_named": all_named(),
                "timing": { "type": "number" },
                "velocity": { "type": "number" },
                "seed": { "type": "integer" },
            } }),
            call: humanize,
        },
        Tool {
            name: "quantize",
            description: "Snap a clip's (or every clip on `track`'s) note starts to a `grid` (beats or a note value: 1/8 = 0.5 beats; default 1/16 = 0.25) by `strength` (0..1, default 1), with `swing` (0 straight .. 1, every second step pushed late by half a step; ~0.33 is a light shuffle), and the note ends too with `ends: true`. `clip` may also be a list, or a name with `all_named: true`. Undoable (one step).",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": clip_targets(),
                "track": { "type": ["integer", "string"], "description": "Instead of `clip`: every note clip on this track" },
                "all_named": all_named(),
                "grid": { "type": ["number", "string"], "description": concat!("Grid step; ", notation::lengths_doc!()) },
                "strength": { "type": "number" },
                "swing": { "type": "number" },
                "ends": { "type": "boolean" },
            } }),
            call: quantize,
        },
        Tool {
            name: "fit_to_scale",
            description: "Move every note of a clip that is outside `key`'s scale to the nearest scale note. `clip` may also be a list, or a name with `all_named: true`. Undoable (one step).",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": clip_targets(),
                "track": { "type": ["integer", "string"], "description": "Instead of `clip`: every note clip on this track" },
                "all_named": all_named(),
                "key": { "type": "string" },
            }, "required": ["key"] }),
            call: fit_to_scale,
        },
        Tool {
            name: "transpose_in_key",
            description: "Move a clip's notes by `steps` scale degrees of `key` (diatonic transposition: a third up is steps 2), keeping chromatic notes' offsets. `clip` may also be a list, or a name with `all_named: true`. Undoable (one step).",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": clip_targets(),
                "track": { "type": ["integer", "string"], "description": "Instead of `clip`: every note clip on this track" },
                "all_named": all_named(),
                "key": { "type": "string" },
                "steps": { "type": "integer" },
            }, "required": ["key", "steps"] }),
            call: transpose_in_key,
        },
    ]
}

/// The schema of a writer tool: its own properties plus the target and placement ones.
pub(crate) fn writer_schema(own: &[(&str, Value)], required: &[&str]) -> Value {
    let mut p = Map::new();
    for (k, v) in own {
        p.insert(k.to_string(), v.clone());
    }
    for (k, v) in [
        (
            "clip",
            json!({ "type": ["integer", "string"], "description": "Replace this clip's notes" }),
        ),
        (
            "track",
            json!({ "type": ["integer", "string"], "description": "Track id or name; created if missing" }),
        ),
        (
            "instrument",
            json!({ "type": "string", "description": "For a new track: kind or search words" }),
        ),
        (
            "preset",
            json!({ "type": "string", "description": "For a new track's instrument" }),
        ),
        (
            "start",
            json!({ "type": ["number", "string"], "description": "Beats or \"bar.beat\"; default after the track's last clip" }),
        ),
        ("repeat", json!({ "type": "integer", "minimum": 1 })),
        (
            "name",
            json!({ "type": "string", "description": "Clip name" }),
        ),
        (
            "humanize",
            json!({ "type": "number", "description": "0..1 looseness" }),
        ),
    ] {
        p.insert(k.into(), v);
    }
    json!({ "type": "object", "properties": p, "required": required })
}

pub(crate) fn key_arg(a: &Value) -> Result<Key, String> {
    parse_key(args::opt_str(a, "key")?.unwrap_or("C major"))
}

pub(crate) fn spans(a: &Value, key: &Key, bpb: f64) -> Result<(Vec<Span>, Vec<String>), String> {
    let text = args::str(a, "progression")?;
    let prog = progression::parse_progression(key, progression::expand(text), bpb)?;
    let per = length_arg(a, "beats_per_chord", bpb)?.unwrap_or(bpb);
    let names = prog.iter().map(|c| c.chord.name()).collect();
    Ok((lines::layout(&prog, per), names))
}

/// The length of a bar where a writer tool's part goes: in `clip`, at `start`, else the song's first.
pub(crate) fn bpb_of(ctx: &Ctx, a: &Value) -> f64 {
    let p = ctx.session.project();
    let ruler = Bars::of(p);
    let clip = a.get("clip").filter(|v| !v.is_null());
    let at = match clip.map(|c| resolve::clip(p, c)) {
        Some(Ok(id)) => p.clip(id).map_or(0.0, |c| c.start),
        _ => position_arg(a, "start", &ruler)
            .ok()
            .flatten()
            .unwrap_or(0.0),
    };
    ruler.len_at(at)
}

/// Writes notes where a writer tool's arguments say: into `clip` (replacing its notes), onto
/// `track` (created when missing), or onto a new track named `default_name`. `span` is the
/// part's length in beats.
pub(crate) fn place(
    ctx: &mut Ctx,
    a: &Value,
    mut notes: Vec<NoteSpec>,
    span: f64,
    default_name: &str,
    default_instrument: Option<&str>,
) -> Result<Value, String> {
    if let Some(h) = args::opt_f64(a, "humanize")? {
        let h = args::in_range("humanize", h, 0.0, 1.0)?;
        let seed = notes.len() as u64;
        rhythm::humanize(&mut notes, h * 0.03, h * 0.15, seed);
    }
    notes.retain(|n| n.pitch <= 127);
    let bpb = bpb_of(ctx, a);
    let count = notes.len();
    let mut plan = Plan::new(ctx);
    let mut out = json!({ "notes": count });
    let mut loaded = None;
    if let Some(c) = a.get("clip").filter(|v| !v.is_null()) {
        let clip = resolve::clip(plan.project(), c)?;
        midi_notes(plan.project(), clip)?;
        plan.push(Command::SetNotes { clip, notes })?;
        grow(&mut plan, clip, span)?;
        out["clip"] = json!(clip);
    } else {
        let p = plan.project();
        let existing = match a.get("track").filter(|v| !v.is_null()) {
            Some(v) => match resolve::track(p, v) {
                Ok(t) => Some(t),
                Err(_) if v.is_string() => None,
                Err(e) => return Err(e),
            },
            None => None,
        };
        let track: Id = match existing {
            Some(t) => t,
            None => {
                let name = args::opt_str(a, "track")?.unwrap_or(default_name);
                let name = tracks::unique_name(p, name);
                let instrument = args::opt_str(a, "instrument")?.or(default_instrument);
                let t = plan.create(Command::AddTrack {
                    name: name.clone(),
                    kind: studio_core::TrackKind::Instrument,
                    color: None,
                    index: None,
                })?;
                if let Some(q) = instrument {
                    let (v, l) =
                        tracks::push_instrument(&mut plan, t, q, args::opt_str(a, "preset")?)?;
                    out["instrument"] = v;
                    loaded = l;
                }
                out["created_track"] = json!(name);
                t
            }
        };
        let note_values: Vec<Value> = notes
            .iter()
            .map(|n| json!({ "pitch": n.pitch, "start": n.start, "length": n.length, "velocity": n.velocity }))
            .collect();
        let mut ca = json!({
            "notes": note_values,
            "length": round_up_to_bar(span, bpb),
            "name": a.get("name").cloned().unwrap_or(Value::Null),
            "repeat": a.get("repeat").cloned().unwrap_or(Value::Null),
        });
        if let Some(s) = a.get("start") {
            ca["start"] = s.clone();
        }
        out["track"] = json!(track);
        let placed = clips::add_to_plan(&mut plan, track, &ca)?;
        out["clip"] = placed["clip"].clone();
        for k in ["start", "length", "copies", "end"] {
            if let Some(v) = placed.get(k) {
                out[k] = v.clone();
            }
        }
    }
    plan.commit(ctx)?;
    tracks::note_preset(ctx, loaded);
    Ok(reply(ctx, out))
}

fn voicing_arg(a: &Value) -> Result<Voicing, String> {
    args::opt_str(a, "voicing")?.map_or(Ok(Voicing::Close), Voicing::parse)
}

fn octave_arg(a: &Value, default: i64) -> Result<i32, String> {
    let o = args::opt_i64(a, "octave")?.unwrap_or(default);
    if (0..=8).contains(&o) {
        Ok(o as i32)
    } else {
        Err(format!("`octave` = {o} must be 0..8"))
    }
}

fn scale_info(_: &mut Ctx, a: &Value) -> Result<Value, String> {
    let key = key_arg(a)?;
    let chords = |seventh: bool| -> Vec<Value> {
        if key.len() != 7 {
            return Vec::new();
        }
        (0..7)
            .map(|d| {
                let c = diatonic(&key, d, seventh);
                let notes = c.note_names();
                json!({ "degree": d + 1, "roman": roman_label(d as usize, &c), "chord": c.name(), "notes": notes })
            })
            .collect()
    };
    Ok(json!({
        "key": key.name(),
        "notes": key.note_names(),
        "triads": chords(false),
        "sevenths": chords(true),
        "scales": SCALES.iter().map(|s| s.name).collect::<Vec<_>>(),
        "progressions": NAMED.iter().map(|(n, p, d)| json!({ "name": n, "progression": p, "about": d })).collect::<Vec<_>>(),
        "chord_rhythms": CHORD_RHYTHMS.iter().map(|r| r.0).collect::<Vec<_>>(),
        "bass_styles": BASS_STYLES.iter().map(|r| r.0).collect::<Vec<_>>(),
        "arp_modes": ARP_MODES,
        "drum_genres": DRUMS.iter().map(|d| json!({ "genre": d.genre, "bpm": d.bpm })).collect::<Vec<_>>(),
    }))
}

fn progression_info(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let key = key_arg(a)?;
    let bpb = bpb_of(ctx, a);
    let (spans, _) = spans(a, &key, bpb)?;
    let octave = octave_arg(a, 4)?;
    let voicing = voicing_arg(a)?;
    let mut prev: Option<Vec<i32>> = None;
    let list: Vec<Value> = spans
        .iter()
        .map(|s| {
            let v = voice(&s.chord, octave, voicing, prev.as_deref());
            prev = Some(v.clone());
            json!({
                "chord": s.chord.name(),
                "notes": s.chord.note_names(),
                "pitches": v.iter().map(|p| pitch::name_spelled(*p as u8, s.chord.flats)).collect::<Vec<_>>(),
                "start": s.start,
                "length": s.length,
            })
        })
        .collect();
    Ok(json!({ "key": key.name(), "chords": list }))
}

pub(crate) fn total(spans: &[Span]) -> f64 {
    spans.last().map_or(0.0, |s| s.start + s.length)
}

fn write_chords(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let key = key_arg(a)?;
    let (spans, names) = spans(a, &key, bpb_of(ctx, a))?;
    let notes = lines::comp(
        &spans,
        octave_arg(a, 4)?,
        voicing_arg(a)?,
        args::bool_or(a, "voice_lead", true)?,
        args::opt_str(a, "rhythm")?.unwrap_or("sustain"),
        0.25,
    )?;
    let mut out = place(ctx, a, notes, total(&spans), "Chords", None)?;
    out["chords"] = json!(names);
    Ok(out)
}

fn write_bassline(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let key = key_arg(a)?;
    let (spans, names) = spans(a, &key, bpb_of(ctx, a))?;
    let notes = lines::bass(
        &spans,
        &key,
        args::opt_str(a, "style")?.unwrap_or("root"),
        octave_arg(a, 2)?,
    )?;
    let mut out = place(ctx, a, notes, total(&spans), "Bass", None)?;
    out["chords"] = json!(names);
    Ok(out)
}

fn write_arpeggio(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let key = key_arg(a)?;
    let bpb = bpb_of(ctx, a);
    let (spans, names) = spans(a, &key, bpb)?;
    let rate = length_arg(a, "rate", bpb)?.unwrap_or(0.25);
    let octaves = args::opt_u64(a, "octaves")?.unwrap_or(1);
    if !(1..=4).contains(&octaves) {
        return Err("`octaves` must be 1..4".into());
    }
    let gate = args::in_range("gate", args::f64_or(a, "gate", 0.8)?, 0.05, 1.0)?;
    let notes = lines::arpeggiate(
        &spans,
        octave_arg(a, 4)?,
        args::opt_str(a, "mode")?.unwrap_or("up"),
        rate,
        octaves as u32,
        gate,
        args::opt_u64(a, "seed")?.unwrap_or(1),
    )?;
    let mut out = place(ctx, a, notes, total(&spans), "Arp", None)?;
    out["chords"] = json!(names);
    Ok(out)
}

/// The instrument a new drum track gets: a kit from the catalogue.
pub(crate) fn drum_kit() -> Option<&'static str> {
    catalog::resolve_kind(Some(DeviceRole::Instrument), "drums")
        .ok()
        .or_else(|| {
            catalog::search(Some(DeviceRole::Instrument), "drums")
                .first()
                .map(|(i, _)| *i)
        })
        .map(|i| i.kind)
}

fn write_drums(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let pattern = rhythm::drum_pattern(args::str(a, "genre")?)?;
    let bpb = bpb_of(ctx, a);
    let bars = args::opt_u64(a, "bars")?.unwrap_or(4);
    if !(1..=64).contains(&bars) {
        return Err("`bars` must be 1..64".into());
    }
    let steps = (bpb * 4.0).round().max(1.0) as usize;
    let rows = rhythm::drum_rows(
        pattern,
        bars as usize,
        steps,
        args::bool_or(a, "fill", true)?,
        args::opt_u64(a, "phrase")?.unwrap_or(4) as usize,
    );
    let mut notes = Vec::new();
    for (name, row) in &rows {
        let pitch = notation::drum_pitch(name).ok_or_else(|| format!("unknown drum {name}"))?;
        notes.extend(notation::parse_grid(row, pitch, 0.25)?.notes);
    }
    for n in &mut notes {
        n.length = n.length.min(0.25);
    }
    notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
    let swing = args::in_range("swing", args::f64_or(a, "swing", pattern.swing)?, 0.0, 1.0)?;
    if swing > 0.0 {
        rhythm::quantize(&mut notes, 0.25, 1.0, swing, false);
    }
    let span = bars as f64 * bpb;
    let mut out = place(ctx, a, notes, span, "Drums", drum_kit())?;
    out["genre"] = json!(pattern.genre);
    out["typical_bpm"] = json!(pattern.bpm);
    out["swing"] = json!(swing);
    out["grid"] = json!(rows
        .iter()
        .map(|(n, r)| (n.to_string(), json!(r[..steps.min(r.len())])))
        .collect::<Map<_, _>>());
    Ok(out)
}

/// Rewrites the notes of the clips `clip` names (one, a list, or every clip of that name with
/// `all_named: true`) through `f`, as one undo step, and reports the new text. One clip answers
/// `{clip, notes, text}`; several answer `{clips: [...], notes}` with the total.
pub(crate) fn rewrite(
    ctx: &mut Ctx,
    a: &Value,
    mut f: impl FnMut(&mut Vec<NoteSpec>) -> Result<(), String>,
) -> Result<Value, String> {
    let p = ctx.session.project();
    let clips = resolve::clips_arg(p, a, "clip")?;
    let mut plan = Plan::new(ctx);
    let mut done = Vec::new();
    for clip in &clips {
        let mut notes = specs(midi_notes(plan.project(), *clip)?);
        if notes.is_empty() {
            if clips.len() == 1 {
                return Err("the clip has no notes".into());
            }
            continue;
        }
        f(&mut notes)?;
        plan.push(Command::SetNotes {
            clip: *clip,
            notes: notes.clone(),
        })?;
        done.push(json!({ "clip": clip, "notes": notes.len(), "text": format_notes(&notes) }));
    }
    if done.is_empty() {
        return Err("none of those clips has notes".into());
    }
    plan.commit(ctx)?;
    let out = if clips.len() == 1 {
        done.remove(0)
    } else {
        let total: u64 = done.iter().filter_map(|d| d["notes"].as_u64()).sum();
        json!({ "clips": done, "notes": total })
    };
    Ok(reply(ctx, out))
}

fn humanize(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let timing = args::in_range("timing", args::f64_or(a, "timing", 0.015)?, 0.0, 0.5)?;
    let velocity = args::in_range("velocity", args::f64_or(a, "velocity", 0.08)?, 0.0, 1.0)?;
    let seed = args::opt_u64(a, "seed")?.unwrap_or(ctx.session.revision());
    rewrite(ctx, a, |n| {
        rhythm::humanize(n, timing, velocity, seed);
        Ok(())
    })
}

fn quantize(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let grid = length_arg(a, "grid", bpb_of(ctx, a))?.unwrap_or(0.25);
    let strength = args::in_range("strength", args::f64_or(a, "strength", 1.0)?, 0.0, 1.0)?;
    let swing = args::in_range("swing", args::f64_or(a, "swing", 0.0)?, 0.0, 1.0)?;
    let ends = args::bool_or(a, "ends", false)?;
    rewrite(ctx, a, |n| {
        rhythm::quantize(n, grid, strength, swing, ends);
        Ok(())
    })
}

fn fit_to_scale(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let key = parse_key(args::str(a, "key")?)?;
    rewrite(ctx, a, |notes| {
        for n in notes {
            n.pitch = key.snap(n.pitch as i32).clamp(0, 127) as u8;
        }
        Ok(())
    })
}

fn transpose_in_key(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let key = parse_key(args::str(a, "key")?)?;
    let steps = args::opt_i64(a, "steps")?.ok_or("missing argument `steps` (integer)")? as i32;
    rewrite(ctx, a, |notes| {
        for n in notes {
            let p = key.step(n.pitch as i32, steps);
            if !(0..=127).contains(&p) {
                return Err(format!(
                    "moving {} by {steps} steps leaves the MIDI range",
                    pitch::name(n.pitch)
                ));
            }
            n.pitch = p as u8;
        }
        Ok(())
    })
}

/// Schema of a `clip` argument that names one or several clips.
fn clip_targets() -> Value {
    json!({
        "description": "Clip id or name (\"Chords/Bridge\" for one track's clip of a name), or a list of them",
        "anyOf": [
            { "type": ["integer", "string"] },
            { "type": "array", "items": { "type": ["integer", "string"] } }
        ]
    })
}

/// Schema of the `all_named` flag that goes with a clip name.
fn all_named() -> Value {
    json!({ "type": "boolean", "description": "With a clip name: every clip of that name (a pattern and its copies from repeat or duplicate_clip), as one undo step" })
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn progression_pitches_are_spelt_like_the_chord() {
        let mut s = Studio::new();
        let v = s.ok(
            "progression_info",
            json!({ "key": "F major", "progression": "V9" }),
        );
        let pitches = v["chords"][0]["pitches"].to_string();
        assert!(pitches.contains("Bb") && !pitches.contains('#'), "{v}");
    }

    #[test]
    fn writes_a_progression_bass_and_drums() {
        let mut s = Studio::new();
        let v = s.ok(
            "write_chords",
            json!({ "key": "A minor", "progression": "i VI III VII", "track": "Keys", "instrument": "basic", "rhythm": "offbeats" }),
        );
        assert_eq!(v["chords"], json!(["Am", "F", "C", "G"]));
        assert_eq!(v["created_track"], "Keys");
        assert_eq!(v["length"], 16.0);
        let b = s.ok(
            "write_bassline",
            json!({ "key": "A minor", "progression": "i VI III VII", "track": "Keys", "style": "octave", "start": 0 }),
        );
        assert!(
            b.get("created_track").is_none(),
            "writes onto the existing track"
        );
        let d = s.ok(
            "write_drums",
            json!({ "genre": "house", "bars": 2, "track": "Beat", "instrument": "basic" }),
        );
        assert_eq!(d["typical_bpm"], 124.0);
        assert_eq!(d["grid"]["kick"], "x...x...x...x...");
        assert_eq!(s.project().tracks.len(), 2);
        let clip = d["clip"].as_u64().unwrap();
        s.ok("quantize", json!({ "clip": clip, "swing": 0.5 }));
        s.ok("humanize", json!({ "clip": clip, "seed": 3 }));
        let info = s.ok(
            "progression_info",
            json!({ "key": "C", "progression": "jazz_251" }),
        );
        assert_eq!(info["chords"][1]["chord"], "G7");
        let sc = s.ok("scale_info", json!({ "key": "D dorian" }));
        assert_eq!(sc["triads"][0]["chord"], "Dm");
        assert!(s.call("write_drums", json!({ "genre": "polka" })).is_err());
        // Each writer is one undo step.
        let before = s.project().clips.len();
        s.ok("undo", json!({}));
        s.ok("undo", json!({}));
        s.ok("undo", json!({}));
        assert!(s.project().clips.len() < before);
    }

    #[test]
    fn arps_and_scale_edits() {
        let mut s = Studio::new();
        let v = s.ok(
            "write_arpeggio",
            json!({ "progression": "C G", "mode": "up", "rate": "1/8", "track": "Arp", "instrument": "basic" }),
        );
        let clip = v["clip"].as_u64().unwrap();
        assert_eq!(v["notes"], 16);
        let t = s.ok(
            "transpose_in_key",
            json!({ "clip": clip, "key": "C", "steps": 1 }),
        );
        assert!(t["text"].as_str().unwrap().starts_with("D4"), "{t}");
        s.ok("set_notes", json!({ "clip": clip, "notes": "C#4 F#4" }));
        let f = s.ok("fit_to_scale", json!({ "clip": clip, "key": "C" }));
        assert_eq!(f["text"], "C4 F4");
    }

    #[test]
    fn a_pattern_and_its_copies_edit_together() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "D", "instrument": "synth.drums", "grid": { "rim": "x...x...x...x..." }, "repeat": 3, "clip_name": "Pulse" }),
        );
        let named = s
            .project()
            .clips
            .iter()
            .filter(|c| c.name == "Pulse")
            .count();
        assert_eq!(named, 3);
        let err = s.call("humanize", json!({ "clip": "Pulse" })).unwrap_err();
        assert!(err.contains("all_named"), "{err}");
        let rev = s.session.revision();
        let v = s.ok(
            "humanize",
            json!({ "clip": "Pulse", "all_named": true, "seed": 7 }),
        );
        assert_eq!(v["clips"].as_array().unwrap().len(), 3, "{v}");
        assert_eq!(v["notes"], 12);
        assert_eq!(
            s.session.revision(),
            rev + 1,
            "one undo step for all the copies"
        );
        let ids: Vec<_> = s.project().clips.iter().map(|c| json!(c.id)).collect();
        let q = s.ok("quantize", json!({ "clip": ids }));
        assert_eq!(q["clips"].as_array().unwrap().len(), 3);
        s.ok("undo", json!({}));
        s.ok("undo", json!({}));
        assert_eq!(s.session.revision(), rev + 4);
    }
}
