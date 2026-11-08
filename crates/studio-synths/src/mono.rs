//! Minimoog Model D-style monosynth: three oscillators (osc 3 doubles as a modulation source),
//! noise, a mixer that can be driven into the 24 dB Moog ladder, filter and loudness
//! contours, glide, and a note stack so releasing a key falls back to the one still held.

use crate::arp::{self, Arp};
use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, DcBlocker, Glide, Ladder, PolyBlepOsc, Waveform};

const RANGES: &[&str] = &["LO", "32'", "16'", "8'", "4'", "2'"];
const WAVES: &[&str] = &[
    "Triangle",
    "Tri-Saw",
    "Saw",
    "Square",
    "Wide Pulse",
    "Narrow Pulse",
];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.mono",
    name: "Mono",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "Minimoog-style monosynth: 3 oscillators, noise, overdriven mixer into the \
                  Moog ladder, filter/loudness contours, glide and legato. Fat basses and leads.",
    params: &[
        ParamInfo::choice("osc1_range", "Range", RANGES, 3).group("Osc 1"),
        ParamInfo::choice("osc1_wave", "Wave", WAVES, 2).group("Osc 1"),
        ParamInfo::choice("osc2_range", "Range", RANGES, 3).group("Osc 2"),
        ParamInfo::new("osc2_freq", "Frequency", -7.0, 7.0, 0.0, Unit::Semitones).group("Osc 2"),
        ParamInfo::choice("osc2_wave", "Wave", WAVES, 2).group("Osc 2"),
        ParamInfo::choice("osc3_range", "Range", RANGES, 3).group("Osc 3"),
        ParamInfo::new("osc3_freq", "Frequency", -7.0, 7.0, 0.0, Unit::Semitones).group("Osc 3"),
        ParamInfo::choice("osc3_wave", "Wave", WAVES, 3).group("Osc 3"),
        ParamInfo::new("osc3_kbd", "Keyboard Control", 0.0, 1.0, 1.0, Unit::Toggle).group("Osc 3"),
        ParamInfo::new("osc1_level", "Osc 1", 0.0, 1.0, 1.0, Unit::Normal).group("Mixer"),
        ParamInfo::new("osc2_level", "Osc 2", 0.0, 1.0, 0.0, Unit::Normal).group("Mixer"),
        ParamInfo::new("osc3_level", "Osc 3", 0.0, 1.0, 0.0, Unit::Normal).group("Mixer"),
        ParamInfo::new("noise_level", "Noise", 0.0, 1.0, 0.0, Unit::Normal).group("Mixer"),
        ParamInfo::choice("noise_type", "Noise Type", &["White", "Pink"], 0).group("Mixer"),
        ParamInfo::new("drive", "Drive", 0.0, 1.0, 0.0, Unit::Normal).group("Mixer"),
        ParamInfo::new("mod_amount", "Mod Amount", 0.0, 1.0, 0.0, Unit::Normal).group("Modulation"),
        ParamInfo::new("mod_mix", "Osc 3 / Noise", 0.0, 1.0, 0.0, Unit::Normal).group("Modulation"),
        ParamInfo::new("osc_mod", "Osc Mod", 0.0, 1.0, 0.0, Unit::Toggle).group("Modulation"),
        ParamInfo::new("filter_mod", "Filter Mod", 0.0, 1.0, 0.0, Unit::Toggle).group("Modulation"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 1_500.0, Unit::Hz).group("Filter"),
        ParamInfo::new("emphasis", "Emphasis", 0.0, 1.0, 0.2, Unit::Normal).group("Filter"),
        ParamInfo::new("contour", "Contour Amount", 0.0, 1.0, 0.4, Unit::Normal).group("Filter"),
        ParamInfo::choice("kbd_track", "Keyboard", &["Off", "1/3", "2/3", "Full"], 1)
            .group("Filter"),
        ParamInfo::new("f_attack", "Attack", 0.001, 10.0, 0.005, Unit::Seconds).group("Filter"),
        ParamInfo::new("f_decay", "Decay", 0.004, 20.0, 0.5, Unit::Seconds).group("Filter"),
        ParamInfo::new("f_sustain", "Sustain", 0.0, 1.0, 0.3, Unit::Normal).group("Filter"),
        ParamInfo::new("a_attack", "Attack", 0.001, 10.0, 0.003, Unit::Seconds).group("Loudness"),
        ParamInfo::new("a_decay", "Decay", 0.004, 20.0, 0.5, Unit::Seconds).group("Loudness"),
        ParamInfo::new("a_sustain", "Sustain", 0.0, 1.0, 1.0, Unit::Normal).group("Loudness"),
        ParamInfo::new("decay_sw", "Decay Switch", 0.0, 1.0, 0.0, Unit::Toggle).group("Loudness"),
        ParamInfo::new("glide", "Glide", 0.0, 3.0, 0.0, Unit::Seconds).group("Keyboard"),
        ParamInfo::new("legato", "Legato", 0.0, 1.0, 1.0, Unit::Toggle).group("Keyboard"),
        ParamInfo::choice("priority", "Priority", &["Last", "Low", "High"], 0).group("Keyboard"),
        ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 0.0, Unit::Normal).group("Keyboard"),
        ParamInfo::new(
            "vel_filter",
            "Velocity > Filter",
            0.0,
            1.0,
            0.0,
            Unit::Normal,
        )
        .group("Keyboard"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
        wheels::BEND_RANGE,
        wheels::WHEEL_VIB,
        arp::MODE,
        arp::RANGE,
        arp::RATE,
        arp::GATE,
        arp::HOLD,
    ],
};

