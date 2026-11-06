//! Moog-style transistor ladder as an effect: four zero-delay-feedback one-pole stages with
//! the feedback loop solved per sample, a soft transistor-pair saturation at every stage and
//! a drive stage in front that pushes the whole ladder into growl. The four stage taps are
//! mixed Xpander-style into eight responses (24/18/12/6 dB low pass, 12/24 dB high pass, 12/24
//! dB band pass). Runs 2x oversampled inside, adds no latency. A free or tempo-synced LFO and
//! an envelope follower move the cutoff; resonance self-oscillates near the top.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{Detect, EnvelopeFollower};
use studio_dsp::saturate::tanh_fast;
use studio_dsp::TAU;

const MODES: &[&str] = &[
    "LP 24", "LP 18", "LP 12", "LP 6", "HP 12", "HP 24", "BP 12", "BP 24",
];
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

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.ladder",
    name: "Ladder Filter",
    role: DeviceRole::Effect,
    category: "Filter",
    description: "Moog-style 4-pole transistor ladder with drive, self-oscillating resonance, eight pole/tap responses, synced LFO and envelope follower.",
    params: &[
        ParamInfo::choice("mode", "Mode", MODES, 0).group("Filter"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 1500.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.3, Unit::Normal).group("Filter"),
        ParamInfo::new("drive", "Drive", 0.0, 36.0, 0.0, Unit::Db).group("Filter"),
        ParamInfo::new("bass", "Bass Comp", 0.0, 1.0, 0.5, Unit::Normal).group("Filter"),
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
        ParamInfo::new("output", "Output", -24.0, 12.0, 0.0, Unit::Db).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Classic Low Pass",
        tags: &["moog", "low pass", "warm", "subtle"],
        params: &[("mode", 0.0), ("cutoff", 2500.0), ("resonance", 0.3)],
    },
    Preset {
        name: "Acid Squelch",
        tags: &["acid", "303", "bass", "envelope", "resonant"],
        params: &[
            ("mode", 0.0),
            ("cutoff", 300.0),
            ("resonance", 0.85),
            ("drive", 12.0),
            ("env_amount", 3.5),
            ("env_attack", 1.0),
            ("env_release", 180.0),
            ("env_sens", 6.0),
        ],
    },
    Preset {
        name: "Fat Drive",
        tags: &["drive", "saturation", "bass", "growl"],
        params: &[
            ("mode", 0.0),
            ("cutoff", 900.0),
            ("resonance", 0.45),
            ("drive", 24.0),
            ("bass", 1.0),
            ("output", -6.0),
        ],
    },
    Preset {
        name: "Synced Wobble",
        tags: &["wobble", "dubstep", "sync", "bass"],
        params: &[
            ("mode", 0.0),
            ("cutoff", 250.0),
            ("resonance", 0.65),
            ("drive", 9.0),
            ("lfo_sync", 1.0),
            ("lfo_div", 3.0),
            ("lfo_depth", 3.5),
        ],
    },
    Preset {
        name: "Gentle 12 dB",
        tags: &["low pass", "12 dB", "pad", "subtle"],
        params: &[
            ("mode", 2.0),
            ("cutoff", 4000.0),
            ("resonance", 0.2),
            ("lfo_shape", 1.0),
            ("lfo_rate", 0.08),
            ("lfo_depth", 1.0),
            ("lfo_phase", 90.0),
        ],
    },
    Preset {
        name: "Ladder High Pass",
        tags: &["high pass", "thin", "sweep"],
        params: &[("mode", 5.0), ("cutoff", 400.0), ("resonance", 0.4)],
    },
    Preset {
        name: "Resonant Band",
        tags: &["band pass", "vocal", "resonant", "auto-wah"],
        params: &[
            ("mode", 6.0),
            ("cutoff", 700.0),
            ("resonance", 0.7),
            ("env_amount", 2.5),
            ("env_attack", 4.0),
            ("env_release", 120.0),
            ("env_sens", 9.0),
        ],
    },
    Preset {
        name: "Screaming S&H",
        tags: &["sample and hold", "sync", "resonant", "rhythmic"],
        params: &[
            ("mode", 0.0),
            ("cutoff", 800.0),
            ("resonance", 0.92),
            ("drive", 6.0),
            ("lfo_shape", 4.0),
            ("lfo_sync", 1.0),
            ("lfo_div", 4.0),
            ("lfo_depth", 2.5),
            ("output", -3.0),
        ],
    },
];

