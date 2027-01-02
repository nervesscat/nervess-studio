//! Harmony tools on [`studio_music::harmony`]: name the chords a clip (or a set of pitches)
//! spells, add a diatonic harmony line to a melody, and re-voice chords already written.

use crate::notation::{self, format_position, length_arg, specs, Bars};
use crate::theory::chord::Chord;
use crate::theory::progression::roman_label;
use crate::theory::scale::{parse_key, Key};
use crate::tools::music::{key_arg, rewrite};
use crate::tools::notes::midi_notes;
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_music::harmony::{self, ChordGuess};
use studio_music::voicing::{self, Revoice};
use studio_music::Scale;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "name_chords",
            description: "Name the chords in a clip, span by span (`per`, default one bar; \"2 beats\", 2, \"1/2\"), weighting notes by how long they sound; neighbouring spans with the same chord merge. With `key`, each chord also gets its roman numeral. Or give `pitches` (note names or MIDI: [\"E3\",\"G3\",\"C4\"]) to name one chord, with its runners-up. Read-only. Examples: {\"clip\":4,\"key\":\"A minor\"} -> [{\"at\":\"1.1\",\"chord\":\"Am\",\"roman\":\"i\"},...]; {\"pitches\":[\"B3\",\"D4\",\"F4\",\"A4\"]} -> Bm7b5.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"] },
                "per": { "type": ["number", "string"], "description": "Span length; default one bar" },
                "key": { "type": "string" },
                "pitches": { "type": "array", "items": { "type": ["string", "integer"] } },
            } }),
            call: name_chords,
        },
        Tool {
            name: "harmonize",
            description: "Add diatonic harmony to a clip's melody in one undoable step: for each of `intervals` (scale steps; 2 a third above, -2 a third below, 4 a fifth, 5 a sixth above, -5 a sixth below, 7 an octave; or words \"3rd above\", \"6th below\", \"octave\") a copy of every note moved that many steps in `key`'s scale (default C major), a little softer. Only notes matching `pitch_min` (default all) are harmonised, so a bass line under a melody can be left alone. Examples: {\"clip\":3,\"key\":\"G major\",\"intervals\":[2]}; {\"clip\":3,\"key\":\"D minor\",\"intervals\":[\"3rd below\",\"6th below\"]}.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"] },
                "key": { "type": "string" },
                "intervals": { "type": "array", "items": { "type": ["integer", "string"] } },
                "pitch_min": { "type": ["integer", "string"] },
            }, "required": ["clip"] }),
            call: harmonize,
        },
        Tool {
            name: "revoice_chords",
            description: "Re-voice the chords already in a clip (notes that start together are a chord), keeping rhythm, lengths and velocities, in one undoable step. `voicing`: invert_up (lowest note up an octave), invert_down (highest down), drop2 / drop3 (the 2nd / 3rd voice from the top down an octave: the jazz guitar and piano voicings), close (within an octave), spread (close, then every other voice up an octave), voice_lead (each chord to the inversion nearest the one before, so the parts move by steps). `times` repeats it (invert_up twice is the second inversion). Examples: {\"clip\":2,\"voicing\":\"voice_lead\"}; {\"clip\":2,\"voicing\":\"drop2\"}; {\"clip\":2,\"voicing\":\"invert_up\",\"times\":2}.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"] },
                "voicing": { "type": "string", "enum": voicing::MODES },
                "times": { "type": "integer", "minimum": 1, "maximum": 8 },
            }, "required": ["clip", "voicing"] }),
            call: revoice_chords,
        },
    ]
}

fn revoice_chords(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let mode = Revoice::parse(args::str(a, "voicing")?)?;
    let times = args::opt_u64(a, "times")?.unwrap_or(1);
    if !(1..=8).contains(&times) {
        return Err(format!("`times` = {times} must be 1..8"));
    }
    let mut chords = 0;
    let mut out = rewrite(ctx, a, |notes| {
        chords = voicing::chords(notes).len();
        for _ in 0..times {
            voicing::revoice(notes, mode)?;
        }
        Ok(())
    })?;
    out["chords"] = json!(chords);
    Ok(out)
}

fn chord_of(g: &ChordGuess, flats: bool) -> Chord {
    let mut c = Chord::new(g.root, g.suffix).unwrap_or_else(|| Chord::new(g.root, "").unwrap());
    c.bass = g.bass;
    c.flats = flats;
    c
}

