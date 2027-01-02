//! `write_fill`: a drum fill written into an existing drum part, in one undo step. The fill
//! replaces what the drums play over its span (the kick on the fill's first beat stays, so the
//! groove still lands), lands a crash on the next downbeat, and goes where you say: at a
//! position, or into the last bar(s) before each named section.

use crate::notation::{format_position, length_arg, position_arg, specs, Bars};
use crate::plan::{reply, Plan};
use crate::tools::notes::midi_notes;
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, Id, NoteSpec, Project};

pub const STYLES: &[&str] = &["roll", "build", "toms", "stop", "half"];

const KICK: u8 = 36;
const SNARE: u8 = 38;
const CRASH: u8 = 49;
const HIGH_TOM: u8 = 48;
const MID_TOM: u8 = 45;
const LOW_TOM: u8 = 41;
const HAT: u8 = 42;

fn hit(pitch: u8, start: f64, velocity: f64) -> NoteSpec {
    NoteSpec {
        pitch,
        start,
        length: 0.125,
        velocity: velocity.clamp(0.05, 1.0) as f32,
    }
}

/// The fill's notes over `len` beats from 0.
pub fn fill_notes(style: &str, len: f64) -> Result<Vec<NoteSpec>, String> {
    let mut out = Vec::new();
    match style {
        // Even 16th snares, getting louder.
        "roll" => {
            let mut t = 0.0;
            while t < len - 1e-9 {
                out.push(hit(SNARE, t, 0.45 + 0.55 * t / len));
                t += 0.25;
            }
        }
        // 8ths, then 16ths, then 32nds: the riser before a drop.
        "build" => {
            let mut t = 0.0;
            while t < len - 1e-9 {
                let x = t / len;
                out.push(hit(SNARE, t, 0.3 + 0.7 * x));
                t += if x < 0.5 {
                    0.5
                } else if x < 0.75 {
                    0.25
                } else {
                    0.125
                };
            }
        }
        // Down the toms in 16ths, four hits each, with a snare on each change.
        "toms" => {
            let toms = [SNARE, HIGH_TOM, MID_TOM, LOW_TOM];
            let steps = (len / 0.25).round().max(1.0) as usize;
            for i in 0..steps {
                let part = (i * toms.len() / steps).min(toms.len() - 1);
                out.push(hit(
                    toms[part],
                    i as f64 * 0.25,
                    0.7 + 0.3 * (i % 4 == 0) as u8 as f64,
                ));
            }
        }
        // Everything drops out: the space before the downbeat.
        "stop" => {}
        // Half-time: kick on one, snare on three of each bar, hats in 8ths.
        "half" => {
            let mut t = 0.0;
            while t < len - 1e-9 {
                let beat = t % 4.0;
                if beat.abs() < 1e-9 {
                    out.push(hit(KICK, t, 0.9));
                }
                if (beat - 2.0).abs() < 1e-9 {
                    out.push(hit(SNARE, t, 0.9));
                }
                out.push(hit(HAT, t, 0.5));
                t += 0.5;
            }
        }
        _ => {
            return Err(format!(
                "unknown fill style {style:?}; styles: {}",
                STYLES.join(", ")
            ))
        }
    }
    Ok(out)
}

/// Where the fills go: every `at` position, or the span ending at each marker in `before`.
fn starts(p: &Project, a: &Value, len: f64, ruler: &Bars) -> Result<Vec<f64>, String> {
    if let Some(at) = position_arg(a, "at", ruler)? {
        return Ok(vec![at]);
    }
    let Some(before) = a.get("before").filter(|v| !v.is_null()) else {
        return Err("give `at` (a position such as \"8.1\") or `before` (section names)".into());
    };
    let names: Vec<&str> = match before {
        Value::String(s) => vec![s.as_str()],
        Value::Array(v) => v.iter().filter_map(Value::as_str).collect(),
        _ => return Err("`before`: a section name or a list of them".into()),
    };
    let mut out = Vec::new();
    for n in names {
        let found: Vec<f64> = p
            .markers
            .iter()
            .filter(|m| m.name.eq_ignore_ascii_case(n.trim()))
            .map(|m| m.beat - len)
            .filter(|b| *b >= 0.0)
            .collect();
        if found.is_empty() {
            return Err(format!(
                "no section {n:?} with room before it; sections: {}",
                p.markers
                    .iter()
                    .map(|m| format!("{:?}", m.name))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        out.extend(found);
    }
    out.sort_by(f64::total_cmp);
    out.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    Ok(out)
}

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "write_fill",
        description: "Write a drum fill into a drum track's part, in ONE undo step: over the fill's span the drums' notes are replaced (the kick on the fill's first beat stays), and a crash lands on the next downbeat (`crash`, default true) when a clip is there. `style`: roll (16th snares getting louder), build (8ths -> 16ths -> 32nds, a riser before a drop), toms (down the toms), stop (silence: everything drops out), half (half-time kick/snare/hats). `length` (default 1 bar; \"2 beats\", \"2 bars\"). Where: `at` a position (\"8.1\", beats) or `before` a section name (or list): the span ending where each marker of that name starts. `track` default \"Drums\". Example: {\"before\": [\"Drop\", \"Chorus\"], \"style\": \"build\", \"length\": \"2 bars\"}.",
        input_schema: || {
            json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"], "description": "Default \"Drums\"" },
                "style": { "type": "string", "enum": STYLES },
                "at": { "type": ["number", "string"], "description": "Where the fill starts" },
                "before": { "type": ["string", "array"], "items": { "type": "string" }, "description": "Section name(s): the fill ends where each starts" },
                "length": { "type": ["number", "string"], "description": "Default 1 bar" },
                "crash": { "type": "boolean" }
            }, "required": ["style"] })
        },
        call: write_fill,
    }]
}

