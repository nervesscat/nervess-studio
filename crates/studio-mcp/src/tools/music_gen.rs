//! Generative music tools on [`studio_music`]: euclidean rhythms, melodies in a key and contour,
//! and melodic transforms (retrograde, inversion, augmentation, sequences, variations).

use crate::notation::{self, format_notes, length_arg, specs};
use crate::plan::{reply, Plan};
use crate::theory::scale::Key;
use crate::tools::music::{bpb_of, drum_kit, key_arg, place, spans, total, writer_schema};
use crate::tools::notes::{grow, midi_notes};
use crate::{args, pitch, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, NoteSpec};
use studio_music::melody::{self, ChordSpan, Contour, CONTOURS};
use studio_music::{euclid, transform, Scale};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "write_euclid",
            description: "Write a euclidean rhythm: `pulses` hits spread as evenly as possible over `steps` steps, shifted `rotate` steps later. Or a `pattern` by name: tresillo, cinquillo, aksak, samba, west_african_bell, ruchenitza, four_on_floor, offbeat_hats. `drum` (kick, snare, clap, chh, ohh, rim, tom... or a MIDI pitch / note name, default kick); `step` per step (default 1/16); `bars` (default 4) of repeats; `velocity` (0.8, as 0..1 or MIDI 1..127), `accent` added to each cycle's first hit (0.15), `gate` (0..1 of a step, 0.5). `layers` writes several in one clip: [{\"drum\":\"kick\",\"pulses\":3,\"steps\":8},{\"drum\":\"chh\",\"pulses\":7,\"steps\":12},{\"drum\":\"rim\",\"pattern\":\"cinquillo\",\"rotate\":2}]. Target as in write_chords; a new track gets a drum kit. One undoable step. Returns each layer's grid, e.g. E(3,8) = \"x..x..x.\".",
            input_schema: || {
                let layer = json!({ "type": "object", "properties": {
                    "drum": { "type": ["string", "integer"] },
                    "pulses": { "type": "integer", "minimum": 0 },
                    "steps": { "type": "integer", "minimum": 1, "maximum": 64 },
                    "rotate": { "type": "integer" },
                    "pattern": { "type": "string" },
                    "velocity": { "type": "number", "description": "0..1 or MIDI 1..127; default 0.8" },
                } });
                writer_schema(&[
                    ("pulses", json!({ "type": "integer", "minimum": 0 })),
                    ("steps", json!({ "type": "integer", "minimum": 1, "maximum": 64 })),
                    ("rotate", json!({ "type": "integer" })),
                    ("pattern", json!({ "type": "string" })),
                    ("drum", json!({ "type": ["string", "integer"], "description": "Drum name or pitch, default kick" })),
                    ("step", json!({ "type": ["number", "string"], "description": "Beats or a note value, default 1/16" })),
                    ("bars", json!({ "type": "integer", "minimum": 1 })),
                    ("velocity", json!({ "type": "number", "description": "0..1 or MIDI 1..127; default 0.8" })),
                    ("accent", json!({ "type": "number" })),
                    ("gate", json!({ "type": "number" })),
                    ("layers", json!({ "type": "array", "items": layer })),
                ], &[])
            },
            call: write_euclid,
        },
        Tool {
            name: "write_melody",
            description: "Generate a melody in `key` (default C major) that follows a `contour` (arch, valley, rise, fall, wave, flat, random; default arch), steps more than it leaps (`max_leap` scale steps, default 4), repeats its first bar's rhythm as a motif, and ends on the tonic. With a `progression` (as in write_chords, with `beats_per_chord`) strong beats favour chord tones and it ends on the last chord's root. `bars` (default 4, or the progression's length), `density` 0..1 (0.5), `grid` (rhythm resolution, default 1/8), range `low`..`high` (note names or MIDI, default C4..G5; or `octave` for two octaves from its tonic), `seed` (same seed, same melody; change it for another take). Examples: {\"key\":\"A minor\",\"progression\":\"i VI III VII\",\"contour\":\"arch\",\"track\":\"Lead\",\"instrument\":\"lead\"}; {\"key\":\"D dorian\",\"bars\":2,\"density\":0.8,\"grid\":\"1/16\",\"contour\":\"wave\",\"seed\":7}. Target as in write_chords. One undoable step; returns the notes as text.",
            input_schema: || writer_schema(&[
                ("key", json!({ "type": "string" })),
                ("progression", json!({ "type": "string" })),
                ("beats_per_chord", json!({ "type": ["number", "string"] })),
                ("bars", json!({ "type": "integer", "minimum": 1 })),
                ("contour", json!({ "type": "string", "enum": CONTOURS })),
                ("density", json!({ "type": "number" })),
                ("grid", json!({ "type": ["number", "string"] })),
                ("low", json!({ "type": ["string", "integer"] })),
                ("high", json!({ "type": ["string", "integer"] })),
                ("octave", json!({ "type": "integer" })),
                ("max_leap", json!({ "type": "integer", "minimum": 1 })),
                ("seed", json!({ "type": "integer" })),
            ], &[]),
            call: write_melody,
        },
        Tool {
            name: "melodic_transform",
            description: "Rework a clip's line in one undoable step (the clip grows if the line does). `mode`: retrograde (the pitches backwards over the same rhythm; to mirror the notes in time use transform_notes' reverse); invert (mirror each pitch around `axis`, chromatically: a major third up becomes a major third down); invert_diatonic (mirror in `key`'s scale steps, so it stays in key: in C major around C4, E4 becomes A3); augment / diminish (time stretched by `factor` from the first note, default 2 / 0.5); sequence (the line plus `repeats` copies (default 3), each `period` later (default the line's length rounded up to a beat) and `steps` scale steps further (default -1, a falling sequence)); vary (a seeded variation: neighbour and passing tones, dropped offbeats; `amount` 0..1, default 0.4; `seed`; first and last notes kept). `axis` is a note name or MIDI pitch, default the clip's first note. Examples: {\"clip\":3,\"mode\":\"retrograde\"}; {\"clip\":3,\"mode\":\"invert_diatonic\",\"key\":\"A minor\",\"axis\":\"A4\"}; {\"clip\":3,\"mode\":\"sequence\",\"key\":\"C\",\"steps\":1,\"repeats\":2,\"period\":\"1 bar\"}; {\"clip\":3,\"mode\":\"vary\",\"amount\":0.6,\"seed\":2}.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"] },
                "mode": { "type": "string", "enum": MODES },
                "axis": { "type": ["string", "integer"] },
                "key": { "type": "string", "description": "For invert_diatonic, sequence and vary; default C major" },
                "factor": { "type": "number", "description": "augment / diminish" },
                "steps": { "type": "integer", "description": "sequence: scale steps per repeat" },
                "repeats": { "type": "integer", "minimum": 1, "maximum": 16 },
                "period": { "type": ["number", "string"], "description": "sequence: beats or \"1 bar\"" },
                "amount": { "type": "number" },
                "seed": { "type": "integer" },
            }, "required": ["clip", "mode"] }),
            call: melodic_transform,
        },
    ]
}

