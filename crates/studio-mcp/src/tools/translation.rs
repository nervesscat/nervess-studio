//! Translation: how the mix holds up away from studio monitors. The master render is played
//! through rough models of a phone speaker, laptop speakers and earbuds, and summed to mono, and
//! each track is followed through the same playback to see which ones disappear.

use super::analysis::{db, par_map};
use super::render::{range, SAMPLE_RATE};
use crate::{Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Id, Project, Source, Track, TrackKind};
use studio_dsp::biquad::{Biquad, Shape};
use studio_engine::analysis::to_db;
use studio_engine::Stereo;

/// A track that drops this much more than the mix as a whole has vanished there.
const VANISH_DB: f32 = 6.0;
/// One that drops this much more is noticeably weaker.
const WEAKER_DB: f32 = 3.0;

/// A playback system: whether it sums to mono, and its high and low passes (Hz; 0 for none).
#[derive(Clone, Copy)]
struct System {
    name: &'static str,
    what: &'static str,
    mono: bool,
    /// High pass (4th order): the speaker's low-frequency limit.
    hp_hz: f32,
    /// Low pass (2nd order).
    lp_hz: f32,
}

const SYSTEMS: [System; 4] = [
    System {
        name: "phone",
        what: "a phone speaker: mono, nothing under ~350 Hz, rolled off over 8 kHz",
        mono: true,
        hp_hz: 350.0,
        lp_hz: 8000.0,
    },
    System {
        name: "laptop",
        what: "laptop speakers: nothing under ~180 Hz, rolled off over 12 kHz",
        mono: false,
        hp_hz: 180.0,
        lp_hz: 12_000.0,
    },
    System {
        name: "earbuds",
        what: "cheap earbuds: weak under ~80 Hz",
        mono: false,
        hp_hz: 80.0,
        lp_hz: 0.0,
    },
    System {
        name: "mono",
        what: "full range summed to mono (club, PA, smart speakers, broadcast)",
        mono: true,
        hp_hz: 0.0,
        lp_hz: 0.0,
    },
];

/// Mean square of `a` played back through `s`.
fn played(a: &Stereo, s: &System) -> f64 {
    let sr = a.sample_rate as f32;
    let q = std::f32::consts::FRAC_1_SQRT_2;
    let make = || {
        let mut f = Vec::new();
        if s.hp_hz > 0.0 {
            f.push(Biquad::with(Shape::HighPass, s.hp_hz, 0.541_196, 0.0, sr));
            f.push(Biquad::with(Shape::HighPass, s.hp_hz, 1.306_563, 0.0, sr));
        }
        if s.lp_hz > 0.0 && s.lp_hz < sr * 0.45 {
            f.push(Biquad::with(Shape::LowPass, s.lp_hz, q, 0.0, sr));
        }
        f
    };
    let n = a.len().max(1) as f64;
    if s.mono {
        let mut f = make();
        let sum: f64 = a
            .left
            .iter()
            .zip(&a.right)
            .map(|(l, r)| {
                let y = f.iter_mut().fold((l + r) * 0.5, |y, b| b.process(y));
                (y * y) as f64
            })
            .sum();
        // Mono at the same loudness as one channel of the stereo signal.
        sum / n
    } else {
        let mut total = 0f64;
        for ch in [&a.left, &a.right] {
            let mut f = make();
            total += ch
                .iter()
                .map(|&x| {
                    let y = f.iter_mut().fold(x, |y, b| b.process(y));
                    (y * y) as f64
                })
                .sum::<f64>();
        }
        total / (2.0 * n)
    }
}

/// Mean square of `a` as it is (both channels averaged).
fn full(a: &Stereo) -> f64 {
    played(
        a,
        &System {
            name: "full",
            what: "",
            mono: false,
            hp_hz: 0.0,
            lp_hz: 0.0,
        },
    )
}

