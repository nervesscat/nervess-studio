//! Phase between tracks: two parts that share the low end (kick and bass, a layered bass, two
//! mics on one source) can cancel each other when their polarities fight. This measures how the
//! pair sums in the low bands as it is and with one of them flipped, and can flip it.

use super::analysis::db;
use super::render::{range, SAMPLE_RATE};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, Id, Project, Source, TrackKind};
use studio_engine::analysis::spectrum_bands;
use studio_engine::Stereo;

/// The utility `check_phase` flips polarity with (and finds again).
pub const NAME: &str = "Polarity";
/// A flip is worth it when the flipped sum is this much louder in the low end.
const GAIN_WORTH_DB: f32 = 1.0;
/// Bands the low-end sum is measured in.
const LOW_BANDS: [&str; 3] = ["sub", "bass", "low_mid"];

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "check_phase",
        description: "Do two tracks fight in the low end? Renders `track` and `against` alone (before the master chain) and measures their sum in sub (20-60 Hz), bass (60-250) and low_mid (250-500) as it is and with `track`'s polarity flipped, against the sum of their separate energies (0 dB: unrelated; +3: in phase, reinforcing; very negative: cancelling). `flip_gain_db` per band says how much louder the low end gets with the flip. With `fix: true` and a flip that gains at least 1 dB over sub+bass, flips `track` with a \"Polarity\" fx.utility (both sides inverted) first on its chain, or removes that flip when it now hurts, in one undo step.",
        input_schema: || json!({ "type": "object", "properties": {
            "track": { "type": ["integer", "string"], "description": "The track that would be flipped" },
            "against": { "type": ["integer", "string"], "description": "The track it shares the low end with" },
            "fix": { "type": "boolean", "description": "Flip (or unflip) when it helps, default false" },
            "from_beats": { "type": "number", "description": "Where to measure from, default 0" },
            "seconds": { "type": "number", "description": "How long; default to the end plus a 2 s tail" },
        }, "required": ["track", "against"] }),
        call: check_phase,
    }]
}

/// `track` alone, before the master chain.
fn alone(p: &Project, track: Id) -> Project {
    let mut keep = vec![track];
    let mut at = p.track(track).and_then(|t| t.group);
    while let Some(g) = at.filter(|g| !keep.contains(g)) {
        keep.push(g);
        at = p.track(g).and_then(|t| t.group);
    }
    let mut p = p.clone();
    for t in &mut p.tracks {
        t.solo = false;
        t.mute = !keep.contains(&t.id);
    }
    p.master.effects.clear();
    p.master.volume_db = 0.0;
    p
}

fn combine(a: &Stereo, b: &Stereo, sign: f32) -> Stereo {
    let n = a.len().min(b.len());
    Stereo {
        sample_rate: a.sample_rate,
        left: (0..n).map(|i| a.left[i] + sign * b.left[i]).collect(),
        right: (0..n).map(|i| a.right[i] + sign * b.right[i]).collect(),
    }
}

/// Power per band name.
fn band_power(a: &Stereo) -> Vec<(&'static str, f64)> {
    spectrum_bands(a)
        .into_iter()
        .map(|b| (b.name, 10f64.powf(b.rms_db as f64 / 10.0)))
        .collect()
}

fn ratio_db(a: f64, b: f64) -> f32 {
    // Within ±60 dB: a full cancellation reads -60, not minus infinity.
    if b <= 1e-15 {
        return if a <= 1e-15 { 0.0 } else { 60.0 };
    }
    ((10.0 * (a.max(1e-15) / b).log10()) as f32).clamp(-60.0, 60.0)
}

fn is_flip(d: &studio_core::Device) -> bool {
    d.kind == "fx.utility" && d.name == NAME
}

