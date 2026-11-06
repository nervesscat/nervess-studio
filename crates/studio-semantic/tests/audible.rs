//! The adjectives do what they say to the sound: rendered, not just read from the tables.
//! Each instrument plays a short note before and after; effects process a burst.

use std::collections::BTreeMap;
use studio_device::{DeviceInfo, DeviceRole};
use studio_semantic::{plan, tables, Adjective};

const SR: f32 = 48_000.0;

fn render_synth(kind: &str, params: &BTreeMap<String, f32>, frames: usize) -> Vec<f32> {
    let mut s = studio_synths::create(kind, SR).unwrap();
    for (k, v) in params {
        s.set_param(k, *v);
    }
    let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
    // Drum machines get a kick, snare and hats; everything else an A3.
    let keys: &[u8] = if studio_synths::infos().any(|i| i.kind == kind && i.category == "Drums") {
        &[36, 38, 42, 46]
    } else {
        &[57]
    };
    for &k in keys {
        s.note_on(k, 0.8);
    }
    let on = frames * 6 / 10;
    s.render(&mut l[..on], &mut r[..on]);
    for &k in keys {
        s.note_off(k);
    }
    s.render(&mut l[on..], &mut r[on..]);
    l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect()
}

/// High-frequency share: energy of the first difference over energy (rises with brightness).
fn brightness(x: &[f32]) -> f32 {
    let e: f32 = x.iter().map(|v| v * v).sum();
    let d: f32 = x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
    if e < 1e-9 {
        0.0
    } else {
        d / e
    }
}

/// Instruments with a table: a device newer than the tables is not held to these yet.
fn instruments() -> Vec<&'static DeviceInfo> {
    studio_synths::infos()
        .filter(|i| i.role == DeviceRole::Instrument && tables::has_table(i.kind))
        .collect()
}

fn effects() -> impl Iterator<Item = &'static DeviceInfo> {
    studio_fx::infos().filter(|i| tables::has_table(i.kind))
}

