//! 80s digital hall in the spirit of the Lexicon 224 / 480L and Yamaha REV7: predelay (free or
//! tempo-synced), early reflections, input diffusion and an 8-line modulated feedback delay
//! network with separate bass and treble decay. "Vintage" narrows the bandwidth and adds the
//! grain of early converters; freeze holds the tail forever.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{Allpass, DelayLine, Fdn, OnePole, Smoother, FDN_LINES};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.hall",
    name: "Hall",
    role: DeviceRole::Effect,
    category: "Reverb",
    description: "80s digital hall (Lexicon 224/480L, REV7 spirit): diffused, chorused tail \
                  with bass multiplier and treble damping, early reflections, synced predelay, \
                  vintage converter grain and freeze.",
    params: &[
        ParamInfo::new("predelay", "Predelay", 0.0, 500.0, 20.0, Unit::Ms).group("Time"),
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("Time"),
        ParamInfo::choice("division", "Division", DIVISIONS, 6).group("Time"),
        ParamInfo::new("size", "Size", 0.0, 1.0, 0.7, Unit::Normal).group("Tank"),
        ParamInfo::new("decay", "Decay", 0.3, 20.0, 2.5, Unit::Seconds).group("Tank"),
        ParamInfo::new("bass_mult", "Bass Mult", 0.5, 2.5, 1.2, Unit::Ratio).group("Tank"),
        ParamInfo::new("crossover", "Crossover", 100.0, 1_000.0, 300.0, Unit::Hz).group("Tank"),
        ParamInfo::new("damping", "Damping", 1_000.0, 20_000.0, 7_000.0, Unit::Hz).group("Tank"),
        ParamInfo::new("diffusion", "Diffusion", 0.0, 1.0, 0.8, Unit::Normal).group("Tank"),
        ParamInfo::new("early", "Early", 0.0, 1.0, 0.3, Unit::Normal),
        ParamInfo::new("spin", "Spin", 0.1, 5.0, 0.8, Unit::Hz).group("Mod"),
        ParamInfo::new("wander", "Wander", 0.0, 1.0, 0.4, Unit::Normal).group("Mod"),
        ParamInfo::new("vintage", "Vintage", 0.0, 1.0, 0.0, Unit::Normal),
        ParamInfo::new("width", "Width", 0.0, 1.0, 1.0, Unit::Normal),
        ParamInfo::new("freeze", "Freeze", 0.0, 1.0, 0.0, Unit::Toggle),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.3, Unit::Normal),
    ],
};

const DIVISIONS: &[&str] = &[
    "1/64", "1/32", "1/16T", "1/16", "1/16.", "1/8T", "1/8", "1/8.", "1/4T", "1/4",
];
/// Beats (quarter notes) per division.
const DIVISION_BEATS: [f32; 10] = [
    0.0625,
    0.125,
    1.0 / 6.0,
    0.25,
    0.375,
    1.0 / 3.0,
    0.5,
    0.75,
    2.0 / 3.0,
    1.0,
];

