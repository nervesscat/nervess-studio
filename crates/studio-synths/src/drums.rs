//! Synthesised drum machine in the TR-808 / TR-909 tradition, played on General MIDI drum
//! notes. Every sound is built the way the analog originals build it: sine kicks and toms with
//! pitch envelopes, snares from two tuned bodies plus filtered noise, the clap's noise bursts,
//! hats and cymbals from six detuned square oscillators, the two-square cowbell.

use studio_device::{DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit};
use studio_dsp::{PolyBlepOsc, Svf, Waveform, TAU};

/// The kit's sounds; their index orders the per-sound parameter arrays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drum {
    Kick,
    Snare,
    Clap,
    Rim,
    ClosedHat,
    OpenHat,
    LowTom,
    MidTom,
    HighTom,
    Cowbell,
    Crash,
}

const DRUMS: [Drum; 11] = [
    Drum::Kick,
    Drum::Snare,
    Drum::Clap,
    Drum::Rim,
    Drum::ClosedHat,
    Drum::OpenHat,
    Drum::LowTom,
    Drum::MidTom,
    Drum::HighTom,
    Drum::Cowbell,
    Drum::Crash,
];
/// Param id prefixes, in `DRUMS` order.
const IDS: [&str; 11] = [
    "kick",
    "snare",
    "clap",
    "rim",
    "closed_hat",
    "open_hat",
    "low_tom",
    "mid_tom",
    "high_tom",
    "cowbell",
    "crash",
];
/// Default stereo position of each sound, -1..1, like a drum machine's fixed mixer.
const PAN: [f32; 11] = [0.0, 0.0, 0.05, -0.2, 0.3, 0.3, -0.35, 0.0, 0.35, -0.2, 0.25];
/// Choke group choices: a pad cuts every other sounding pad in its group.
const CHOKES: &[&str] = &["Off", "1", "2", "3", "4"];
/// Default choke groups: the closed and open hats share one, as on the machines.
const CHOKE: [u8; 11] = [0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0];
/// Hits at or above this velocity (MIDI 100) take the accent.
const ACCENT_VELOCITY: f32 = 100.0 / 127.0;
/// How fast a choked pad dies away (s): quick, but long enough not to click.
const CHOKE_FADE: f32 = 0.008;
/// The 808's six hi-hat/cymbal square oscillators (Hz).
const METAL: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];

macro_rules! kit_params {
    ($($id:literal $name:literal $pan:literal $choke:literal),* ; $($extra:expr),* $(,)?) => {
        &[
            $(
                ParamInfo::new(concat!($id, "_tune"), "Tune", -12.0, 12.0, 0.0, Unit::Semitones)
                    .group($name),
                ParamInfo::new(concat!($id, "_decay"), "Decay", 0.1, 4.0, 1.0, Unit::Ratio)
                    .group($name),
                ParamInfo::new(concat!($id, "_level"), "Level", -48.0, 6.0, 0.0, Unit::Db)
                    .group($name),
                ParamInfo::new(concat!($id, "_pan"), "Pan", -1.0, 1.0, $pan, Unit::Generic)
                    .group($name),
                ParamInfo::choice(concat!($id, "_choke"), "Choke", CHOKES, $choke).group($name),
            )*
            $($extra),*
        ]
    };
}

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.drums",
    name: "Drum Machine",
    role: DeviceRole::Instrument,
    category: "Drums",
    description: "Synthesised 808/909-style drum kit on General MIDI drum notes: kick 36, rim 37, \
                  snare 38/40, clap 39, hats 42/44/46, toms 41-50, crash 49/57, cowbell 56. \
                  With Accent up, notes at velocity 100 and over are louder and punchier, \
                  like the machines' accent step. Per-sound tune, decay, level, pan and \
                  choke group (a pad cuts the others sounding in its group; the hats share \
                  group 1).",
    params: kit_params!(
        "kick" "Kick" 0.0 0, "snare" "Snare" 0.0 0, "clap" "Clap" 0.05 0, "rim" "Rim" -0.2 0,
        "closed_hat" "Closed Hat" 0.3 1, "open_hat" "Open Hat" 0.3 1,
        "low_tom" "Low Tom" -0.35 0, "mid_tom" "Mid Tom" 0.0 0, "high_tom" "High Tom" 0.35 0,
        "cowbell" "Cowbell" -0.2 0, "crash" "Crash" 0.25 0;
        ParamInfo::choice("model", "Model", &["808", "909"], 0).group("Kit"),
        ParamInfo::new("kick_attack", "Kick Click", 0.0, 1.0, 0.5, Unit::Normal).group("Kick"),
        ParamInfo::new("snare_snappy", "Snappy", 0.0, 1.0, 0.6, Unit::Normal).group("Snare"),
        ParamInfo::new("velocity", "Velocity", 0.0, 1.0, 0.8, Unit::Normal).group("Kit"),
        ParamInfo::new("accent", "Accent", 0.0, 1.0, 0.0, Unit::Normal).group("Kit"),
        ParamInfo::new("drive", "Drive", 0.0, 1.0, 0.0, Unit::Normal).group("Kit"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, -6.0, Unit::Db),
    ),
};

