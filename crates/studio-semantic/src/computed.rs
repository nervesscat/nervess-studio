//! Moves computed from a device's state: which pads hold which sounds, which EQ bands are on.

use crate::Adjective::{self, *};
use crate::{add, mul, set, set_if, Move};
use studio_device::DeviceInfo;

fn pid(info: &'static DeviceInfo, id: &str) -> Option<&'static str> {
    info.params.iter().find(|p| p.id == id).map(|p| p.id)
}

/// `synth.drumsampler`: 16 pads, each with a sound, tune, decay, pan, level and cutoff.
pub fn drumsampler(
    info: &'static DeviceInfo,
    values: &dyn Fn(&str) -> f32,
    adjective: Adjective,
) -> Option<Vec<Move>> {
    // Sound indices: 0 Kick, 1 Snare, 3 Closed Hat, 4 Open Hat, 10 Crash, 11 Ride, 12 Shaker,
    // 15 808 Boom.
    let metal = |s: u32| matches!(s, 3 | 4 | 10 | 11 | 12);
    let kick = |s: u32| matches!(s, 0 | 15);
    let mut out = Vec::new();
    for pad in 1..=16 {
        let p = |name: &str| pid(info, &format!("p{pad}_{name}"));
        let Some(sound_id) = p("sound") else { continue };
        let sound = values(sound_id).round().max(0.0) as u32;
        let mut push = |name: &str, mk: &dyn Fn(&'static str) -> Move| {
            if let Some(id) = p(name) {
                out.push(mk(id));
            }
        };
        match adjective {
            Brighter => {
                // Retuning a sample up also shortens it, which reads darker: only the filter.
                push("cutoff", &|id| mul(id, 1.5, 300.0, 20_000.0));
            }
            Darker => {
                push("cutoff", &|id| mul(id, 0.66, 800.0, 20_000.0));
            }
            Warmer => {
                if metal(sound) {
                    push("cutoff", &|id| mul(id, 0.85, 3000.0, 20_000.0));
                }
                if kick(sound) {
                    push("tune", &|id| add(id, -1.0, -7.0, 24.0));
                }
            }
            Punchier => {
                if kick(sound) || sound == 1 {
                    push("level", &|id| add(id, 1.0, -48.0, 6.0));
                }
            }
            Wider => push("pan", &|id| mul(id, 1.5, -1.0, 1.0)),
            MoreSpace => {
                if metal(sound) || sound == 1 {
                    push("decay", &|id| mul(id, 1.3, 0.05, 10.0));
                }
            }
            Softer => {
                push("cutoff", &|id| mul(id, 0.85, 2000.0, 20_000.0));
            }
            Dirtier => {}
        }
    }
    match adjective {
        Punchier => out.push(add("vel_sens", 0.1, 0.0, 1.0)),
        Dirtier => out.push(set_if("retro", 0.0, 1.0)),
        Softer => {
            out.push(set("retro", 0.0));
            out.push(add("vel_sens", -0.1, 0.2, 1.0));
        }
        _ => {}
    }
    Some(out)
}

/// `synth.drummachine`: 16 pads, each a factory sample or an 808/909 voice (`p<n>_source`),
/// with tune, decay, an optional filter (`p<n>_filter`: 0 off, 1 low-pass, 2 high-pass, 3
/// band-pass), pan, level and velocity. Filter moves only touch pads whose filter is on.
pub fn drummachine(
    info: &'static DeviceInfo,
    values: &dyn Fn(&str) -> f32,
    adjective: Adjective,
) -> Option<Vec<Move>> {
    // Sources: factory 0 Kick, 1 Snare, 3 Closed Hat, 4 Open Hat, 10 Crash, 11 Ride, 12 Shaker,
    // 15 808 Boom; then 808 (16..27) and 909 (27..38) voices in synth.drums order: kick,
    // snare, clap, rim, closed hat, open hat, toms, cowbell, crash.
    let voice = |s: u32| (s >= 16).then(|| (s - 16) % 11);
    let metal = |s: u32| matches!(s, 3 | 4 | 10 | 11 | 12) || matches!(voice(s), Some(4 | 5 | 10));
    let kick = |s: u32| matches!(s, 0 | 15) || voice(s) == Some(0);
    let snare = |s: u32| s == 1 || voice(s) == Some(1);
    let mut out = Vec::new();
    for pad in 1..=16 {
        let p = |name: &str| pid(info, &format!("p{pad}_{name}"));
        let Some(source_id) = p("source") else {
            continue;
        };
        let Some(filter_id) = p("filter") else {
            continue;
        };
        let source = values(source_id).round().max(0.0) as u32;
        let mut push = |name: &str, mk: &dyn Fn(&'static str) -> Move| {
            if let Some(id) = p(name) {
                out.push(mk(id));
            }
        };
        match adjective {
            Brighter => {
                push("cutoff", &|id| {
                    mul(id, 1.5, 300.0, 20_000.0).when(filter_id, 1.0)
                });
                // Drum hits brighten as they are tuned up (the filter only when it is on).
                push("tune", &|id| add(id, 1.0, -24.0, 12.0));
                // ... and with more of the cymbals in the mix.
                if metal(source) {
                    push("level", &|id| add(id, 1.5, -48.0, 6.0));
                }
            }
            Darker => {
                push("cutoff", &|id| {
                    mul(id, 0.66, 300.0, 20_000.0).when(filter_id, 1.0)
                });
                push("tune", &|id| add(id, -1.0, -12.0, 24.0));
            }
            Warmer => {
                if kick(source) {
                    push("tune", &|id| add(id, -1.0, -7.0, 24.0));
                }
                if metal(source) {
                    push("level", &|id| add(id, -1.0, -24.0, 12.0));
                }
            }
            Punchier => {
                if kick(source) || snare(source) {
                    push("level", &|id| add(id, 1.0, -48.0, 6.0));
                }
                push("vel", &|id| add(id, 0.1, 0.0, 1.0));
            }
            Wider => push("pan", &|id| mul(id, 1.5, -1.0, 1.0)),
            MoreSpace => {
                if metal(source) || snare(source) {
                    push("decay", &|id| mul(id, 1.3, 0.05, 4.0));
                }
            }
            Dirtier => {
                for mode in [1.0, 2.0, 3.0] {
                    push("res", &|id| add(id, 0.1, 0.0, 0.9).when(filter_id, mode));
                }
            }
            Softer => {
                push("vel", &|id| add(id, -0.1, 0.2, 1.0));
                if metal(source) {
                    push("level", &|id| add(id, -1.0, -24.0, 12.0));
                }
            }
        }
    }
    Some(out)
}

/// `fx.pro_eq`: eight bands, each on or off with a type. Only bands that are on move, by what
/// they shape: shelves and bells by where they sit, a tilt by its gain.
pub fn pro_eq(
    info: &'static DeviceInfo,
    values: &dyn Fn(&str) -> f32,
    adjective: Adjective,
) -> Option<Vec<Move>> {
    // Types: 0 Bell, 1 Low Shelf, 2 High Shelf, 3 Low Cut, 4 High Cut, 5 Notch, 6 Band Pass,
    // 7 Tilt.
    let mut out = Vec::new();
    for band in 1..=8 {
        let p = |name: &str| pid(info, &format!("b{band}_{name}"));
        let (Some(on), Some(ty), Some(freq), Some(gain)) =
            (p("on"), p("type"), p("freq"), p("gain"))
        else {
            continue;
        };
        if values(on) < 0.5 {
            continue;
        }
        let ty = values(ty).round() as u32;
        let f = values(freq);
        let high = ty == 2 || (ty == 0 && f >= 4000.0);
        let low = ty == 1 || (ty == 0 && f <= 200.0);
        let low_mid = ty == 0 && f > 200.0 && f <= 800.0;
        let presence = ty == 0 && f > 1500.0 && f < 4000.0;
        match adjective {
            Brighter if high || ty == 7 => out.push(add(gain, 1.5, -24.0, 9.0)),
            Brighter if ty == 4 => out.push(mul(freq, 1.4, 2000.0, 20_000.0)),
            Darker if high || ty == 7 => out.push(add(gain, -1.5, -12.0, 24.0)),
            Darker if ty == 4 => out.push(mul(freq, 0.7, 1500.0, 20_000.0)),
            Warmer if low => out.push(add(gain, 1.5, -24.0, 6.0)),
            Warmer if ty == 7 || high => out.push(add(gain, -0.5, -6.0, 24.0)),
            Punchier if low => out.push(add(gain, 1.0, -24.0, 6.0)),
            Punchier if low_mid => out.push(add(gain, -1.5, -6.0, 24.0)),
            Softer if presence || high => out.push(add(gain, -1.5, -8.0, 24.0)),
            _ => {}
        }
    }
    if out.is_empty() {
        // No band that is on does the job: switch on the one of the default layout that does
        // (band 2 a low shelf, 4 a low-mid bell, 6 a presence bell, 7 a high shelf).
        let band = |n: u32, d: f32, lo: f32, hi: f32| -> Vec<Move> {
            match (
                pid(info, &format!("b{n}_on")),
                pid(info, &format!("b{n}_gain")),
            ) {
                (Some(on), Some(gain)) => vec![set(on, 1.0), add(gain, d, lo, hi)],
                _ => Vec::new(),
            }
        };
        out = match adjective {
            Brighter => band(7, 1.5, -24.0, 9.0),
            Darker => band(7, -1.5, -12.0, 24.0),
            Warmer => band(2, 1.5, -24.0, 6.0),
            Punchier => [band(2, 1.0, -24.0, 6.0), band(4, -1.5, -6.0, 24.0)].concat(),
            Softer => band(6, -1.5, -8.0, 24.0),
            _ => Vec::new(),
        };
    }
    Some(out)
}
