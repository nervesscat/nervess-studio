//! 80s gated reverb, the big-drums sound of the early AMS and SSL rooms: a dense, bright room
//! (early reflections into a diffused 8-line FDN) cut off by a gate that listens to the dry
//! input. While the drum is above the threshold, and for the hold time after, the room sounds at
//! full size; then it is chopped off in the release time. The reverse shape is the "non-linear"
//! program instead: each hit starts a swell that grows over the hold time and then cuts.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{lin_to_db, time_coeff, Detect};
use studio_dsp::{Allpass, DelayLine, EnvelopeFollower, Fdn, OnePole, Smoother, FDN_LINES};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.gated_verb",
    name: "Gated Reverb",
    role: DeviceRole::Effect,
    category: "Reverb",
    description: "80s gated reverb for huge, abruptly cut drums: a dense room gated by the dry \
                  input with threshold, hold and release, or a reverse shape that swells and \
                  chops. Predelay, size, decay, tone, width.",
    params: &[
        ParamInfo::new("predelay", "Predelay", 0.0, 200.0, 8.0, Unit::Ms).group("Room"),
        ParamInfo::new("size", "Size", 0.0, 1.0, 0.6, Unit::Normal).group("Room"),
        ParamInfo::new("decay", "Decay", 0.5, 6.0, 2.5, Unit::Seconds).group("Room"),
        ParamInfo::new("tone", "Tone", 1_000.0, 16_000.0, 7_000.0, Unit::Hz).group("Room"),
        ParamInfo::new("early", "Early", 0.0, 1.0, 0.5, Unit::Normal).group("Room"),
        ParamInfo::new("threshold", "Threshold", -60.0, 0.0, -30.0, Unit::Db).group("Gate"),
        ParamInfo::new("hold", "Hold", 20.0, 1_000.0, 250.0, Unit::Ms).group("Gate"),
        ParamInfo::new("release", "Release", 2.0, 500.0, 30.0, Unit::Ms).group("Gate"),
        ParamInfo::choice("shape", "Shape", SHAPES, 0).group("Gate"),
        ParamInfo::new("width", "Width", 0.0, 1.0, 1.0, Unit::Normal),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.35, Unit::Normal),
    ],
};

const SHAPES: &[&str] = &["Gated", "Reverse"];