/// The sound a GM drum note plays, and a semitone offset for the second note of a pair.
fn drum_for(note: u8) -> Option<(usize, f32)> {
    Some(match note {
        35 | 36 => (0, 0.0),
        37 => (3, 0.0),
        38 | 40 => (1, if note == 40 { 1.0 } else { 0.0 }),
        39 => (2, 0.0),
        42 | 44 => (4, 0.0),
        46 => (5, 0.0),
        41 => (6, -2.0),
        43 => (6, 0.0),
        45 => (7, -2.0),
        47 => (7, 0.0),
        48 => (8, 0.0),
        50 => (8, 2.0),
        56 => (9, 0.0),
        49 | 57 => (10, if note == 57 { 1.0 } else { 0.0 }),
        _ => return None,
    })
}

/// How many sounds the kit has (see [`Drums::play`]): kick, snare, clap, rim, closed hat, open
/// hat, low, mid and high tom, cowbell, crash.
pub(crate) const VOICES: usize = DRUMS.len();

/// Per-sample multiplier that falls 60 dB in `seconds`.
fn decay_coef(seconds: f32, sr: f32) -> f32 {
    (-6.9 / (seconds.max(0.001) * sr)).exp()
}

struct Hit {
    active: bool,
    /// Samples since the trigger.
    t: u32,
    vel: f32,
    /// Pitch multiplier from tune and the note.
    ratio: f32,
    amp: f32,
    amp_k: f32,
    amp2: f32,
    amp2_k: f32,
    pitch: f32,
    pitch_k: f32,
    phase: [f32; 2],
    metal: [PolyBlepOsc; 6],
    f1: Svf,
    f2: Svf,
}

impl Hit {
    fn new() -> Self {
        Self {
            active: false,
            t: 0,
            vel: 0.0,
            ratio: 1.0,
            amp: 0.0,
            amp_k: 0.0,
            amp2: 0.0,
            amp2_k: 0.0,
            pitch: 0.0,
            pitch_k: 0.0,
            phase: [0.0; 2],
            metal: std::array::from_fn(|_| PolyBlepOsc::new(Waveform::Square)),
            f1: Svf::default(),
            f2: Svf::default(),
        }
    }

    #[inline]
    fn sine(&mut self, i: usize, hz: f32, sr: f32) -> f32 {
        let p = self.phase[i];
        self.phase[i] = (p + hz / sr).fract();
        (TAU * p).sin()
    }

    fn metal(&mut self) -> f32 {
        self.metal.iter_mut().map(|o| o.next()).sum::<f32>() * (1.0 / 6.0)
    }
}

