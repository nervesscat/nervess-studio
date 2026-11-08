//! `Effect::reset` is called on transport stop and seek: afterwards an effect must sound as if
//! it had never heard anything. Checked for every built-in effect, at its defaults and at every
//! preset: two instances fed different material, then reset, must render the same block
//! identically, and an echo, reverb tail or held envelope must not survive the reset.

use studio_device::{default_of, Effect};

const SR: f32 = 48_000.0;
const BLOCK: usize = 256;
/// Peak above which output after a reset, fed only silence, counts as a surviving tail.
const SILENCE: f32 = 1e-4;

/// Effects that make sound of their own by design (hiss, hum, crackle): not held to silence,
/// only to identical renders.
const NOISY: &[&str] = &["fx.lofi", "fx.tape"];
/// Parameters that only add noise of the effect's own: held at zero for the silence check.
const NOISE_PARAMS: &[(&str, &str)] = &[("fx.chorus", "noise"), ("fx.tape_echo", "hiss")];

/// A deterministic test signal: a decaying chord with a noise burst, louder or softer by `seed`.
fn signal(len: usize, seed: u32) -> (Vec<f32>, Vec<f32>) {
    let mut state = 0x9E37_79B9u32 ^ seed.wrapping_mul(0x85EB_CA6B);
    let mut noise = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state as f32 / u32::MAX as f32) * 2.0 - 1.0
    };
    let gain = 0.3 + 0.2 * (seed % 3) as f32;
    let (mut l, mut r) = (vec![0.0; len], vec![0.0; len]);
    for i in 0..len {
        let t = i as f32 / SR;
        let tone = [110.0, 220.0 * 1.26, 330.0 * 1.5]
            .iter()
            .map(|f| (std::f32::consts::TAU * f * (1.0 + seed as f32 * 0.01) * t).sin())
            .sum::<f32>()
            / 3.0;
        let burst = if i % 9_600 < 480 { noise() } else { 0.0 };
        let env = (-3.0 * (t % 0.5)).exp();
        l[i] = gain * (tone * env + 0.5 * burst);
        r[i] = gain * (tone * env * 0.8 - 0.5 * burst);
    }
    (l, r)
}

fn process(fx: &mut dyn Effect, l: &mut [f32], r: &mut [f32]) {
    for (cl, cr) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)) {
        fx.process(cl, cr);
    }
}

/// A fresh instance set up with `params`, fed `seed`'s material for half a second, then reset.
fn warmed_and_reset(
    make: fn(f32) -> Box<dyn Effect>,
    params: &[(&str, f32)],
    seed: u32,
    quiet: bool,
) -> Box<dyn Effect> {
    let mut fx = make(SR);
    fx.set_tempo(120.0);
    for (id, v) in params {
        fx.set_param(id, *v);
    }
    let kind = fx.info().kind;
    for (_, id) in NOISE_PARAMS.iter().filter(|(k, _)| quiet && *k == kind) {
        fx.set_param(id, 0.0);
    }
    let (mut l, mut r) = signal(SR as usize / 2, seed);
    process(fx.as_mut(), &mut l, &mut r);
    fx.reset();
    fx
}

fn check(
    kind: &str,
    what: &str,
    make: fn(f32) -> Box<dyn Effect>,
    params: &[(&str, f32)],
) -> Vec<String> {
    let mut problems = Vec::new();

    // Silence after a reset stays silent.
    let mut fx = warmed_and_reset(make, params, 1, true);
    let latency = fx.latency();
    let (mut l, mut r) = (vec![0.0; SR as usize / 4], vec![0.0; SR as usize / 4]);
    process(fx.as_mut(), &mut l, &mut r);
    let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
    if !NOISY.contains(&kind) && !(peak <= SILENCE) {
        problems.push(format!(
            "{kind} {what}: silence after reset peaks at {peak:.2e}"
        ));
    }
    if fx.latency() != latency {
        problems.push(format!(
            "{kind} {what}: latency changed from {latency} to {} while processing",
            fx.latency()
        ));
    }

    // What came before the reset does not change what comes after, noise included: a song
    // bounced twice gives the same file.
    let mut a = warmed_and_reset(make, params, 2, false);
    let mut b = warmed_and_reset(make, params, 3, false);
    let (mut al, mut ar) = signal(SR as usize / 4, 4);
    let (mut bl, mut br) = (al.clone(), ar.clone());
    process(a.as_mut(), &mut al, &mut ar);
    process(b.as_mut(), &mut bl, &mut br);
    let diff = al
        .iter()
        .zip(&bl)
        .chain(ar.iter().zip(&br))
        .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()));
    if !(diff <= 1e-5) {
        let first = al
            .iter()
            .zip(&bl)
            .chain(ar.iter().zip(&br))
            .position(|(x, y)| (x - y).abs() > 1e-5)
            .map(|i| i % al.len())
            .unwrap_or(0);
        problems.push(format!(
            "{kind} {what}: renders after reset differ by {diff:.2e} (first at sample {first})"
        ));
    }
    problems
}

#[test]
fn reset_forgets_everything_heard_before() {
    let mut problems = Vec::new();
    for info in studio_fx::infos() {
        let make = studio_fx::REGISTRY
            .iter()
            .find(|(i, _)| i.kind == info.kind)
            .map(|(_, m)| *m)
            .unwrap();
        problems.extend(check(info.kind, "defaults", make, &[]));
        let fresh = make(SR);
        for preset in fresh.presets() {
            let params: Vec<(&str, f32)> = preset
                .params
                .iter()
                .filter(|(id, _)| default_of(info, id).is_some())
                .map(|&(id, v)| {
                    let noise = NOISE_PARAMS.contains(&(info.kind, id));
                    (id, if noise { 0.0 } else { v })
                })
                .collect();
            problems.extend(check(
                info.kind,
                &format!("preset {:?}", preset.name),
                make,
                &params,
            ));
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}
