//! Matching a reference: move the master toward a reference track's tonal balance, loudness and
//! (optionally) width, in one undo step. `compare_to_reference` says what differs; this does it.
//!
//! The moves are measured, not guessed: the mix is rendered with each stage applied on a scratch
//! copy (the plan's project) and the next stage corrects what is left.

use super::analysis::db;
use super::mixfix::{find_device, param};
use super::reference::{band_centre, load_reference, Profile};
use super::render::{range, SAMPLE_RATE};
use crate::plan::{reply, Plan};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use studio_core::{Command, Id, Project, Source};

pub const EQ_NAME: &str = "Reference Match EQ";
pub const LIMITER_NAME: &str = "Reference Match Limiter";
pub const UTILITY_NAME: &str = "Reference Match Utility";

/// Differences under this (dB) are left alone.
const TOLERANCE_DB: f32 = 1.0;
/// The most one EQ band moves.
const MAX_EQ_DB: f32 = 6.0;
const CEILING_DB: f32 = -1.0;

/// The master EQ's four bands: which analysis bands each one answers for, its slot, centre and
/// whether it is a shelf.
const EQ_BANDS: [(&[&str], &str, f32, bool); 4] = [
    (&["sub", "bass"], "b1", 120.0, true),
    (&["low_mid"], "b2", 350.0, false),
    (&["mid", "high_mid"], "b3", 0.0, false),
    (&["air"], "b4", 8000.0, true),
];

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "match_reference",
        description: "Move the master toward a reference WAV (`path`, as in compare_to_reference), in ONE undo step, and report the comparison before and after. Tone: a \"Reference Match EQ\" (fx.eq) on the master, ahead of any limiter, gets a low shelf (sub+bass), bells at low_mid and at whichever of mid/high_mid is further off, and a high shelf (air), each moved `strength` (default 0.7) of the measured difference, at most ±6 dB, then refined once from a second measurement. Loudness: the master fader, or, when the peaks leave no room, a \"Reference Match Limiter\" (fx.limiter, ceiling -1 dB) at the end of the master chain driven to the reference's LUFS. `width: true` also sets a \"Reference Match Utility\" (fx.utility) width toward the reference's mid/high width. `tone`/`loudness` false skip those stages. Running it again re-uses the same devices.",
        input_schema: || json!({ "type": "object", "properties": {
            "path": { "type": "string", "description": "Reference WAV: absolute, under the data directory, or the name of one imported before" },
            "from_beats": { "type": "number", "description": "Where the mix starts, default 0" },
            "seconds": { "type": "number", "description": "How much of the mix; default to the end plus a 2 s tail" },
            "ref_from_seconds": { "type": "number", "description": "Where the reference starts, default 0" },
            "ref_seconds": { "type": "number", "description": "How much of the reference, default all of it" },
            "strength": { "type": "number", "description": "How far tone and width move toward the reference, 0..1, default 0.7 (loudness is matched fully)" },
            "tone": { "type": "boolean", "description": "Match tonal balance, default true" },
            "loudness": { "type": "boolean", "description": "Match integrated loudness, default true" },
            "width": { "type": "boolean", "description": "Match mid/high width, default false" },
        }, "required": ["path"] }),
        call: match_reference,
    }]
}

/// The master device named `name` of `kind`, added at `index` (or the end) if missing.
fn master_device(
    plan: &mut Plan,
    kind: &str,
    name: &str,
    index: Option<usize>,
) -> Result<Id, String> {
    let found = plan
        .project()
        .master
        .effects
        .iter()
        .find(|d| d.kind == kind && d.name == name)
        .map(|d| d.id);
    match found {
        Some(id) => Ok(id),
        None => plan.create(Command::AddEffect {
            track: None,
            kind: kind.into(),
            name: Some(name.into()),
            index,
        }),
    }
}

/// Where a tone stage goes on the master: before the first limiter or clipper.
fn before_limiting(p: &Project) -> Option<usize> {
    p.master
        .effects
        .iter()
        .position(|d| matches!(d.kind.as_str(), "fx.limiter" | "fx.clipper"))
}

fn measure(p: &Project, from: f64, seconds: f64) -> Profile {
    Profile::measure(&studio_engine::render(p, SAMPLE_RATE, from, Some(seconds)))
}