pub struct Drums {
    sr: f32,
    hits: Vec<Hit>,
    tune: [f32; 11],
    decay: [f32; 11],
    level: [f32; 11],
    pan: [f32; 11],
    choke: [u8; 11],
    is_909: bool,
    click: f32,
    snappy: f32,
    vel_sens: f32,
    accent: f32,
    drive: f32,
    gain: f32,
    rng: u32,
}

impl Drums {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sr: sample_rate,
            hits: (0..DRUMS.len()).map(|_| Hit::new()).collect(),
            tune: [0.0; 11],
            decay: [1.0; 11],
            level: [1.0; 11],
            pan: PAN,
            choke: CHOKE,
            is_909: false,
            click: 0.5,
            snappy: 0.6,
            vel_sens: 0.8,
            accent: 0.0,
            drive: 0.0,
            gain: studio_device::db_to_gain(-6.0),
            rng: 0x2468_ace1,
        }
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

    fn trigger(&mut self, d: usize, offset: f32, velocity: f32) {
        let sr = self.sr;
        let ratio = 2f32.powf((self.tune[d] + offset) / 12.0);
        let dec = self.decay[d];
        let is_909 = self.is_909;
        // The accent: louder, and a deeper pitch envelope on the kick, snare and toms.
        let accent = if velocity >= ACCENT_VELOCITY {
            self.accent
        } else {
            0.0
        };
        let h = &mut self.hits[d];
        h.active = true;
        h.t = 0;
        h.vel = ((1.0 - self.vel_sens) + self.vel_sens * velocity) * (1.0 + 0.6 * accent);
        h.ratio = ratio;
        h.amp = 1.0;
        h.amp2 = 1.0;
        h.pitch = 1.0 + 0.6 * accent;
        h.phase = [0.0; 2];
        // (main decay s, secondary decay s, pitch decay s)
        let (a, b, p): (f32, f32, f32) = match (DRUMS[d], is_909) {
            (Drum::Kick, false) => (0.9, 0.004, 0.008),
            (Drum::Kick, true) => (0.5, 0.004, 0.03),
            (Drum::Snare, false) => (0.18, 0.25, 0.01),
            (Drum::Snare, true) => (0.15, 0.32, 0.012),
            (Drum::Clap, _) => (0.012, 0.3, 0.0),
            (Drum::Rim, _) => (0.03, 0.006, 0.0),
            (Drum::ClosedHat, _) => (0.07, 0.07, 0.0),
            (Drum::OpenHat, _) => (0.5, 0.5, 0.0),
            (Drum::LowTom | Drum::MidTom | Drum::HighTom, false) => (0.55, 0.05, 0.06),
            (Drum::LowTom | Drum::MidTom | Drum::HighTom, true) => (0.4, 0.05, 0.035),
            (Drum::Cowbell, _) => (0.06, 0.45, 0.0),
            (Drum::Crash, _) => (1.6, 1.6, 0.0),
        };
        h.amp_k = decay_coef(a * dec, sr);
        h.amp2_k = decay_coef(b * dec, sr);
        h.pitch_k = decay_coef(p.max(0.001), sr);
        match DRUMS[d] {
            Drum::Snare => {
                h.f1.set(if is_909 { 9_000.0 } else { 1_800.0 }, 0.1, sr);
                h.f2.set(if is_909 { 600.0 } else { 6_000.0 }, 0.1, sr);
            }
            Drum::Clap => {
                h.f1.set(1_200.0 * ratio, 0.45, sr);
                h.f2.set(800.0, 0.0, sr);
            }
            Drum::Rim => h.f1.set(3_000.0, 0.0, sr),
            Drum::ClosedHat | Drum::OpenHat | Drum::Crash => {
                let mul = if DRUMS[d] == Drum::Crash { 1.7 } else { 1.0 };
                for (o, f) in h.metal.iter_mut().zip(METAL) {
                    o.set_freq(f * mul * ratio, sr);
                }
                let band: f32 = if DRUMS[d] == Drum::Crash {
                    7_000.0
                } else {
                    10_000.0
                };
                h.f1.set(band.min(sr * 0.45), 0.3, sr);
                h.f2.set(
                    if DRUMS[d] == Drum::Crash {
                        4_500.0
                    } else {
                        7_000.0
                    },
                    0.0,
                    sr,
                );
            }
            Drum::Cowbell => {
                h.metal[0].set_freq(540.0 * ratio, sr);
                h.metal[1].set_freq(800.0 * ratio, sr);
                h.f1.set(850.0 * ratio, 0.6, sr);
            }
            _ => {}
        }
        let group = self.choke[d];
        if group != 0 {
            let fade = decay_coef(CHOKE_FADE, sr);
            for (e, other) in self.hits.iter_mut().enumerate() {
                if e != d && other.active && self.choke[e] == group {
                    other.amp_k = other.amp_k.min(fade);
                    other.amp2_k = other.amp2_k.min(fade);
                }
            }
        }
    }

    /// Starts sound `d` (0..[`VOICES`]) as a lone voice, for `synth.drummachine`'s pads: the 808
    /// or the 909 model, `semis` of tune, `decay` scaling its decay. Full velocity, no accent or
    /// choke: the pad applies its own.
    pub(crate) fn play(&mut self, d: usize, is_909: bool, semis: f32, decay: f32) {
        let d = d.min(VOICES - 1);
        self.is_909 = is_909;
        self.tune[d] = semis;
        self.decay[d] = decay.max(0.05);
        self.choke[d] = 0;
        self.vel_sens = 1.0;
        self.accent = 0.0;
        self.trigger(d, 0.0, 1.0);
    }

    /// The next sample of a sound started with [`Drums::play`]; `None` once it has died away.
    #[inline]
    pub(crate) fn voice_sample(&mut self, d: usize) -> Option<f32> {
        let d = d.min(VOICES - 1);
        if !self.hits[d].active {
            return None;
        }
        Some(self.sample(d) * self.hits[d].vel)
    }

    /// One sample of sound `d`, before level and velocity.
    #[inline]
    fn sample(&mut self, d: usize) -> f32 {
        let sr = self.sr;
        let is_909 = self.is_909;
        let (click, snappy) = (self.click, self.snappy);
        let h = &mut self.hits[d];
        let rng = &mut self.rng;
        let out = match DRUMS[d] {
            Drum::Kick => {
                if is_909 {
                    let hz = 52.0 * h.ratio * (1.0 + 4.0 * h.pitch);
                    let body = (1.8 * h.sine(0, hz, sr)).tanh() / 1.8f32.tanh();
                    let snap = Self::noise(rng) * h.amp2 * click * 0.5;
                    body * h.amp + snap
                } else {
                    let hz = 49.0 * h.ratio * (1.0 + 1.5 * h.pitch);
                    let snap = h.amp2 * click * 0.4;
                    h.sine(0, hz, sr) * h.amp + snap
                }
            }
            Drum::Snare => {
                let bend = if is_909 { 1.0 + 0.3 * h.pitch } else { 1.0 };
                let (f1, f2) = if is_909 {
                    (200.0, 345.0)
                } else {
                    (185.0, 330.0)
                };
                let body =
                    h.sine(0, f1 * h.ratio * bend, sr) + 0.6 * h.sine(1, f2 * h.ratio * bend, sr);
                let n = Self::noise(rng);
                let noise = if is_909 {
                    h.f2.process(h.f1.process(n).low).high
                } else {
                    h.f1.process(n).high
                };
                0.5 * body * h.amp + (0.5 + 0.4 * is_909 as u8 as f32) * snappy * noise * h.amp2
            }
            Drum::Clap => {
                let burst = (0.0105 * sr) as u32;
                if h.t > 0 && h.t < 3 * burst && h.t % burst == 0 {
                    h.amp = 1.0;
                }
                let n = h.f1.process(Self::noise(rng)).band;
                let tail = if h.t >= 3 * burst { h.amp2 } else { 0.0 };
                if h.t < 3 * burst {
                    h.amp2 = 1.0;
                }
                2.0 * n * (h.amp + 0.7 * tail)
            }
            Drum::Rim => {
                let tone = h.sine(0, 1_700.0 * h.ratio, sr) + 0.5 * h.sine(1, 480.0 * h.ratio, sr);
                let snap = h.f1.process(Self::noise(rng)).high * h.amp2;
                0.5 * tone * h.amp + 0.5 * snap
            }
            Drum::ClosedHat | Drum::OpenHat | Drum::Crash => {
                let mut m = h.metal();
                if is_909 || DRUMS[d] == Drum::Crash {
                    m = 0.6 * m + 0.5 * Self::noise(rng);
                }
                let y = h.f2.process(h.f1.process(m).band).high;
                2.5 * y * h.amp
            }
            Drum::LowTom | Drum::MidTom | Drum::HighTom => {
                let base = match DRUMS[d] {
                    Drum::LowTom => 82.0,
                    Drum::MidTom => 123.0,
                    _ => 165.0,
                };
                let bend = 1.0 + if is_909 { 0.6 } else { 0.15 } * h.pitch;
                let body = h.sine(0, base * h.ratio * bend, sr);
                let n = if is_909 {
                    0.15 * Self::noise(rng) * h.amp2
                } else {
                    0.0
                };
                0.8 * body * h.amp + n
            }
            Drum::Cowbell => {
                let m = 0.5 * (h.metal[0].next() + h.metal[1].next());
                1.1 * h.f1.process(m).band * (0.7 * h.amp + 0.3 * h.amp2)
            }
        };
        h.amp *= h.amp_k;
        h.amp2 *= h.amp2_k;
        h.pitch *= h.pitch_k;
        h.t = h.t.saturating_add(1);
        if h.t > (0.05 * sr) as u32 && h.amp < 1e-4 && h.amp2 < 1e-4 {
            h.active = false;
        }
        out
    }
}

