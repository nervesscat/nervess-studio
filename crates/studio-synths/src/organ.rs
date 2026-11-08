//! Tonewheel drawbar organ after the Hammond B-3: nine drawbars on tempered tonewheel
//! pitches with foldback, single-trigger percussion, the vibrato/chorus scanner, key click,
//! tonewheel leakage, a tube-style preamp and a rotary speaker; optionally the keys below a split
//! point play the pedalboard, on its own 16' and 8' drawbars, without percussion.

use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::env::DECLICK_TAU;
use studio_dsp::rotary::RotarySpeed;
use studio_dsp::{DelayLine, Lfo, LfoShape, Rotary, StealFade, Svf};

macro_rules! drawbar {
    ($id:literal, $name:literal, $default:expr) => {
        ParamInfo::new($id, $name, 0.0, 8.0, $default, Unit::Generic).group("Drawbars")
    };
}

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.organ",
    name: "Organ",
    role: DeviceRole::Instrument,
    category: "Organ",
    description: "Tonewheel drawbar organ (B-3 style) with percussion, vibrato/chorus scanner, \
                  key click, overdrive and a rotary speaker, with an optional pedal-bass split \
                  (16'/8' pedal drawbars below a split key). Jazz, gospel, rock, soul.",
    params: &[
        drawbar!("db_16", "16'", 8.0),
        drawbar!("db_5_1_3", "5 1/3'", 8.0),
        drawbar!("db_8", "8'", 8.0),
        drawbar!("db_4", "4'", 0.0),
        drawbar!("db_2_2_3", "2 2/3'", 0.0),
        drawbar!("db_2", "2'", 0.0),
        drawbar!("db_1_3_5", "1 3/5'", 0.0),
        drawbar!("db_1_1_3", "1 1/3'", 0.0),
        drawbar!("db_1", "1'", 0.0),
        ParamInfo::new("perc", "Percussion", 0.0, 1.0, 0.0, Unit::Toggle).group("Percussion"),
        ParamInfo::choice("perc_harm", "Harmonic", &["2nd", "3rd"], 1).group("Percussion"),
        ParamInfo::choice("perc_decay", "Decay", &["Fast", "Slow"], 0).group("Percussion"),
        ParamInfo::choice("perc_vol", "Volume", &["Normal", "Soft"], 0).group("Percussion"),
        ParamInfo::new("vib_on", "Vibrato", 0.0, 1.0, 0.0, Unit::Toggle).group("Vibrato"),
        ParamInfo::choice("vib_mode", "Mode", &["V1", "V2", "V3", "C1", "C2", "C3"], 5)
            .group("Vibrato"),
        ParamInfo::new("click", "Key Click", 0.0, 1.0, 0.4, Unit::Normal).group("Tone"),
        ParamInfo::new("leakage", "Leakage", 0.0, 1.0, 0.3, Unit::Normal).group("Tone"),
        ParamInfo::new("drive", "Drive", 0.0, 1.0, 0.1, Unit::Normal).group("Tone"),
        ParamInfo::choice("rotary", "Rotary", &["Off", "Slow", "Fast"], 1).group("Rotary"),
        ParamInfo::new("rotary_mix", "Rotary Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Rotary"),
        ParamInfo::new("pedal", "Pedal Split", 0.0, 1.0, 0.0, Unit::Toggle).group("Pedals"),
        ParamInfo::new("split_key", "Split Key", 24.0, 72.0, 48.0, Unit::Generic).group("Pedals"),
        ParamInfo::new("pedal_16", "Pedal 16'", 0.0, 8.0, 8.0, Unit::Generic).group("Pedals"),
        ParamInfo::new("pedal_8", "Pedal 8'", 0.0, 8.0, 4.0, Unit::Generic).group("Pedals"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
    ],
};

