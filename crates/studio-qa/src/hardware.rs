//! Each emulation's key measurable traits against the published figures of the hardware it
//! models: filter slopes, resonance tracking across sample rates, chorus delay times and LFO
//! rates.

use crate::measure::*;
use crate::render::*;
use crate::spectrum::*;

/// One trait of one device, measured and compared to its published figure.
#[derive(Clone, Debug)]
pub struct SpecCheck {
    pub kind: &'static str,
    /// What is measured, e.g. "low-pass slope".
    pub what: String,
    /// The published figure, as text.
    pub spec: String,
    /// Where it comes from.
    pub source: &'static str,
    pub measured: f32,
    pub unit: &'static str,
    /// The window the measurement must land in.
    pub range: (f32, f32),
}

impl SpecCheck {
    pub fn pass(&self) -> bool {
        self.measured >= self.range.0 && self.measured <= self.range.1
    }
}

/// Instrument low-pass filters and the slope of the circuit each models, with the source.
/// (kind, slope dB/oct, tolerance, circuit / source).
pub const SYNTH_FILTERS: &[(&str, f32, f32, &str)] = &[
    ("synth.mono", 24.0, 4.0, "Moog transistor ladder, 4 poles (Minimoog service manual)"),
    ("synth.memorymoog", 24.0, 4.0, "Moog ladder, 4 poles (Memorymoog service manual)"),
    ("synth.prophet", 24.0, 4.0, "CEM3320 in 4-pole low pass (Prophet-5 Rev 3 service manual)"),
    ("synth.sh101", 24.0, 4.0, "Roland IR3109 OTA, 4 poles (SH-101 service notes)"),
    ("synth.poly", 24.0, 4.0, "Roland IR3109 OTA, 4 poles (Juno-60 service notes)"),
    ("synth.monopoly", 24.0, 4.0, "SSM2044, 4 poles (Mono/Poly service manual)"),
    ("synth.matrix", 24.0, 4.0, "CEM3372 4-pole low pass (Matrix-6 service manual)"),
    ("synth.acid", 20.0, 5.0, "TB-303 diode ladder: 4 unequal poles, 18-24 dB/oct (Stinchcombe, 'Analysis of the TB-303 filter')"),
];

/// Parameters that would move the cutoff during the measurement, zeroed (or at minimum).
const STILL: &[&str] = &[
    "resonance",
    "env_amt",
    "env_mod",
    "vcf_env1",
    "fx_env",
    "key_follow",
    "kbd_track",
    "key_track",
    "kbd",
    "drift",
    "slop",
    "vintage",
    "lfo_vcf",
    "vcf_lfo",
    "lfo_cutoff",
    "drive",
    "overdrive",
    "accent",
];

/// Slope of an instrument's low pass in dB/oct: a 55 Hz note with the cutoff at 300 Hz and
/// everything that moves it held still; the odd harmonics (which saw and square both carry at
/// 1/n) are compensated for 1/n and the slope fitted between 1.2 and 4.8 kHz (4-16 x cutoff, on the asymptote and above the window's leakage floor).
pub fn synth_filter_slope(kind: &str) -> f32 {
    let sr = crate::SR;
    let info = studio_synths::infos().find(|i| i.kind == kind).unwrap();
    let mut d = instrument(kind, sr);
    for p in info.params {
        if STILL.contains(&p.id) {
            d.set_param(p.id, p.min.max(0.0).min(p.max));
        }
    }
    // Hold the note at full level (the 303's VCA decays on its own).
    for id in ["amp_decay"] {
        if let Some(p) = info.params.iter().find(|p| p.id == id) {
            d.set_param(id, p.max);
        }
    }
    d.set_param("cutoff", 300.0);
    let n = 65_536;
    let out = render_note(d.as_mut(), sr, 33, 1.0, 0.3 + n as f32 / sr, 0.0);
    let a = (0.3 * sr) as usize;
    let x = &out.mono()[a..a + n];
    let spec = power_spectrum(x);
    let f0 = 55.0f32;
    // Least squares of (level + 20 log n) against log2 f over the odd harmonics in the band.
    let (mut sx, mut sy, mut sxx, mut sxy, mut m) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut h = 1;
    while (h as f32) * f0 < 4800.0 {
        let f = h as f32 * f0;
        if f >= 1200.0 {
            let tol = (0.02 * f).max(8.0).min(25.0);
            let p = band_power(&spec, n, sr, f - tol, f + tol);
            let lvl = 10.0 * (p + 1e-30).log10() + 20.0 * (h as f64).log10();
            let lx = (f as f64).log2();
            sx += lx;
            sy += lvl;
            sxx += lx * lx;
            sxy += lx * lvl;
            m += 1.0;
        }
        h += 2;
    }
    let slope = (m * sxy - sx * sy) / (m * sxx - sx * sx);
    -slope as f32
}

