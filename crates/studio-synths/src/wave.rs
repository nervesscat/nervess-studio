//! PPG Wave-style wavetable synth: two oscillators reading 64-wave tables, the position swept by
//! an envelope and an LFO, stepped from wave to wave like the PPG (or crossfaded), an optional
//! 8-bit lo-fi read, a resonant low-pass (a 12 dB state-variable or an SSM2044-style 24 dB
//! ladder, as in the Wave 2.2/2.3) and two ADSRs. Tables are band-limited per octave and
//! built once per process.

use std::sync::OnceLock;

use studio_device::{midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit};
use studio_dsp::wavetable::WAVES;
use studio_dsp::{math, Adsr, Glide, Ladder, StealFade, Svf, Wavetable, TAU};

const LFO_SHAPES: [&str; 5] = ["Sine", "Triangle", "Saw", "Square", "S&H"];

const FILTERS: [&str; 2] = ["12 dB", "SSM 24 dB"];

const TABLES: [&str; 8] = [
    "Upper Waves",
    "PWM",
    "Vocal",
    "Sync Sweep",
    "Organ",
    "FM Digital",
    "Metallic",
    "Resonant",
];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.wave",
    name: "Wave",
    role: DeviceRole::Instrument,
    category: "Wavetable",
    description: "PPG-style wavetable synth: 8 tables of 64 waves, position swept by envelope and \
                  LFO, stepped (PPG) or smooth, 8-bit lo-fi read, second oscillator, resonant \
                  low-pass (12 dB or SSM-style 24 dB ladder), filter/position and amp envelopes.",
    params: &[
        ParamInfo::choice("table", "Table", &TABLES, 0).group("Wave"),
        ParamInfo::new("position", "Position", 0.0, 1.0, 0.2, Unit::Normal).group("Wave"),
        ParamInfo::new(
            "env_position",
            "Env > Position",
            -1.0,
            1.0,
            0.0,
            Unit::Generic,
        )
        .group("Wave"),
        ParamInfo::new(
            "lfo_position",
            "LFO > Position",
            0.0,
            1.0,
            0.0,
            Unit::Normal,
        )
        .group("Wave"),
        ParamInfo::new("lfo_rate", "LFO Rate", 0.05, 12.0, 0.5, Unit::Hz).group("Wave"),
        ParamInfo::choice("lfo_shape", "LFO Shape", &LFO_SHAPES, 0).group("LFO"),
        ParamInfo::new("lfo_delay", "LFO Delay", 0.0, 5.0, 0.0, Unit::Seconds).group("LFO"),
        ParamInfo::new("lfo_pitch", "LFO > Pitch", 0.0, 1.0, 0.0, Unit::Semitones).group("LFO"),
        ParamInfo::new("interpolate", "Interpolate", 0.0, 1.0, 0.0, Unit::Toggle).group("Wave"),
        ParamInfo::new("lofi", "Lo-fi 8-bit", 0.0, 1.0, 0.0, Unit::Toggle).group("Wave"),
        ParamInfo::new("osc2_mix", "Osc 2 Mix", 0.0, 1.0, 0.0, Unit::Normal).group("Osc 2"),
        ParamInfo::new("osc2_semi", "Osc 2 Semi", -24.0, 24.0, 0.0, Unit::Semitones).group("Osc 2"),
        ParamInfo::new("osc2_detune", "Osc 2 Detune", -50.0, 50.0, 7.0, Unit::Cents).group("Osc 2"),
        ParamInfo::new(
            "osc2_offset",
            "Osc 2 Position",
            -0.5,
            0.5,
            0.0,
            Unit::Generic,
        )
        .group("Osc 2"),
        ParamInfo::choice("filter_mode", "Filter", &FILTERS, 0).group("Filter"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 8_000.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.2, Unit::Normal).group("Filter"),
        ParamInfo::new("env_filter", "Env > Cutoff", -6.0, 6.0, 0.0, Unit::Generic).group("Filter"),
        ParamInfo::new("key_follow", "Key Follow", 0.0, 1.0, 0.5, Unit::Normal).group("Filter"),
        ParamInfo::new("mod_attack", "Attack", 0.0, 10.0, 0.01, Unit::Seconds).group("Mod Env"),
        ParamInfo::new("mod_decay", "Decay", 0.0, 10.0, 0.8, Unit::Seconds).group("Mod Env"),
        ParamInfo::new("mod_sustain", "Sustain", 0.0, 1.0, 0.3, Unit::Normal).group("Mod Env"),
        ParamInfo::new("mod_release", "Release", 0.0, 10.0, 0.5, Unit::Seconds).group("Mod Env"),
        ParamInfo::new("attack", "Attack", 0.0, 10.0, 0.005, Unit::Seconds).group("Amp"),
        ParamInfo::new("decay", "Decay", 0.0, 10.0, 0.5, Unit::Seconds).group("Amp"),
        ParamInfo::new("sustain", "Sustain", 0.0, 1.0, 0.8, Unit::Normal).group("Amp"),
        ParamInfo::new("release", "Release", 0.0, 10.0, 0.4, Unit::Seconds).group("Amp"),
        ParamInfo::new("velocity", "Velocity", 0.0, 1.0, 0.6, Unit::Normal).group("Amp"),
        ParamInfo::new(
            "vel_position",
            "Vel > Position",
            -1.0,
            1.0,
            0.0,
            Unit::Generic,
        )
        .group("Wave"),
        ParamInfo::new("spread", "Stereo Spread", 0.0, 1.0, 0.0, Unit::Normal).group("Amp"),
        ParamInfo::new("mono", "Mono Legato", 0.0, 1.0, 0.0, Unit::Toggle).group("Voice"),
        ParamInfo::new("glide", "Glide", 0.0, 2.0, 0.0, Unit::Seconds).group("Voice"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, -10.0, Unit::Db),
    ],
};

