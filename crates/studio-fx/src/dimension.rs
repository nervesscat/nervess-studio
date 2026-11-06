//! Spatial chorus in the manner of the Roland SDD-320 Dimension D: two bucket-brigade lines
//! swept in anti-phase by one slow triangle LFO, each fed to its own side and subtracted from
//! the other. The four mode buttons go from a barely-there widening to a clearly moving image,
//! but the pitch hardly wavers and, with full cross-feed, the mono sum is the dry signal: the
//! chorus lives only in the stereo difference. That is why it sits on vocals, bass and whole
//! mixes where a normal chorus would wobble.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{Bbd, Lfo, LfoShape, OnePole, Smoother};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.dimension",
    name: "Dimension",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Dimension D-style spatial chorus: modes 1-4 from subtle width to deep motion, \
                  barely any pitch wobble, mono-compatible. Vocals, bass, keys, whole mixes.",
    params: &[
        ParamInfo::choice("mode", "Mode", &["1", "2", "3", "4"], 1),
        ParamInfo::choice("input", "Input", &["Mono", "Stereo"], 0),
        ParamInfo::new("width", "Cross-feed", 0.0, 1.0, 1.0, Unit::Normal),
        ParamInfo::new("tone", "Tone", 3_000.0, 16_000.0, 10_000.0, Unit::Hz).group("BBD"),
        ParamInfo::new("low_cut", "Low Cut", 20.0, 500.0, 120.0, Unit::Hz).group("BBD"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.5, Unit::Normal),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Mode 1 Air",
        tags: &["subtle", "width", "mix", "classic"],
        params: &[("mode", 0.0)],
    },
    Preset {
        name: "Mode 2 Classic",
        tags: &["classic", "keys", "synth"],
        params: &[("mode", 1.0)],
    },
    Preset {
        name: "Mode 3 Wide",
        tags: &["wide", "pad", "guitar"],
        params: &[("mode", 2.0), ("mix", 0.55)],
    },
    Preset {
        name: "Mode 4 Motion",
        tags: &["deep", "motion", "pad"],
        params: &[("mode", 3.0), ("mix", 0.6)],
    },
    Preset {
        name: "Vocal Spread",
        tags: &["vocal", "subtle", "width"],
        params: &[
            ("mode", 1.0),
            ("low_cut", 250.0),
            ("tone", 12_000.0),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Bass Dimension",
        tags: &["bass", "mono-safe", "subtle"],
        params: &[("mode", 0.0), ("low_cut", 300.0), ("mix", 0.45)],
    },
    Preset {
        name: "Mix Bus Width",
        tags: &["mix", "master", "stereo", "subtle"],
        params: &[
            ("mode", 0.0),
            ("input", 1.0),
            ("low_cut", 200.0),
            ("tone", 14_000.0),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Dark Electric Piano",
        tags: &["rhodes", "keys", "warm", "70s"],
        params: &[
            ("mode", 2.0),
            ("tone", 6_000.0),
            ("width", 0.8),
            ("mix", 0.55),
        ],
    },
];

/// Each mode button: (LFO Hz, sweep ±ms, wet gain). The centre delay is fixed.
const MODES: [(f32, f32, f32); 4] = [
    (0.25, 0.22, 0.75),
    (0.25, 0.40, 0.85),
    (0.25, 0.60, 0.95),
    (0.50, 0.60, 1.0),
];
const CENTRE_MS: f32 = 3.2;
const MAX_DELAY_MS: f32 = 6.0;

pub struct Dimension {
    sr: f32,
    mode: usize,
    stereo_in: bool,
    width: f32,
    mix: f32,
    lfo: Lfo,
    sweep: Smoother,
    gain: Smoother,
    a: Bbd,
    b: Bbd,
    hp: [OnePole; 2],
}

impl Dimension {
    pub fn new(sample_rate: f32) -> Self {
        let mut d = Self {
            sr: sample_rate,
            mode: 1,
            stereo_in: false,
            width: 1.0,
            mix: 0.5,
            lfo: Lfo::new(LfoShape::Triangle),
            sweep: Smoother::new(MODES[1].1, 50.0, sample_rate),
            gain: Smoother::new(MODES[1].2, 50.0, sample_rate),
            a: Bbd::new(MAX_DELAY_MS, sample_rate),
            b: Bbd::new(MAX_DELAY_MS, sample_rate),
            hp: [
                OnePole::new(120.0, sample_rate),
                OnePole::new(120.0, sample_rate),
            ],
        };
        d.set_tone(10_000.0);
        d.update_mode();
        d.sweep.snap();
        d.gain.snap();
        d
    }

    fn set_tone(&mut self, hz: f32) {
        self.a.set_bandwidth(hz);
        self.b.set_bandwidth(hz);
    }

    fn update_mode(&mut self) {
        let (rate, sweep, gain) = MODES[self.mode];
        self.lfo.set_rate(rate, self.sr);
        self.sweep.target = sweep;
        self.gain.target = gain;
    }
}

impl Effect for Dimension {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "mode" => {
                self.mode = value.round().clamp(0.0, 3.0) as usize;
                self.update_mode();
            }
            "input" => self.stereo_in = value >= 0.5,
            "width" => self.width = value.clamp(0.0, 1.0),
            "tone" => self.set_tone(value.clamp(3_000.0, 16_000.0)),
            "low_cut" => {
                let hz = value.clamp(20.0, 500.0);
                for f in &mut self.hp {
                    f.set(hz, self.sr);
                }
            }
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let ms = self.sr * 0.001;
        let cross = self.width;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let sweep = self.sweep.next();
            let g = self.gain.next() * self.mix;
            let m = self.lfo.next() * sweep;
            let (fa, fb) = if self.stereo_in {
                (*l, *r)
            } else {
                let x = 0.5 * (*l + *r);
                (x, x)
            };
            let fa = self.hp[0].highpass(fa);
            let fb = self.hp[1].highpass(fb);
            let wa = self.a.process(fa, (CENTRE_MS + m) * ms);
            let wb = self.b.process(fb, (CENTRE_MS - m) * ms);
            // Each line goes to its own side and, inverted, to the other: the sum cancels.
            *l += g * (wa - cross * wb);
            *r += g * (wb - cross * wa);
        }
    }

    fn reset(&mut self) {
        self.a.clear();
        self.b.clear();
        for f in &mut self.hp {
            f.reset();
        }
        self.lfo.set_phase(0.0);
        self.sweep.snap();
        self.gain.snap();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(n: usize, hz: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 * hz * studio_dsp::TAU / SR).sin() * 0.8)
            .collect()
    }

    #[test]
    fn presets_in_range_every_mode_widens_and_tail_dies() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
        for mode in 0..4 {
            let mut d = Dimension::new(SR);
            d.set_param("mode", mode as f32);
            let mut l = sine(24_000, 330.0);
            let mut r = l.clone();
            d.process(&mut l, &mut r);
            let side: f32 = l.iter().zip(&r).map(|(a, b)| (a - b).powi(2)).sum::<f32>() / 24e3;
            assert!(side > 1e-3, "mode {mode} adds no width: {side}");
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 2.0));
            let mut l = vec![0.0; 4_800];
            let mut r = vec![0.0; 4_800];
            d.process(&mut l, &mut r);
            let tail = l[2_400..]
                .iter()
                .chain(&r[2_400..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-4, "mode {mode} tail {tail}");
        }
    }

    #[test]
    fn full_cross_feed_sums_to_the_dry_signal_in_mono() {
        let mut d = Dimension::new(SR);
        d.set_param("mode", 3.0);
        d.set_param("mix", 1.0);
        let dry = sine(9_600, 220.0);
        let (mut l, mut r) = (dry.clone(), dry.clone());
        d.process(&mut l, &mut r);
        let err = (0..dry.len())
            .map(|i| (0.5 * (l[i] + r[i]) - dry[i]).abs())
            .fold(0f32, f32::max);
        assert!(err < 1e-4, "mono sum strays {err}");
        // With no cross-feed the chorus shows up in the sum.
        let mut d = Dimension::new(SR);
        d.set_param("width", 0.0);
        let (mut l, mut r) = (dry.clone(), dry.clone());
        d.process(&mut l, &mut r);
        let err = (0..dry.len())
            .map(|i| (0.5 * (l[i] + r[i]) - dry[i]).abs())
            .fold(0f32, f32::max);
        assert!(err > 0.05, "no wet in the sum: {err}");
    }

    #[test]
    fn mode_four_sweeps_faster_and_deeper_than_mode_one() {
        let mut d = Dimension::new(SR);
        d.set_param("mode", 0.0);
        assert_eq!(d.sweep.target, MODES[0].1);
        d.set_param("mode", 3.0);
        assert!(d.sweep.target > MODES[0].1);
        d.reset();
        let mut l = vec![0.0; 4_800];
        let mut r = vec![0.0; 4_800];
        d.process(&mut l, &mut r);
        assert!((d.lfo.phase() - 0.05).abs() < 1e-3, "{}", d.lfo.phase());
    }
}