fn scale_of(key: &Key) -> Scale {
    Scale::new(key.tonic, key.scale.intervals)
}

fn pitch_arg(a: &Value, k: &str) -> Result<Option<u8>, String> {
    match a.get(k).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => notation::pitch_value(v)
            .map(Some)
            .map_err(|e| format!("`{k}`: {e}")),
    }
}

fn int_in(a: &Value, k: &str, default: i64, lo: i64, hi: i64) -> Result<i64, String> {
    let v = args::opt_i64(a, k)?.unwrap_or(default);
    if (lo..=hi).contains(&v) {
        Ok(v)
    } else {
        Err(format!("`{k}` = {v} must be {lo}..{hi}"))
    }
}

/// One euclidean layer: (drum pitch, pattern, velocity).
fn layer(a: &Value, defaults: &Value) -> Result<(u8, Vec<bool>, f32), String> {
    let get = |k: &str| a.get(k).filter(|v| !v.is_null()).or(defaults.get(k));
    let drum = match get("drum").filter(|v| !v.is_null()) {
        Some(v) => notation::pitch_value(v).map_err(|e| format!("`drum`: {e}"))?,
        None => 36,
    };
    let (mut k, mut n, mut r) = (None, None, 0i64);
    if let Some(name) = a.get("pattern").and_then(Value::as_str) {
        let (pk, pn, pr) = euclid::named(name).ok_or_else(|| {
            let names: Vec<&str> = euclid::NAMED.iter().map(|e| e.0).collect();
            format!("unknown pattern `{name}`: one of {}", names.join(", "))
        })?;
        (k, n, r) = (Some(pk as i64), Some(pn as i64), pr as i64);
    }
    if let Some(v) = args::opt_i64(a, "pulses")? {
        k = Some(v);
    }
    if let Some(v) = args::opt_i64(a, "steps")? {
        n = Some(v);
    }
    let steps = n.unwrap_or(16);
    if !(1..=64).contains(&steps) {
        return Err(format!("`steps` = {steps} must be 1..64"));
    }
    let pulses = k.ok_or("give `pulses` (with `steps`) or a `pattern`")?;
    if !(0..=steps).contains(&pulses) {
        return Err(format!(
            "`pulses` = {pulses} must be 0..{steps} (the steps)"
        ));
    }
    r += args::opt_i64(a, "rotate")?.unwrap_or(0);
    let velocity = match get("velocity").filter(|v| !v.is_null()) {
        Some(v) => {
            let n = v
                .as_f64()
                .filter(|n| n.is_finite())
                .ok_or_else(|| format!("`velocity`: a number 0..1 or 1..127, got {v}"))?;
            crate::notation::velocity_value(n).map_err(|e| format!("`velocity`: {e}"))?
        }
        None => 0.8,
    };
    Ok((
        drum,
        euclid::pattern(pulses as usize, steps as usize, r as i32),
        velocity as f32,
    ))
}