fn tables() -> &'static [Wavetable] {
    static T: OnceLock<Vec<Wavetable>> = OnceLock::new();
    T.get_or_init(|| (0..TABLES.len()).map(build).collect())
}

fn build(table: usize) -> Wavetable {
    let s = |x: f32, k: f32| (TAU * k * x).sin();
    match table {
        // Harmonics added one by one: sine to bright, buzzy additive saw.
        0 => Wavetable::from_fn(|p, x| {
            let n = 1.0 + p * 40.0;
            (1..=41)
                .map(|k| {
                    let k = k as f32;
                    let on = (n - k + 1.0).clamp(0.0, 1.0);
                    on * s(x, k) / k.powf(0.8)
                })
                .sum()
        }),
        // Pulse narrowing from square to a thin spike.
        1 => Wavetable::from_fn(|p, x| {
            let w = 0.5 - 0.47 * p;
            if x < w {
                1.0
            } else {
                -1.0
            }
        }),
        // A formant sweeping up through the harmonics: vowel-like.
        2 => Wavetable::from_fn(|p, x| {
            let f1 = 2.0 + p * 10.0;
            let f2 = 2.6 * f1;
            (1..=48)
                .map(|k| {
                    let kf = k as f32;
                    let a = (-((kf - f1) / 1.6).powi(2)).exp()
                        + 0.5 * (-((kf - f2) / 2.5).powi(2)).exp()
                        + 0.25 / kf;
                    a * s(x, kf)
                })
                .sum()
        }),
        // A hard-synced saw with the slave sweeping up.
        3 => Wavetable::from_fn(|p, x| {
            let r = 1.0 + p * 7.0;
            1.0 - 2.0 * (x * r).fract()
        }),
        // Drawbar registrations morphing from flute to full.
        4 => Wavetable::from_fn(|p, x| {
            let bars = [
                (1.0, 1.0),
                (2.0, 0.6 + 0.4 * p),
                (3.0, 0.8 * p),
                (4.0, 0.5 * p),
                (6.0, 0.6 * p * p),
                (8.0, 0.7 * p * p),
            ];
            bars.iter().map(|(k, a)| a * s(x, *k)).sum()
        }),
        // Phase modulation with a rising index: the 80s digital sweep.
        5 => Wavetable::from_fn(|p, x| (TAU * x + p * 8.0 * s(x, 2.0)).sin()),
        // Odd-ratio PM: clangorous, bell and metal.
        6 => Wavetable::from_fn(|p, x| (TAU * x + (0.5 + p * 6.0) * s(x, 5.0)).sin()),
        // A saw through a resonant peak that climbs the harmonics.
        _ => Wavetable::from_fn(|p, x| {
            let peak = 2.0 + p * 40.0;
            (1..=64)
                .map(|k| {
                    let kf = k as f32;
                    let a = (1.0 + 5.0 * (-((kf - peak) / 1.5).powi(2)).exp()) / kf;
                    a * s(x, kf)
                })
                .sum()
        }),
    }
}

const VOICES: usize = 8;
/// Spare slots where stolen voices fade out (see [`StealFade`]).
const TAILS: usize = 2;
const CHUNK: usize = 32;

struct Voice {
    pitch: u8,
    vel: f32,
    /// The note's raw velocity 0..1, for velocity to wave position.
    touch: f32,
    /// -1 (left) .. 1 (right), given at note on.
    pan: f32,
    /// The sounding pitch in semitones, gliding to `pitch` in mono mode.
    glide: Glide,
    /// Seconds since the note started, for the LFO's delayed fade-in.
    since: f32,
    age: u64,
    phase: [f32; 2],
    amp: Adsr,
    modenv: Adsr,
    mod_value: f32,
    filter: Svf,
    ladder: Ladder,
    /// Fading out after being stolen (only in a tail slot).
    fade: StealFade,
}