/// One channel's ladder: four stage states, the previous input for the 2x upsampler and the
/// smoothed cutoff modulation.
#[derive(Clone, Copy)]
struct Channel {
    s: [f32; 4],
    x_prev: f32,
    /// One stage's g / (1 + g) at the oversampled rate.
    big_g: f32,
    /// Smoothed modulation, in octaves.
    oct: f32,
}

impl Channel {
    const fn new() -> Self {
        Self {
            s: [0.0; 4],
            x_prev: 0.0,
            big_g: 0.0,
            oct: 0.0,
        }
    }

    /// One step at the oversampled rate: the five taps (feedback-summed input, then each stage).
    #[inline]
    fn tick(&mut self, x: f32, k: f32) -> [f32; 5] {
        let g = self.big_g;
        let h = 1.0 - g;
        let sum = h * (g * g * g * self.s[0] + g * g * self.s[1] + g * self.s[2] + self.s[3]);
        let g4 = g * g * g * g;
        let y4 = (g4 * x + sum) / (1.0 + k * g4);
        let u = x - k * y4;
        let mut taps = [u, 0.0, 0.0, 0.0, 0.0];
        let mut v_in = u;
        for (i, s) in self.s.iter_mut().enumerate() {
            let v = (soft_clip(v_in) - *s) * g;
            let y = v + *s;
            *s = y + v;
            taps[i + 1] = y;
            v_in = y;
        }
        taps
    }
}

/// Mixes the ladder taps into the selected response.
#[inline]
fn response(mode: usize, t: [f32; 5]) -> f32 {
    let [y0, y1, y2, y3, y4] = t;
    match mode {
        0 => y4,
        1 => y3,
        2 => y2,
        3 => y1,
        4 => y0 - 2.0 * y1 + y2,
        5 => y0 - 4.0 * y1 + 6.0 * y2 - 4.0 * y3 + y4,
        // Band passes normalised so their peak sits near unity.
        6 => 2.0 * (y1 - y2),
        _ => 4.0 * (y2 - 2.0 * y3 + y4),
    }
}

/// The transistor pairs' soft saturation (a Padé tanh, flat beyond ±3).
#[inline]
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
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

pub struct LadderFilter {
    sr: f32,
    mode: usize,
    cutoff: f32,
    resonance: f32,
    k: f32,
    drive: f32,
    bass: f32,
    shape: usize,
    rate: f32,
    sync: bool,
    division: usize,
    depth: f32,
    stereo: f32,
    env_amount: f32,
    sens: f32,
    mix: f32,
    output: f32,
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
}

const RNG_SEED: u32 = 0x2545_F491;
/// The ladder runs at this fraction of the input level, so 0 dB of drive stays nearly clean.
const HEADROOM: f32 = 0.5;

