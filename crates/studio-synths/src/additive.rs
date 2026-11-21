//! Additive synth in the spirit of the Kawai K5 and the Fairlight's harmonic editor: a bank of up
//! to 64 sine partials per voice. The spectrum starts from a shape (saw, square, bell, vocal...)
//! and is edited through macros: tilt, odd/even balance, stretch, eight harmonic-group levels, a
//! K5-style formant hump swept by an LFO, faster decay for higher partials and an attack spectrum
//! that morphs into the sustain one. Partial levels are recomputed at control rate and ramped.

use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, StealFade, TAU};

const SHAPES: [&str; 9] = [
    "Saw", "Square", "Triangle", "Organ", "Bell", "Vocal", "Hollow", "Glass", "Custom",
];

/// The `Custom` shape's index; its levels come from the device data key [`PARTIALS_KEY`].
const CUSTOM: usize = 8;

/// Device data key holding the Custom shape's partial levels: up to 64 numbers 0..1, separated
/// by commas or spaces, partial 1 first ("1, 0, 0.33, 0, 0.2" is a hollow square-ish tone).
pub const PARTIALS_KEY: &str = "partials";

macro_rules! group {
    ($id:literal, $name:literal) => {
        ParamInfo::new($id, $name, 0.0, 1.0, 1.0, Unit::Normal).group("Harmonics")
    };
}

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.additive",
    name: "Additive",
    role: DeviceRole::Instrument,
    category: "Additive",
    description: "K5 / Fairlight-style additive synth: up to 64 sine partials per voice from a \
                  spectrum shape, edited by tilt, odd/even, stretch, eight harmonic-group \
                  levels and a formant hump with LFO; high partials can decay faster and an \
                  attack spectrum morphs into the sustain one. The Custom shape plays partial \
                  levels drawn per harmonic (device data \"partials\"). Bells, choirs, glass, \
                  organs.",
    params: &[
        ParamInfo::choice("shape", "Shape", &SHAPES, 0).group("Spectrum"),
        ParamInfo::new("partials", "Partials", 4.0, 64.0, 48.0, Unit::Generic).group("Spectrum"),
        ParamInfo::new("brightness", "Brightness", -1.0, 1.0, -0.2, Unit::Generic)
            .group("Spectrum"),
        ParamInfo::new("odd_even", "Odd / Even", -1.0, 1.0, 0.0, Unit::Generic).group("Spectrum"),
        ParamInfo::new("stretch", "Stretch", 0.0, 1.0, 0.0, Unit::Normal).group("Spectrum"),
        ParamInfo::new("spread", "Stereo Spread", 0.0, 1.0, 0.3, Unit::Normal).group("Spectrum"),
        group!("h1", "H1"),
        group!("h2", "H2"),
        group!("h3", "H3"),
        group!("h4", "H4"),
        group!("h5_6", "H5-6"),
        group!("h7_8", "H7-8"),
        group!("h9_16", "H9-16"),
        group!("h17_64", "H17-64"),
        ParamInfo::new("formant", "Formant", 0.0, 1.0, 0.0, Unit::Normal).group("Formant"),
        ParamInfo::new("formant_hz", "Centre", 150.0, 8_000.0, 1_200.0, Unit::Hz).group("Formant"),
        ParamInfo::new("formant_width", "Width", 0.2, 4.0, 1.0, Unit::Generic).group("Formant"),
        ParamInfo::new("lfo_formant", "LFO > Formant", 0.0, 1.0, 0.0, Unit::Normal)
            .group("Formant"),
        ParamInfo::new("lfo_rate", "LFO Rate", 0.05, 10.0, 0.3, Unit::Hz).group("Formant"),
        ParamInfo::new("hi_decay", "High Decay", 0.0, 1.0, 0.2, Unit::Normal).group("Motion"),
        ParamInfo::choice("atk_shape", "Attack Shape", &SHAPES, 0).group("Motion"),
        ParamInfo::new("atk_amount", "Attack Amount", 0.0, 1.0, 0.0, Unit::Normal).group("Motion"),
        ParamInfo::new("morph_time", "Morph Time", 0.01, 4.0, 0.3, Unit::Seconds).group("Motion"),
        ParamInfo::new("vel_bright", "Vel > Bright", 0.0, 1.0, 0.4, Unit::Normal).group("Motion"),
        ParamInfo::new("attack", "Attack", 0.0, 10.0, 0.01, Unit::Seconds).group("Amp"),
        ParamInfo::new("decay", "Decay", 0.0, 10.0, 0.6, Unit::Seconds).group("Amp"),
        ParamInfo::new("sustain", "Sustain", 0.0, 1.0, 0.8, Unit::Normal).group("Amp"),
        ParamInfo::new("release", "Release", 0.0, 10.0, 0.5, Unit::Seconds).group("Amp"),
        ParamInfo::new("velocity", "Velocity", 0.0, 1.0, 0.6, Unit::Normal).group("Amp"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, -6.0, Unit::Db),
    ],
};