pub struct Wave {
    sr: f32,
    tables: &'static [Wavetable],
    voices: Vec<Voice>,
    table: usize,
    position: f32,
    env_position: f32,
    lfo: (f32, f32),
    lfo_phase: f32,
    lfo_shape: usize,
    lfo_delay: f32,
    lfo_pitch: f32,
    /// The held S&H value and the noise state it is drawn from.
    lfo_hold: f32,
    seed: u32,
    interpolate: bool,
    lofi: bool,
    osc2: (f32, f32, f32, f32),
    cutoff: f32,
    resonance: f32,
    ssm: bool,
    env_filter: f32,
    key_follow: f32,
    mod_adsr: [f32; 4],
    amp_adsr: [f32; 4],
    vel_sens: f32,
    vel_position: f32,
    spread: f32,
    mono: bool,
    glide_time: f32,
    /// Held keys in mono mode, oldest first: releasing the top key falls back to the one below.
    held: [u8; HELD],
    held_len: usize,
    gain: f32,
    clock: u64,
}

const HELD: usize = 16;

/// Which tail slot a newly stolen voice takes: a silent one, else the one furthest faded.
fn tail_rank(v: &Voice) -> f32 {
    if v.amp.is_active() {
        v.fade.progress()
    } else {
        2.0
    }
}

/// Pan slots handed out to successive notes, so a chord fans out across the field.
const PAN_SLOTS: [f32; 8] = [-1.0, 1.0, -0.5, 0.5, -0.75, 0.75, -0.25, 0.25];