impl LadderFilter {
    pub fn new(sample_rate: f32) -> Self {
        let mut f = Self {
            sr: sample_rate,
            mode: 0,
            cutoff: 1500.0,
            resonance: 0.3,
            k: 0.0,
            drive: 1.0,
            bass: 0.5,
            shape: 0,
            rate: 1.0,
            sync: false,
            division: 2,
            depth: 0.0,
            stereo: 0.0,
            env_amount: 0.0,
            sens: 1.0,
            mix: 1.0,
            output: 1.0,
            bpm: 120.0,
            follower: EnvelopeFollower::new(5.0, 150.0, Detect::Peak, sample_rate),
            env_attack: 5.0,
            env_release: 150.0,
            ch: [Channel::new(); 2],
            phase: 0.0,
            held: [0.0; 2],
            rng: RNG_SEED,
            countdown: 0,
            // ~3 ms glide on the cutoff modulation, applied once per sub-block.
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

    /// Sets both channels' stage coefficients for the current cutoff and modulation.
    fn retune(&mut self) {
        let os = 2.0 * self.sr;
        let top = self.sr * 0.45;
        for c in &mut self.ch {
            let fc = (self.cutoff * c.oct.exp2()).clamp(10.0, top);
            let g = (std::f32::consts::PI * fc / os).tan();
            c.big_g = g / (1.0 + g);
        }
        self.k = 4.2 * self.resonance;
    }

    /// Advances the LFO and envelope by one sub-block and glides the cutoff.
    fn modulate(&mut self, env: f32) {
        let inc = self.lfo_hz() / self.sr * SUB_BLOCK as f32;
        let before = self.phase;
        self.phase = (self.phase + inc).fract();
        let offset = self.stereo / 360.0;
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

    /// One sample through one channel's ladder, 2x oversampled.
    #[inline]
    fn run(&mut self, i: usize, x: f32) -> f32 {
        let (k, mode) = (self.k, self.mode);
        let c = &mut self.ch[i];
        let a = response(mode, c.tick(0.5 * (c.x_prev + x), k));
        let b = response(mode, c.tick(x, k));
        c.x_prev = x;
        0.5 * (a + b)
    }
}

impl Effect for LadderFilter {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let idx = |n: usize| (value.round().max(0.0) as usize).min(n - 1);
        match id {
            "mode" => self.mode = idx(MODES.len()),
            "cutoff" => self.cutoff = value.clamp(20.0, 20_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "drive" => self.drive = db_to_gain(value.clamp(0.0, 36.0)),
            "bass" => self.bass = value.clamp(0.0, 1.0),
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
            "output" => self.output = db_to_gain(value.clamp(-24.0, 12.0)),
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
            c.s = [0.0; 4];
            c.x_prev = 0.0;
            c.oct = 0.0;
        }
        self.follower.reset();
        self.phase = 0.0;
        self.held = [0.0; 2];
        self.rng = RNG_SEED;
        self.countdown = 0;
        self.retune();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

impl LadderFilter {
    /// The block, with the envelope follower listening to `key` (a sidechain) when given,
    /// else to the input.
    fn run_block(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let g = self.drive;
        // Drive pushes the stages into saturation; the output comes back down part of the way,
        // so more drive is louder, but not by the full gain.
        let norm = 1.0 / g.sqrt() / HEADROOM;
        // Resonance thins the low end like the real ladder; Bass Comp gives it back.
        let makeup = 1.0 + self.bass * 0.25 * self.k;
        let lp = self.mode <= 3;
        let gain = norm * if lp { makeup } else { 1.0 } * self.output;
        let (mix, out) = (self.mix, self.output);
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
            let ya = safety(self.run(0, *l * g * HEADROOM) * gain);
            let yb = safety(self.run(1, *r * g * HEADROOM) * gain);
            let (dl, dr) = (*l * out, *r * out);
            *l = dl + (ya - dl) * mix;
            *r = dr + (yb - dr) * mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (TAU * freq * i as f32 / SR).sin())
            .collect()
    }

    /// Output/input energy ratio in dB for a sine, over the second half.
    fn gain_db(f: &mut LadderFilter, freq: f32, amp: f32) -> f32 {
        let n = 19_200;
        let x = sine(freq, amp, n);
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
    fn poles_set_the_slope() {
        let mut f = LadderFilter::new(SR);
        f.set_param("resonance", 0.0);
        f.set_param("cutoff", 500.0);
        // Two octaves above the cutoff: about 6 dB/oct per pole.
        let mut stop = Vec::new();
        for mode in 0..4 {
            f.set_param("mode", mode as f32);
            assert!(gain_db(&mut f, 60.0, 0.1) > -2.0, "mode {mode} passes lows");
            stop.push(gain_db(&mut f, 4000.0, 0.1));
        }
        assert!(stop[0] < -40.0, "{stop:?}");
        assert!(stop.windows(2).all(|w| w[0] < w[1] - 6.0), "{stop:?}");
        // High passes the other way round, band passes peak at the cutoff.
        for mode in [4.0, 5.0] {
            f.set_param("mode", mode);
            assert!(gain_db(&mut f, 50.0, 0.1) < -20.0);
            assert!(gain_db(&mut f, 8000.0, 0.1) > -2.0);
        }
        for mode in [6.0, 7.0] {
            f.set_param("mode", mode);
            let peak = gain_db(&mut f, 500.0, 0.1);
            assert!(peak > -4.0, "band {mode}: {peak}");
            assert!(gain_db(&mut f, 60.0, 0.1) < peak - 10.0);
            assert!(gain_db(&mut f, 8000.0, 0.1) < peak - 10.0);
        }
    }

    #[test]
    fn resonance_rings_and_drive_adds_harmonics() {
        let mut f = LadderFilter::new(SR);
        f.set_param("cutoff", 800.0);
        f.set_param("resonance", 1.0);
        let mut l = vec![0.0; 24_000];
        l[0] = 1.0;
        let mut r = l.clone();
        f.process(&mut l, &mut r);
        let late = l[19_200..].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(late > 0.05, "self-oscillates: {late}");
        assert!(l.iter().all(|v| v.is_finite() && v.abs() <= 2.0));

        // A clean 200 Hz sine picks up a 3rd harmonic when driven.
        let third = |drive: f32| {
            let mut f = LadderFilter::new(SR);
            f.set_param("cutoff", 20_000.0);
            f.set_param("resonance", 0.0);
            f.set_param("drive", drive);
            let x = sine(200.0, 0.5, 24_000);
            let (mut l, mut r) = (x.clone(), x);
            f.process(&mut l, &mut r);
            let half = &l[12_000..];
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, s) in half.iter().enumerate() {
                let p = TAU * 600.0 * i as f32 / SR;
                re += s * p.cos();
                im += s * p.sin();
            }
            2.0 * (re * re + im * im).sqrt() / half.len() as f32
        };
        let (clean, driven) = (third(0.0), third(24.0));
        assert!(driven > 4.0 * clean + 0.01, "clean {clean} driven {driven}");
    }

    #[test]
    fn lfo_and_envelope_move_the_cutoff() {
        let mut f = LadderFilter::new(SR);
        f.set_param("cutoff", 200.0);
        f.set_param("env_amount", 4.0);
        f.set_param("env_sens", 6.0);
        let quiet = gain_db(&mut f, 2000.0, 0.01);
        let loud = gain_db(&mut f, 2000.0, 0.8);
        assert!(loud > quiet + 15.0, "loud {loud} quiet {quiet}");

        // Synced: the position sets the LFO phase; extreme settings stay bounded.
        f.set_param("env_amount", 0.0);
        f.set_param("lfo_sync", 1.0);
        f.set_param("lfo_div", 2.0);
        f.set_param("lfo_depth", 4.0);
        f.set_position(2.25);
        assert!((f.phase - 0.25).abs() < 1e-6);
        f.set_param("resonance", 1.0);
        f.set_param("drive", 36.0);
        f.set_param("lfo_shape", 4.0);
        f.set_param("lfo_rate", 20.0);
        f.set_param("lfo_sync", 0.0);
        for mode in 0..8 {
            f.set_param("mode", mode as f32);
            gain_db(&mut f, 300.0, 1.0);
        }
    }

    #[test]
    fn dry_mix_is_the_input() {
        let mut f = LadderFilter::new(SR);
        f.set_param("mix", 0.0);
        f.set_param("drive", 18.0);
        let x = sine(1000.0, 0.5, 4800);
        let (mut l, mut r) = (x.clone(), x.clone());
        f.process(&mut l, &mut r);
        assert!(l.iter().zip(&x).all(|(a, b)| (a - b).abs() < 1e-6));
        assert_eq!(f.latency(), 0);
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