const DRAWBAR_IDS: [&str; 9] = [
    "db_16", "db_5_1_3", "db_8", "db_4", "db_2_2_3", "db_2", "db_1_3_5", "db_1_1_3", "db_1",
];
/// Footages as multiples of the 8' fundamental, on the tempered tonewheel scale.
const RATIOS: [f32; 9] = [
    0.5, 1.498_307, // 2^(7/12): the 5 1/3' is a tempered fifth
    1.0, 2.0, 2.996_614, // 2^(19/12)
    4.0, 5.039_684, // 2^(28/12)
    5.993_228, // 2^(31/12)
    8.0,
];
/// The tonewheel generator spans about 32.7 Hz .. 5.9 kHz; pitches beyond fold back an octave.
const LOWEST_WHEEL: f32 = 32.7;
/// Output level after the preamp, before the rotary (-4.4 dB).
const OUTPUT: f32 = 0.6;
const HIGHEST_WHEEL: f32 = 5_920.0;
const VOICES: usize = 16;
/// Spare slots where stolen voices fade out (see [`StealFade`]).
const TAILS: usize = 2;
const TABLE: usize = 1024;
const CHUNK: usize = 64;

struct Voice {
    pitch: u8,
    age: u64,
    held: bool,
    phase: [f32; 9],
    inc: [f32; 9],
    amp: f32,
    /// `amp` as heard, through the declick one-pole.
    out: f32,
    perc: f32,
    /// Played below the split: the pedal registration, no percussion.
    pedal: bool,
    /// Fading out after being stolen (only in a tail slot).
    fade: StealFade,
}

impl Voice {
    fn active(&self) -> bool {
        self.held || self.amp > 1e-4 || self.out > 1e-4
    }

    /// Which tail slot a newly stolen voice takes: a silent one, else the one furthest faded.
    fn tail_rank(&self) -> f32 {
        if self.active() {
            self.fade.progress()
        } else {
            2.0
        }
    }
}

pub struct Organ {
    sr: f32,
    voices: Vec<Voice>,
    clock: u64,
    sine: Vec<f32>,
    bars: [f32; 9],
    pedal_on: bool,
    split_key: u8,
    pedal_bars: [f32; 2],
    perc_on: bool,
    perc_third: bool,
    perc_coef: f32,
    perc_soft: bool,
    vib_on: bool,
    vib_mode: usize,
    click: f32,
    leakage: f32,
    drive: f32,
    rotary_on: bool,
    rotary_mix: f32,
    gain: f32,
    attack_step: f32,
    release_coef: f32,

    scanner: DelayLine,
    scanner_lfo: Lfo,
    click_env: f32,
    click_coef: f32,
    click_filter: Svf,
    noise: u32,
    rotary: Rotary,
}

