//! The meter map: the time signature at the start and where it changes (a 7/8 bar in a 4/4
//! song, a 3/4 bridge). `get_meter_map` reads it with bar numbers; `set_meter_map` lays it out
//! in one undoable step.

use crate::plan::{reply, Plan};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Beats, Command, Project};

/// The most meter changes one call may make.
const MAX_CHANGES: usize = 512;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "get_meter_map",
            description: "The project's meter map: `time_signature` [numerator, denominator] at the start and `changes`, each {bar (1-based, counted through the changes before it), beat, time_signature}, in order. A change inside a bar cuts that bar short; the new meter's first bar starts there.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: |ctx, _| Ok(meter_map(ctx.session.project())),
        },
        Tool {
            name: "set_meter_map",
            description: "Lay out time signature changes in one undoable step. `time_signature` [n, d] sets the meter at the start; `changes` is a list of {bar (1-based, as the map stands with the changes before it) or beat, time_signature: [n, d]} where the meter changes and holds until the next. Denominators are powers of two. The existing changes are replaced unless `keep: true`; `changes: []` removes them all. Example: {\"changes\": [{\"bar\": 9, \"time_signature\": [7, 8]}, {\"bar\": 10, \"time_signature\": [4, 4]}]} makes bar 9 one 7/8 bar. Answers the map as get_meter_map does.",
            input_schema: || json!({ "type": "object", "properties": {
                "time_signature": { "type": "array", "items": { "type": "integer" }, "minItems": 2, "maxItems": 2, "description": "Meter at the start, [numerator, denominator]" },
                "changes": { "type": "array", "items": { "type": "object", "properties": {
                    "bar": { "type": "integer", "minimum": 1, "description": "Bar the meter changes on, 1-based" },
                    "beat": { "type": "number", "description": "Or a position in beats (quarter notes)" },
                    "time_signature": { "type": "array", "items": { "type": "integer" }, "minItems": 2, "maxItems": 2 },
                }, "required": ["time_signature"] } },
                "keep": { "type": "boolean", "description": "Keep the existing changes (one at the same beat is replaced); default false" },
            } }),
            call: set_meter_map,
        },
    ]
}

/// The map as the tools answer it.
pub fn meter_map(p: &Project) -> Value {
    let changes: Vec<Value> = p
        .meter_changes
        .iter()
        .map(|c| {
            json!({
                "bar": p.bar_at(c.beat).0,
                "beat": c.beat,
                "time_signature": [c.numerator, c.denominator],
            })
        })
        .collect();
    json!({
        "time_signature": [p.time_signature.0, p.time_signature.1],
        "changes": changes,
    })
}

fn signature(v: Option<&Value>, what: &str) -> Result<(u8, u8), String> {
    let bad = || format!("{what}: `time_signature` is [numerator, denominator], like [7, 8]");
    let a = v.and_then(Value::as_array).ok_or_else(bad)?;
    let n = |i: usize| {
        a.get(i)
            .and_then(Value::as_u64)
            .filter(|x| (1..=64).contains(x))
    };
    match (a.len(), n(0), n(1)) {
        (2, Some(num), Some(den)) if den.is_power_of_two() => Ok((num as u8, den as u8)),
        _ => Err(bad()),
    }
}

fn set_meter_map(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let start = a
        .get("time_signature")
        .filter(|v| !v.is_null())
        .map(|v| signature(Some(v), "time_signature"))
        .transpose()?;
    let keep = args::bool_or(a, "keep", false)?;
    let list = match a.get("changes") {
        None | Some(Value::Null) => None,
        Some(Value::Array(l)) => Some(l.as_slice()),
        Some(v) => {
            return Err(format!(
                "`changes` is a list of {{bar or beat, time_signature}}, got {v}"
            ))
        }
    };
    if start.is_none() && list.is_none() {
        return Err("nothing to set: give `time_signature`, `changes` or both".into());
    }
    if list.is_some_and(|l| l.len() > MAX_CHANGES) {
        return Err(format!("at most {MAX_CHANGES} meter changes"));
    }

    let mut plan = Plan::new(ctx);
    if let Some((numerator, denominator)) = start {
        plan.push(Command::SetTimeSignature {
            numerator,
            denominator,
        })?;
    }
    if let Some(list) = list {
        if !keep {
            let old: Vec<Beats> = plan
                .project()
                .meter_changes
                .iter()
                .map(|c| c.beat)
                .collect();
            for beat in old {
                plan.push(Command::RemoveMeterChange { beat })?;
            }
        }
        // In order, so a bar number counts through the changes laid out before it.
        let mut items: Vec<(usize, &Value)> = list.iter().enumerate().collect();
        let key = |v: &Value| {
            v.get("beat")
                .and_then(Value::as_f64)
                .or_else(|| v.get("bar").and_then(Value::as_f64).map(|b| b * 1e6))
                .unwrap_or(0.0)
        };
        items.sort_by(|x, y| key(x.1).total_cmp(&key(y.1)));
        for (i, c) in items {
            let what = format!("change {}", i + 1);
            let (numerator, denominator) = signature(c.get("time_signature"), &what)?;
            let beat = match (
                c.get("bar").filter(|b| !b.is_null()),
                c.get("beat").filter(|b| !b.is_null()),
            ) {
                (Some(_), Some(_)) => {
                    return Err(format!("{what}: give `bar` or `beat`, not both"))
                }
                (Some(b), None) => {
                    let bar = b
                        .as_u64()
                        .filter(|b| (1..=100_000).contains(b))
                        .ok_or_else(|| format!("{what}: `bar` is a whole number from 1"))?;
                    plan.project().bar_start(bar as u32)
                }
                (None, Some(b)) => b
                    .as_f64()
                    .filter(|b| b.is_finite())
                    .ok_or_else(|| format!("{what}: `beat` is a number"))?,
                (None, None) => return Err(format!("{what}: needs `bar` or `beat`")),
            };
            if beat <= 0.0 {
                return Err(format!(
                    "{what}: a change at the very start is the starting meter; set `time_signature` instead"
                ));
            }
            plan.push(Command::AddMeterChange {
                beat,
                numerator,
                denominator,
            })
            .map_err(|e| format!("{what}: {e}"))?;
        }
    }
    plan.commit(ctx)?;
    let out = meter_map(ctx.session.project());
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn a_seven_eight_bar_by_bar_number_and_back_out() {
        let mut s = Studio::new();
        let v = s
            .call(
                "set_meter_map",
                json!({ "changes": [
                    { "bar": 9, "time_signature": [7, 8] },
                    { "bar": 10, "time_signature": [4, 4] },
                ] }),
            )
            .unwrap();
        assert_eq!(v["changes"][0]["beat"], json!(32.0));
        assert_eq!(v["changes"][1]["beat"], json!(35.5));
        assert_eq!(v["changes"][1]["bar"], json!(10));
        // One undo step for the whole map.
        assert_eq!(s.project().meter_changes.len(), 2);
        s.call("undo", json!({})).unwrap();
        assert!(s.project().meter_changes.is_empty());
        let v = s.call("get_meter_map", json!({})).unwrap();
        assert_eq!(v["time_signature"], json!([4, 4]));
        assert!(s
            .call(
                "set_meter_map",
                json!({ "changes": [{ "bar": 2, "time_signature": [3, 5] }] })
            )
            .is_err());
        assert!(s
            .call(
                "set_meter_map",
                json!({ "changes": [{ "bar": 1, "time_signature": [3, 4] }] })
            )
            .is_err());
    }
}
