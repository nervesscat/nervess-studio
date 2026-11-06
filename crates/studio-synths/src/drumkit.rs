//! Early-80s PCM drum machine in the LM-1 / LinnDrum / TR-707 tradition, with the TR-909's
//! hybrid voicing as a second engine.
//!
//! The kit's "recordings" are synthesised once, off the audio thread, into a shared bank of
//! short buffers at the machines' low native rate (28 kHz). Playback reads them the way the
//! hardware's DAC did: a zero-order hold stepped by a per-voice clock (so tuning up also shortens
//! the hit), each stored word quantised to the kit's bit depth, linear or companded (the Linn's
//! μ-law-style DAC), through a VCA decay and the DAC's reconstruction filter. The 909 engine
//! swaps kick, snare, rim, clap and toms for analog-style voices with pitch envelopes and keeps
//! the hats and cymbals as samples, as the 909 did.

use std::sync::OnceLock;

use studio_device::{DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit};
use studio_dsp::{Svf, TAU};

/// Rate the sample bank is stored at (Hz).
const NATIVE: f32 = 28_000.0;
/// μ for the companded DAC.
const MU: f32 = 255.0;

/// Parts: each has one sample, and level/tune/decay params, in this order.
const PARTS: usize = 12;
const IDS: [&str; PARTS] = [
    "kick",
    "snare",
    "rim",
    "clap",
    "tom",
    "closed_hat",
    "open_hat",
    "crash",
    "ride",
    "cowbell",
    "tambourine",
    "conga",
];
const KICK: usize = 0;
const SNARE: usize = 1;
const RIM: usize = 2;
const CLAP: usize = 3;
const TOM: usize = 4;
const CLOSED_HAT: usize = 5;
const OPEN_HAT: usize = 6;

/// Internal balance of each part (the samples are normalised to full scale).
const PART_GAIN: [f32; PARTS] = [
    0.62, 0.6, 0.36, 0.55, 0.5, 0.4, 0.32, 0.3, 0.25, 0.25, 0.36, 0.36,
];
/// VCA decay of each part at decay 1.0: seconds to −60 dB (PCM engine; the samples also end).
const PCM_DECAY: [f32; PARTS] = [0.8, 0.6, 0.15, 0.6, 1.0, 0.25, 1.4, 2.5, 2.5, 0.6, 0.6, 0.6];

/// Pads (one voice each), as (part, semitone offset, pan -1..1).
const PADS: [(usize, f32, f32); 19] = [
    (KICK, 0.0, 0.0),
    (SNARE, 0.0, 0.0),
    (RIM, 0.0, -0.15),
    (CLAP, 0.0, 0.1),
    (TOM, -7.0, -0.45),
    (TOM, -4.0, -0.3),
    (TOM, -1.0, -0.15),
    (TOM, 2.0, 0.05),
    (TOM, 4.0, 0.2),
    (TOM, 7.0, 0.35),
    (CLOSED_HAT, 0.0, 0.3),
    (OPEN_HAT, 0.0, 0.3),
    (7, 0.0, -0.4),
    (7, 2.0, 0.45),
    (8, 0.0, 0.35),
    (9, 0.0, -0.25),
    (10, 0.0, 0.4),
    (11, 3.0, -0.3),
    (11, -3.0, -0.15),
];
const OPEN_HAT_PAD: usize = 11;

/// The pad a note plays: (pad, extra semitones, decay multiplier, velocity multiplier).
fn pad_for(note: u8) -> Option<(usize, f32, f32, f32)> {
    Some(match note {
        35 => (0, -2.0, 1.0, 1.0),
        36 => (0, 0.0, 1.0, 1.0),
        37 => (2, 0.0, 1.0, 1.0),
        38 => (1, 0.0, 1.0, 1.0),
        40 => (1, 1.0, 1.0, 1.0),
        39 => (3, 0.0, 1.0, 1.0),
        41 => (4, 0.0, 1.0, 1.0),
        43 => (5, 0.0, 1.0, 1.0),
        45 => (6, 0.0, 1.0, 1.0),
        47 => (7, 0.0, 1.0, 1.0),
        48 => (8, 0.0, 1.0, 1.0),
        50 => (9, 0.0, 1.0, 1.0),
        42 => (10, 0.0, 1.0, 1.0),
        44 => (10, -1.0, 0.45, 0.8),
        46 => (11, 0.0, 1.0, 1.0),
        49 => (12, 0.0, 1.0, 1.0),
        57 => (13, 0.0, 1.0, 1.0),
        51 => (14, 0.0, 1.0, 1.0),
        59 => (14, -1.0, 1.0, 0.9),
        56 => (15, 0.0, 1.0, 1.0),
        54 => (16, 0.0, 1.0, 1.0),
        62 => (17, 0.0, 0.3, 0.9),
        63 => (17, 0.0, 1.0, 1.0),
        64 => (18, 0.0, 1.0, 1.0),
        _ => return None,
    })
}

