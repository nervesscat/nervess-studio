//! The tempo map: the starting tempo and the tempo changes the engine follows sample-exactly.
//! `get_tempo_map` reads it with bar positions and clock times; `set_tempo_map` lays it out in one
//! undoable step, ramps (accelerando, ritardando) included as steps of `step` beats.

use crate::notation::{beats_per_bar, format_position, parse_position};
use crate::plan::{reply, Plan};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Beats, Command, Project};

/// The tempo range the project accepts.
const MIN_BPM: f64 = 20.0;
const MAX_BPM: f64 = 999.0;
/// The most tempo changes one call may make (ramps count each step).
const MAX_CHANGES: usize = 1024;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "get_tempo_map",
            description: "The project's tempo map: `bpm` (the starting tempo) and `changes`, each {at (\"bar.beat\"), beat, bpm, seconds (clock time it happens)}, in order; plus the song's length in beats and seconds through the map. A project without changes plays at `bpm` throughout.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: |ctx, _| Ok(tempo_map(ctx.session.project())),
        },
        Tool {
            name: "set_tempo_map",
            description: "Lay out the tempo map in one undoable step. `bpm` sets the starting tempo; `changes` is a list of {bar (1-based) or at (beats or \"bar.beat\"), bpm} where the tempo jumps, or ramps with {.., bpm, ramp_to: {bar or at}} for a gradual change from the tempo before it, starting there, to `bpm`, reached at `ramp_to` (written as tempo steps every `step` beats, default 1). The existing changes are replaced unless `keep: true`; `changes: []` removes them all. Tempos are 20..999. Example: {\"changes\": [{\"bar\": 17, \"bpm\": 140}, {\"bar\": 33, \"bpm\": 90, \"ramp_to\": {\"bar\": 37}}]}. Answers the map as get_tempo_map does.",
            input_schema: || json!({ "type": "object", "properties": {
                "bpm": { "type": "number", "description": "Starting tempo, 20..999" },
                "changes": { "type": "array", "items": { "type": "object", "properties": {
                    "bar": { "type": "integer", "minimum": 1, "description": "Bar the change starts on, 1-based" },
                    "at": { "type": ["number", "string"], "description": "Or a position: beats, or \"bar.beat\"" },
                    "bpm": { "type": "number", "description": "The tempo from there (the end of a ramp)" },
                    "ramp_to": { "type": "object", "description": "Ramp to `bpm` gradually, reaching it here: {bar} or {at}" },
                    "step": { "type": "number", "description": "Ramp step in beats, default 1 (0.25..16)" },
                }, "required": ["bpm"] } },
                "keep": { "type": "boolean", "description": "Keep the existing changes (one at the same beat is replaced); default false" },
            } }),
            call: set_tempo_map,
        },
    ]
}

fn round(x: f64, places: i32) -> f64 {
    let k = 10f64.powi(places);
    (x * k).round() / k
}

/// The map as the tools answer it.
pub fn tempo_map(p: &Project) -> Value {
    let bpb = beats_per_bar(p.time_signature);
    let changes: Vec<Value> = p
        .tempo_changes
        .iter()
        .map(|c| {
            json!({
                "at": format_position(c.beat, bpb),
                "beat": c.beat,
                "bpm": c.bpm,
                "seconds": round(p.beats_to_seconds(c.beat), 2),
            })
        })
        .collect();
    let length = p.length_beats();
    json!({
        "bpm": p.tempo_bpm,
        "changes": changes,
        "length_beats": length,
        "length_seconds": round(p.beats_to_seconds(length), 1),
    })
}

/// A `{bar}` or `{at}` position.
fn position(v: &Value, bpb: f64, what: &str) -> Result<Beats, String> {
    match (
        v.get("bar").filter(|b| !b.is_null()),
        v.get("at").filter(|a| !a.is_null()),
    ) {
        (Some(_), Some(_)) => Err(format!("{what}: give `bar` or `at`, not both")),
        (Some(b), None) => {
            let bar = b
                .as_u64()
                .filter(|b| *b >= 1)
                .ok_or_else(|| format!("{what}: `bar` is a whole number from 1, got {b}"))?;
            Ok((bar - 1) as f64 * bpb)
        }
        (None, Some(a)) => parse_position(a, bpb).map_err(|e| format!("{what}: {e}")),
        (None, None) => Err(format!("{what}: needs `bar` or `at`")),
    }
}