impl Wave {
    pub fn new(sample_rate: f32) -> Self {
        let voices = (0..VOICES + TAILS)
            .map(|_| Voice {
                pitch: 0,
                vel: 0.0,
                touch: 0.0,
                pan: 0.0,
                glide: Glide::new(60.0),
                since: 0.0,
                age: 0,
                phase: [0.0; 2],
                amp: Adsr::default(),
                modenv: Adsr::default(),
                mod_value: 0.0,
                filter: Svf::default(),
                ladder: Ladder::new(sample_rate),
                fade: StealFade::default(),
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            tables: tables(),
            voices,
            table: 0,
            position: 0.2,
            env_position: 0.0,
            lfo: (0.5, 0.0),
            lfo_phase: 0.0,
            lfo_shape: 0,
            lfo_delay: 0.0,
            lfo_pitch: 0.0,
            lfo_hold: 0.0,
            seed: 0x1234_5678,
            interpolate: false,
            lofi: false,
            osc2: (0.0, 0.0, 7.0, 0.0),
            cutoff: 8_000.0,
            resonance: 0.2,
            ssm: false,
            env_filter: 0.0,
            key_follow: 0.5,
            mod_adsr: [0.01, 0.8, 0.3, 0.5],
            amp_adsr: [0.005, 0.5, 0.8, 0.4],
            vel_sens: 0.6,
            vel_position: 0.0,
            spread: 0.0,
            mono: false,
            glide_time: 0.0,
            held: [0; HELD],
            held_len: 0,
            gain: studio_device::db_to_gain(-10.0),
            clock: 0,
        };
        s.update_envs();
        s
    }

    fn update_envs(&mut self) {
        let [a, d, s, r] = self.amp_adsr;
        let [ma, md, ms, mr] = self.mod_adsr;
        for v in &mut self.voices {
            v.amp.set(a, d, s, r, self.sr);
            v.modenv.set(ma, md, ms, mr, self.sr);
        }
    }

    fn release_held(&mut self, pitch: u8) {
        if let Some(i) = self.held[..self.held_len].iter().position(|&p| p == pitch) {
            self.held.copy_within(i + 1..self.held_len, i);
            self.held_len -= 1;
        }
    }

    /// One oscillator sample at table `position` 0..1.
    #[inline]
    fn read(&self, t: &Wavetable, position: f32, mip: usize, phase: f32) -> f32 {
        let x = position.clamp(0.0, 1.0) * (WAVES - 1) as f32;
        let w = x as usize;
        if self.lofi {
            let y = t.read_nearest(math::round(x) as usize, mip, phase);
            return math::round(y * 127.0) / 127.0;
        }
        if !self.interpolate {
            return t.read(math::round(x) as usize, mip, phase);
        }
        let f = x - w as f32;
        let a = t.read(w, mip, phase);
        a + (t.read(w + 1, mip, phase) - a) * f
    }
}

impl Instrument for Wave {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "table" => self.table = (value.round().max(0.0) as usize).min(TABLES.len() - 1),
            "position" => self.position = value,
            "env_position" => self.env_position = value,
            "lfo_position" => self.lfo.1 = value,
            "lfo_rate" => self.lfo.0 = value,
            "lfo_shape" => {
                self.lfo_shape = (value.round().max(0.0) as usize).min(LFO_SHAPES.len() - 1)
            }
            "lfo_delay" => self.lfo_delay = value.max(0.0),
            "lfo_pitch" => self.lfo_pitch = value,
            "interpolate" => self.interpolate = value >= 0.5,
            "lofi" => self.lofi = value >= 0.5,
            "osc2_mix" => self.osc2.0 = value,
            "osc2_semi" => self.osc2.1 = value.round(),
            "osc2_detune" => self.osc2.2 = value,
            "osc2_offset" => self.osc2.3 = value,
            "cutoff" => self.cutoff = value,
            "resonance" => self.resonance = value,
            "filter_mode" => self.ssm = value >= 0.5,
            "env_filter" => self.env_filter = value,
            "key_follow" => self.key_follow = value,
            "mod_attack" => self.mod_adsr[0] = value,
            "mod_decay" => self.mod_adsr[1] = value,
            "mod_sustain" => self.mod_adsr[2] = value,
            "mod_release" => self.mod_adsr[3] = value,
            "attack" => self.amp_adsr[0] = value,
            "decay" => self.amp_adsr[1] = value,
            "sustain" => self.amp_adsr[2] = value,
            "release" => self.amp_adsr[3] = value,
            "velocity" => self.vel_sens = value.clamp(0.0, 1.0),
            "vel_position" => self.vel_position = value,
            "spread" => self.spread = value.clamp(0.0, 1.0),
            "mono" => {
                self.mono = value >= 0.5;
                self.held_len = 0;
            }
            "glide" => {
                self.glide_time = value.max(0.0);
                let rate = self.sr / CHUNK as f32;
                for v in &mut self.voices {
                    v.glide.set_time(self.glide_time, rate);
                }
            }
            "gain" => self.gain = studio_device::db_to_gain(value),
            _ => return,
        }
        self.update_envs();
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        if self.mono {
            self.release_held(pitch);
            if self.held_len == HELD {
                self.held.copy_within(1.., 0);
                self.held_len -= 1;
            }
            self.held[self.held_len] = pitch;
            self.held_len += 1;
            let v = &mut self.voices[0];
            let legato = self.held_len > 1 && v.amp.is_active();
            v.pitch = pitch;
            v.age = self.clock;
            if legato {
                v.glide.set_target(pitch as f32);
                return;
            }
            v.vel = (1.0 - self.vel_sens) + self.vel_sens * velocity;
            v.touch = velocity.clamp(0.0, 1.0);
            v.pan = 0.0;
            if v.amp.is_active() {
                v.glide.set_target(pitch as f32);
            } else {
                v.glide.jump(pitch as f32);
                v.phase = [0.0, 0.25];
                v.filter.reset();
                v.ladder.reset();
            }
            v.since = 0.0;
            v.amp.gate_on();
            v.modenv.gate_on();
            return;
        }
        let i = self.voices[..VOICES]
            .iter()
            .position(|v| !v.amp.is_active())
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        if self.voices[i].amp.is_active() {
            // Stealing: the old note fades out in a tail slot (the free one, else the one
            // furthest along its fade) and this note starts afresh where it was.
            let t = (VOICES..VOICES + TAILS)
                .max_by(|&a, &b| tail_rank(&self.voices[a]).total_cmp(&tail_rank(&self.voices[b])))
                .unwrap_or(VOICES);
            self.voices.swap(i, t);
            self.voices[t].fade.start(self.sr);
            let v = &mut self.voices[i];
            v.amp.reset();
            v.modenv.reset();
            v.fade.clear();
            v.mod_value = 0.0;
        }
        let v = &mut self.voices[i];
        v.pitch = pitch;
        v.vel = (1.0 - self.vel_sens) + self.vel_sens * velocity;
        v.touch = velocity.clamp(0.0, 1.0);
        v.pan = PAN_SLOTS[(self.clock % PAN_SLOTS.len() as u64) as usize];
        v.age = self.clock;
        v.glide.jump(pitch as f32);
        v.since = 0.0;
        if !v.amp.is_active() {
            v.phase = [0.0, 0.25];
            v.filter.reset();
            v.ladder.reset();
        }
        v.amp.gate_on();
        v.modenv.gate_on();
    }

    fn note_off(&mut self, pitch: u8) {
        if self.mono {
            let top = self.held_len.checked_sub(1).map(|i| self.held[i]);
            self.release_held(pitch);
            if top != Some(pitch) {
                return;
            }
            let v = &mut self.voices[0];
            match self.held_len.checked_sub(1).map(|i| self.held[i]) {
                // Back to the key still held, without retriggering.
                Some(prev) => {
                    v.pitch = prev;
                    v.glide.set_target(prev as f32);
                }
                None => {
                    v.amp.gate_off();
                    v.modenv.gate_off();
                }
            }
            return;
        }
        for v in self.voices.iter_mut().filter(|v| v.pitch == pitch) {
            v.amp.gate_off();
            v.modenv.gate_off();
        }
    }

    fn all_notes_off(&mut self) {
        self.held_len = 0;
        for v in &mut self.voices {
            v.amp.gate_off();
            v.modenv.gate_off();
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let sr = self.sr;
        let tables: &'static [Wavetable] = self.tables;
        let t = &tables[self.table];
        let mut voices = std::mem::take(&mut self.voices);
        let (mix2, semi2, detune2, offset2) = self.osc2;
        for (l, r) in left.chunks_mut(CHUNK).zip(right.chunks_mut(CHUNK)) {
            let n = l.len();
            let advanced = self.lfo_phase + self.lfo.0 * n as f32 / sr;
            if advanced >= 1.0 {
                self.seed = self
                    .seed
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223);
                self.lfo_hold = (self.seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0;
            }
            self.lfo_phase = advanced.fract();
            let ph = self.lfo_phase;
            // -1..1, whatever the shape.
            let wave = match self.lfo_shape {
                0 => (TAU * ph).sin(),
                1 => 1.0 - 4.0 * (ph - 0.5).abs(),
                2 => 2.0 * ph - 1.0,
                3 => {
                    if ph < 0.5 {
                        1.0
                    } else {
                        -1.0
                    }
                }
                _ => self.lfo_hold,
            };
            let dt = n as f32 / sr;
            for v in voices.iter_mut().filter(|v| v.amp.is_active()) {
                let fade = if self.lfo_delay > 0.0 {
                    (v.since / self.lfo_delay).min(1.0)
                } else {
                    1.0
                };
                v.since += dt;
                let lfo = self.lfo.1 * 0.5 * wave * fade;
                // Control rate: the wave position and filter move once per chunk.
                let pos = self.position
                    + self.env_position * v.mod_value
                    + self.vel_position * v.touch
                    + lfo;
                // Balance, not a pan law: at zero spread both sides stay at unity as before.
                let pan = v.pan * self.spread;
                let (gl, gr) = ((1.0 - pan).min(1.0), (1.0 + pan).min(1.0));
                let note = v.glide.next() + self.lfo_pitch * wave * fade;
                let hz1 = midi_to_hz(note);
                let hz2 = midi_to_hz(note + semi2 + detune2 / 100.0);
                let (inc1, inc2) = (hz1 / sr, hz2 / sr);
                let (mip1, mip2) = (Wavetable::mip_for(hz1, sr), Wavetable::mip_for(hz2, sr));
                let follow = 2f32.powf(self.key_follow * (note - 60.0) / 12.0);
                let cutoff = self.cutoff * follow * 2f32.powf(self.env_filter * v.mod_value);
                let cutoff = cutoff.min(sr * 0.45);
                if self.ssm {
                    // The SSM2044 sings well before it screams: keep it just under oscillation.
                    v.ladder.set(cutoff, self.resonance * 0.9);
                } else {
                    v.filter.set(cutoff, self.resonance, sr);
                }
                for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                    let mut x = self.read(t, pos, mip1, v.phase[0]);
                    if mix2 > 0.0 {
                        let y = self.read(t, pos + offset2, mip2, v.phase[1]);
                        x = x * (1.0 - 0.5 * mix2) + y * mix2 * 0.7;
                    }
                    v.phase[0] = math::fract(v.phase[0] + inc1);
                    v.phase[1] = math::fract(v.phase[1] + inc2);
                    v.mod_value = v.modenv.next();
                    let y = if self.ssm {
                        v.ladder.process(x)
                    } else {
                        v.filter.process(x).low
                    };
                    let s = y * v.amp.next() * v.fade.next() * v.vel * self.gain;
                    *l += s * gl;
                    *r += s * gr;
                }
                if v.fade.is_done() {
                    v.amp.reset();
                    v.modenv.reset();
                    v.fade.clear();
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
        name: "Digital Sweep Pad",
        tags: &["pad", "ppg", "80s", "digital", "sweep"],
        params: &[
            ("table", 0.0),
            ("position", 0.1),
            ("env_position", 0.7),
            ("mod_attack", 2.5),
            ("mod_decay", 3.0),
            ("mod_sustain", 0.5),
            ("osc2_mix", 0.6),
            ("osc2_detune", 9.0),
            ("attack", 0.8),
            ("release", 1.5),
            ("cutoff", 6_000.0),
            ("spread", 0.7),
        ],
    },
    Preset {
        name: "Glass Bells",
        tags: &["bell", "ppg", "80s", "digital", "bright"],
        params: &[
            ("table", 6.0),
            ("position", 0.6),
            ("env_position", -0.5),
            ("mod_decay", 1.5),
            ("mod_sustain", 0.0),
            ("decay", 2.5),
            ("sustain", 0.0),
            ("release", 1.5),
            ("osc2_mix", 0.4),
            ("osc2_semi", 12.0),
            ("spread", 0.5),
        ],
    },
    Preset {
        name: "Vocal Choir",
        tags: &["pad", "vox", "choir", "ppg", "80s"],
        params: &[
            ("table", 2.0),
            ("position", 0.3),
            ("lfo_position", 0.25),
            ("lfo_rate", 0.3),
            ("interpolate", 1.0),
            ("osc2_mix", 0.7),
            ("osc2_detune", 12.0),
            ("attack", 0.6),
            ("release", 1.2),
        ],
    },
    Preset {
        name: "Stepped Arp Lead",
        tags: &["lead", "arp", "ppg", "digital", "stepped"],
        params: &[
            ("table", 3.0),
            ("position", 0.0),
            ("env_position", 0.9),
            ("mod_decay", 0.4),
            ("mod_sustain", 0.0),
            ("decay", 0.4),
            ("sustain", 0.3),
            ("mono", 1.0),
            ("glide", 0.06),
        ],
    },
    Preset {
        name: "PWM Strings",
        tags: &["strings", "pad", "ppg", "80s", "warm"],
        params: &[
            ("table", 1.0),
            ("position", 0.3),
            ("lfo_position", 0.4),
            ("lfo_rate", 0.7),
            ("lfo_delay", 0.8),
            ("lfo_pitch", 0.1),
            ("interpolate", 1.0),
            ("osc2_mix", 0.6),
            ("osc2_detune", -8.0),
            ("cutoff", 4_000.0),
            ("attack", 0.4),
            ("release", 0.9),
        ],
    },
    Preset {
        name: "Wave Bass",
        tags: &["bass", "ppg", "digital", "punchy"],
        params: &[
            ("table", 7.0),
            ("position", 0.05),
            ("env_position", 0.4),
            ("mod_decay", 0.25),
            ("mod_sustain", 0.0),
            ("cutoff", 1_200.0),
            ("resonance", 0.4),
            ("env_filter", 2.5),
            ("decay", 0.4),
            ("sustain", 0.6),
            ("release", 0.1),
            ("osc2_mix", 0.5),
            ("osc2_semi", -12.0),
        ],
    },
    Preset {
        name: "FM Keys",
        tags: &["keys", "ppg", "80s", "digital", "bright"],
        params: &[
            ("table", 5.0),
            ("position", 0.5),
            ("env_position", -0.4),
            ("mod_decay", 0.8),
            ("mod_sustain", 0.1),
            ("decay", 1.2),
            ("sustain", 0.2),
            ("release", 0.5),
        ],
    },
    Preset {
        name: "Lo-fi Organ",
        tags: &["organ", "keys", "lofi", "ppg", "8bit"],
        params: &[
            ("table", 4.0),
            ("position", 0.7),
            ("lofi", 1.0),
            ("sustain", 1.0),
            ("release", 0.1),
            ("gain", -12.0),
        ],
    },
    Preset {
        name: "Resonant Sweep",
        tags: &["lead", "sweep", "ppg", "digital"],
        params: &[
            ("table", 7.0),
            ("position", 0.0),
            ("lfo_position", 0.8),
            ("lfo_rate", 0.2),
            ("osc2_mix", 0.3),
            ("osc2_offset", 0.2),
        ],
    },
    Preset {
        name: "Crunchy Lead",
        tags: &["lead", "lofi", "ppg", "gritty"],
        params: &[
            ("table", 0.0),
            ("position", 0.9),
            ("lofi", 1.0),
            ("osc2_mix", 0.5),
            ("osc2_detune", 15.0),
            ("cutoff", 5_000.0),
            ("resonance", 0.3),
        ],
    },
    Preset {
        name: "SSM Brass",
        tags: &["brass", "ppg", "80s", "analog-filter", "punchy"],
        params: &[
            ("table", 0.0),
            ("position", 0.75),
            ("filter_mode", 1.0),
            ("cutoff", 700.0),
            ("resonance", 0.25),
            ("env_filter", 3.0),
            ("mod_attack", 0.06),
            ("mod_decay", 0.6),
            ("mod_sustain", 0.4),
            ("osc2_mix", 0.6),
            ("osc2_detune", 6.0),
            ("attack", 0.04),
            ("sustain", 0.85),
            ("release", 0.3),
        ],
    },
    Preset {
        name: "Wave 2.3 Bass",
        tags: &["bass", "ppg", "80s", "analog-filter", "deep"],
        params: &[
            ("table", 1.0),
            ("position", 0.2),
            ("filter_mode", 1.0),
            ("cutoff", 300.0),
            ("resonance", 0.55),
            ("env_filter", 3.5),
            ("key_follow", 0.3),
            ("mod_decay", 0.3),
            ("mod_sustain", 0.0),
            ("osc2_mix", 0.5),
            ("osc2_semi", -12.0),
            ("decay", 0.5),
            ("sustain", 0.7),
            ("release", 0.08),
        ],
    },
    Preset {
        name: "Digital Harp",
        tags: &["pluck", "harp", "ppg", "digital", "stepped"],
        params: &[
            ("table", 5.0),
            ("position", 0.8),
            ("env_position", -0.8),
            ("mod_decay", 0.7),
            ("mod_sustain", 0.0),
            ("filter_mode", 1.0),
            ("cutoff", 2_500.0),
            ("env_filter", 2.0),
            ("vel_position", 0.3),
            ("spread", 0.4),
            ("decay", 1.8),
            ("sustain", 0.0),
            ("release", 1.0),
        ],
    },
    Preset {
        name: "Sync Stab",
        tags: &["stab", "lead", "ppg", "sync", "bright"],
        params: &[
            ("table", 3.0),
            ("position", 0.6),
            ("env_position", -0.6),
            ("mod_decay", 0.2),
            ("mod_sustain", 0.0),
            ("filter_mode", 1.0),
            ("cutoff", 1_800.0),
            ("resonance", 0.45),
            ("env_filter", 2.5),
            ("decay", 0.3),
            ("sustain", 0.0),
            ("release", 0.2),
        ],
    },
    Preset {
        name: "Dark Drone Pad",
        tags: &["pad", "dark", "ambient"],
        params: &[
            ("table", 7.0),
            ("position", 0.3),
            ("lfo_position", 0.3),
            ("lfo_rate", 0.1),
            ("interpolate", 1.0),
            ("osc2_mix", 0.6),
            ("osc2_semi", -12.0),
            ("osc2_detune", 5.0),
            ("cutoff", 1_500.0),
            ("resonance", 0.3),
            ("attack", 1.5),
            ("release", 2.5),
            ("gain", -3.0),
        ],
    },
    Preset {
        name: "Vocal Lead",
        tags: &["lead", "vocal", "80s"],
        params: &[
            ("table", 2.0),
            ("position", 0.6),
            ("lfo_position", 0.15),
            ("lfo_rate", 5.0),
            ("interpolate", 1.0),
            ("osc2_mix", 0.3),
            ("osc2_detune", 6.0),
            ("attack", 0.02),
            ("release", 0.25),
            ("gain", -10.0),
        ],
    },
    Preset {
        name: "Lo-fi PWM Lead",
        tags: &["lead", "lofi", "chiptune"],
        params: &[
            ("table", 1.0),
            ("position", 0.5),
            ("lofi", 1.0),
            ("lfo_position", 0.2),
            ("lfo_rate", 6.0),
            ("release", 0.1),
            ("gain", -15.0),
        ],
    },
    Preset {
        name: "Drifting Organ Pad",
        tags: &["pad", "organ", "soft", "ambient"],
        params: &[
            ("table", 4.0),
            ("position", 0.4),
            ("interpolate", 1.0),
            ("lfo_position", 0.6),
            ("lfo_rate", 0.15),
            ("osc2_mix", 0.5),
            ("osc2_semi", 12.0),
            ("osc2_offset", 0.25),
            ("cutoff", 3_500.0),
            ("attack", 0.5),
            ("release", 1.2),
            ("gain", -10.0),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(s: &mut Wave, blocks: usize) -> f32 {
        let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
        let mut p = 0f32;
        for _ in 0..blocks {
            l.fill(0.0);
            r.fill(0.0);
            s.render(&mut l, &mut r);
            assert!(l.iter().all(|x| x.is_finite()));
            p = l.iter().fold(p, |m, x| m.max(x.abs()));
        }
        p
    }

    #[test]
    fn a_chord_sounds_stays_in_range_and_releases() {
        let mut s = Wave::new(48_000.0);
        s.set_param("env_position", 0.8);
        for n in [48, 60, 64, 67] {
            s.note_on(n, 1.0);
        }
        let p = peak(&mut s, 2);
        assert!(p > 0.01 && p < 2.0, "peak {p}");
        for n in [48, 60, 64, 67] {
            s.note_off(n);
        }
        peak(&mut s, 20);
        assert!(peak(&mut s, 1) < 1e-3);
        for preset in PRESETS {
            let mut s = Wave::new(48_000.0);
            for (id, v) in preset.params {
                s.set_param(id, *v);
            }
            s.note_on(60, 1.0);
            let p = peak(&mut s, 2);
            assert!(p > 0.01 && p < 2.0, "{} peak {p}", preset.name);
        }
    }

    #[test]
    fn spread_fans_a_chord_out_and_velocity_moves_the_wave() {
        let render = |spread: f32, vel_position: f32, vel: f32| {
            let mut s = Wave::new(48_000.0);
            s.set_param("spread", spread);
            s.set_param("vel_position", vel_position);
            s.note_on(60, vel);
            s.note_on(67, vel);
            let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
            s.render(&mut l, &mut r);
            (l, r)
        };
        let diff = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f32>();
        let (l, r) = render(0.0, 0.0, 1.0);
        assert_eq!(l, r, "no spread stays mono");
        let (l2, r2) = render(1.0, 0.0, 1.0);
        assert!(diff(&l2, &r2) > 1.0, "full spread separates the channels");
        assert!(l2.iter().map(|x| x.abs()).fold(0.0, f32::max) > 0.01);
        let (soft, _) = render(0.0, 1.0, 0.2);
        let (hard, _) = render(0.0, 1.0, 1.0);
        let gain = 1.0 / (0.4 + 0.6 * 0.2);
        let soft: Vec<f32> = soft.iter().map(|x| x * gain).collect();
        assert!(diff(&soft, &hard) > 1.0, "velocity moves the wave position");
    }

    #[test]
    fn a_stolen_voice_fades_out_while_the_new_note_starts_afresh() {
        let mut s = Wave::new(48_000.0);
        for p in 0..VOICES as u8 {
            s.note_on(48 + p, 0.8);
        }
        peak(&mut s, 1);
        s.note_on(70, 0.8);
        // The oldest note moved to a tail slot, fading; the new one took its place.
        assert_eq!(s.voices[0].pitch, 70);
        let tail = (VOICES..VOICES + TAILS)
            .find(|&t| s.voices[t].fade.is_fading())
            .expect("a fading tail");
        assert_eq!(s.voices[tail].pitch, 48);
        let (mut l, mut r) = (vec![0.0; 480], vec![0.0; 480]);
        s.render(&mut l, &mut r);
        assert!(!s.voices[tail].amp.is_active(), "gone after 10 ms");
        assert!(s.voices[..VOICES].iter().all(|v| v.amp.is_active()));
    }

    #[test]
    fn mono_legato_glides_and_falls_back_to_the_held_key() {
        let mut s = Wave::new(48_000.0);
        s.set_param("mono", 1.0);
        s.set_param("glide", 0.1);
        s.note_on(60, 1.0);
        peak(&mut s, 1);
        s.note_on(72, 1.0);
        assert_eq!(s.voices.iter().filter(|v| v.amp.is_active()).count(), 1);
        let mut l = vec![0.0; 480];
        let mut r = vec![0.0; 480];
        s.render(&mut l, &mut r);
        let mid = s.voices[0].glide.value();
        assert!(mid > 60.0 && mid < 72.0, "gliding, at {mid}");
        peak(&mut s, 2);
        assert_eq!(s.voices[0].glide.value(), 72.0);
        s.note_off(72);
        assert!(s.voices[0].amp.is_active(), "60 is still held");
        peak(&mut s, 2);
        assert_eq!(s.voices[0].glide.value(), 60.0);
        s.note_off(60);
        peak(&mut s, 20);
        assert!(peak(&mut s, 1) < 1e-3);
    }

    #[test]
    fn lfo_shapes_stay_in_range_and_the_delay_fades_in() {
        for shape in 0..LFO_SHAPES.len() {
            let mut s = Wave::new(48_000.0);
            s.set_param("lfo_shape", shape as f32);
            s.set_param("lfo_rate", 12.0);
            s.set_param("lfo_position", 1.0);
            s.set_param("lfo_pitch", 1.0);
            s.note_on(60, 1.0);
            let p = peak(&mut s, 2);
            assert!(p > 0.01 && p < 2.0, "shape {shape} peak {p}");
            assert!((-1.0..=1.0).contains(&s.lfo_hold));
        }
        // With a long delay the vibrato has barely started 10 ms in.
        let mut s = Wave::new(48_000.0);
        s.set_param("lfo_delay", 5.0);
        s.set_param("lfo_pitch", 1.0);
        s.note_on(60, 1.0);
        let (mut l, mut r) = (vec![0.0; 480], vec![0.0; 480]);
        s.render(&mut l, &mut r);
        assert!(s.voices[0].since > 0.009 && s.voices[0].since < 0.011);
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
        assert!((8..=32).contains(&PRESETS.len()));
    }
}