fn describe(g: &ChordGuess, key: Option<&Key>) -> Value {
    let flats = key.is_some_and(|k| k.prefers_flats());
    let c = chord_of(g, flats);
    let mut v = json!({
        "chord": c.name(),
        "notes": c.note_names(),
        "fit": (g.fit * 100.0).round() / 100.0,
    });
    if let Some(k) = key {
        let root = g.root as i32 + 60;
        if k.contains(root) && k.len() == 7 {
            let (d, _) = k.degree_of(root);
            v["roman"] = json!(roman_label(d.rem_euclid(7) as usize, &c));
        }
    }
    v
}

fn name_chords(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let key = match args::opt_str(a, "key")? {
        Some(k) => Some(parse_key(k)?),
        None => None,
    };
    if let Some(ps) = a.get("pitches").filter(|v| !v.is_null()) {
        let ps = ps.as_array().ok_or("`pitches` must be an array")?;
        let pitches: Vec<u8> = ps
            .iter()
            .map(notation::pitch_value)
            .collect::<Result<_, _>>()?;
        if pitches.is_empty() {
            return Err("`pitches` is empty".into());
        }
        let mut w = [0.0; 12];
        for p in &pitches {
            w[(p % 12) as usize] = 1.0;
        }
        let ranked = harmony::rank(&w, pitches.iter().min().map(|p| p % 12));
        let best = ranked.first().ok_or("no chord")?;
        let mut out = describe(best, key.as_ref());
        out["alternatives"] = json!(ranked
            .iter()
            .skip(1)
            .take(3)
            .map(|g| chord_of(g, false).name())
            .collect::<Vec<_>>());
        return Ok(out);
    }
    let p = ctx.session.project();
    let clip = resolve::clip_arg(p, a, "clip")?;
    let ruler = Bars::in_clip(p, p.clip(clip).map_or(0.0, |c| c.start));
    let bpb = ruler.len_at(0.0);
    let notes = specs(midi_notes(p, clip)?);
    let length = p
        .clip(clip)
        .map(|c| c.length)
        .unwrap_or(0.0)
        .max(notes.iter().map(|n| n.start + n.length).fold(0.0, f64::max));
    let per = length_arg(a, "per", bpb)?.unwrap_or(bpb);
    if !(per >= 0.25) {
        return Err("`per` must be at least a sixteenth (0.25 beats)".into());
    }
    let segs: Vec<Value> = harmony::segments(&notes, per, length)
        .into_iter()
        .map(|s| {
            let mut v = match &s.chord {
                Some(g) => describe(g, key.as_ref()),
                None => json!({ "chord": null }),
            };
            v["at"] = json!(format_position(s.start, &ruler));
            v["start"] = json!(s.start);
            v["length"] = json!(s.length);
            v
        })
        .collect();
    let symbols: Vec<Value> = segs.iter().map(|s| s["chord"].clone()).collect();
    Ok(json!({ "clip": clip, "chords": segs, "progression": symbols }))
}

