//! Casio CZ-style phase-distortion synth. Each line is a DCO whose cosine is read through a
//! warped phase (the DCW sets how far it is bent, from a pure sine to saw, square, pulse, double
//! sine, saw-pulse or one of the three windowed resonance waves), then a DCA. Two lines: 1, 2,
//! 1+1' (line 1 doubled and detuned) or 1+2', with ring or noise modulation of line 2 as on the
//! CZ-1. The DCW has its own envelope, key follow and velocity; vibrato with delay.
//!
//! Aliasing is kept down cheaply: the warp is never steeper than a couple of samples per knee
//! and the resonance frequency is capped below Nyquist, both per note.

use studio_device::{midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit};
use studio_dsp::{math, Adsr, Rng, StealFade, TAU};

const WAVES: [&str; 8] = [
    "Saw",
    "Square",
    "Pulse",
    "Double Sine",
    "Saw-Pulse",
    "Reso Saw",
    "Reso Triangle",
    "Reso Trapezoid",
];
const LINES: [&str; 4] = ["1", "2", "1+1'", "1+2'"];
const MODS: [&str; 3] = ["Off", "Ring", "Noise"];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.cz",
    name: "CZ",
    role: DeviceRole::Instrument,
    category: "Phase Distortion",
    description: "Casio CZ-style phase-distortion synth: saw, square, pulse, double sine, \
                  saw-pulse and resonance waves bent by the DCW, two lines (1, 2, 1+1', 1+2') \
                  with ring or noise modulation, DCW and DCA envelopes per line, DCW key follow, \
                  line 2 detune, delayed vibrato and velocity.",
    params: &[
        ParamInfo::choice("line", "Line Select", &LINES, 2).group("Lines"),
        ParamInfo::choice("modulation", "Modulation", &MODS, 0).group("Lines"),
        ParamInfo::new("detune_oct", "Detune Octave", -2.0, 2.0, 0.0, Unit::Generic).group("Lines"),
        ParamInfo::new(
            "detune_note",
            "Detune Note",
            0.0,
            11.0,
            0.0,
            Unit::Semitones,
        )
        .group("Lines"),
        ParamInfo::new("detune_fine", "Detune Fine", 0.0, 50.0, 6.0, Unit::Cents).group("Lines"),
        ParamInfo::new("level2", "Line 2 Level", 0.0, 1.0, 1.0, Unit::Normal).group("Lines"),
        ParamInfo::choice("wave1", "Wave", &WAVES, 0).group("DCO 1"),
        ParamInfo::new("dcw1", "DCW", 0.0, 1.0, 0.2, Unit::Normal).group("DCW 1"),
        ParamInfo::new("dcw1_env", "Env Depth", 0.0, 1.0, 0.6, Unit::Normal).group("DCW 1"),
        ParamInfo::new("dcw1_attack", "Attack", 0.0, 10.0, 0.01, Unit::Seconds).group("DCW 1"),
        ParamInfo::new("dcw1_decay", "Decay", 0.0, 10.0, 0.6, Unit::Seconds).group("DCW 1"),
        ParamInfo::new("dcw1_sustain", "Sustain", 0.0, 1.0, 0.3, Unit::Normal).group("DCW 1"),
        ParamInfo::new("dcw1_release", "Release", 0.0, 10.0, 0.4, Unit::Seconds).group("DCW 1"),
        ParamInfo::new("dca1_attack", "Attack", 0.0, 10.0, 0.005, Unit::Seconds).group("DCA 1"),
        ParamInfo::new("dca1_decay", "Decay", 0.0, 10.0, 0.8, Unit::Seconds).group("DCA 1"),
        ParamInfo::new("dca1_sustain", "Sustain", 0.0, 1.0, 0.7, Unit::Normal).group("DCA 1"),
        ParamInfo::new("dca1_release", "Release", 0.0, 10.0, 0.4, Unit::Seconds).group("DCA 1"),
        ParamInfo::choice("wave2", "Wave", &WAVES, 1).group("DCO 2"),
        ParamInfo::new("dcw2", "DCW", 0.0, 1.0, 0.1, Unit::Normal).group("DCW 2"),
        ParamInfo::new("dcw2_env", "Env Depth", 0.0, 1.0, 0.5, Unit::Normal).group("DCW 2"),
        ParamInfo::new("dcw2_attack", "Attack", 0.0, 10.0, 0.01, Unit::Seconds).group("DCW 2"),
        ParamInfo::new("dcw2_decay", "Decay", 0.0, 10.0, 0.6, Unit::Seconds).group("DCW 2"),
        ParamInfo::new("dcw2_sustain", "Sustain", 0.0, 1.0, 0.3, Unit::Normal).group("DCW 2"),
        ParamInfo::new("dcw2_release", "Release", 0.0, 10.0, 0.4, Unit::Seconds).group("DCW 2"),
        ParamInfo::new("dca2_attack", "Attack", 0.0, 10.0, 0.005, Unit::Seconds).group("DCA 2"),
        ParamInfo::new("dca2_decay", "Decay", 0.0, 10.0, 0.8, Unit::Seconds).group("DCA 2"),
        ParamInfo::new("dca2_sustain", "Sustain", 0.0, 1.0, 0.7, Unit::Normal).group("DCA 2"),
        ParamInfo::new("dca2_release", "Release", 0.0, 10.0, 0.4, Unit::Seconds).group("DCA 2"),
        ParamInfo::new("key_follow", "DCW Key Follow", 0.0, 1.0, 0.3, Unit::Normal).group("DCW"),
        ParamInfo::new("vel_dcw", "Velocity > DCW", 0.0, 1.0, 0.4, Unit::Normal).group("DCW"),
        ParamInfo::new("vib_rate", "Rate", 0.5, 12.0, 5.0, Unit::Hz).group("Vibrato"),
        ParamInfo::new("vib_depth", "Depth", 0.0, 50.0, 0.0, Unit::Cents).group("Vibrato"),
        ParamInfo::new("vib_delay", "Delay", 0.0, 3.0, 0.3, Unit::Seconds).group("Vibrato"),
        ParamInfo::new("vel_amp", "Velocity > DCA", 0.0, 1.0, 0.5, Unit::Normal).group("Amp"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, -12.0, Unit::Db).group("Amp"),
    ],
};

