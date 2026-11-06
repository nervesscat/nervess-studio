//! `Effect::latency` drives plugin delay compensation: a track whose effects report the wrong
//! latency plays early or late against the rest of the mix. Checked for every built-in effect at
//! its defaults: fed quiet noise (below every default threshold, so dynamics stay linear), the
//! output must line up best with the input delayed by exactly the reported latency.

use studio_device::Effect;

const SR: f32 = 48_000.0;
const BLOCK: usize = 256;
const LEN: usize = 24_000;
/// Longest lag searched, well past any lookahead or oversampler delay.
const MAX_LAG: usize = 2_048;
/// Below this normalised correlation the output is too unlike the input (a wet-only reverb, a
/// pitch shifter) to say where it lines up; such effects are not judged.
const MIN_CORRELATION: f32 = 0.5;

/// Settings an effect is checked at instead of its defaults, where a default modulates the delay
/// itself (tape wow wanders the read point by milliseconds, so no one lag lines up over a short
/// render); `wow_moves_the_tape_s_latency_with_it` covers that case.
const SETTINGS: &[(&str, &[(&str, f32)])] = &[("fx.tape", &[("wow", 0.0), ("flutter", 0.0)])];

fn noise(len: usize, seed: u32, gain: f32) -> Vec<f32> {
    let mut state = 0x9E37_79B9u32 ^ seed;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            gain * ((state as f32 / u32::MAX as f32) * 2.0 - 1.0)
        })
        .collect()
}

/// The lag at which `out` correlates best with `inp`, and that correlation, normalised.
fn best_lag(inp: &[f32], out: &[f32]) -> (usize, f32) {
    // Skip the first part, where envelopes and smoothers settle.
    let start = LEN / 4;
    let n = LEN - start - MAX_LAG;
    let energy = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>().sqrt();
    let ein = energy(&inp[start..start + n]);
    let mut best = (0, 0.0f32);
    for lag in 0..MAX_LAG {
        let o = &out[start + lag..start + lag + n];
        let dot: f32 = inp[start..start + n]
            .iter()
            .zip(o)
            .map(|(a, b)| a * b)
            .sum();
        let c = dot / (ein * energy(o)).max(1e-12);
        if c > best.1 {
            best = (lag, c);
        }
    }
    best
}

#[test]
fn every_effect_reports_the_latency_it_has() {
    let mut problems = Vec::new();
    for (info, make) in studio_fx::REGISTRY {
        let mut fx = make(SR);
        fx.set_tempo(120.0);
        let settings = SETTINGS.iter().find(|(k, _)| *k == info.kind);
        for (id, v) in settings.map_or(&[][..], |(_, s)| s) {
            fx.set_param(id, *v);
        }
        let latency = fx.latency();
        // -36 dBFS: under the default threshold of every compressor, above every default gate.
        let (inl, inr) = (noise(LEN, 1, 0.016), noise(LEN, 2, 0.016));
        let (mut l, mut r) = (inl.clone(), inr.clone());
        for (cl, cr) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)) {
            fx.process(cl, cr);
        }
        let (lag, corr) = best_lag(&inl, &l);
        if corr < MIN_CORRELATION {
            continue;
        }
        if lag.abs_diff(latency) > 1 {
            problems.push(format!(
                "{}: reports {latency} samples, lines up at {lag} (correlation {corr:.2})",
                info.kind
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn wow_moves_the_tape_s_latency_with_it() {
    let make = studio_fx::REGISTRY
        .iter()
        .find(|(i, _)| i.kind == "fx.tape")
        .unwrap()
        .1;
    let mut fx = make(SR);
    fx.set_param("wow", 0.0);
    fx.set_param("flutter", 0.0);
    let still = fx.latency();
    // Full wow swings the read point around 2 ms behind the write head.
    fx.set_param("wow", 1.0);
    let wobbling = fx.latency();
    assert!(
        (90..=110).contains(&(wobbling - still)),
        "{still} -> {wobbling}"
    );
}