#[test]
fn brighter_and_darker_move_the_spectrum_of_every_synth() {
    let mut failures = Vec::new();
    for info in instruments() {
        if matches!(info.kind, "synth.sampler") {
            continue; // needs a sample loaded
        }
        let base = BTreeMap::new();
        let before = render_synth(info.kind, &base, 12_000);
        let b0 = brightness(&before);
        if b0 == 0.0 {
            continue; // silent by default (a drum pad not on this key)
        }
        for (adj, up) in [(Adjective::Brighter, true), (Adjective::Darker, false)] {
            let p = plan(info, &base, adj, 1.0);
            if p.changes.is_empty() {
                continue;
            }
            let mut after = base.clone();
            p.apply_to(&mut after);
            let b1 = brightness(&render_synth(info.kind, &after, 12_000));
            let ok = if up { b1 > b0 * 1.02 } else { b1 < b0 * 0.98 };
            if !ok {
                failures.push(format!("{} {adj:?}: {b0:.4} -> {b1:.4}", info.kind));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The left channel only: summing to mono would cancel a chorus's or ensemble's wet signal
/// against itself and hide what its tone does.
fn process_fx_left(kind: &str, params: &BTreeMap<String, f32>) -> Vec<f32> {
    process_fx_stereo(kind, params).0
}

fn process_fx(kind: &str, params: &BTreeMap<String, f32>) -> Vec<f32> {
    let (l, r) = process_fx_stereo(kind, params);
    l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect()
}

fn process_fx_stereo(kind: &str, params: &BTreeMap<String, f32>) -> (Vec<f32>, Vec<f32>) {
    let mut fx = studio_fx::create(kind, SR).unwrap();
    for (k, v) in params {
        fx.set_param(k, *v);
    }
    fx.set_tempo(120.0);
    let frames = 36_000;
    let (mut l, mut r) = (vec![0.0f32; frames], vec![0.0f32; frames]);
    // A 50 ms noise burst, then silence.
    let mut seed = 12345u32;
    for i in 0..2400 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let n = (seed >> 9) as f32 / (1u32 << 23) as f32 * 2.0 - 1.0;
        l[i] = 0.5 * n;
        r[i] = 0.5 * n;
    }
    for c in (0..frames).step_by(256) {
        let e = (c + 256).min(frames);
        fx.process(&mut l[c..e], &mut r[c..e]);
    }
    (l, r)
}

#[test]
fn more_space_lengthens_every_reverb_and_delay_tail() {
    let mut failures = Vec::new();
    for info in effects() {
        let c = info.category.to_ascii_lowercase();
        if !(c.contains("reverb") || c.contains("delay")) {
            continue;
        }
        let base = BTreeMap::new();
        let tail = |x: &[f32]| x[9600..].iter().map(|v| v * v).sum::<f32>();
        let t0 = tail(&process_fx(info.kind, &base));
        let p = plan(info, &base, Adjective::MoreSpace, 1.0);
        let mut after = base.clone();
        p.apply_to(&mut after);
        let t1 = tail(&process_fx(info.kind, &after));
        if t1 <= t0 * 1.05 {
            failures.push(format!("{}: tail {t0:.4} -> {t1:.4}", info.kind));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

fn stereo_synth(kind: &str, params: &BTreeMap<String, f32>) -> (Vec<f32>, Vec<f32>) {
    let mut s = studio_synths::create(kind, SR).unwrap();
    for (k, v) in params {
        s.set_param(k, *v);
    }
    let frames = 12_000;
    let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
    let drums = studio_synths::infos().any(|i| i.kind == kind && i.category == "Drums");
    let keys: &[u8] = if drums {
        &[36, 38, 42, 46, 50]
    } else {
        &[57, 64]
    };
    for &k in keys {
        s.note_on(k, 0.8);
    }
    s.render(&mut l, &mut r);
    (l, r)
}

/// Side over mid energy.
fn width(l: &[f32], r: &[f32]) -> f32 {
    let (mut m, mut s) = (0.0f32, 0.0f32);
    for (a, b) in l.iter().zip(r) {
        m += (a + b).powi(2);
        s += (a - b).powi(2);
    }
    if m < 1e-9 {
        0.0
    } else {
        s / m
    }
}

#[test]
fn wider_widens_every_synth_that_answers_to_it() {
    let mut failures = Vec::new();
    for info in instruments() {
        if info.kind == "synth.sampler" {
            continue;
        }
        let base = BTreeMap::new();
        let p = plan(info, &base, Adjective::Wider, 1.0);
        if p.changes.is_empty() {
            continue;
        }
        let (l, r) = stereo_synth(info.kind, &base);
        let w0 = width(&l, &r);
        let mut after = base.clone();
        p.apply_to(&mut after);
        let (l, r) = stereo_synth(info.kind, &after);
        let w1 = width(&l, &r);
        if w0 < 1e-6 && w1 < 1e-6 {
            // A mono instrument: "wider" thickens it (detune, a second oscillator), which a
            // stereo effect after it spreads; there is no side signal to measure here.
            continue;
        }
        if w1 <= w0 * 1.05 + 1e-4 {
            failures.push(format!("{}: width {w0:.4} -> {w1:.4}", info.kind));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn dirtier_adds_harmonics_to_a_sine_in_every_distortion() {
    let mut failures = Vec::new();
    for info in effects() {
        let c = info.category.to_ascii_lowercase();
        if !(c.contains("distortion") || c.contains("saturation") || c.contains("lo-fi")) {
            continue;
        }
        let run = |params: &BTreeMap<String, f32>| {
            let mut fx = studio_fx::create(info.kind, SR).unwrap();
            for (k, v) in params {
                fx.set_param(k, *v);
            }
            let n = 9600;
            let mut l: Vec<f32> = (0..n)
                .map(|i| 0.4 * (i as f32 * 220.0 * std::f32::consts::TAU / SR).sin())
                .collect();
            let mut r = l.clone();
            for c in (0..n).step_by(256) {
                let e = (c + 256).min(n);
                fx.process(&mut l[c..e], &mut r[c..e]);
            }
            brightness(&l[4800..])
        };
        let base = BTreeMap::new();
        let p = plan(info, &base, Adjective::Dirtier, 1.0);
        if p.changes.is_empty() {
            continue;
        }
        let mut after = base.clone();
        p.apply_to(&mut after);
        let (b0, b1) = (run(&base), run(&after));
        if b1 <= b0 * 1.02 {
            failures.push(format!("{}: {b0:.5} -> {b1:.5}", info.kind));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn wider_widens_a_stereo_signal_through_every_effect_that_answers_to_it() {
    let mut failures = Vec::new();
    for info in effects() {
        let base = BTreeMap::new();
        let p = plan(info, &base, Adjective::Wider, 1.0);
        if p.changes.is_empty() {
            continue;
        }
        let run = |params: &BTreeMap<String, f32>| {
            let mut fx = studio_fx::create(info.kind, SR).unwrap();
            for (k, v) in params {
                fx.set_param(k, *v);
            }
            fx.set_tempo(120.0);
            let n = 24_000;
            let (mut seed1, mut seed2) = (1u32, 7u32);
            let noise = |s: &mut u32| {
                *s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (*s >> 9) as f32 / (1u32 << 23) as f32 * 2.0 - 1.0
            };
            let mut l = Vec::with_capacity(n);
            let mut r = Vec::with_capacity(n);
            for _ in 0..n {
                let a = noise(&mut seed1);
                let b = noise(&mut seed2);
                l.push(0.3 * a);
                r.push(0.3 * (0.8 * a + 0.2 * b));
            }
            for c in (0..n).step_by(256) {
                let e = (c + 256).min(n);
                fx.process(&mut l[c..e], &mut r[c..e]);
            }
            width(&l[12_000..], &r[12_000..])
        };
        let mut after = base.clone();
        p.apply_to(&mut after);
        let (w0, w1) = (run(&base), run(&after));
        if w1 <= w0 * 1.03 {
            failures.push(format!("{}: width {w0:.4} -> {w1:.4}", info.kind));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Energy in the first 15 ms over the next 150 ms: higher is a sharper attack.
fn attack_share(x: &[f32]) -> f32 {
    let a: f32 = x[..720].iter().map(|v| v * v).sum();
    let b: f32 = x[720..7920].iter().map(|v| v * v).sum();
    if b < 1e-12 {
        0.0
    } else {
        a / b
    }
}

#[test]
fn punchier_sharpens_and_softer_softens_every_synth_attack() {
    let mut failures = Vec::new();
    for info in instruments() {
        if info.kind == "synth.sampler" {
            continue;
        }
        let base = BTreeMap::new();
        let a0 = attack_share(&render_synth(info.kind, &base, 12_000));
        if a0 == 0.0 {
            continue;
        }
        for (adj, up) in [(Adjective::Punchier, true), (Adjective::Softer, false)] {
            let p = plan(info, &base, adj, 1.0);
            if p.changes.is_empty() {
                continue;
            }
            let mut after = base.clone();
            p.apply_to(&mut after);
            let a1 = attack_share(&render_synth(info.kind, &after, 12_000));
            // Never the other way. (An organ's or a drum machine's attack is already instant:
            // there "softer" is less click and drive, "punchier" more level, not timing.)
            let wrong = if up { a1 < a0 * 0.99 } else { a1 > a0 * 1.01 };
            if wrong {
                failures.push(format!("{} {adj:?}: {a0:.4} -> {a1:.4}", info.kind));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn warmer_never_brightens_a_synth_or_an_effect() {
    let mut failures = Vec::new();
    for info in instruments() {
        if info.kind == "synth.sampler" {
            continue;
        }
        let base = BTreeMap::new();
        let p = plan(info, &base, Adjective::Warmer, 1.0);
        if p.changes.is_empty() {
            continue;
        }
        let b0 = brightness(&render_synth(info.kind, &base, 12_000));
        let mut after = base.clone();
        p.apply_to(&mut after);
        let b1 = brightness(&render_synth(info.kind, &after, 12_000));
        if b0 > 0.0 && b1 > b0 * 1.02 {
            failures.push(format!("{}: {b0:.4} -> {b1:.4}", info.kind));
        }
    }
    for info in effects() {
        let base = BTreeMap::new();
        let p = plan(info, &base, Adjective::Warmer, 1.0);
        if p.changes.is_empty() {
            continue;
        }
        let run =
            |params: &BTreeMap<String, f32>| brightness(&process_fx(info.kind, params)[..9600]);
        let mut after = base.clone();
        p.apply_to(&mut after);
        let (b0, b1) = (run(&base), run(&after));
        if b0 > 0.0 && b1 > b0 * 1.02 {
            failures.push(format!("{}: {b0:.4} -> {b1:.4}", info.kind));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Energy above about 2 kHz over energy below it (a one-pole split): how bright the ear finds
/// it, unlike `brightness`, which white noise's top octave dominates.
fn presence(x: &[f32]) -> f32 {
    let k = 1.0 - (-std::f32::consts::TAU * 2000.0 / SR).exp();
    let (mut lp, mut lo, mut hi) = (0.0f32, 0.0f32, 0.0f32);
    for &v in x {
        lp += k * (v - lp);
        lo += lp * lp;
        hi += (v - lp) * (v - lp);
    }
    if lo < 1e-12 {
        0.0
    } else {
        hi / lo
    }
}

#[test]
fn brighter_and_darker_move_the_spectrum_through_every_effect() {
    let mut failures = Vec::new();
    for info in effects() {
        let base = BTreeMap::new();
        // Only effects without a tail: a reverb's, delay's or chorus's wet signal mixes "more wet"
        // with "brighter" in this measure, and its dispersion and modulation move it besides.
        let dry = process_fx_left(info.kind, &base);
        let e = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        if e(&dry[2600..9600]) > 0.01 * e(&dry[..9600]) {
            continue;
        }
        let run =
            |params: &BTreeMap<String, f32>| presence(&process_fx_left(info.kind, params)[..9600]);
        let b0 = run(&base);
        if b0 == 0.0 {
            continue;
        }
        for (adj, up) in [(Adjective::Brighter, true), (Adjective::Darker, false)] {
            let p = plan(info, &base, adj, 1.0);
            if p.changes.is_empty() {
                continue;
            }
            let mut after = base.clone();
            p.apply_to(&mut after);
            let b1 = run(&after);
            // Never the other way (a small move on a subtle effect may barely show).
            let wrong = if up { b1 < b0 * 0.99 } else { b1 > b0 * 1.01 };
            if wrong {
                failures.push(format!("{} {adj:?}: {b0:.4} -> {b1:.4}", info.kind));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