/// fx.filter's low pass slope (dB/oct) for a slope choice, from white noise in and out:
/// cutoff 250 Hz, resonance 0, the response at 2 and 4 kHz (3-4 octaves up, on the asymptote
/// and clear of the bilinear transform's warping near Nyquist).
pub fn fx_filter_slope(slope_choice: f32) -> f32 {
    let sr = crate::SR;
    let mut fx = effect("fx.filter", sr);
    fx.set_param("mode", 0.0);
    fx.set_param("slope", slope_choice);
    fx.set_param("cutoff", 250.0);
    fx.set_param("resonance", 0.0);
    let n = 65_536;
    let input = noise(0.25, n + 4096, 3);
    let out = process_effect(fx.as_mut(), &input, 256, |_, _| {});
    let (i, o) = (&input.l[4096..], &out.l[4096..]);
    response_db(i, o, sr, 2000.0) - response_db(i, o, sr, 4000.0)
}

/// Where fx.filter's resonant peak sits for a cutoff, at a sample rate: the peak of its impulse
/// response with resonance 0.9, in cents off the cutoff.
pub fn fx_filter_peak_cents(cutoff: f32, sr: f32) -> f32 {
    let mut fx = effect("fx.filter", sr);
    fx.set_param("mode", 0.0);
    fx.set_param("slope", 0.0);
    fx.set_param("cutoff", cutoff);
    fx.set_param("resonance", 0.9);
    let n = (32_768.0 * sr / 48_000.0) as usize;
    let n = n.next_power_of_two();
    let out = process_effect(fx.as_mut(), &impulse(n), 256, |_, _| {});
    let spec = power_spectrum(&out.l);
    let f = peak_hz(&spec, n, sr, cutoff / 2.0, (cutoff * 2.0).min(0.49 * sr));
    1200.0 * (f / cutoff).log2()
}

/// A chorus's wet delay over time: impulses every 10 ms through the effect at full wet, the lag
/// of each one's strongest echo. Returns the delays in ms, one per 10 ms.
pub fn chorus_delays(kind: &str, setup: &[(&str, f32)], seconds: f32) -> Vec<f32> {
    let sr = crate::SR;
    let mut fx = effect(kind, sr);
    for (id, v) in setup {
        fx.set_param(id, *v);
    }
    let step = (0.01 * sr) as usize;
    let frames = (seconds * sr) as usize;
    let mut input = Stereo::silence(frames);
    for i in (0..frames).step_by(step) {
        input.l[i] = 1.0;
        input.r[i] = 1.0;
    }
    let out = process_effect(fx.as_mut(), &input, 64, |_, _| {});
    let min_lag = (0.0005 * sr) as usize;
    (0..frames - step)
        .step_by(step)
        .map(|i| {
            let w = &out.l[i + min_lag..i + step];
            let k = w
                .iter()
                .enumerate()
                .fold(
                    (0, 0f32),
                    |b, (j, v)| if v.abs() > b.1 { (j, v.abs()) } else { b },
                )
                .0;
            (k + min_lag) as f32 / sr * 1000.0
        })
        .collect()
}

/// The rate of a modulation curve sampled at `rate` Hz: mean-crossings / 2 per second, after
/// skipping the first half second (smoothers settling).
pub fn curve_rate(curve: &[f32], rate: f32) -> f32 {
    let skip = (rate / 2.0) as usize;
    let c = &curve[skip.min(curve.len())..];
    let m = mean(c);
    // A little hysteresis so one-sample jitter around the mean does not count.
    let band = 0.1 * (c.iter().fold(f32::MIN, |a, v| a.max(*v)) - m).abs();
    let mut above = c.first().is_some_and(|v| *v > m);
    let mut crossings = 0;
    for v in c {
        if above && *v < m - band {
            above = false;
            crossings += 1;
        } else if !above && *v > m + band {
            above = true;
            crossings += 1;
        }
    }
    crossings as f32 / 2.0 / (c.len() as f32 / rate)
}

