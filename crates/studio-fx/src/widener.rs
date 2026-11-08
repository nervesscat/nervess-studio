//! Stereo widener and imager. Mid/side width from mono (0%) to twice as wide (200%), or a Haas
//! mode that adds width from a short delay: the mono-safe Haas puts the delayed mid in the side
//! only, so it cancels completely in a mono sum; the classic Haas delays the right channel
//! outright. Bass mono folds the side below a crossover, the side high-pass keeps the added
//! width out of the low end, and the correlation guard backs the added width off when the output
//! drifts out of phase.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::biquad::Shape;
use studio_dsp::{Biquad, Crossover2, DelayLine, Smoother};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.widener",
    name: "Stereo Widener",
    role: DeviceRole::Effect,
    category: "Utility",
    description: "Stereo imager: mid/side width 0-200%, mono-safe or classic Haas widening, bass \
                  mono below a crossover, side high-pass, balance and a correlation guard that \
                  keeps the image from going out of phase.",
    params: &[
        ParamInfo::new("width", "Width", 0.0, 2.0, 1.4, Unit::Normal).group("Width"),
        ParamInfo::choice("mode", "Mode", MODES, 0).group("Width"),
        ParamInfo::new("haas", "Haas Amount", 0.0, 1.0, 0.5, Unit::Normal).group("Haas"),
        ParamInfo::new("delay", "Haas Delay", 1.0, 40.0, 15.0, Unit::Ms).group("Haas"),
        ParamInfo::new("bass_mono", "Bass Mono", 0.0, 500.0, 0.0, Unit::Hz).group("Filters"),
        ParamInfo::new("side_hp", "Side High-Pass", 20.0, 4_000.0, 150.0, Unit::Hz)
            .group("Filters"),
        ParamInfo::new("balance", "Balance", -1.0, 1.0, 0.0, Unit::Generic).group("Output"),
        ParamInfo::new("safe", "Correlation Guard", 0.0, 1.0, 1.0, Unit::Toggle).group("Output"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
    ],
};

const MODES: &[&str] = &["Mid/Side", "Haas (Mono-Safe)", "Haas (Classic)"];
const MAX_DELAY_S: f32 = 0.05;
/// The guard lets the full added width through while the output's correlation is at or above
/// `GUARD_HIGH`, and none of it at `GUARD_LOW` or below.
const GUARD_HIGH: f32 = 0.1;
const GUARD_LOW: f32 = -0.1;
/// Time over which the correlation meter averages.
const CORR_MS: f32 = 150.0;

static PRESETS: &[Preset] = &[
    Preset {
        name: "Subtle Wide",
        tags: &["subtle", "mix", "bus"],
        params: &[("width", 1.2)],
    },
    Preset {
        name: "Super Wide Pad",
        tags: &["wide", "pad", "synth", "ambient"],
        params: &[("width", 1.9), ("side_hp", 300.0), ("bass_mono", 150.0)],
    },
    Preset {
        name: "Mono-Safe Haas",
        tags: &["haas", "mono", "wide", "mono compatible"],
        params: &[
            ("mode", 1.0),
            ("width", 1.0),
            ("haas", 0.6),
            ("delay", 18.0),
            ("side_hp", 250.0),
        ],
    },
    Preset {
        name: "Classic Haas Guitar",
        tags: &["haas", "guitar", "double", "80s"],
        params: &[
            ("mode", 2.0),
            ("width", 1.0),
            ("haas", 1.0),
            ("delay", 12.0),
        ],
    },
    Preset {
        name: "Master Imager",
        tags: &["master", "imager", "subtle", "club"],
        params: &[("width", 1.15), ("bass_mono", 120.0), ("side_hp", 400.0)],
    },
    Preset {
        name: "Club Bass Mono",
        tags: &["bass", "mono", "club", "master"],
        params: &[("width", 1.0), ("bass_mono", 150.0)],
    },
    Preset {
        name: "Narrow Focus",
        tags: &["narrow", "focus", "vocal"],
        params: &[("width", 0.6)],
    },
    Preset {
        name: "Mono Check",
        tags: &["mono", "check", "reference"],
        params: &[("width", 0.0), ("safe", 0.0)],
    },
    Preset {
        name: "Vocal Air Spread",
        tags: &["vocal", "air", "wide", "bright"],
        params: &[
            ("mode", 1.0),
            ("width", 1.3),
            ("haas", 0.35),
            ("delay", 9.0),
            ("side_hp", 2_000.0),
        ],
    },
];