const GROUP_IDS: [&str; 8] = ["h1", "h2", "h3", "h4", "h5_6", "h7_8", "h9_16", "h17_64"];
const PARTIALS: usize = 64;
const VOICES: usize = 16;
/// Spare slots where stolen voices fade out (see [`StealFade`]).
const TAILS: usize = 2;
/// Samples between partial-level updates.
const CHUNK: usize = 32;
/// Bell partials: hum, prime, minor third, fifth, nominal and the upper series.
const BELL: [f32; 12] = [
    0.5, 1.0, 1.19, 1.5, 2.0, 2.51, 2.66, 3.01, 4.1, 5.43, 6.8, 8.21,
];

/// Which harmonic-group level scales partial `k` (1-based).
fn group_of(k: usize) -> usize {
    match k {
        1..=4 => k - 1,
        5..=6 => 4,
        7..=8 => 5,
        9..=16 => 6,
        _ => 7,
    }
}

/// Parses the Custom shape's levels; anything missing, unreadable or out of range is 0, and an
/// empty or silent table falls back to a saw so the shape always sounds.
pub fn parse_partials(text: &str) -> [f32; PARTIALS] {
    let mut out = [0.0; PARTIALS];
    let words = text.split(|c: char| c == ',' || c.is_whitespace());
    for (l, w) in out.iter_mut().zip(words.filter(|w| !w.is_empty())) {
        *l = w
            .parse::<f32>()
            .ok()
            .filter(|x| x.is_finite())
            .map_or(0.0, |x| x.clamp(0.0, 1.0));
    }
    if out.iter().all(|&l| l == 0.0) {
        for (k, l) in out.iter_mut().enumerate() {
            *l = 1.0 / (k + 1) as f32;
        }
    }
    out
}

/// Partial `k`'s level in a shape, before normalisation.
fn shape_level(shape: usize, k: usize) -> f32 {
    let kf = k as f32;
    let odd = k % 2 == 1;
    match shape {
        0 => 1.0 / kf,
        1 => odd as u8 as f32 / kf,
        2 => odd as u8 as f32 / (kf * kf),
        3 => match k {
            1 => 1.0,
            2 => 0.7,
            3 => 0.6,
            4 => 0.5,
            6 => 0.4,
            8 => 0.35,
            10 | 12 => 0.2,
            16 => 0.15,
            _ => 0.01 / kf,
        },
        4 => 1.0 / kf.powf(0.6),
        5 => {
            0.25 / kf
                + (-((kf - 3.5) / 1.3).powi(2)).exp()
                + 0.5 * (-((kf - 9.0) / 2.2).powi(2)).exp()
        }
        6 => {
            if odd {
                1.0 / kf.powf(0.8)
            } else {
                0.08 / kf
            }
        }
        _ => 1.0 / kf.sqrt(),
    }
}

/// Partial `k`'s frequency as a multiple of the note's, before stretch.
fn shape_ratio(shape: usize, k: usize) -> f32 {
    let kf = k as f32;
    match shape {
        4 if k <= BELL.len() => BELL[k - 1],
        4 => BELL[BELL.len() - 1] + (kf - BELL.len() as f32) * 1.37 * (1.0 + 0.03 * kf.sin()),
        7 => kf * (1.0 + 0.004 * kf * kf).sqrt(),
        _ => kf,
    }
}