/// Every hardware comparison.
pub fn spec_checks() -> Vec<SpecCheck> {
    let mut v = Vec::new();
    for (kind, slope, tol, source) in SYNTH_FILTERS {
        v.push(SpecCheck {
            kind,
            what: "low-pass slope".into(),
            spec: format!("{slope:.0} dB/oct"),
            source,
            measured: synth_filter_slope(kind),
            unit: "dB/oct",
            range: (slope - tol, slope + tol),
        });
    }
    for (choice, slope) in [(0.0, 12.0), (1.0, 24.0)] {
        v.push(SpecCheck {
            kind: "fx.filter",
            what: format!("low-pass slope, {slope:.0} dB mode"),
            spec: format!("{slope:.0} dB/oct"),
            source: "its own Slope switch (2- and 4-pole state-variable)",
            measured: fx_filter_slope(choice),
            unit: "dB/oct",
            range: (slope - 2.0, slope + 2.0),
        });
    }
    for sr in [44_100.0, 48_000.0, 96_000.0] {
        for cutoff in [250.0, 1000.0, 4000.0, 12_000.0] {
            if cutoff > 0.4 * sr {
                continue;
            }
            v.push(SpecCheck {
                kind: "fx.filter",
                what: format!("resonant peak at {cutoff:.0} Hz, {:.1} kHz", sr / 1000.0),
                spec: "on the cutoff (±50 cents)".into(),
                source: "the Cutoff knob: a resonant peak tracks it at every sample rate",
                measured: fx_filter_peak_cents(cutoff, sr),
                unit: "cents",
                range: (-50.0, 50.0),
            });
        }
    }
    // Juno-60 chorus: BBD clocked by a triangle LFO; mode I 0.513 Hz, mode II 0.863 Hz, both
    // sweeping the delay between about 1.66 and 5.35 ms; I+II a fast 9.75 Hz shallow vibrato.
    let src = "Juno-60 service notes; Kadis, 'Juno-60 chorus analysis' (MN3009 BBD)";
    for (mode, label, rate) in [(0.0, "I", 0.513), (1.0, "II", 0.863), (2.0, "I+II", 9.75)] {
        let setup = [("mode", mode), ("mix", 1.0), ("noise", 0.0)];
        let secs = if rate > 5.0 { 3.0 } else { 6.5 };
        let d = chorus_delays("fx.chorus", &setup, secs);
        v.push(SpecCheck {
            kind: "fx.chorus",
            what: format!("mode {label} LFO rate"),
            spec: format!("{rate} Hz"),
            source: src,
            measured: curve_rate(&d, 100.0),
            unit: "Hz",
            range: (rate * 0.9, rate * 1.1),
        });
        if mode < 2.0 {
            let skip = &d[50..];
            let lo = skip.iter().fold(f32::MAX, |a, v| a.min(*v));
            let hi = skip.iter().fold(f32::MIN, |a, v| a.max(*v));
            v.push(SpecCheck {
                kind: "fx.chorus",
                what: format!("mode {label} shortest delay"),
                spec: "1.66 ms".into(),
                source: src,
                measured: lo,
                unit: "ms",
                range: (1.66 - 0.4, 1.66 + 0.4),
            });
            v.push(SpecCheck {
                kind: "fx.chorus",
                what: format!("mode {label} longest delay"),
                spec: "5.35 ms".into(),
                source: src,
                measured: hi,
                unit: "ms",
                range: (5.35 - 0.4, 5.35 + 0.4),
            });
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_rate_counts_cycles() {
        let c: Vec<f32> = (0..1000)
            .map(|i| (2.0 * std::f32::consts::PI * 0.5 * i as f32 / 100.0).sin())
            .collect();
        let r = curve_rate(&c, 100.0);
        assert!((r - 0.5).abs() < 0.06, "{r}");
    }
}