fn write_euclid(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let bpb = bpb_of(ctx);
    let step = length_arg(a, "step", bpb)?.unwrap_or(0.25);
    if !(step > 0.0 && step <= 16.0) {
        return Err("`step` must be above 0 and at most 16 beats".into());
    }
    let bars = int_in(a, "bars", 4, 1, 64)? as f64;
    let accent = args::in_range("accent", args::f64_or(a, "accent", 0.15)?, 0.0, 1.0)? as f32;
    let gate = args::in_range("gate", args::f64_or(a, "gate", 0.5)?, 0.05, 1.0)?;
    let span = bars * bpb;
    let layers: Vec<(u8, Vec<bool>, f32)> = match a.get("layers").filter(|v| !v.is_null()) {
        Some(Value::Array(ls)) if !ls.is_empty() => ls
            .iter()
            .enumerate()
            .map(|(i, l)| layer(l, a).map_err(|e| format!("layer {}: {e}", i + 1)))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("`layers` must be a non-empty array of layer objects".into()),
        None => vec![layer(a, &Value::Null)?],
    };
    let mut notes: Vec<NoteSpec> = Vec::new();
    let mut grids = Vec::new();
    for (drum, pat, vel) in &layers {
        let cycle = pat.len() as f64 * step;
        let cycles = (span / cycle).ceil() as usize;
        notes.extend(
            euclid::notes(pat, *drum, step, cycles, *vel, accent, gate)
                .into_iter()
                .filter(|n| n.start < span - 1e-9),
        );
        grids.push(json!({
            "drum": pitch::name(*drum),
            "pitch": drum,
            "grid": euclid::grid(pat),
            "hits": pat.iter().filter(|&&h| h).count(),
            "steps": pat.len(),
        }));
    }
    notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
    let mut out = place(ctx, a, notes, span, "Euclid", drum_kit())?;
    out["layers"] = json!(grids);
    Ok(out)
}

