//! Resonances: narrow peaks in a sound's spectrum (a boomy room mode, a boxy body, a harsh
//! ring) that six analysis bands are too coarse to see. Measured in ISO third octaves against
//! the sound's own local spectral envelope, and tamed with narrow EQ cuts in one undo step.

use super::analysis::db;
use super::render::{range, SAMPLE_RATE};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use studio_core::{Command, Device, Id, Project, Source};
use studio_dsp::biquad::{Biquad, Shape};
use studio_engine::analysis::to_db;
use studio_engine::master_analysis::{BANDS, BAND_HZ};
use studio_engine::Stereo;

/// The EQ `tame_resonances` puts on a chain (and finds there again).
pub const EQ_NAME: &str = "Resonance EQ";
/// Q of a third-octave band-pass, and of the cuts (narrow, about a third of an octave).
const BAND_Q: f32 = 4.32;
const CUT_Q: f32 = 4.0;
/// Neighbours on each side that make up the local envelope.
const ENVELOPE_SPAN: usize = 3;
/// Bands this far under the loudest one are too quiet to matter.
const AUDIBLE_DB: f32 = 30.0;
const DEFAULT_THRESHOLD_DB: f32 = 4.0;
const DEFAULT_MIN_HZ: f32 = 100.0;
const MAX_CUT_DB: f32 = 9.0;
/// EQ slots `tame_resonances` uses, in order (b1 and b4 are switched to bells).
const SLOTS: [&str; 4] = ["b2", "b3", "b1", "b4"];

/// Mean-square level (dB) of each third-octave band of `a`, both channels averaged; bands the
/// sample rate cannot hold read -180.
pub(crate) fn third_octaves(a: &Stereo) -> [f32; BANDS] {
    let sr = a.sample_rate as f32;
    let n = a.len().max(1) as f64;
    let mut out = [-180.0; BANDS];
    for (i, &hz) in BAND_HZ.iter().enumerate() {
        if hz >= sr * 0.45 {
            continue;
        }
        let mut sum = 0f64;
        for ch in [&a.left, &a.right] {
            // Two sections: skirts steep enough that one band's peak does not fill its
            // neighbours.
            let mut f = [
                Biquad::with(Shape::BandPass, hz, BAND_Q, 0.0, sr),
                Biquad::with(Shape::BandPass, hz, BAND_Q, 0.0, sr),
            ];
            for &x in ch.iter() {
                let y = f.iter_mut().fold(x, |y, b| b.process(y));
                sum += (y * y) as f64;
            }
        }
        out[i] = to_db((sum / (2.0 * n)).sqrt() as f32);
    }
    out
}