/// A shape's 64 levels, scaled to unit energy so shapes (and the attack morph) match in level.
/// `custom` gives the Custom shape's levels.
fn spectrum(shape: usize, custom: &[f32; PARTIALS]) -> [f32; PARTIALS] {
    let mut s = [0.0; PARTIALS];
    for (i, l) in s.iter_mut().enumerate() {
        *l = if shape == CUSTOM {
            custom[i]
        } else {
            shape_level(shape, i + 1)
        };
    }
    let energy = s.iter().map(|l| l * l).sum::<f32>().sqrt().max(1e-6);
    s.iter_mut().for_each(|l| *l /= energy);
    s
}

struct Voice {
    pitch: u8,
    vel: f32,
    age: u64,
    amp: Adsr,
    /// Seconds since note-on, advanced at control rate.
    time: f32,
    /// Partials in use: under the count and below Nyquist.
    count: usize,
    /// Level normalisation, fixed from the spectrum at note-on.
    norm: f32,
    /// Quadrature oscillators: (cos, sin) rotated by (rc, rs) every sample.
    re: [f32; PARTIALS],
    im: [f32; PARTIALS],
    rc: [f32; PARTIALS],
    rs: [f32; PARTIALS],
    /// Current level and its per-sample ramp towards the next control-rate target.
    g: [f32; PARTIALS],
    dg: [f32; PARTIALS],
    log2k: [f32; PARTIALS],
    log2hz: [f32; PARTIALS],
    /// Fading out after being stolen (only in a tail slot).
    fade: StealFade,
}

/// Which tail slot a newly stolen voice takes: a silent one, else the one furthest faded.
fn tail_rank(v: &Voice) -> f32 {
    if v.amp.is_active() {
        v.fade.progress()
    } else {
        2.0
    }
}

pub struct Additive {
    sr: f32,
    voices: Vec<Voice>,
    /// Voices a note may take (the live cap, see [`Instrument::set_voice_limit`]).
    voice_limit: usize,
    clock: u64,
    countdown: usize,
    shape: usize,
    atk_shape: usize,
    custom: [f32; PARTIALS],
    base: [f32; PARTIALS],
    atk: [f32; PARTIALS],
    partials: usize,
    brightness: f32,
    odd_even: f32,
    stretch: f32,
    spread: f32,
    groups: [f32; 8],
    formant: f32,
    formant_hz: f32,
    formant_width: f32,
    lfo_formant: f32,
    lfo_rate: f32,
    lfo_phase: f32,
    hi_decay: f32,
    atk_amount: f32,
    morph_time: f32,
    vel_bright: f32,
    adsr: [f32; 4],
    vel_sens: f32,
    gain: f32,
}