static PRESETS: &[Preset] = &[
    Preset {
        name: "Concert Hall",
        tags: &["hall", "classic", "orchestral", "natural"],
        params: &[
            ("predelay", 25.0),
            ("size", 0.85),
            ("decay", 2.8),
            ("bass_mult", 1.3),
            ("damping", 6_500.0),
            ("early", 0.35),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Vocal Hall",
        tags: &["hall", "vocal", "bright", "smooth"],
        params: &[
            ("predelay", 60.0),
            ("size", 0.65),
            ("decay", 2.0),
            ("bass_mult", 0.8),
            ("crossover", 400.0),
            ("damping", 9_000.0),
            ("early", 0.15),
            ("wander", 0.5),
            ("mix", 0.25),
        ],
    },
    Preset {
        name: "Snare Plate-ish Room",
        tags: &["drums", "snare", "room", "bright", "short"],
        params: &[
            ("predelay", 5.0),
            ("size", 0.3),
            ("decay", 1.1),
            ("bass_mult", 0.7),
            ("damping", 12_000.0),
            ("diffusion", 1.0),
            ("early", 0.5),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Gated-ish 80s Drum Hall",
        tags: &["drums", "80s", "gated", "punchy", "vintage"],
        params: &[
            ("predelay", 10.0),
            ("size", 0.45),
            ("decay", 0.6),
            ("bass_mult", 0.6),
            ("damping", 8_000.0),
            ("early", 0.9),
            ("vintage", 0.5),
            ("mix", 0.35),
        ],
    },
    Preset {
        name: "Huge Ambience",
        tags: &["ambient", "pad", "huge", "wide", "long"],
        params: &[
            ("predelay", 40.0),
            ("size", 1.0),
            ("decay", 9.0),
            ("bass_mult", 1.1),
            ("damping", 5_000.0),
            ("early", 0.1),
            ("spin", 0.5),
            ("wander", 0.8),
            ("mix", 0.45),
        ],
    },
    Preset {
        name: "Dark Cathedral",
        tags: &["dark", "cathedral", "long", "choir", "organ"],
        params: &[
            ("predelay", 70.0),
            ("size", 1.0),
            ("decay", 7.0),
            ("bass_mult", 1.8),
            ("crossover", 250.0),
            ("damping", 2_500.0),
            ("early", 0.2),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Synced Predelay",
        tags: &["rhythmic", "synced", "vocal", "tempo"],
        params: &[
            ("sync", 1.0),
            ("division", 6.0),
            ("size", 0.7),
            ("decay", 2.2),
            ("early", 0.2),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Lexi Vintage",
        tags: &["vintage", "80s", "lofi", "warm", "chorused"],
        params: &[
            ("predelay", 30.0),
            ("size", 0.75),
            ("decay", 3.5),
            ("damping", 5_500.0),
            ("spin", 1.4),
            ("wander", 0.7),
            ("vintage", 0.8),
            ("mix", 0.35),
        ],
    },
    Preset {
        name: "Infinite Freeze",
        tags: &["freeze", "drone", "ambient", "infinite"],
        params: &[
            ("size", 1.0),
            ("decay", 20.0),
            ("damping", 6_000.0),
            ("wander", 0.6),
            ("freeze", 1.0),
            ("mix", 0.5),
        ],
    },
];

/// Longest predelay, also the cap for synced times at slow tempos (seconds).
const MAX_PREDELAY: f32 = 1.0;
/// FDN line lengths at size 1 (ms), mutually prime-ish.
const LINE_MS: [f32; FDN_LINES] = [35.3, 41.9, 47.3, 53.9, 61.1, 68.7, 77.9, 87.1];
/// Input diffusers (ms), left and right slightly different.
const DIFF_MS: [[f32; 4]; 2] = [[4.77, 3.59, 12.73, 9.30], [4.97, 3.37, 13.21, 8.87]];
/// Early reflection taps (ms at size 1) and gains, per side.
const ER_MS: [[f32; 8]; 2] = [
    [4.3, 9.7, 15.1, 21.6, 28.9, 35.3, 44.2, 57.7],
    [5.9, 11.2, 17.8, 23.9, 31.3, 39.7, 48.1, 61.3],
];
const ER_GAIN: [f32; 8] = [0.84, -0.71, 0.62, -0.55, 0.46, -0.38, 0.30, -0.22];
/// Signs of each line in the left and right outputs (orthogonal patterns).
const OUT_L: [f32; FDN_LINES] = [1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0];
const OUT_R: [f32; FDN_LINES] = [1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0];
/// Largest modulation excursion at full wander (ms).
const WANDER_MS: f32 = 0.6;
/// Wet level: the FDN's eight lines summed.
const OUT_GAIN: f32 = 1.5;

fn size_scale(size: f32) -> f32 {
    0.25 + 0.95 * size
}

pub struct Hall {
    sr: f32,
    predelay_ms: f32,
    sync: bool,
    division: usize,
    bpm: f32,
    size: f32,
    decay: f32,
    bass_mult: f32,
    crossover: f32,
    damping: f32,
    diffusion: f32,
    early: f32,
    spin: f32,
    wander: f32,
    vintage: f32,
    width: f32,
    freeze: bool,
    mix: f32,

    pre: [DelayLine; 2],
    predelay: Smoother,
    input_gain: Smoother,
    bandwidth: [OnePole; 2],
    out_lp: [OnePole; 2],
    diffusers: [[Allpass; 4]; 2],
    er_taps: [[f32; 8]; 2],
    fdn: Fdn,
}

impl Hall {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate;
        let ms = |m: f32| m * 0.001 * sr;
        let max_line = (ms(LINE_MS[7] * size_scale(1.0) + WANDER_MS) + 8.0) as usize;
        let max_pre = ms(MAX_PREDELAY * 1_000.0 + ER_MS[1][7] * size_scale(1.0)) + 8.0;
        let mut h = Self {
            sr,
            predelay_ms: 20.0,
            sync: false,
            division: 6,
            bpm: 120.0,
            size: 0.7,
            decay: 2.5,
            bass_mult: 1.2,
            crossover: 300.0,
            damping: 7_000.0,
            diffusion: 0.8,
            early: 0.3,
            spin: 0.8,
            wander: 0.4,
            vintage: 0.0,
            width: 1.0,
            freeze: false,
            mix: 0.3,
            pre: std::array::from_fn(|_| DelayLine::new(max_pre as usize)),
            predelay: Smoother::new(ms(20.0), 80.0, sr),
            input_gain: Smoother::new(1.0, 10.0, sr),
            bandwidth: std::array::from_fn(|_| OnePole::new(18_000.0, sr)),
            out_lp: std::array::from_fn(|_| OnePole::new(18_000.0, sr)),
            diffusers: std::array::from_fn(|c| {
                std::array::from_fn(|i| Allpass::new(ms(DIFF_MS[c][i]) as usize + 1, 0.6))
            }),
            er_taps: [[0.0; 8]; 2],
            fdn: Fdn::new(max_line, sr),
        };
        h.update();
        h.reset();
        h
    }

    fn predelay_samples(&self) -> f32 {
        let ms = if self.sync {
            60_000.0 / self.bpm * DIVISION_BEATS[self.division]
        } else {
            self.predelay_ms
        };
        (ms.min(MAX_PREDELAY * 1_000.0) * 0.001 * self.sr).max(0.0)
    }

    /// Recomputes everything derived from the parameters (not per sample).
    fn update(&mut self) {
        let sr = self.sr;
        let scale = size_scale(self.size);
        self.predelay.target = self.predelay_samples();
        self.input_gain.target = if self.freeze { 0.0 } else { 1.0 };

        self.fdn
            .set_delays(std::array::from_fn(|i| LINE_MS[i] * scale * 0.001 * sr));
        self.fdn.set_modulation(
            self.spin,
            self.wander * WANDER_MS * 0.001 * sr * (0.5 + 0.5 * self.size),
        );
        self.fdn
            .set_decay(self.decay, self.bass_mult, self.crossover, self.damping);
        self.fdn.set_freeze(self.freeze);

        // Diffusers shrink a little with the room; gains follow Dattorro's 0.75 / 0.625.
        let dscale = 0.5 + 0.5 * self.size;
        for (c, chain) in self.diffusers.iter_mut().enumerate() {
            for (i, ap) in chain.iter_mut().enumerate() {
                ap.delay = (DIFF_MS[c][i] * dscale * 0.001 * sr).max(1.0);
                ap.gain = self.diffusion * if i < 2 { 0.75 } else { 0.625 };
            }
        }
        let er_scale = 0.3 + 0.7 * self.size;
        for (taps, ms) in self.er_taps.iter_mut().zip(ER_MS) {
            for (t, m) in taps.iter_mut().zip(ms) {
                *t = m * er_scale * 0.001 * sr;
            }
        }

        // Vintage: 18 kHz down to 7 kHz bandwidth in and out of the tank.
        let bw = 18_000.0 - 11_000.0 * self.vintage;
        for f in self.bandwidth.iter_mut().chain(self.out_lp.iter_mut()) {
            f.set(bw, sr);
        }
    }
}

impl Effect for Hall {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "predelay" => self.predelay_ms = value.clamp(0.0, 500.0),
            "sync" => self.sync = value >= 0.5,
            "division" => {
                self.division = value.round().clamp(0.0, (DIVISIONS.len() - 1) as f32) as usize
            }
            "size" => self.size = value.clamp(0.0, 1.0),
            "decay" => self.decay = value.clamp(0.3, 20.0),
            "bass_mult" => self.bass_mult = value.clamp(0.5, 2.5),
            "crossover" => self.crossover = value.clamp(100.0, 1_000.0),
            "damping" => self.damping = value.clamp(1_000.0, 20_000.0),
            "diffusion" => self.diffusion = value.clamp(0.0, 1.0),
            "early" => self.early = value.clamp(0.0, 1.0),
            "spin" => self.spin = value.clamp(0.1, 5.0),
            "wander" => self.wander = value.clamp(0.0, 1.0),
            "vintage" => self.vintage = value.clamp(0.0, 1.0),
            "width" => self.width = value.clamp(0.0, 1.0),
            "freeze" => self.freeze = value >= 0.5,
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
        self.predelay.target = self.predelay_samples();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let early = self.early * 0.5;
        let norm = OUT_GAIN / (FDN_LINES as f32).sqrt();
        // Converter grain: 16 bits at vintage 0 (off), down to 11 bits at 1.
        let quant = if self.vintage > 0.0 {
            let bits = 16.0 - 5.0 * self.vintage;
            Some(2f32.powf(bits - 1.0))
        } else {
            None
        };
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (dl, dr) = (*l, *r);
            let g = self.input_gain.next();
            let pd = self.predelay.next();
            let [pl, pr] = &mut self.pre;
            pl.write(self.bandwidth[0].lowpass(dl * g));
            pr.write(self.bandwidth[1].lowpass(dr * g));

            let a = pl.read(pd);
            let b = pr.read(pd);
            let mut er = [0.0f32; 2];
            for (k, gain) in ER_GAIN.iter().enumerate() {
                // Alternate sides so each channel hears both walls.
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

            let mut tl = 0.0;
            let mut tr = 0.0;
            for i in 0..FDN_LINES {
                tl += OUT_L[i] * y[i];
                tr += OUT_R[i] * y[i];
            }
            let mut wl = self.out_lp[0].lowpass(tl * norm + er[0] * early);
            let mut wr = self.out_lp[1].lowpass(tr * norm + er[1] * early);
            if let Some(q) = quant {
                wl = (wl * q).round() / q;
                wr = (wr * q).round() / q;
            }

            let mid = 0.5 * (wl + wr);
            let side = 0.5 * (wl - wr) * self.width;
            *l = dl * (1.0 - self.mix) + (mid + side) * self.mix;
            *r = dr * (1.0 - self.mix) + (mid - side) * self.mix;
        }
    }

    fn reset(&mut self) {
        for p in &mut self.pre {
            p.clear();
        }
        for f in self.bandwidth.iter_mut().chain(self.out_lp.iter_mut()) {
            f.reset();
        }
        for ap in self.diffusers.iter_mut().flatten() {
            ap.clear();
        }
        self.fdn.clear();
        self.predelay.snap();
        self.input_gain.snap();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn noise(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| ((i * 7919) % 200) as f32 / 100.0 - 1.0)
            .collect()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn presets_within_ranges() {
        assert!(PRESETS.len() >= 6);
        for p in PRESETS {
            assert!(!p.tags.is_empty());
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
    }

    #[test]
    fn stable_at_max_decay_and_size() {
        let mut h = Hall::new(SR);
        for (id, v) in [
            ("decay", 20.0),
            ("size", 1.0),
            ("bass_mult", 2.5),
            ("damping", 20_000.0),
            ("wander", 1.0),
            ("spin", 5.0),
            ("mix", 1.0),
        ] {
            h.set_param(id, v);
        }
        h.reset();
        let mut l = noise(24_000);
        let mut r = l.clone();
        h.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 2.0));
        let mut l = vec![0.0; 24_000];
        let mut r = vec![0.0; 24_000];
        h.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 2.0));
        // A 20 s tail is still ringing half a second later.
        assert!(rms(&l[19_200..]) > 0.01);
    }

    #[test]
    fn short_decay_dies_away_and_reset_clears() {
        let mut h = Hall::new(SR);
        h.set_param("decay", 0.3);
        h.set_param("predelay", 0.0);
        h.set_param("mix", 1.0);
        h.reset();
        let mut l = noise(4_800);
        let mut r = l.clone();
        h.process(&mut l, &mut r);
        assert!(peak(&l) > 0.05, "makes sound");
        let mut l = vec![0.0; 33_600];
        let mut r = vec![0.0; 33_600];
        h.process(&mut l, &mut r);
        // 0.3 s RT60: 0.7 s after the burst it is far below -60 dB.
        let tail = peak(&l[28_800..]).max(peak(&r[28_800..]));
        assert!(tail < 1e-3, "tail {tail}");

        let mut l = noise(4_800);
        let mut r = l.clone();
        h.process(&mut l, &mut r);
        h.reset();
        let mut l = vec![0.0; 4_800];
        let mut r = vec![0.0; 4_800];
        h.process(&mut l, &mut r);
        assert_eq!(peak(&l).max(peak(&r)), 0.0);
    }

    #[test]
    fn freeze_sustains_and_mutes_input() {
        let mut h = Hall::new(SR);
        h.set_param("decay", 1.0);
        // Deep wander: the modulated reads must not wear the frozen tail down.
        h.set_param("wander", 1.0);
        h.set_param("mix", 1.0);
        h.reset();
        let mut l = noise(9_600);
        let mut r = l.clone();
        h.process(&mut l, &mut r);
        h.set_param("freeze", 1.0);
        // Keep feeding loud noise: frozen, the input no longer enters. Once the early
        // reflections and diffusers have emptied (0.2-0.3 s) the tank holds its level.
        let mut l = noise(14_400);
        let mut r = l.clone();
        h.process(&mut l, &mut r);
        let held = rms(&l[9_600..]);
        let mut l = noise(28_800);
        let mut r = l.clone();
        h.process(&mut l, &mut r);
        let later = rms(&l[24_000..]);
        // A 1 s decay would have dropped 36 dB in 0.6 s; frozen it holds within 1 dB.
        assert!(
            held > 0.01 && later > held * 0.89 && later < held * 1.12,
            "held {held} later {later}"
        );
        assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 2.0));
    }

    #[test]
    fn synced_predelay_follows_tempo() {
        let mut h = Hall::new(SR);
        h.set_param("sync", 1.0);
        h.set_param("division", 9.0); // 1/4
        h.set_tempo(120.0);
        assert_eq!(h.predelay_samples(), 24_000.0);
        h.set_tempo(240.0);
        assert_eq!(h.predelay_samples(), 12_000.0);
        // Slow tempos are capped at the line's length.
        h.set_tempo(20.0);
        assert_eq!(h.predelay_samples(), MAX_PREDELAY * SR);
    }
}
