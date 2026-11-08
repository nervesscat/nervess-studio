//! Time-based effects against their knobs: a reverb's measured RT60 against its Decay, a
//! delay's echo against its Time (free and tempo-synced).

use crate::render::*;

/// Reverbs whose Decay knob is an RT60 in seconds, and the decays measured.
pub const REVERBS: &[&str] = &["fx.hall", "fx.plate", "fx.spring", "fx.shimmer"];
pub const DECAYS: &[f32] = &[1.0, 3.0];

/// Settings for the RT60 measurement. The shimmer's Decay is its tank's: each pass shifts the
/// tail up an octave into the damping, so shimmer itself shortens the tail by design.
pub const REVERB_SETUP: &[(&str, &[(&str, f32)])] = &[("fx.shimmer", &[("shimmer", 0.0)])];

/// RT60 of an impulse response (mono), by Schroeder backward integration of its energy and a
/// least-squares line over -5..-25 dB (T20), extrapolated to 60 dB. `None` if it never decays
/// 25 dB.
pub fn rt60(x: &[f32], sr: f32) -> Option<f32> {
    let mut e: Vec<f64> = x.iter().map(|v| (*v as f64).powi(2)).collect();
    for i in (0..e.len() - 1).rev() {
        e[i] += e[i + 1];
    }
    let total = e[0].max(1e-30);
    let db: Vec<f32> = e
        .iter()
        .map(|v| (10.0 * (v / total).log10()) as f32)
        .collect();
    let a = db.iter().position(|v| *v <= -5.0)?;
    let b = db.iter().position(|v| *v <= -25.0)?;
    if b <= a + 10 {
        return None;
    }
    let (mut sx, mut sy, mut sxx, mut sxy) = (0f64, 0f64, 0f64, 0f64);
    let m = (b - a) as f64;
    for (i, v) in db[a..b].iter().enumerate() {
        let t = (a + i) as f64 / sr as f64;
        sx += t;
        sy += *v as f64;
        sxx += t * t;
        sxy += t * *v as f64;
    }
    let slope = (m * sxy - sx * sy) / (m * sxx - sx * sx);
    (slope < 0.0).then(|| (-60.0 / slope) as f32)
}

/// Measured RT60 of a reverb at a Decay setting: wet only, no predelay, an impulse.
pub fn reverb_rt60(kind: &str, decay: f32) -> Option<f32> {
    let sr = crate::SR;
    let mut fx = effect(kind, sr);
    fx.set_param("decay", decay);
    fx.set_param("mix", 1.0);
    fx.set_param("predelay", 0.0);
    for (k, set) in REVERB_SETUP {
        if *k == kind {
            for (id, v) in *set {
                fx.set_param(id, *v);
            }
        }
    }
    fx.reset();
    let n = ((decay * 2.5 + 1.0) * sr) as usize;
    let out = process_effect(fx.as_mut(), &impulse(n), 256, |_, _| {});
    rt60(&out.mono(), sr)
}

/// Lag of the first echo of an impulse through fx.delay, in ms: wet only, no feedback, no
/// modulation; free at `time_ms`, or synced to `division` at `bpm` when given.
pub fn delay_lag_ms(time_ms: f32, sync: Option<(f32, f32)>) -> f32 {
    let sr = crate::SR;
    let mut fx = effect("fx.delay", sr);
    fx.set_param("mix", 1.0);
    fx.set_param("feedback", 0.0);
    fx.set_param("mod_depth", 0.0);
    fx.set_param("mode", 2.0);
    match sync {
        Some((division, bpm)) => {
            fx.set_param("sync", 1.0);
            fx.set_param("division", division);
            fx.set_tempo(bpm);
        }
        None => {
            fx.set_param("sync", 0.0);
            fx.set_param("time", time_ms);
        }
    }
    // As the engine does after loading a device: smoothers start at their targets.
    fx.reset();
    let n = (2.5 * sr) as usize;
    let out = process_effect(fx.as_mut(), &impulse(n), 256, |_, _| {});
    let k = out
        .l
        .iter()
        .enumerate()
        .fold(
            (0, 0f32),
            |b, (i, v)| if v.abs() > b.1 { (i, v.abs()) } else { b },
        )
        .0;
    k as f32 / sr * 1000.0
}

/// One time-based measurement against its knob.
#[derive(Clone, Debug)]
pub struct TimeCheck {
    pub kind: &'static str,
    /// The check's name in `limits::OPEN`: "rt60" or "delay time".
    pub check: &'static str,
    pub what: String,
    pub nominal: f32,
    pub measured: Option<f32>,
    pub unit: &'static str,
    /// Allowed measured / nominal.
    pub ratio: (f32, f32),
}

impl TimeCheck {
    pub fn pass(&self) -> bool {
        self.measured
            .is_some_and(|m| m / self.nominal >= self.ratio.0 && m / self.nominal <= self.ratio.1)
    }
}

/// RT60 within this ratio of the Decay knob: rooms and plates are not exactly exponential, and
/// a knob within 25 % is what a mix engineer can trust.
pub const RT60_RATIO: (f32, f32) = (0.75, 1.33);

pub fn time_checks() -> Vec<TimeCheck> {
    let mut v = Vec::new();
    for kind in REVERBS {
        for d in DECAYS {
            v.push(TimeCheck {
                kind,
                check: "rt60",
                what: format!("RT60 at Decay {d} s"),
                nominal: *d,
                measured: reverb_rt60(kind, *d),
                unit: "s",
                ratio: RT60_RATIO,
            });
        }
    }
    // A sample's worth either way at 48 kHz.
    let tight = (1.0 - 0.03, 1.0 + 0.03);
    for ms in [10.0, 250.0, 1000.0] {
        v.push(TimeCheck {
            kind: "fx.delay",
            check: "delay time",
            what: format!("echo at Time {ms} ms"),
            nominal: ms,
            measured: Some(delay_lag_ms(ms, None)),
            unit: "ms",
            ratio: tight,
        });
    }
    // 1/4 at 120 BPM = 500 ms, 1/8. at 100 BPM = 450 ms, 1/16T at 90 BPM = 111.1 ms.
    for (div, label, bpm, ms) in [
        (4.0, "1/4", 120.0, 500.0),
        (8.0, "1/8.", 100.0, 450.0),
        (12.0, "1/16T", 90.0, 1000.0 / 9.0),
    ] {
        v.push(TimeCheck {
            kind: "fx.delay",
            check: "delay time",
            what: format!("echo synced {label} at {bpm} BPM"),
            nominal: ms,
            measured: Some(delay_lag_ms(0.0, Some((div, bpm)))),
            unit: "ms",
            ratio: tight,
        });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rt60_of_an_exponential_decay() {
        let sr = 48_000.0;
        // -60 dB in 2 s.
        let k = (-6.9078f32 / (2.0 * sr)).exp();
        let mut s = 1u32;
        let x: Vec<f32> = (0..(3.0 * sr) as usize)
            .map(|i| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s as f32 / u32::MAX as f32 - 0.5) * k.powi(i as i32)
            })
            .collect();
        let t = rt60(&x, sr).unwrap();
        assert!((t - 2.0).abs() < 0.1, "{t}");
    }
}