impl Instrument for Drums {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "model" => self.is_909 = value.round() as i32 == 1,
            "kick_attack" => self.click = value,
            "snare_snappy" => self.snappy = value,
            "velocity" => self.vel_sens = value.clamp(0.0, 1.0),
            "accent" => self.accent = value.clamp(0.0, 1.0),
            "drive" => self.drive = value.clamp(0.0, 1.0),
            "gain" => self.gain = studio_device::db_to_gain(value),
            _ => {
                let Some((prefix, what)) = id.rsplit_once('_') else {
                    return;
                };
                let Some(d) = IDS.iter().position(|p| *p == prefix) else {
                    return;
                };
                match what {
                    "tune" => self.tune[d] = value,
                    "decay" => self.decay[d] = value.max(0.05),
                    "level" => self.level[d] = studio_device::db_to_gain(value),
                    "pan" => self.pan[d] = value.clamp(-1.0, 1.0),
                    "choke" => self.choke[d] = value.round().clamp(0.0, 4.0) as u8,
                    _ => {}
                }
            }
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        if let Some((d, offset)) = drum_for(pitch) {
            if pitch == 44 {
                // Pedal hat: a shorter closed hat.
                self.trigger(d, offset, velocity * 0.8);
                self.hits[d].amp_k = decay_coef(0.04 * self.decay[d], self.sr);
            } else {
                self.trigger(d, offset, velocity);
            }
        }
    }

    /// One-shot sounds: releasing a key does nothing.
    fn note_off(&mut self, _pitch: u8) {}

    fn all_notes_off(&mut self) {}

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let g = 1.0 + 4.0 * self.drive;
        let makeup = (1.0 + self.drive) / g;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (mut sl, mut sr) = (0.0, 0.0);
            for d in 0..DRUMS.len() {
                if !self.hits[d].active {
                    continue;
                }
                let s = self.sample(d) * self.level[d] * self.hits[d].vel;
                let pan = self.pan[d];
                sl += s * (1.0 - pan).min(1.0);
                sr += s * (1.0 + pan).min(1.0);
            }
            *l += (g * sl).tanh() * makeup * self.gain;
            *r += (g * sr).tanh() * makeup * self.gain;
        }
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "808 Classic",
        tags: &["808", "kit", "electro", "hiphop", "classic"],
        params: &[],
    },
    Preset {
        name: "808 Trap",
        tags: &["808", "kit", "trap", "hiphop", "boomy"],
        params: &[
            ("kick_decay", 3.0),
            ("kick_tune", -3.0),
            ("kick_level", 2.0),
            ("snare_tune", 3.0),
            ("snare_decay", 0.8),
            ("closed_hat_decay", 0.6),
            ("closed_hat_tune", 2.0),
            ("clap_level", -2.0),
            ("drive", 0.25),
        ],
    },
    Preset {
        name: "Miami Bass",
        tags: &["808", "kit", "electro", "bass", "boomy"],
        params: &[
            ("kick_decay", 2.5),
            ("kick_tune", -5.0),
            ("cowbell_level", -3.0),
            ("rim_level", -2.0),
            ("drive", 0.15),
        ],
    },
    Preset {
        name: "Electro Funk",
        tags: &["808", "kit", "electro", "funk", "tight"],
        params: &[
            ("kick_decay", 0.6),
            ("snare_snappy", 0.85),
            ("snare_decay", 0.7),
            ("closed_hat_decay", 0.7),
            ("cowbell_level", -4.0),
            ("open_hat_decay", 0.6),
            ("gain", -3.0),
        ],
    },
    Preset {
        name: "Lo-fi 808",
        tags: &["808", "kit", "lofi", "dusty", "warm"],
        params: &[
            ("kick_tune", -2.0),
            ("kick_decay", 0.8),
            ("snare_tune", -2.0),
            ("closed_hat_tune", -4.0),
            ("open_hat_tune", -4.0),
            ("velocity", 0.5),
            ("drive", 0.6),
            ("gain", -4.0),
        ],
    },
    Preset {
        name: "909 House",
        tags: &["909", "kit", "house", "dance", "classic"],
        params: &[
            ("model", 1.0),
            ("clap_level", 1.0),
            ("open_hat_decay", 0.8),
            ("accent", 0.5),
        ],
    },
    Preset {
        name: "909 Techno",
        tags: &["909", "kit", "techno", "dance", "hard"],
        params: &[
            ("model", 1.0),
            ("kick_decay", 0.8),
            ("kick_attack", 0.8),
            ("kick_tune", -1.0),
            ("closed_hat_decay", 0.6),
            ("open_hat_decay", 0.5),
            ("drive", 0.45),
            ("accent", 0.6),
        ],
    },
    Preset {
        name: "Big Room 909",
        tags: &["909", "kit", "edm", "dance", "boomy"],
        params: &[
            ("model", 1.0),
            ("kick_decay", 1.6),
            ("kick_tune", -2.0),
            ("kick_level", 3.0),
            ("clap_decay", 1.5),
            ("clap_level", 2.0),
            ("crash_decay", 1.5),
        ],
    },
    Preset {
        name: "Industrial",
        tags: &["909", "kit", "industrial", "distorted", "hard"],
        params: &[
            ("model", 1.0),
            ("kick_attack", 1.0),
            ("snare_snappy", 1.0),
            ("snare_tune", -3.0),
            ("low_tom_decay", 1.5),
            ("drive", 1.0),
            ("gain", -4.0),
        ],
    },
    Preset {
        name: "Tight Breaks",
        tags: &["808", "kit", "breaks", "tight", "funk"],
        params: &[
            ("kick_decay", 0.4),
            ("kick_tune", 2.0),
            ("snare_decay", 0.6),
            ("snare_tune", 2.0),
            ("closed_hat_decay", 0.5),
            ("low_tom_decay", 0.6),
            ("mid_tom_decay", 0.6),
            ("high_tom_decay", 0.6),
            ("gain", -3.0),
        ],
    },
    Preset {
        name: "Wide Toms 808",
        tags: &["808", "kit", "electro", "wide", "stereo"],
        params: &[
            ("low_tom_pan", -0.8),
            ("mid_tom_pan", 0.0),
            ("high_tom_pan", 0.8),
            ("low_tom_decay", 1.4),
            ("mid_tom_decay", 1.4),
            ("high_tom_decay", 1.4),
            ("closed_hat_pan", 0.55),
            ("open_hat_pan", 0.55),
            ("cowbell_pan", -0.6),
            ("rim_pan", -0.45),
        ],
    },
    Preset {
        name: "909 Garage",
        tags: &["909", "kit", "garage", "house", "tight"],
        params: &[
            ("model", 1.0),
            ("kick_decay", 0.7),
            ("rim_level", 2.0),
            ("rim_pan", -0.35),
            ("snare_decay", 0.6),
            ("open_hat_decay", 0.45),
            ("closed_hat_decay", 0.8),
            ("clap_pan", 0.15),
        ],
    },
    Preset {
        name: "Acid House 909",
        tags: &["909", "kit", "acid", "house", "classic"],
        params: &[
            ("model", 1.0),
            ("kick_attack", 0.7),
            ("kick_level", 1.0),
            ("clap_level", 2.0),
            ("open_hat_decay", 0.7),
            ("crash_level", -4.0),
            ("drive", 0.2),
        ],
    },
    Preset {
        name: "Choked Cymbals",
        tags: &["909", "kit", "techno", "tight", "choke"],
        params: &[
            ("model", 1.0),
            ("crash_choke", 1.0),
            ("crash_decay", 2.0),
            ("open_hat_decay", 1.5),
            ("closed_hat_decay", 0.7),
            ("kick_decay", 0.7),
            ("drive", 0.3),
        ],
    },
    Preset {
        name: "Boom Bap 808",
        tags: &["808", "kit", "hiphop", "dusty", "boomy"],
        params: &[
            ("kick_decay", 1.8),
            ("kick_tune", -4.0),
            ("snare_tune", -3.0),
            ("snare_snappy", 0.75),
            ("rim_level", 1.0),
            ("closed_hat_decay", 0.8),
            ("velocity", 0.6),
            ("drive", 0.4),
            ("gain", -8.0),
        ],
    },
    Preset {
        name: "Deep Dub",
        tags: &["drums", "808", "dark", "warm"],
        params: &[
            ("kick_tune", -4.0),
            ("kick_decay", 2.2),
            ("snare_tune", -4.0),
            ("snare_decay", 1.4),
            ("snare_snappy", 0.3),
            ("rim_level", 2.0),
            ("rim_tune", -3.0),
            ("closed_hat_tune", -5.0),
            ("closed_hat_decay", 1.3),
            ("open_hat_tune", -5.0),
        ],
    },
    Preset {
        name: "Synthpop Kit",
        tags: &["drums", "808", "80s", "bright"],
        params: &[
            ("snare_snappy", 0.9),
            ("snare_decay", 1.5),
            ("snare_tune", 1.0),
            ("clap_level", 1.0),
            ("low_tom_decay", 1.8),
            ("mid_tom_decay", 1.8),
            ("high_tom_decay", 1.8),
            ("low_tom_tune", 2.0),
            ("mid_tom_tune", 2.0),
            ("high_tom_tune", 2.0),
            ("crash_decay", 1.3),
        ],
    },
    Preset {
        name: "Toy Box",
        tags: &["drums", "lofi", "chiptune", "fx"],
        params: &[
            ("gain", -2.5),
            ("kick_tune", 7.0),
            ("kick_decay", 0.4),
            ("snare_tune", 7.0),
            ("snare_decay", 0.4),
            ("clap_tune", 7.0),
            ("closed_hat_tune", 9.0),
            ("closed_hat_decay", 0.4),
            ("open_hat_tune", 9.0),
            ("cowbell_tune", 5.0),
            ("drive", 0.2),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn render_peak(s: &mut Drums, blocks: usize) -> f32 {
        let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
        let mut p = 0f32;
        for _ in 0..blocks {
            l.fill(0.0);
            r.fill(0.0);
            s.render(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()));
            p = l.iter().chain(&r).fold(p, |m, x| m.max(x.abs()));
        }
        p
    }

    #[test]
    fn kit_sounds_stay_in_range_and_decay_to_silence() {
        for model in [0.0, 1.0] {
            let mut s = Drums::new(48_000.0);
            s.set_param("model", model);
            for note in [36, 37, 38, 39, 42, 46, 41, 45, 48, 56, 49] {
                s.note_on(note, 1.0);
                let p = render_peak(&mut s, 1);
                assert!(p > 0.01 && p < 2.0, "model {model} note {note} peak {p}");
                // Each sound is one-shot: it ends by itself.
                render_peak(&mut s, 40);
                assert!(render_peak(&mut s, 1) < 1e-3, "note {note} still sounding");
            }
        }
    }

    #[test]
    fn presets_use_known_params_in_range() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id);
                let info = info.unwrap_or_else(|| panic!("{}: unknown param {id}", p.name));
                assert!((info.min..=info.max).contains(v), "{}: {id}={v}", p.name);
            }
        }
        assert!((12..=32).contains(&PRESETS.len()));
    }

    /// The open hat's envelope a while after `then` (if any) is struck.
    fn open_hat_tail(choke: Option<(&str, f32)>, then: u8) -> f32 {
        let mut s = Drums::new(48_000.0);
        if let Some((id, v)) = choke {
            s.set_param(id, v);
        }
        s.note_on(46, 1.0);
        render_peak(&mut s, 1);
        s.note_on(then, 1.0);
        render_peak(&mut s, 2);
        let h = &s.hits[5];
        if h.active {
            h.amp
        } else {
            0.0
        }
    }

    #[test]
    fn choke_groups_cut_pads_in_the_same_group_only() {
        // By default the closed hat chokes the open one.
        let choked = open_hat_tail(None, 42);
        let free = open_hat_tail(Some(("closed_hat_choke", 0.0)), 42);
        assert!(
            choked < 1e-3,
            "open hat still rings after closed hat: {choked}"
        );
        assert!(
            free > 10.0 * choked.max(1e-5),
            "free {free} choked {choked}"
        );
        // A kick in no group leaves it alone; put it in the hats' group and it cuts them.
        assert!(open_hat_tail(None, 36) > 1e-3);
        assert!(open_hat_tail(Some(("kick_choke", 1.0)), 36) < 1e-3);
    }

    #[test]
    fn pan_places_a_pad_in_the_stereo_field() {
        let mut s = Drums::new(48_000.0);
        s.set_param("snare_pan", -1.0);
        s.note_on(38, 1.0);
        let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
        s.render(&mut l, &mut r);
        let energy = |b: &[f32]| b.iter().map(|x| x * x).sum::<f32>();
        assert!(energy(&l) > 0.01);
        assert!(energy(&r) < 1e-9, "hard left leaks right: {}", energy(&r));
    }

    #[test]
    fn accented_hits_are_louder_than_unaccented_ones() {
        let peak_at = |velocity: f32, accent: f32| {
            let mut s = Drums::new(48_000.0);
            s.set_param("velocity", 0.0); // no velocity scaling: only the accent differs
            s.set_param("accent", accent);
            // Quiet enough that the output stage's soft clip stays out of the way.
            s.set_param("snare_level", -18.0);
            s.note_on(38, velocity);
            render_peak(&mut s, 1)
        };
        let plain = peak_at(99.0 / 127.0, 1.0);
        let accented = peak_at(1.0, 1.0);
        assert!(accented > 1.3 * plain, "accent {accented} vs plain {plain}");
        assert!(accented < 1.0);
        // Accent at zero: velocity 127 is no louder than 99.
        assert!((peak_at(1.0, 0.0) - plain).abs() < 0.05 * plain);
    }
}