impl Organ {
    pub fn new(sample_rate: f32) -> Self {
        let sine = (0..=TABLE)
            .map(|i| (i as f32 / TABLE as f32 * studio_dsp::TAU).sin())
            .collect();
        let voices = (0..VOICES + TAILS)
            .map(|_| Voice {
                pitch: 0,
                age: 0,
                held: false,
                phase: [0.0; 9],
                inc: [0.0; 9],
                amp: 0.0,
                out: 0.0,
                perc: 0.0,
                pedal: false,
                fade: StealFade::default(),
            })
            .collect();
        let mut scanner_lfo = Lfo::new(LfoShape::Triangle);
        scanner_lfo.set_rate(6.9, sample_rate);
        let mut click_filter = Svf::default();
        click_filter.set(2_800.0, 0.3, sample_rate);
        let mut s = Self {
            sr: sample_rate,
            voices,
            clock: 0,
            sine,
            bars: [0.0; 9],
            pedal_on: false,
            split_key: 48,
            pedal_bars: [1.0, 0.5],
            perc_on: false,
            perc_third: true,
            perc_coef: 0.0,
            perc_soft: false,
            vib_on: false,
            vib_mode: 5,
            click: 0.4,
            leakage: 0.3,
            drive: 0.1,
            rotary_on: true,
            rotary_mix: 1.0,
            gain: 1.0,
            // Near-instant keying: ~1 ms on, ~6 ms off.
            attack_step: 1.0 / (0.001 * sample_rate),
            release_coef: (-9.2 / (0.006 * sample_rate)).exp(),
            scanner: DelayLine::with_seconds(0.004, sample_rate),
            scanner_lfo,
            click_env: 0.0,
            click_coef: (-1.0 / (0.0025 * sample_rate)).exp(),
            click_filter,
            noise: 0x6D2B_79F5,
            rotary: Rotary::new(sample_rate),
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    #[inline]
    fn sin(&self, phase: f32) -> f32 {
        let x = phase * TABLE as f32;
        let i = x as usize;
        let f = x - i as f32;
        let a = self.sine[i & (TABLE - 1)];
        let b = self.sine[(i & (TABLE - 1)) + 1];
        a + (b - a) * f
    }

    #[inline]
    fn white(&mut self) -> f32 {
        let mut x = self.noise;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.noise = x;
        (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }

    /// Whether a key on the manual (not the pedals) is down.
    fn any_held(&self) -> bool {
        self.voices.iter().any(|v| v.held && !v.pedal)
    }
}

/// A drawbar step (0..8) as gain: about 3 dB per step, 0 is off.
fn drawbar_gain(step: f32) -> f32 {
    let step = step.round().clamp(0.0, 8.0);
    if step == 0.0 {
        0.0
    } else {
        db_to_gain((step - 8.0) * 3.0)
    }
}

impl Instrument for Organ {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        if let Some(i) = DRAWBAR_IDS.iter().position(|&d| d == id) {
            self.bars[i] = drawbar_gain(value);
            return;
        }
        match id {
            "perc" => self.perc_on = value >= 0.5,
            "perc_harm" => self.perc_third = value >= 0.5,
            "perc_decay" => {
                let seconds = if value >= 0.5 { 1.0 } else { 0.2 };
                self.perc_coef = (-6.9 / (seconds * self.sr)).exp();
            }
            "perc_vol" => self.perc_soft = value >= 0.5,
            "vib_on" => self.vib_on = value >= 0.5,
            "vib_mode" => self.vib_mode = (value.round().clamp(0.0, 5.0)) as usize,
            "click" => self.click = value,
            "leakage" => self.leakage = value,
            "drive" => self.drive = value,
            "rotary" => match value.round() as i32 {
                0 => self.rotary_on = false,
                r => {
                    self.rotary_on = true;
                    self.rotary.set_speed(if r == 2 {
                        RotarySpeed::Fast
                    } else {
                        RotarySpeed::Slow
                    });
                }
            },
            "rotary_mix" => self.rotary_mix = value,
            "pedal" => self.pedal_on = value >= 0.5,
            "split_key" => self.split_key = value.round().clamp(0.0, 127.0) as u8,
            "pedal_16" => self.pedal_bars[0] = drawbar_gain(value),
            "pedal_8" => self.pedal_bars[1] = drawbar_gain(value),
            "gain" => self.gain = db_to_gain(value),
            _ => {}
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let _ = velocity; // A tonewheel organ is not touch-sensitive.
        self.clock += 1;
        let pedal = self.pedal_on && pitch < self.split_key;
        // Single-trigger percussion: it only strikes when no other manual key is down.
        let strike = !pedal && !self.any_held();
        let same = self.voices[..VOICES]
            .iter()
            .position(|v| v.pitch == pitch && v.active());
        let i = same
            .or_else(|| self.voices[..VOICES].iter().position(|v| !v.active()))
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        if same.is_none() && self.voices[i].active() {
            // Out of voices (a real console has a contact per key and never steals): the old
            // note fades out in a tail slot (a free one, else the one furthest along) and this
            // note keys in from silence where it was, instead of its wheels jumping in pitch.
            let t = (VOICES..VOICES + TAILS)
                .max_by(|&a, &b| {
                    self.voices[a]
                        .tail_rank()
                        .total_cmp(&self.voices[b].tail_rank())
                })
                .unwrap_or(VOICES);
            self.voices.swap(i, t);
            self.voices[t].fade.start(self.sr);
            self.voices[t].held = false;
            let v = &mut self.voices[i];
            v.amp = 0.0;
            v.out = 0.0;
            v.perc = 0.0;
        }
        self.voices[i].fade.clear();
        let sr = self.sr;
        let v = &mut self.voices[i];
        let f = midi_to_hz(pitch as f32);
        for k in 0..9 {
            let mut hz = f * RATIOS[k];
            while hz > HIGHEST_WHEEL {
                hz *= 0.5;
            }
            while hz < LOWEST_WHEEL {
                hz *= 2.0;
            }
            v.inc[k] = hz / sr;
        }
        v.pitch = pitch;
        v.age = self.clock;
        v.held = true;
        v.pedal = pedal;
        if strike {
            v.perc = 1.0;
        } else if pedal {
            v.perc = 0.0;
        }
        self.click_env = 1.0;
    }

    fn note_off(&mut self, pitch: u8) {
        let mut released = false;
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.pitch == pitch && v.held)
        {
            v.held = false;
            released = true;
        }
        if released {
            // The contacts click on release too, more quietly.
            self.click_env = self.click_env.max(0.5);
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.held = false;
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        // Percussion takes the 1' drawbar's keying and, at normal volume, drops the rest.
        let mut bars = self.bars;
        if self.perc_on {
            bars[8] = 0.0;
            if !self.perc_soft {
                for b in &mut bars {
                    *b *= 0.7;
                }
            }
        }
        let leak = self.leakage * 0.012;
        let total: f32 = bars.iter().sum::<f32>().max(1.0);
        let voice_scale = 0.33 / total.sqrt();
        // The pedals sound their 16' and 8' as the 16' and 8' wheels of the played key.
        let mut pedal_bars = [0.0; 9];
        pedal_bars[0] = self.pedal_bars[0];
        pedal_bars[2] = self.pedal_bars[1];
        let pedal_scale = 0.33 / (self.pedal_bars[0] + self.pedal_bars[1]).max(1.0).sqrt();
        let perc_level = if self.perc_soft { 0.35 } else { 0.7 };
        let perc_index = if self.perc_third { 4 } else { 3 };
        let (vib_depth_ms, chorus) = match self.vib_mode {
            0 => (0.25, false),
            1 => (0.5, false),
            2 => (0.9, false),
            3 => (0.25, true),
            4 => (0.5, true),
            _ => (0.9, true),
        };
        let vib_centre = 1.2 * 0.001 * self.sr;
        let vib_depth = vib_depth_ms * 0.001 * self.sr;
        let drive = 1.0 + 8.0 * self.drive * self.drive;
        // The preamp saturates towards ±1; OUTPUT leaves headroom for the rotary's horn and
        // drum adding up and for the rest of the mix.
        let drive_norm = OUTPUT / (1.0 + 1.5 * self.drive);
        let click_level = self.click * 0.25;
        let declick = 1.0 - (-1.0 / (DECLICK_TAU * self.sr)).exp();

        let mut start = 0;
        while start < n {
            let len = (n - start).min(CHUNK);
            let mut buf = [0.0f32; CHUNK];
            for vi in 0..self.voices.len() {
                if !self.voices[vi].active() {
                    continue;
                }
                let (vbars, vscale) = if self.voices[vi].pedal {
                    (&pedal_bars, pedal_scale)
                } else {
                    (&bars, voice_scale)
                };
                for out in buf.iter_mut().take(len) {
                    let v = &self.voices[vi];
                    let mut sum = 0.0;
                    let mut perc_sine = 0.0;
                    for k in 0..9 {
                        let s = self.sin(v.phase[k]);
                        sum += s * (vbars[k] + leak);
                        if k == perc_index {
                            perc_sine = s;
                        }
                    }
                    let v = &mut self.voices[vi];
                    for k in 0..9 {
                        v.phase[k] += v.inc[k];
                        if v.phase[k] >= 1.0 {
                            v.phase[k] -= 1.0;
                        }
                    }
                    if v.held {
                        v.amp = (v.amp + self.attack_step).min(1.0);
                    } else {
                        v.amp *= self.release_coef;
                    }
                    let mut y = sum * vscale;
                    if self.perc_on && v.perc > 1e-4 {
                        y += perc_sine * v.perc * perc_level * 0.33;
                        v.perc *= self.perc_coef;
                    }
                    // The 1 ms keying ramp and 6 ms release have corners; rounding them over
                    // ~1 ms keeps them from clicking (the key click is its own, separate noise).
                    v.out += (v.amp - v.out) * declick;
                    *out += y * v.out * v.fade.next();
                }
                let v = &mut self.voices[vi];
                if v.fade.is_done() {
                    v.amp = 0.0;
                    v.out = 0.0;
                    v.perc = 0.0;
                    v.fade.clear();
                }
            }

            for (i, &x) in buf.iter().take(len).enumerate() {
                // Key click: a short band-passed noise burst at each key contact.
                let mut x = x;
                if self.click_env > 1e-4 {
                    let noise = self.white();
                    x += self.click_filter.process(noise).band * self.click_env * click_level;
                    self.click_env *= self.click_coef;
                }
                // Vibrato / chorus scanner.
                let m = self.scanner_lfo.next();
                self.scanner.write(x);
                if self.vib_on {
                    let wet = self.scanner.read(vib_centre + vib_depth * m);
                    x = if chorus { 0.5 * (x + wet) } else { wet };
                }
                // Tube preamp.
                let y = (x * drive).tanh() * drive_norm;
                let (l, r) = if self.rotary_on {
                    let (rl, rr) = self.rotary.process(y);
                    (
                        y + (rl - y) * self.rotary_mix,
                        y + (rr - y) * self.rotary_mix,
                    )
                } else {
                    (y, y)
                };
                left[start + i] += l * self.gain;
                right[start + i] += r * self.gain;
            }
            start += len;
        }
    }
}

macro_rules! registration {
    ($a:expr, $b:expr, $c:expr, $d:expr, $e:expr, $f:expr, $g:expr, $h:expr, $i:expr) => {
        [
            ("db_16", $a),
            ("db_5_1_3", $b),
            ("db_8", $c),
            ("db_4", $d),
            ("db_2_2_3", $e),
            ("db_2", $f),
            ("db_1_3_5", $g),
            ("db_1_1_3", $h),
            ("db_1", $i),
        ]
    };
}

macro_rules! preset {
    ($name:literal, $tags:expr, [$($bar:expr),*], [$($extra:expr),* $(,)?]) => {{
        const BARS: [(&str, f32); 9] = registration!($($bar),*);
        const EXTRA: &[(&str, f32)] = &[$($extra),*];
        const ALL: [(&str, f32); 9 + EXTRA.len()] = {
            let mut all = [("", 0.0); 9 + EXTRA.len()];
            let mut i = 0;
            while i < 9 {
                all[i] = BARS[i];
                i += 1;
            }
            while i < all.len() {
                all[i] = EXTRA[i - 9];
                i += 1;
            }
            all
        };
        Preset { name: $name, tags: $tags, params: &ALL }
    }};
}

static PRESETS: &[Preset] = &[
    preset!(
        "Jimmy Smith",
        &["organ", "jazz", "60s", "percussive", "classic"],
        [8.0, 8.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        [
            ("perc", 1.0),
            ("perc_harm", 1.0),
            ("click", 0.5),
            ("rotary", 1.0)
        ]
    ),
    preset!(
        "Full Gospel",
        &["organ", "gospel", "full", "bright"],
        [8.0, 8.0, 8.0, 8.0, 8.0, 8.0, 8.0, 8.0, 8.0],
        [
            ("vib_on", 1.0),
            ("vib_mode", 5.0),
            ("rotary", 2.0),
            ("drive", 0.3)
        ]
    ),
    preset!(
        "Green Onions",
        &["organ", "soul", "60s", "warm"],
        [8.0, 8.0, 6.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        [("vib_on", 1.0), ("vib_mode", 5.0), ("rotary", 1.0)]
    ),
    preset!(
        "Ballad",
        &["organ", "ballad", "soft", "warm"],
        [8.0, 3.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        [
            ("vib_on", 1.0),
            ("vib_mode", 5.0),
            ("rotary", 1.0),
            ("click", 0.2),
            ("drive", 0.0)
        ]
    ),
    preset!(
        "Rock Drive",
        &["organ", "rock", "70s", "driven", "gritty"],
        [8.0, 8.0, 8.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        [
            ("drive", 0.65),
            ("rotary", 2.0),
            ("click", 0.6),
            ("gain", -2.0)
        ]
    ),
    preset!(
        "Whiter Shade",
        &["organ", "60s", "ballad", "chorale"],
        [6.0, 8.0, 8.0, 6.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        [
            ("vib_on", 1.0),
            ("vib_mode", 5.0),
            ("rotary", 1.0),
            ("click", 0.25)
        ]
    ),
    preset!(
        "Soft Jazz",
        &["organ", "jazz", "soft", "mellow"],
        [0.0, 0.0, 8.0, 4.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        [
            ("perc", 1.0),
            ("perc_harm", 0.0),
            ("perc_vol", 1.0),
            ("perc_decay", 1.0),
            ("click", 0.2),
            ("rotary", 1.0),
            ("drive", 0.0),
        ]
    ),
    preset!(
        "Theatre",
        &["organ", "theatre", "vintage", "vibrato"],
        [8.0, 7.0, 8.0, 6.0, 5.0, 6.0, 4.0, 4.0, 6.0],
        [
            ("vib_on", 1.0),
            ("vib_mode", 2.0),
            ("rotary", 0.0),
            ("click", 0.1)
        ]
    ),
    preset!(
        "Reggae Bubble",
        &["organ", "reggae", "skank", "percussive"],
        [0.0, 0.0, 8.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        [
            ("perc", 1.0),
            ("perc_harm", 0.0),
            ("click", 0.7),
            ("rotary", 1.0)
        ]
    ),
    preset!(
        "Flutes",
        &["organ", "flute", "pure", "soft"],
        [0.0, 0.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        [
            ("vib_on", 1.0),
            ("vib_mode", 1.0),
            ("rotary", 1.0),
            ("click", 0.15),
            ("drive", 0.0)
        ]
    ),
    preset!(
        "Blues Shuffle",
        &["organ", "blues", "gritty", "percussive"],
        [8.0, 8.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 8.0],
        [
            ("perc", 1.0),
            ("perc_harm", 1.0),
            ("drive", 0.35),
            ("rotary", 1.0)
        ]
    ),
    preset!(
        "Screaming Lead",
        &["organ", "lead", "rock", "driven", "bright"],
        [8.0, 8.0, 8.0, 0.0, 0.0, 0.0, 8.0, 8.0, 8.0],
        [
            ("drive", 0.75),
            ("rotary", 2.0),
            ("click", 0.5),
            ("gain", -2.0)
        ]
    ),
    preset!(
        "Gospel Split",
        &["organ", "gospel", "split", "bass", "full"],
        [8.0, 8.0, 8.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        [
            ("perc", 1.0),
            ("perc_harm", 1.0),
            ("vib_on", 1.0),
            ("rotary", 1.0),
            ("drive", 0.25),
            ("pedal", 1.0),
            ("split_key", 48.0),
            ("pedal_16", 8.0),
            ("pedal_8", 5.0)
        ]
    ),
    preset!(
        "Organ Trio Bass",
        &["organ", "jazz", "split", "bass", "60s"],
        [8.0, 8.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        [
            ("perc", 1.0),
            ("perc_harm", 1.0),
            ("perc_decay", 0.0),
            ("click", 0.5),
            ("rotary", 1.0),
            ("pedal", 1.0),
            ("split_key", 53.0),
            ("pedal_16", 8.0),
            ("pedal_8", 3.0)
        ]
    ),
    preset!(
        "Cathedral Swell",
        &["organ", "ambient", "soft"],
        [8.0, 6.0, 8.0, 8.0, 6.0, 8.0, 0.0, 0.0, 4.0],
        [
            ("vib_on", 0.0),
            ("rotary", 1.0),
            ("click", 0.0),
            ("drive", 0.0),
            ("gain", -3.5),
        ]
    ),
    preset!(
        "Clicky Comp",
        &["organ", "perc", "keys", "bright"],
        [0.0, 0.0, 8.0, 8.0, 8.0, 0.0, 0.0, 0.0, 0.0],
        [
            ("perc", 1.0),
            ("perc_harm", 1.0),
            ("perc_decay", 0.0),
            ("click", 0.8),
            ("rotary", 0.0),
            ("gain", -2.5),
        ]
    ),
    preset!(
        "Bright Combo",
        &["organ", "bright", "vintage"],
        [0.0, 0.0, 8.0, 8.0, 8.0, 8.0, 0.0, 0.0, 8.0],
        [
            ("vib_on", 1.0),
            ("vib_mode", 2.0),
            ("rotary", 0.0),
            ("drive", 0.2),
            ("gain", -5.5),
        ]
    ),
    preset!(
        "Soft Chorale",
        &["organ", "soft", "warm"],
        [4.0, 4.0, 6.0, 4.0, 0.0, 2.0, 0.0, 0.0, 0.0],
        [
            ("vib_on", 1.0),
            ("vib_mode", 3.0),
            ("rotary", 1.0),
            ("click", 0.1),
            ("drive", 0.0),
            ("gain", 5.0),
        ]
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn render(s: &mut Organ, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        s.render(&mut l, &mut r);
        (l, r)
    }

    #[test]
    fn a_seventeenth_key_fades_the_oldest_out_instead_of_retuning_it() {
        let mut s = Organ::new(48_000.0);
        for p in 0..VOICES as u8 {
            s.note_on(40 + p, 1.0);
        }
        render(&mut s, 4_800);
        s.note_on(70, 1.0);
        let tail = (VOICES..VOICES + TAILS)
            .find(|&t| s.voices[t].fade.is_fading())
            .expect("a fading tail");
        assert_eq!((s.voices[tail].pitch, s.voices[0].pitch), (40, 70));
        assert_eq!(s.voices[0].out, 0.0, "keys in from silence");
        render(&mut s, 480);
        assert!(!s.voices[tail].active());
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Organ::new(48_000.0);
        s.set_param("rotary", 0.0);
        s.note_on(60, 1.0);
        let (l, _) = render(&mut s, 9_600);
        let p = peak(&l);
        assert!(l.iter().all(|x| x.is_finite()));
        assert!(p > 0.1 && p < 0.8, "peak {p}");
        s.note_off(60);
        render(&mut s, 4_800);
        let (l, _) = render(&mut s, 4_800);
        assert!(peak(&l) < 1e-3);
    }

    #[test]
    fn percussion_only_strikes_the_first_key() {
        let mut s = Organ::new(48_000.0);
        s.set_param("perc", 1.0);
        s.note_on(60, 1.0);
        assert_eq!(s.voices.iter().filter(|v| v.perc > 0.0).count(), 1);
        s.note_on(64, 1.0);
        let second = s.voices.iter().find(|v| v.pitch == 64).map(|v| v.perc);
        assert_eq!(second, Some(0.0), "legato key gets no percussion");
        s.note_off(60);
        s.note_off(64);
        render(&mut s, 4_800);
        s.note_on(67, 1.0);
        let third = s.voices.iter().find(|v| v.pitch == 67).map(|v| v.perc);
        assert_eq!(third, Some(1.0), "detached key strikes again");
    }

    #[test]
    fn presets_are_valid_and_a_chord_stays_in_range() {
        assert!((12..=32).contains(&PRESETS.len()));
        for preset in PRESETS {
            let mut s = Organ::new(48_000.0);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            for pitch in [48, 55, 60, 64, 67, 72] {
                s.note_on(pitch, 1.0);
            }
            let (l, r) = render(&mut s, 12_000);
            let p = peak(&l).max(peak(&r));
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", preset.name);
            assert!(p > 0.05 && p < 1.0, "{}: peak {p}", preset.name);
        }
    }

    #[test]
    fn pedal_split_plays_low_keys_on_the_pedal_drawbars() {
        let mut s = Organ::new(48_000.0);
        s.set_param("rotary", 0.0);
        s.set_param("perc", 1.0);
        s.set_param("pedal", 1.0);
        s.set_param("split_key", 48.0);
        // A pedal note first: no percussion, and it leaves the manual's single trigger alone.
        s.note_on(36, 1.0);
        let pedal = s.voices.iter().find(|v| v.pitch == 36).unwrap();
        assert!(pedal.pedal && pedal.perc == 0.0);
        s.note_on(60, 1.0);
        let manual = s.voices.iter().find(|v| v.pitch == 60).unwrap();
        assert!(
            !manual.pedal && manual.perc == 1.0,
            "manual key lost its percussion"
        );
        let (l, _) = render(&mut s, 9_600);
        assert!(l.iter().all(|x| x.is_finite()));
        let p = peak(&l);
        assert!(p > 0.1 && p < 1.0, "peak {p}");
        // With both pedal drawbars in, the pedal note alone is silent.
        let mut s = Organ::new(48_000.0);
        s.set_param("rotary", 0.0);
        s.set_param("pedal", 1.0);
        s.set_param("pedal_16", 0.0);
        s.set_param("pedal_8", 0.0);
        s.set_param("leakage", 0.0);
        s.set_param("click", 0.0);
        s.note_on(36, 1.0);
        let (l, _) = render(&mut s, 4_800);
        assert!(
            peak(&l) < 1e-3,
            "pedal plays the manual's drawbars: {}",
            peak(&l)
        );
    }
}