/// One DCO sample: `wave` read at phase `x` 0..1 with distortion `d` 0..1. `smin` is the
/// narrowest warp segment (as a fraction of the cycle) and `kmax` the highest resonance multiple
/// this note may use without aliasing.
#[inline]
fn dco(wave: usize, x: f32, d: f32, smin: f32, kmax: f32) -> f32 {
    // Width of the steep part of the warp: 1 is undistorted.
    let s = (1.0 - 0.98 * d).max(smin);
    let saw = |u: f32| {
        let m = 0.5 * s;
        if u < m {
            0.5 * u / m
        } else {
            0.5 + 0.5 * (u - m) / (1.0 - m)
        }
    };
    let y = match wave {
        0 => saw(x),
        1 => {
            let (h, base) = if x < 0.5 {
                (2.0 * x, 0.0)
            } else {
                (2.0 * x - 1.0, 0.5)
            };
            base + 0.5 * (h / s).min(1.0)
        }
        2 => (x / s).min(1.0),
        3 => {
            if x < 0.5 {
                x + d * x
            } else {
                x + d * (x - 1.0)
            }
        }
        4 => {
            if x < 0.5 {
                0.5 * saw(2.0 * x)
            } else {
                0.5 + 0.5 * ((2.0 * x - 1.0) / s).min(1.0)
            }
        }
        _ => {
            // Resonance: a cosine at k times the pitch under a window that falls to zero at the
            // cycle's end. Written as (1 - cos) so each cycle starts and ends at 0: no click.
            let k = (1.0 + 15.0 * d).min(kmax);
            let c = 1.0 - (TAU * k * x).cos();
            let (w, mean) = match wave {
                5 => (1.0 - x, 0.5),
                6 => (1.0 - (2.0 * x - 1.0).abs(), 0.5),
                _ => ((2.0 - 2.0 * x).min(1.0), 0.75),
            };
            return 0.7 * (c * w - mean);
        }
    };
    (TAU * y).cos()
}

