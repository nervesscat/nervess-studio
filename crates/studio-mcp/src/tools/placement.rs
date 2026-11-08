//! Stereo placement: spread the tracks across the stereo field the way an engineer would, in
//! one undo step. Low end and the lead stay in the middle; everything else alternates left and
//! right so that each frequency range is balanced between the sides, louder parts nearer the
//! middle, quieter ones further out.

use super::analysis::{db, par_map};
use super::render::{range, SAMPLE_RATE};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use studio_core::{Command, Id, Project, Source, Track, TrackKind};
use studio_engine::analysis::{spectrum_bands, to_db};
use studio_engine::Stereo;

/// Name words that mark a part that belongs in the middle.
const CENTRE_WORDS: [&str; 8] = [
    "kick", "bass", "sub", "snare", "lead", "vocal", "vox", "808",
];
/// Pan amounts (fractions of `width`) given in turn to the side parts, loudest first.
const SPREAD: [f32; 4] = [0.5, 0.9, 0.7, 1.0];
/// Pans that move less than this are left alone.
const TOLERANCE: f32 = 0.05;

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "place_in_stereo",
        description: "Pan the tracks into a balanced stereo picture in ONE undo step, and explain each move. Each instrument/audio track is rendered alone to find where it sits (its dominant band) and how loud it is. Centred: tracks whose energy is mostly sub/bass, tracks named like kick, bass, sub, snare, lead, vocal, 808, the loudest mid-range part (the lead), and any in `centre`. The rest alternate left and right, each to the side that has less energy so far in its own band, loudest nearest the middle (50%, 90%, 70%, 100% of `width`, default 0.6). Reports the master's left/right balance before and after. `tracks` limits the tracks moved; `dry_run: true` only reports.",
        input_schema: || json!({ "type": "object", "properties": {
            "width": { "type": "number", "description": "Furthest pan, 0..1, default 0.6" },
            "centre": { "type": "array", "items": { "type": ["integer", "string"] }, "description": "Tracks to keep in the middle" },
            "tracks": { "type": "array", "items": { "type": ["integer", "string"] }, "description": "Only move these tracks (the others still count for the balance)" },
            "from_beats": { "type": "number", "description": "Where to start measuring, default 0" },
            "seconds": { "type": "number", "description": "How long; default to the end plus a 2 s tail" },
            "dry_run": { "type": "boolean" },
        } }),
        call: place_in_stereo,
    }]
}

struct Part {
    id: Id,
    name: String,
    /// Mean square, mono.
    power: f64,
    band: &'static str,
    pan: f32,
}

/// `track` alone at centre pan, without the master chain.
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
        if t.id == track {
            t.bus.pan = 0.0;
        }
    }
    p.master.effects.clear();
    p.master.volume_db = 0.0;
    p
}

fn power(a: &Stereo) -> f64 {
    let n = a.len().max(1) as f64;
    a.left
        .iter()
        .zip(&a.right)
        .map(|(l, r)| ((l * l + r * r) * 0.5) as f64)
        .sum::<f64>()
        / n
}

/// Left/right balance of `a`: -1 all left, 0 even, +1 all right.
fn balance(a: &Stereo) -> f32 {
    let l: f64 = a.left.iter().map(|x| (x * x) as f64).sum();
    let r: f64 = a.right.iter().map(|x| (x * x) as f64).sum();
    if l + r <= 1e-12 {
        0.0
    } else {
        ((r - l) / (r + l)) as f32
    }
}

fn ids(p: &Project, a: &Value, key: &str) -> Result<Option<Vec<Id>>, String> {
    match a.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(l)) => l
            .iter()
            .map(|v| resolve::track(p, v))
            .collect::<Result<_, _>>()
            .map(Some),
        Some(_) => Err(format!("`{key}` is a list of track ids or names")),
    }
}