/// What a resonance at `hz` usually sounds like.
fn label(hz: f32) -> &'static str {
    match hz {
        h if h < 120.0 => "boom",
        h if h < 300.0 => "mud",
        h if h < 800.0 => "boxy",
        h if h < 2000.0 => "honk",
        h if h < 5000.0 => "harsh",
        h if h < 10000.0 => "sibilant",
        _ => "fizz",
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Resonance {
    pub hz: f32,
    pub level_db: f32,
    /// How far the band stands over the median of its neighbours.
    pub excess_db: f32,
}

/// Bands that stand `threshold` dB or more over their neighbours, worst first. The loudest band
/// is left out: that is the body of the sound (a bass's fundamental), not a resonance.
pub(crate) fn resonances(bands: &[f32; BANDS], threshold: f32, min_hz: f32) -> Vec<Resonance> {
    let loudest = bands.iter().cloned().fold(-180.0, f32::max);
    if loudest <= -100.0 {
        return Vec::new();
    }
    let top = bands.iter().position(|&b| b == loudest);
    let mut out: Vec<Resonance> = (0..BANDS)
        .filter(|&i| Some(i) != top && BAND_HZ[i] >= min_hz && BAND_HZ[i] <= 16_000.0)
        .filter(|&i| bands[i] > loudest - AUDIBLE_DB)
        .filter_map(|i| {
            let lo = i.saturating_sub(ENVELOPE_SPAN);
            let hi = (i + ENVELOPE_SPAN).min(BANDS - 1);
            let mut around: Vec<f32> = (lo..=hi)
                .filter(|&j| j != i && bands[j] > -170.0)
                .map(|j| bands[j])
                .collect();
            if around.len() < 2 {
                return None;
            }
            around.sort_by(f32::total_cmp);
            let median = around[around.len() / 2];
            // A peak, not a slope: louder than both direct neighbours.
            let local_peak = (i == 0 || bands[i] >= bands[i - 1])
                && (i + 1 == BANDS || bands[i] >= bands[i + 1]);
            let excess = bands[i] - median;
            (local_peak && excess >= threshold).then_some(Resonance {
                hz: BAND_HZ[i],
                level_db: bands[i],
                excess_db: excess,
            })
        })
        .collect();
    out.sort_by(|a, b| b.excess_db.total_cmp(&a.excess_db));
    out
}

/// What is measured: a track or the master.
enum Target {
    Master,
    Track(Id),
}

fn target(p: &Project, a: &Value) -> Result<Target, String> {
    match a.get("track") {
        None | Some(Value::Null) => Ok(Target::Master),
        Some(Value::String(s)) if s.eq_ignore_ascii_case("master") => Ok(Target::Master),
        Some(v) => resolve::track(p, v).map(Target::Track),
    }
}

/// A clone of `p` in which only `track` (and the groups it is in) plays, without the master
/// chain: the track as its own chain leaves it, where its Resonance EQ sits.
fn isolate(p: &Project, track: Id) -> Project {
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

fn render(p: &Project, t: &Target, from: f64, seconds: Option<f64>) -> Stereo {
    match t {
        Target::Master => studio_engine::render(p, SAMPLE_RATE, from, seconds),
        Target::Track(id) => studio_engine::render(&isolate(p, *id), SAMPLE_RATE, from, seconds),
    }
}

fn target_name(p: &Project, t: &Target) -> String {
    match t {
        Target::Master => "master".into(),
        Target::Track(id) => p.track(*id).map(|t| t.name.clone()).unwrap_or_default(),
    }
}

fn resonance_json(r: &Resonance) -> Value {
    json!({
        "freq_hz": r.hz,
        "excess_db": db(r.excess_db),
        "level_db": db(r.level_db),
        "sounds": label(r.hz),
    })
}

fn common_props() -> Value {
    json!({
        "track": { "description": "Track id or name, or \"master\" (default)" },
        "from_beats": { "type": "number", "description": "Where to start, default 0" },
        "seconds": { "type": "number", "description": "How long; default to the end plus a 2 s tail" },
        "threshold_db": { "type": "number", "description": "How far over its neighbours a band must stand, default 4" },
        "min_hz": { "type": "number", "description": "Ignore bands under this, default 100 (bass notes are not resonances)" },
    })
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "find_resonances",
            description: "Look for resonances in a track (rendered alone, before the master chain) or the master: the spectrum in 31 ISO third-octave bands (20 Hz-20 kHz, `spectrum_db` relative to the loudest band), and `resonances`, the bands standing `threshold_db` (default 4) or more over the median of their three neighbours each side, worst first, with what they usually sound like (boom, mud, boxy, honk, harsh, sibilant, fizz). The loudest band is the body of the sound and never listed. A tonal part's own notes can show up too: judge by the label and fix with tame_resonances. Nothing changes.",
            input_schema: || json!({ "type": "object", "properties": common_props() }),
            call: find_resonances,
        },
        Tool {
            name: "tame_resonances",
            description: "Cut the worst resonances find_resonances reports, in ONE undo step: narrow bells (Q 4) on a \"Resonance EQ\" (fx.eq) at the end of the track's chain (or the master's, ahead of any limiter), each `strength` (default 0.7) of the band's excess, at most 9 dB; up to `max_cuts` (1-4, default 3). A Resonance EQ already there is reused, its bands updated in place. Measures again and reports each resonance before and after. `dry_run: true` only lists the cuts.",
            input_schema: || {
                let mut p = common_props();
                p["max_cuts"] = json!({ "type": "integer", "description": "1-4, default 3" });
                p["strength"] = json!({ "type": "number", "description": "Fraction of the excess to cut, 0..1, default 0.7" });
                p["dry_run"] = json!({ "type": "boolean", "description": "List the cuts without making them" });
                json!({ "type": "object", "properties": p })
            },
            call: tame_resonances,
        },
    ]
}