/// Mix minus reference balance, per analysis band.
fn balance_diff(mix: &Profile, reference: &Profile) -> BTreeMap<&'static str, f32> {
    mix.balance()
        .into_iter()
        .zip(reference.balance())
        .map(|((n, m), (_, r))| (n, m - r))
        .collect()
}

/// One pass of the tone stage: moves each EQ band `strength` of the way. Returns the changes.
fn tone_pass(
    plan: &mut Plan,
    mix: &Profile,
    reference: &Profile,
    strength: f32,
) -> Result<Vec<String>, String> {
    let diff = balance_diff(mix, reference);
    let mut moves = Vec::new();
    let mut params = BTreeMap::new();
    let index = before_limiting(plan.project());
    let mut eq = None;
    for (bands, slot, centre, shelf) in EQ_BANDS {
        // The band of the group that is furthest off answers for it.
        let Some((band, d)) = bands
            .iter()
            .filter_map(|b| diff.get(b).map(|d| (*b, *d)))
            .max_by(|x, y| x.1.abs().total_cmp(&y.1.abs()))
        else {
            continue;
        };
        if d.abs() < TOLERANCE_DB {
            continue;
        }
        let id = match eq {
            Some(id) => id,
            None => {
                let id = master_device(plan, "fx.eq", EQ_NAME, index)?;
                eq = Some(id);
                id
            }
        };
        let dev = find_device(plan.project(), id).ok_or("the EQ vanished")?;
        let freq = if centre > 0.0 {
            centre
        } else {
            band_centre(band)
        };
        let from = param(dev, &format!("{slot}_gain"));
        let to = (from - d * strength).clamp(-MAX_EQ_DB, MAX_EQ_DB);
        if (to - from).abs() < 0.1 {
            continue;
        }
        params.insert(format!("{slot}_freq"), freq);
        params.insert(format!("{slot}_gain"), to);
        params.insert(format!("{slot}_q"), if shelf { 0.71 } else { 0.9 });
        if matches!(slot, "b1" | "b4") {
            params.insert(format!("{slot}_shape"), if shelf { 1.0 } else { 0.0 });
        }
        moves.push(format!(
            "{EQ_NAME} {} {from:+.1} → {to:+.1} dB at {freq:.0} Hz ({band} was {d:+.1} dB against the reference)",
            if shelf { "shelf" } else { "bell" }
        ));
    }
    if let (Some(device), false) = (eq, params.is_empty()) {
        plan.push(Command::SetParams { device, params })?;
    }
    Ok(moves)
}

/// The loudness stage: fader when the peaks allow, else a limiter driven toward the reference.
fn loudness_stage(
    plan: &mut Plan,
    target: f32,
    from: f64,
    seconds: f64,
) -> Result<Vec<String>, String> {
    let mut moves = Vec::new();
    let now = measure(plan.project(), from, seconds);
    let Some(l) = now.loudness_lufs else {
        return Ok(moves);
    };
    let need = target - l;
    if need.abs() < TOLERANCE_DB {
        return Ok(moves);
    }
    let fader = plan.project().master.volume_db;
    if need < 0.0 || now.peak_db + need <= CEILING_DB {
        let to = (fader + need).clamp(-144.0, 24.0);
        plan.push(Command::SetMasterVolume { volume_db: to })?;
        moves.push(format!(
            "master fader {fader:.1} → {to:.1} dB ({l:.1} → about {target:.1} LUFS)"
        ));
        return Ok(moves);
    }
    // Peaks in the way: a limiter, fader at unity-or-less so it cannot push past the ceiling.
    let existing = plan
        .project()
        .master
        .effects
        .iter()
        .find(|d| d.kind == "fx.limiter" && !d.bypass)
        .map(|d| d.id);
    let lim = match existing {
        Some(id) => id,
        None => master_device(plan, "fx.limiter", LIMITER_NAME, None)?,
    };
    if fader > 0.0 {
        plan.push(Command::SetMasterVolume { volume_db: 0.0 })?;
        moves.push(format!(
            "master fader {fader:.1} → 0.0 dB (after the limiter, a boost would pass its ceiling)"
        ));
    }
    let dev = find_device(plan.project(), lim).ok_or("the limiter vanished")?;
    let start = param(dev, "input");
    let mut input = start;
    // A limiter is not linear: aim, measure, correct, twice.
    let mut gap = need + fader.max(0.0);
    for _ in 0..3 {
        input = (input + gap).clamp(0.0, 24.0);
        let mut params = BTreeMap::new();
        params.insert("input".to_string(), input);
        params.insert("ceiling".to_string(), CEILING_DB);
        plan.push(Command::SetParams {
            device: lim,
            params,
        })?;
        let after = measure(plan.project(), from, seconds);
        gap = target - after.loudness_lufs.unwrap_or(target);
        if gap.abs() < 0.5 || input >= 24.0 {
            break;
        }
    }
    let name = find_device(plan.project(), lim)
        .map(|d| d.name.clone())
        .unwrap_or_default();
    moves.push(format!(
        "{name} input {start:.1} → {input:.1} dB, ceiling {CEILING_DB} dB (the peaks left no room for the fader: {:.1} dB short of the reference's loudness)",
        need
    ));
    Ok(moves)
}