/// Level change (dB) through `s`, or `None` for silence.
fn change_db(a: &Stereo, s: &System) -> Option<f32> {
    let f = full(a);
    (f > 1e-14).then(|| to_db((played(a, s) / f).sqrt() as f32))
}

/// A clone of `p` in which only `track` (and its groups, and the returns it sends to) plays.
fn alone(p: &Project, track: Id) -> Project {
    let mut keep = vec![track];
    if let Some(t) = p.track(track) {
        keep.extend(t.sends.iter().map(|s| s.target));
    }
    let mut i = 0;
    while i < keep.len() {
        if let Some(g) = p.track(keep[i]).and_then(|t| t.group) {
            if !keep.contains(&g) {
                keep.push(g);
            }
        }
        i += 1;
    }
    let mut p = p.clone();
    for t in &mut p.tracks {
        t.solo = false;
        t.mute = !keep.contains(&t.id);
    }
    p
}

fn advice(system: &str, dominant_low: bool) -> &'static str {
    match (system, dominant_low) {
        ("mono", _) => "it cancels when left and right are summed: narrow it (fx.utility width under 1 or bass_mono), or check for a phase-inverted side or very wide chorus/stereo delay",
        (_, true) => "its energy is all under what the speaker can play: add upper harmonics so the ear infers the low note (fx.drive or fx.exciter blended in, fx.amp, or a mid-range layer an octave or two up)",
        (_, false) => "it lives where the speaker is weak: brighten or thicken it (EQ boost in its upper mids, light saturation) or turn it up a little",
    }
}

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "translation_check",
        description: "How the mix translates away from studio monitors. The master render is played through rough models of a phone speaker (mono, nothing under ~350 Hz), laptop speakers (nothing under ~180 Hz), cheap earbuds (weak under ~80 Hz) and a full-range mono sum (club, PA, smart speakers), and each track (alone, with its groups and returns) through the same playback. Per system: how much the whole mix drops (`mix_change_db`) and the tracks that drop 3+ dB more than the mix (`weaker`) or 6+ dB more (`vanish`), with what to do about each. Nothing changes.",
        input_schema: || json!({ "type": "object", "properties": {
            "from_beats": { "type": "number", "description": "Where to start, default 0" },
            "seconds": { "type": "number", "description": "How long; default to the end plus a 2 s tail" },
            "systems": { "type": "array", "items": { "type": "string", "enum": ["phone", "laptop", "earbuds", "mono"] }, "description": "Only these, default all" },
        } }),
        call: translation_check,
    }]
}