/// Where each part goes: (pan, why), by track.
fn place(parts: &[Part], centre: &[Id], width: f32) -> BTreeMap<Id, (f32, String)> {
    let mut out = BTreeMap::new();
    let lead = parts
        .iter()
        .filter(|p| matches!(p.band, "low_mid" | "mid" | "high_mid"))
        .max_by(|a, b| a.power.total_cmp(&b.power))
        .map(|p| p.id);
    let mut sides = Vec::new();
    for p in parts {
        let lower = p.name.to_lowercase();
        let why = if centre.contains(&p.id) {
            Some("asked to stay in the middle".to_string())
        } else if matches!(p.band, "sub" | "bass") {
            Some(format!(
                "its energy is in the {} band; low end stays centred for mono and punch",
                p.band
            ))
        } else if let Some(w) = CENTRE_WORDS.iter().find(|w| lower.contains(*w)) {
            Some(format!("a {w} part belongs in the middle"))
        } else if Some(p.id) == lead {
            Some("the loudest mid-range part (the lead) anchors the middle".to_string())
        } else {
            None
        };
        match why {
            Some(w) => {
                out.insert(p.id, (0.0, w));
            }
            None => sides.push(p),
        }
    }
    // Loudest first, each to the side with less energy so far in its band.
    sides.sort_by(|a, b| b.power.total_cmp(&a.power));
    let mut energy: BTreeMap<(&str, i8), f64> = BTreeMap::new();
    let mut total = [0f64; 2];
    for (k, p) in sides.iter().enumerate() {
        let l = energy.get(&(p.band, -1)).copied().unwrap_or(0.0);
        let r = energy.get(&(p.band, 1)).copied().unwrap_or(0.0);
        let side: i8 = if (l - r).abs() > 1e-15 {
            if l < r {
                -1
            } else {
                1
            }
        } else if total[0] <= total[1] {
            -1
        } else {
            1
        };
        let amount = SPREAD[k % SPREAD.len()] * width;
        let pan = side as f32 * amount;
        *energy.entry((p.band, side)).or_insert(0.0) += p.power;
        total[if side < 0 { 0 } else { 1 }] += p.power;
        let why = format!(
            "{:.0}% {}: that side had less energy in the {} band so far",
            amount * 100.0,
            if side < 0 { "left" } else { "right" },
            p.band
        );
        out.insert(p.id, (pan, why));
    }
    out
}