/// Sets the master utility's width so the mix's mid/high side level moves toward the reference.
fn width_stage(
    plan: &mut Plan,
    mix: &Profile,
    reference: &Profile,
    strength: f32,
) -> Result<Vec<String>, String> {
    let side = |p: &Profile| (p.width_by_region[1].1 + p.width_by_region[2].1) * 0.5;
    let d = side(mix) - side(reference);
    if d.abs() < 2.0 * TOLERANCE_DB || side(mix) <= -59.0 {
        // A mono mix has no side to scale: width cannot widen it.
        return Ok(Vec::new());
    }
    let u = master_device(
        plan,
        "fx.utility",
        UTILITY_NAME,
        before_limiting(plan.project()),
    )?;
    let dev = find_device(plan.project(), u).ok_or("the utility vanished")?;
    let from = param(dev, "width");
    let to = (from * 10f32.powf(-d * strength / 20.0)).clamp(0.5, 1.6);
    plan.push(Command::SetParam {
        device: u,
        param: "width".into(),
        value: to,
    })?;
    Ok(vec![format!(
        "{UTILITY_NAME} width {from:.2} → {to:.2} (mid/high side was {d:+.1} dB against the reference)"
    )])
}

fn summary(mix: &Profile, reference: &Profile) -> Value {
    let diff = balance_diff(mix, reference);
    json!({
        "loudness_lufs": mix.loudness_lufs.map(db),
        "loudness_diff_lu": match (mix.loudness_lufs, reference.loudness_lufs) {
            (Some(m), Some(r)) => json!(db(m - r)),
            _ => Value::Null,
        },
        "peak_db": db(mix.peak_db),
        "balance_diff_db": diff.iter().map(|(n, d)| ((*n).to_string(), json!(db(*d)))).collect::<serde_json::Map<_, _>>(),
        "width_diff_db": db(mix.width_db - reference.width_db),
    })
}

