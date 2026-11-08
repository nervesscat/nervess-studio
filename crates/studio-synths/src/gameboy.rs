//! Game Boy DMG-style chip synth: the pulse channel (four duty patterns, hardware volume
//! envelope, frequency sweep), the wave channel (32 4-bit samples of wave RAM with its 100/50/25%
//! volume shift) and the noise channel (15-bit or buzzy 7-bit LFSR), with the 11-bit frequency
//! registers, hard left/center/right panning and the console's DC-blocking output. Arpeggio
//! (chord shapes or the held keys, direction, octave range, Hz or 60 Hz frames), portamento that
//! slides the frequency register, mono/legato last-note priority and duty sequences (stepping the
//! pulse duty every few frames) work like a sound driver's.

use crate::chipseq::{
    Arp, ArpState, DutySeq, Glide, HeldNotes, VoiceMode, P_ARP_DIR, P_ARP_FRAMES, P_ARP_MODE,
    P_ARP_OCTAVES, P_ARP_RETRIG, P_ARP_SYNC, P_DUTY_FRAMES, P_DUTY_SEQ, P_GLIDE, P_GLIDE_MODE,
    VOICE_MODES,
};
use studio_device::{midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit};
use studio_dsp::{ChipNoise, LfsrKind, OnePole, StepOsc, TAU};

const WAVES: [&str; 10] = [
    "Sine", "Triangle", "Saw", "Square", "Pulse 25", "Organ", "Bass", "Vox", "Bell", "Growl",
];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.gameboy",
    name: "Game Boy",
    role: DeviceRole::Instrument,
    category: "Chip",
    description: "Game Boy-style chip synth: pulse with duty, volume envelope and sweep, a 4-bit \
                  32-sample wave channel with 10 tables, LFSR noise, chord or held-key arpeggio, \
                  register-stepped portamento, mono/legato, hard panning.",
    params: &[
        ParamInfo::choice(
            "mode",
            "Channel",
            &["Pulse", "Wave", "Wave + Pulse", "Noise"],
            0,
        )
        .group("Channel"),
        ParamInfo::choice("pan", "Pan", &["Left", "Center", "Right"], 1).group("Channel"),
        ParamInfo::choice("voices", "Voices", VOICE_MODES, 0).group("Channel"),
        ParamInfo::choice("duty", "Duty", &["12.5%", "25%", "50%", "75%"], 2).group("Pulse"),
        P_DUTY_SEQ,
        P_DUTY_FRAMES,
        ParamInfo::new("sweep_pace", "Sweep Pace", 0.0, 7.0, 0.0, Unit::Generic).group("Pulse"),
        ParamInfo::choice("sweep_dir", "Sweep", &["Up", "Down"], 1).group("Pulse"),
        ParamInfo::new("sweep_shift", "Sweep Shift", 1.0, 7.0, 3.0, Unit::Generic).group("Pulse"),
        ParamInfo::choice("wave", "Wave", &WAVES, 0).group("Wave"),
        ParamInfo::choice("wave_volume", "Wave Volume", &["100%", "50%", "25%"], 0).group("Wave"),
        ParamInfo::choice("noise_width", "Noise", &["15-bit", "7-bit (buzzy)"], 0).group("Noise"),
        ParamInfo::new("env_volume", "Start Volume", 0.0, 15.0, 15.0, Unit::Generic)
            .group("Envelope"),
        ParamInfo::choice("env_dir", "Direction", &["Down", "Up"], 0).group("Envelope"),
        ParamInfo::new("env_pace", "Env Pace", 0.0, 7.0, 0.0, Unit::Generic).group("Envelope"),
        ParamInfo::new("release", "Release", 0.0, 2.0, 0.03, Unit::Seconds).group("Envelope"),
        ParamInfo::new("velocity", "Velocity", 0.0, 1.0, 0.5, Unit::Normal).group("Envelope"),
        ParamInfo::choice(
            "arp",
            "Arpeggio",
            &[
                "Off", "Major", "Minor", "Octave", "Fourth", "Power", "Maj7", "Min7", "Dom7",
                "Sus4", "Dim", "Sus2", "Aug",
            ],
            0,
        )
        .group("Arp"),
        ParamInfo::new("arp_rate", "Arp Rate", 1.0, 64.0, 16.0, Unit::Hz).group("Arp"),
        ParamInfo::new("vib_depth", "Vibrato", 0.0, 2.0, 0.0, Unit::Semitones).group("Pitch"),
        ParamInfo::new("vib_rate", "Vibrato Rate", 0.5, 12.0, 5.5, Unit::Hz).group("Pitch"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, -6.0, Unit::Db),
        P_GLIDE,
        P_GLIDE_MODE,
        P_ARP_MODE,
        P_ARP_DIR,
        P_ARP_OCTAVES,
        P_ARP_SYNC,
        P_ARP_FRAMES,
        P_ARP_RETRIG,
    ],
};