macro_rules! kit_params {
    ($($id:literal $name:literal),* ; $($extra:expr),* $(,)?) => {
        &[
            $(
                ParamInfo::new(concat!($id, "_level"), "Level", -48.0, 6.0, 0.0, Unit::Db)
                    .group($name),
                ParamInfo::new(concat!($id, "_tune"), "Tune", -12.0, 12.0, 0.0, Unit::Semitones)
                    .group($name),
                ParamInfo::new(concat!($id, "_decay"), "Decay", 0.1, 2.0, 1.0, Unit::Ratio)
                    .group($name),
            )*
            $($extra),*
        ]
    };
}

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.drumkit",
    name: "LM Kit",
    role: DeviceRole::Instrument,
    category: "Drums",
    description: "Early-80s PCM drum machine (LM-1/LinnDrum/707): short 8-bit sampled hits at \
                  28 kHz with per-part level/tune/decay, bit depth, mu-law companding and sample \
                  rate reduction; a 909 engine swaps in analog kick/snare/rim/clap/toms. Notes: \
                  kick 35/36, rim 37, snare 38/40, clap 39, toms 41/43/45/47/48/50, closed hat \
                  42, pedal hat 44, open hat 46 (choked by 42/44), crash 49/57, ride 51/59, \
                  tambourine 54, cowbell 56, congas 62 (mute)/63/64.",
    params: kit_params!(
        "kick" "Kick", "snare" "Snare", "rim" "Rim", "clap" "Clap", "tom" "Toms",
        "closed_hat" "Closed Hat", "open_hat" "Open Hat", "crash" "Crash", "ride" "Ride",
        "cowbell" "Cowbell", "tambourine" "Tambourine", "conga" "Conga";
        ParamInfo::choice("engine", "Engine", &["PCM", "909 Hybrid"], 0).group("Kit"),
        ParamInfo::new("bits", "Bit Depth", 4.0, 16.0, 8.0, Unit::Generic).group("PCM"),
        ParamInfo::choice("companding", "DAC", &["Linear", "Mu-law"], 1).group("PCM"),
        ParamInfo::new("rate", "Sample Rate", 5_000.0, 32_000.0, 28_000.0, Unit::Hz).group("PCM"),
        ParamInfo::new("accent", "Accent", 0.0, 1.0, 0.7, Unit::Normal).group("Kit"),
        ParamInfo::new("drive", "Drive", 0.0, 1.0, 0.0, Unit::Normal).group("Kit"),
        ParamInfo::new("gain", "Master", -48.0, 12.0, 0.0, Unit::Db).group("Kit"),
    ),
};

/// Per-sample multiplier that falls 60 dB in `seconds`.
fn decay_coef(seconds: f32, sr: f32) -> f32 {
    (-6.9 / (seconds.max(0.001) * sr)).exp()
}

#[inline]
fn noise(rng: &mut u32) -> f32 {
    let mut x = *rng;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *rng = x;
    (x as f32 / u32::MAX as f32) * 2.0 - 1.0
}

#[inline]
fn square(phase: f32) -> f32 {
    if phase.fract() < 0.5 {
        1.0
    } else {
        -1.0
    }
}

// ---------------------------------------------------------------------------------------------
// The sample bank: synthesised once per process, shared by every instance.

struct Bank {
    samples: [Vec<f32>; PARTS],
}

fn bank() -> &'static Bank {
    static BANK: OnceLock<Bank> = OnceLock::new();
    BANK.get_or_init(Bank::build)
}

/// Renders `seconds` at the native rate with `f(t)`, then normalises to full scale and fades
/// the last few milliseconds so a truncated tail does not click.
fn record(seconds: f32, mut f: impl FnMut(f32) -> f32) -> Vec<f32> {
    let n = (seconds * NATIVE) as usize;
    let mut v: Vec<f32> = (0..n).map(|i| f(i as f32 / NATIVE)).collect();
    let peak = v.iter().fold(0f32, |m, x| m.max(x.abs())).max(1e-9);
    let fade = ((0.02 * NATIVE) as usize).min(n);
    for (i, x) in v.iter_mut().enumerate() {
        *x /= peak;
        let left = n - i;
        if left < fade {
            *x *= left as f32 / fade as f32;
        }
    }
    v
}

/// A running sine oscillator for the bank's recordings.
struct Sine(f32);

impl Sine {
    fn next(&mut self, hz: f32) -> f32 {
        let p = self.0;
        self.0 = (p + hz / NATIVE).fract();
        (TAU * p).sin()
    }
}

/// Six detuned squares: the metallic source of hats and cymbals.
struct Metal([f32; 6], f32);

impl Metal {
    const HZ: [f32; 6] = [263.0, 400.0, 421.0, 474.0, 587.0, 845.0];

    fn next(&mut self) -> f32 {
        let mut s = 0.0;
        for (p, hz) in self.0.iter_mut().zip(Self::HZ) {
            *p = (*p + hz * self.1 / NATIVE).fract();
            s += square(*p);
        }
        s / 6.0
    }
}

fn svf(hz: f32, res: f32) -> Svf {
    let mut f = Svf::default();
    f.set(hz, res, NATIVE);
    f
}