fn match_reference(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (reference, imported) = load_reference(ctx, a)?;
    let rp = Profile::measure(&reference);
    let (from, seconds) = range(a)?;
    let strength = args::f64_or(a, "strength", 0.7)?.clamp(0.0, 1.0) as f32;
    let tone = args::bool_or(a, "tone", true)?;
    let loudness = args::bool_or(a, "loudness", true)?;
    let width = args::bool_or(a, "width", false)?;
    let mix = studio_engine::render(ctx.session.project(), SAMPLE_RATE, from, seconds);
    let secs = mix.seconds();
    let before = Profile::measure(&mix);
    if before.loudness_lufs.is_none() {
        return Err("the mix is silent in that range: nothing to match".into());
    }
    let mut plan = Plan::new(ctx);
    let mut changes = Vec::new();
    if tone {
        changes.extend(tone_pass(&mut plan, &before, &rp, strength)?);
        // Refine from what the EQ actually did (bands overlap, shelves spill).
        let now = measure(plan.project(), from, secs);
        changes.extend(tone_pass(&mut plan, &now, &rp, strength)?);
    }
    if width {
        let now = measure(plan.project(), from, secs);
        changes.extend(width_stage(&mut plan, &now, &rp, strength)?);
    }
    if loudness {
        // Loudness is matched fully: half-way louder is still not level-matched.
        let goal = rp.loudness_lufs.unwrap_or(-14.0);
        changes.extend(loudness_stage(&mut plan, goal, from, secs)?);
    }
    let after = measure(plan.project(), from, secs);
    let mut out = json!({
        "reference": imported.file_name().map(|n| n.to_string_lossy().into_owned()),
        "before": summary(&before, &rp),
        "after": summary(&after, &rp),
        "changes": changes,
    });
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "seconds": secs, "tool": "match_reference" }),
    );
    if plan.is_empty() {
        out["applied"] = json!(false);
        out["note"] = json!("Already within tolerance of the reference: nothing changed.");
        return Ok(out);
    }
    plan.commit(ctx)?;
    out["applied"] = json!(true);
    out["undo"] = json!("All of these changes are one undo step.");
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::{json, Value};
    use studio_engine::Stereo;

    fn write(s: &Studio, name: &str, a: &Stereo) -> String {
        std::fs::create_dir_all(&s.data_dir).unwrap();
        let p = s.data_dir.join(name);
        studio_engine::wav::write(&p, a).unwrap();
        p.display().to_string()
    }

    fn abs_diff(v: &Value, band: &str) -> f64 {
        v["balance_diff_db"][band].as_f64().unwrap().abs()
    }

    #[test]
    fn the_master_moves_toward_a_reference_in_one_undo_step() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic", "notes": "C4:1 E4:1 G4:1 C5:1" }),
        );
        // The reference: the same part, brighter and 6 dB louder.
        let mut ref_project = s.project().clone();
        ref_project.master.volume_db = 6.0;
        let audio = studio_engine::render(&ref_project, 48_000, 0.0, Some(3.0));
        let mut bright = audio.clone();
        // Crude brightening: add the first difference (a gentle high boost).
        for ch in [&mut bright.left, &mut bright.right] {
            let orig = ch.clone();
            for i in 1..ch.len() {
                ch[i] = orig[i] + 1.5 * (orig[i] - orig[i - 1]);
            }
        }
        let path = write(&s, "bright.wav", &bright);
        let before = s.project().clone();
        let v = s.ok(
            "match_reference",
            json!({ "path": path, "seconds": 3.0, "strength": 1.0 }),
        );
        assert_eq!(v["applied"], true, "{v}");
        let b = &v["before"];
        let a = &v["after"];
        assert!(abs_diff(a, "high_mid") < abs_diff(b, "high_mid"), "{v}");
        let lb = b["loudness_diff_lu"].as_f64().unwrap().abs();
        let la = a["loudness_diff_lu"].as_f64().unwrap().abs();
        assert!(la < lb && la < 1.5, "{v}");
        assert!(
            a["peak_db"].as_f64().unwrap() < 0.0,
            "never over full scale: {v}"
        );
        assert!(s
            .project()
            .master
            .effects
            .iter()
            .any(|d| d.name == super::EQ_NAME));

        // Again: the same devices are reused, not stacked.
        s.ok(
            "match_reference",
            json!({ "path": "bright.wav", "seconds": 3.0 }),
        );
        let eqs = s
            .project()
            .master
            .effects
            .iter()
            .filter(|d| d.name == super::EQ_NAME)
            .count();
        assert_eq!(eqs, 1);

        s.ok("undo", json!({}));
        s.ok("undo", json!({}));
        assert_eq!(
            s.project().master,
            before.master,
            "two calls, two undo steps"
        );
    }

    #[test]
    fn a_matched_mix_changes_nothing() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic", "notes": "C4:1 E4:1" }),
        );
        let audio = studio_engine::render(s.project(), 48_000, 0.0, Some(2.0));
        let path = write(&s, "same.wav", &audio);
        let before = s.project().clone();
        let v = s.ok(
            "match_reference",
            json!({ "path": path, "seconds": 2.0, "width": true }),
        );
        assert_eq!(v["applied"], false, "{v}");
        assert_eq!(s.project(), &before);
    }
}
