//! Performance filter: multimode state-variable filter with drive, a free or tempo-synced
//! LFO and an envelope follower on the cutoff. DJ sweeps, auto-wah, dubstep wobble. The drive
//! stage is oversampled; with the drive at 0 dB it is bypassed and adds no latency.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{Detect, EnvelopeFollower};
use studio_dsp::oversample::Oversampler;
use studio_dsp::saturate::tanh_fast;
use studio_dsp::{Svf, TAU};

const MODES: &[&str] = &["Low Pass", "High Pass", "Band Pass", "Notch", "Peak"];
const SLOPES: &[&str] = &["12 dB", "24 dB"];
const SHAPES: &[&str] = &["Sine", "Triangle", "Square", "Saw", "S&H"];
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
const OVERSAMPLING: &[&str] = &["1x", "2x", "4x"];
/// Longest oversampler latency (4x) plus room: the dry path's delay buffer.
const DRY_LEN: usize = 32;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.filter",
    name: "Filter",
    role: DeviceRole::Effect,
    category: "Filter",
    description: "Resonant multimode filter with drive, synced LFO and envelope follower: DJ sweeps, auto-wah and wobble.",
    params: &[
        ParamInfo::choice("mode", "Mode", MODES, 0).group("Filter"),
        ParamInfo::choice("slope", "Slope", SLOPES, 0).group("Filter"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 2000.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.3, Unit::Normal).group("Filter"),
        ParamInfo::new("drive", "Drive", 0.0, 24.0, 0.0, Unit::Db).group("Filter"),
        ParamInfo::choice("lfo_shape", "Shape", SHAPES, 0).group("LFO"),
        ParamInfo::new("lfo_rate", "Rate", 0.01, 20.0, 1.0, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("LFO"),
        ParamInfo::choice("lfo_div", "Division", DIVISIONS, 2).group("LFO"),
        ParamInfo::new("lfo_depth", "Depth (oct)", -4.0, 4.0, 0.0, Unit::Generic).group("LFO"),
        ParamInfo::new("lfo_phase", "Stereo Phase", 0.0, 180.0, 0.0, Unit::Generic).group("LFO"),
        ParamInfo::new("env_amount", "Amount (oct)", -4.0, 4.0, 0.0, Unit::Generic)
            .group("Envelope"),
        ParamInfo::new("env_attack", "Attack", 0.1, 500.0, 5.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("env_release", "Release", 5.0, 2000.0, 150.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("env_sens", "Sensitivity", -24.0, 24.0, 0.0, Unit::Db).group("Envelope"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
        ParamInfo::choice("oversampling", "Oversampling", OVERSAMPLING, 1).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "DJ Low Pass",
        tags: &["dj", "sweep", "low pass"],
        params: &[
            ("mode", 0.0),
            ("slope", 1.0),
            ("cutoff", 20_000.0),
            ("resonance", 0.35),
        ],
    },
    Preset {
        name: "DJ High Pass",
        tags: &["dj", "sweep", "high pass"],
        params: &[
            ("mode", 1.0),
            ("slope", 1.0),
            ("cutoff", 20.0),
            ("resonance", 0.35),
        ],
    },
    Preset {
        name: "Auto-Wah",
        tags: &["auto-wah", "funk", "guitar", "envelope"],
        params: &[
            ("mode", 2.0),
            ("cutoff", 400.0),
            ("resonance", 0.6),
            ("env_amount", 3.0),
            ("env_attack", 3.0),
            ("env_release", 120.0),
            ("env_sens", 6.0),
        ],
    },
    Preset {
        name: "Funk Envelope",
        tags: &["funk", "bass", "envelope", "auto-wah"],
        params: &[
            ("mode", 0.0),
            ("slope", 1.0),
            ("cutoff", 250.0),
            ("resonance", 0.55),
            ("env_amount", 3.5),
            ("env_attack", 1.0),
            ("env_release", 200.0),
            ("env_sens", 9.0),
            ("drive", 4.0),
        ],
    },
    Preset {
        name: "Dubstep Wobble",
        tags: &["dubstep", "wobble", "bass", "sync"],
        params: &[
            ("mode", 0.0),
            ("slope", 1.0),
            ("cutoff", 300.0),
            ("resonance", 0.6),
            ("drive", 9.0),
            ("lfo_shape", 0.0),
            ("lfo_sync", 1.0),
            ("lfo_div", 3.0),
            ("lfo_depth", 3.5),
        ],
    },
    Preset {
        name: "Slow Sweep",
        tags: &["sweep", "pad", "ambient", "subtle"],
        params: &[
            ("mode", 0.0),
            ("cutoff", 1200.0),
            ("resonance", 0.4),
            ("lfo_shape", 1.0),
            ("lfo_rate", 0.05),
            ("lfo_depth", 2.5),
            ("lfo_phase", 90.0),
        ],
    },
    Preset {
        name: "Telephone Band",
        tags: &["telephone", "band pass", "vocal", "lofi"],
        params: &[
            ("mode", 2.0),
            ("cutoff", 1500.0),
            ("resonance", 0.3),
            ("drive", 6.0),
        ],
    },
    Preset {
        name: "Gated Steps",
        tags: &["sync", "rhythmic", "sample and hold", "trance"],
        params: &[
            ("mode", 0.0),
            ("slope", 1.0),
            ("cutoff", 800.0),
            ("resonance", 0.5),
            ("lfo_shape", 4.0),
            ("lfo_sync", 1.0),
            ("lfo_div", 4.0),
            ("lfo_depth", 2.5),
        ],
    },
    Preset {
        name: "Phasey Notch",
        tags: &["notch", "sweep", "stereo", "subtle"],
        params: &[
            ("mode", 3.0),
            ("cutoff", 1000.0),
            ("resonance", 0.2),
            ("lfo_rate", 0.2),
            ("lfo_depth", 2.0),
            ("lfo_phase", 180.0),
        ],
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Low,
    High,
    Band,
    Notch,
    Peak,
}

struct Channel {
    a: Svf,
    b: Svf,
    /// Smoothed modulation, in octaves.
    oct: f32,
    /// The drive stage's oversampler.
    os: Oversampler,
    dry: [f32; DRY_LEN],
}

pub struct Filter {
    sr: f32,
    mode: Mode,
    steep: bool,
    cutoff: f32,
    resonance: f32,
    drive: f32,
    shape: usize,
    rate: f32,
    sync: bool,
    division: usize,
    depth: f32,
    stereo: f32,
    env_amount: f32,
    sens: f32,
    mix: f32,
    bpm: f32,
    follower: EnvelopeFollower,
    env_attack: f32,
    env_release: f32,
    ch: [Channel; 2],
    phase: f32,
    held: [f32; 2],
    rng: u32,
    countdown: usize,
    smooth: f32,
    /// Write position in the channels' dry buffers.
    pos: usize,
}

impl Filter {
    pub fn new(sample_rate: f32) -> Self {
        let channel = || Channel {
            a: Svf::default(),
            b: Svf::default(),
            oct: 0.0,
            os: Oversampler::new(2),
            dry: [0.0; DRY_LEN],
        };
        let mut f = Self {
            sr: sample_rate,
            mode: Mode::Low,
            steep: false,
            cutoff: 2000.0,
            resonance: 0.3,
            drive: 1.0,
            shape: 0,
            rate: 1.0,
            sync: false,
            division: 2,
            depth: 0.0,
            stereo: 0.0,
            env_amount: 0.0,
            sens: 1.0,
            mix: 1.0,
            bpm: 120.0,
            follower: EnvelopeFollower::new(5.0, 150.0, Detect::Peak, sample_rate),
            env_attack: 5.0,
            env_release: 150.0,
            ch: [channel(), channel()],
            phase: 0.0,
            held: [0.0; 2],
            rng: 0x1234_5678,
            countdown: 0,
            // ~3 ms glide on the cutoff modulation, applied once per sub-block.
            smooth: (-(SUB_BLOCK as f32) / (0.003 * sample_rate)).exp(),
            pos: 0,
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

    /// LFO value (-1..1) at `phase` (0..1).
    fn lfo_at(&self, phase: f32, held: f32) -> f32 {
        match self.shape {
            0 => (phase * TAU).sin(),
            1 => 1.0 - 4.0 * (phase - 0.5).abs(),
            2 => {
                if phase < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            3 => 2.0 * phase - 1.0,
            _ => held,
        }
    }

    /// Sets both channels' filters for the current modulation.
    fn retune(&mut self) {
        let (sr, res) = (self.sr, self.resonance);
        for c in &mut self.ch {
            let hz = self.cutoff * c.oct.exp2();
            if self.steep && matches!(self.mode, Mode::Low | Mode::High) {
                // Cascade: a plain first stage, the resonance on the second.
                c.a.set(hz, 0.0, sr);
                c.b.set(hz, res, sr);
            } else {
                c.a.set(hz, res, sr);
            }
        }
    }

    /// Advances the LFO and envelope by one sub-block and glides the cutoff.
    fn modulate(&mut self, env: f32) {
        let inc = self.lfo_hz() / self.sr * SUB_BLOCK as f32;
        let before = self.phase;
        self.phase = (self.phase + inc).fract();
        let offset = self.stereo / 360.0;
        // Sample and hold picks new values when each channel's phase wraps.
        for i in 0..2 {
            let p0 = (before + offset * i as f32).fract();
            let p1 = (self.phase + offset * i as f32).fract();
            if p1 < p0 || inc >= 1.0 {
                self.held[i] = self.rand();
            }
        }
        let env_oct = (env * self.sens).min(1.0) * self.env_amount;
        for i in 0..2 {
            let p = (self.phase + offset * i as f32).fract();
            let target = self.lfo_at(p, self.held[i]) * self.depth + env_oct;
            let c = &mut self.ch[i];
            c.oct = target + (c.oct - target) * self.smooth;
        }
        self.retune();
    }

    #[inline]
    fn run(&mut self, i: usize, x: f32) -> f32 {
        let (mode, steep, res) = (self.mode, self.steep, self.resonance);
        let c = &mut self.ch[i];
        let k = 2.0 - 1.98 * res;
        let o = c.a.process(x);
        match mode {
            Mode::Low if steep => c.b.process(o.low).low,
            Mode::High if steep => c.b.process(o.high).high,
            Mode::Low => o.low,
            Mode::High => o.high,
            // Normalised so the peak sits at unity whatever the resonance.
            Mode::Band => o.band * k,
            Mode::Notch => o.low + o.high,
            Mode::Peak => o.low - o.high,
        }
    }
}

/// Transparent below 1, then a soft shoulder that never exceeds 2: keeps screaming
/// resonance from running away.
#[inline]
fn safety(y: f32) -> f32 {
    let a = y.abs();
    if a <= 1.0 {
        y
    } else {
        y.signum() * (1.0 + tanh_fast(a - 1.0))
    }
}

impl Effect for Filter {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_oversampling_cap(&mut self, cap: Option<usize>) {
        let cap = cap.unwrap_or(4);
        for c in &mut self.ch {
            c.os.set_cap(cap);
        }
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let idx = |n: usize| (value.round().max(0.0) as usize).min(n - 1);
        match id {
            "mode" => {
                self.mode =
                    [Mode::Low, Mode::High, Mode::Band, Mode::Notch, Mode::Peak][idx(MODES.len())]
            }
            "slope" => self.steep = value >= 0.5,
            "cutoff" => self.cutoff = value.clamp(20.0, 20_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "drive" => self.drive = db_to_gain(value.clamp(0.0, 24.0)),
            "lfo_shape" => self.shape = idx(SHAPES.len()),
            "lfo_rate" => self.rate = value.clamp(0.01, 20.0),
            "lfo_sync" => self.sync = value >= 0.5,
            "lfo_div" => self.division = idx(DIVISIONS.len()),
            "lfo_depth" => self.depth = value.clamp(-4.0, 4.0),
            "lfo_phase" => self.stereo = value.clamp(0.0, 180.0),
            "env_amount" => self.env_amount = value.clamp(-4.0, 4.0),
            "env_attack" => self.env_attack = value.clamp(0.1, 500.0),
            "env_release" => self.env_release = value.clamp(5.0, 2000.0),
            "env_sens" => self.sens = db_to_gain(value.clamp(-24.0, 24.0)),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            "oversampling" => {
                let f = 1 << (value.round().clamp(0.0, 2.0) as usize);
                self.ch.iter_mut().for_each(|c| c.os.set_factor(f));
                return;
            }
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
            c.a.reset();
            c.b.reset();
            c.oct = 0.0;
            c.os.reset();
            c.dry = [0.0; DRY_LEN];
        }
        self.follower.reset();
        self.phase = 0.0;
        self.countdown = 0;
        self.retune();
    }

    fn latency(&self) -> usize {
        if self.drive > 1.001 {
            self.ch[0].os.latency()
        } else {
            0
        }
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

impl Filter {
    /// The block, with the envelope follower listening to `key` (a sidechain) when given,
    /// else to the input.
    fn run_block(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let g = self.drive;
        let driven = g > 1.001;
        let norm = 1.0 / g.sqrt();
        // Pull the input down as resonance rises so the peak does not explode.
        let pad = 1.0 - 0.5 * self.resonance;
        let mix = self.mix;
        let modulated = self.depth != 0.0 || self.env_amount != 0.0;
        let lat = self.latency();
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
            let (mut a, mut b) = (*l * pad, *r * pad);
            let (mut dl, mut dr) = (*l, *r);
            if driven {
                a = self.ch[0].os.process(a, |v| tanh_fast(v * g)) * norm;
                b = self.ch[1].os.process(b, |v| tanh_fast(v * g)) * norm;
                // The dry path waits for the oversampler.
                let (pos, back) = (self.pos, (self.pos + DRY_LEN - lat) % DRY_LEN);
                self.ch[0].dry[pos] = dl;
                self.ch[1].dry[pos] = dr;
                dl = self.ch[0].dry[back];
                dr = self.ch[1].dry[back];
                self.pos = (pos + 1) % DRY_LEN;
            }
            let ya = safety(self.run(0, a));
            let yb = safety(self.run(1, b));
            *l = dl + (ya - dl) * mix;
            *r = dr + (yb - dr) * mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Output/input energy ratio in dB for a sine, over the second half.
    fn gain_db(f: &mut Filter, freq: f32, amp: f32) -> f32 {
        let n = 19_200;
        let x: Vec<f32> = (0..n)
            .map(|i| amp * (TAU * freq * i as f32 / SR).sin())
            .collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        f.reset();
        f.process(&mut l, &mut r);
        assert!(l
            .iter()
            .chain(r.iter())
            .all(|v| v.is_finite() && v.abs() <= 2.0));
        let e = |v: &[f32]| v[n / 2..].iter().map(|s| s * s).sum::<f32>();
        10.0 * (e(&l) / e(&x)).log10()
    }

    #[test]
    fn modes_envelope_and_stability() {
        let mut f = Filter::new(SR);
        f.set_param("resonance", 0.0);
        f.set_param("cutoff", 500.0);
        assert!(gain_db(&mut f, 5000.0, 0.5) < -30.0);
        assert!(gain_db(&mut f, 100.0, 0.5) > -1.0);
        f.set_param("mode", 1.0);
        assert!(gain_db(&mut f, 50.0, 0.5) < -30.0);
        assert!(gain_db(&mut f, 5000.0, 0.5) > -1.0);

        // Envelope: a loud signal opens a low pass that a quiet one leaves shut.
        f.set_param("mode", 0.0);
        f.set_param("slope", 1.0);
        f.set_param("cutoff", 200.0);
        f.set_param("env_amount", 4.0);
        f.set_param("env_sens", 6.0);
        let quiet = gain_db(&mut f, 2000.0, 0.01);
        let loud = gain_db(&mut f, 2000.0, 0.8);
        assert!(loud > quiet + 15.0, "loud {loud} quiet {quiet}");

        // Screaming resonance, max drive, wobbling: finite and bounded (inside gain_db).
        f.set_param("resonance", 1.0);
        f.set_param("drive", 24.0);
        f.set_param("lfo_depth", 4.0);
        f.set_param("lfo_shape", 4.0);
        f.set_param("lfo_rate", 20.0);
        for mode in 0..5 {
            f.set_param("mode", mode as f32);
            gain_db(&mut f, 300.0, 1.0);
        }
    }

    #[test]
    fn drive_is_oversampled_and_dry_stays_aligned() {
        let mut f = Filter::new(SR);
        assert_eq!(f.latency(), 0, "undriven adds no latency");
        f.set_param("drive", 18.0);
        f.set_param("cutoff", 20_000.0);
        f.set_param("resonance", 0.0);
        assert_eq!(f.latency(), 16);
        // 9 kHz driven hard: 3rd harmonic 27 kHz folds to 21 kHz, 5th (45k) to 3 kHz.
        let x: Vec<f32> = (0..24_000)
            .map(|i| 0.8 * (TAU * 9000.0 * i as f32 / SR).sin())
            .collect();
        let bin = |v: &[f32], freq: f32| {
            let half = &v[v.len() / 2..];
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, s) in half.iter().enumerate() {
                let p = TAU * freq * i as f32 / SR;
                re += s * p.cos();
                im += s * p.sin();
            }
            2.0 * (re * re + im * im).sqrt() / half.len() as f32
        };
        let mut alias = Vec::new();
        for os in [0.0, 1.0] {
            f.set_param("oversampling", os);
            let (mut l, mut r) = (x.clone(), x.clone());
            f.reset();
            f.process(&mut l, &mut r);
            alias.push(bin(&l, 3000.0) + bin(&l, 21_000.0));
        }
        assert!(alias[1] < alias[0] * 0.2, "{alias:?}");

        // Fully dry while driven: the input, delayed by the reported latency.
        f.set_param("mix", 0.0);
        let lat = f.latency();
        let (mut l, mut r) = (x.clone(), x.clone());
        f.reset();
        f.process(&mut l, &mut r);
        assert!((lat..x.len()).all(|i| (l[i] - x[i - lat]).abs() < 1e-6));
    }

    #[test]
    fn a_sidechain_key_drives_the_envelope() {
        // A quiet 2 kHz tone under a shut low pass: a loud key opens it, silence keeps it shut.
        let n = 19_200;
        let x: Vec<f32> = (0..n)
            .map(|i| 0.05 * (TAU * 2000.0 * i as f32 / SR).sin())
            .collect();
        let energy = |key: f32| {
            let mut f = Filter::new(SR);
            assert!(f.accepts_sidechain());
            f.set_param("slope", 1.0);
            f.set_param("cutoff", 200.0);
            f.set_param("env_amount", 4.0);
            f.set_param("env_sens", 6.0);
            let k = vec![key; n];
            let (mut l, mut r) = (x.clone(), x.clone());
            f.process_sidechain(&mut l, &mut r, &k, &k);
            l[n / 2..].iter().map(|v| v * v).sum::<f32>()
        };
        assert!(energy(0.9) > 30.0 * energy(0.0));
    }

    #[test]
    fn presets_use_real_params_in_range() {
        assert!((6..=12).contains(&PRESETS.len()));
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!((info.min..=info.max).contains(v), "{} {id}", p.name);
            }
        }
    }
}