static PRESETS: &[Preset] = &[
    Preset {
        name: "Big 80s Drums",
        tags: &["drums", "80s", "gated", "toms", "big"],
        params: &[
            ("size", 0.75),
            ("decay", 3.0),
            ("threshold", -32.0),
            ("hold", 300.0),
            ("release", 25.0),
            ("mix", 0.45),
        ],
    },
    Preset {
        name: "Gated Snare",
        tags: &["snare", "80s", "gated", "drums"],
        params: &[
            ("size", 0.55),
            ("decay", 2.0),
            ("tone", 8_000.0),
            ("hold", 180.0),
            ("release", 15.0),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Tight Room Gate",
        tags: &["room", "tight", "drums", "subtle"],
        params: &[
            ("size", 0.3),
            ("decay", 1.2),
            ("hold", 90.0),
            ("release", 20.0),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Huge Tom Fill",
        tags: &["toms", "big", "80s", "arena"],
        params: &[
            ("predelay", 15.0),
            ("size", 1.0),
            ("decay", 4.5),
            ("tone", 5_500.0),
            ("hold", 450.0),
            ("release", 60.0),
            ("mix", 0.5),
        ],
    },
    Preset {
        name: "Reverse Snare",
        tags: &["reverse", "snare", "non-linear", "80s"],
        params: &[
            ("shape", 1.0),
            ("size", 0.7),
            ("decay", 3.0),
            ("hold", 300.0),
            ("release", 10.0),
            ("mix", 0.5),
        ],
    },
    Preset {
        name: "Reverse Swell Vocal",
        tags: &["reverse", "vocal", "swell", "fx"],
        params: &[
            ("shape", 1.0),
            ("predelay", 30.0),
            ("size", 0.9),
            ("decay", 4.0),
            ("tone", 6_000.0),
            ("threshold", -36.0),
            ("hold", 500.0),
            ("release", 40.0),
            ("mix", 0.35),
        ],
    },
    Preset {
        name: "Dark Gated Kick",
        tags: &["kick", "dark", "gated", "drums"],
        params: &[
            ("size", 0.5),
            ("decay", 2.0),
            ("tone", 2_500.0),
            ("hold", 120.0),
            ("release", 15.0),
            ("width", 0.6),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Machine Clap",
        tags: &["clap", "drum machine", "80s", "bright"],
        params: &[
            ("predelay", 4.0),
            ("size", 0.45),
            ("tone", 11_000.0),
            ("early", 0.8),
            ("hold", 150.0),
            ("release", 8.0),
            ("mix", 0.45),
        ],
    },
];

const MAX_PREDELAY_MS: f32 = 200.0;
/// FDN line lengths at size 1 (ms): shorter than a hall, a dense room.
const LINE_MS: [f32; FDN_LINES] = [17.3, 20.9, 23.7, 27.1, 30.7, 34.3, 38.9, 43.7];
const DIFF_MS: [[f32; 4]; 2] = [[3.77, 2.59, 8.73, 6.30], [3.97, 2.37, 9.21, 5.87]];
/// Early reflection taps (ms at size 1) and gains, per side: a dense cluster.
const ER_MS: [[f32; 8]; 2] = [
    [3.1, 6.7, 9.9, 13.6, 17.9, 22.3, 27.2, 33.7],
    [4.3, 7.9, 11.6, 15.1, 19.3, 24.1, 29.6, 35.9],
];
const ER_GAIN: [f32; 8] = [0.8, -0.72, 0.66, -0.6, 0.54, -0.48, 0.42, -0.36];
const OUT_L: [f32; FDN_LINES] = [1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0];
const OUT_R: [f32; FDN_LINES] = [1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0];
const OUT_GAIN: f32 = 1.5;
/// The gate closes this far below the threshold (so a decaying hit does not chatter).
const HYSTERESIS_DB: f32 = 4.0;
/// The reverse swell starts at this fraction of full level.
const REVERSE_FLOOR: f32 = 0.05;

fn size_scale(size: f32) -> f32 {
    0.35 + 0.65 * size
}

pub struct GatedVerb {
    sr: f32,
    predelay_ms: f32,
    size: f32,
    decay: f32,
    tone: f32,
    early: f32,
    threshold: f32,
    hold_ms: f32,
    release_ms: f32,
    reverse: bool,
    width: f32,
    mix: f32,

    pre: [DelayLine; 2],
    predelay: Smoother,
    diffusers: [[Allpass; 4]; 2],
    er_taps: [[f32; 8]; 2],
    fdn: Fdn,
    out_lp: [OnePole; 2],

    detector: EnvelopeFollower,
    /// Above the threshold now (cleared below threshold minus hysteresis).
    open: bool,
    /// Samples left in the hold (gated) or in the swell (reverse).
    held: usize,
    hold_samples: usize,
    gain: f32,
    att: f32,
    rel: f32,
}

impl GatedVerb {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate;
        let ms = |m: f32| m * 0.001 * sr;
        let max_line = (ms(LINE_MS[7]) + 16.0) as usize;
        let max_pre = (ms(MAX_PREDELAY_MS + ER_MS[1][7]) + 8.0) as usize;
        let mut g = Self {
            sr,
            predelay_ms: 8.0,
            size: 0.6,
            decay: 2.5,
            tone: 7_000.0,
            early: 0.5,
            threshold: -30.0,
            hold_ms: 250.0,
            release_ms: 30.0,
            reverse: false,
            width: 1.0,
            mix: 0.35,
            pre: std::array::from_fn(|_| DelayLine::new(max_pre)),
            predelay: Smoother::new(ms(8.0), 60.0, sr),
            diffusers: std::array::from_fn(|c| {
                std::array::from_fn(|i| Allpass::new(ms(DIFF_MS[c][i]) as usize + 1, 0.7))
            }),
            er_taps: [[0.0; 8]; 2],
            fdn: Fdn::new(max_line, sr),
            out_lp: std::array::from_fn(|_| OnePole::new(7_000.0, sr)),
            detector: EnvelopeFollower::new(0.1, 10.0, Detect::Peak, sr),
            open: false,
            held: 0,
            hold_samples: 0,
            gain: 0.0,
            att: time_coeff(1.0, sr),
            rel: time_coeff(30.0, sr),
        };
        g.update();
        g.reset();
        g
    }

    fn update(&mut self) {
        let sr = self.sr;
        let scale = size_scale(self.size);
        self.predelay.target = self.predelay_ms.min(MAX_PREDELAY_MS) * 0.001 * sr;
        self.fdn
            .set_delays(std::array::from_fn(|i| LINE_MS[i] * scale * 0.001 * sr));
        self.fdn.set_modulation(0.7, 0.1 * 0.001 * sr);
        self.fdn.set_decay(self.decay, 1.0, 250.0, self.tone);
        let dscale = 0.5 + 0.5 * self.size;
        for (c, chain) in self.diffusers.iter_mut().enumerate() {
            for (i, ap) in chain.iter_mut().enumerate() {
                ap.delay = (DIFF_MS[c][i] * dscale * 0.001 * sr).max(1.0);
                ap.gain = if i < 2 { 0.75 } else { 0.625 };
            }
        }
        for (taps, ms) in self.er_taps.iter_mut().zip(ER_MS) {
            for (t, m) in taps.iter_mut().zip(ms) {
                *t = m * scale * 0.001 * sr;
            }
        }
        for f in &mut self.out_lp {
            f.set(self.tone, sr);
        }
        self.hold_samples = (self.hold_ms * 0.001 * sr) as usize;
        self.rel = time_coeff(self.release_ms, sr);
    }

    /// Advances the gate by one sample on the dry level and returns the gain for the room.
    #[inline]
    fn gate(&mut self, key: f32) -> f32 {
        let level = lin_to_db(self.detector.process(key));
        let close_at = self.threshold - HYSTERESIS_DB;
        if level > self.threshold {
            // Gated: the hold restarts while the signal is above. Reverse: a new hit starts a
            // new swell once the last one has finished.
            if !self.reverse || (!self.open && self.held == 0) {
                self.held = self.hold_samples;
            }
            self.open = true;
        } else if level < close_at {
            self.open = false;
        }
        let target = if self.held > 0 {
            let t = if self.reverse {
                let x = 1.0 - self.held as f32 / self.hold_samples.max(1) as f32;
                REVERSE_FLOOR + (1.0 - REVERSE_FLOOR) * x * x
            } else {
                1.0
            };
            if self.reverse || !self.open {
                self.held -= 1;
            }
            t
        } else {
            0.0
        };
        let a = if target > self.gain {
            self.att
        } else {
            self.rel
        };
        self.gain = target + (self.gain - target) * a;
        self.gain
    }
}

impl Effect for GatedVerb {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "predelay" => self.predelay_ms = value.clamp(0.0, MAX_PREDELAY_MS),
            "size" => self.size = value.clamp(0.0, 1.0),
            "decay" => self.decay = value.clamp(0.5, 6.0),
            "tone" => self.tone = value.clamp(1_000.0, 16_000.0),
            "early" => self.early = value.clamp(0.0, 1.0),
            "threshold" => self.threshold = value.clamp(-60.0, 0.0),
            "hold" => self.hold_ms = value.clamp(20.0, 1_000.0),
            "release" => self.release_ms = value.clamp(2.0, 500.0),
            "shape" => self.reverse = value.round() >= 1.0,
            "width" => self.width = value.clamp(0.0, 1.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let early = self.early * 0.6;
        let norm = OUT_GAIN / (FDN_LINES as f32).sqrt();
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (dl, dr) = (*l, *r);
            let gate = self.gate(dl.abs().max(dr.abs()));
            let pd = self.predelay.next();
            let [pl, pr] = &mut self.pre;
            pl.write(dl);
            pr.write(dr);
            let a = pl.read(pd);
            let b = pr.read(pd);
            let mut er = [0.0f32; 2];
            for (k, gain) in ER_GAIN.iter().enumerate() {
                let (sl, sr) = if k % 2 == 0 {
                    (&*pl, &*pr)
                } else {
                    (&*pr, &*pl)
                };
                er[0] += gain * sl.read(pd + self.er_taps[0][k]);
                er[1] += gain * sr.read(pd + self.er_taps[1][k]);
            }
            let [cl, cr] = &mut self.diffusers;
            let xa = cl.iter_mut().fold(a, |x, ap| ap.process(x)) * 0.5;
            let xb = cr.iter_mut().fold(b, |x, ap| ap.process(x)) * 0.5;
            let y = self.fdn.process([xa, -xa, xa, -xa, xb, -xb, xb, -xb]);
            let (mut tl, mut tr) = (0.0, 0.0);
            for i in 0..FDN_LINES {
                tl += OUT_L[i] * y[i];
                tr += OUT_R[i] * y[i];
            }
            let wl = self.out_lp[0].lowpass(tl * norm + er[0] * early) * gate;
            let wr = self.out_lp[1].lowpass(tr * norm + er[1] * early) * gate;
            let mid = 0.5 * (wl + wr);
            let side = 0.5 * (wl - wr) * self.width;
            *l = dl * (1.0 - self.mix) + (mid + side) * self.mix;
            *r = dr * (1.0 - self.mix) + (mid - side) * self.mix;
        }
    }

    fn reset(&mut self) {
        self.pre.iter_mut().for_each(DelayLine::clear);
        self.diffusers.iter_mut().flatten().for_each(Allpass::clear);
        self.fdn.clear();
        self.out_lp.iter_mut().for_each(OnePole::reset);
        self.predelay.snap();
        self.detector.reset();
        self.open = false;
        self.held = 0;
        self.gain = 0.0;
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

    /// A snare-ish hit: 30 ms of decaying noise at the start of `n` samples.
    fn hit(n: usize) -> Vec<f32> {
        let mut w = WhiteNoise::new(3);
        (0..n)
            .map(|i| {
                if i < 1_440 {
                    0.8 * w.next() * (-(i as f32) / 300.0).exp()
                } else {
                    0.0
                }
            })
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn wet(params: &[(&str, f32)], n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut g = GatedVerb::new(SR);
        for (id, v) in params {
            g.set_param(id, *v);
        }
        g.set_param("mix", 1.0);
        g.reset();
        let mut l = hit(n);
        let mut r = l.clone();
        g.process(&mut l, &mut r);
        (l, r)
    }

    #[test]
    fn presets_in_range_and_every_preset_is_finite() {
        assert!((6..=12).contains(&PRESETS.len()));
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
            let (l, r) = wet(p.params, 24_000);
            assert!(
                l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 2.0),
                "{}",
                p.name
            );
            assert!(rms(&l) > 1e-3, "{} is silent", p.name);
        }
    }

    #[test]
    fn gate_rings_through_the_hold_then_cuts() {
        // 4 s room, 200 ms hold, 10 ms release: loud in the hold, gone 100 ms after it.
        let (l, _) = wet(
            &[
                ("decay", 4.0),
                ("hold", 200.0),
                ("release", 10.0),
                ("predelay", 0.0),
            ],
            24_000,
        );
        let during = rms(&l[4_800..9_600]); // 100-200 ms
        let after = rms(&l[16_800..]); // from 350 ms on
        assert!(during > 0.01, "during {during}");
        assert!(after < during * 1e-3, "during {during} after {after}");
    }

    #[test]
    fn reverse_swells_before_it_cuts() {
        let (l, _) = wet(
            &[
                ("shape", 1.0),
                ("decay", 6.0),
                ("hold", 400.0),
                ("release", 10.0),
            ],
            24_000,
        );
        let early = rms(&l[2_400..4_800]); // 50-100 ms
        let late = rms(&l[14_400..19_200]); // 300-400 ms
        assert!(late > early * 1.5, "early {early} late {late}");
        assert!(rms(&l[22_000..]) < late * 1e-2);
    }

    #[test]
    fn quiet_input_below_threshold_keeps_the_gate_shut() {
        let mut g = GatedVerb::new(SR);
        g.set_param("threshold", -10.0);
        g.set_param("mix", 1.0);
        g.reset();
        // About -26 dB peak: never opens the gate.
        let mut l: Vec<f32> = hit(9_600).iter().map(|x| x * 0.06).collect();
        let mut r = l.clone();
        g.process(&mut l, &mut r);
        assert!(rms(&l) < 1e-4, "{}", rms(&l));
    }

    #[test]
    fn reset_clears_the_room() {
        let mut g = GatedVerb::new(SR);
        g.set_param("hold", 1_000.0);
        let mut l = hit(4_800);
        let mut r = l.clone();
        g.process(&mut l, &mut r);
        g.reset();
        let (mut l, mut r) = (vec![0.0; 2_400], vec![0.0; 2_400]);
        g.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0));
    }
}