struct Scan {
    seconds: f64,
    bands: [f32; BANDS],
    found: Vec<Resonance>,
}

fn scan(p: &Project, t: &Target, a: &Value) -> Result<Scan, String> {
    let (from, seconds) = range(a)?;
    let threshold =
        args::f64_or(a, "threshold_db", DEFAULT_THRESHOLD_DB as f64)?.clamp(1.0, 30.0) as f32;
    let min_hz = args::f64_or(a, "min_hz", DEFAULT_MIN_HZ as f64)?.clamp(20.0, 16_000.0) as f32;
    let audio = render(p, t, from, seconds);
    let bands = third_octaves(&audio);
    Ok(Scan {
        seconds: audio.seconds(),
        bands,
        found: resonances(&bands, threshold, min_hz),
    })
}

fn note(ctx: &mut Ctx, tool: &str, a: &Value, seconds: f64, name: &str) {
    let actor = ctx.actor.clone();
    let from = args::f64_or(a, "from_beats", 0.0).unwrap_or(0.0);
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "seconds": seconds, "tool": tool, "target": name }),
    );
}

fn find_resonances(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let t = target(p, a)?;
    let name = target_name(p, &t);
    let s = scan(p, &t, a)?;
    let loudest = s.bands.iter().cloned().fold(-180.0, f32::max);
    let spectrum: Vec<Value> = BAND_HZ
        .iter()
        .zip(&s.bands)
        .filter(|(_, &b)| b > -170.0)
        .map(|(hz, &b)| json!({ "freq_hz": hz, "rel_db": db((b - loudest).max(-90.0)) }))
        .collect();
    let out = json!({
        "target": name,
        "seconds": (s.seconds * 10.0).round() / 10.0,
        "spectrum_db": spectrum,
        "resonances": s.found.iter().map(resonance_json).collect::<Vec<_>>(),
    });
    note(ctx, "find_resonances", a, s.seconds, &name);
    Ok(out)
}

fn param(d: &Device, id: &str) -> f32 {
    d.params.get(id).copied().unwrap_or_else(|| {
        studio_engine::device_info(&d.kind)
            .and_then(|i| i.params.iter().find(|p| p.id == id))
            .map(|p| p.default)
            .unwrap_or(0.0)
    })
}

fn chain<'a>(p: &'a Project, t: &Target) -> Option<&'a [Device]> {
    match t {
        Target::Master => Some(&p.master.effects),
        Target::Track(id) => p.track(*id).map(|t| t.bus.effects.as_slice()),
    }
}

/// The target's Resonance EQ, added (end of a track's chain, before a master limiter) if missing.
fn resonance_eq(plan: &mut Plan, t: &Target) -> Result<Id, String> {
    let effects = chain(plan.project(), t).ok_or("the track vanished")?;
    if let Some(d) = effects
        .iter()
        .find(|d| d.kind == "fx.eq" && d.name == EQ_NAME)
    {
        return Ok(d.id);
    }
    let (track, index) = match t {
        Target::Master => (
            None,
            effects
                .iter()
                .position(|d| matches!(d.kind.as_str(), "fx.limiter" | "fx.clipper")),
        ),
        Target::Track(id) => (Some(*id), None),
    };
    plan.create(Command::AddEffect {
        track,
        kind: "fx.eq".into(),
        name: Some(EQ_NAME.into()),
        index,
    })
}