fn place_in_stereo(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (from, seconds) = range(a)?;
    let width = args::f64_or(a, "width", 0.6)?.clamp(0.0, 1.0) as f32;
    let dry_run = args::bool_or(a, "dry_run", false)?;
    let p = ctx.session.project();
    let centre = ids(p, a, "centre")?.unwrap_or_default();
    let only = ids(p, a, "tracks")?;
    let any_solo = p.tracks.iter().any(|t| t.solo);
    let mix_before = studio_engine::render(p, SAMPLE_RATE, from, seconds);
    let secs = mix_before.seconds();
    let heard: Vec<&Track> = p
        .tracks
        .iter()
        .filter(|t| matches!(t.kind, TrackKind::Instrument | TrackKind::Audio))
        .filter(|t| !t.mute && (!any_solo || t.solo))
        .collect();
    // Each track alone renders side by side.
    let parts: Vec<Part> = par_map(&heard, |t| {
        let audio = studio_engine::render(&alone(p, t.id), SAMPLE_RATE, from, Some(secs));
        let pw = power(&audio);
        if pw <= 1e-12 {
            return None;
        }
        let band = spectrum_bands(&audio)
            .into_iter()
            .max_by(|x, y| x.rms_db.total_cmp(&y.rms_db))
            .map(|b| b.name)
            .unwrap_or("mid");
        Some(Part {
            id: t.id,
            name: t.name.clone(),
            power: pw,
            band,
            pan: t.bus.pan,
        })
    })
    .into_iter()
    .flatten()
    .collect();
    let placed = place(&parts, &centre, width);
    let mut plan = Plan::new(ctx);
    let mut moves = Vec::new();
    for part in &parts {
        let Some((pan, why)) = placed.get(&part.id) else {
            continue;
        };
        let movable = only.as_ref().is_none_or(|o| o.contains(&part.id));
        let mut entry = json!({
            "track": part.id,
            "name": part.name,
            "band": part.band,
            "level_db": db(to_db(part.power.sqrt() as f32)),
            "pan": { "from": (part.pan * 100.0).round() / 100.0, "to": (pan * 100.0).round() / 100.0 },
            "why": why,
        });
        if !movable || (pan - part.pan).abs() < TOLERANCE {
            entry["unchanged"] = json!(true);
        } else {
            plan.push(Command::SetTrackPan {
                track: part.id,
                pan: *pan,
            })?;
        }
        moves.push(entry);
    }
    let after = studio_engine::render(plan.project(), SAMPLE_RATE, from, Some(secs));
    let mut out = json!({
        "width": width,
        "tracks": moves,
        "balance": {
            "before": (balance(&mix_before) as f64 * 100.0).round() / 100.0,
            "after": (balance(&after) as f64 * 100.0).round() / 100.0,
        },
    });
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "seconds": secs, "tool": "place_in_stereo" }),
    );
    if dry_run || plan.is_empty() {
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

    fn pan(s: &Studio, name: &str) -> f32 {
        s.project()
            .tracks
            .iter()
            .find(|t| t.name == name)
            .unwrap()
            .bus
            .pan
    }

    #[test]
    fn low_end_and_lead_stay_centred_and_the_rest_balance() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Low", "instrument": "basic", "notes": "C2:4" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C5:4" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Keys A", "instrument": "basic", "notes": "E4:4" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Keys B", "instrument": "basic", "notes": "G4:4" }),
        );
        s.ok("mix", json!({ "tracks": [{ "track": "Keys A", "volume_db": -3.0 }, { "track": "Keys B", "volume_db": -3.0 }] }));
        let before = s.project().clone();
        let v = s.ok("place_in_stereo", json!({ "seconds": 2.0 }));
        assert_eq!(v["applied"], true, "{v}");
        assert_eq!(pan(&s, "Low"), 0.0);
        assert_eq!(pan(&s, "Lead"), 0.0, "{v}");
        let (a, b) = (pan(&s, "Keys A"), pan(&s, "Keys B"));
        assert!(a * b < 0.0, "the two keys go to opposite sides: {a} {b}");
        assert!(a.abs() <= 0.6 + 1e-6 && b.abs() <= 0.6 + 1e-6);
        assert!(v["balance"]["after"].as_f64().unwrap().abs() < 0.2, "{v}");
        // Placed: a second run changes nothing.
        let again = s.ok("place_in_stereo", json!({ "seconds": 2.0 }));
        assert_eq!(again["applied"], false, "{again}");
        s.ok("undo", json!({}));
        assert_eq!(s.project(), &before, "one undo step");
    }

    #[test]
    fn centre_and_tracks_limit_what_moves() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C5:4" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Pad", "instrument": "basic", "notes": "E4:4" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Bell", "instrument": "basic", "notes": "G5:4" }),
        );
        let before = s.project().clone();
        let v = s.ok(
            "place_in_stereo",
            json!({ "seconds": 2.0, "centre": ["Pad"], "dry_run": true }),
        );
        assert_eq!(v["applied"], false);
        assert_eq!(s.project(), &before);
        s.ok(
            "place_in_stereo",
            json!({ "seconds": 2.0, "centre": ["Pad"], "tracks": ["Pad"] }),
        );
        assert_eq!(
            s.project(),
            &before,
            "Pad stays centred and nothing else may move"
        );
        assert!(s
            .call("place_in_stereo", json!({ "centre": ["Nope"] }))
            .is_err());
    }
}