impl Additive {
    pub fn new(sample_rate: f32) -> Self {
        let voices = (0..VOICES + TAILS)
            .map(|_| Voice {
                pitch: 0,
                vel: 0.0,
                age: 0,
                amp: Adsr::default(),
                time: 0.0,
                count: 0,
                norm: 0.0,
                re: [0.0; PARTIALS],
                im: [0.0; PARTIALS],
                rc: [1.0; PARTIALS],
                rs: [0.0; PARTIALS],
                g: [0.0; PARTIALS],
                dg: [0.0; PARTIALS],
                log2k: [0.0; PARTIALS],
                log2hz: [0.0; PARTIALS],
                fade: StealFade::default(),
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            voices,
            voice_limit: VOICES,
            clock: 0,
            countdown: 0,
            shape: 0,
            atk_shape: 0,
            custom: parse_partials(""),
            base: [0.0; PARTIALS],
            atk: [0.0; PARTIALS],
            partials: 48,
            brightness: 0.0,
            odd_even: 0.0,
            stretch: 0.0,
            spread: 0.0,
            groups: [1.0; 8],
            formant: 0.0,
            formant_hz: 1_200.0,
            formant_width: 1.0,
            lfo_formant: 0.0,
            lfo_rate: 0.3,
            lfo_phase: 0.0,
            hi_decay: 0.0,
            atk_amount: 0.0,
            morph_time: 0.3,
            vel_bright: 0.0,
            adsr: [0.01, 0.6, 0.8, 0.5],
            vel_sens: 0.6,
            gain: 1.0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    /// Recompute voice `vi`'s partial-level targets and ramps for the next `CHUNK` samples.
    fn update_levels(&mut self, vi: usize, lfo: f32) {
        let dt = CHUNK as f32 / self.sr;
        let centre = self.formant_hz.log2() + lfo * self.lfo_formant * 2.0;
        let inv_width = 1.0 / self.formant_width;
        let v = &mut self.voices[vi];
        let first = v.time == 0.0;
        let morph = if self.atk_amount > 0.0 {
            self.atk_amount * (-v.time / self.morph_time).exp()
        } else {
            0.0
        };
        let tilt = 1.5 * (self.brightness + self.vel_bright * (v.vel - 1.0));
        // High partials die faster: at full, about -27 dB/s more per octave of partial number.
        let fall = tilt - v.time * self.hi_decay * 4.5;
        let (odd_gain, even_gain) = (1.0 - self.odd_even.max(0.0), 1.0 + self.odd_even.min(0.0));
        let mut energy = 0.0;
        let mut target = [0.0f32; PARTIALS];
        for (k, t) in target.iter_mut().enumerate().take(v.count) {
            let parity = if k == 0 {
                1.0
            } else if k % 2 == 0 {
                odd_gain
            } else {
                even_gain
            };
            let level = self.base[k] + (self.atk[k] - self.base[k]) * morph;
            let tilt_gain = (v.log2k[k] * fall).exp2();
            let d = (v.log2hz[k] - centre) * inv_width;
            let formant = 1.0 - 0.8 * self.formant + 3.0 * self.formant * (-d * d).exp();
            let l = level * self.groups[group_of(k + 1)] * parity * tilt_gain * formant;
            energy += l * l;
            *t = l;
        }
        if first {
            // Fixed from the first spectrum, so decays and sweeps are heard as level changes.
            v.norm = 0.2 / energy.max(0.02).sqrt();
        }
        let inv = 1.0 / CHUNK as f32;
        let norm = v.norm;
        for (dg, (t, g)) in v.dg.iter_mut().zip(target.iter().zip(&v.g)).take(v.count) {
            *dg = (t * norm - g) * inv;
        }
        // Keep the rotators on the unit circle.
        for k in 0..v.count {
            let m = 1.5 - 0.5 * (v.re[k] * v.re[k] + v.im[k] * v.im[k]);
            v.re[k] *= m;
            v.im[k] *= m;
        }
        v.time += dt;
    }

    fn update_envs(&mut self) {
        let [a, d, s, r] = self.adsr;
        for v in &mut self.voices {
            v.amp.set(a, d, s, r, self.sr);
        }
    }
}

impl Instrument for Additive {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_data(&mut self, key: &str, value: &str) {
        if key == PARTIALS_KEY {
            self.custom = parse_partials(value);
            self.base = spectrum(self.shape, &self.custom);
            self.atk = spectrum(self.atk_shape, &self.custom);
        }
    }

    fn set_param(&mut self, id: &str, value: f32) {
        if let Some(i) = GROUP_IDS.iter().position(|&g| g == id) {
            self.groups[i] = value.clamp(0.0, 1.0);
            return;
        }
        let choice = |v: f32| (v.round().max(0.0) as usize).min(SHAPES.len() - 1);
        match id {
            "shape" => {
                self.shape = choice(value);
                self.base = spectrum(self.shape, &self.custom);
            }
            "atk_shape" => {
                self.atk_shape = choice(value);
                self.atk = spectrum(self.atk_shape, &self.custom);
            }
            "partials" => self.partials = (value.round() as usize).clamp(1, PARTIALS),
            "brightness" => self.brightness = value,
            "odd_even" => self.odd_even = value.clamp(-1.0, 1.0),
            "stretch" => self.stretch = value.clamp(0.0, 1.0),
            "spread" => self.spread = value.clamp(0.0, 1.0),
            "formant" => self.formant = value.clamp(0.0, 1.0),
            "formant_hz" => self.formant_hz = value.max(20.0),
            "formant_width" => self.formant_width = value.max(0.05),
            "lfo_formant" => self.lfo_formant = value,
            "lfo_rate" => self.lfo_rate = value,
            "hi_decay" => self.hi_decay = value.max(0.0),
            "atk_amount" => self.atk_amount = value.clamp(0.0, 1.0),
            "morph_time" => self.morph_time = value.max(0.005),
            "vel_bright" => self.vel_bright = value,
            "attack" => self.adsr[0] = value,
            "decay" => self.adsr[1] = value,
            "sustain" => self.adsr[2] = value,
            "release" => self.adsr[3] = value,
            "velocity" => self.vel_sens = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
            _ => return,
        }
        self.update_envs();
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        let limit = self.voice_limit;
        let i = self.voices[..limit]
            .iter()
            .position(|v| !v.amp.is_active())
            // The oldest voice of all: a cap lowered while notes sound must steal the oldest
            // note, not the oldest in the first `limit` slots.
            .unwrap_or_else(|| {
                (0..VOICES)
                    .filter(|&i| self.voices[i].amp.is_active())
                    .min_by_key(|&i| self.voices[i].age)
                    .unwrap_or(0)
            });
        if self.voices[i].amp.is_active() {
            // Stealing: the old note fades out in a tail slot (a free one, else the one
            // furthest along) and this note starts afresh where it was.
            let t = (VOICES..VOICES + TAILS)
                .max_by(|&a, &b| tail_rank(&self.voices[a]).total_cmp(&tail_rank(&self.voices[b])))
                .unwrap_or(VOICES);
            self.voices.swap(i, t);
            self.voices[t].fade.start(self.sr);
        }
        let f0 = midi_to_hz(pitch as f32);
        let inharm = self.stretch * self.stretch * 0.001;
        let nyquist = 0.45 * self.sr;
        let (sr, shape, partials) = (self.sr, self.shape, self.partials);
        let v = &mut self.voices[i];
        v.amp.reset();
        v.fade.clear();
        v.pitch = pitch;
        v.vel = velocity.clamp(0.0, 1.0);
        v.age = self.clock;
        v.time = 0.0;
        v.count = 0;
        for k in 0..partials {
            let kf = (k + 1) as f32;
            let hz = f0 * shape_ratio(shape, k + 1) * (1.0 + inharm * kf * kf).sqrt();
            // Ratios only rise with k, so the first partial past Nyquist ends the bank.
            if hz >= nyquist {
                break;
            }
            let w = TAU * hz / sr;
            v.rc[k] = w.cos();
            v.rs[k] = w.sin();
            // Schroeder phases keep the crest factor of a dense spectrum low.
            let phi = std::f32::consts::PI * kf * kf / PARTIALS as f32;
            v.re[k] = phi.cos();
            v.im[k] = phi.sin();
            v.g[k] = 0.0;
            v.dg[k] = 0.0;
            v.log2k[k] = kf.log2();
            v.log2hz[k] = hz.log2();
            v.count = k + 1;
        }
        let lfo = (TAU * self.lfo_phase).sin();
        self.update_levels(i, lfo);
        self.voices[i].amp.gate_on();
    }

    fn note_off(&mut self, pitch: u8) {
        for v in self.voices.iter_mut().filter(|v| v.pitch == pitch) {
            v.amp.gate_off();
        }
    }

    fn set_voice_limit(&mut self, limit: Option<usize>) -> bool {
        self.voice_limit = limit.map_or(VOICES, |n| n.clamp(1, VOICES));
        true
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.amp.gate_off();
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let mut start = 0;
        while start < n {
            if self.countdown == 0 {
                self.lfo_phase = (self.lfo_phase + self.lfo_rate * CHUNK as f32 / self.sr).fract();
                let lfo = (TAU * self.lfo_phase).sin();
                for vi in 0..self.voices.len() {
                    if self.voices[vi].amp.is_active() {
                        self.update_levels(vi, lfo);
                    }
                }
                self.countdown = CHUNK;
            }
            let len = (n - start).min(self.countdown);
            let narrow = 1.0 - self.spread;
            for v in self.voices.iter_mut().filter(|v| v.amp.is_active()) {
                // Odd partials lean left, even ones right.
                let mut odd = [0.0f32; CHUNK];
                let mut even = [0.0f32; CHUNK];
                for k in 0..v.count {
                    let out = if k % 2 == 0 { &mut odd } else { &mut even };
                    let (mut re, mut im, mut g) = (v.re[k], v.im[k], v.g[k]);
                    let (c, s, dg) = (v.rc[k], v.rs[k], v.dg[k]);
                    for o in out.iter_mut().take(len) {
                        *o += im * g;
                        let r = re * c - im * s;
                        im = re * s + im * c;
                        re = r;
                        g += dg;
                    }
                    v.re[k] = re;
                    v.im[k] = im;
                    v.g[k] = g;
                }
                let vel = 1.0 - self.vel_sens * (1.0 - v.vel);
                for i in 0..len {
                    let a = v.amp.next() * v.fade.next() * vel * self.gain;
                    left[start + i] += (odd[i] + even[i] * narrow) * a;
                    right[start + i] += (even[i] + odd[i] * narrow) * a;
                }
                if v.fade.is_done() {
                    v.amp.reset();
                    v.fade.clear();
                }
            }
            self.countdown -= len;
            start += len;
        }
    }
}

macro_rules! preset {
    ($name:literal, [$($tag:literal),*], $($id:ident: $v:expr),* $(,)?) => {
        Preset { name: $name, tags: &[$($tag),*], params: &[$((stringify!($id), $v)),*] }
    };
}

static PRESETS: &[Preset] = &[
    preset! {"K5 Glass Bell", ["bell", "k5", "80s", "digital", "bright"],
        shape: 4.0, hi_decay: 0.6, brightness: 0.1, atk_shape: 7.0, atk_amount: 0.7,
        morph_time: 0.15, attack: 0.002, decay: 3.0, sustain: 0.0, release: 1.5, spread: 0.6,
    },
    preset! {"Fairlight Choir", ["choir", "vocal", "fairlight", "80s", "pad"],
        shape: 5.0, formant: 0.7, formant_hz: 800.0, formant_width: 0.8, lfo_formant: 0.15,
        lfo_rate: 0.4, hi_decay: 0.0, attack: 0.35, sustain: 0.9, release: 1.2, spread: 0.5,
    },
    preset! {"Additive Strings", ["strings", "pad", "warm", "k5"],
        shape: 0.0, brightness: -0.35, h17_64: 0.4, hi_decay: 0.0, formant: 0.3,
        formant_hz: 2_500.0, formant_width: 1.5, lfo_formant: 0.1, lfo_rate: 5.0, attack: 0.5,
        release: 1.0, spread: 0.7,
    },
    preset! {"Hollow Clarinet", ["woodwind", "lead", "hollow", "mellow"],
        shape: 6.0, brightness: -0.3, partials: 24.0, hi_decay: 0.0, attack: 0.04, sustain: 0.9,
        release: 0.2, spread: 0.1,
    },
    preset! {"Drawbar Partials", ["organ", "keys", "classic"],
        shape: 3.0, brightness: 0.0, hi_decay: 0.0, vel_bright: 0.0, velocity: 0.0, attack: 0.003,
        sustain: 1.0, release: 0.08,
    },
    preset! {"Digital Piano", ["keys", "piano", "k5", "80s", "percussive"],
        shape: 0.0, stretch: 0.4, hi_decay: 0.8, brightness: 0.1, atk_shape: 1.0, atk_amount: 0.5,
        morph_time: 0.08, vel_bright: 0.8, attack: 0.002, decay: 2.5, sustain: 0.0, release: 0.4,
    },
    preset! {"Wah Formant", ["lead", "vocal", "sweep", "funky"],
        shape: 0.0, brightness: 0.2, formant: 1.0, formant_hz: 900.0, formant_width: 0.5,
        lfo_formant: 0.6, lfo_rate: 2.0, hi_decay: 0.0, sustain: 0.9, release: 0.2,
    },
    preset! {"Square Pluck", ["pluck", "bass", "digital", "percussive"],
        shape: 1.0, hi_decay: 1.0, brightness: 0.2, vel_bright: 0.6, attack: 0.001, decay: 0.5,
        sustain: 0.0, release: 0.15, spread: 0.0, gain: -2.0,
    },
    preset! {"Tubular Chime", ["bell", "chime", "metallic", "ambient"],
        shape: 7.0, partials: 20.0, hi_decay: 0.4, brightness: -0.1, attack: 0.001, decay: 5.0,
        sustain: 0.0, release: 3.0, spread: 0.8,
    },
    preset! {"Even Flute", ["flute", "soft", "pure", "airy"],
        shape: 2.0, odd_even: -0.4, brightness: -0.2, partials: 12.0, hi_decay: 0.0, attack: 0.08,
        sustain: 0.85, release: 0.3, lfo_formant: 0.05, lfo_rate: 5.0,
    },
    preset! {"Brass Morph", ["brass", "lead", "80s", "bright"],
        shape: 0.0, brightness: -0.6, atk_shape: 2.0, atk_amount: 0.8, morph_time: 0.25,
        formant: 0.4, formant_hz: 1_400.0, hi_decay: 0.0, vel_bright: 0.7, attack: 0.06,
        sustain: 0.8, release: 0.25,
    },
    preset! {"Upper Harmonics", ["pad", "glassy", "ambient", "k5"],
        shape: 0.0, brightness: 0.3, h1: 0.3, h2: 0.0, h3: 0.2, h4: 0.6, h5_6: 0.3, h7_8: 1.0,
        h9_16: 0.5, h17_64: 0.2, hi_decay: 0.0, formant: 0.5, formant_hz: 3_000.0,
        lfo_formant: 0.3, lfo_rate: 0.2, attack: 1.2, release: 2.0, spread: 1.0,
    },
    preset! {"Gamelan", ["bell", "metallic", "world", "percussive"],
        shape: 4.0, stretch: 0.8, partials: 16.0, hi_decay: 0.5, attack: 0.001, decay: 2.0,
        sustain: 0.0, release: 1.0, spread: 0.5,
    },
    preset! {"Ooh Pad", ["vocal", "pad", "choir", "soft"],
        shape: 5.0, brightness: -0.5, formant: 0.8, formant_hz: 400.0, formant_width: 0.6,
        lfo_formant: 0.08, lfo_rate: 0.25, hi_decay: 0.0, attack: 0.8, release: 1.5, spread: 0.6,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stolen_voice_fades_out_while_the_new_note_starts_afresh() {
        let mut s = Additive::new(48_000.0);
        for p in 0..VOICES as u8 {
            s.note_on(40 + p, 0.8);
        }
        peak(&mut s, 4_800);
        s.note_on(70, 0.8);
        let tail = (VOICES..VOICES + TAILS)
            .find(|&t| s.voices[t].fade.is_fading())
            .expect("a fading tail");
        assert_eq!((s.voices[tail].pitch, s.voices[0].pitch), (40, 70));
        peak(&mut s, 480);
        assert!(!s.voices[tail].amp.is_active(), "gone after 10 ms");
        assert!(s.voices[..VOICES].iter().all(|v| v.amp.is_active()));
    }

    fn peak(s: &mut Additive, frames: usize) -> f32 {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        // Odd block sizes exercise control-rate updates that straddle blocks.
        for (cl, cr) in l.chunks_mut(100).zip(r.chunks_mut(100)) {
            s.render(cl, cr);
        }
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        l.iter().chain(&r).fold(0f32, |m, x| m.max(x.abs()))
    }

    #[test]
    fn presets_sound_in_range_skip_nyquist_and_release() {
        assert!((12..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            let mut s = Additive::new(48_000.0);
            for &(id, v) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!((p.min..=p.max).contains(&v), "{}: {id}={v}", preset.name);
                s.set_param(id, v);
            }
            for pitch in [48, 60, 64, 67] {
                s.note_on(pitch, 0.9);
            }
            let p = peak(&mut s, 4_800);
            assert!(p > 0.02 && p < 2.0, "{}: peak {p}", preset.name);
        }
        // A high note keeps only partials below Nyquist; release then falls silent.
        let mut s = Additive::new(48_000.0);
        s.set_param("release", 0.05);
        s.note_on(108, 1.0);
        let v = s.voices.iter().find(|v| v.amp.is_active()).unwrap();
        assert!(v.count >= 1 && v.count < 6, "partials {}", v.count);
        assert!(peak(&mut s, 4_800) > 0.02);
        s.note_off(108);
        peak(&mut s, 9_600);
        assert!(peak(&mut s, 2_400) < 1e-3);
        // Custom partials: junk reads as 0, an empty table still sounds, and drawn levels play.
        let p = parse_partials("1, x, NaN, 2 0.5");
        assert_eq!(&p[..5], &[1.0, 0.0, 0.0, 1.0, 0.5]);
        assert!(parse_partials("").iter().all(|l| *l > 0.0));
        let mut s = Additive::new(48_000.0);
        s.set_param("shape", CUSTOM as f32);
        s.set_data(PARTIALS_KEY, "0, 1");
        assert_eq!(s.base[0], 0.0);
        assert!((s.base[1] - 1.0).abs() < 1e-6, "one partial, unit energy");
        s.note_on(60, 1.0);
        assert!(peak(&mut s, 2_400) > 0.02);
    }
}
