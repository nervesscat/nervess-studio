//! Gain staging: every instrument and audio track feeds its effect chain at a sensible level
//! (by default -18 dBFS RMS, where analog-modelled compressors, saturators and amps are
//! calibrated), with the faders compensating so the mix balance stays as it was.

use super::analysis::{db, par_map};
use super::render::{range, SAMPLE_RATE};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, Id, Project, Source, TrackKind};
use studio_engine::analysis::to_db;
use studio_engine::Stereo;

/// The utility `gain_stage` puts first on each chain (and finds there again).
pub const TRIM_NAME: &str = "Gain Trim";
const DEFAULT_TARGET_DB: f64 = -18.0;
/// Trims within this (dB) of where they should be are left alone.
const TOLERANCE_DB: f32 = 0.5;
/// fx.utility's gain range.
const MIN_GAIN_DB: f32 = -60.0;
const MAX_GAIN_DB: f32 = 24.0;

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "gain_stage",
        description: "Gain-stage the tracks in ONE undo step: measure what each instrument or audio track sends into its effect chain (rendered alone with its effects bypassed), and set a \"Gain Trim\" (fx.utility, first on the chain; reused if there) so it reaches `target_db` (default -18 dBFS RMS, or peak with `measure: \"peak\"`, e.g. -6). With `keep_balance` (default true) each fader moves the opposite way, so the mix sounds as loud as before, only the chains are driven properly (non-linear effects - drive, compressors, amps - will respond to the new level, which is the point). `tracks` limits it to some tracks (ids or names). Reports, per track, the level measured, the trim and the fader change. `dry_run: true` only reports.",
        input_schema: || json!({ "type": "object", "properties": {
            "target_db": { "type": "number", "description": "Level into each chain, default -18 (RMS) " },
            "measure": { "type": "string", "enum": ["rms", "peak"], "description": "What target_db means, default rms" },
            "keep_balance": { "type": "boolean", "description": "Move each fader by the opposite of its trim, default true" },
            "tracks": { "type": "array", "items": { "type": ["integer", "string"] }, "description": "Only these tracks; default every instrument and audio track that plays" },
            "from_beats": { "type": "number", "description": "Where to start measuring, default 0" },
            "seconds": { "type": "number", "description": "How long; default to the end plus a 2 s tail" },
            "dry_run": { "type": "boolean" },
        } }),
        call: gain_stage,
    }]
}

/// The track's source alone: its instrument or clips, with its own effects bypassed (a Gain Trim
/// counts as an effect too), at unity fader and centre pan, without the master chain.
fn source_only(p: &Project, track: Id) -> Project {
    let mut p = p.clone();
    let mut keep = vec![track];
    let mut at = p.track(track).and_then(|t| t.group);
    while let Some(g) = at.filter(|g| !keep.contains(g)) {
        keep.push(g);
        at = p.track(g).and_then(|t| t.group);
    }
    for t in &mut p.tracks {
        t.solo = false;
        t.mute = !keep.contains(&t.id);
        t.sends.clear();
        if t.id == track || t.kind == TrackKind::Group {
            for d in &mut t.bus.effects {
                d.bypass = true;
            }
            t.bus.volume_db = 0.0;
            t.bus.pan = 0.0;
        }
    }
    p.master.effects.clear();
    p.master.volume_db = 0.0;
    p
}

fn levels(a: &Stereo) -> (f32, f32) {
    let mut peak = 0f32;
    let mut sum = 0f64;
    for (&l, &r) in a.left.iter().zip(&a.right) {
        peak = peak.max(l.abs()).max(r.abs());
        sum += (l * l + r * r) as f64 * 0.5;
    }
    // RMS over the part that plays: silence before and after a short part would read it low.
    let window = (a.sample_rate as usize / 10).max(1);
    let loud: Vec<f64> = a
        .left
        .chunks(window)
        .zip(a.right.chunks(window))
        .map(|(l, r)| {
            l.iter()
                .zip(r)
                .map(|(x, y)| ((x * x + y * y) * 0.5) as f64)
                .sum::<f64>()
                / l.len() as f64
        })
        .collect();
    let top = loud.iter().cloned().fold(0.0, f64::max);
    // Windows within 40 dB of the loudest carry the part.
    let playing: Vec<f64> = loud.into_iter().filter(|&m| m > top * 1e-4).collect();
    let ms = if playing.is_empty() {
        sum / a.len().max(1) as f64
    } else {
        playing.iter().sum::<f64>() / playing.len() as f64
    };
    (to_db(ms.sqrt() as f32), to_db(peak))
}