/// The MIDI clip on `track` that plays at `beat`.
fn clip_at(p: &Project, track: Id, beat: f64) -> Option<Id> {
    p.clips
        .iter()
        .filter(|c| c.track == track && midi_notes(p, c.id).is_ok())
        .find(|c| beat >= c.start - 1e-9 && beat < c.start + c.length - 1e-9)
        .map(|c| c.id)
}

fn write_fill(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let ruler = Bars::of(p);
    // A bar of the meter where the fill goes: at `at`, or just before the first section named.
    let place = match position_arg(a, "at", &ruler)? {
        Some(at) => at,
        None => (starts(p, a, 0.0, &ruler)?.first().copied().unwrap_or(0.0) - 1e-3).max(0.0),
    };
    let bpb = ruler.len_at(place);
    let track = resolve::track(p, a.get("track").unwrap_or(&json!("Drums")))?;
    let style = args::str(a, "style")?;
    let len = length_arg(a, "length", bpb)?.unwrap_or(bpb);
    if !(0.25..=8.0 * bpb).contains(&len) {
        return Err("`length` must be a 16th to 8 bars".into());
    }
    let crash = args::bool_or(a, "crash", true)?;
    let fill = fill_notes(style, len)?;
    let at = starts(p, a, len, &ruler)?;

    let mut plan = Plan::new(ctx);
    let mut out = Vec::new();
    for &s in &at {
        let e = s + len;
        let q = plan.project();
        // Every clip the span crosses loses its notes there (but the kick on the first beat).
        let crossed: Vec<(Id, f64)> = q
            .clips
            .iter()
            .filter(|c| c.track == track && c.start < e - 1e-9 && c.start + c.length > s + 1e-9)
            .filter(|c| midi_notes(q, c.id).is_ok())
            .map(|c| (c.id, c.start))
            .collect();
        let mut removed = 0;
        let host = clip_at(q, track, s);
        for &(clip, start) in &crossed {
            let notes = specs(midi_notes(plan.project(), clip)?);
            let before = notes.len();
            let mut kept: Vec<NoteSpec> = notes
                .into_iter()
                .filter(|n| {
                    let t = start + n.start;
                    t < s - 1e-9
                        || t >= e - 1e-9
                        || (n.pitch == KICK && (t - s).abs() < 1e-6 && style != "stop")
                })
                .collect();
            removed += before - kept.len();
            if Some(clip) == host {
                kept.extend(fill.iter().map(|n| NoteSpec {
                    start: s - start + n.start,
                    ..*n
                }));
            }
            kept.sort_by(|x, y| x.start.total_cmp(&y.start).then(x.pitch.cmp(&y.pitch)));
            plan.push(Command::SetNotes { clip, notes: kept })?;
        }
        let clip = match host {
            Some(c) => c,
            None => {
                let c = plan.create(Command::AddMidiClip {
                    track,
                    start: s,
                    length: len,
                    name: Some(format!("Fill {style}")),
                })?;
                plan.push(Command::AddNotes {
                    clip: c,
                    notes: fill.clone(),
                })?;
                c
            }
        };
        let mut crashed = false;
        if crash && style != "half" {
            if let Some(c) = clip_at(plan.project(), track, e) {
                let start = plan.project().clip(c).map_or(0.0, |c| c.start);
                let mut notes = specs(midi_notes(plan.project(), c)?);
                if !notes
                    .iter()
                    .any(|n| n.pitch == CRASH && (start + n.start - e).abs() < 1e-6)
                {
                    notes.push(NoteSpec {
                        pitch: CRASH,
                        start: e - start,
                        length: 1.0,
                        velocity: 0.9,
                    });
                    plan.push(Command::SetNotes { clip: c, notes })?;
                }
                crashed = true;
            }
        }
        out.push(json!({
            "at": format_position(s, &ruler),
            "clip": clip,
            "replaced": removed,
            "notes": fill.len(),
            "crash": crashed,
        }));
    }
    plan.commit(ctx)?;
    Ok(reply(ctx, json!({ "style": style, "fills": out })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Studio;

    fn notes_in(s: &Studio, from: f64, to: f64) -> Vec<(u8, f64)> {
        let p = s.session.project();
        let mut v: Vec<(u8, f64)> = p
            .clips
            .iter()
            .flat_map(|c| {
                midi_notes(p, c.id)
                    .unwrap()
                    .iter()
                    .map(move |n| (n.pitch, c.start + n.start))
            })
            .filter(|(_, t)| *t >= from - 1e-9 && *t < to - 1e-9)
            .collect();
        v.sort_by(|a, b| a.1.total_cmp(&b.1));
        v
    }

    #[test]
    fn styles_build_and_end_in_range() {
        for st in STYLES {
            let n = fill_notes(st, 4.0).unwrap();
            assert!(n.iter().all(|n| n.start >= 0.0 && n.start < 4.0), "{st}");
        }
        let b = fill_notes("build", 4.0).unwrap();
        assert!(b.last().unwrap().velocity > b[0].velocity);
        assert!(
            b.windows(2)
                .last()
                .map(|w| w[1].start - w[0].start)
                .unwrap()
                < 0.2,
            "32nds at the end"
        );
        assert!(fill_notes("stop", 4.0).unwrap().is_empty());
        assert!(fill_notes("waltz", 4.0)
            .unwrap_err()
            .contains("roll, build"));
    }

    #[test]
    fn a_fill_replaces_the_bar_before_a_section_and_crashes_into_it() {
        let mut s = Studio::new();
        s.call(
            "write_drums",
            json!({ "genre": "house", "bars": 8, "fill": false }),
        )
        .unwrap();
        s.call(
            "set_sections",
            json!({ "sections": [{ "name": "Intro", "bar": 1 }, { "name": "Drop", "bar": 5 }] }),
        )
        .unwrap();
        let v = s
            .call("write_fill", json!({ "before": "Drop", "style": "roll" }))
            .unwrap();
        assert_eq!(v["fills"][0]["at"], "4.1");
        assert_eq!(v["fills"][0]["crash"], true);
        let bar4 = notes_in(&s, 12.0, 16.0);
        // The kick on one stays, then 16 snares.
        assert_eq!(bar4[0], (KICK, 12.0));
        assert_eq!(bar4.iter().filter(|n| n.0 == SNARE).count(), 16);
        assert!(
            bar4.iter()
                .all(|n| n.0 == KICK && n.1 == 12.0 || n.0 == SNARE),
            "{bar4:?}"
        );
        assert!(notes_in(&s, 16.0, 16.01).contains(&(CRASH, 16.0)));
        // One undo puts the groove back.
        s.call("undo", json!({})).unwrap();
        assert!(notes_in(&s, 12.0, 16.0).iter().any(|n| n.0 == HAT));
    }

    #[test]
    fn a_stop_empties_its_span_and_errors_say_what_to_give() {
        let mut s = Studio::new();
        s.call("write_drums", json!({ "genre": "rock", "bars": 4 }))
            .unwrap();
        s.call(
            "write_fill",
            json!({ "at": "4.3", "style": "stop", "length": "2 beats", "crash": false }),
        )
        .unwrap();
        assert!(notes_in(&s, 14.0, 16.0).is_empty());
        assert!(!notes_in(&s, 12.0, 14.0).is_empty());
        let e = s
            .call("write_fill", json!({ "style": "roll" }))
            .unwrap_err();
        assert!(e.contains("`at`"), "{e}");
        let e = s
            .call("write_fill", json!({ "style": "roll", "before": "Chorus" }))
            .unwrap_err();
        assert!(e.contains("no section"), "{e}");
    }

    #[test]
    fn a_fill_where_no_clip_plays_gets_its_own() {
        let mut s = Studio::new();
        s.call("write_drums", json!({ "genre": "techno", "bars": 2 }))
            .unwrap();
        let v = s
            .call("write_fill", json!({ "at": "3.1", "style": "toms" }))
            .unwrap();
        assert_eq!(v["fills"][0]["replaced"], 0);
        assert_eq!(notes_in(&s, 8.0, 12.0).len(), 16);
    }
}
