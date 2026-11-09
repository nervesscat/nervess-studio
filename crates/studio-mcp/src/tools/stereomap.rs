//! The stereo map: where every track actually sits between the speakers (its energy balance, not
//! just its pan knob, so a stereo synth or a panned delay counts), how wide it is, and what range
//! it fills, with what is crowded or lopsided. Nothing changes.

use super::analysis::{db, par_map};
use super::render::{range, SAMPLE_RATE};
use crate::{Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Id, Project, Source, Track, TrackKind};
use studio_engine::analysis::{spectrum_bands, to_db};
use studio_engine::Stereo;

/// Positions closer than this share a spot.
const SAME_SPOT: f32 = 0.15;
/// Mix balance past this leans to a side.
const LOPSIDED: f32 = 0.15;
/// Side vs mid (dB) above this is wide.
const WIDE_DB: f32 = -6.0;

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "stereo_map",
        description: "Where each track sits in the stereo field, measured from its sound (alone, before the master chain) rather than its pan knob, so stereo instruments and panned effects count: `position` (-1 left .. +1 right, from the energy balance), `width` (side against mid in dB: -60 mono, 0 as wide as it is centred), `correlation`, its dominant `band` and level, and the pan knob. `crowded` lists tracks sharing the same spot and band (they mask; pan one away), `lopsided` says if the mix leans to a side, and `all_centre` if nothing is placed off centre. Nothing changes; place_in_stereo can fix it.",
        input_schema: || json!({ "type": "object", "properties": {
            "from_beats": { "type": "number", "description": "Where to start, default 0" },
            "seconds": { "type": "number", "description": "How long; default to the end plus a 2 s tail" },
        } }),
        call: stereo_map,
    }]
}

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

struct Place {
    position: f32,
    width_db: f32,
    correlation: f32,
    power: f64,
}

fn place(a: &Stereo) -> Place {
    let (mut ll, mut rr, mut lr, mut mm, mut ss) = (0f64, 0f64, 0f64, 0f64, 0f64);
    for (&l, &r) in a.left.iter().zip(&a.right) {
        let (l, r) = (l as f64, r as f64);
        ll += l * l;
        rr += r * r;
        lr += l * r;
        mm += ((l + r) * 0.5).powi(2);
        ss += ((l - r) * 0.5).powi(2);
    }
    let n = a.len().max(1) as f64;
    Place {
        position: if ll + rr > 0.0 {
            ((rr - ll) / (rr + ll)) as f32
        } else {
            0.0
        },
        width_db: if ss <= 1e-15 {
            -60.0
        } else if mm <= 1e-15 {
            60.0
        } else {
            ((10.0 * (ss / mm).log10()) as f32).clamp(-60.0, 60.0)
        },
        correlation: if ll > 0.0 && rr > 0.0 {
            (lr / (ll * rr).sqrt()) as f32
        } else {
            1.0
        },
        power: (ll + rr) / (2.0 * n),
    }
}

fn round2(x: f32) -> f64 {
    (x as f64 * 100.0).round() / 100.0
}

