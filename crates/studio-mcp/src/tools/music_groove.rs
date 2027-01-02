//! Groove tools on [`studio_music::groove`]: swing and feel templates, or the groove of one
//! clip, applied to another.

use crate::notation::{length_arg, specs};
use crate::tools::music::{bpb_of, rewrite};
use crate::tools::notes::midi_notes;
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_music::groove::{Groove, NAMED};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "apply_groove",
        description: "Put a clip's notes (or every clip on `track`) on a groove in one undoable step. `groove` is a template: straight, mpc_54 .. mpc_75 (MPC-style 16th swing, any percent 50..75; 66 is a triplet shuffle), swing8_58 / swing8_66 (8th swing), shuffle, laid_back (backbeat drags), push (offbeats rush). Or `from_clip`: take the timing and accents a human played in another clip (on a `grid`, default 1/16, over `cycle`, default one bar) and give them to this one, so a bass sits with the drummer. Amounts: `quantize` (0..1, default 1: first pull notes to the grid), `timing` (0..1, default 1, of the groove's offsets), `velocity` (0..1, default 1 for from_clip, 0.5 for templates, of its accents). Examples: {\"clip\":5,\"groove\":\"mpc_62\"}; {\"clip\":\"Bass\",\"from_clip\":\"Drums\",\"quantize\":0.5}. Returns the groove's per-step offsets (beats) and velocity weights.",
        input_schema: || json!({ "type": "object", "properties": {
            "clip": { "type": ["integer", "string"] },
            "track": { "type": ["integer", "string"], "description": "Instead of `clip`: every note clip on this track" },
            "groove": { "type": "string", "description": format!("One of {}", NAMED.join(", ")) },
            "from_clip": { "type": ["integer", "string"] },
            "grid": { "type": ["number", "string"] },
            "cycle": { "type": ["number", "string"], "description": "from_clip: groove length, default one bar" },
            "quantize": { "type": "number" },
            "timing": { "type": "number" },
            "velocity": { "type": "number" },
        } }),
        call: apply_groove,
    }]
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

fn apply_groove(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let bpb = bpb_of(ctx, a);
    let (groove, source, default_vel) = match (
        args::opt_str(a, "groove")?,
        a.get("from_clip").filter(|v| !v.is_null()),
    ) {
        (Some(_), Some(_)) => return Err("give `groove` or `from_clip`, not both".into()),
        (Some(name), None) => (
            Groove::named(name)
                .ok_or_else(|| format!("unknown groove `{name}`: one of {}", NAMED.join(", ")))?,
            name.to_string(),
            0.5,
        ),
        (None, Some(v)) => {
            let p = ctx.session.project();
            let src = resolve::clip(p, v)?;
            let notes = specs(midi_notes(p, src)?);
            if notes.is_empty() {
                return Err("`from_clip` has no notes to take a groove from".into());
            }
            let grid = length_arg(a, "grid", bpb)?.unwrap_or(0.25);
            let cycle = length_arg(a, "cycle", bpb)?.unwrap_or(bpb);
            if !(grid >= 1.0 / 32.0 && cycle >= grid && cycle <= 4.0 * bpb * 4.0) {
                return Err(
                    "`grid` must be at least 1/128 and `cycle` a grid step to 16 bars".into(),
                );
            }
            let steps = (cycle / grid).round() as usize;
            (
                Groove::extract(&notes, grid, steps),
                format!("clip {src}"),
                1.0,
            )
        }
        (None, None) => return Err("give a `groove` name or a `from_clip`".into()),
    };
    let quantize = args::in_range("quantize", args::f64_or(a, "quantize", 1.0)?, 0.0, 1.0)?;
    let timing = args::in_range("timing", args::f64_or(a, "timing", 1.0)?, 0.0, 2.0)?;
    let velocity = args::in_range(
        "velocity",
        args::f64_or(a, "velocity", default_vel)?,
        0.0,
        2.0,
    )?;
    let g = groove.clone();
    let mut out = rewrite(ctx, a, move |notes| {
        g.apply(notes, quantize, timing, velocity);
        Ok(())
    })?;
    out["groove"] = json!({
        "from": source,
        "grid": groove.grid,
        "offsets": groove.offsets.iter().map(|x| round3(*x)).collect::<Vec<_>>(),
        "velocities": groove.velocities.iter().map(|x| round3(*x)).collect::<Vec<_>>(),
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    fn starts(s: &mut Studio, clip: u64) -> Vec<f64> {
        let v = s.ok("get_notes", json!({ "clip": clip, "ids": true }));
        v["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["start"].as_f64().unwrap())
            .collect()
    }

    #[test]
    fn templates_and_grooves_from_a_clip() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Hats", "instrument": "basic" }),
        );
        let hats = s.ok("add_clip", json!({ "track": "Hats", "notes": "C4:1/16*8" }))["clip"]
            .as_u64()
            .unwrap();
        let v = s.ok("apply_groove", json!({ "clip": hats, "groove": "mpc_66" }));
        assert_eq!(v["groove"]["offsets"][1], 0.08);
        let st = starts(&mut s, hats);
        assert!((st[1] - 0.33).abs() < 1e-9 && st[2] == 0.5, "{st:?}");
        // A bass takes the hats' groove.
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic" }),
        );
        let bass = s.ok("add_clip", json!({ "track": "Bass", "notes": "C2:1/16*4" }))["clip"]
            .as_u64()
            .unwrap();
        s.ok("apply_groove", json!({ "clip": bass, "from_clip": hats }));
        let b = starts(&mut s, bass);
        assert!(
            (b[1] - 0.33).abs() < 1e-9 && (b[3] - 0.83).abs() < 1e-9,
            "{b:?}"
        );
        s.ok("undo", json!({}));
        assert_eq!(starts(&mut s, bass), [0.0, 0.25, 0.5, 0.75]);
        assert!(s.call("apply_groove", json!({ "clip": bass })).is_err());
        assert!(s
            .call("apply_groove", json!({ "clip": bass, "groove": "polka" }))
            .is_err());
    }
}