fn tame_resonances(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let max_cuts = args::opt_u64(a, "max_cuts")?.unwrap_or(3).clamp(1, 4) as usize;
    let strength = args::f64_or(a, "strength", 0.7)?.clamp(0.0, 1.0) as f32;
    let dry_run = args::bool_or(a, "dry_run", false)?;
    let p = ctx.session.project();
    let t = target(p, a)?;
    let name = target_name(p, &t);
    let before = scan(p, &t, a)?;
    let picked: Vec<Resonance> = before.found.iter().take(max_cuts).copied().collect();
    if picked.is_empty() {
        note(ctx, "tame_resonances", a, before.seconds, &name);
        return Ok(
            json!({ "target": name, "applied": false, "note": "No resonances over the threshold: nothing to cut." }),
        );
    }
    let mut plan = Plan::new(ctx);
    let eq = resonance_eq(&mut plan, &t)?;
    let dev = plan
        .project()
        .tracks
        .iter()
        .flat_map(|t| t.bus.effects.iter())
        .chain(plan.project().master.effects.iter())
        .find(|d| d.id == eq)
        .cloned()
        .ok_or("the EQ vanished")?;
    // A slot already cutting near a resonance deepens; the others go to free slots.
    let mut used: Vec<&str> = Vec::new();
    let mut params = BTreeMap::new();
    let mut cuts = Vec::new();
    for r in &picked {
        let near = SLOTS.iter().find(|s| {
            !used.contains(s)
                && param(&dev, &format!("{s}_gain")) < 0.0
                && (param(&dev, &format!("{s}_freq")) / r.hz).log2().abs() < 0.2
        });
        let free = SLOTS
            .iter()
            .find(|s| !used.contains(s) && param(&dev, &format!("{s}_gain")) == 0.0);
        let Some(slot) = near.or(free) else {
            continue;
        };
        used.push(slot);
        let from = param(&dev, &format!("{slot}_gain"));
        let to = (from - r.excess_db * strength)
            .max(from - MAX_CUT_DB)
            .max(-18.0);
        params.insert(format!("{slot}_freq"), r.hz);
        params.insert(format!("{slot}_gain"), to);
        params.insert(format!("{slot}_q"), CUT_Q);
        if matches!(*slot, "b1" | "b4") {
            params.insert(format!("{slot}_shape"), 0.0);
        }
        cuts.push(json!({
            "freq_hz": r.hz,
            "sounds": label(r.hz),
            "excess_db": db(r.excess_db),
            "gain_db": db(to),
            "change": format!("{EQ_NAME} on {name}: bell {from:+.1} → {to:+.1} dB at {:.0} Hz, Q {CUT_Q} ({} ring {:.1} dB over its neighbours)", r.hz, label(r.hz), r.excess_db),
        }));
    }
    if cuts.is_empty() {
        return Err(format!(
            "the {EQ_NAME} on {name} has no free band: clear one, or remove it and run again"
        ));
    }
    plan.push(Command::SetParams { device: eq, params })?;
    let mut out = json!({ "target": name, "cuts": cuts });
    if dry_run {
        out["applied"] = json!(false);
        note(ctx, "tame_resonances", a, before.seconds, &name);
        return Ok(out);
    }
    let after = scan(plan.project(), &t, a)?;
    let excess_after = |hz: f32| {
        let i = BAND_HZ.iter().position(|&b| b == hz).unwrap_or(0);
        let lo = i.saturating_sub(ENVELOPE_SPAN);
        let hi = (i + ENVELOPE_SPAN).min(BANDS - 1);
        let mut around: Vec<f32> = (lo..=hi)
            .filter(|&j| j != i)
            .map(|j| after.bands[j])
            .collect();
        around.sort_by(f32::total_cmp);
        after.bands[i] - around[around.len() / 2]
    };
    out["after"] = json!(picked
        .iter()
        .map(|r| json!({ "freq_hz": r.hz, "excess_db_before": db(r.excess_db), "excess_db_after": db(excess_after(r.hz)) }))
        .collect::<Vec<_>>());
    out["remaining"] = json!(after.found.iter().map(resonance_json).collect::<Vec<_>>());
    plan.commit(ctx)?;
    out["applied"] = json!(true);
    out["undo"] = json!("One undo step.");
    note(ctx, "tame_resonances", a, after.seconds, &name);
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Studio;

    fn noise_with_ring(ring_hz: f32, ring_amp: f32) -> Stereo {
        // Pink-ish noise (white through a gentle low pass) plus a sine ring.
        let sr = 48_000u32;
        let n = sr as usize;
        let mut seed = 0x1234_5678u32;
        let mut lp = 0f32;
        let left: Vec<f32> = (0..n)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let w = (seed as f32 / u32::MAX as f32) * 2.0 - 1.0;
                lp += 0.05 * (w - lp);
                lp + ring_amp * (std::f32::consts::TAU * ring_hz * i as f32 / sr as f32).sin()
            })
            .collect();
        Stereo {
            sample_rate: sr,
            right: left.clone(),
            left,
        }
    }

    #[test]
    fn a_ring_in_noise_is_found_and_smooth_noise_is_not() {
        let clean = third_octaves(&noise_with_ring(1000.0, 0.0));
        assert!(resonances(&clean, 4.0, 100.0).is_empty(), "{clean:?}");
        let rung = third_octaves(&noise_with_ring(5000.0, 0.02));
        let found = resonances(&rung, 4.0, 100.0);
        assert_eq!(found[0].hz, 5000.0, "{found:?}");
        assert_eq!(label(found[0].hz), "sibilant");
    }

    #[test]
    fn find_and_tame_on_a_track_in_one_undo_step() {
        let mut s = Studio::new();
        // A bright saw-like chord: harmonics give peaks over the envelope.
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "A4:4" }),
        );
        let before = s.project().clone();
        let v = s.ok(
            "find_resonances",
            json!({ "track": "Lead", "seconds": 1.0, "threshold_db": 3.0 }),
        );
        assert_eq!(v["target"], "Lead");
        assert_eq!(s.project(), &before, "finding changes nothing");
        assert!(v["spectrum_db"].as_array().unwrap().len() >= 30);
        let found = v["resonances"].as_array().unwrap();
        assert!(!found.is_empty(), "{v}");

        let dry = s.ok(
            "tame_resonances",
            json!({ "track": "Lead", "seconds": 1.0, "threshold_db": 3.0, "dry_run": true }),
        );
        assert_eq!(dry["applied"], false);
        assert_eq!(s.project(), &before);

        let t = s.ok(
            "tame_resonances",
            json!({ "track": "Lead", "seconds": 1.0, "threshold_db": 3.0, "max_cuts": 2 }),
        );
        assert_eq!(t["applied"], true, "{t}");
        for r in t["after"].as_array().unwrap() {
            assert!(
                r["excess_db_after"].as_f64().unwrap() < r["excess_db_before"].as_f64().unwrap(),
                "{t}"
            );
        }
        let lead = &s.project().tracks[0];
        let eq = lead.bus.effects.iter().find(|d| d.name == EQ_NAME).unwrap();
        assert!(eq.params["b2_gain"] < 0.0 && eq.params["b2_q"] == CUT_Q);
        s.ok("undo", json!({}));
        assert_eq!(s.project(), &before, "one undo step");
    }

    #[test]
    fn the_master_eq_goes_before_the_limiter() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "A4:4" }),
        );
        s.ok(
            "add_effect",
            json!({ "track": "master", "effect": "fx.limiter" }),
        );
        let t = s.ok(
            "tame_resonances",
            json!({ "seconds": 1.0, "threshold_db": 3.0 }),
        );
        assert_eq!(t["applied"], true, "{t}");
        let kinds: Vec<&str> = s
            .project()
            .master
            .effects
            .iter()
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(kinds[0], EQ_NAME, "{kinds:?}");
        assert!(s
            .call("find_resonances", json!({ "track": "Nope" }))
            .is_err());
    }
}