fn translation_check(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (from, seconds) = range(a)?;
    let systems: Vec<System> = match a.get("systems") {
        None | Some(Value::Null) => SYSTEMS.to_vec(),
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| {
                let n = v.as_str().unwrap_or("");
                SYSTEMS
                    .iter()
                    .find(|s| s.name == n)
                    .copied()
                    .ok_or_else(|| format!("unknown system {v}: phone, laptop, earbuds or mono"))
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("`systems` is a list of phone, laptop, earbuds, mono".into()),
    };
    let p = ctx.session.project();
    let mix = studio_engine::render(p, SAMPLE_RATE, from, seconds);
    let secs = mix.seconds();
    if full(&mix) <= 1e-14 {
        return Err("the mix is silent in that range: nothing to check".into());
    }
    let any_solo = p.tracks.iter().any(|t| t.solo);
    let heard: Vec<&Track> = p
        .tracks
        .iter()
        .filter(|t| matches!(t.kind, TrackKind::Instrument | TrackKind::Audio))
        .filter(|t| !t.mute && (!any_solo || t.solo))
        .collect();
    // Each track alone renders side by side.
    let tracks: Vec<(Id, String, Stereo, bool)> = par_map(&heard, |t| {
        let audio = studio_engine::render(&alone(p, t.id), SAMPLE_RATE, from, Some(secs));
        let bands = studio_engine::analysis::spectrum_bands(&audio);
        let low = bands
            .iter()
            .max_by(|x, y| x.rms_db.total_cmp(&y.rms_db))
            .is_some_and(|b| matches!(b.name, "sub" | "bass"));
        (t.id, t.name.clone(), audio, low)
    });
    let mut problems = 0;
    let report: Vec<Value> = systems
        .iter()
        .map(|s| {
            let mix_change = change_db(&mix, s).unwrap_or(0.0);
            let mut weaker = Vec::new();
            let mut vanish = Vec::new();
            for (id, name, audio, low) in &tracks {
                let Some(c) = change_db(audio, s) else {
                    continue;
                };
                let rel = c - mix_change;
                let entry = json!({
                    "track": id,
                    "name": name,
                    "drop_vs_mix_db": db(-rel),
                    "advice": advice(s.name, *low),
                });
                if rel <= -VANISH_DB {
                    vanish.push(entry);
                } else if rel <= -WEAKER_DB {
                    weaker.push(entry);
                }
            }
            problems += vanish.len();
            json!({
                "system": s.name,
                "models": s.what,
                "mix_change_db": db(mix_change),
                "vanish": vanish,
                "weaker": weaker,
            })
        })
        .collect();
    let out = json!({
        "seconds": (secs * 10.0).round() / 10.0,
        "systems": report,
        "verdict": if problems == 0 {
            "Every track survives every system checked.".to_string()
        } else {
            format!("{problems} track/system pairs where a part disappears: see `vanish`.")
        },
    });
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "seconds": secs, "tool": "translation_check" }),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Studio;

    fn system<'a>(v: &'a Value, name: &str) -> &'a Value {
        v["systems"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["system"] == name)
            .unwrap()
    }

    fn names(list: &Value) -> Vec<&str> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn a_sub_bass_vanishes_on_a_phone_and_a_lead_survives() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Sub", "instrument": "basic", "notes": "C1:4" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C5:4" }),
        );
        let before = s.project().clone();
        let v = s.ok("translation_check", json!({ "seconds": 2.0 }));
        assert_eq!(s.project(), &before, "checking changes nothing");
        let phone = system(&v, "phone");
        assert!(names(&phone["vanish"]).contains(&"Sub"), "{v}");
        assert!(!names(&phone["vanish"]).contains(&"Lead"), "{v}");
        assert!(phone["vanish"][0]["advice"]
            .as_str()
            .unwrap()
            .contains("harmonics"));
        assert!(phone["mix_change_db"].as_f64().unwrap() < 0.0);
        // A mono part loses nothing in a mono sum.
        assert!(
            system(&v, "mono")["vanish"].as_array().unwrap().is_empty(),
            "{v}"
        );
    }

    #[test]
    fn an_inverted_side_vanishes_in_mono() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Wide", "instrument": "basic", "notes": "C4:4" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Centre", "instrument": "basic", "notes": "E4:4" }),
        );
        s.ok(
            "add_effect",
            json!({ "track": "Wide", "effect": "fx.utility", "params": { "invert_r": 1.0 } }),
        );
        let v = s.ok(
            "translation_check",
            json!({ "seconds": 2.0, "systems": ["mono"] }),
        );
        assert_eq!(v["systems"].as_array().unwrap().len(), 1);
        assert_eq!(names(&system(&v, "mono")["vanish"]), ["Wide"], "{v}");
        assert!(s
            .call("translation_check", json!({ "systems": ["car"] }))
            .is_err());
    }

    #[test]
    fn systems_shape_a_signal_as_described() {
        let tone = |hz: f32| {
            let left: Vec<f32> = (0..48_000)
                .map(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin())
                .collect();
            Stereo {
                sample_rate: 48_000,
                right: left.clone(),
                left,
            }
        };
        let phone = &SYSTEMS[0];
        assert!(change_db(&tone(60.0), phone).unwrap() < -30.0);
        assert!(change_db(&tone(1000.0), phone).unwrap().abs() < 1.0);
        let mono = &SYSTEMS[3];
        assert!(change_db(&tone(60.0), mono).unwrap().abs() < 0.1);
    }
}