fn stereo_map(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (from, seconds) = range(a)?;
    let p = ctx.session.project();
    let mix = studio_engine::render(p, SAMPLE_RATE, from, seconds);
    let secs = mix.seconds();
    let any_solo = p.tracks.iter().any(|t| t.solo);
    let heard: Vec<&Track> = p
        .tracks
        .iter()
        .filter(|t| matches!(t.kind, TrackKind::Instrument | TrackKind::Audio))
        .filter(|t| !t.mute && (!any_solo || t.solo))
        .collect();
    // Each track alone renders side by side.
    let mut tracks: Vec<(Id, String, Place, &'static str, f32)> = par_map(&heard, |t| {
        let audio = studio_engine::render(&alone(p, t.id), SAMPLE_RATE, from, Some(secs));
        let pl = place(&audio);
        if pl.power <= 1e-12 {
            return None;
        }
        let band = spectrum_bands(&audio)
            .into_iter()
            .max_by(|x, y| x.rms_db.total_cmp(&y.rms_db))
            .map(|b| b.name)
            .unwrap_or("mid");
        Some((t.id, t.name.clone(), pl, band, t.bus.pan))
    })
    .into_iter()
    .flatten()
    .collect();
    tracks.sort_by(|a, b| a.2.position.total_cmp(&b.2.position));
    let mut crowded = Vec::new();
    for (i, a) in tracks.iter().enumerate() {
        for b in &tracks[i + 1..] {
            // Two wide parts overlap anyway; two narrow ones on one spot in one band mask.
            let narrow = a.2.width_db < WIDE_DB && b.2.width_db < WIDE_DB;
            if narrow && a.3 == b.3 && (a.2.position - b.2.position).abs() < SAME_SPOT {
                crowded.push(json!({
                    "tracks": [a.1, b.1],
                    "band": a.3,
                    "position": round2((a.2.position + b.2.position) * 0.5),
                    "advice": format!("{} and {} sit on the same spot in the {} band: pan one of them away (e.g. ±0.4), or carve one with EQ", a.1, b.1, a.3),
                }));
            }
        }
    }
    let m = place(&mix);
    let all_centre = tracks.len() > 2
        && tracks
            .iter()
            .all(|t| t.2.position.abs() < SAME_SPOT && t.2.width_db < WIDE_DB);
    let out = json!({
        "seconds": (secs * 10.0).round() / 10.0,
        "mix": {
            "position": round2(m.position),
            "width_db": db(m.width_db),
            "correlation": round2(m.correlation),
        },
        "tracks": tracks.iter().map(|(id, name, pl, band, pan)| json!({
            "id": id,
            "name": name,
            "position": round2(pl.position),
            "width_db": db(pl.width_db),
            "correlation": round2(pl.correlation),
            "band": band,
            "level_db": db(to_db(pl.power.sqrt() as f32)),
            "pan_knob": round2(*pan),
        })).collect::<Vec<_>>(),
        "crowded": crowded,
        "lopsided": if m.position.abs() > LOPSIDED {
            Value::String(format!("the mix leans {} ({:+.2}): move a part to the other side or bring the {} side's loudest part in", if m.position < 0.0 { "left" } else { "right" }, m.position, if m.position < 0.0 { "left" } else { "right" }))
        } else {
            Value::Null
        },
        "all_centre": all_centre,
    });
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "seconds": secs, "tool": "stereo_map" }),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::{json, Value};

    fn track<'a>(v: &'a Value, name: &str) -> &'a Value {
        v["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap()
    }

    #[test]
    fn positions_follow_the_sound_and_crowding_is_flagged() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys A", "instrument": "basic", "notes": "C4:4" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Keys B", "instrument": "basic", "notes": "D4:4" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Right", "instrument": "basic", "notes": "G5:4" }),
        );
        s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Right", "pan": 1.0 }] }),
        );
        let before = s.project().clone();
        let v = s.ok("stereo_map", json!({ "seconds": 1.0 }));
        assert_eq!(s.project(), &before);
        assert!(
            track(&v, "Right")["position"].as_f64().unwrap() > 0.9,
            "{v}"
        );
        assert!(track(&v, "Keys A")["position"].as_f64().unwrap().abs() < 0.05);
        assert!(
            track(&v, "Keys A")["width_db"].as_f64().unwrap() <= -59.0,
            "mono: {v}"
        );
        let crowded = v["crowded"].as_array().unwrap();
        assert_eq!(crowded.len(), 1, "{v}");
        assert_eq!(crowded[0]["tracks"], json!(["Keys A", "Keys B"]));
        assert!(v["lopsided"].is_string(), "{v}");
        assert_eq!(v["all_centre"], false);
    }

    #[test]
    fn a_centred_mix_is_called_out() {
        let mut s = Studio::new();
        for (n, note) in [("A", "C3:2"), ("B", "E5:2"), ("C", "G6:2")] {
            s.ok(
                "create_track",
                json!({ "name": n, "instrument": "basic", "notes": note }),
            );
        }
        let v = s.ok("stereo_map", json!({ "seconds": 1.0 }));
        assert_eq!(v["all_centre"], true, "{v}");
        assert!(v["lopsided"].is_null());
    }
}