/// Filter coefficients are updated every this many samples.
/// How far the filter closes for the softest note at full `vel_filter`.
const VEL_FILTER_OCT: f32 = 3.0;
const CONTROL: usize = 4;
/// The arpeggiator steps once per this many samples.
const ARP_BLOCK: usize = 16;
const STACK: usize = 16;
/// Scales the mixer so one oscillator peaks around 0.3 at the output.
const MIX: f32 = 0.4;
const OUT: f32 = 0.85;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wave {
    Triangle,
    TriSaw,
    Saw,
    Square,
    Wide,
    Narrow,
}

impl Wave {
    fn from_index(i: f32) -> Self {
        match i.round() as i32 {
            0 => Wave::Triangle,
            1 => Wave::TriSaw,
            3 => Wave::Square,
            4 => Wave::Wide,
            5 => Wave::Narrow,
            _ => Wave::Saw,
        }
    }
}

/// One Model D oscillator: a saw core and a pulse/triangle core at the same frequency.
struct Osc {
    saw: PolyBlepOsc,
    shape: PolyBlepOsc,
    wave: Wave,
    /// Semitones from the 8' range plus the frequency knob.
    offset: f32,
    range: i32,
    freq: f32,
    /// The pitch (semitones) and sample rate the oscillators' frequency was last set for:
    /// while a note holds still, `midi_to_hz` (a `powf`) and `set_freq` need not run again.
    tuned: (f32, f32),
}

impl Osc {
    fn new() -> Self {
        Self {
            saw: PolyBlepOsc::new(Waveform::Saw),
            shape: PolyBlepOsc::new(Waveform::Square),
            wave: Wave::Saw,
            offset: 0.0,
            range: 3,
            freq: 0.0,
            tuned: (f32::NAN, f32::NAN),
        }
    }

    fn set_wave(&mut self, wave: Wave) {
        self.wave = wave;
        let (form, pw) = match wave {
            Wave::Triangle | Wave::TriSaw => (Waveform::Triangle, 0.5),
            Wave::Wide => (Waveform::Square, 0.3),
            Wave::Narrow => (Waveform::Square, 0.12),
            Wave::Saw | Wave::Square => (Waveform::Square, 0.5),
        };
        self.shape.waveform = form;
        self.shape.pulse_width = pw;
    }

    fn update_offset(&mut self) {
        // LO sits three octaves under 32' for sub-audio modulation.
        let octaves = match self.range {
            0 => -5.0,
            r => (r - 3) as f32,
        };
        self.offset = octaves * 12.0 + self.freq;
    }

    /// The next sample at `pitch` (MIDI semitones, fractional).
    #[inline]
    fn next(&mut self, pitch: f32, sr: f32) -> f32 {
        // Bit-for-bit the same pitch: the same frequency as last time, already set.
        if pitch.to_bits() != self.tuned.0.to_bits() || sr.to_bits() != self.tuned.1.to_bits() {
            let hz = midi_to_hz(pitch);
            self.saw.set_freq(hz, sr);
            self.shape.set_freq(hz, sr);
            self.tuned = (pitch, sr);
        }
        let saw = self.saw.next();
        let shape = self.shape.next();
        match self.wave {
            Wave::Saw => saw,
            Wave::TriSaw => 0.5 * (saw + shape),
            _ => shape,
        }
    }
}