fn write_melody(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let key = key_arg(a)?;
    let bpb = bpb_of(ctx);
    let mut chords = Vec::new();
    let mut names = Vec::new();
    let mut length = None;
    if args::has(a, "progression") {
        let (sp, n) = spans(a, &key, bpb)?;
        chords = sp
            .iter()
            .map(|s| {
                let mut pcs = vec![s.chord.root];
                pcs.extend(
                    s.chord
                        .intervals
                        .iter()
                        .map(|i| (s.chord.root + i) % 12)
                        .filter(|pc| *pc != s.chord.root),
                );
                ChordSpan {
                    start: s.start,
                    pitch_classes: pcs,
                }
            })
            .collect();
        names = n;
        length = Some(total(&sp));
    }
    let length = match args::opt_i64(a, "bars")? {
        Some(_) => int_in(a, "bars", 4, 1, 64)? as f64 * bpb,
        None => length.unwrap_or(4.0 * bpb),
    };
    let (mut low, mut high) = (60u8, 79u8);
    if let Some(o) = args::opt_i64(a, "octave")? {
        let o = int_in(a, "octave", o, 0, 7)?;
        low = ((o + 1) * 12) as u8 + key.tonic;
        high = (low as i32 + 24).min(127) as u8;
    }
    low = pitch_arg(a, "low")?.unwrap_or(low);
    high = pitch_arg(a, "high")?.unwrap_or(high);
    if low >= high {
        return Err(format!(
            "`low` ({}) must be below `high` ({})",
            pitch::name(low),
            pitch::name(high)
        ));
    }
    let mut p = melody::Params::new(scale_of(&key), length);
    p.low = low;
    p.high = high;
    p.beats_per_bar = bpb;
    p.chords = chords;
    p.contour = Contour::parse(args::opt_str(a, "contour")?.unwrap_or("arch"))?;
    p.density = args::in_range("density", args::f64_or(a, "density", 0.5)?, 0.0, 1.0)?;
    p.grid = length_arg(a, "grid", bpb)?.unwrap_or(0.5);
    if !(p.grid >= 1.0 / 32.0 && p.grid <= bpb) {
        return Err("`grid` must be between 1/128 note and a bar".into());
    }
    p.max_leap = int_in(a, "max_leap", 4, 1, 14)? as i32;
    p.seed = args::opt_u64(a, "seed")?.unwrap_or(ctx.session.revision());
    let notes = melody::generate(&p)?;
    let text = format_notes(&notes);
    let mut out = place(ctx, a, notes, length, "Melody", None)?;
    out["key"] = json!(key.name());
    out["seed"] = json!(p.seed);
    out["range"] = json!([pitch::name(low), pitch::name(high)]);
    out["text"] = json!(text);
    if !names.is_empty() {
        out["chords"] = json!(names);
    }
    Ok(out)
}

const MODES: &[&str] = &[
    "retrograde",
    "invert",
    "invert_diatonic",
    "augment",
    "diminish",
    "sequence",
    "vary",
];

