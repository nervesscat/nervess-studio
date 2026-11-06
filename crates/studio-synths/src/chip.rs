//! NES 2A03-style chip synth: the two pulse channels with their four duty patterns, the 4-bit
//! stepped triangle and the LFSR noise (long hiss or the short metallic loop), with 16-level
//! volume, 11-bit period pitch, tracker-style arpeggio (chord shapes or the held keys, with
//! direction, octave range and a rate in Hz or 60 Hz frames), portamento that slides the 11-bit
//! period register, mono/legato last-note priority, pitch sweep, vibrato and duty sequences
//! (the driver macro that steps the pulse duty every few frames: plucks, swells, wobbles). Pitch and arpeggio
//! update every 64 samples, like a sound driver ticking on frames, only faster.

use crate::chipseq::{
    Arp, ArpState, Glide, HeldNotes, VoiceMode, FRAME_HZ, P_ARP_DIR, P_ARP_FRAMES, P_ARP_MODE,
    P_ARP_OCTAVES, P_ARP_RETRIG, P_ARP_SYNC, P_GLIDE, P_GLIDE_MODE, VOICE_MODES,
};
use studio_device::{midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit};
use studio_dsp::{Adsr, ChipNoise, LfsrKind, OnePole, StepOsc, TAU};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.chip",
    name: "Chip 2A03",
    role: DeviceRole::Instrument,
    category: "Chip",
    description: "NES-style 8-bit synth: pulse with duty, 4-bit triangle, LFSR noise, \
                  16-level volume, arpeggio (chord shapes or held keys), period-stepped \
                  portamento, mono/legato, sweep and vibrato. Noise pitch follows the \
                  tracker convention (16 periods, repeating every 16 semitones).",
    params: &[
        ParamInfo::choice(
            "channel",
            "Channel",
            &[
                "Pulse",
                "Triangle",
                "Noise",
                "Pulse + Triangle",
                "Dual Pulse",
            ],
            0,
        )
        .group("Channel"),
        ParamInfo::choice("pitch_mode", "Pitch", &["Chip (11-bit)", "Exact"], 0).group("Channel"),
        ParamInfo::choice("voices", "Voices", VOICE_MODES, 0).group("Channel"),
        ParamInfo::choice("duty", "Duty", &["12.5%", "25%", "50%", "75%"], 2).group("Pulse"),
        ParamInfo::choice("duty_seq", "Duty Sequence", DUTY_SEQ_NAMES, 0).group("Pulse"),
        ParamInfo::new(
            "duty_frames",
            "Duty Frames/Step",
            1.0,
            8.0,
            2.0,
            Unit::Generic,
        )
        .group("Pulse"),
        ParamInfo::new("detune", "Pulse 2 Detune", 0.0, 50.0, 6.0, Unit::Cents).group("Pulse"),
        ParamInfo::choice("noise_mode", "Noise Mode", &["Long", "Short (metallic)"], 0)
            .group("Noise"),
        ParamInfo::new("attack", "Attack", 0.0, 2.0, 0.0, Unit::Seconds).group("Volume"),
        ParamInfo::new("decay", "Decay", 0.0, 4.0, 0.4, Unit::Seconds).group("Volume"),
        ParamInfo::new("sustain", "Sustain", 0.0, 1.0, 0.7, Unit::Normal).group("Volume"),
        ParamInfo::new("release", "Release", 0.0, 4.0, 0.1, Unit::Seconds).group("Volume"),
        ParamInfo::new("quantize", "4-bit Volume", 0.0, 1.0, 1.0, Unit::Toggle).group("Volume"),
        ParamInfo::choice(
            "arp",
            "Arpeggio",
            &[
                "Off", "Major", "Minor", "Octave", "Power", "Maj7", "Min7", "Sus4", "Dim", "Dom7",
                "Sus2", "Aug",
            ],
            0,
        )
        .group("Arp"),
        ParamInfo::new("arp_rate", "Arp Rate", 1.0, 60.0, 20.0, Unit::Hz).group("Arp"),
        ParamInfo::new("sweep", "Sweep (st/s)", -600.0, 600.0, 0.0, Unit::Generic).group("Pitch"),
        ParamInfo::new("vib_depth", "Vibrato", 0.0, 2.0, 0.0, Unit::Semitones).group("Pitch"),
        ParamInfo::new("vib_rate", "Vibrato Rate", 0.5, 12.0, 6.0, Unit::Hz).group("Pitch"),
        ParamInfo::new("vib_delay", "Vibrato Delay", 0.0, 2.0, 0.2, Unit::Seconds).group("Pitch"),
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

/// NTSC 2A03 CPU clock: the timers count it down.
const CPU_HZ: f32 = 1_789_773.0;
/// Noise timer periods (NTSC), index 0 = brightest.
const NOISE_PERIODS: [f32; 16] = [
    4.0, 8.0, 16.0, 32.0, 64.0, 96.0, 128.0, 160.0, 202.0, 254.0, 380.0, 508.0, 762.0, 1016.0,
    2034.0, 4068.0,
];
const DUTY: [[f32; 8]; 4] = [
    [0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0],
];
/// Duty sequences: duty indices stepped every `duty_frames` 60 Hz frames from the note's start.
/// One-shot sequences hold their last step; looping ones repeat.
const DUTY_SEQ_NAMES: &[&str] = &[
    "Off",
    "Pluck 12.5-25-50",
    "Pluck 25-50",
    "Swell 50-25-12.5",
    "Wobble 25/50",
    "Shimmer 12.5/25",
    "Cycle 12.5-25-50-25",
];
const DUTY_SEQS: [(&[usize], bool); 7] = [
    (&[], false),
    (&[0, 1, 2], false),
    (&[1, 2], false),
    (&[2, 1, 0], false),
    (&[1, 2], true),
    (&[0, 1], true),
    (&[0, 1, 2, 1], true),
];
const ARPS: [&[f32]; 12] = [
    &[0.0],
    &[0.0, 4.0, 7.0],
    &[0.0, 3.0, 7.0],
    &[0.0, 12.0],
    &[0.0, 7.0, 12.0],
    &[0.0, 4.0, 7.0, 11.0],
    &[0.0, 3.0, 7.0, 10.0],
    &[0.0, 5.0, 7.0],
    &[0.0, 3.0, 6.0],
    &[0.0, 4.0, 7.0, 10.0],
    &[0.0, 2.0, 7.0],
    &[0.0, 4.0, 8.0],
];
const VOICES: usize = 8;
const CHUNK: usize = 64;

/// Voices are full-scale squares; this keeps a chord at the default gain clear of full scale
/// (−4.4 dB), in line with the other instruments.
const MIX_HEADROOM: f32 = 0.6;

fn triangle_steps() -> [f32; 32] {
    std::array::from_fn(|i| {
        let s = if i < 16 { 15 - i } else { i - 16 };
        s as f32 / 15.0
    })
}

/// The pitch an 11-bit timer can actually make: `hz = CPU / (div * (t + 1))`.
fn chip_hz(hz: f32, div: f32) -> f32 {
    let t = (CPU_HZ / (div * hz) - 1.0).round().clamp(8.0, 2047.0);
    CPU_HZ / (div * (t + 1.0))
}

/// Pulse timer period for a MIDI pitch (whole register values unless `exact`), and back.
fn period_of(pitch: f32, exact: bool) -> f32 {
    let t = CPU_HZ / (16.0 * midi_to_hz(pitch)) - 1.0;
    if exact {
        t
    } else {
        t.round()
    }
}

fn pitch_of(period: f32) -> f32 {
    let hz = CPU_HZ / (16.0 * (period.max(0.0) + 1.0));
    69.0 + 12.0 * (hz / 440.0).log2()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Channel {
    Pulse,
    Triangle,
    Noise,
    PulseTriangle,
    DualPulse,
}

struct Voice {
    pitch: u8,
    velocity: f32,
    age: u64,
    env: Adsr,
    pulse: [StepOsc; 2],
    tri: StepOsc,
    noise: ChipNoise,
    /// Seconds since note on.
    t: f32,
    arp: ArpState,
    /// Portamento on the pulse timer period.
    glide: Glide,
    /// Semitones swept so far.
    sweep: f32,
    /// The duty pattern the pulses play now.
    duty_now: usize,
}

pub struct Chip {
    sr: f32,
    voices: Vec<Voice>,
    channel: Channel,
    exact_pitch: bool,
    mode: VoiceMode,
    duty: usize,
    duty_seq: usize,
    duty_frames: f32,
    detune: f32,
    noise: LfsrKind,
    adsr: [f32; 4],
    quantize: bool,
    arp_shape: usize,
    arp: Arp,
    glide_time: f32,
    glide_legato_only: bool,
    /// Keys down now, and the last non-empty set (the held-notes arp keeps it through release).
    held: HeldNotes,
    arp_notes: HeldNotes,
    last_pitch: Option<u8>,
    sweep: f32,
    vib: [f32; 3],
    gain: f32,
    hpf: OnePole,
    lpf: OnePole,
    clock: u64,
}

impl Chip {
    pub fn new(sample_rate: f32) -> Self {
        let tri = triangle_steps();
        let voices = (0..VOICES)
            .map(|i| {
                let mut v = Voice {
                    pitch: 0,
                    velocity: 0.0,
                    age: 0,
                    env: Adsr::default(),
                    pulse: [StepOsc::default(), StepOsc::default()],
                    tri: StepOsc::default(),
                    noise: ChipNoise::new(LfsrKind::NesLong),
                    t: 0.0,
                    arp: ArpState::new(i as u32),
                    glide: Glide::default(),
                    sweep: 0.0,
                    duty_now: 2,
                };
                v.pulse[0].set_pattern(&DUTY[2]);
                v.pulse[1].set_pattern(&DUTY[2]);
                v.tri.set_pattern(&tri);
                v.noise.reset();
                v
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            voices,
            channel: Channel::Pulse,
            exact_pitch: false,
            mode: VoiceMode::Poly,
            duty: 2,
            duty_seq: 0,
            duty_frames: 2.0,
            detune: 6.0,
            noise: LfsrKind::NesLong,
            adsr: [0.0, 0.4, 0.7, 0.1],
            quantize: true,
            arp_shape: 0,
            arp: Arp::new(20.0),
            glide_time: 0.0,
            glide_legato_only: false,
            held: HeldNotes::default(),
            arp_notes: HeldNotes::default(),
            last_pitch: None,
            sweep: 0.0,
            vib: [0.0, 6.0, 0.2],
            gain: studio_device::db_to_gain(-6.0),
            // The console's output stage: high-passed around 90 Hz, low-passed around 14 kHz.
            hpf: OnePole::new(90.0, sample_rate),
            lpf: OnePole::new(14_000.0, sample_rate),
            clock: 0,
        };
        s.update_envs();
        s
    }

    /// Mono, Legato and the held-notes arpeggio all play on one voice, like one chip channel.
    fn single_voice(&self) -> bool {
        self.mode != VoiceMode::Poly || self.arp.held
    }

    fn update_envs(&mut self) {
        let [a, d, s, r] = self.adsr;
        for v in &mut self.voices {
            v.env.set(a, d, s, r, self.sr);
        }
    }

    /// The duty a voice plays `t` seconds after its note started.
    fn duty_at(&self, t: f32) -> usize {
        let (steps, looped) = DUTY_SEQS[self.duty_seq];
        if steps.is_empty() {
            return self.duty;
        }
        let k = (t * FRAME_HZ / self.duty_frames) as usize;
        steps[if looped {
            k % steps.len()
        } else {
            k.min(steps.len() - 1)
        }]
    }

    /// Updates a voice's oscillators for the next `n` samples (one driver tick).
    fn tick(&self, v: &mut Voice, n: usize) {
        let duty = self.duty_at(v.t);
        if duty != v.duty_now {
            v.duty_now = duty;
            v.pulse[0].set_pattern(&DUTY[duty]);
            v.pulse[1].set_pattern(&DUTY[duty]);
        }
        let dt = n as f32 / self.sr;
        v.t += dt;
        let shape = ARPS[self.arp_shape];
        let held = self.arp_notes.sorted();
        self.arp.advance(&mut v.arp, dt, shape.len(), held.len());
        let arp_off = self.arp.offset(&v.arp, shape, held, v.pitch);
        v.glide.tick(dt);
        // Mid-slide the pitch is whatever the stepped period register says.
        let base = if v.glide.gliding() {
            pitch_of(v.glide.value(!self.exact_pitch))
        } else {
            v.pitch as f32
        };
        v.sweep = (v.sweep + self.sweep * dt).clamp(-96.0, 96.0);
        let [depth, rate, delay] = self.vib;
        let vib = if depth > 0.0 && v.t > delay {
            let fade = ((v.t - delay) / 0.3).min(1.0);
            depth * fade * (TAU * rate * (v.t - delay)).sin()
        } else {
            0.0
        };
        let offset = arp_off + v.sweep + vib;
        let p = base + offset;
        let hz = |p: f32, div: f32| {
            let f = midi_to_hz(p);
            if self.exact_pitch {
                f
            } else {
                chip_hz(f, div)
            }
        };
        match self.channel {
            Channel::Pulse => v.pulse[0].set_freq(hz(p, 16.0), self.sr),
            Channel::DualPulse => {
                v.pulse[0].set_freq(hz(p, 16.0), self.sr);
                v.pulse[1].set_freq(hz(p + self.detune / 100.0, 16.0), self.sr);
            }
            Channel::Triangle => v.tri.set_freq(hz(p, 32.0), self.sr),
            Channel::PulseTriangle => {
                v.pulse[0].set_freq(hz(p, 16.0), self.sr);
                v.tri.set_freq(hz(p - 12.0, 32.0), self.sr);
            }
            Channel::Noise => {
                // Tracker convention: the pitch class picks the period; modulation slides it.
                let base = 15 - (base.round() as i32).rem_euclid(16);
                let idx = (base - offset.round() as i32).clamp(0, 15) as usize;
                v.noise.set_rate(CPU_HZ / NOISE_PERIODS[idx], self.sr);
            }
        }
    }
}

impl Instrument for Chip {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let i = value.round().max(0.0) as usize;
        match id {
            "channel" => {
                self.channel = match i {
                    1 => Channel::Triangle,
                    2 => Channel::Noise,
                    3 => Channel::PulseTriangle,
                    4 => Channel::DualPulse,
                    _ => Channel::Pulse,
                }
            }
            "pitch_mode" => self.exact_pitch = i == 1,
            "voices" => self.mode = VoiceMode::from_index(i),
            "duty" => {
                self.duty = i.min(3);
                for v in &mut self.voices {
                    v.duty_now = self.duty;
                    v.pulse[0].set_pattern(&DUTY[self.duty]);
                    v.pulse[1].set_pattern(&DUTY[self.duty]);
                }
            }
            "duty_seq" => self.duty_seq = i.min(DUTY_SEQS.len() - 1),
            "duty_frames" => self.duty_frames = value.round().clamp(1.0, 8.0),
            "detune" => self.detune = value,
            "noise_mode" => {
                self.noise = if i == 1 {
                    LfsrKind::NesShort
                } else {
                    LfsrKind::NesLong
                };
                for v in &mut self.voices {
                    v.noise.lfsr.kind = self.noise;
                }
            }
            "attack" => self.adsr[0] = value,
            "decay" => self.adsr[1] = value,
            "sustain" => self.adsr[2] = value,
            "release" => self.adsr[3] = value,
            "quantize" => self.quantize = value >= 0.5,
            "arp" => self.arp_shape = i.min(ARPS.len() - 1),
            "glide" => self.glide_time = value.max(0.0),
            "glide_mode" => self.glide_legato_only = i == 1,
            id if self.arp.set_param(id, value) => {}
            "sweep" => self.sweep = value,
            "vib_depth" => self.vib[0] = value,
            "vib_rate" => self.vib[1] = value,
            "vib_delay" => self.vib[2] = value,
            "gain" => self.gain = studio_device::db_to_gain(value),
            _ => return,
        }
        self.update_envs();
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
                .position(|v| !v.env.is_active())
                .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0))
        };
        let target = period_of(pitch as f32, self.exact_pitch);
        let from = self
            .last_pitch
            .map(|p| period_of(p as f32, self.exact_pitch));
        let glide = self.glide_time > 0.0 && (!self.glide_legato_only || was_held);
        let (glide_time, mode, retrig) = (self.glide_time, self.mode, self.arp.retrig);
        let v = &mut self.voices[i];
        let active = v.env.is_active();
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
        v.velocity = velocity;
        v.age = self.clock;
        if retrig {
            v.arp.reset();
        }
        self.last_pitch = Some(pitch);
        if mode == VoiceMode::Legato && was_held && active {
            // Legato: the envelope and vibrato carry on, only the pitch moves.
            return;
        }
        v.sweep = 0.0;
        v.t = 0.0;
        if !(single && active) {
            v.pulse[0].reset();
            v.pulse[1].reset();
            v.tri.reset();
        }
        v.env.gate_on();
    }

    fn note_off(&mut self, pitch: u8) {
        let was_top = self.held.last() == Some(pitch);
        if !self.held.remove(pitch) {
            // Not a held key (e.g. after all_notes_off): release whatever plays it.
            for v in self.voices.iter_mut().filter(|v| v.pitch == pitch) {
                v.env.gate_off();
            }
            return;
        }
        if !self.held.is_empty() {
            self.arp_notes = self.held;
        }
        if !self.single_voice() {
            for v in self.voices.iter_mut().filter(|v| v.pitch == pitch) {
                v.env.gate_off();
            }
            return;
        }
        let Some(top) = self.held.last() else {
            for v in &mut self.voices {
                v.env.gate_off();
            }
            return;
        };
        if !was_top {
            return;
        }
        // Last-note priority: fall back to the newest key still down, gliding there if on.
        let target = period_of(top as f32, self.exact_pitch);
        let (glide_time, mode) = (self.glide_time, self.mode);
        let v = &mut self.voices[0];
        if glide_time > 0.0 {
            v.glide.start(v.glide.current(), target, glide_time);
        } else {
            v.glide.jump(target);
        }
        v.pitch = top;
        self.last_pitch = Some(top);
        if mode == VoiceMode::Mono {
            v.sweep = 0.0;
            v.t = 0.0;
            v.env.gate_on();
        }
    }

    fn all_notes_off(&mut self) {
        self.held.clear();
        for v in &mut self.voices {
            v.env.gate_off();
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let mut voices = std::mem::take(&mut self.voices);
        for (l, r) in left.chunks_mut(CHUNK).zip(right.chunks_mut(CHUNK)) {
            let n = l.len();
            let mut chunk = [0f32; CHUNK];
            let buf = &mut chunk[..n];
            for v in voices.iter_mut().filter(|v| v.env.is_active()) {
                self.tick(v, n);
                for x in buf.iter_mut() {
                    let mut e = v.env.next() * v.velocity;
                    if self.quantize {
                        e = (e * 15.0).round() / 15.0;
                    }
                    *x += e * match self.channel {
                        Channel::Pulse => v.pulse[0].next(),
                        Channel::Triangle => v.tri.next(),
                        Channel::Noise => v.noise.next(),
                        Channel::PulseTriangle => 0.6 * (v.pulse[0].next() + v.tri.next()),
                        Channel::DualPulse => 0.6 * (v.pulse[0].next() + v.pulse[1].next()),
                    };
                }
            }
            for ((x, l), r) in buf.iter().zip(l).zip(r.iter_mut()) {
                let y = self.lpf.lowpass(self.hpf.highpass(*x)) * self.gain * MIX_HEADROOM;
                *l += y;
                *r += y;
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
        name: "Overworld Lead",
        tags: &["lead", "nes", "8bit", "square"],
        params: &[
            ("duty", 2.0),
            ("decay", 0.5),
            ("sustain", 0.6),
            ("release", 0.12),
            ("vib_depth", 0.25),
            ("vib_delay", 0.25),
        ],
    },
    Preset {
        name: "Thin Lead",
        tags: &["lead", "nes", "8bit", "bright", "thin"],
        params: &[
            ("duty", 0.0),
            ("decay", 0.8),
            ("sustain", 0.5),
            ("vib_depth", 0.3),
            ("vib_rate", 5.5),
        ],
    },
    Preset {
        name: "Echo Pluck",
        tags: &["pluck", "nes", "8bit", "arp"],
        params: &[("duty", 1.0), ("decay", 0.25), ("sustain", 0.0)],
    },
    Preset {
        name: "Triangle Bass",
        tags: &["bass", "nes", "8bit", "triangle"],
        params: &[
            ("channel", 1.0),
            ("decay", 0.1),
            ("sustain", 1.0),
            ("release", 0.03),
        ],
    },
    Preset {
        name: "Pulse Bass",
        tags: &["bass", "nes", "8bit", "punchy"],
        params: &[
            ("duty", 1.0),
            ("decay", 0.3),
            ("sustain", 0.35),
            ("release", 0.05),
            ("voices", 1.0),
        ],
    },
    Preset {
        name: "Major Arp",
        tags: &["arp", "chord", "nes", "8bit"],
        params: &[
            ("duty", 1.0),
            ("arp", 1.0),
            ("arp_rate", 30.0),
            ("sustain", 0.6),
        ],
    },
    Preset {
        name: "Minor Arp",
        tags: &["arp", "chord", "nes", "8bit", "dark"],
        params: &[
            ("duty", 2.0),
            ("arp", 2.0),
            ("arp_rate", 30.0),
            ("sustain", 0.6),
        ],
    },
    Preset {
        name: "Octave Bounce",
        tags: &["arp", "lead", "nes", "8bit"],
        params: &[
            ("duty", 0.0),
            ("arp", 3.0),
            ("arp_rate", 15.0),
            ("sustain", 0.7),
        ],
    },
    Preset {
        name: "Dual Pulse Chorus",
        tags: &["lead", "pad", "wide", "nes", "8bit"],
        params: &[
            ("channel", 4.0),
            ("duty", 1.0),
            ("detune", 12.0),
            ("attack", 0.02),
            ("sustain", 0.8),
            ("release", 0.3),
            ("vib_depth", 0.15),
        ],
    },
    Preset {
        name: "Pulse Organ",
        tags: &["keys", "organ", "nes", "8bit"],
        params: &[
            ("channel", 3.0),
            ("duty", 2.0),
            ("sustain", 0.9),
            ("release", 0.08),
        ],
    },
    Preset {
        name: "Triangle Kick",
        tags: &["kick", "drum", "nes", "8bit"],
        params: &[
            ("channel", 1.0),
            ("sweep", -480.0),
            ("decay", 0.12),
            ("sustain", 0.0),
            ("release", 0.03),
        ],
    },
    Preset {
        name: "Noise Snare",
        tags: &["snare", "drum", "nes", "8bit"],
        params: &[
            ("channel", 2.0),
            ("decay", 0.18),
            ("sustain", 0.0),
            ("release", 0.05),
        ],
    },
    Preset {
        name: "Noise Hat",
        tags: &["hat", "drum", "nes", "8bit", "bright"],
        params: &[
            ("channel", 2.0),
            ("decay", 0.05),
            ("sustain", 0.0),
            ("release", 0.02),
        ],
    },
    Preset {
        name: "Metal Clank",
        tags: &["perc", "fx", "metallic", "nes", "8bit"],
        params: &[
            ("channel", 2.0),
            ("noise_mode", 1.0),
            ("decay", 0.3),
            ("sustain", 0.0),
        ],
    },
    Preset {
        name: "Laser Zap",
        tags: &["fx", "zap", "nes", "8bit"],
        params: &[
            ("duty", 0.0),
            ("sweep", -240.0),
            ("decay", 0.35),
            ("sustain", 0.0),
        ],
    },
    Preset {
        name: "Power-Up",
        tags: &["fx", "rise", "nes", "8bit"],
        params: &[
            ("duty", 1.0),
            ("sweep", 60.0),
            ("arp", 3.0),
            ("arp_rate", 30.0),
            ("decay", 0.6),
            ("sustain", 0.0),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(s: &mut Chip, blocks: usize) -> f32 {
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
    fn every_channel_sounds_stays_in_range_and_releases() {
        for ch in 0..5 {
            let mut s = Chip::new(48_000.0);
            s.set_param("channel", ch as f32);
            s.set_param("arp", 1.0);
            s.note_on(60, 1.0);
            let p = peak(&mut s, 2);
            assert!(p > 0.01 && p <= 1.5, "channel {ch} peak {p}");
            s.note_off(60);
            peak(&mut s, 10);
            assert!(peak(&mut s, 1) < 1e-3, "channel {ch} still sounding");
        }
    }

    #[test]
    fn a_full_velocity_chord_stays_below_full_scale_in_every_preset() {
        for p in PRESETS {
            let mut s = Chip::new(48_000.0);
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
    fn take(s: &mut Chip, secs: f32) -> Vec<f32> {
        let n = (secs * 48_000.0) as usize;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        l
    }

    /// Frequency from upward zero crossings.
    fn hz(x: &[f32]) -> f32 {
        let ups: Vec<usize> = (1..x.len())
            .filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0)
            .collect();
        if ups.len() < 2 {
            return 0.0;
        }
        (ups.len() - 1) as f32 * 48_000.0 / (ups[ups.len() - 1] - ups[0]) as f32
    }

    fn near(f: f32, pitch: u8) -> bool {
        (f / midi_to_hz(pitch as f32) - 1.0).abs() < 0.03
    }

    fn lead() -> Chip {
        let mut s = Chip::new(48_000.0);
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
    fn arp_steps(s: &mut Chip, steps: usize) -> Vec<f32> {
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
        assert!((8..=16).contains(&PRESETS.len()));
    }

    #[test]
    fn a_duty_sequence_steps_the_pulse_every_few_frames() {
        let mut s = Chip::new(48_000.0);
        s.set_param("duty_seq", 1.0); // Pluck 12.5-25-50, one-shot
        s.set_param("duty_frames", 2.0);
        s.note_on(60, 1.0);
        let mut seen = Vec::new();
        // 2 frames at 60 Hz = 1600 samples a step; watch 8 steps' worth.
        for _ in 0..(8 * 1600 / 320) {
            let (mut l, mut r) = ([0.0; 320], [0.0; 320]);
            s.render(&mut l, &mut r);
            assert!(l.iter().all(|x| x.is_finite() && x.abs() < 2.0));
            let d = s.voices.iter().find(|v| v.pitch == 60).unwrap().duty_now;
            if seen.last() != Some(&d) {
                seen.push(d);
            }
        }
        assert_eq!(seen, [0, 1, 2], "one-shot pluck then holds 50%");
        // A looping sequence keeps going.
        s.set_param("duty_seq", 4.0);
        let mut changes = 0;
        let mut last = s.voices.iter().find(|v| v.pitch == 60).unwrap().duty_now;
        for _ in 0..40 {
            s.render(&mut [0.0; 320], &mut [0.0; 320]);
            let d = s.voices.iter().find(|v| v.pitch == 60).unwrap().duty_now;
            changes += (d != last) as u32;
            last = d;
        }
        assert!(changes >= 4, "wobble stopped after {changes} changes");
    }
}