pub struct Mono {
    sr: f32,
    oscs: [Osc; 3],
    osc3_kbd: bool,
    levels: [f32; 3],
    noise_level: f32,
    pink: bool,
    noise_state: u32,
    pink_b: [f32; 3],
    drive: f32,
    mod_amount: f32,
    mod_mix: f32,
    osc_mod: bool,
    filter_mod: bool,
    cutoff: f32,
    emphasis: f32,
    contour: f32,
    kbd_track: f32,
    f_adsr: [f32; 3],
    a_adsr: [f32; 3],
    decay_sw: bool,
    glide_time: f32,
    legato: bool,
    priority: u8,
    vel_sens: f32,
    /// Softer notes close the filter by up to `VEL_FILTER_OCT` octaves; full velocity is as set.
    vel_filter: f32,
    gain: f32,

    filter: Ladder,
    /// AC coupling after the filter, as the hardware's: a narrow pulse through a closed filter
    /// is mostly DC otherwise.
    dc: DcBlocker,
    f_env: Adsr,
    a_env: Adsr,
    glide: Glide,
    stack: [u8; STACK],
    held: usize,
    velocity: f32,
    last_osc3: f32,
    f_env_value: f32,
    counter: usize,
    wheels: Wheels,
    arp: Arp,
}

impl Mono {
    pub fn new(sample_rate: f32) -> Self {
        let mut s = Self {
            sr: sample_rate,
            oscs: [Osc::new(), Osc::new(), Osc::new()],
            osc3_kbd: true,
            levels: [1.0, 0.0, 0.0],
            noise_level: 0.0,
            pink: false,
            noise_state: 0x1357_9BDF,
            pink_b: [0.0; 3],
            drive: 0.0,
            mod_amount: 0.0,
            mod_mix: 0.0,
            osc_mod: false,
            filter_mod: false,
            cutoff: 1_500.0,
            emphasis: 0.2,
            contour: 0.4,
            kbd_track: 1.0 / 3.0,
            f_adsr: [0.005, 0.5, 0.3],
            a_adsr: [0.003, 0.5, 1.0],
            decay_sw: false,
            glide_time: 0.0,
            legato: true,
            priority: 0,
            vel_sens: 0.0,
            vel_filter: 0.0,
            gain: 1.0,
            filter: Ladder::new(sample_rate),
            dc: DcBlocker::new(5.0, sample_rate),
            f_env: Adsr::default(),
            a_env: Adsr::default(),
            glide: Glide::new(60.0),
            stack: [0; STACK],
            held: 0,
            velocity: 1.0,
            last_osc3: 0.0,
            f_env_value: 0.0,
            counter: 0,
            wheels: Wheels::new(sample_rate),
            arp: Arp::new(),
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn update_envs(&mut self) {
        let release = |decay: f32| if self.decay_sw { decay } else { 0.012 };
        let [a, d, s] = self.f_adsr;
        self.f_env.set(a, d, s, release(d), self.sr);
        let [a, d, s] = self.a_adsr;
        self.a_env.set(a, d, s, release(d), self.sr);
    }

    /// The note the keyboard plays now, by the priority rule.
    fn current_note(&self) -> Option<u8> {
        let held = &self.stack[..self.held];
        match self.priority {
            1 => held.iter().copied().min(),
            2 => held.iter().copied().max(),
            _ => held.last().copied(),
        }
    }

    fn remove(&mut self, pitch: u8) {
        if let Some(i) = self.stack[..self.held].iter().position(|&p| p == pitch) {
            self.stack.copy_within(i + 1..self.held, i);
            self.held -= 1;
        }
    }

    fn go_to(&mut self, pitch: u8, first: bool) {
        if first || self.glide_time <= 0.0 {
            self.glide.jump(pitch as f32);
        } else {
            self.glide.set_target(pitch as f32);
        }
    }

    #[inline]
    fn noise(&mut self) -> f32 {
        let mut x = self.noise_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.noise_state = x;
        let w = (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0;
        if !self.pink {
            return w;
        }
        let b = &mut self.pink_b;
        b[0] = 0.99765 * b[0] + w * 0.099_046;
        b[1] = 0.96300 * b[1] + w * 0.296_516_4;
        b[2] = 0.57000 * b[2] + w * 1.052_691_3;
        (b[0] + b[1] + b[2] + w * 0.1848) * 0.25
    }

    fn key_on(&mut self, pitch: u8, velocity: f32) {
        let was_held = self.held > 0;
        self.remove(pitch);
        if self.held == STACK {
            self.stack.copy_within(1.., 0);
            self.held -= 1;
        }
        self.stack[self.held] = pitch;
        self.held += 1;
        let Some(note) = self.current_note() else {
            return;
        };
        self.go_to(note, !was_held && !self.a_env.is_active());
        if !was_held || !self.legato {
            self.velocity = velocity.clamp(0.0, 1.0);
            self.f_env.gate_on();
            self.a_env.gate_on();
        }
    }

    fn key_off(&mut self, pitch: u8) {
        self.remove(pitch);
        match self.current_note() {
            // Back to the key still held, without retriggering the contours.
            Some(note) => self.go_to(note, false),
            None => {
                self.f_env.gate_off();
                self.a_env.gate_off();
            }
        }
    }

    fn release_keys(&mut self) {
        self.held = 0;
        self.f_env.gate_off();
        self.a_env.gate_off();
    }

    fn render_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.a_env.is_active() {
            self.wheels.settle();
            return;
        }
        let sr = self.sr;
        let drive_gain = 1.0 + 5.0 * self.drive * self.drive;
        let out_gain = OUT * self.gain * (1.0 - self.vel_sens * (1.0 - self.velocity))
            / (1.0 + 1.5 * self.drive);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let wheel_semis = self.wheels.tick();
            let note = self.glide.next() + wheel_semis;
            let noise = self.noise();
            let modv =
                self.mod_amount * ((1.0 - self.mod_mix) * self.last_osc3 + self.mod_mix * noise);

            if self.counter == 0 {
                // The mod wheel also opens the filter, up to half an octave.
                let mut octaves = self.contour * self.f_env_value * 6.0
                    + self.kbd_track * (note - 60.0) / 12.0
                    - self.vel_filter * VEL_FILTER_OCT * (1.0 - self.velocity)
                    + self.wheels.wheel() * 0.5;
                if self.filter_mod {
                    octaves += modv * 4.0;
                }
                self.filter.set(self.cutoff * octaves.exp2(), self.emphasis);
            }
            self.counter = (self.counter + 1) % CONTROL;

            let pitch_mod = if self.osc_mod { modv * 12.0 } else { 0.0 };
            let o1 = note + self.oscs[0].offset + pitch_mod;
            let o2 = note + self.oscs[1].offset + pitch_mod;
            let base3 = if self.osc3_kbd { note } else { 60.0 };
            let o3 = base3 + self.oscs[2].offset;
            let s1 = self.oscs[0].next(o1, sr);
            let s2 = self.oscs[1].next(o2, sr);
            let s3 = self.oscs[2].next(o3, sr);
            self.last_osc3 = s3;

            let mix = (s1 * self.levels[0]
                + s2 * self.levels[1]
                + s3 * self.levels[2]
                + noise * self.noise_level)
                * MIX
                * drive_gain;
            self.f_env_value = self.f_env.next();
            let y = self.dc.process(self.filter.process(mix)) * self.a_env.next() * out_gain;
            *l += y;
            *r += y;
        }
    }
}

impl Instrument for Mono {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let osc = |id: &str| id.as_bytes().get(3).map(|b| (b - b'1') as usize);
        match id {
            "osc1_range" | "osc2_range" | "osc3_range" => {
                let o = &mut self.oscs[osc(id).unwrap_or(0).min(2)];
                o.range = value.round().clamp(0.0, 5.0) as i32;
                o.update_offset();
            }
            "osc2_freq" | "osc3_freq" => {
                let o = &mut self.oscs[osc(id).unwrap_or(1).min(2)];
                o.freq = value;
                o.update_offset();
            }
            "osc1_wave" | "osc2_wave" | "osc3_wave" => {
                self.oscs[osc(id).unwrap_or(0).min(2)].set_wave(Wave::from_index(value))
            }
            "osc3_kbd" => self.osc3_kbd = value >= 0.5,
            "osc1_level" | "osc2_level" | "osc3_level" => {
                self.levels[osc(id).unwrap_or(0).min(2)] = value
            }
            "noise_level" => self.noise_level = value,
            "noise_type" => self.pink = value >= 0.5,
            "drive" => self.drive = value,
            "mod_amount" => self.mod_amount = value,
            "mod_mix" => self.mod_mix = value,
            "osc_mod" => self.osc_mod = value >= 0.5,
            "filter_mod" => self.filter_mod = value >= 0.5,
            "cutoff" => self.cutoff = value,
            "emphasis" => self.emphasis = value,
            "contour" => self.contour = value,
            "kbd_track" => self.kbd_track = value.round().clamp(0.0, 3.0) / 3.0,
            "f_attack" => self.f_adsr[0] = value,
            "f_decay" => self.f_adsr[1] = value,
            "f_sustain" => self.f_adsr[2] = value,
            "a_attack" => self.a_adsr[0] = value,
            "a_decay" => self.a_adsr[1] = value,
            "a_sustain" => self.a_adsr[2] = value,
            "decay_sw" => self.decay_sw = value >= 0.5,
            "glide" => {
                self.glide_time = value;
                self.glide.set_time(value, self.sr);
            }
            "legato" => self.legato = value >= 0.5,
            "priority" => self.priority = value.round().clamp(0.0, 2.0) as u8,
            "vel_sens" => self.vel_sens = value,
            "vel_filter" => self.vel_filter = value,
            "gain" => self.gain = db_to_gain(value),
            _ => {
                if !self.wheels.set_param(id, value) {
                    let was = self.arp.enabled();
                    if self.arp.set_param(id, value) && !was && self.arp.enabled() {
                        // Keys played straight give way to the arpeggio.
                        self.release_keys();
                    }
                }
                return;
            }
        }
        if id.starts_with("f_") || id.starts_with("a_") || id == "decay_sw" {
            self.update_envs();
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.arp.key_on(pitch, velocity);
        if !self.arp.enabled() {
            self.key_on(pitch, velocity);
        }
    }