fn melodic_transform(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mode = args::str(a, "mode")?.to_string();
    let axis = pitch_arg(a, "axis")?;
    let scale = scale_of(&key_arg(a)?);
    let bpb = bpb_of(ctx);
    let p = ctx.session.project();
    let clip = resolve::clip_arg(p, a, "clip")?;
    let mut notes = specs(midi_notes(p, clip)?);
    if notes.is_empty() {
        return Err("the clip has no notes".into());
    }
    let first = notes
        .iter()
        .min_by(|x, y| x.start.total_cmp(&y.start).then(x.pitch.cmp(&y.pitch)))
        .cloned()
        .unwrap();
    match mode.as_str() {
        "retrograde" => transform::retrograde_pitches(&mut notes),
        "invert" => transform::invert_chromatic(&mut notes, axis.unwrap_or(first.pitch))?,
        "invert_diatonic" => {
            transform::invert_diatonic(&mut notes, &scale, axis.unwrap_or(first.pitch))?
        }
        "augment" | "diminish" => {
            let default = if mode == "augment" { 2.0 } else { 0.5 };
            transform::augment(&mut notes, args::f64_or(a, "factor", default)?, first.start)?
        }
        "sequence" => {
            let end = notes.iter().map(|n| n.start + n.length).fold(0.0, f64::max);
            let period = length_arg(a, "period", bpb)?
                .unwrap_or_else(|| (end - first.start).ceil().max(1.0));
            let repeats = int_in(a, "repeats", 3, 1, 16)? as usize;
            let steps = int_in(a, "steps", -1, -14, 14)? as i32;
            notes = transform::sequence(&notes, &scale, steps, repeats, period)?;
        }
        "vary" => {
            let amount = args::in_range("amount", args::f64_or(a, "amount", 0.4)?, 0.0, 1.0)?;
            let seed = args::opt_u64(a, "seed")?.unwrap_or(ctx.session.revision());
            notes = transform::vary(&notes, &scale, amount, seed);
        }
        m => return Err(format!("unknown mode `{m}`: one of {}", MODES.join(", "))),
    }
    let end = notes.iter().map(|n| n.start + n.length).fold(0.0, f64::max);
    let mut plan = Plan::new(ctx);
    plan.push(Command::SetNotes {
        clip,
        notes: notes.clone(),
    })?;
    let grown = grow(&mut plan, clip, end)?;
    plan.commit(ctx)?;
    let mut out = json!({
        "clip": clip,
        "mode": mode,
        "notes": notes.len(),
        "text": format_notes(&notes),
    });
    if let Some(l) = grown {
        out["clip_length"] = json!(l);
    }
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn euclid_layers_in_one_clip_and_one_undo() {
        let mut s = Studio::new();
        let v = s.ok(
            "write_euclid",
            json!({ "pattern": "tresillo", "bars": 1, "track": "Perc", "instrument": "basic" }),
        );
        assert_eq!(v["layers"][0]["grid"], "x..x..x.");
        assert_eq!(v["notes"], 6, "two cycles of 8 sixteenths in a 4/4 bar");
        let v = s.ok(
            "write_euclid",
            json!({ "track": "Perc", "bars": 2, "layers": [
                { "drum": "kick", "pulses": 4, "steps": 16 },
                { "drum": "chh", "pulses": 7, "steps": 12, "rotate": 1 },
            ] }),
        );
        assert_eq!(v["layers"][0]["grid"], "x...x...x...x...");
        assert_eq!(v["layers"][1]["hits"], 7);
        // 8 kicks; hats: 32 sixteenths hold 2 full cycles of 12 and 8 steps of a third.
        assert!(v["notes"].as_u64().unwrap() > 8 + 14);
        assert_eq!(s.project().tracks.len(), 1);
        let clips = s.project().clips.len();
        s.ok("undo", json!({}));
        assert_eq!(s.project().clips.len(), clips - 1);
        assert!(s
            .call("write_euclid", json!({ "pulses": 9, "steps": 8 }))
            .is_err());
        assert!(s
            .call("write_euclid", json!({ "pattern": "polka" }))
            .is_err());
    }

    #[test]
    fn euclid_velocity_takes_unit_and_midi_scales() {
        let mut s = Studio::new();
        let v = s.ok(
            "write_euclid",
            json!({ "pattern": "tresillo", "bars": 1, "track": "Perc", "instrument": "basic",
                    "velocity": 100, "accent": 0 }),
        );
        let clip = v["clip"].as_u64().unwrap();
        let notes = |s: &Studio, clip: u64| match &s.project().clip(clip).unwrap().content {
            studio_core::ClipContent::Midi { notes } => notes.clone(),
            _ => panic!(),
        };
        assert!(!notes(&s, clip).is_empty());
        assert!(
            notes(&s, clip)
                .iter()
                .all(|n| (n.velocity as f64 - 100.0 / 127.0).abs() < 1e-6),
            "{:?}",
            notes(&s, clip)
        );
        let v = s.ok(
            "write_euclid",
            json!({ "track": "Perc", "bars": 2, "accent": 0, "layers": [
                { "drum": "kick", "pulses": 4, "steps": 16, "velocity": 0.5 },
                { "drum": "chh", "pulses": 7, "steps": 12, "rotate": 1, "velocity": 64 },
            ] }),
        );
        let clip = v["clip"].as_u64().unwrap();
        let ns = notes(&s, clip);
        assert!(ns
            .iter()
            .any(|n| n.pitch == 36 && (n.velocity - 0.5).abs() < 1e-6));
        assert!(ns
            .iter()
            .any(|n| n.pitch == 42 && (n.velocity as f64 - 64.0 / 127.0).abs() < 1e-6));
        for bad in [128, -1] {
            let e = s
                .call(
                    "write_euclid",
                    json!({ "pattern": "tresillo", "velocity": bad }),
                )
                .unwrap_err();
            assert!(e.contains("0..1 or 1..127"), "{bad}: {e}");
        }
    }

    #[test]
    fn melody_follows_key_and_progression() {
        let mut s = Studio::new();
        let v = s.ok(
            "write_melody",
            json!({ "key": "A minor", "progression": "i VI III VII", "seed": 5, "track": "Lead", "instrument": "basic" }),
        );
        assert_eq!(v["chords"], json!(["Am", "F", "C", "G"]));
        assert_eq!(v["length"], 16.0);
        let clip = v["clip"].as_u64().unwrap();
        let notes = s.ok("get_notes", json!({ "clip": clip }));
        let text = notes["text"].as_str().unwrap().to_string();
        assert!(!text.contains('#') && !text.contains('b'), "{text}");
        // Same seed, same melody.
        let w = s.ok(
            "write_melody",
            json!({ "key": "A minor", "progression": "i VI III VII", "seed": 5, "clip": clip }),
        );
        assert_eq!(w["text"], v["text"]);
        assert!(s
            .call("write_melody", json!({ "low": "C5", "high": "C4" }))
            .is_err());
        assert!(s
            .call("write_melody", json!({ "contour": "zigzag" }))
            .is_err());
    }

    #[test]
    fn transforms_retrograde_and_invert() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic" }),
        );
        let v = s.ok(
            "add_clip",
            json!({ "track": "Lead", "instrument": "basic", "notes": "C4 D4 E4 G4" }),
        );
        let clip = v["clip"].as_u64().unwrap();
        let r = s.ok(
            "melodic_transform",
            json!({ "clip": clip, "mode": "retrograde" }),
        );
        assert!(
            r["text"].as_str().unwrap().starts_with("G4 E4 D4 C4"),
            "{r}"
        );
        let d = s.ok(
            "melodic_transform",
            json!({ "clip": clip, "mode": "invert_diatonic", "key": "C", "axis": "C4" }),
        );
        assert!(
            d["text"].as_str().unwrap().starts_with("F3 A3 B3 C4"),
            "{d}"
        );
        let c = s.ok(
            "melodic_transform",
            json!({ "clip": clip, "mode": "invert", "axis": 60 }),
        );
        let t = c["text"].as_str().unwrap();
        assert!(t.starts_with("G4 ") && t.contains(" C4"), "{c}");
        s.ok("undo", json!({}));
        let back = s.ok("get_notes", json!({ "clip": clip }));
        assert!(back["text"].as_str().unwrap().starts_with("F3 A3 B3 C4"));
        assert!(s
            .call(
                "melodic_transform",
                json!({ "clip": clip, "mode": "shuffle" })
            )
            .is_err());
    }

    #[test]
    fn augments_sequences_and_varies() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic" }),
        );
        let v = s.ok(
            "add_clip",
            json!({ "track": "Lead", "notes": "C4:1/8 E4 D4" }),
        );
        let clip = v["clip"].as_u64().unwrap();
        let q = s.ok(
            "melodic_transform",
            json!({ "clip": clip, "mode": "sequence", "key": "C", "steps": 1, "repeats": 3, "period": "1 bar" }),
        );
        assert_eq!(q["notes"], 12);
        let t = q["text"].as_str().unwrap();
        assert!(
            t.contains("F4") && t.contains("G4") && !t.contains('#'),
            "{t}"
        );
        let a = s.ok(
            "melodic_transform",
            json!({ "clip": clip, "mode": "augment" }),
        );
        assert_eq!(
            a["clip_length"], 28.0,
            "13.5 beats doubled, up to whole bars"
        );
        s.ok("undo", json!({}));
        let back = s.ok("get_notes", json!({ "clip": clip }));
        assert_eq!(back["text"], q["text"]);
        let v1 = s.ok(
            "melodic_transform",
            json!({ "clip": clip, "mode": "vary", "amount": 1.0, "seed": 4 }),
        );
        assert_ne!(v1["text"], q["text"]);
        assert!(s
            .call(
                "melodic_transform",
                json!({ "clip": clip, "mode": "augment", "factor": 0 })
            )
            .is_err());
    }
}