fn check_phase(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (from, seconds) = range(a)?;
    let fix = args::bool_or(a, "fix", false)?;
    let p = ctx.session.project();
    let track = resolve::track_arg(p, a, "track")?;
    let against = resolve::track_arg(p, a, "against")?;
    if track == against {
        return Err("give two different tracks".into());
    }
    for id in [track, against] {
        if !matches!(
            p.track(id).map(|t| t.kind),
            Some(TrackKind::Instrument | TrackKind::Audio)
        ) {
            return Err("both must be instrument or audio tracks".into());
        }
    }
    let name = |id: Id| p.track(id).map(|t| t.name.clone()).unwrap_or_default();
    let (tn, an) = (name(track), name(against));
    let x = studio_engine::render(&alone(p, track), SAMPLE_RATE, from, seconds);
    let secs = x.seconds();
    let y = studio_engine::render(&alone(p, against), SAMPLE_RATE, from, Some(secs));
    let (px, py) = (band_power(&x), band_power(&y));
    let (same, flipped) = (
        band_power(&combine(&y, &x, 1.0)),
        band_power(&combine(&y, &x, -1.0)),
    );
    let mut bands = Vec::new();
    let (mut low_same, mut low_flip, mut low_apart) = (0f64, 0f64, 0f64);
    for name in LOW_BANDS {
        let get = |v: &[(&str, f64)]| v.iter().find(|b| b.0 == name).map(|b| b.1).unwrap_or(0.0);
        let apart = get(&px) + get(&py);
        let (s, f) = (get(&same), get(&flipped));
        if name != "low_mid" {
            low_same += s;
            low_flip += f;
            low_apart += apart;
        }
        bands.push(json!({
            "band": name,
            "sum_vs_apart_db": db(ratio_db(s, apart)),
            "flipped_vs_apart_db": db(ratio_db(f, apart)),
            "flip_gain_db": db(ratio_db(f, s)),
        }));
    }
    let gain = ratio_db(low_flip, low_same);
    let already = p
        .track(track)
        .and_then(|t| t.bus.effects.iter().find(|d| is_flip(d)).map(|d| d.id));
    let verdict = if low_apart <= 1e-15 {
        "They share no low end: nothing to align.".to_string()
    } else if gain >= GAIN_WORTH_DB {
        format!("{tn} fights {an} in the low end: flipping {tn}'s polarity makes sub+bass {gain:.1} dB louder.")
    } else if gain <= -GAIN_WORTH_DB {
        format!(
            "{tn} and {an} reinforce each other in the low end; a flip would cost {:.1} dB.",
            -gain
        )
    } else {
        "Polarity makes little difference: the parts are mostly unrelated.".to_string()
    };
    let mut out = json!({
        "track": tn,
        "against": an,
        "bands": bands,
        "low_flip_gain_db": db(gain),
        "verdict": verdict,
    });
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "seconds": secs, "tool": "check_phase" }),
    );
    if !fix {
        out["applied"] = json!(false);
        return Ok(out);
    }
    let mut plan = Plan::new(ctx);
    if gain >= GAIN_WORTH_DB {
        match already {
            // A flip is there and flipping again helps: the flip was the problem.
            Some(d) => {
                plan.push(Command::RemoveDevice { device: d })?;
                out["change"] = json!(format!(
                    "removed {NAME} from {tn}: its flip was the cancellation"
                ));
            }
            None => {
                let d = plan.create(Command::AddEffect {
                    track: Some(track),
                    kind: "fx.utility".into(),
                    name: Some(NAME.into()),
                    index: Some(0),
                })?;
                let params = [("invert_l", 1.0), ("invert_r", 1.0)]
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v))
                    .collect();
                plan.push(Command::SetParams { device: d, params })?;
                out["change"] = json!(format!(
                    "flipped {tn}'s polarity with a {NAME} utility first on its chain"
                ));
            }
        }
    }
    if plan.is_empty() {
        out["applied"] = json!(false);
        return Ok(out);
    }
    plan.commit(ctx)?;
    out["applied"] = json!(true);
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    fn studio() -> Studio {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bass A", "instrument": "basic", "notes": "C2:4" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Bass B", "instrument": "basic", "notes": "C2:4" }),
        );
        s
    }

    #[test]
    fn an_inverted_layer_is_found_and_flipped_back() {
        let mut s = studio();
        // Two identical layers in phase: the flip would cancel them.
        let v = s.ok(
            "check_phase",
            json!({ "track": "Bass B", "against": "Bass A", "seconds": 1.0 }),
        );
        assert!(v["low_flip_gain_db"].as_f64().unwrap() < -10.0, "{v}");
        // Invert one by hand: now they cancel and the flip helps.
        s.ok("add_effect", json!({ "track": "Bass B", "effect": "fx.utility", "params": { "invert_l": 1.0, "invert_r": 1.0 } }));
        let v = s.ok(
            "check_phase",
            json!({ "track": "Bass B", "against": "Bass A", "seconds": 1.0, "fix": true }),
        );
        assert!(v["low_flip_gain_db"].as_f64().unwrap() > 10.0, "{v}");
        assert_eq!(v["applied"], true);
        let b = &s.project().tracks[1];
        assert_eq!(b.bus.effects[0].name, super::NAME);
        let v = s.ok(
            "check_phase",
            json!({ "track": "Bass B", "against": "Bass A", "seconds": 1.0, "fix": true }),
        );
        assert_eq!(v["applied"], false, "aligned now: {v}");
        assert!(v["low_flip_gain_db"].as_f64().unwrap() < -10.0, "{v}");
        s.ok("undo", json!({}));
        assert_eq!(s.project().tracks[1].bus.effects.len(), 1, "one undo step");
    }

    #[test]
    fn unrelated_parts_and_bad_arguments() {
        let mut s = studio();
        s.ok(
            "create_track",
            json!({ "name": "Hi", "instrument": "basic", "notes": "C7:4" }),
        );
        let v = s.ok(
            "check_phase",
            json!({ "track": "Hi", "against": "Bass A", "seconds": 1.0, "fix": true }),
        );
        assert_eq!(v["applied"], false, "{v}");
        assert!(s
            .call("check_phase", json!({ "track": "Hi", "against": "Hi" }))
            .is_err());
        assert!(s.call("check_phase", json!({ "track": "Hi" })).is_err());
    }
}
