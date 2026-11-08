//! Auto compression: a compressor set from the track's measured level instead of by guesswork.
//! The threshold is placed so the compressor takes off the reduction asked for (on average,
//! while the part plays), checked by rendering and corrected once, and the makeup gain brings the
//! track back to the level it had, so the balance holds.

use super::analysis::db;
use super::render::{range, SAMPLE_RATE};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use studio_core::{Command, Id, Project, Source, TrackKind};
use studio_engine::analysis::{rms_envelope, to_db};
use studio_engine::Stereo;

/// The compressor `auto_compress` adds (and finds again).
pub const NAME: &str = "Auto Compressor";

/// A style: ratio, attack (ms), release (ms), knee (dB), default reduction (dB), what it is for.
struct Style {
    name: &'static str,
    ratio: f32,
    attack: f32,
    release: f32,
    knee: f32,
    reduction: f32,
    about: &'static str,
}

const STYLES: [Style; 4] = [
    Style {
        name: "gentle",
        ratio: 2.0,
        attack: 20.0,
        release: 200.0,
        knee: 10.0,
        reduction: 2.0,
        about: "barely there: evens out a part without changing its character",
    },
    Style {
        name: "control",
        ratio: 3.0,
        attack: 10.0,
        release: 120.0,
        knee: 6.0,
        reduction: 4.0,
        about: "holds a part steady in the mix (bass, keys, vocals)",
    },
    Style {
        name: "punch",
        ratio: 4.0,
        attack: 25.0,
        release: 80.0,
        knee: 3.0,
        reduction: 4.0,
        about: "slow attack lets the transient through, then clamps the body: drums, plucks",
    },
    Style {
        name: "squash",
        ratio: 8.0,
        attack: 2.0,
        release: 60.0,
        knee: 2.0,
        reduction: 8.0,
        about: "heavy and obvious: room mics, parallel crush, aggressive bass",
    },
];

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "auto_compress",
        description: "Compress a track by measurement, in ONE undo step: an \"Auto Compressor\" (fx.compressor) at the end of its chain (reused if there) in a `style` - gentle (2:1, slow), control (3:1, default), punch (4:1, 25 ms attack lets transients through), squash (8:1, fast) - with its threshold placed from the track's measured level so it takes off `reduction_db` on average while the part plays (default 2/4/4/8 by style), checked by rendering and corrected once, and makeup gain that brings the track back to its level so the balance holds. Reports the threshold, the measured average and largest reduction, and the crest factor (peak to RMS) before and after. `dry_run: true` reports without changing anything.",
        input_schema: || json!({ "type": "object", "properties": {
            "track": { "type": ["integer", "string"], "description": "Track id or name" },
            "style": { "type": "string", "enum": ["gentle", "control", "punch", "squash"], "description": "Default control" },
            "reduction_db": { "type": "number", "description": "Average gain reduction to aim for, 0.5..20 dB" },
            "from_beats": { "type": "number", "description": "Where to measure from, default 0" },
            "seconds": { "type": "number", "description": "How long to measure; default to the end plus a 2 s tail" },
            "dry_run": { "type": "boolean" },
        }, "required": ["track"] }),
        call: auto_compress,
    }]
}

/// `track` alone, without the master chain.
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

/// Levels of the part while it plays: RMS over the 100 ms windows within 30 dB of the loudest,
/// the 75th percentile of those windows, and the peak.
struct Levels {
    rms: f32,
    p75: f32,
    peak: f32,
}

fn levels(a: &Stereo) -> Option<Levels> {
    let mut w = rms_envelope(a, a.sample_rate as usize / 10);
    let top = w.iter().cloned().fold(-180.0, f32::max);
    if top <= -100.0 {
        return None;
    }
    w.retain(|&x| x > top - 30.0);
    let rms = to_db(
        (w.iter().map(|&x| 10f64.powf(x as f64 / 10.0)).sum::<f64>() / w.len() as f64).sqrt()
            as f32,
    );
    let mut sorted = w.clone();
    sorted.sort_by(f32::total_cmp);
    let p75 = sorted[((sorted.len() - 1) as f32 * 0.75).round() as usize];
    let peak = to_db(
        a.left
            .iter()
            .chain(&a.right)
            .fold(0f32, |m, x| m.max(x.abs())),
    );
    Some(Levels { rms, p75, peak })
}