impl Bank {
    fn build() -> Self {
        // Each recording gets its own noise sequence.
        let mut seed = 0x1234_5678u32;
        let mut source = move || {
            seed = seed.wrapping_mul(0x9e37_79b9).wrapping_add(0x7f4a_7c15);
            let mut state = seed | 1;
            move || noise(&mut state)
        };
        let e = |t: f32, tau: f32| (-t / tau).exp();

        let kick = {
            let (mut o, mut click_lp) = (Sine(0.0), svf(4_000.0, 0.0));
            let mut r = source();
            record(0.5, move |t| {
                let hz = 52.0 + 115.0 * e(t, 0.022);
                let body = (1.5 * o.next(hz)).tanh() / 1.5f32.tanh() * e(t, 0.13);
                let click = click_lp.process(r()).low * e(t, 0.0025);
                body + 0.6 * click
            })
        };
        let snare = {
            let (mut a, mut b) = (Sine(0.0), Sine(0.0));
            let (mut hp, mut lp) = (svf(1_800.0, 0.0), svf(9_500.0, 0.0));
            let mut r = source();
            record(0.42, move |t| {
                let bend = 1.0 + 0.15 * e(t, 0.01);
                let tone = (a.next(185.0 * bend) + 0.6 * b.next(330.0 * bend)) * e(t, 0.045);
                let n = lp.process(hp.process(r()).high).low;
                let wires = n * (0.75 * e(t, 0.035) + 0.35 * e(t, 0.11));
                0.7 * tone + 1.3 * wires
            })
        };
        let rim = {
            let (mut a, mut b, mut hp) = (Sine(0.0), Sine(0.0), svf(3_000.0, 0.0));
            let mut r = source();
            record(0.1, move |t| {
                a.next(1_650.0) * e(t, 0.008)
                    + 0.6 * b.next(520.0) * e(t, 0.013)
                    + 0.8 * hp.process(r()).high * e(t, 0.002)
            })
        };
        let clap = {
            let (mut bp, mut hp) = (svf(1_150.0, 0.5), svf(600.0, 0.0));
            let mut r = source();
            record(0.36, move |t| {
                let bursts = [0.0, 0.0095, 0.019, 0.0305];
                let mut env = 0f32;
                for b in bursts {
                    if t >= b {
                        env = env.max(e(t - b, 0.004));
                    }
                }
                if t >= 0.0305 {
                    env = env.max(0.8 * e(t - 0.0305, 0.075));
                }
                hp.process(bp.process(r()).band).high * env
            })
        };
        let tom = {
            let (mut a, mut b, mut lp) = (Sine(0.0), Sine(0.0), svf(2_500.0, 0.0));
            let mut r = source();
            record(0.7, move |t| {
                let hz = 110.0 * (1.0 + 0.35 * e(t, 0.06));
                a.next(hz) * e(t, 0.14)
                    + 0.3 * b.next(hz * 1.58) * e(t, 0.06)
                    + 0.4 * lp.process(r()).low * e(t, 0.004)
            })
        };
        let mut hat = |seconds: f32, tau: f32, bright: f32| {
            let mut m = Metal([0.0; 6], 1.0);
            let (mut hp, mut bp) = (svf(7_000.0, 0.0), svf(10_500.0, 0.3));
            let mut r = source();
            record(seconds, move |t| {
                let src = 0.5 * m.next() + 0.6 * r();
                let y = hp
                    .process(bp.process(src).band * bright + src * (1.0 - bright))
                    .high;
                y * (e(t, tau) * (1.0 - e(t, 0.0006)))
            })
        };
        let closed_hat = hat(0.13, 0.017, 0.6);
        let open_hat = hat(0.8, 0.17, 0.5);
        let crash = {
            let mut m = Metal([0.0; 6], 1.63);
            let (mut hp, mut lp) = (svf(3_800.0, 0.1), svf(11_000.0, 0.0));
            let mut r = source();
            record(1.5, move |t| {
                let src = 0.45 * m.next() + 0.7 * r();
                let y = lp.process(hp.process(src).high).low;
                y * (0.6 * e(t, 0.05) + 0.4 * e(t, 0.42)) * (1.0 - e(t, 0.001))
            })
        };
        let ride = {
            const P: [(f32, f32, f32); 9] = [
                (431.0, 0.25, 0.9),
                (1_033.0, 0.3, 0.8),
                (2_321.0, 0.5, 0.7),
                (3_170.0, 0.55, 0.65),
                (3_890.0, 0.5, 0.6),
                (4_632.0, 0.45, 0.55),
                (5_521.0, 0.4, 0.5),
                (6_377.0, 0.35, 0.45),
                (7_712.0, 0.3, 0.4),
            ];
            let mut osc: [Sine; 9] = std::array::from_fn(|i| Sine(i as f32 * 0.13));
            let mut hp = svf(6_000.0, 0.0);
            let mut r = source();
            record(1.4, move |t| {
                let mut s = 0.0;
                for (o, (hz, a, tau)) in osc.iter_mut().zip(P) {
                    s += o.next(hz) * a * e(t, tau);
                }
                let ping = hp.process(r()).high;
                s + ping * (0.25 * e(t, 0.2) + 0.6 * e(t, 0.004))
            })
        };
        let cowbell = {
            let (mut p1, mut p2, mut bp) = (0f32, 0f32, svf(850.0, 0.55));
            record(0.35, move |t| {
                p1 = (p1 + 540.0 / NATIVE).fract();
                p2 = (p2 + 800.0 / NATIVE).fract();
                let m = 0.5 * (square(p1) + square(p2));
                bp.process(m).band * (0.7 * e(t, 0.012) + 0.3 * e(t, 0.11))
            })
        };
        let tambourine = {
            let mut j: [Sine; 4] = std::array::from_fn(|i| Sine(i as f32 * 0.21));
            let mut hp = svf(6_000.0, 0.2);
            let mut r = source();
            record(0.36, move |t| {
                let mut jingle = 0.0;
                for (o, hz) in j.iter_mut().zip([6_500.0, 8_200.0, 9_700.0, 11_100.0]) {
                    jingle += o.next(hz);
                }
                let n = r();
                let src = hp.process(0.5 * n + 0.5 * jingle * n.abs()).high;
                let mut env = e(t, 0.05);
                if t >= 0.045 {
                    env = env.max(0.45 * e(t - 0.045, 0.07));
                }
                src * env * (1.0 - e(t, 0.0008))
            })
        };
        let conga = {
            let (mut a, mut bp) = (Sine(0.0), svf(2_000.0, 0.3));
            let mut r = source();
            record(0.36, move |t| {
                let hz = 330.0 * (1.0 + 0.08 * e(t, 0.01));
                a.next(hz) * e(t, 0.075) + 0.5 * bp.process(r()).band * e(t, 0.004)
            })
        };
        Self {
            samples: [
                kick, snare, rim, clap, tom, closed_hat, open_hat, crash, ride, cowbell,
                tambourine, conga,
            ],
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The DAC.

#[derive(Clone, Copy)]
struct Dac {
    levels: f32,
    companded: bool,
}

impl Dac {
    /// One stored word: `x` (−1..1) quantised to the bit depth, linear or μ-law companded.
    #[inline]
    fn word(&self, x: f32) -> f32 {
        if self.companded {
            let c = (MU * x.abs()).ln_1p() / MU.ln_1p();
            let q = (c * self.levels).round() / self.levels;
            x.signum() * (q * MU.ln_1p()).exp_m1() / MU
        } else {
            (x * self.levels).round() / self.levels
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Voices.

struct Voice {
    active: bool,
    part: usize,
    pcm: bool,
    sample: &'static [f32],
    pos: f64,
    step: f64,
    word_at: usize,
    word: f32,
    amp: f32,
    amp_k: f32,
    amp2: f32,
    amp2_k: f32,
    pitch: f32,
    pitch_k: f32,
    phase: [f32; 2],
    /// Pitch multiplier from tune and the pad.
    ratio: f32,
    accent: f32,
    gain: f32,
    t: u32,
    f1: Svf,
    f2: Svf,
    rng: u32,
}

impl Voice {
    fn new(seed: u32) -> Self {
        Self {
            active: false,
            part: 0,
            pcm: true,
            sample: &[],
            pos: 0.0,
            step: 0.0,
            word_at: usize::MAX,
            word: 0.0,
            amp: 0.0,
            amp_k: 0.0,
            amp2: 0.0,
            amp2_k: 0.0,
            pitch: 0.0,
            pitch_k: 0.0,
            phase: [0.0; 2],
            ratio: 1.0,
            accent: 0.0,
            gain: 0.0,
            t: 0,
            f1: Svf::default(),
            f2: Svf::default(),
            rng: seed,
        }
    }

    #[inline]
    fn sine(&mut self, i: usize, hz: f32, sr: f32) -> f32 {
        let p = self.phase[i];
        self.phase[i] = (p + hz / sr).fract();
        (TAU * p).sin()
    }

    /// One sample of a PCM voice, before gain.
    #[inline]
    fn pcm(&mut self, dac: Dac) -> f32 {
        let i = self.pos as usize;
        if i >= self.sample.len() || self.amp < 1e-4 {
            self.active = false;
            return 0.0;
        }
        if i != self.word_at {
            self.word_at = i;
            self.word = dac.word(self.sample[i]);
        }
        self.pos += self.step;
        let y = self.word * self.amp;
        self.amp *= self.amp_k;
        y
    }

    /// One sample of an analog (909-engine) voice, before gain.
    #[inline]
    fn analog(&mut self, sr: f32) -> f32 {
        let r = self.ratio;
        let out = match self.part {
            KICK => {
                let hz = 48.0 * r * (1.0 + (2.5 + 1.5 * self.accent) * self.pitch);
                let body = (1.8 * self.sine(0, hz, sr)).tanh() / 1.8f32.tanh();
                let click = noise(&mut self.rng) * self.amp2 * 0.5;
                body * self.amp + click
            }
            SNARE => {
                let bend = 1.0 + 0.25 * self.pitch;
                let body =
                    self.sine(0, 190.0 * r * bend, sr) + 0.6 * self.sine(1, 340.0 * r * bend, sr);
                let n = noise(&mut self.rng);
                let n = self.f2.process(self.f1.process(n).high).low;
                0.5 * body * self.amp + 0.9 * n * self.amp2
            }
            RIM => {
                let tone = self.sine(0, 1_700.0 * r, sr) + 0.5 * self.sine(1, 480.0 * r, sr);
                let snap = self.f1.process(noise(&mut self.rng)).high * self.amp2;
                0.6 * tone * self.amp + 0.5 * snap
            }
            CLAP => {
                let burst = (0.0105 * sr) as u32;
                if self.t > 0 && self.t < 3 * burst && self.t.is_multiple_of(burst) {
                    self.amp = 1.0;
                }
                let n = self.f1.process(noise(&mut self.rng)).band;
                let tail = if self.t >= 3 * burst { self.amp2 } else { 0.0 };
                if self.t < 3 * burst {
                    self.amp2 = 1.0;
                }
                2.0 * n * (self.amp + 0.7 * tail)
            }
            _ => {
                // Toms.
                let bend = 1.0 + 0.6 * self.pitch;
                let body = self.sine(0, 100.0 * r * bend, sr);
                let n = 0.15 * self.f1.process(noise(&mut self.rng)).low * self.amp2;
                0.9 * body * self.amp + n
            }
        };
        self.amp *= self.amp_k;
        self.amp2 *= self.amp2_k;
        self.pitch *= self.pitch_k;
        self.t = self.t.saturating_add(1);
        if self.t > (0.05 * sr) as u32 && self.amp < 1e-4 && self.amp2 < 1e-4 {
            self.active = false;
        }
        out
    }
}

fn is_analog_part(part: usize) -> bool {
    matches!(part, KICK | SNARE | RIM | CLAP | TOM)
}

pub struct DrumKit {
    sr: f32,
    bank: &'static Bank,
    voices: [Voice; 19],
    level: [f32; PARTS],
    tune: [f32; PARTS],
    decay: [f32; PARTS],
    hybrid: bool,
    dac: Dac,
    rate: f32,
    hold_phase: f32,
    held: (f32, f32),
    dac_filter: [Svf; 2],
    accent: f32,
    drive: f32,
    gain: f32,
}

/// Single hits peak around −10 dBFS (kick) at the default master level.
const MIX_HEADROOM: f32 = 0.56;
/// The output stage's soft ceiling: every pad hit at once at full velocity saturates towards
/// this (−3 dB) at the default master level instead of reaching full scale.
const CEILING: f32 = 0.7;

impl DrumKit {
    pub fn new(sample_rate: f32) -> Self {
        let mut s = Self {
            sr: sample_rate,
            bank: bank(),
            voices: std::array::from_fn(|i| {
                Voice::new(0x9e37_79b9 ^ (i as u32 + 1).wrapping_mul(0x85eb_ca6b))
            }),
            level: [1.0; PARTS],
            tune: [0.0; PARTS],
            decay: [1.0; PARTS],
            hybrid: false,
            dac: Dac {
                levels: 128.0,
                companded: true,
            },
            rate: 28_000.0,
            hold_phase: 1.0,
            held: (0.0, 0.0),
            dac_filter: [Svf::default(), Svf::default()],
            accent: 0.7,
            drive: 0.0,
            gain: 1.0,
        };
        s.set_rate(28_000.0);
        s
    }

    fn set_rate(&mut self, hz: f32) {
        self.rate = hz.clamp(1_000.0, 48_000.0);
        let fc = (0.42 * self.rate).min(0.45 * self.sr);
        for f in &mut self.dac_filter {
            f.set(fc, 0.15, self.sr);
        }
    }

    fn trigger(&mut self, pad: usize, offset: f32, decay_mul: f32, velocity: f32) {
        let sr = self.sr;
        let (part, pad_offset, _) = PADS[pad];
        let ratio = 2f32.powf((self.tune[part] + pad_offset + offset) / 12.0);
        let dec = self.decay[part] * decay_mul;
        let vel = velocity.clamp(0.0, 1.0);
        let analog = self.hybrid && is_analog_part(part);
        let v = &mut self.voices[pad];
        v.active = true;
        v.part = part;
        v.pcm = !analog;
        v.ratio = ratio;
        v.accent = self.accent * vel;
        v.gain = PART_GAIN[part] * self.level[part] * ((1.0 - self.accent) + self.accent * vel);
        v.t = 0;
        v.amp = 1.0;
        v.amp2 = 1.0;
        v.pitch = 1.0;
        v.phase = [0.0; 2];
        if !analog {
            v.sample = &self.bank.samples[part];
            v.pos = 0.0;
            v.step = (ratio * NATIVE / sr) as f64;
            v.word_at = usize::MAX;
            v.amp_k = decay_coef(PCM_DECAY[part] * dec, sr);
            return;
        }
        // (main decay s, secondary decay s, pitch decay s), the 909's voices.
        let (a, b, p): (f32, f32, f32) = match part {
            KICK => (0.55, 0.004, 0.03),
            SNARE => (0.16, 0.3, 0.012),
            RIM => (0.03, 0.006, 0.001),
            CLAP => (0.012, 0.3, 0.001),
            _ => (0.45, 0.05, 0.04),
        };
        v.amp_k = decay_coef(a * dec, sr);
        v.amp2_k = decay_coef(b * dec, sr);
        v.pitch_k = decay_coef(p, sr);
        match part {
            SNARE => {
                v.f1.set(1_200.0, 0.0, sr);
                v.f2.set(9_000.0, 0.0, sr);
            }
            RIM => v.f1.set(3_000.0, 0.0, sr),
            CLAP => v.f1.set(1_100.0 * ratio, 0.45, sr),
            TOM => v.f1.set(1_500.0, 0.0, sr),
            _ => {}
        }
    }
}

impl Instrument for DrumKit {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "engine" => self.hybrid = value.round() as i32 == 1,
            "bits" => self.dac.levels = 2f32.powi(value.round().clamp(2.0, 16.0) as i32 - 1),
            "companding" => self.dac.companded = value.round() as i32 == 1,
            "rate" => self.set_rate(value),
            "accent" => self.accent = value.clamp(0.0, 1.0),
            "drive" => self.drive = value.clamp(0.0, 1.0),
            "gain" => self.gain = studio_device::db_to_gain(value),
            _ => {
                let Some((prefix, what)) = id.rsplit_once('_') else {
                    return;
                };
                let Some(p) = IDS.iter().position(|i| *i == prefix) else {
                    return;
                };
                match what {
                    "level" => self.level[p] = studio_device::db_to_gain(value),
                    "tune" => self.tune[p] = value.clamp(-24.0, 24.0),
                    "decay" => self.decay[p] = value.max(0.05),
                    _ => {}
                }
            }
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let Some((pad, offset, decay_mul, vel_mul)) = pad_for(pitch) else {
            return;
        };
        self.trigger(pad, offset, decay_mul, velocity * vel_mul);
        if PADS[pad].0 == CLOSED_HAT {
            // The closed and pedal hats choke the open one, as on the machines.
            let k = decay_coef(0.012, self.sr);
            let open = &mut self.voices[OPEN_HAT_PAD];
            open.amp_k = open.amp_k.min(k);
        }
    }

    /// One-shot sounds: releasing a key does nothing.
    fn note_off(&mut self, _pitch: u8) {}

    fn all_notes_off(&mut self) {}

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let g = 1.0 + 4.0 * self.drive;
        let makeup = (1.0 + self.drive) / g * self.gain;
        let hold_step = self.rate / self.sr;
        let (sr, dac) = (self.sr, self.dac);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (mut pl, mut pr, mut al, mut ar) = (0.0, 0.0, 0.0, 0.0);
            for (v, (_, _, pan)) in self.voices.iter_mut().zip(PADS) {
                if !v.active {
                    continue;
                }
                let (gl, gr) = ((1.0 - pan).min(1.0), (1.0 + pan).min(1.0));
                if v.pcm {
                    let s = v.pcm(dac) * v.gain;
                    pl += s * gl;
                    pr += s * gr;
                } else {
                    let s = v.analog(sr) * v.gain;
                    al += s * gl;
                    ar += s * gr;
                }
            }
            // The DAC clock (sample-and-hold) and its reconstruction filter.
            self.hold_phase += hold_step;
            if self.hold_phase >= 1.0 {
                self.hold_phase -= self.hold_phase.floor();
                self.held = (pl, pr);
            }
            let ol = self.dac_filter[0].process(self.held.0).low + al;
            let or = self.dac_filter[1].process(self.held.1).low + ar;
            *l += CEILING * (g * ol * MIX_HEADROOM / CEILING).tanh() * makeup;
            *r += CEILING * (g * or * MIX_HEADROOM / CEILING).tanh() * makeup;
        }
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "LM-1 Classic",
        tags: &["lm1", "80s", "kit", "classic", "pcm"],
        params: &[
            ("bits", 8.0),
            ("companding", 1.0),
            ("rate", 26_000.0),
            ("kick_tune", -1.0),
            ("kick_decay", 0.8),
            ("snare_tune", -2.0),
            ("snare_decay", 0.9),
            ("clap_level", -2.0),
            ("tom_tune", -1.0),
            ("closed_hat_decay", 0.8),
            ("open_hat_decay", 0.7),
            ("crash_level", -3.0),
        ],
    },
    Preset {
        name: "Linn Funk",
        tags: &["linndrum", "funk", "80s", "kit", "tight"],
        params: &[
            ("rate", 30_000.0),
            ("kick_tune", 1.0),
            ("kick_decay", 0.7),
            ("snare_tune", 1.0),
            ("snare_level", 1.0),
            ("snare_decay", 0.8),
            ("closed_hat_decay", 0.7),
            ("cowbell_level", -3.0),
            ("tambourine_level", 1.0),
            ("conga_level", 1.0),
        ],
    },
    Preset {
        name: "707 Dance",
        tags: &["707", "dance", "house", "kit", "80s"],
        params: &[
            ("bits", 6.0),
            ("companding", 0.0),
            ("rate", 25_000.0),
            ("kick_tune", 2.0),
            ("kick_decay", 0.9),
            ("snare_tune", 2.0),
            ("clap_level", 1.0),
            ("open_hat_decay", 0.6),
            ("ride_level", -3.0),
            ("cowbell_level", -2.0),
        ],
    },
    Preset {
        name: "909 House",
        tags: &["909", "house", "dance", "kit", "classic"],
        params: &[
            ("engine", 1.0),
            ("bits", 6.0),
            ("companding", 0.0),
            ("rate", 32_000.0),
            ("kick_decay", 1.2),
            ("clap_level", 1.0),
            ("closed_hat_level", 1.0),
            ("open_hat_decay", 0.75),
            ("ride_level", -2.0),
        ],
    },
    Preset {
        name: "909 Techno",
        tags: &["909", "techno", "dance", "kit", "hard"],
        params: &[
            ("engine", 1.0),
            ("bits", 6.0),
            ("companding", 0.0),
            ("rate", 32_000.0),
            ("kick_tune", -1.0),
            ("kick_decay", 1.5),
            ("kick_level", 1.0),
            ("snare_tune", 1.0),
            ("closed_hat_decay", 0.6),
            ("open_hat_decay", 0.5),
            ("ride_level", 1.0),
            ("drive", 0.4),
        ],
    },
    Preset {
        name: "Lo-Fi Crunch",
        tags: &["lofi", "hiphop", "crunchy", "kit", "dusty"],
        params: &[
            ("bits", 5.0),
            ("companding", 0.0),
            ("rate", 11_000.0),
            ("kick_tune", -2.0),
            ("snare_tune", -2.0),
            ("closed_hat_tune", -3.0),
            ("open_hat_tune", -3.0),
            ("drive", 0.5),
        ],
    },
    Preset {
        name: "Electro",
        tags: &["electro", "breakdance", "80s", "kit", "boomy"],
        params: &[
            ("engine", 1.0),
            ("kick_tune", -3.0),
            ("kick_decay", 1.8),
            ("snare_tune", 3.0),
            ("snare_decay", 0.7),
            ("clap_level", 1.0),
            ("cowbell_level", 1.0),
            ("closed_hat_decay", 0.6),
            ("tom_tune", 2.0),
            ("tom_decay", 1.4),
        ],
    },
    Preset {
        name: "Gated 80s",
        tags: &["80s", "rock", "pop", "kit", "gated"],
        params: &[
            ("kick_decay", 0.6),
            ("snare_tune", -1.0),
            ("snare_decay", 0.45),
            ("snare_level", 2.0),
            ("tom_tune", -2.0),
            ("tom_decay", 0.55),
            ("tom_level", 1.0),
            ("crash_decay", 0.7),
            ("drive", 0.2),
        ],
    },
    Preset {
        name: "Synth Pop",
        tags: &["synthpop", "80s", "pop", "kit", "bright"],
        params: &[
            ("kick_tune", 1.0),
            ("snare_tune", 2.0),
            ("clap_level", 2.0),
            ("tom_tune", 4.0),
            ("tom_decay", 0.8),
            ("closed_hat_tune", 2.0),
            ("tambourine_level", 2.0),
        ],
    },
    Preset {
        name: "Hi-Fi Studio",
        tags: &["clean", "studio", "kit", "acoustic", "bright"],
        params: &[
            ("bits", 12.0),
            ("rate", 32_000.0),
            ("open_hat_decay", 1.2),
            ("crash_decay", 1.5),
            ("ride_decay", 1.5),
        ],
    },
    Preset {
        name: "Latin Perc",
        tags: &["latin", "percussion", "kit", "congas", "world"],
        params: &[
            ("kick_level", -4.0),
            ("snare_level", -4.0),
            ("rim_level", 1.0),
            ("closed_hat_level", -3.0),
            ("cowbell_level", 1.0),
            ("tambourine_level", 2.0),
            ("conga_level", 3.0),
        ],
    },
    Preset {
        name: "Hybrid Breaks",
        tags: &["909", "breaks", "hybrid", "kit", "funk"],
        params: &[
            ("engine", 1.0),
            ("bits", 8.0),
            ("kick_tune", 2.0),
            ("kick_decay", 0.6),
            ("snare_tune", 2.0),
            ("snare_decay", 0.8),
            ("drive", 0.25),
        ],
    },
    Preset {
        name: "Minimal Tick",
        tags: &["minimal", "techno", "tight", "kit", "909"],
        params: &[
            ("engine", 1.0),
            ("bits", 7.0),
            ("companding", 0.0),
            ("kick_tune", 1.0),
            ("kick_decay", 0.7),
            ("rim_level", 2.0),
            ("clap_level", -3.0),
            ("closed_hat_decay", 0.4),
        ],
    },
    Preset {
        name: "Dungeon 4-Bit",
        tags: &["chiptune", "lofi", "dark", "drums"],
        params: &[
            ("bits", 4.0),
            ("companding", 0.0),
            ("rate", 11_000.0),
            ("kick_tune", -3.0),
            ("kick_level", 4.0),
            ("snare_tune", -3.0),
            ("snare_level", 4.0),
            ("rim_level", -4.0),
            ("clap_level", -4.0),
            ("tom_level", -4.0),
            ("open_hat_level", -6.0),
            ("crash_level", -10.0),
            ("ride_level", -6.0),
            ("cowbell_level", -6.0),
            ("tambourine_level", -6.0),
            ("conga_level", -6.0),
        ],
    },
    Preset {
        name: "70s Soul Kit",
        tags: &["70s", "warm", "vintage", "drums"],
        params: &[
            ("bits", 12.0),
            ("companding", 1.0),
            ("rate", 22_000.0),
            ("kick_tune", -2.0),
            ("kick_decay", 1.2),
            ("kick_level", 4.0),
            ("snare_tune", -3.0),
            ("snare_decay", 1.1),
            ("snare_level", 4.0),
            ("closed_hat_level", 1.0),
            ("rim_level", -4.0),
            ("clap_level", -4.0),
            ("tom_tune", -3.0),
            ("tom_level", -3.0),
            ("open_hat_level", -4.0),
            ("crash_level", -8.0),
            ("ride_level", -4.0),
            ("cowbell_level", -6.0),
            ("tambourine_level", -6.0),
            ("conga_level", -6.0),
        ],
    },
    Preset {
        name: "Driven 909",
        tags: &["drums", "aggressive", "loud"],
        params: &[
            ("engine", 1.0),
            ("drive", 0.6),
            ("rate", 32_000.0),
            ("kick_decay", 1.4),
            ("snare_level", 1.0),
            ("clap_level", 1.0),
            ("gain", -0.5),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    const MAPPED: [u8; 24] = [
        35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 54, 56, 57, 59, 62, 63,
        64,
    ];

    /// Peak and RMS of `blocks` tenths of a second.
    fn render(s: &mut DrumKit, blocks: usize) -> (f32, f32) {
        let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
        let (mut p, mut sum) = (0f32, 0f64);
        for _ in 0..blocks {
            l.fill(0.0);
            r.fill(0.0);
            s.render(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()));
            p = l.iter().chain(&r).fold(p, |m, x| m.max(x.abs()));
            sum += l.iter().chain(&r).map(|x| (*x as f64).powi(2)).sum::<f64>();
        }
        (p, (sum / (blocks * 9600) as f64).sqrt() as f32)
    }

    #[test]
    fn every_mapped_key_sounds_stays_in_range_and_decays_to_silence() {
        for engine in [0.0, 1.0] {
            let mut s = DrumKit::new(48_000.0);
            s.set_param("engine", engine);
            for note in MAPPED {
                s.note_on(note, 1.0);
                let (p, _) = render(&mut s, 1);
                assert!(p > 0.02 && p < 0.9, "engine {engine} note {note} peak {p}");
                render(&mut s, 20);
                let (p, _) = render(&mut s, 1);
                assert!(p < 1e-3, "engine {engine} note {note} still sounding: {p}");
            }
        }
    }

    #[test]
    fn unmapped_keys_are_silent() {
        let mut s = DrumKit::new(48_000.0);
        s.note_on(60, 1.0);
        assert_eq!(render(&mut s, 1).0, 0.0);
    }

    #[test]
    fn closed_hat_chokes_the_open_hat() {
        let tail = |choke: bool| {
            let mut s = DrumKit::new(48_000.0);
            s.note_on(46, 1.0);
            render(&mut s, 1);
            if choke {
                s.note_on(42, 1.0);
            }
            render(&mut s, 1);
            render(&mut s, 1).1
        };
        let (open, choked) = (tail(false), tail(true));
        assert!(open > 5e-4, "open hat rings: {open}");
        assert!(choked < open * 0.05, "choked {choked} vs open {open}");
    }

    #[test]
    fn lower_bit_depth_adds_grit() {
        let err = |bits: f32, companding: f32| {
            let mut a = DrumKit::new(48_000.0);
            let mut b = DrumKit::new(48_000.0);
            a.set_param("bits", 16.0);
            b.set_param("bits", bits);
            b.set_param("companding", companding);
            a.note_on(38, 1.0);
            b.note_on(38, 1.0);
            let (mut la, mut ra) = (vec![0.0; 14_400], vec![0.0; 14_400]);
            let (mut lb, mut rb) = (vec![0.0; 14_400], vec![0.0; 14_400]);
            a.render(&mut la, &mut ra);
            b.render(&mut lb, &mut rb);
            // The quiet tail, 0.2..0.3 s in.
            la[9_600..]
                .iter()
                .zip(&lb[9_600..])
                .map(|(x, y)| (x - y).powi(2))
                .sum::<f32>()
        };
        assert!(err(4.0, 0.0) > 10.0 * err(12.0, 0.0));
        // Companding keeps quiet tails cleaner than linear at the same depth.
        assert!(err(8.0, 1.0) < err(8.0, 0.0));
    }

    #[test]
    fn everything_at_once_stays_well_below_full_scale() {
        let mut kits: Vec<&[(&str, f32)]> = vec![&[]];
        kits.extend(PRESETS.iter().map(|p| p.params));
        for params in kits {
            for engine in [0.0, 1.0] {
                let mut s = DrumKit::new(48_000.0);
                s.set_param("engine", engine);
                for (id, v) in params {
                    s.set_param(id, *v);
                }
                for note in MAPPED {
                    s.note_on(note, 1.0);
                }
                let (p, _) = render(&mut s, 5);
                assert!(p < 0.75, "{params:?} engine {engine}: peak {p}");
            }
        }
    }

    #[test]
    fn presets_use_known_params_in_range_and_sound() {
        for p in PRESETS {
            let mut s = DrumKit::new(48_000.0);
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id);
                let info = info.unwrap_or_else(|| panic!("{}: unknown param {id}", p.name));
                assert!((info.min..=info.max).contains(v), "{}: {id}={v}", p.name);
                s.set_param(id, *v);
            }
            for note in [36, 38, 42] {
                s.note_on(note, 1.0);
                let (peak, _) = render(&mut s, 2);
                assert!(peak > 0.02 && peak < 0.9, "{} note {note}: {peak}", p.name);
            }
        }
        assert!((8..=32).contains(&PRESETS.len()));
    }
}