    fn note_off(&mut self, pitch: u8) {
        self.arp.key_off(pitch);
        if !self.arp.enabled() {
            self.key_off(pitch);
        }
    }

    fn all_notes_off(&mut self) {
        self.arp.clear();
        self.release_keys();
    }

    fn pitch_bend(&mut self, bend: f32) {
        self.wheels.set_bend(bend);
    }

    fn mod_wheel(&mut self, amount: f32) {
        self.wheels.set_wheel(amount);
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.arp.set_tempo(bpm);
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let mut start = 0;
        while start < n {
            let len = (n - start).min(ARP_BLOCK);
            let step = self.arp.step(len, self.sr);
            if let Some(pitch) = step.off {
                self.key_off(pitch);
            }
            if let Some((pitch, velocity)) = step.on {
                self.key_on(pitch, velocity);
            }
            self.render_block(
                &mut left[start..start + len],
                &mut right[start..start + len],
            );
            start += len;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Classic Moog Bass",
        tags: &["bass", "70s", "fat", "warm", "classic"],
        params: &[
            ("osc1_range", 2.0),
            ("osc2_range", 2.0),
            ("osc2_level", 0.8),
            ("osc2_freq", 0.06),
            ("osc3_range", 1.0),
            ("osc3_level", 0.5),
            ("cutoff", 280.0),
            ("emphasis", 0.3),
            ("contour", 0.55),
            ("f_decay", 0.4),
            ("f_sustain", 0.2),
            ("a_decay", 0.3),
            ("a_sustain", 0.85),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "Funk Bass",
        tags: &["bass", "funk", "70s", "punchy", "resonant"],
        params: &[
            ("osc1_range", 2.0),
            ("osc1_wave", 3.0),
            ("osc2_range", 2.0),
            ("osc2_level", 0.7),
            ("cutoff", 300.0),
            ("emphasis", 0.6),
            ("contour", 0.7),
            ("f_decay", 0.25),
            ("f_sustain", 0.0),
            ("a_decay", 0.4),
            ("a_sustain", 0.6),
            ("vel_sens", 0.4),
            ("vel_filter", 0.6),
        ],
    },
    Preset {
        name: "Sub Bass",
        tags: &["bass", "sub", "deep", "dark"],
        params: &[
            ("osc1_range", 1.0),
            ("osc1_wave", 0.0),
            ("osc2_range", 2.0),
            ("osc2_wave", 3.0),
            ("osc2_level", 0.35),
            ("cutoff", 220.0),
            ("emphasis", 0.0),
            ("contour", 0.2),
            ("kbd_track", 2.0),
            ("a_sustain", 1.0),
            ("decay_sw", 1.0),
            ("a_decay", 0.15),
        ],
    },
    Preset {
        name: "Lucky Lead",
        tags: &["lead", "70s", "glide", "prog", "vibrato"],
        params: &[
            ("osc2_level", 0.9),
            ("osc2_freq", 0.08),
            ("osc2_wave", 3.0),
            ("osc3_range", 0.0),
            ("osc3_wave", 0.0),
            ("osc3_kbd", 0.0),
            ("osc3_freq", 1.0),
            ("mod_amount", 0.12),
            ("osc_mod", 1.0),
            ("glide", 0.18),
            ("cutoff", 1_800.0),
            ("emphasis", 0.3),
            ("contour", 0.35),
            ("f_attack", 0.05),
            ("f_decay", 1.2),
            ("f_sustain", 0.5),
            ("kbd_track", 2.0),
            ("decay_sw", 1.0),
            ("a_decay", 0.4),
            ("gain", -2.0),
        ],
    },
    Preset {
        name: "P-Funk Lead",
        tags: &["lead", "funk", "squelchy", "glide"],
        params: &[
            ("osc1_wave", 3.0),
            ("osc2_level", 0.8),
            ("osc2_freq", -0.1),
            ("glide", 0.1),
            ("cutoff", 700.0),
            ("emphasis", 0.55),
            ("contour", 0.6),
            ("f_attack", 0.02),
            ("f_decay", 0.6),
            ("f_sustain", 0.3),
            ("kbd_track", 2.0),
            ("gain", -1.0),
        ],
    },
    Preset {
        name: "Solo Lead",
        tags: &["lead", "bright", "driven", "rock"],
        params: &[
            ("osc2_level", 1.0),
            ("osc2_freq", 0.1),
            ("osc3_level", 0.8),
            ("osc3_freq", -0.07),
            ("osc3_wave", 2.0),
            ("drive", 0.45),
            ("cutoff", 2_500.0),
            ("emphasis", 0.25),
            ("contour", 0.3),
            ("kbd_track", 3.0),
            ("glide", 0.05),
            ("vel_filter", 0.3),
        ],
    },
    Preset {
        name: "Acid Squelch",
        tags: &["bass", "acid", "resonant", "squelchy"],
        params: &[
            ("osc1_range", 2.0),
            ("cutoff", 350.0),
            ("emphasis", 0.85),
            ("contour", 0.75),
            ("f_decay", 0.18),
            ("f_sustain", 0.0),
            ("glide", 0.06),
            ("drive", 0.3),
            ("vel_sens", 0.3),
            ("vel_filter", 0.5),
        ],
    },
    Preset {
        name: "Mono Brass",
        tags: &["brass", "70s", "fat", "bright"],
        params: &[
            ("osc2_level", 1.0),
            ("osc2_freq", 0.07),
            ("osc3_level", 0.8),
            ("osc3_wave", 2.0),
            ("osc3_freq", -0.07),
            ("cutoff", 600.0),
            ("emphasis", 0.1),
            ("contour", 0.55),
            ("f_attack", 0.08),
            ("f_decay", 0.6),
            ("f_sustain", 0.6),
            ("a_attack", 0.03),
            ("decay_sw", 1.0),
            ("a_decay", 0.25),
            ("vel_filter", 0.5),
            ("gain", -1.0),
        ],
    },
    Preset {
        name: "Breath Flute",
        tags: &["flute", "soft", "woodwind", "lead"],
        params: &[
            ("osc1_wave", 0.0),
            ("noise_level", 0.12),
            ("noise_type", 1.0),
            ("osc3_range", 0.0),
            ("osc3_wave", 0.0),
            ("osc3_kbd", 0.0),
            ("osc3_freq", 2.0),
            ("mod_amount", 0.08),
            ("osc_mod", 1.0),
            ("cutoff", 1_800.0),
            ("emphasis", 0.1),
            ("contour", 0.15),
            ("kbd_track", 3.0),
            ("a_attack", 0.08),
            ("decay_sw", 1.0),
            ("a_decay", 0.2),
        ],
    },
    Preset {
        name: "Percussive Pluck",
        tags: &["pluck", "percussive", "short"],
        params: &[
            ("osc1_wave", 5.0),
            ("osc2_level", 0.6),
            ("osc2_freq", 0.05),
            ("cutoff", 500.0),
            ("emphasis", 0.4),
            ("contour", 0.65),
            ("f_decay", 0.2),
            ("f_sustain", 0.0),
            ("a_decay", 0.4),
            ("a_sustain", 0.0),
            ("decay_sw", 1.0),
            ("legato", 0.0),
            ("vel_sens", 0.5),
            ("vel_filter", 0.6),
            ("gain", 5.0),
        ],
    },
    Preset {
        name: "Laser Zap",
        tags: &["fx", "zap", "laser", "resonant"],
        params: &[
            ("osc1_level", 0.3),
            ("noise_level", 0.05),
            ("gain", 6.0),
            ("cutoff", 150.0),
            ("emphasis", 1.0),
            ("contour", 1.0),
            ("kbd_track", 3.0),
            ("f_decay", 0.25),
            ("f_sustain", 0.0),
            ("a_decay", 0.35),
            ("a_sustain", 0.0),
            ("decay_sw", 1.0),
            ("legato", 0.0),
        ],
    },
    Preset {
        name: "Thick Unison",
        tags: &["bass", "lead", "fat", "driven", "wide"],
        params: &[
            ("osc1_range", 2.0),
            ("osc2_range", 2.0),
            ("osc2_level", 1.0),
            ("osc2_freq", 0.12),
            ("osc3_range", 2.0),
            ("osc3_level", 1.0),
            ("osc3_wave", 2.0),
            ("osc3_freq", -0.12),
            ("drive", 0.5),
            ("cutoff", 900.0),
            ("emphasis", 0.2),
            ("contour", 0.4),
        ],
    },
    Preset {
        name: "Wobble Bass",
        tags: &["bass", "wobble", "lfo", "modern"],
        params: &[
            ("osc1_range", 2.0),
            ("osc2_range", 2.0),
            ("osc2_wave", 3.0),
            ("osc2_level", 0.8),
            ("osc3_range", 0.0),
            ("osc3_wave", 0.0),
            ("osc3_kbd", 0.0),
            ("osc3_freq", 5.0),
            ("mod_amount", 0.6),
            ("filter_mod", 1.0),
            ("cutoff", 500.0),
            ("emphasis", 0.5),
            ("contour", 0.0),
            ("drive", 0.3),
        ],
    },
    Preset {
        name: "Bouncy Bass",
        tags: &["bass", "70s", "warm", "mono"],
        params: &[
            ("osc1_range", 2.0),
            ("osc2_range", 2.0),
            ("osc2_wave", 3.0),
            ("osc2_level", 0.6),
            ("cutoff", 350.0),
            ("emphasis", 0.5),
            ("contour", 0.6),
            ("f_decay", 0.18),
            ("f_sustain", 0.1),
            ("a_decay", 0.3),
            ("a_sustain", 0.9),
            ("glide", 0.04),
            ("gain", 3.5),
        ],
    },
    Preset {
        name: "Octave Lead",
        tags: &["lead", "70s", "bright", "mono"],
        params: &[
            ("osc2_range", 4.0),
            ("osc2_level", 0.7),
            ("osc2_freq", 0.05),
            ("cutoff", 2_500.0),
            ("emphasis", 0.25),
            ("contour", 0.3),
            ("f_decay", 0.8),
            ("f_sustain", 0.5),
            ("kbd_track", 2.0),
            ("glide", 0.1),
            ("gain", -3.5),
        ],
    },
    Preset {
        name: "Mellow Triangle Lead",
        tags: &["lead", "soft", "mono", "vintage"],
        params: &[
            ("osc1_wave", 0.0),
            ("osc2_wave", 0.0),
            ("osc2_level", 0.5),
            ("osc2_freq", 0.04),
            ("osc3_range", 0.0),
            ("osc3_wave", 0.0),
            ("osc3_kbd", 0.0),
            ("osc3_freq", 2.0),
            ("mod_amount", 0.08),
            ("osc_mod", 1.0),
            ("cutoff", 3_000.0),
            ("emphasis", 0.0),
            ("contour", 0.1),
            ("glide", 0.08),
            ("gain", -5.0),
        ],
    },
    Preset {
        name: "Filter Swell",
        tags: &["lead", "pad", "warm", "mono"],
        params: &[
            ("osc2_level", 0.8),
            ("osc2_freq", 0.1),
            ("osc3_level", 0.6),
            ("osc3_freq", -0.08),
            ("cutoff", 300.0),
            ("emphasis", 0.35),
            ("contour", 0.6),
            ("f_attack", 1.2),
            ("f_decay", 2.0),
            ("f_sustain", 0.6),
            ("a_attack", 0.4),
            ("a_sustain", 1.0),
            ("gain", 0.0),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    /// High-frequency share of a signal: energy of its first difference over its energy.
    fn brightness(x: &[f32]) -> f32 {
        let e: f32 = x.iter().map(|v| v * v).sum();
        let d: f32 = x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
        d / e.max(1e-12)
    }

    #[test]
    fn velocity_to_filter_darkens_soft_notes_only() {
        let tone = |vel_filter: f32, velocity: f32| {
            let mut s = Mono::new(48_000.0);
            s.set_param("cutoff", 2_000.0);
            s.set_param("vel_filter", vel_filter);
            s.note_on(48, velocity);
            let (mut l, mut r) = (vec![0.0; 9_600], vec![0.0; 9_600]);
            s.render(&mut l, &mut r);
            brightness(&l[4_800..])
        };
        assert_eq!(tone(1.0, 1.0), tone(0.0, 1.0), "full velocity plays as set");
        assert!(
            tone(1.0, 0.2) < 0.5 * tone(1.0, 1.0),
            "a soft note is darker"
        );
        assert_eq!(tone(0.0, 0.2), tone(0.0, 1.0), "off by default");
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Mono::new(48_000.0);
        s.note_on(48, 1.0);
        let (mut l, mut r) = (vec![0.0; 9_600], vec![0.0; 9_600]);
        s.render(&mut l, &mut r);
        let p = peak(&l);
        assert!(l.iter().all(|x| x.is_finite()));
        assert!(p > 0.1 && p < 0.8, "peak {p}");
        s.note_off(48);
        for _ in 0..5 {
            l.fill(0.0);
            r.fill(0.0);
            s.render(&mut l, &mut r);
        }
        assert!(peak(&l) < 1e-3);
    }

    #[test]
    fn legato_returns_to_the_held_note_without_retrigger() {
        let mut s = Mono::new(48_000.0);
        s.set_param("glide", 0.0);
        s.note_on(60, 1.0);
        s.note_on(67, 1.0);
        assert_eq!(s.current_note(), Some(67));
        let (mut l, mut r) = (vec![0.0; 480], vec![0.0; 480]);
        s.render(&mut l, &mut r);
        s.note_off(67);
        assert_eq!(s.current_note(), Some(60));
        assert_eq!(s.glide.target(), 60.0);
        assert!(s.a_env.is_active());
        s.render(&mut l, &mut r);
        assert!(peak(&l) > 0.05, "still sounding");
        // Low-note priority keeps the lowest key.
        s.set_param("priority", 1.0);
        s.note_on(72, 1.0);
        assert_eq!(s.current_note(), Some(60));
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = Mono::new(48_000.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.8);
    }

    #[test]
    fn presets_are_valid_and_stay_in_range() {
        assert!((10..=32).contains(&PRESETS.len()));
        for preset in PRESETS {
            let mut s = Mono::new(48_000.0);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            s.note_on(45, 1.0);
            let (mut l, mut r) = (vec![0.0; 12_000], vec![0.0; 12_000]);
            s.render(&mut l, &mut r);
            let p = peak(&l);
            assert!(l.iter().all(|x| x.is_finite()), "{}", preset.name);
            assert!(p > 0.01 && p < 2.0, "{}: peak {p}", preset.name);
        }
    }

    #[test]
    fn the_arpeggiator_walks_the_held_keys_and_stops_on_release() {
        let mut s = Mono::new(48_000.0);
        s.set_param("arp", 1.0);
        s.set_tempo(120.0);
        for p in [48, 52, 55] {
            s.note_on(p, 1.0);
        }
        // 1/16 at 120 bpm = 6000 samples a step: the glide target walks up the chord.
        let mut notes = Vec::new();
        for _ in 0..4 {
            let (mut l, mut r) = (vec![0.0; 6_000], vec![0.0; 6_000]);
            s.render(&mut l, &mut r);
            assert!(l.iter().all(|x| x.is_finite() && x.abs() < 1.0));
            notes.push(s.glide.target());
        }
        assert_eq!(notes, [48.0, 52.0, 55.0, 48.0]);
        for p in [48, 52, 55] {
            s.note_off(p);
        }
        let (mut l, mut r) = (vec![0.0; 9_600], vec![0.0; 9_600]);
        s.render(&mut l, &mut r);
        assert!(!s.a_env.is_active());
    }

    #[test]
    fn a_narrow_pulse_through_a_closed_filter_has_no_dc_offset() {
        let mut s = Mono::new(48_000.0);
        for (id, v) in [("osc1_wave", 5.0), ("cutoff", 300.0), ("a_sustain", 1.0)] {
            s.set_param(id, v);
        }
        s.note_on(48, 1.0);
        let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
        s.render(&mut l, &mut r);
        // After the blocker settles (a few of its 32 ms time constants).
        let tail = &l[9_600..];
        let mean = tail.iter().sum::<f32>() / tail.len() as f32;
        let rms = (tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32).sqrt();
        assert!(rms > 0.01, "silent");
        assert!(mean.abs() < 0.05 * rms, "DC {mean} with RMS {rms}");
    }
}