fn interval_arg(v: &Value) -> Result<i32, String> {
    if let Some(n) = v.as_i64() {
        if n == 0 || n.abs() > 14 {
            return Err(format!("interval {n} must be -14..14 scale steps, not 0"));
        }
        return Ok(n as i32);
    }
    let s = v
        .as_str()
        .ok_or("each interval is a number of scale steps or words like \"3rd above\"")?
        .trim()
        .to_ascii_lowercase();
    let below = s.contains("below") || s.contains("under") || s.starts_with('-');
    let size = if s.contains("oct") {
        8
    } else {
        s.chars()
            .filter(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<i32>()
            .map_err(|_| format!("cannot read interval {s:?}: try \"3rd above\" or -2"))?
    };
    if !(2..=15).contains(&size) {
        return Err(format!("interval {s:?}: a 2nd to a 15th"));
    }
    Ok(if below { -(size - 1) } else { size - 1 })
}

fn harmonize(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let key = key_arg(a)?;
    let scale = Scale::new(key.tonic, key.scale.intervals);
    let steps: Vec<i32> = match a.get("intervals").filter(|v| !v.is_null()) {
        None => vec![2],
        Some(Value::Array(v)) if !v.is_empty() => {
            v.iter().map(interval_arg).collect::<Result<_, _>>()?
        }
        Some(_) => return Err("`intervals` must be a non-empty array".into()),
    };
    let min = match a.get("pitch_min").filter(|v| !v.is_null()) {
        Some(v) => notation::pitch_value(v)?,
        None => 0,
    };
    let mut added = 0usize;
    let mut out = rewrite(ctx, a, |notes| {
        let melody: Vec<_> = notes.iter().filter(|n| n.pitch >= min).cloned().collect();
        if melody.is_empty() {
            return Err(format!("no notes at or above MIDI {min} to harmonise"));
        }
        for s in &steps {
            let line = harmony::harmony_line(&melody, &scale, *s);
            added += line.len();
            notes.extend(line);
        }
        notes.sort_by(|x, y| x.start.total_cmp(&y.start).then(x.pitch.cmp(&y.pitch)));
        notes.dedup_by(|x, y| x.pitch == y.pitch && (x.start - y.start).abs() < 1e-9);
        Ok(())
    })?;
    out["added"] = json!(added);
    out["key"] = json!(key.name());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn names_a_progression_and_single_chords() {
        let mut s = Studio::new();
        let v = s.ok(
            "write_chords",
            json!({ "key": "A minor", "progression": "i VI III VII", "track": "Keys", "instrument": "basic" }),
        );
        let clip = v["clip"].as_u64().unwrap();
        let n = s.ok("name_chords", json!({ "clip": clip, "key": "A minor" }));
        // Voice-led chords come out in inversions, which name as slash chords.
        let roots: Vec<&str> = n["progression"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_str().unwrap().split('/').next().unwrap())
            .collect();
        assert_eq!(roots, ["Am", "F", "C", "G"], "{n}");
        assert_eq!(n["chords"][0]["roman"], "i");
        assert_eq!(n["chords"][1]["roman"], "VI");
        assert_eq!(n["chords"][2]["at"], "3.1");
        let one = s.ok(
            "name_chords",
            json!({ "pitches": ["B3", "D4", "F4", "A4"] }),
        );
        assert_eq!(one["chord"], "Bm7b5");
        let slash = s.ok("name_chords", json!({ "pitches": [64, 67, 72] }));
        assert_eq!(slash["chord"], "C/E");
        assert!(s.call("name_chords", json!({ "pitches": [] })).is_err());
    }

    #[test]
    fn harmonizes_in_key_as_one_step() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic" }),
        );
        let v = s.ok(
            "add_clip",
            json!({ "track": "Lead", "notes": "G4 A4 B4 C5" }),
        );
        let clip = v["clip"].as_u64().unwrap();
        let h = s.ok(
            "harmonize",
            json!({ "clip": clip, "key": "G major", "intervals": ["3rd above", -5] }),
        );
        assert_eq!(h["added"], 8);
        assert_eq!(h["notes"], 12);
        let t = h["text"].as_str().unwrap();
        assert!(t.contains("[B3 B4]") && t.contains("[E4 E5]"), "{t}");
        assert!(
            t.contains("G4") && t.contains("C5"),
            "the melody stays: {t}"
        );
        s.ok("undo", json!({}));
        assert_eq!(
            s.ok("get_notes", json!({ "clip": clip }))["text"],
            "G4 A4 B4 C5"
        );
        assert!(s
            .call(
                "harmonize",
                json!({ "clip": clip, "intervals": ["sideways"] })
            )
            .is_err());
    }

    #[test]
    fn revoices_a_chord_clip_in_one_step() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic" }),
        );
        let v = s.ok(
            "add_clip",
            json!({ "track": "Keys", "notes": "[C4 E4 G4 B4]:4 [F4 A4 C5 E5]:4" }),
        );
        let clip = v["clip"].as_u64().unwrap();
        let d = s.ok(
            "revoice_chords",
            json!({ "clip": clip, "voicing": "drop2" }),
        );
        assert_eq!(d["chords"], 2);
        assert!(
            d["text"].as_str().unwrap().starts_with("[G3 C4 E4 B4]"),
            "{d}"
        );
        let l = s.ok(
            "revoice_chords",
            json!({ "clip": clip, "voicing": "voice_lead" }),
        );
        assert!(!l["text"].as_str().unwrap().contains("E5"), "{l}");
        s.ok("undo", json!({}));
        s.ok("undo", json!({}));
        assert_eq!(
            s.ok("get_notes", json!({ "clip": clip }))["text"],
            "[C4 E4 G4 B4]:4 [F4 A4 C5 E5]"
        );
        assert!(s
            .call(
                "revoice_chords",
                json!({ "clip": clip, "voicing": "cluster" })
            )
            .is_err());
    }
}