fn bpm_of(v: &Value, what: &str) -> Result<f64, String> {
    let bpm = args::f64(v, "bpm").map_err(|e| format!("{what}: {e}"))?;
    args::in_range("bpm", bpm, MIN_BPM, MAX_BPM).map_err(|e| format!("{what}: {e}"))
}

fn set_tempo_map(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let bpb = beats_per_bar(p.time_signature);
    let start_bpm = args::opt_f64(a, "bpm")?
        .map(|b| args::in_range("bpm", b, MIN_BPM, MAX_BPM))
        .transpose()?;
    let keep = args::bool_or(a, "keep", false)?;
    let list = match a.get("changes") {
        None | Some(Value::Null) => None,
        Some(Value::Array(l)) => Some(l.as_slice()),
        Some(v) => {
            return Err(format!(
                "`changes` is a list of {{bar or at, bpm}}, got {v}"
            ))
        }
    };
    if start_bpm.is_none() && list.is_none() {
        return Err("nothing to set: give `bpm`, `changes` or both".into());
    }

    // The map being built: (beat, bpm), sorted, one per beat.
    let mut map: Vec<(Beats, f64)> = if keep || list.is_none() {
        p.tempo_changes.iter().map(|c| (c.beat, c.bpm)).collect()
    } else {
        Vec::new()
    };
    let put = |map: &mut Vec<(Beats, f64)>, beat: Beats, bpm: f64| {
        map.retain(|(b, _)| (b - beat).abs() > 1e-9);
        map.push((beat, bpm));
        map.sort_by(|x, y| x.0.total_cmp(&y.0));
    };
    let base = start_bpm.unwrap_or(p.tempo_bpm);
    let tempo_before = |map: &[(Beats, f64)], beat: Beats| {
        map.iter()
            .take_while(|(b, _)| *b < beat - 1e-9)
            .last()
            .map_or(base, |&(_, bpm)| bpm)
    };
    for (i, c) in list.unwrap_or(&[]).iter().enumerate() {
        let what = format!("change {}", i + 1);
        let at = position(c, bpb, &what)?;
        let bpm = bpm_of(c, &what)?;
        match c.get("ramp_to").filter(|r| !r.is_null()) {
            None => {
                if at <= 0.0 {
                    return Err(format!(
                        "{what}: a change at the very start is the starting tempo; set `bpm` instead"
                    ));
                }
                put(&mut map, at, bpm);
            }
            Some(r) => {
                let to = position(r, bpb, &format!("{what} ramp_to"))?;
                let step = args::in_range("step", args::f64_or(c, "step", 1.0)?, 0.25, 16.0)?;
                if to <= at + step - 1e-9 {
                    return Err(format!(
                        "{what}: the ramp must end at least one step ({step} beats) after it starts"
                    ));
                }
                let from_bpm = tempo_before(&map, at);
                let steps = ((to - at) / step).round().max(1.0) as usize;
                if steps > MAX_CHANGES {
                    return Err(format!(
                        "{what}: a ramp of {steps} steps; at most {MAX_CHANGES}"
                    ));
                }
                // The old tempo plays to the first step; each step moves one share of the way,
                // and the last, at `ramp_to`, reaches `bpm`.
                for k in 1..=steps {
                    let t = k as f64 / steps as f64;
                    let beat = at + (to - at) * t;
                    put(&mut map, beat, round(from_bpm + (bpm - from_bpm) * t, 2));
                }
            }
        }
        if map.len() > MAX_CHANGES {
            return Err(format!("at most {MAX_CHANGES} tempo changes"));
        }
    }

    let mut plan = Plan::new(ctx);
    if let Some(bpm) = start_bpm {
        plan.push(Command::SetTempo { bpm })?;
    }
    for c in &p.tempo_changes {
        plan.push(Command::RemoveTempoChange { beat: c.beat })?;
    }
    for &(beat, bpm) in &map {
        plan.push(Command::AddTempoChange { beat, bpm })?;
    }
    plan.commit(ctx)?;
    let out = tempo_map(ctx.session.project());
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    fn changes(s: &Studio) -> Vec<(f64, f64)> {
        s.project()
            .tempo_changes
            .iter()
            .map(|c| (c.beat, c.bpm))
            .collect()
    }

    #[test]
    fn sets_reads_and_undoes_the_map() {
        let mut s = Studio::new();
        let r = s.ok(
            "set_tempo_map",
            json!({ "bpm": 100, "changes": [{ "bar": 3, "bpm": 150 }, { "at": "5.3", "bpm": 75 }] }),
        );
        assert_eq!(changes(&s), [(8.0, 150.0), (18.0, 75.0)]);
        assert_eq!(r["bpm"], 100.0);
        assert_eq!(r["changes"][0]["at"], "3.1");
        // 8 beats at 100 bpm.
        assert_eq!(r["changes"][0]["seconds"], 4.8);
        let got = s.ok("get_tempo_map", json!({}));
        assert_eq!(got["changes"], r["changes"]);
        let described = s.ok("describe_project", json!({}));
        let text = described["text"].as_str().unwrap();
        assert!(
            text.contains("Tempo changes: 3.1 → 150, 5.3 → 75"),
            "{text}"
        );

        // Replaced unless kept.
        s.ok(
            "set_tempo_map",
            json!({ "changes": [{ "bar": 2, "bpm": 120 }] }),
        );
        assert_eq!(changes(&s), [(4.0, 120.0)]);
        s.ok(
            "set_tempo_map",
            json!({ "keep": true, "changes": [{ "bar": 3, "bpm": 130 }] }),
        );
        assert_eq!(changes(&s), [(4.0, 120.0), (8.0, 130.0)]);
        s.ok("undo", json!({}));
        assert_eq!(changes(&s), [(4.0, 120.0)]);
        s.ok("set_tempo_map", json!({ "changes": [] }));
        assert!(changes(&s).is_empty());
        assert_eq!(s.project().tempo_bpm, 100.0);
    }

    #[test]
    fn a_ramp_steps_from_the_tempo_before_it() {
        let mut s = Studio::new();
        s.ok(
            "set_tempo_map",
            json!({ "bpm": 100, "changes": [{ "bar": 2, "bpm": 140, "ramp_to": { "bar": 3 } }] }),
        );
        // 100 to bar 2 (beat 4), then four one-beat steps reaching 140 at bar 3 (beat 8).
        assert_eq!(
            changes(&s),
            [(5.0, 110.0), (6.0, 120.0), (7.0, 130.0), (8.0, 140.0)]
        );
        let half = s.ok(
            "set_tempo_map",
            json!({ "changes": [{ "at": 0, "bpm": 120, "ramp_to": { "at": 2 }, "step": 0.5 }] }),
        );
        assert_eq!(half["changes"].as_array().unwrap().len(), 4, "{half}");
        assert_eq!(half["changes"][3]["bpm"], 120.0);
    }

    #[test]
    fn refuses_bad_maps() {
        let mut s = Studio::new();
        for bad in [
            json!({}),
            json!({ "bpm": 5 }),
            json!({ "changes": [{ "bar": 2 }] }),
            json!({ "changes": [{ "bpm": 120 }] }),
            json!({ "changes": [{ "bar": 0, "bpm": 120 }] }),
            json!({ "changes": [{ "bar": 1, "bpm": 120 }] }),
            json!({ "changes": [{ "bar": 2, "at": 4, "bpm": 120 }] }),
            json!({ "changes": [{ "bar": 2, "bpm": 2000 }] }),
            json!({ "changes": [{ "bar": 3, "bpm": 90, "ramp_to": { "bar": 2 } }] }),
            json!({ "changes": [{ "bar": 1, "bpm": 90, "ramp_to": { "bar": 9999 }, "step": 0.25 }] }),
            json!({ "changes": "fast" }),
        ] {
            assert!(s.call("set_tempo_map", bad.clone()).is_err(), "{bad}");
        }
        assert!(s.project().tempo_changes.is_empty());
    }
}