fn chosen_tracks(p: &Project, a: &Value) -> Result<Vec<Id>, String> {
    let any_solo = p.tracks.iter().any(|t| t.solo);
    match a.get("tracks") {
        None | Some(Value::Null) => Ok(p
            .tracks
            .iter()
            .filter(|t| matches!(t.kind, TrackKind::Instrument | TrackKind::Audio))
            .filter(|t| !t.mute && (!any_solo || t.solo))
            .map(|t| t.id)
            .collect()),
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| {
                let id = resolve::track(p, v)?;
                match p.track(id).map(|t| t.kind) {
                    Some(TrackKind::Instrument | TrackKind::Audio) => Ok(id),
                    _ => Err(format!(
                        "{v}: only instrument and audio tracks are gain-staged"
                    )),
                }
            })
            .collect(),
        Some(_) => Err("`tracks` is a list of track ids or names".into()),
    }
}

fn gain_stage(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (from, seconds) = range(a)?;
    let target = args::f64_or(a, "target_db", DEFAULT_TARGET_DB)?.clamp(-40.0, 0.0) as f32;
    let peak_mode = match args::opt_str(a, "measure")? {
        None | Some("rms") => false,
        Some("peak") => true,
        Some(m) => return Err(format!("`measure` is \"rms\" or \"peak\", not {m:?}")),
    };
    let keep_balance = args::bool_or(a, "keep_balance", true)?;
    let dry_run = args::bool_or(a, "dry_run", false)?;
    let p = ctx.session.project();
    let tracks = chosen_tracks(p, a)?;
    // The source levels do not depend on the plan (trims and faders are bypassed when measured,
    // the other tracks muted), so each track alone renders side by side first.
    let measured = par_map(&tracks, |&id| {
        p.track(id).map(|_| {
            let audio = studio_engine::render(&source_only(p, id), SAMPLE_RATE, from, seconds);
            (audio.seconds(), levels(&audio))
        })
    });
    let mut plan = Plan::new(ctx);
    let mut report = Vec::new();
    let mut rendered = 0.0;
    for (id, m) in tracks.into_iter().zip(measured) {
        let p = plan.project();
        let Some(t) = p.track(id) else { continue };
        let Some((secs, (rms, peak))) = m else {
            continue;
        };
        let name = t.name.clone();
        rendered = secs;
        if peak <= -100.0 {
            report.push(json!({ "track": id, "name": name, "silent": true }));
            continue;
        }
        let level = if peak_mode { peak } else { rms };
        let existing = t
            .bus
            .effects
            .iter()
            .find(|d| d.kind == "fx.utility" && d.name == TRIM_NAME);
        let current = existing
            .map(|d| d.params.get("gain").copied().unwrap_or(0.0))
            .unwrap_or(0.0);
        // The source level does not depend on the trim (it is bypassed when measured).
        let trim = (target - level).clamp(MIN_GAIN_DB, MAX_GAIN_DB);
        let change = trim - current;
        let mut entry = json!({
            "track": id,
            "name": name,
            "source_rms_db": db(rms),
            "source_peak_db": db(peak),
            "trim_db": db(trim),
        });
        if change.abs() < TOLERANCE_DB {
            entry["unchanged"] = json!(true);
            report.push(entry);
            continue;
        }
        let fader_from = t.bus.volume_db;
        let trim_id = match existing.map(|d| d.id) {
            Some(d) => d,
            None => plan.create(Command::AddEffect {
                track: Some(id),
                kind: "fx.utility".into(),
                name: Some(TRIM_NAME.into()),
                index: Some(0),
            })?,
        };
        plan.push(Command::SetParam {
            device: trim_id,
            param: "gain".into(),
            value: trim,
        })?;
        if keep_balance {
            let fader_to = (fader_from - change).clamp(-144.0, 24.0);
            plan.push(Command::SetTrackVolume {
                track: id,
                volume_db: fader_to,
            })?;
            entry["fader_db"] = json!({ "from": db(fader_from), "to": db(fader_to) });
        }
        entry["change"] = json!(format!(
            "{name}: {TRIM_NAME} {current:+.1} → {trim:+.1} dB (source {} {level:.1} dBFS → {target:.1}){}",
            if peak_mode { "peak" } else { "RMS" },
            if keep_balance {
                format!(", fader {fader_from:.1} → {:.1} dB to keep the balance", (fader_from - change).clamp(-144.0, 24.0))
            } else {
                String::new()
            }
        ));
        report.push(entry);
    }
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "seconds": rendered, "tool": "gain_stage" }),
    );
    let mut out = json!({
        "target_db": target,
        "measure": if peak_mode { "peak" } else { "rms" },
        "tracks": report,
    });
    if dry_run || plan.is_empty() {
        out["applied"] = json!(false);
        return Ok(out);
    }
    let changes = plan.len();
    plan.commit(ctx)?;
    out["applied"] = json!(true);
    out["commands"] = json!(changes);
    out["undo"] = json!("One undo step.");
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Studio;

    fn master_rms(s: &Studio) -> f32 {
        let a = studio_engine::render(s.project(), SAMPLE_RATE, 0.0, Some(2.0));
        levels(&a).0
    }

    #[test]
    fn tracks_hit_the_target_and_the_balance_holds() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "notes": "C2:2 G2:2" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C5:1*4" }),
        );
        s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Lead", "volume_db": -6.0 }] }),
        );
        let before = s.project().clone();
        let loud = master_rms(&s);
        let v = s.ok("gain_stage", json!({ "seconds": 2.0 }));
        assert_eq!(v["applied"], true, "{v}");
        let lead = s
            .project()
            .tracks
            .iter()
            .find(|t| t.name == "Lead")
            .unwrap()
            .clone();
        assert_eq!(lead.bus.effects[0].name, TRIM_NAME, "first on the chain");
        // Into the chain at -18 dBFS RMS now.
        let staged = studio_engine::render(
            &{
                let mut p = source_only(s.project(), lead.id);
                p.track_mut(lead.id).unwrap().bus.effects[0].bypass = false;
                p
            },
            SAMPLE_RATE,
            0.0,
            Some(2.0),
        );
        assert!((levels(&staged).0 + 18.0).abs() < 0.6, "{v}");
        // Faders compensate: the mix is as loud as before.
        assert!((master_rms(&s) - loud).abs() < 0.3, "{v}");
        // Again: already staged, nothing to do.
        let again = s.ok("gain_stage", json!({ "seconds": 2.0 }));
        assert_eq!(again["applied"], false, "{again}");
        s.ok("undo", json!({}));
        assert_eq!(s.project(), &before, "one undo step");
    }

    #[test]
    fn peak_mode_without_balance_and_dry_run() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic", "notes": "C4:2" }),
        );
        let before = s.project().clone();
        let v = s.ok(
            "gain_stage",
            json!({ "seconds": 2.0, "measure": "peak", "target_db": -6.0, "dry_run": true }),
        );
        assert_eq!(v["applied"], false);
        assert_eq!(s.project(), &before);
        let v = s.ok("gain_stage", json!({ "seconds": 2.0, "measure": "peak", "target_db": -6.0, "keep_balance": false, "tracks": ["Keys"] }));
        assert_eq!(v["applied"], true, "{v}");
        assert_eq!(s.project().tracks[0].bus.volume_db, 0.0, "fader untouched");
        assert!(s.call("gain_stage", json!({ "measure": "lufs" })).is_err());
        assert!(s.call("gain_stage", json!({ "tracks": ["Nope"] })).is_err());
    }
}