pub struct Widener {
    sr: f32,
    width: Smoother,
    mode: usize,
    haas: Smoother,
    delay_ms: Smoother,
    bass_mono: f32,
    side_hp_hz: f32,
    balance: f32,
    safe: bool,
    mix: f32,
    xover: Crossover2,
    side_hp: [Biquad; 2],
    mid_delay: DelayLine,
    right_delay: DelayLine,
    // Correlation meter: running means of L*R, L^2 and R^2.
    lr: f32,
    ll: f32,
    rr: f32,
    corr_coeff: f32,
    guard: f32,
    guard_coeff: f32,
}

impl Widener {
    pub fn new(sample_rate: f32) -> Self {
        let mut w = Self {
            sr: sample_rate,
            width: Smoother::new(1.4, 20.0, sample_rate),
            mode: 0,
            haas: Smoother::new(0.5, 20.0, sample_rate),
            delay_ms: Smoother::new(15.0, 50.0, sample_rate),
            bass_mono: 0.0,
            side_hp_hz: 150.0,
            balance: 0.0,
            safe: true,
            mix: 1.0,
            xover: Crossover2::new(120.0, sample_rate),
            side_hp: [Biquad::new(); 2],
            mid_delay: DelayLine::with_seconds(MAX_DELAY_S, sample_rate),
            right_delay: DelayLine::with_seconds(MAX_DELAY_S, sample_rate),
            lr: 0.0,
            ll: 0.0,
            rr: 0.0,
            corr_coeff: 1.0 - (-1.0 / (CORR_MS * 0.001 * sample_rate)).exp(),
            guard: 1.0,
            guard_coeff: 1.0 - (-1.0 / (0.05 * sample_rate)).exp(),
        };
        w.update_filters();
        w
    }

    fn update_filters(&mut self) {
        if self.bass_mono > 0.0 {
            self.xover.set(self.bass_mono.max(20.0), self.sr);
        }
        for s in &mut self.side_hp {
            s.set(Shape::HighPass, self.side_hp_hz, 0.707, 0.0, self.sr);
        }
    }

    /// The output's correlation, -1 (out of phase) to 1 (mono); 1 for silence.
    fn correlation(&self) -> f32 {
        let den = (self.ll * self.rr).sqrt();
        if den < 1e-9 {
            1.0
        } else {
            (self.lr / den).clamp(-1.0, 1.0)
        }
    }
}

