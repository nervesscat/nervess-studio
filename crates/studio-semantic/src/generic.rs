//! The fallback for devices without a table (hosted plugins, devices newer than the tables):
//! adjectives read from each parameter's unit, id, name and group, and the device's category.

use crate::{add, mul, steps, Adjective, Move};
use studio_device::{DeviceInfo, DeviceRole, ParamInfo, Unit};

fn has(p: &ParamInfo, words: &[&str]) -> bool {
    let id = p.id.to_ascii_lowercase();
    let name = p.name.to_ascii_lowercase();
    words.iter().any(|w| id.contains(w) || name.contains(w))
}

fn in_group(p: &ParamInfo, words: &[&str]) -> bool {
    let g = p.group.to_ascii_lowercase();
    words.iter().any(|w| g.contains(w))
}

/// Modulation, sidechain and key controls never stand for the tone of the sound.
fn is_control(p: &ParamInfo) -> bool {
    in_group(
        p,
        &["lfo", "mod", "sidechain", "key", "trigger", "arp", "pitch"],
    ) || has(p, &["lfo", "rate", "sc_", "key_", "sidechain"])
}

fn is_tone_freq(p: &ParamInfo) -> bool {
    p.unit == Unit::Hz
        && !is_control(p)
        && has(
            p,
            &[
                "cutoff",
                "tone",
                "high_cut",
                "highcut",
                "hc_freq",
                "damp",
                "lpf",
                "lowpass",
                "low_pass",
                "bandwidth",
                "treble",
            ],
        )
}

fn is_high_gain(p: &ParamInfo) -> bool {
    p.unit == Unit::Db
        && has(
            p,
            &["treble", "presence", "air", "high", "hf_gain", "hi_gain"],
        )
        && !has(p, &["cut", "threshold", "freq"])
}

fn is_low_gain(p: &ParamInfo) -> bool {
    p.unit == Unit::Db
        && has(p, &["bass", "low", "lf_gain", "lo_gain"])
        && !has(p, &["cut", "threshold", "freq"])
}

fn is_drive(p: &ParamInfo) -> bool {
    has(
        p,
        &["drive", "saturat", "dirt", "crunch", "distort", "overdrive"],
    ) && !has(p, &["mode", "type"])
}

fn is_amp_attack(p: &ParamInfo) -> bool {
    p.unit == Unit::Seconds
        && has(p, &["attack"])
        && !in_group(p, &["filter", "mod", "pitch"])
        && !has(p, &["f_attack", "filter", "mod_"])
}

fn is_release(p: &ParamInfo) -> bool {
    p.unit == Unit::Seconds
        && has(p, &["release"])
        && !in_group(p, &["filter", "mod", "pitch"])
        && !has(p, &["f_release", "filter", "mod_"])
}

fn is_spatial_category(info: &DeviceInfo) -> bool {
    let c = info.category.to_ascii_lowercase();
    c.contains("reverb") || c.contains("delay") || c.contains("echo") || c.contains("space")
}

/// Generic moves of `adjective` for `info`, and the sign to apply `amount` with.
pub fn moves(info: &'static DeviceInfo, adjective: Adjective) -> (Vec<Move>, f32) {
    let (adj, sign) = match adjective {
        Adjective::Darker => (Adjective::Brighter, -1.0),
        a => (a, 1.0),
    };
    let mut out = Vec::new();
    let spatial = is_spatial_category(info);
    let instrument = info.role == DeviceRole::Instrument;
    for p in info.params {
        if matches!(p.unit, Unit::Choice | Unit::Toggle) {
            continue;
        }
        let span = p.max - p.min;
        let id = p.id;
        match adj {
            Adjective::Brighter => {
                if is_tone_freq(p) {
                    out.push(mul(id, 1.5, 200.0, 18_000.0));
                } else if is_high_gain(p) {
                    out.push(add(id, 2.0, -12.0, 9.0));
                } else if p.unit == Unit::Normal && has(p, &["bright", "treble", "presence", "air"])
                {
                    out.push(add(id, 0.15 * span, p.min, p.max));
                }
            }
            Adjective::Warmer => {
                if is_tone_freq(p) {
                    out.push(mul(id, 0.85, 300.0, 20_000.0));
                } else if is_low_gain(p) {
                    out.push(add(id, 1.5, -12.0, 6.0));
                } else if is_high_gain(p) {
                    out.push(add(id, -0.5, -6.0, 12.0));
                } else if p.unit == Unit::Normal && (is_drive(p) || has(p, &["warm", "color"])) {
                    out.push(add(id, 0.1 * span, p.min, p.min + 0.6 * span));
                }
            }
            Adjective::Punchier => {
                if instrument && is_amp_attack(p) {
                    out.push(mul(id, 0.5, 0.001, 10.0));
                } else if has(p, &["punch", "transient", "snap"]) && p.unit != Unit::Hz {
                    out.push(add(id, 0.15 * span, p.min, p.max));
                }
            }
            Adjective::Softer => {
                if instrument && is_amp_attack(p) {
                    out.push(mul(id, 2.5, 0.01, 1.0));
                } else if is_drive(p) && p.unit != Unit::Hz {
                    out.push(add(id, -0.1 * span, p.min, p.max));
                } else if is_tone_freq(p) {
                    out.push(mul(id, 0.85, 400.0, 20_000.0));
                }
            }
            Adjective::Wider => {
                if has(p, &["width", "spread", "stereo"]) && p.unit != Unit::Hz {
                    let hi = if p.max > 1.0 {
                        p.min + 0.8 * span
                    } else {
                        p.max
                    };
                    out.push(add(id, 0.2, p.min, hi));
                } else if p.unit == Unit::Cents && has(p, &["detune"]) {
                    out.push(mul(id, 1.3, 5.0, 30.0));
                } else if has(p, &["unison", "voices"]) && p.unit == Unit::Generic && p.max <= 16.0
                {
                    out.push(steps(id, 1.0, p.min, p.min + 3.0));
                }
            }
            Adjective::MoreSpace => {
                if spatial && p.unit == Unit::Normal && has(p, &["mix", "wet", "send"]) {
                    out.push(add(id, 0.08, 0.0, 0.6));
                } else if spatial && p.unit == Unit::Seconds && has(p, &["decay", "time"]) {
                    out.push(mul(id, 1.3, 0.3, 10.0));
                } else if spatial && p.unit == Unit::Normal && has(p, &["size", "room"]) {
                    out.push(add(id, 0.1, 0.0, 1.0));
                } else if spatial && p.unit == Unit::Normal && has(p, &["feedback"]) {
                    out.push(add(id, 0.08, 0.0, 0.8));
                } else if instrument && is_release(p) {
                    out.push(mul(id, 1.4, 0.1, 5.0));
                }
            }
            Adjective::Dirtier => {
                if is_drive(p) && p.unit == Unit::Db {
                    out.push(add(id, 6.0, p.min, p.max));
                } else if is_drive(p) || has(p, &["noise", "crackle", "grit", "fuzz"]) {
                    if p.unit == Unit::Normal {
                        out.push(add(id, 0.2 * span, p.min, p.max));
                    }
                } else if has(p, &["bits"]) && p.unit == Unit::Generic {
                    out.push(steps(id, -2.0, p.min.max(2.0), p.max));
                } else if p.unit == Unit::Normal && has(p, &["resonance", "emphasis"]) {
                    out.push(add(id, 0.1, 0.0, 0.85));
                }
            }
            Adjective::Darker => unreachable!(),
        }
    }
    (out, sign)
}