/// DMG duty patterns (12.5, 25, 50, 75%).
const DUTY: [[f32; 8]; 4] = [
    [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
    [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    [0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0],
];
const ARPS: [&[f32]; 13] = [
    &[0.0],
    &[0.0, 4.0, 7.0],
    &[0.0, 3.0, 7.0],
    &[0.0, 12.0],
    &[0.0, 5.0],
    &[0.0, 7.0, 12.0],
    &[0.0, 4.0, 7.0, 11.0],
    &[0.0, 3.0, 7.0, 10.0],
    &[0.0, 4.0, 7.0, 10.0],
    &[0.0, 5.0, 7.0],
    &[0.0, 3.0, 6.0],
    &[0.0, 2.0, 7.0],
    &[0.0, 4.0, 8.0],
];
const VOICES: usize = 8;
const CHUNK: usize = 64;

/// Voices are full-scale squares; this keeps a chord at the default gain clear of full scale
/// (−8 dB), in line with the other instruments.
const MIX_HEADROOM: f32 = 0.4;

/// One wave-RAM table: 32 samples quantised to 4 bits, as levels 0..1.
fn wave_table(i: usize) -> [f32; 32] {
    let raw: [f32; 32] = std::array::from_fn(|n| {
        let x = n as f32 / 32.0;
        let s = |h: f32| (TAU * h * x).sin();
        match i {
            0 => s(1.0),
            1 => 1.0 - 4.0 * (x - 0.5).abs(),
            2 => 1.0 - 2.0 * x,
            3 => {
                if x < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            4 => {
                if x < 0.25 {
                    1.0
                } else {
                    -1.0
                }
            }
            5 => s(1.0) + 0.5 * s(2.0) + 0.35 * s(4.0) + 0.2 * s(8.0),
            6 => s(1.0) + 0.6 * (1.0 - 2.0 * x),
            7 => s(1.0) + 0.7 * s(3.0) + 0.5 * s(5.0) * s(1.0),
            8 => s(1.0) + 0.6 * s(5.0) + 0.4 * s(7.0),
            _ => (3.0 * s(1.0) + 1.5 * s(2.0)).tanh() + 0.4 * s(6.0),
        }
    });
    let (lo, hi) = raw
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    raw.map(|v| ((v - lo) / (hi - lo).max(1e-6) * 15.0).round() / 15.0)
}

/// 11-bit frequency register for `hz` (`hz = clock / (2048 - x)`), and back.
fn reg_for(hz: f32, clock: f32) -> f32 {
    (2048.0 - clock / hz.max(1.0)).round().clamp(0.0, 2047.0)
}

/// The pulse frequency register a MIDI pitch plays at.
fn reg_of(pitch: u8) -> f32 {
    reg_for(midi_to_hz(pitch as f32), 131_072.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Pulse,
    Wave,
    Both,
    Noise,
}

struct Voice {
    pitch: u8,
    vel: f32,
    age: u64,
    gate: bool,
    /// Release multiplier after the key is let go.
    rel: f32,
    /// Hardware envelope volume 0..15, and time to its next step.
    vol: i32,
    env_t: f32,
    /// Pulse frequency register: portamento slides it, the hardware sweep adds `sweep_off`.
    glide: Glide,
    sweep_off: f32,
    sweep_t: f32,
    pulse: StepOsc,
    wave: StepOsc,
    noise: ChipNoise,
    t: f32,
    arp: ArpState,
    /// The duty pattern the pulse plays now.
    duty_now: usize,
}

impl Voice {
    fn active(&self) -> bool {
        self.gate || self.rel > 1e-3
    }
}

pub struct Gameboy {
    sr: f32,
    voices: Vec<Voice>,
    waves: [[f32; 32]; 10],
    mode: Mode,
    pan: usize,
    mode_voices: VoiceMode,
    duty: usize,
    duty_seq: DutySeq,
    sweep: (u32, bool, u32),
    wave: usize,
    wave_shift: u32,
    noise7: bool,
    env: (i32, bool, u32),
    release_k: f32,
    release: f32,
    vel_sens: f32,
    arp_shape: usize,
    arp: Arp,
    glide_time: f32,
    glide_legato_only: bool,
    /// Keys down now, and the last non-empty set (the held-notes arp keeps it through release).
    held: HeldNotes,
    arp_notes: HeldNotes,
    last_pitch: Option<u8>,
    vib: (f32, f32),
    gain: f32,
    hpf: OnePole,
    lpf: OnePole,
    clock: u64,
}

impl Gameboy {
    pub fn new(sample_rate: f32) -> Self {
        let waves = std::array::from_fn(wave_table);
        let voices = (0..VOICES)
            .map(|i| {
                let mut v = Voice {
                    pitch: 0,
                    vel: 0.0,
                    age: 0,
                    gate: false,
                    rel: 0.0,
                    vol: 0,
                    env_t: 0.0,
                    glide: Glide::default(),
                    sweep_off: 0.0,
                    sweep_t: 0.0,
                    pulse: StepOsc::default(),
                    wave: StepOsc::default(),
                    noise: ChipNoise::new(LfsrKind::Gb15),
                    t: 0.0,
                    arp: ArpState::new(i as u32),
                    duty_now: 2,
                };
                v.pulse.set_pattern(&DUTY[2]);
                v.wave.set_pattern(&waves[0]);
                v.noise.reset();
                v
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            voices,
            waves,
            mode: Mode::Pulse,
            pan: 1,
            mode_voices: VoiceMode::Poly,
            duty: 2,
            duty_seq: DutySeq::default(),
            sweep: (0, true, 3),
            wave: 0,
            wave_shift: 0,
            noise7: false,
            env: (15, false, 0),
            release_k: 0.0,
            release: 0.03,
            vel_sens: 0.5,
            arp_shape: 0,
            arp: Arp::new(16.0),
            glide_time: 0.0,
            glide_legato_only: false,
            held: HeldNotes::default(),
            arp_notes: HeldNotes::default(),
            last_pitch: None,
            vib: (0.0, 5.5),
            gain: studio_device::db_to_gain(-6.0),
            // The DMG's output capacitor (a DC blocker around 30 Hz) and a gentle top end.
            hpf: OnePole::new(30.0, sample_rate),
            lpf: OnePole::new(16_000.0, sample_rate),
            clock: 0,
        };
        s.release_k = (-6.9 / (s.release.max(0.002) * sample_rate)).exp();
        s
    }

    /// Mono, Legato and the held-notes arpeggio all play on one voice, like one chip channel.
    fn single_voice(&self) -> bool {
        self.mode_voices != VoiceMode::Poly || self.arp.held
    }

    fn tick(&self, v: &mut Voice, n: usize) {
        let duty = self.duty_seq.duty_at(self.duty, v.t);
        if duty != v.duty_now {
            v.duty_now = duty;
            v.pulse.set_pattern(&DUTY[duty]);
        }
        let dt = n as f32 / self.sr;
        v.t += dt;
        // Volume envelope: one step every pace/64 s.
        let (_, up, pace) = self.env;
        if pace > 0 && self.mode != Mode::Wave {
            v.env_t += dt;
            let step = pace as f32 / 64.0;
            while v.env_t >= step {
                v.env_t -= step;
                v.vol = (v.vol + if up { 1 } else { -1 }).clamp(0, 15);
            }
        }
        // Frequency sweep: reg ± reg >> shift every pace/128 s; past 2047 the channel stops.
        let (pace, down, shift) = self.sweep;
        if pace > 0 && matches!(self.mode, Mode::Pulse | Mode::Both) {
            v.sweep_t += dt;
            let step = pace as f32 / 128.0;
            while v.sweep_t >= step {
                v.sweep_t -= step;
                let reg = v.glide.value(true) + v.sweep_off;
                let delta = (reg as u32 >> shift) as f32;
                let mut reg = if down { reg - delta } else { reg + delta };
                if reg > 2047.0 {
                    reg = 2047.0;
                    v.gate = false;
                    v.rel = 0.0;
                }
                v.sweep_off = reg - v.glide.value(true);
            }
        }
        let shape = ARPS[self.arp_shape];
        let held = self.arp_notes.sorted();
        self.arp.advance(&mut v.arp, dt, shape.len(), held.len());
        let (depth, rate) = self.vib;
        let vib = depth * (TAU * rate * v.t).sin();
        let offset = self.arp.offset(&v.arp, shape, held, v.pitch) + vib;
        let bend = 2f32.powf(offset / 12.0);
        v.glide.tick(dt);
        let glide_reg = v.glide.value(true);
        // Mid-slide every channel follows the stepped pulse register.
        let note = if v.glide.gliding() {
            131_072.0 / (2048.0 - glide_reg)
        } else {
            midi_to_hz(v.pitch as f32)
        };
        // Pulse: 131072 / (2048 - x); the sweep moves x, arpeggio and vibrato ride on top.
        let pulse_base = 131_072.0 / (2048.0 - (glide_reg + v.sweep_off).min(2047.0));
        let pulse_hz = 131_072.0 / (2048.0 - reg_for(pulse_base * bend, 131_072.0));
        v.pulse.set_freq(pulse_hz, self.sr);
        let wave_hz = 65_536.0 / (2048.0 - reg_for(note * bend, 65_536.0));
        v.wave.set_freq(wave_hz, self.sr);
        if self.mode == Mode::Noise {
            v.noise.set_rate(note * bend * 64.0, self.sr);
        }
    }
}

impl Instrument for Gameboy {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let i = value.round().max(0.0) as usize;
        match id {
            "mode" => {
                self.mode = match i {
                    1 => Mode::Wave,
                    2 => Mode::Both,
                    3 => Mode::Noise,
                    _ => Mode::Pulse,
                }
            }
            "pan" => self.pan = i.min(2),
            "voices" => self.mode_voices = VoiceMode::from_index(i),
            "duty" => {
                self.duty = i.min(3);
                for v in &mut self.voices {
                    v.duty_now = self.duty;
                    v.pulse.set_pattern(&DUTY[self.duty]);
                }
            }
            id if self.duty_seq.set_param(id, value) => {}
            "sweep_pace" => self.sweep.0 = i.min(7) as u32,
            "sweep_dir" => self.sweep.1 = i == 1,
            "sweep_shift" => self.sweep.2 = i.clamp(1, 7) as u32,
            "wave" => {
                self.wave = i.min(WAVES.len() - 1);
                for v in &mut self.voices {
                    v.wave.set_pattern(&self.waves[self.wave]);
                }
            }
            "wave_volume" => self.wave_shift = i.min(2) as u32,
            "noise_width" => {
                self.noise7 = i == 1;
                let kind = if self.noise7 {
                    LfsrKind::Gb7
                } else {
                    LfsrKind::Gb15
                };
                for v in &mut self.voices {
                    v.noise.lfsr.kind = kind;
                }
            }
            "env_volume" => self.env.0 = i.min(15) as i32,
            "env_dir" => self.env.1 = i == 1,
            "env_pace" => self.env.2 = i.min(7) as u32,
            "release" => {
                self.release = value;
                self.release_k = (-6.9 / (value.max(0.002) * self.sr)).exp();
            }
            "velocity" => self.vel_sens = value.clamp(0.0, 1.0),
            "arp" => self.arp_shape = i.min(ARPS.len() - 1),
            "glide" => self.glide_time = value.max(0.0),
            "glide_mode" => self.glide_legato_only = i == 1,
            id if self.arp.set_param(id, value) => {}
            "vib_depth" => self.vib.0 = value,
            "vib_rate" => self.vib.1 = value,
            "gain" => self.gain = studio_device::db_to_gain(value),
            _ => {}
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        let was_held = !self.held.is_empty();
        self.held.push(pitch);
        self.arp_notes = self.held;
        let single = self.single_voice();
        let i = if single {
            0
        } else {
            self.voices
                .iter()
                .position(|v| !v.active())
                .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0))
        };
        let target = reg_of(pitch);
        let from = self.last_pitch.map(reg_of);
        let glide = self.glide_time > 0.0 && (!self.glide_legato_only || was_held);
        let glide_time = self.glide_time;
        let legato = self.mode_voices == VoiceMode::Legato;
        let (env_volume, retrig) = (self.env.0, self.arp.retrig);
        let vel = (1.0 - self.vel_sens) + self.vel_sens * velocity;
        let v = &mut self.voices[i];
        let active = v.active();
        // One voice slides on from wherever it is; a fresh poly voice from the last note.
        let from = if single && active {
            Some(v.glide.current())
        } else {
            from
        };
        match from {
            Some(f) if glide => v.glide.start(f, target, glide_time),
            _ => v.glide.jump(target),
        }
        v.pitch = pitch;
        v.age = self.clock;
        if retrig {
            v.arp.reset();
        }
        self.last_pitch = Some(pitch);
        if legato && was_held && v.gate {
            // Legato: no trigger, so the envelope, sweep and waveform carry on.
            return;
        }
        v.vel = vel;
        v.gate = true;
        v.rel = 1.0;
        v.vol = env_volume;
        v.env_t = 0.0;
        v.sweep_off = 0.0;
        v.sweep_t = 0.0;
        v.t = 0.0;
        // A trigger restarts the duty sequence and the wave pointer.
        v.pulse.reset();
        v.wave.reset();
    }

    fn note_off(&mut self, pitch: u8) {
        let was_top = self.held.last() == Some(pitch);
        if !self.held.remove(pitch) {
            // Not a held key (e.g. after all_notes_off): release whatever plays it.
            for v in self.voices.iter_mut().filter(|v| v.pitch == pitch) {
                v.gate = false;
            }
            return;
        }
        if !self.held.is_empty() {
            self.arp_notes = self.held;
        }
        if !self.single_voice() {
            for v in self.voices.iter_mut().filter(|v| v.pitch == pitch) {
                v.gate = false;
            }
            return;
        }
        let Some(top) = self.held.last() else {
            for v in &mut self.voices {
                v.gate = false;
            }
            return;
        };
        if !was_top {
            return;
        }
        // Last-note priority: fall back to the newest key still down, gliding there if on.
        let target = reg_of(top);
        let (glide_time, mono) = (self.glide_time, self.mode_voices == VoiceMode::Mono);
        let env_volume = self.env.0;
        let v = &mut self.voices[0];
        if glide_time > 0.0 {
            v.glide.start(v.glide.current(), target, glide_time);
        } else {
            v.glide.jump(target);
        }
        v.pitch = top;
        self.last_pitch = Some(top);
        if mono && v.gate {
            // Mono retriggers the channel on the returning key.
            v.vol = env_volume;
            v.env_t = 0.0;
            v.sweep_off = 0.0;
            v.sweep_t = 0.0;
            v.t = 0.0;
            v.pulse.reset();
            v.wave.reset();
        }
    }

    fn all_notes_off(&mut self) {
        self.held.clear();
        for v in &mut self.voices {
            v.gate = false;
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let mut voices = std::mem::take(&mut self.voices);
        let wave_vol = 1.0 / (1u32 << self.wave_shift) as f32;
        let (gl, gr) = match self.pan {
            0 => (1.0, 0.0),
            2 => (0.0, 1.0),
            _ => (1.0, 1.0),
        };
        for (l, r) in left.chunks_mut(CHUNK).zip(right.chunks_mut(CHUNK)) {
            let n = l.len();
            let mut chunk = [0f32; CHUNK];
            let buf = &mut chunk[..n];
            for v in voices.iter_mut().filter(|v| v.active()) {
                self.tick(v, n);
                // Envelope volume is 4-bit; velocity scales it before quantising, like a driver.
                let env = (v.vol as f32 * v.vel).round() / 15.0;
                for x in buf.iter_mut() {
                    if !v.gate {
                        v.rel *= self.release_k;
                    }
                    // Volume goes in ahead of the band-limiting, in time with the waveform.
                    let (pg, wg) = (env * v.rel, wave_vol * v.vel * v.rel);
                    *x += match self.mode {
                        Mode::Pulse => v.pulse.next_with_gain(pg),
                        Mode::Wave => v.wave.next_with_gain(wg),
                        Mode::Both => {
                            v.pulse.next_with_gain(0.6 * pg) + v.wave.next_with_gain(0.6 * wg)
                        }
                        Mode::Noise => v.noise.next() * pg,
                    };
                }
                // A decayed hardware envelope silences the channel for good.
                if v.vol == 0 && !self.env.1 && self.mode != Mode::Wave && self.env.2 > 0 {
                    v.gate = false;
                    v.rel = 0.0;
                }
            }
            for ((x, l), r) in buf.iter().zip(l).zip(r.iter_mut()) {
                let y = self.lpf.lowpass(self.hpf.highpass(*x)) * self.gain * MIX_HEADROOM;
                *l += y * gl;
                *r += y * gr;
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
        name: "Square Lead",
        tags: &["lead", "gameboy", "8bit", "square"],
        params: &[("duty", 2.0), ("vib_depth", 0.2), ("release", 0.06)],
    },
    Preset {
        name: "Thin Pulse Lead",
        tags: &["lead", "gameboy", "8bit", "bright", "thin"],
        params: &[("duty", 0.0), ("vib_depth", 0.3), ("vib_rate", 6.0)],
    },
    Preset {
        name: "Pulse Pluck",
        tags: &["pluck", "gameboy", "8bit"],
        params: &[("duty", 1.0), ("env_pace", 2.0)],
    },
    Preset {
        name: "Fade-in Pad",
        tags: &["pad", "gameboy", "8bit", "soft"],
        params: &[
            ("duty", 1.0),
            ("env_volume", 0.0),
            ("env_dir", 1.0),
            ("env_pace", 3.0),
            ("release", 0.5),
            ("vib_depth", 0.15),
        ],
    },
    Preset {
        name: "Wave Bass",
        tags: &["bass", "gameboy", "8bit", "wave"],
        params: &[("mode", 1.0), ("wave", 6.0), ("release", 0.02)],
    },
    Preset {
        name: "Sine Sub",
        tags: &["bass", "sub", "gameboy", "8bit", "wave"],
        params: &[("mode", 1.0), ("wave", 0.0)],
    },
    Preset {
        name: "Saw Wave Lead",
        tags: &["lead", "gameboy", "8bit", "wave", "bright"],
        params: &[
            ("mode", 1.0),
            ("wave", 2.0),
            ("vib_depth", 0.25),
            ("release", 0.1),
        ],
    },
    Preset {
        name: "Vox Choir",
        tags: &["pad", "vox", "gameboy", "8bit", "wave"],
        params: &[
            ("mode", 1.0),
            ("wave", 7.0),
            ("vib_depth", 0.2),
            ("vib_rate", 4.5),
            ("release", 0.4),
        ],
    },
    Preset {
        name: "Organ Duo",
        tags: &["keys", "organ", "gameboy", "8bit"],
        params: &[
            ("mode", 2.0),
            ("wave", 5.0),
            ("duty", 1.0),
            ("release", 0.08),
        ],
    },
    Preset {
        name: "Chord Arp",
        tags: &["arp", "chord", "gameboy", "8bit"],
        params: &[("duty", 1.0), ("arp", 1.0), ("arp_rate", 24.0)],
    },
    Preset {
        name: "Coin",
        tags: &["fx", "coin", "gameboy", "8bit"],
        params: &[
            ("duty", 2.0),
            ("arp", 4.0),
            ("arp_rate", 14.0),
            ("env_pace", 3.0),
        ],
    },
    Preset {
        name: "Sweep Zap",
        tags: &["fx", "zap", "laser", "gameboy", "8bit"],
        params: &[
            ("duty", 0.0),
            ("sweep_pace", 1.0),
            ("sweep_dir", 1.0),
            ("sweep_shift", 2.0),
            ("env_pace", 2.0),
        ],
    },
    Preset {
        name: "Noise Snare",
        tags: &["snare", "drum", "gameboy", "8bit"],
        params: &[("mode", 3.0), ("env_pace", 1.0)],
    },
    Preset {
        name: "Buzzy Hat",
        tags: &["hat", "drum", "gameboy", "8bit", "metallic"],
        params: &[("mode", 3.0), ("noise_width", 1.0), ("env_pace", 1.0)],
    },
    Preset {
        name: "Held-Chord Arp",
        tags: &["arp", "chord", "held", "chiptune", "gameboy", "8bit"],
        params: &[
            ("duty", 1.0),
            ("arp_mode", 1.0),
            ("arp_sync", 1.0),
            ("arp_frames", 2.0),
            ("release", 0.08),
        ],
    },
    Preset {
        name: "Portamento Lead",
        tags: &["lead", "glide", "portamento", "legato", "gameboy", "8bit"],
        params: &[
            ("duty", 2.0),
            ("voices", 2.0),
            ("glide", 0.12),
            ("glide_mode", 1.0),
            ("vib_depth", 0.2),
            ("release", 0.08),
        ],
    },
    Preset {
        name: "Wave Bell",
        tags: &["bell", "keys", "chiptune"],
        params: &[
            ("mode", 1.0),
            ("wave", 8.0),
            ("vib_depth", 0.05),
            ("release", 0.4),
            ("gain", -6.0),
        ],
    },
    Preset {
        name: "Growl Bass",
        tags: &["bass", "mono", "aggressive", "chiptune"],
        params: &[
            ("mode", 1.0),
            ("wave", 9.0),
            ("voices", 1.0),
            ("release", 0.03),
            ("gain", -1.5),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(s: &mut Gameboy, blocks: usize) -> f32 {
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
    fn every_channel_sounds_stays_in_range_and_releases() {
        for mode in 0..4 {
            let mut s = Gameboy::new(48_000.0);
            s.set_param("mode", mode as f32);
            s.set_param("wave", 7.0);
            s.note_on(60, 1.0);
            let p = peak(&mut s, 2);
            assert!(p > 0.01 && p < 1.5, "mode {mode} peak {p}");
            s.note_off(60);
            peak(&mut s, 5);
            assert!(peak(&mut s, 1) < 1e-3, "mode {mode} still sounding");
        }
    }

    #[test]
    fn a_full_velocity_chord_stays_below_full_scale_in_every_preset() {
        for p in PRESETS {
            let mut s = Gameboy::new(48_000.0);
            for (id, v) in p.params {
                s.set_param(id, *v);
            }
            for n in [60, 64, 67] {
                s.note_on(n, 1.0);
            }
            let peak = peak(&mut s, 10);
            assert!(peak < 1.0, "{}: chord peaks at {peak}", p.name);
        }
    }

    /// Renders `secs` of the left channel.
    fn take(s: &mut Gameboy, secs: f32) -> Vec<f32> {
        let n = (secs * 48_000.0) as usize;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        l
    }

    /// Frequency from rising edges: up through 30 % of the peak after being below 10 %, so
    /// the band-limited edges' ringing does not count twice.
    fn hz(x: &[f32]) -> f32 {
        let pk = x.iter().fold(0f32, |m, v| m.max(*v));
        let mut armed = false;
        let mut ups = vec![];
        for (i, &v) in x.iter().enumerate() {
            if v < 0.1 * pk {
                armed = true;
            } else if armed && v >= 0.3 * pk {
                armed = false;
                ups.push(i);
            }
        }
        if ups.len() < 2 {
            return 0.0;
        }
        (ups.len() - 1) as f32 * 48_000.0 / (ups[ups.len() - 1] - ups[0]) as f32
    }

    fn near(f: f32, pitch: u8) -> bool {
        (f / midi_to_hz(pitch as f32) - 1.0).abs() < 0.03
    }

    fn lead() -> Gameboy {
        let mut s = Gameboy::new(48_000.0);
        s.set_param("duty", 2.0);
        s
    }

    #[test]
    fn glide_slides_to_the_new_note_over_the_glide_time() {
        let mut s = lead();
        s.set_param("voices", 1.0);
        s.set_param("glide", 0.2);
        s.note_on(48, 1.0);
        assert!(near(hz(&take(&mut s, 0.1)), 48));
        s.note_on(60, 1.0);
        let early = hz(&take(&mut s, 0.1)[2400..]);
        let late = hz(&take(&mut s, 0.05));
        let done = hz(&take(&mut s, 0.16)[2880..]);
        let (lo, hi) = (midi_to_hz(48.0), midi_to_hz(60.0));
        assert!(early > lo * 1.05 && early < hi * 0.95, "mid-glide {early}");
        assert!(late > early && late < hi * 0.98, "late glide {late}");
        assert!(near(done, 60), "after the glide time {done}");
    }

    #[test]
    fn legato_only_glide_jumps_on_detached_notes() {
        let mut s = lead();
        s.set_param("voices", 2.0);
        s.set_param("glide", 0.3);
        s.set_param("glide_mode", 1.0);
        s.note_on(48, 1.0);
        take(&mut s, 0.05);
        s.note_off(48);
        take(&mut s, 0.4);
        s.note_on(60, 1.0);
        assert!(near(hz(&take(&mut s, 0.05)), 60));
    }

    #[test]
    fn legato_returns_to_the_held_note() {
        let mut s = lead();
        s.set_param("voices", 2.0);
        s.note_on(60, 1.0);
        take(&mut s, 0.05);
        s.note_on(67, 1.0);
        assert!(near(hz(&take(&mut s, 0.05)), 67));
        s.note_off(67);
        let back = take(&mut s, 0.05);
        assert!(near(hz(&back), 60), "back to {}", hz(&back));
        assert!(back.iter().any(|x| x.abs() > 0.01), "still sounding");
        s.note_off(60);
        take(&mut s, 0.5);
        assert!(take(&mut s, 0.05).iter().all(|x| x.abs() < 1e-3));
    }

    /// The pitch of each arp step (0.1 s each: 6 frames at 60 Hz).
    fn arp_steps(s: &mut Gameboy, steps: usize) -> Vec<f32> {
        s.set_param("arp_sync", 1.0);
        s.set_param("arp_frames", 6.0);
        (0..steps).map(|_| hz(&take(s, 0.1)[600..4200])).collect()
    }

    #[test]
    fn held_notes_arp_cycles_through_the_keys_held() {
        let mut s = lead();
        s.set_param("arp_mode", 1.0);
        for p in [67, 60, 64] {
            s.note_on(p, 1.0);
        }
        let got = arp_steps(&mut s, 6);
        for (f, want) in got.iter().zip([60, 64, 67, 60, 64, 67]) {
            assert!(near(*f, want), "{got:?}");
        }
    }

    #[test]
    fn arp_direction_and_octaves_change_the_sequence() {
        let run = |dir: f32, octaves: f32| {
            let mut s = lead();
            s.set_param("arp", 1.0);
            s.set_param("arp_dir", dir);
            s.set_param("arp_octaves", octaves);
            s.note_on(60, 1.0);
            arp_steps(&mut s, 4)
        };
        let (up, down) = (run(0.0, 1.0), run(1.0, 1.0));
        for (f, want) in up.iter().zip([60, 64, 67, 60]) {
            assert!(near(*f, want), "up {up:?}");
        }
        for (f, want) in down.iter().zip([67, 64, 60, 67]) {
            assert!(near(*f, want), "down {down:?}");
        }
        let two = run(0.0, 2.0);
        assert!(near(two[3], 72), "two octaves {two:?}");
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

    #[test]
    fn a_looping_duty_sequence_wobbles_the_pulse() {
        let mut s = Gameboy::new(48_000.0);
        s.set_param("duty_seq", 4.0); // Wobble 25/50
        s.set_param("duty_frames", 1.0);
        s.note_on(60, 1.0);
        let mut seen = [false; 4];
        for _ in 0..30 {
            let (mut l, mut r) = ([0.0; 320], [0.0; 320]);
            s.render(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 2.0));
            seen[s.voices.iter().find(|v| v.pitch == 60).unwrap().duty_now] = true;
        }
        assert_eq!(seen, [false, true, true, false]);
    }
}
