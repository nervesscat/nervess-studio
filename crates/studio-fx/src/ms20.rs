//! MS-20-style filter effect: the screaming 12 dB high pass into the 12 dB low pass, each with
//! its own Peak that self-oscillates at the top, with the diode clipping in the resonance loop
//! that makes the MS-20 growl instead of whistle. Rev 1 clips hard like the Korg-35 diodes,
//! Rev 2 rounder like the later OTA filter. In the spirit of the MS-20's external signal
//! processor, an envelope follower on the input and an LFO move the low pass, the high pass or
//! both together.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{Detect, EnvelopeFollower};
use studio_dsp::onepole::Smoother;
use studio_dsp::saturate::tanh_fast;
use studio_dsp::TAU;

const MODELS: &[&str] = &["Rev 1 (Korg-35)", "Rev 2 (OTA)"];
const TARGETS: &[&str] = &["Low Pass", "High Pass", "Both"];
const SHAPES: &[&str] = &["Triangle", "Square", "Saw", "Sine", "S&H"];
const DIVISIONS: &[&str] = &[
    "1/1", "1/2", "1/4", "1/8", "1/16", "1/32", "1/2 T", "1/4 T", "1/8 T", "1/16 T", "1/4 D",
    "1/8 D",
];
/// Beats per LFO cycle for each division.
const DIVISION_BEATS: [f32; 12] = [
    4.0,
    2.0,
    1.0,
    0.5,
    0.25,
    0.125,
    4.0 / 3.0,
    2.0 / 3.0,
    1.0 / 3.0,
    1.0 / 6.0,
    1.5,
    0.75,
];
/// Cutoff modulation is recomputed every this many samples.
const SUB_BLOCK: usize = 16;
const RNG_SEED: u32 = 0x1B87_3593;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.ms20",
    name: "MS-20 Filter",
    role: DeviceRole::Effect,
    category: "Filter",
    description: "MS-20-style screaming 12 dB high pass into 12 dB low pass with diode-clipped self-oscillating peaks, Rev 1 or Rev 2, drive, LFO and envelope follower.",
    params: &[
        ParamInfo::choice("model", "Model", MODELS, 0).group("Filter"),
        ParamInfo::new("hp_cutoff", "HP Cutoff", 20.0, 20_000.0, 20.0, Unit::Hz).group("Filter"),
        ParamInfo::new("hp_peak", "HP Peak", 0.0, 1.0, 0.0, Unit::Normal).group("Filter"),
        ParamInfo::new("lp_cutoff", "LP Cutoff", 20.0, 20_000.0, 1500.0, Unit::Hz).group("Filter"),
        ParamInfo::new("lp_peak", "LP Peak", 0.0, 1.0, 0.4, Unit::Normal).group("Filter"),
        ParamInfo::new("drive", "Drive", 0.0, 24.0, 0.0, Unit::Db).group("Filter"),
        ParamInfo::choice("target", "Mod Target", TARGETS, 0).group("Modulation"),
        ParamInfo::choice("lfo_shape", "Shape", SHAPES, 0).group("LFO"),
        ParamInfo::new("lfo_rate", "Rate", 0.01, 20.0, 1.0, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("LFO"),
        ParamInfo::choice("lfo_div", "Division", DIVISIONS, 2).group("LFO"),
        ParamInfo::new("lfo_depth", "Depth (oct)", -4.0, 4.0, 0.0, Unit::Generic).group("LFO"),
        ParamInfo::new("env_amount", "Amount (oct)", -4.0, 4.0, 0.0, Unit::Generic)
            .group("Envelope"),
        ParamInfo::new("env_attack", "Attack", 0.1, 500.0, 5.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("env_release", "Release", 5.0, 2000.0, 150.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("env_sens", "Sensitivity", -24.0, 24.0, 0.0, Unit::Db).group("Envelope"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
        ParamInfo::new("output", "Output", -24.0, 12.0, 0.0, Unit::Db).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Screaming Lead",
        tags: &["scream", "resonant", "lead", "aggressive"],
        params: &[
            ("model", 0.0),
            ("lp_cutoff", 1800.0),
            ("lp_peak", 0.85),
            ("drive", 9.0),
            ("output", -4.0),
        ],
    },
    Preset {
        name: "Band Squeeze",
        tags: &["band pass", "nasal", "resonant", "mid-range"],
        params: &[
            ("hp_cutoff", 500.0),
            ("hp_peak", 0.6),
            ("lp_cutoff", 1500.0),
            ("lp_peak", 0.6),
        ],
    },
    Preset {
        name: "Signal Processor",
        tags: &["envelope", "auto-wah", "guitar", "esp"],
        params: &[
            ("lp_cutoff", 300.0),
            ("lp_peak", 0.7),
            ("env_amount", 3.5),
            ("env_attack", 2.0),
            ("env_release", 160.0),
            ("env_sens", 9.0),
        ],
    },
    Preset {
        name: "Gritty Drums",
        tags: &["drums", "drive", "rev 1", "dirty"],
        params: &[
            ("model", 0.0),
            ("hp_cutoff", 60.0),
            ("hp_peak", 0.3),
            ("lp_cutoff", 6000.0),
            ("lp_peak", 0.5),
            ("drive", 15.0),
            ("output", -6.0),
        ],
    },
    Preset {
        name: "Rev 2 Smooth Sweep",
        tags: &["sweep", "rev 2", "lfo", "smooth"],
        params: &[
            ("model", 1.0),
            ("lp_cutoff", 900.0),
            ("lp_peak", 0.55),
            ("lfo_shape", 0.0),
            ("lfo_rate", 0.15),
            ("lfo_depth", 2.5),
        ],
    },
    Preset {
        name: "Synced HP Rise",
        tags: &["high pass", "sync", "saw", "build-up"],
        params: &[
            ("target", 1.0),
            ("hp_cutoff", 150.0),
            ("hp_peak", 0.65),
            ("lp_cutoff", 20_000.0),
            ("lp_peak", 0.0),
            ("lfo_shape", 2.0),
            ("lfo_sync", 1.0),
            ("lfo_div", 0.0),
            ("lfo_depth", 3.0),
        ],
    },
    Preset {
        name: "Random Squelch",
        tags: &["sample and hold", "sync", "resonant", "rhythmic"],
        params: &[
            ("target", 2.0),
            ("hp_cutoff", 120.0),
            ("hp_peak", 0.4),
            ("lp_cutoff", 1200.0),
            ("lp_peak", 0.8),
            ("lfo_shape", 4.0),
            ("lfo_sync", 1.0),
            ("lfo_div", 4.0),
            ("lfo_depth", 2.0),
            ("output", -3.0),
        ],
    },
    Preset {
        name: "Whistling Peak",
        tags: &["self-oscillation", "drone", "resonant", "fx"],
        params: &[
            ("lp_cutoff", 700.0),
            ("lp_peak", 1.0),
            ("hp_cutoff", 200.0),
            ("hp_peak", 0.5),
            ("mix", 0.6),
            ("output", -9.0),
        ],
    },
];

/// One 12 dB section: a TPT state-variable core whose band-pass state goes through the diode
/// clipper before it is fed back, so the peak saturates instead of running away. At Peak 1 the
/// damping turns slightly negative and the section self-oscillates, held in level by the clip.
#[derive(Clone, Copy, Default)]
struct Section {
    ic1: f32,
    ic2: f32,
    g: f32,
    k: f32,
}

impl Section {
    fn set(&mut self, hz: f32, peak: f32, sr: f32) {
        let fc = hz.clamp(10.0, sr * 0.45);
        self.g = (std::f32::consts::PI * fc / sr).tan();
        self.k = 2.0 - 2.06 * peak;
    }

    /// (low, high) for one sample; `hard` picks the Rev 1 clipper.
    #[inline]
    fn run(&mut self, x: f32, hard: bool) -> (f32, f32) {
        let (g, k) = (self.g, self.k);
        let hp = (x - (g + k) * self.ic1 - self.ic2) / (1.0 + g * (g + k));
        let bp = clip(g * hp + self.ic1, hard);
        let lp = g * bp + self.ic2;
        self.ic1 = 2.0 * bp - self.ic1;
        self.ic2 = (2.0 * lp - self.ic2).clamp(-8.0, 8.0);
        (lp, hp)
    }

    fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }
}

/// The resonance loop's diodes: linear up to a knee, then a shoulder up to a ceiling. Rev 1
/// bends early and hard (knee 0.6, ceiling 1.0), Rev 2 later and rounder (knee 0.9, ceiling 1.8).
#[inline]
fn clip(x: f32, hard: bool) -> f32 {
    let (knee, room) = if hard { (0.6, 0.4) } else { (0.9, 0.9) };
    let a = x.abs();
    if a <= knee {
        x
    } else {
        x.signum() * (knee + room * tanh_fast((a - knee) / room))
    }
}

/// Transparent below 1, then a soft shoulder that never exceeds 2.
#[inline]
fn safety(y: f32) -> f32 {
    let a = y.abs();
    if a <= 1.0 {
        y
    } else {
        y.signum() * (1.0 + tanh_fast(a - 1.0))
    }
}

#[derive(Clone, Copy, Default)]
struct Channel {
    hp: Section,
    lp: Section,
    /// Smoothed modulation, in octaves.
    oct: f32,
}

pub struct Ms20 {
    sr: f32,
    hard: bool,
    hp_cutoff: f32,
    hp_peak: f32,
    lp_cutoff: f32,
    lp_peak: f32,
    drive: f32,
    target: usize,
    shape: usize,
    rate: f32,
    sync: bool,
    division: usize,
    depth: f32,
    env_amount: f32,
    sens: f32,
    env_attack: f32,
    env_release: f32,
    mix: f32,
    /// The output gain, glided so a moved or automated `output` does not zipper.
    output: Smoother,
    bpm: f32,
    follower: EnvelopeFollower,
    ch: [Channel; 2],
    phase: f32,
    held: f32,
    rng: u32,
    countdown: usize,
    smooth: f32,
}

impl Ms20 {
    pub fn new(sample_rate: f32) -> Self {
        let mut f = Self {
            sr: sample_rate,
            hard: true,
            hp_cutoff: 20.0,
            hp_peak: 0.0,
            lp_cutoff: 1500.0,
            lp_peak: 0.4,
            drive: 1.0,
            target: 0,
            shape: 0,
            rate: 1.0,
            sync: false,
            division: 2,
            depth: 0.0,
            env_amount: 0.0,
            sens: 1.0,
            env_attack: 5.0,
            env_release: 150.0,
            mix: 1.0,
            output: Smoother::new(1.0, 20.0, sample_rate),
            bpm: 120.0,
            follower: EnvelopeFollower::new(5.0, 150.0, Detect::Peak, sample_rate),
            ch: [Channel::default(); 2],
            phase: 0.0,
            held: 0.0,
            rng: RNG_SEED,
            countdown: 0,
            smooth: (-(SUB_BLOCK as f32) / (0.003 * sample_rate)).exp(),
        };
        f.retune();
        f
    }

    fn lfo_hz(&self) -> f32 {
        if self.sync {
            self.bpm / 60.0 / DIVISION_BEATS[self.division]
        } else {
            self.rate
        }
    }

    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / 8_388_608.0 - 1.0
    }

    fn lfo(&self) -> f32 {
        let p = self.phase;
        match self.shape {
            0 => 1.0 - 4.0 * (p - 0.5).abs(),
            1 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            2 => 2.0 * p - 1.0,
            3 => (p * TAU).sin(),
            _ => self.held,
        }
    }

    fn retune(&mut self) {
        let sr = self.sr;
        let (lp_mod, hp_mod) = (self.target != 1, self.target != 0);
        for c in &mut self.ch {
            let m = c.oct.exp2();
            let lp = self.lp_cutoff * if lp_mod { m } else { 1.0 };
            let hp = self.hp_cutoff * if hp_mod { m } else { 1.0 };
            c.lp.set(lp, self.lp_peak, sr);
            c.hp.set(hp, self.hp_peak, sr);
        }
    }

    fn modulate(&mut self, env: f32) {
        let inc = self.lfo_hz() / self.sr * SUB_BLOCK as f32;
        let next = self.phase + inc;
        if next >= 1.0 {
            self.held = self.rand();
        }
        self.phase = next.fract();
        let target = self.lfo() * self.depth + (env * self.sens).min(1.0) * self.env_amount;
        for c in &mut self.ch {
            c.oct = target + (c.oct - target) * self.smooth;
        }
        self.retune();
    }
}

impl Effect for Ms20 {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let idx = |n: usize| (value.round().max(0.0) as usize).min(n - 1);
        match id {
            "model" => self.hard = idx(MODELS.len()) == 0,
            "hp_cutoff" => self.hp_cutoff = value.clamp(20.0, 20_000.0),
            "hp_peak" => self.hp_peak = value.clamp(0.0, 1.0),
            "lp_cutoff" => self.lp_cutoff = value.clamp(20.0, 20_000.0),
            "lp_peak" => self.lp_peak = value.clamp(0.0, 1.0),
            "drive" => self.drive = db_to_gain(value.clamp(0.0, 24.0)),
            "target" => self.target = idx(TARGETS.len()),
            "lfo_shape" => self.shape = idx(SHAPES.len()),
            "lfo_rate" => self.rate = value.clamp(0.01, 20.0),
            "lfo_sync" => self.sync = value >= 0.5,
            "lfo_div" => self.division = idx(DIVISIONS.len()),
            "lfo_depth" => self.depth = value.clamp(-4.0, 4.0),
            "env_amount" => self.env_amount = value.clamp(-4.0, 4.0),
            "env_attack" => self.env_attack = value.clamp(0.1, 500.0),
            "env_release" => self.env_release = value.clamp(5.0, 2000.0),
            "env_sens" => self.sens = db_to_gain(value.clamp(-24.0, 24.0)),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            "output" => self.output.target = db_to_gain(value.clamp(-24.0, 12.0)),
            _ => return,
        }
        self.follower
            .set_times(self.env_attack, self.env_release, self.sr);
        if self.depth == 0.0 && self.env_amount == 0.0 {
            self.ch.iter_mut().for_each(|c| c.oct = 0.0);
        }
        self.retune();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
    }

    fn set_position(&mut self, beats: f64) {
        if self.sync {
            let cycles = beats / DIVISION_BEATS[self.division] as f64;
            self.phase = cycles.rem_euclid(1.0) as f32;
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.run_block(left, right, None);
    }

    /// With a sidechain, the envelope follower listens to the key instead of the input: a kick
    /// can open (or, with a negative amount, close) the filter on a pad.
    fn accepts_sidechain(&self) -> bool {
        true
    }

    fn process_sidechain(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key_left: &[f32],
        key_right: &[f32],
    ) {
        self.run_block(left, right, Some((key_left, key_right)));
    }

    fn reset(&mut self) {
        for c in &mut self.ch {
            c.hp.reset();
            c.lp.reset();
            c.oct = 0.0;
        }
        self.follower.reset();
        self.output.snap();
        self.phase = 0.0;
        self.held = 0.0;
        self.rng = RNG_SEED;
        self.countdown = 0;
        self.retune();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

impl Ms20 {
    /// The block, with the envelope follower listening to `key` (a sidechain) when given,
    /// else to the input.
    fn run_block(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let g = self.drive;
        let hard = self.hard;
        // Drive pushes into the clippers; the output comes back down part of the way.
        let inv_drive = 1.0 / g.sqrt();
        // Pull the input down as the peaks rise so the resonance has room.
        let pad = 1.0 - 0.35 * self.lp_peak.max(self.hp_peak);
        let mix = self.mix;
        let modulated = self.depth != 0.0 || self.env_amount != 0.0;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let detect = match key {
                Some((kl, kr)) => kl[i].abs().max(kr[i].abs()),
                None => l.abs().max(r.abs()),
            };
            let env = self.follower.process(detect);
            if modulated {
                if self.countdown == 0 {
                    self.countdown = SUB_BLOCK;
                    self.modulate(env);
                }
                self.countdown -= 1;
            }
            let out = self.output.next();
            let gain = out * inv_drive;
            let mut wet = [0.0f32; 2];
            for (i, x) in [*l, *r].into_iter().enumerate() {
                let c = &mut self.ch[i];
                let x = x * g * pad;
                let driven = if g > 1.001 { clip(x, hard) } else { x };
                let (_, high) = c.hp.run(driven, hard);
                let (low, _) = c.lp.run(high, hard);
                wet[i] = safety(low * gain);
            }
            let (dl, dr) = (*l * out, *r * out);
            *l = dl + (wet[0] - dl) * mix;
            *r = dr + (wet[1] - dr) * mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn render(f: &mut Ms20, freq: f32, amp: f32) -> (Vec<f32>, Vec<f32>) {
        let n = 19_200;
        let x: Vec<f32> = (0..n)
            .map(|i| amp * (TAU * freq * i as f32 / SR).sin())
            .collect();
        let mut l = x.clone();
        let mut r = x.clone();
        f.reset();
        f.process(&mut l, &mut r);
        let peak = l.iter().chain(&r).fold(0f32, |m, v| {
            assert!(v.is_finite());
            m.max(v.abs())
        });
        assert!(peak <= 2.001, "peak {peak}");
        (x, l)
    }

    fn gain_db(f: &mut Ms20, freq: f32, amp: f32) -> f32 {
        let (x, y) = render(f, freq, amp);
        let e = |v: &[f32]| v[v.len() / 2..].iter().map(|s| s * s).sum::<f32>();
        10.0 * (e(&y) / e(&x)).log10()
    }

    #[test]
    fn high_pass_into_low_pass() {
        let mut f = Ms20::new(SR);
        f.set_param("lp_peak", 0.0);
        f.set_param("lp_cutoff", 1000.0);
        assert!(gain_db(&mut f, 100.0, 0.1) > -2.0);
        assert!(gain_db(&mut f, 10_000.0, 0.1) < -30.0);
        f.set_param("lp_cutoff", 20_000.0);
        f.set_param("hp_cutoff", 1000.0);
        assert!(gain_db(&mut f, 60.0, 0.1) < -30.0);
        assert!(gain_db(&mut f, 8000.0, 0.1) > -2.0);
    }

    #[test]
    fn peak_screams_but_stays_bounded() {
        for model in [0.0, 1.0] {
            let mut f = Ms20::new(SR);
            f.set_param("model", model);
            f.set_param("lp_cutoff", 800.0);
            f.set_param("lp_peak", 1.0);
            let mut l = vec![0.0; 24_000];
            l[0] = 0.5;
            let mut r = l.clone();
            f.process(&mut l, &mut r);
            let late = l[19_200..].iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(late > 0.05, "model {model} self-oscillates: {late}");
            assert!(l.iter().all(|v| v.is_finite() && v.abs() <= 2.001));
            // Loud, driven, every peak up: still bounded (render checks).
            f.set_param("hp_peak", 1.0);
            f.set_param("drive", 24.0);
            f.set_param("output", 12.0);
            render(&mut f, 200.0, 1.0);
        }
        // The two revisions sound different when pushed.
        let mut a = Ms20::new(SR);
        let mut b = Ms20::new(SR);
        b.set_param("model", 1.0);
        for f in [&mut a, &mut b] {
            f.set_param("lp_peak", 0.9);
            f.set_param("drive", 12.0);
        }
        let (_, ya) = render(&mut a, 220.0, 0.8);
        let (_, yb) = render(&mut b, 220.0, 0.8);
        let diff: f32 = ya.iter().zip(&yb).map(|(p, q)| (p - q).abs()).sum();
        assert!(diff / ya.len() as f32 > 0.01);
    }

    #[test]
    fn envelope_and_lfo_move_the_targets() {
        let mut f = Ms20::new(SR);
        f.set_param("lp_peak", 0.0);
        f.set_param("lp_cutoff", 200.0);
        f.set_param("env_amount", 4.0);
        f.set_param("env_sens", 6.0);
        let quiet = gain_db(&mut f, 2000.0, 0.01);
        let loud = gain_db(&mut f, 2000.0, 0.8);
        assert!(loud > quiet + 15.0, "loud {loud} quiet {quiet}");
        // Aimed at the high pass, the envelope leaves the low pass shut.
        f.set_param("target", 1.0);
        assert!(gain_db(&mut f, 2000.0, 0.8) < loud - 15.0);

        f.set_param("lfo_sync", 1.0);
        f.set_param("lfo_div", 3.0);
        f.set_position(1.25);
        assert!((f.phase - 0.5).abs() < 1e-6);
    }

    #[test]
    fn presets_use_real_params_in_range() {
        assert_eq!(PRESETS.len(), 8);
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!((info.min..=info.max).contains(v), "{} {id}", p.name);
            }
        }
    }
}