/// Largest reduction per 10 ms window of `wet` against `dry`.
fn max_reduction(dry: &Stereo, wet: &Stereo) -> f32 {
    let w = SAMPLE_RATE as usize / 100;
    rms_envelope(dry, w)
        .iter()
        .zip(rms_envelope(wet, w))
        .filter(|(d, _)| **d > -70.0)
        .map(|(d, e)| d - e)
        .fold(0f32, f32::max)
}

fn auto_compress(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (from, seconds) = range(a)?;
    let p = ctx.session.project();
    let track = resolve::track_arg(p, a, "track")?;
    let t = p.track(track).ok_or("no such track")?;
    if !matches!(
        t.kind,
        TrackKind::Instrument | TrackKind::Audio | TrackKind::Group
    ) {
        return Err(
            "compress an instrument, audio or group track; a return has no part of its own".into(),
        );
    }
    let name = t.name.clone();
    let style_name = args::opt_str(a, "style")?.unwrap_or("control");
    let style = STYLES
        .iter()
        .find(|s| s.name == style_name)
        .ok_or_else(|| format!("unknown style {style_name:?}: gentle, control, punch or squash"))?;
    let target = args::f64_or(a, "reduction_db", style.reduction as f64)?.clamp(0.5, 20.0) as f32;
    let dry_run = args::bool_or(a, "dry_run", false)?;
    let slope = 1.0 - 1.0 / style.ratio;

    let mut plan = Plan::new(ctx);
    let existing = plan.project().track(track).and_then(|t| {
        t.bus
            .effects
            .iter()
            .find(|d| d.kind == "fx.compressor" && d.name == NAME)
            .map(|d| d.id)
    });
    let comp = match existing {
        Some(d) => d,
        None => plan.create(Command::AddEffect {
            track: Some(track),
            kind: "fx.compressor".into(),
            name: Some(NAME.into()),
            index: None,
        })?,
    };
    let render_with = |p: &Project, bypass: bool| {
        let mut q = alone(p, track);
        for d in q
            .track_mut(track)
            .into_iter()
            .flat_map(|t| t.bus.effects.iter_mut())
        {
            if d.id == comp {
                d.bypass = bypass;
            }
        }
        studio_engine::render(&q, SAMPLE_RATE, from, seconds)
    };
    let dry = render_with(plan.project(), true);
    let secs = dry.seconds();
    let before = levels(&dry)
        .ok_or_else(|| format!("{name} is silent in that range: nothing to compress"))?;

    // Above the threshold, reduction = (level - threshold) * slope: aim with the loud windows.
    let mut threshold = (before.p75 - target / slope).clamp(-60.0, 0.0);
    let set = |plan: &mut Plan, threshold: f32, makeup: f32| {
        let params = BTreeMap::from([
            ("mode".to_string(), 0.0),
            ("threshold".to_string(), threshold),
            ("ratio".to_string(), style.ratio),
            ("attack".to_string(), style.attack),
            ("release".to_string(), style.release),
            ("knee".to_string(), style.knee),
            ("makeup".to_string(), makeup),
            ("auto_makeup".to_string(), 0.0),
            ("mix".to_string(), 1.0),
        ]);
        plan.push(Command::SetParams {
            device: comp,
            params,
        })
    };
    set(&mut plan, threshold, 0.0)?;
    let mut wet = render_with(plan.project(), false);
    let mut reduction = levels(&wet).map(|l| before.rms - l.rms).unwrap_or(0.0);
    if (reduction - target).abs() > 0.5 {
        threshold = (threshold + (reduction - target) / slope).clamp(-60.0, 0.0);
        set(&mut plan, threshold, 0.0)?;
        wet = render_with(plan.project(), false);
        reduction = levels(&wet).map(|l| before.rms - l.rms).unwrap_or(0.0);
    }
    let biggest = max_reduction(&dry, &wet);
    let makeup = reduction.clamp(0.0, 24.0);
    set(&mut plan, threshold, makeup)?;
    let made_up = render_with(plan.project(), false);
    let after = levels(&made_up).unwrap_or(Levels {
        rms: before.rms,
        p75: before.p75,
        peak: before.peak,
    });

    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "seconds": secs, "tool": "auto_compress", "target": name }),
    );
    let mut out = json!({
        "track": name,
        "device": comp,
        "style": style.name,
        "about": style.about,
        "settings": {
            "threshold_db": db(threshold),
            "ratio": style.ratio,
            "attack_ms": style.attack,
            "release_ms": style.release,
            "knee_db": style.knee,
            "makeup_db": db(makeup),
        },
        "input_rms_db": db(before.rms),
        "reduction_db": { "target": db(target), "average": db(reduction.max(0.0)), "largest": db(biggest) },
        "crest_db": { "before": db(before.peak - before.rms), "after": db(after.peak - after.rms) },
        "level_change_db": db(after.rms - before.rms),
    });
    if dry_run {
        out["applied"] = json!(false);
        return Ok(out);
    }
    plan.commit(ctx)?;
    out["applied"] = json!(true);
    out["undo"] = json!("One undo step.");
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn a_dynamic_part_is_evened_out_and_keeps_its_level() {
        let mut s = Studio::new();
        // Loud and soft notes: something to even out.
        s.ok("create_track", json!({ "name": "Keys", "instrument": "basic", "notes": "C4:0.5@1.0 E4:0.5@0.3 G4:0.5@1.0 C5:0.5@0.25 C4:0.5@1.0 E4:0.5@0.3 G4:0.5@1.0 C5:0.5@0.25" }));
        let before = s.project().clone();
        let v = s.ok(
            "auto_compress",
            json!({ "track": "Keys", "seconds": 2.0, "style": "squash" }),
        );
        assert_eq!(v["applied"], true, "{v}");
        let avg = v["reduction_db"]["average"].as_f64().unwrap();
        assert!((avg - 8.0).abs() < 2.5, "aimed at 8 dB: {v}");
        assert!(
            v["level_change_db"].as_f64().unwrap().abs() < 1.5,
            "makeup holds the level: {v}"
        );
        let keys = &s.project().tracks[0];
        let comp = keys.bus.effects.last().unwrap();
        assert_eq!(comp.name, super::NAME);
        assert_eq!(comp.params["ratio"], 8.0);
        // Again in another style: the same compressor, retuned.
        s.ok(
            "auto_compress",
            json!({ "track": "Keys", "seconds": 2.0, "style": "gentle" }),
        );
        assert_eq!(s.project().tracks[0].bus.effects.len(), 1);
        assert_eq!(s.project().tracks[0].bus.effects[0].params["ratio"], 2.0);
        s.ok("undo", json!({}));
        s.ok("undo", json!({}));
        assert_eq!(s.project(), &before);
    }

    #[test]
    fn dry_run_and_bad_arguments() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic", "notes": "C4:2" }),
        );
        let before = s.project().clone();
        let v = s.ok(
            "auto_compress",
            json!({ "track": "Keys", "seconds": 1.0, "dry_run": true }),
        );
        assert_eq!(v["applied"], false);
        assert_eq!(s.project(), &before);
        assert!(s
            .call(
                "auto_compress",
                json!({ "track": "Keys", "style": "crush" })
            )
            .is_err());
        assert!(s.call("auto_compress", json!({ "track": "Nope" })).is_err());
    }
}