impl Effect for Widener {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "width" => self.width.target = value.clamp(0.0, 2.0),
            "mode" => self.mode = value.round().clamp(0.0, (MODES.len() - 1) as f32) as usize,
            "haas" => self.haas.target = value.clamp(0.0, 1.0),
            "delay" => self.delay_ms.target = value.clamp(1.0, 40.0),
            "bass_mono" => {
                let was_off = self.bass_mono <= 0.0;
                self.bass_mono = value.clamp(0.0, 500.0);
                if was_off {
                    self.xover.reset();
                }
                self.update_filters();
            }
            "side_hp" => {
                self.side_hp_hz = value.clamp(20.0, 4_000.0);
                self.update_filters();
            }
            "balance" => self.balance = value.clamp(-1.0, 1.0),
            "safe" => self.safe = value >= 0.5,
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let ms = self.sr * 0.001;
        let gl = (1.0 - self.balance).min(1.0);
        let gr = (1.0 + self.balance).min(1.0);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (dl, dr) = (*l, *r);
            let width = self.width.next();
            let haas = self.haas.next();
            let delay = (self.delay_ms.next() * ms).max(1.0);
            let m = 0.5 * (dl + dr);
            let mut s = 0.5 * (dl - dr);
            if self.bass_mono > 0.0 {
                s = self.xover.process(s).1;
            }
            // Narrowing is full band; the width added on top of the input's own side (by the
            // width or the mono-safe Haas) is high-passed and watched by the guard.
            let narrow = s * (width - 1.0).min(0.0);
            let mut extra = s * (width - 1.0).max(0.0);
            if self.mode == 1 {
                extra += haas * self.mid_delay.read_cubic(delay);
            }
            self.mid_delay.write(m);
            let y = self.side_hp[0].process(extra);
            extra = self.side_hp[1].process(y);
            if self.safe {
                let c = self.correlation();
                let target = ((c - GUARD_LOW) / (GUARD_HIGH - GUARD_LOW)).clamp(0.0, 1.0);
                self.guard += (target - self.guard) * self.guard_coeff;
                extra *= self.guard;
            }
            let side = s + narrow + extra;
            let mut ol = m + side;
            let mut or = m - side;
            if self.mode == 2 {
                let rd = self.right_delay.read_cubic(delay);
                self.right_delay.write(or);
                or += (rd - or) * haas;
            }
            ol *= gl;
            or *= gr;
            let k = self.corr_coeff;
            self.lr += (ol * or - self.lr) * k;
            self.ll += (ol * ol - self.ll) * k;
            self.rr += (or * or - self.rr) * k;
            *l = dl + (ol - dl) * self.mix;
            *r = dr + (or - dr) * self.mix;
        }
    }

    fn reset(&mut self) {
        self.xover.reset();
        self.side_hp.iter_mut().for_each(Biquad::reset);
        self.mid_delay.clear();
        self.right_delay.clear();
        self.lr = 0.0;
        self.ll = 0.0;
        self.rr = 0.0;
        self.guard = 1.0;
        self.width.snap();
        self.haas.snap();
        self.delay_ms.snap();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_dsp::WhiteNoise;

    const SR: f32 = 48_000.0;

    /// Independent noise on each side (correlation near zero).
    fn noise(n: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut a, mut b) = (WhiteNoise::new(1), WhiteNoise::new(2));
        let l = (0..n).map(|_| a.next() * 0.3).collect();
        let r = (0..n).map(|_| b.next() * 0.3).collect();
        (l, r)
    }

    fn corr(l: &[f32], r: &[f32]) -> f32 {
        let lr: f32 = l.iter().zip(r).map(|(a, b)| a * b).sum();
        let ll: f32 = l.iter().map(|a| a * a).sum();
        let rr: f32 = r.iter().map(|b| b * b).sum();
        lr / (ll * rr).sqrt()
    }

    fn make(params: &[(&str, f32)]) -> Widener {
        let mut w = Widener::new(SR);
        for (id, v) in params {
            w.set_param(id, *v);
        }
        w.reset();
        w
    }

    #[test]
    fn presets_use_real_params_in_range_and_stay_finite() {
        assert!((6..=12).contains(&PRESETS.len()));
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
            let mut w = make(p.params);
            let (mut l, mut r) = noise(24_000);
            w.process(&mut l, &mut r);
            assert!(
                l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 2.0),
                "{}",
                p.name
            );
        }
    }

    #[test]
    fn width_zero_is_mono_and_unity_is_transparent() {
        let mut w = make(&[("width", 0.0), ("safe", 0.0)]);
        let (mut l, mut r) = noise(4_800);
        w.process(&mut l, &mut r);
        assert!(l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-6));

        let mut w = make(&[("width", 1.0)]);
        let (l0, r0) = noise(4_800);
        let (mut l, mut r) = (l0.clone(), r0.clone());
        w.process(&mut l, &mut r);
        assert!(l.iter().zip(&l0).all(|(a, b)| (a - b).abs() < 1e-6));
        assert!(r.iter().zip(&r0).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn mono_safe_haas_widens_a_mono_source_and_vanishes_in_mono() {
        let mut w = make(&[
            ("mode", 1.0),
            ("width", 1.0),
            ("haas", 0.8),
            ("side_hp", 20.0),
        ]);
        let (src, _) = noise(9_600);
        let (mut l, mut r) = (src.clone(), src.clone());
        w.process(&mut l, &mut r);
        let diff: f32 = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum();
        assert!(diff > 100.0, "{diff}");
        // The mono sum is the input, untouched.
        for i in 0..src.len() {
            assert!((0.5 * (l[i] + r[i]) - src[i]).abs() < 1e-5);
        }
    }

    #[test]
    fn bass_mono_folds_low_side() {
        let n = 24_000;
        let sine: Vec<f32> = (0..n)
            .map(|i| 0.5 * (studio_dsp::TAU * 50.0 * i as f32 / SR).sin())
            .collect();
        let neg: Vec<f32> = sine.iter().map(|x| -x).collect();
        let mut w = make(&[("width", 1.0), ("bass_mono", 200.0)]);
        let (mut l, mut r) = (sine.clone(), neg);
        w.process(&mut l, &mut r);
        let pk = l[12_000..].iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(pk < 0.05, "{pk}");
    }

    #[test]
    fn correlation_guard_keeps_the_image_in_phase() {
        let (l0, r0) = noise(48_000);
        let run = |safe: f32| {
            let mut w = make(&[("width", 2.0), ("side_hp", 20.0), ("safe", safe)]);
            let (mut l, mut r) = (l0.clone(), r0.clone());
            w.process(&mut l, &mut r);
            corr(&l[24_000..], &r[24_000..])
        };
        let unguarded = run(0.0);
        let guarded = run(1.0);
        assert!(unguarded < -0.4, "{unguarded}");
        assert!(guarded > -0.15, "{guarded}");
    }

    #[test]
    fn reset_clears_the_haas_tail() {
        let mut w = make(&[("mode", 2.0), ("haas", 1.0), ("delay", 30.0)]);
        let (mut l, mut r) = noise(4_800);
        w.process(&mut l, &mut r);
        w.reset();
        let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
        w.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.abs() < 1e-9));
    }
}