const VOICES: usize = 8;
/// Spare slots where stolen voices fade out (see [`StealFade`]).
const TAILS: usize = 2;
const CHUNK: usize = 32;

struct Voice {
    pitch: u8,
    vel: f32,
    age: u64,
    held: u32,
    phase: [f32; 2],
    dcw: [Adsr; 2],
    dca: [Adsr; 2],
    dc: (f32, f32),
    /// Fading out after being stolen (only in a tail slot).
    fade: StealFade,
}

impl Voice {
    fn active(&self) -> bool {
        self.dca[0].is_active() || self.dca[1].is_active()
    }

    /// Silent, envelopes and phases from zero.
    fn reset(&mut self) {
        for e in self.dcw.iter_mut().chain(self.dca.iter_mut()) {
            e.reset();
        }
        self.phase = [0.0; 2];
        self.dc = (0.0, 0.0);
        self.fade.clear();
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

/// Settings of one line.
#[derive(Clone, Copy)]
struct Line {
    wave: usize,
    dcw: f32,
    dcw_env: f32,
    /// DCW then DCA envelope, each attack, decay, sustain, release.
    env: [[f32; 4]; 2],
}

pub struct Cz {
    sr: f32,
    voices: Vec<Voice>,
    lines: [Line; 2],
    line: usize,
    modulation: usize,
    detune: (f32, f32, f32),
    level2: f32,
    key_follow: f32,
    vel_dcw: f32,
    vel_amp: f32,
    vib: (f32, f32, f32),
    vib_phase: f32,
    gain: f32,
    rng: Rng,
    clock: u64,
}

impl Cz {
    pub fn new(sample_rate: f32) -> Self {
        let voices = (0..VOICES + TAILS)
            .map(|_| Voice {
                pitch: 0,
                vel: 0.0,
                age: 0,
                held: 0,
                phase: [0.0; 2],
                dcw: Default::default(),
                dca: Default::default(),
                dc: (0.0, 0.0),
                fade: StealFade::default(),
            })
            .collect();
        let line = |wave, dcw, dcw_env| Line {
            wave,
            dcw,
            dcw_env,
            env: [[0.01, 0.6, 0.3, 0.4], [0.005, 0.8, 0.7, 0.4]],
        };
        let mut s = Self {
            sr: sample_rate,
            voices,
            lines: [line(0, 0.2, 0.6), line(1, 0.1, 0.5)],
            line: 2,
            modulation: 0,
            detune: (0.0, 0.0, 6.0),
            level2: 1.0,
            key_follow: 0.3,
            vel_dcw: 0.4,
            vel_amp: 0.5,
            vib: (5.0, 0.0, 0.3),
            vib_phase: 0.0,
            gain: studio_device::db_to_gain(-12.0),
            rng: Rng::new(0x5eed_c2c2),
            clock: 0,
        };
        s.update_envs();
        s
    }

    /// The settings line 2 plays with: line 1's in 1+1'.
    fn line2(&self) -> Line {
        self.lines[if self.line == 2 { 0 } else { 1 }]
    }

    fn update_envs(&mut self) {
        let sets = [self.lines[0], self.line2()];
        for v in &mut self.voices {
            for (i, l) in sets.iter().enumerate() {
                let [a, d, s, r] = l.env[0];
                v.dcw[i].set(a, d, s, r, self.sr);
                let [a, d, s, r] = l.env[1];
                v.dca[i].set(a, d, s, r, self.sr);
            }
        }
    }
}

impl Instrument for Cz {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let choice = |n: usize| (value.round().max(0.0) as usize).min(n - 1);
        match id {
            "line" => self.line = choice(LINES.len()),
            "modulation" => self.modulation = choice(MODS.len()),
            "detune_oct" => self.detune.0 = value.round(),
            "detune_note" => self.detune.1 = value.round(),
            "detune_fine" => self.detune.2 = value,
            "level2" => self.level2 = value.clamp(0.0, 1.0),
            "key_follow" => self.key_follow = value.clamp(0.0, 1.0),
            "vel_dcw" => self.vel_dcw = value.clamp(0.0, 1.0),
            "vel_amp" => self.vel_amp = value.clamp(0.0, 1.0),
            "vib_rate" => self.vib.0 = value,
            "vib_depth" => self.vib.1 = value,
            "vib_delay" => self.vib.2 = value,
            "gain" => self.gain = studio_device::db_to_gain(value),
            _ => {
                // Per-line ids: wave1, dcw2, dcw1_env, dca2_release, ...
                let at = id.find(|c: char| c.is_ascii_digit()).unwrap_or(id.len());
                let (head, tail) = id.split_at(at);
                let (i, rest) = match tail.split_at_checked(1) {
                    Some(("1", r)) => (0, r),
                    Some(("2", r)) => (1, r),
                    _ => return,
                };
                let l = &mut self.lines[i];
                let stages = ["_attack", "_decay", "_sustain", "_release"];
                let stage = |s: &str| stages.iter().position(|x| *x == s);
                match (head, rest) {
                    ("wave", "") => l.wave = choice(WAVES.len()),
                    ("dcw", "") => l.dcw = value.clamp(0.0, 1.0),
                    ("dcw", "_env") => l.dcw_env = value.clamp(0.0, 1.0),
                    ("dcw", s) | ("dca", s) => match stage(s) {
                        Some(k) => l.env[usize::from(head == "dca")][k] = value,
                        None => return,
                    },
                    _ => return,
                }
            }
        }
        self.update_envs();
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        let i = self.voices[..VOICES]
            .iter()
            .position(|v| !v.active())
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        if self.voices[i].active() {
            // Stealing: the old note fades out in a tail slot (a free one, else the one
            // furthest along) and this note starts afresh where it was.
            let t = (VOICES..VOICES + TAILS)
                .max_by(|&a, &b| {
                    self.voices[a]
                        .tail_rank()
                        .total_cmp(&self.voices[b].tail_rank())
                })
                .unwrap_or(VOICES);
            self.voices.swap(i, t);
            self.voices[t].fade.start(self.sr);
        }
        let v = &mut self.voices[i];
        if !v.active() || v.fade.is_fading() {
            v.reset();
        }
        v.pitch = pitch;
        v.vel = velocity.clamp(0.0, 1.0);
        v.age = self.clock;
        v.held = 0;
        for e in v.dcw.iter_mut().chain(v.dca.iter_mut()) {
            e.gate_on();
        }
    }

    fn note_off(&mut self, pitch: u8) {
        for v in self.voices.iter_mut().filter(|v| v.pitch == pitch) {
            for e in v.dcw.iter_mut().chain(v.dca.iter_mut()) {
                e.gate_off();
            }
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            for e in v.dcw.iter_mut().chain(v.dca.iter_mut()) {
                e.gate_off();
            }
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let sr = self.sr;
        let mut voices = std::mem::take(&mut self.voices);
        let (l1, l2) = (self.lines[0], self.line2());
        let (use1, use2, both) = (self.line != 1, self.line != 0, self.line >= 2);
        let level2 = if self.line == 2 { 1.0 } else { self.level2 };
        let mix = if both { 0.3 } else { 0.5 };
        let modulation = if both { self.modulation } else { 0 };
        let offset2 = 12.0 * self.detune.0 + self.detune.1 + self.detune.2 / 100.0;
        let (rate, depth, delay) = self.vib;
        // DC blocker around 10 Hz.
        let pole = 1.0 - TAU * 10.0 / sr;
        for (l, r) in left.chunks_mut(CHUNK).zip(right.chunks_mut(CHUNK)) {
            let n = l.len();
            self.vib_phase = math::fract(self.vib_phase + rate * n as f32 / sr);
            let tri = 4.0 * (self.vib_phase - 0.5).abs() - 1.0;
            for v in voices.iter_mut().filter(|v| v.active()) {
                // Control rate: pitch, warp limits and scaling move once per chunk.
                let ramp = (v.held as f32 / (delay * sr).max(1.0)).min(1.0);
                v.held = v.held.saturating_add(n as u32);
                let p1 = v.pitch as f32 + depth / 100.0 * ramp * tri;
                let hz = [midi_to_hz(p1), midi_to_hz(p1 + offset2)];
                let inc = hz.map(|h| h / sr);
                let smin = hz.map(|h| (2.5 * h / sr).clamp(0.02, 1.0));
                let kmax = hz.map(|h| (0.4 * sr / h).max(1.0));
                let follow =
                    1.0 - self.key_follow * ((v.pitch as f32 - 36.0) / 60.0).clamp(0.0, 1.0);
                let scale = follow * (1.0 - self.vel_dcw * (1.0 - v.vel));
                let amp = (1.0 - self.vel_amp * (1.0 - v.vel)) * mix * self.gain;
                for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                    let e = [v.dcw[0].next(), v.dcw[1].next()];
                    let a = [v.dca[0].next(), v.dca[1].next()];
                    let d1 = ((l1.dcw + l1.dcw_env * e[0]) * scale).clamp(0.0, 1.0);
                    let d2 = ((l2.dcw + l2.dcw_env * e[1]) * scale).clamp(0.0, 1.0);
                    let o1 = dco(l1.wave, v.phase[0], d1, smin[0], kmax[0]);
                    let mut o2 = dco(l2.wave, v.phase[1], d2, smin[1], kmax[1]);
                    v.phase[0] = math::fract(v.phase[0] + inc[0]);
                    v.phase[1] = math::fract(v.phase[1] + inc[1]);
                    o2 *= match modulation {
                        1 => o1,
                        2 => self.rng.next_f32(),
                        _ => 1.0,
                    };
                    let mut x = 0.0;
                    if use1 {
                        x += o1 * a[0];
                    }
                    if use2 {
                        x += o2 * a[1] * level2;
                    }
                    let y = x - v.dc.0 + pole * v.dc.1;
                    v.dc = (x, y);
                    let s = y * amp * v.fade.next();
                    *l += s;
                    *r += s;
                }
                if v.fade.is_done() {
                    v.reset();
                }
            }
        }
        self.voices = voices;
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "CZ Brass",
        tags: &["brass", "cz", "80s", "classic"],
        params: &[
            ("line", 2.0),
            ("wave1", 0.0),
            ("dcw1", 0.05),
            ("dcw1_env", 0.8),
            ("dcw1_attack", 0.08),
            ("dcw1_decay", 0.5),
            ("dcw1_sustain", 0.6),
            ("dca1_attack", 0.03),
            ("dca1_sustain", 0.8),
            ("detune_fine", 8.0),
            ("vib_depth", 8.0),
            ("vib_delay", 0.4),
        ],
    },
    Preset {
        name: "Solid Bass",
        tags: &["bass", "cz", "punchy"],
        params: &[
            ("line", 3.0),
            ("wave1", 0.0),
            ("wave2", 1.0),
            ("detune_oct", -1.0),
            ("detune_fine", 0.0),
            ("dcw1", 0.0),
            ("dcw1_env", 0.9),
            ("dcw1_decay", 0.25),
            ("dcw1_sustain", 0.1),
            ("dcw2_env", 0.6),
            ("dcw2_decay", 0.3),
            ("dcw2_sustain", 0.0),
            ("dca1_sustain", 0.5),
            ("dca1_release", 0.1),
            ("dca2_release", 0.1),
            ("key_follow", 0.0),
        ],
    },
    Preset {
        name: "Ring Bells",
        tags: &["bell", "cz", "metallic", "ring"],
        params: &[
            ("line", 3.0),
            ("modulation", 1.0),
            ("wave1", 2.0),
            ("dcw1", 0.3),
            ("wave2", 3.0),
            ("detune_oct", 1.0),
            ("detune_note", 7.0),
            ("detune_fine", 30.0),
            ("dca1_decay", 3.0),
            ("dca1_sustain", 0.0),
            ("dca1_release", 2.0),
            ("dca2_decay", 2.0),
            ("dca2_sustain", 0.0),
            ("dca2_release", 1.5),
        ],
    },
    Preset {
        name: "Glass Pad",
        tags: &["pad", "cz", "soft", "80s"],
        params: &[
            ("line", 2.0),
            ("wave1", 3.0),
            ("dcw1", 0.3),
            ("dcw1_env", 0.4),
            ("dcw1_attack", 1.5),
            ("dcw1_decay", 2.0),
            ("dcw1_sustain", 0.5),
            ("dca1_attack", 1.0),
            ("dca1_sustain", 0.9),
            ("dca1_release", 2.0),
            ("detune_fine", 12.0),
            ("vib_depth", 6.0),
        ],
    },
    Preset {
        name: "Resonant Sweep",
        tags: &["sweep", "resonant", "cz", "lead"],
        params: &[
            ("line", 0.0),
            ("wave1", 5.0),
            ("dcw1", 0.0),
            ("dcw1_env", 1.0),
            ("dcw1_attack", 1.2),
            ("dcw1_decay", 1.5),
            ("dcw1_sustain", 0.2),
            ("dcw1_release", 0.8),
            ("dca1_sustain", 0.9),
        ],
    },
    Preset {
        name: "Reso Bass",
        tags: &["bass", "resonant", "cz", "acid"],
        params: &[
            ("line", 0.0),
            ("wave1", 7.0),
            ("dcw1", 0.05),
            ("dcw1_env", 0.8),
            ("dcw1_decay", 0.3),
            ("dcw1_sustain", 0.0),
            ("dca1_decay", 0.5),
            ("dca1_sustain", 0.6),
            ("dca1_release", 0.1),
            ("key_follow", 0.0),
        ],
    },
    Preset {
        name: "Triangle Reso Lead",
        tags: &["lead", "resonant", "cz", "vibrato"],
        params: &[
            ("line", 2.0),
            ("wave1", 6.0),
            ("dcw1", 0.3),
            ("dcw1_env", 0.4),
            ("detune_fine", 5.0),
            ("vib_rate", 5.5),
            ("vib_depth", 15.0),
            ("vib_delay", 0.3),
        ],
    },
    Preset {
        name: "Square Organ",
        tags: &["organ", "keys", "cz"],
        params: &[
            ("line", 3.0),
            ("wave1", 1.0),
            ("dcw1", 0.7),
            ("dcw1_env", 0.0),
            ("wave2", 1.0),
            ("dcw2", 0.4),
            ("dcw2_env", 0.0),
            ("detune_oct", 1.0),
            ("detune_fine", 0.0),
            ("level2", 0.6),
            ("dca1_sustain", 1.0),
            ("dca1_release", 0.05),
            ("dca2_sustain", 1.0),
            ("dca2_release", 0.05),
        ],
    },
    Preset {
        name: "Saw-Pulse Strings",
        tags: &["strings", "pad", "cz", "warm"],
        params: &[
            ("line", 2.0),
            ("wave1", 4.0),
            ("dcw1", 0.4),
            ("dcw1_env", 0.2),
            ("dca1_attack", 0.4),
            ("dca1_sustain", 0.9),
            ("dca1_release", 1.0),
            ("detune_fine", 10.0),
            ("vib_depth", 8.0),
        ],
    },
    Preset {
        name: "Noise Snare",
        tags: &["drum", "percussion", "cz", "noise"],
        params: &[
            ("line", 3.0),
            ("modulation", 2.0),
            ("wave1", 2.0),
            ("dcw1", 0.2),
            ("wave2", 0.0),
            ("dcw2", 0.6),
            ("dca1_decay", 0.15),
            ("dca1_sustain", 0.0),
            ("dca1_release", 0.1),
            ("dca2_decay", 0.25),
            ("dca2_sustain", 0.0),
            ("dca2_release", 0.15),
            // Short hits read quiet on a loudness meter; bring it up to the bank's level.
            ("gain", -6.0),
        ],
    },
    Preset {
        name: "Pluck Keys",
        tags: &["keys", "pluck", "cz", "bright"],
        params: &[
            ("line", 0.0),
            ("wave1", 0.0),
            ("dcw1", 0.0),
            ("dcw1_env", 0.9),
            ("dcw1_decay", 0.4),
            ("dcw1_sustain", 0.0),
            ("dca1_decay", 1.2),
            ("dca1_sustain", 0.0),
            ("dca1_release", 0.3),
            ("vel_dcw", 0.8),
        ],
    },
    Preset {
        name: "Funky Clav",
        tags: &["keys", "clav", "cz", "funk"],
        params: &[
            ("line", 0.0),
            ("wave1", 2.0),
            ("dcw1", 0.5),
            ("dcw1_env", 0.4),
            ("dcw1_decay", 0.2),
            ("dcw1_sustain", 0.0),
            ("dca1_decay", 0.4),
            ("dca1_sustain", 0.2),
            ("dca1_release", 0.1),
            ("key_follow", 0.6),
        ],
    },
    Preset {
        name: "Synth Choir",
        tags: &["choir", "pad", "vox", "cz"],
        params: &[
            ("line", 3.0),
            ("wave1", 3.0),
            ("dcw1", 0.2),
            ("wave2", 6.0),
            ("dcw2", 0.2),
            ("dcw2_env", 0.2),
            ("detune_fine", 8.0),
            ("level2", 0.5),
            ("dca1_attack", 0.8),
            ("dca1_release", 1.2),
            ("dca2_attack", 0.9),
            ("dca2_release", 1.2),
            ("vib_depth", 5.0),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stolen_voice_fades_out_while_the_new_note_starts_afresh() {
        let mut s = Cz::new(48_000.0);
        for p in 0..VOICES as u8 {
            s.note_on(48 + p, 0.8);
        }
        let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
        s.render(&mut l, &mut r);
        s.note_on(70, 0.8);
        let tail = (VOICES..VOICES + TAILS)
            .find(|&t| s.voices[t].fade.is_fading())
            .expect("a fading tail");
        assert_eq!((s.voices[tail].pitch, s.voices[0].pitch), (48, 70));
        let (mut l, mut r) = (vec![0.0; 480], vec![0.0; 480]);
        s.render(&mut l, &mut r);
        assert!(!s.voices[tail].active(), "gone after 10 ms");
        assert!(s.voices[..VOICES].iter().all(|v| v.active()));
    }

    #[test]
    fn every_preset_sounds_finite_and_under_full_scale() {
        for preset in PRESETS {
            let mut s = Cz::new(48_000.0);
            for (id, v) in preset.params {
                let info = INFO.params.iter().find(|i| i.id == *id);
                let info = info.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(
                    (info.min..=info.max).contains(v),
                    "{}: {id}={v}",
                    preset.name
                );
                s.set_param(id, *v);
            }
            s.note_on(60, 0.9);
            let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
            let mut peak = 0f32;
            for _ in 0..94 {
                l.fill(0.0);
                r.fill(0.0);
                s.render(&mut l, &mut r);
                assert!(l.iter().all(|x| x.is_finite()), "{}", preset.name);
                peak = l.iter().fold(peak, |m, x| m.max(x.abs()));
            }
            assert!(peak > 0.01 && peak < 1.0, "{} peak {peak}", preset.name);
        }
    }
}
