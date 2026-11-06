//! Oberheim OB-X / OB-Xa-style polysynth: eight voices, each with two VCOs (saw and pulse,
//! mixable, a shared pulse width; osc 2 detunable and hard-synced to osc 1), noise, an SEM-style
//! state-variable filter (12 dB or cascaded 24 dB low-pass, band-pass, high-pass, notch), filter
//! and amp ADSRs, Poly-Mod (filter envelope and osc 2 into osc 1 pitch and the filter), an LFO
//! into pitch, pulse width and filter, a unison stack, a per-voice stereo pan spread, glide, and
//! a Slop control that detunes each voice a little and lets it drift slowly, as the hardware did.

use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, DcBlocker, Drift, Glide, Svf, Vco};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.obx",
    name: "OB-X",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "OB-X/OB-Xa-style 8-voice poly: two VCOs with sync, an SEM-style 12/24 dB \
                  state-variable filter with band, high and notch modes, Poly-Mod, unison \
                  stack, voice pan spread and slop. Brass, strings, pads, big stabs.",
    params: &[
        ParamInfo::new("o1_saw", "Saw", 0.0, 1.0, 1.0, Unit::Toggle).group("Osc 1"),
        ParamInfo::new("o1_pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Toggle).group("Osc 1"),
        ParamInfo::new("o1_level", "Level", 0.0, 1.0, 1.0, Unit::Normal).group("Osc 1"),
        ParamInfo::new("o2_freq", "Frequency", -24.0, 24.0, 0.0, Unit::Semitones).group("Osc 2"),
        ParamInfo::new("o2_detune", "Detune", -50.0, 50.0, 7.0, Unit::Cents).group("Osc 2"),
        ParamInfo::new("o2_saw", "Saw", 0.0, 1.0, 1.0, Unit::Toggle).group("Osc 2"),
        ParamInfo::new("o2_pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Toggle).group("Osc 2"),
        ParamInfo::new("o2_level", "Level", 0.0, 1.0, 0.8, Unit::Normal).group("Osc 2"),
        ParamInfo::new("sync", "Sync 2 > 1", 0.0, 1.0, 0.0, Unit::Toggle).group("Osc 2"),
        ParamInfo::new("pw", "Pulse Width", 0.0, 1.0, 0.5, Unit::Normal).group("Oscillators"),
        ParamInfo::new("octave", "Octave", -2.0, 2.0, 0.0, Unit::Generic).group("Oscillators"),
        ParamInfo::new("noise", "Noise", 0.0, 1.0, 0.0, Unit::Normal).group("Oscillators"),
        ParamInfo::new("cutoff", "Cutoff", 30.0, 18_000.0, 2_000.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.15, Unit::Normal).group("Filter"),
        ParamInfo::choice(
            "f_mode",
            "Mode",
            &["LP 12", "LP 24", "Band", "High", "Notch"],
            0,
        )
        .group("Filter"),
        ParamInfo::new("env_amt", "Env Amount", 0.0, 1.0, 0.4, Unit::Normal).group("Filter"),
        ParamInfo::choice("kbd", "Keyboard", &["Off", "Half", "Full"], 1).group("Filter"),
        ParamInfo::new("f_attack", "Attack", 0.001, 10.0, 0.005, Unit::Seconds).group("Filter Env"),
        ParamInfo::new("f_decay", "Decay", 0.005, 10.0, 0.6, Unit::Seconds).group("Filter Env"),
        ParamInfo::new("f_sustain", "Sustain", 0.0, 1.0, 0.4, Unit::Normal).group("Filter Env"),
        ParamInfo::new("f_release", "Release", 0.005, 10.0, 0.4, Unit::Seconds).group("Filter Env"),
        ParamInfo::new("amp_attack", "Attack", 0.001, 10.0, 0.003, Unit::Seconds).group("Amp Env"),
        ParamInfo::new("amp_decay", "Decay", 0.005, 10.0, 0.5, Unit::Seconds).group("Amp Env"),
        ParamInfo::new("amp_sustain", "Sustain", 0.0, 1.0, 0.9, Unit::Normal).group("Amp Env"),
        ParamInfo::new("amp_release", "Release", 0.005, 10.0, 0.3, Unit::Seconds).group("Amp Env"),
        ParamInfo::new("pm_fenv", "Filter Env", 0.0, 1.0, 0.0, Unit::Normal).group("Poly-Mod"),
        ParamInfo::new("pm_osc2", "Osc 2", 0.0, 1.0, 0.0, Unit::Normal).group("Poly-Mod"),
        ParamInfo::new("pm_freq1", "Freq 1", 0.0, 1.0, 1.0, Unit::Toggle).group("Poly-Mod"),
        ParamInfo::new("pm_filter", "Filter", 0.0, 1.0, 0.0, Unit::Toggle).group("Poly-Mod"),
        ParamInfo::new("lfo_rate", "Rate", 0.05, 30.0, 5.0, Unit::Hz).group("LFO"),
        ParamInfo::choice("lfo_wave", "Wave", &["Sine", "Square", "S/H"], 0).group("LFO"),
        ParamInfo::new("lfo_freq", "Freq Mod", 0.0, 1.0, 0.0, Unit::Normal).group("LFO"),
        ParamInfo::new("lfo_pwm", "PW Mod", 0.0, 1.0, 0.0, Unit::Normal).group("LFO"),
        ParamInfo::new("lfo_filter", "Filter Mod", 0.0, 1.0, 0.0, Unit::Normal).group("LFO"),
        ParamInfo::new("glide", "Glide", 0.0, 2.0, 0.0, Unit::Seconds).group("Performance"),
        ParamInfo::new("unison", "Unison", 0.0, 1.0, 0.0, Unit::Toggle).group("Performance"),
        ParamInfo::new(
            "unison_detune",
            "Unison Detune",
            0.0,
            1.0,
            0.3,
            Unit::Normal,
        )
        .group("Performance"),
        ParamInfo::new("spread", "Voice Pan", 0.0, 1.0, 0.4, Unit::Normal).group("Performance"),
        ParamInfo::new("slop", "Slop", 0.0, 1.0, 0.3, Unit::Normal).group("Performance"),
        ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 0.0, Unit::Normal).group("Performance"),
        ParamInfo::new(
            "vel_filter",
            "Velocity > Filter",
            0.0,
            1.0,
            0.0,
            Unit::Normal,
        )
        .group("Performance"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
        wheels::BEND_RANGE,
    ],
};

/// How far the filter closes for the softest note at full `vel_filter`.
const VEL_FILTER_OCT: f32 = 3.0;
const VOICES: usize = 8;
/// Pitch, pulse width and filter coefficients are updated every `CONTROL` samples.
const CONTROL: usize = 4;
const STACK: usize = 16;
const MIX: f32 = 0.4;
const OUT: f32 = 0.42;
/// Slow random wander of each voice under full slop: Hz, semitones, filter octaves.
const DRIFT_HZ: f32 = 0.35;
const DRIFT_SEMIS: f32 = 0.08;
const DRIFT_OCT: f32 = 0.1;

/// Filter modes, as in `f_mode`.
const LP12: u8 = 0;
const LP24: u8 = 1;
const BAND: u8 = 2;
const HIGH: u8 = 3;
const NOTCH: u8 = 4;

struct Voice {
    pitch: u8,
    velocity: f32,
    age: u64,
    held: bool,
    glide: Glide,
    o1: Vco,
    o2: Vco,
    f1: Svf,
    f2: Svf,
    fenv: Adsr,
    aenv: Adsr,
    /// Fixed per-voice offsets from slop: semitones (osc 1, osc 2) and filter octaves.
    tune: [f32; 2],
    cut_off: f32,
    wander: Drift,
    wander_value: f32,
    /// Unison spread in semitones.
    spread: f32,
    /// Equal-power gains for this voice's place in the stereo field.
    pan: [f32; 2],
    counter: usize,
    hz1: f32,
    /// Osc 2's previous output, for audio-rate Poly-Mod.
    o2_last: f32,
    fenv_value: f32,
}

pub struct Obx {
    sr: f32,
    voices: Vec<Voice>,
    clock: u64,
    rng: u32,
    noise_state: u32,

    o1_waves: [bool; 2],
    o2_waves: [bool; 2],
    levels: [f32; 3],
    o2_freq: f32,
    o2_detune: f32,
    sync: bool,
    pw: f32,
    octave: f32,
    cutoff: f32,
    resonance: f32,
    mode: u8,
    env_amt: f32,
    kbd: f32,
    f_adsr: [f32; 4],
    a_adsr: [f32; 4],
    pm_fenv: f32,
    pm_osc2: f32,
    pm_freq1: bool,
    pm_filter: bool,
    lfo_inc: f32,
    lfo_phase: f32,
    lfo_wave: u8,
    lfo_hold: f32,
    lfo_depth: [f32; 3],
    glide_time: f32,
    unison: bool,
    unison_detune: f32,
    spread: f32,
    slop: f32,
    vel_sens: f32,
    vel_filter: f32,
    gain: f32,
    /// Bend, and the mod wheel, which adds vibrato through the LFO.
    wheels: Wheels,
    /// The output coupling capacitors: off-centre pulses and the mix stage carry an offset.
    dc: [DcBlocker; 2],

    stack: [u8; STACK],
    held: usize,
}

impl Obx {
    pub fn new(sample_rate: f32) -> Self {
        let control_rate = sample_rate / CONTROL as f32;
        let voices = (0..VOICES)
            .map(|i| {
                let mut wander = Drift::new(0x0B0E_0001 + 7_919 * i as u32);
                wander.set_rate(DRIFT_HZ * (0.8 + 0.07 * i as f32), control_rate);
                Voice {
                    pitch: 60,
                    velocity: 0.0,
                    age: 0,
                    held: false,
                    glide: Glide::new(60.0),
                    o1: Vco::default(),
                    o2: Vco::default(),
                    f1: Svf::default(),
                    f2: Svf::default(),
                    fenv: Adsr::default(),
                    aenv: Adsr::default(),
                    tune: [0.0; 2],
                    cut_off: 0.0,
                    wander,
                    wander_value: 0.0,
                    spread: 0.0,
                    pan: [std::f32::consts::FRAC_1_SQRT_2; 2],
                    counter: 0,
                    hz1: 0.0,
                    o2_last: 0.0,
                    fenv_value: 0.0,
                }
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            voices,
            clock: 0,
            rng: 0x0BE4_A11E,
            noise_state: 0x5EED_0B0E,
            o1_waves: [true, false],
            o2_waves: [true, false],
            levels: [1.0, 0.8, 0.0],
            o2_freq: 0.0,
            o2_detune: 7.0,
            sync: false,
            pw: 0.5,
            octave: 0.0,
            cutoff: 2_000.0,
            resonance: 0.15,
            mode: LP12,
            env_amt: 0.4,
            kbd: 0.5,
            f_adsr: [0.005, 0.6, 0.4, 0.4],
            a_adsr: [0.003, 0.5, 0.9, 0.3],
            pm_fenv: 0.0,
            pm_osc2: 0.0,
            pm_freq1: true,
            pm_filter: false,
            lfo_inc: 0.0,
            lfo_phase: 0.0,
            lfo_wave: 0,
            lfo_hold: 0.0,
            lfo_depth: [0.0; 3],
            glide_time: 0.0,
            unison: false,
            unison_detune: 0.3,
            spread: 0.4,
            slop: 0.3,
            vel_sens: 0.0,
            vel_filter: 0.0,
            gain: 1.0,
            wheels: Wheels::new(sample_rate),
            dc: [DcBlocker::new(5.0, sample_rate); 2],
            stack: [0; STACK],
            held: 0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        // The wheel adds vibrato through the LFO instead of the shared sine vibrato.
        s.wheels.set_param("wheel_vib", 0.0);
        s
    }

    fn update_envs(&mut self) {
        let [a, d, s, r] = self.f_adsr;
        let [aa, ad, as_, ar] = self.a_adsr;
        for v in &mut self.voices {
            v.fenv.set(a, d, s, r, self.sr);
            v.aenv.set(aa, ad, as_, ar, self.sr);
        }
    }

    /// Unison detune and pan positions, from `unison`, `unison_detune` and `spread`.
    fn update_layout(&mut self) {
        let n = (VOICES - 1) as f32;
        for (i, v) in self.voices.iter_mut().enumerate() {
            let x = i as f32 / n * 2.0 - 1.0;
            v.spread = if self.unison {
                x * self.unison_detune * 0.3
            } else {
                0.0
            };
            // The OB-X's per-voice pan pots, set alternately left and right across the voices.
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            let place = side * (0.35 + 0.65 * (i / 2) as f32 / ((VOICES / 2 - 1) as f32));
            let angle = (place * self.spread + 1.0) * std::f32::consts::FRAC_PI_4;
            v.pan = [angle.cos(), angle.sin()];
        }
    }

    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }

    fn start_voice(&mut self, i: usize, pitch: u8, velocity: f32, retrigger: bool) {
        let tune = [
            self.rand() * self.slop * 0.1,
            self.rand() * self.slop * 0.12,
        ];
        let cut_off = self.rand() * self.slop * 0.15;
        let (p1, p2) = (self.rand(), self.rand());
        let glide = self.glide_time;
        let v = &mut self.voices[i];
        let first = !v.aenv.is_active();
        v.pitch = pitch;
        v.velocity = velocity.clamp(0.0, 1.0);
        v.held = true;
        v.tune = tune;
        v.cut_off = cut_off;
        if first {
            // Free-running oscillators: a fresh voice starts anywhere in its cycle.
            v.o1.set_phase(p1);
            v.o2.set_phase(p2);
            v.f1.reset();
            v.f2.reset();
            v.counter = 0;
        }
        if first || glide <= 0.0 {
            v.glide.jump(pitch as f32);
        } else {
            v.glide.set_target(pitch as f32);
        }
        if retrigger || first {
            v.fenv.gate_on();
            v.aenv.gate_on();
        }
    }

    fn remove(&mut self, pitch: u8) {
        if let Some(i) = self.stack[..self.held].iter().position(|&p| p == pitch) {
            self.stack.copy_within(i + 1..self.held, i);
            self.held -= 1;
        }
    }

    #[inline]
    fn noise(&mut self) -> f32 {
        let mut x = self.noise_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.noise_state = x;
        (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }

    /// Advances the LFO one sample; -1..1.
    #[inline]
    fn lfo(&mut self) -> f32 {
        self.lfo_phase += self.lfo_inc;
        if self.lfo_phase >= 1.0 {
            self.lfo_phase -= 1.0;
            if self.lfo_wave == 2 {
                self.lfo_hold = self.noise();
            }
        }
        let p = self.lfo_phase;
        match self.lfo_wave {
            1 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            2 => self.lfo_hold,
            _ => (p * std::f32::consts::TAU).sin(),
        }
    }
}

/// The SEM's soft input stage: gentle, level-preserving saturation for hot mixes.
#[inline]
fn soft(x: f32) -> f32 {
    x / (1.0 + x * x * 0.25).sqrt()
}

impl Instrument for Obx {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let on = value >= 0.5;
        match id {
            "o1_saw" => self.o1_waves[0] = on,
            "o1_pulse" => self.o1_waves[1] = on,
            "o1_level" => self.levels[0] = value.clamp(0.0, 1.0),
            "o2_freq" => self.o2_freq = value.round().clamp(-24.0, 24.0),
            "o2_detune" => self.o2_detune = value.clamp(-50.0, 50.0),
            "o2_saw" => self.o2_waves[0] = on,
            "o2_pulse" => self.o2_waves[1] = on,
            "o2_level" => self.levels[1] = value.clamp(0.0, 1.0),
            "sync" => self.sync = on,
            "pw" => self.pw = value.clamp(0.0, 1.0),
            "octave" => self.octave = value.round().clamp(-2.0, 2.0),
            "noise" => self.levels[2] = value.clamp(0.0, 1.0),
            "cutoff" => self.cutoff = value.clamp(30.0, 18_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "f_mode" => self.mode = value.round().clamp(0.0, 4.0) as u8,
            "env_amt" => self.env_amt = value.clamp(0.0, 1.0),
            "kbd" => self.kbd = value.round().clamp(0.0, 2.0) * 0.5,
            "f_attack" => self.f_adsr[0] = value,
            "f_decay" => self.f_adsr[1] = value,
            "f_sustain" => self.f_adsr[2] = value,
            "f_release" => self.f_adsr[3] = value,
            "amp_attack" => self.a_adsr[0] = value,
            "amp_decay" => self.a_adsr[1] = value,
            "amp_sustain" => self.a_adsr[2] = value,
            "amp_release" => self.a_adsr[3] = value,
            "pm_fenv" => self.pm_fenv = value.clamp(0.0, 1.0),
            "pm_osc2" => self.pm_osc2 = value.clamp(0.0, 1.0),
            "pm_freq1" => self.pm_freq1 = on,
            "pm_filter" => self.pm_filter = on,
            "lfo_rate" => self.lfo_inc = value.clamp(0.05, 30.0) / self.sr,
            "lfo_wave" => self.lfo_wave = value.round().clamp(0.0, 2.0) as u8,
            "lfo_freq" => self.lfo_depth[0] = value.clamp(0.0, 1.0),
            "lfo_pwm" => self.lfo_depth[1] = value.clamp(0.0, 1.0),
            "lfo_filter" => self.lfo_depth[2] = value.clamp(0.0, 1.0),
            "glide" => {
                self.glide_time = value;
                for v in &mut self.voices {
                    v.glide.set_time(value, self.sr);
                }
            }
            "unison" => {
                self.unison = on;
                self.held = 0;
            }
            "unison_detune" => self.unison_detune = value.clamp(0.0, 1.0),
            "spread" => self.spread = value.clamp(0.0, 1.0),
            "slop" => self.slop = value.clamp(0.0, 1.0),
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "vel_filter" => self.vel_filter = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
            "bend_range" => {
                self.wheels.set_param(id, value);
            }
            _ => return,
        }
        if id.starts_with("f_a")
            || id.starts_with("f_d")
            || id.starts_with("f_s")
            || id.starts_with("f_r")
            || id.starts_with("amp_")
        {
            self.update_envs();
        }
        if matches!(id, "unison" | "unison_detune" | "spread") {
            self.update_layout();
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        if self.unison {
            self.remove(pitch);
            if self.held == STACK {
                self.stack.copy_within(1.., 0);
                self.held -= 1;
            }
            self.stack[self.held] = pitch;
            self.held += 1;
            for i in 0..VOICES {
                self.voices[i].age = self.clock;
                self.start_voice(i, pitch, velocity, true);
            }
            return;
        }
        let i = self
            .voices
            .iter()
            .position(|v| v.pitch == pitch && v.aenv.is_active())
            .or_else(|| self.voices.iter().position(|v| !v.aenv.is_active()))
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        self.voices[i].age = self.clock;
        self.start_voice(i, pitch, velocity, true);
    }

    fn note_off(&mut self, pitch: u8) {
        if self.unison {
            self.remove(pitch);
            if self.held > 0 {
                // Fall back to the last key still held, without retriggering.
                let note = self.stack[self.held - 1];
                for i in 0..VOICES {
                    let vel = self.voices[i].velocity;
                    self.start_voice(i, note, vel, false);
                }
                return;
            }
            for v in &mut self.voices {
                v.held = false;
                v.fenv.gate_off();
                v.aenv.gate_off();
            }
            return;
        }
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.pitch == pitch && v.held)
        {
            v.held = false;
            v.fenv.gate_off();
            v.aenv.gate_off();
        }
    }

    fn all_notes_off(&mut self) {
        self.held = 0;
        for v in &mut self.voices {
            v.held = false;
            v.fenv.gate_off();
            v.aenv.gate_off();
        }
    }

    fn pitch_bend(&mut self, bend: f32) {
        self.wheels.set_bend(bend);
    }

    fn mod_wheel(&mut self, amount: f32) {
        self.wheels.set_wheel(amount);
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let sr = self.sr;
        let norm = |w: [bool; 2]| {
            if w[0] && w[1] {
                std::f32::consts::FRAC_1_SQRT_2
            } else {
                1.0
            }
        };
        let (n1, n2) = (norm(self.o1_waves), norm(self.o2_waves));
        let out = OUT * self.gain
            / if self.unison {
                VOICES as f32 * 0.4
            } else {
                1.0
            };
        // Resonance as the SEM has it: a strong peak, but short of self-oscillation.
        let res = self.resonance * 0.94;
        let mode = self.mode;
        // The 24 dB cascade: the first stage carries the resonance, the second only rolls off.
        let res2 = if mode == LP24 { 0.0 } else { res };
        let audio_pm = self.pm_osc2 > 0.0 && (self.pm_freq1 || self.pm_filter);
        let o2_offset = self.o2_freq + self.o2_detune * 0.01;
        let octave = self.octave * 12.0;
        let base_pw = 0.05 + 0.9 * self.pw;
        let drift_scale = self.slop;
        // Like the SEM, the pass band gives way a little as the resonance rises.
        let res_loss = 1.0 - 0.4 * self.resonance;
        let mut count = 0;
        let mut bend = 0.0;
        let mut wheel = 0.0;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if count == 0 {
                bend = self.wheels.tick();
                wheel = self.wheels.wheel();
            }
            count = (count + 1) % CONTROL;
            let lfo = self.lfo();
            let noise = self.noise();
            let vib = lfo * (self.lfo_depth[0] + wheel * 0.5).min(1.0);
            let pwm = lfo * self.lfo_depth[1] * 0.4;
            let lfo_oct = lfo * self.lfo_depth[2] * 3.0;

            let (mut sl, mut sr_) = (0.0, 0.0);
            for v in self.voices.iter_mut() {
                if !v.aenv.is_active() {
                    continue;
                }
                let pitch = v.glide.next() + v.spread + bend + octave;
                let fenv = v.fenv_value;
                if v.counter == 0 {
                    v.wander_value = v.wander.next() * drift_scale;
                    let wander = v.wander_value * DRIFT_SEMIS;
                    let mut s1 = pitch + v.tune[0] + wander + vib;
                    let s2 = pitch + o2_offset + v.tune[1] - wander + vib;
                    if self.pm_freq1 {
                        s1 += self.pm_fenv * fenv * 48.0;
                    }
                    v.hz1 = midi_to_hz(s1);
                    v.o2.set_freq(midi_to_hz(s2), sr);
                    let pw = base_pw + pwm;
                    v.o1.pw = pw;
                    v.o2.pw = pw;
                }
                // Osc 2 is the slave: sync resets it on each osc 1 cycle.
                let mut hz1 = v.hz1;
                let o2_prev = v.o2_last;
                if audio_pm && self.pm_freq1 {
                    hz1 *= (self.pm_osc2 * o2_prev * 2.0).exp2();
                }
                v.o1.set_freq(hz1, sr);
                let a = v.o1.next();
                if self.sync {
                    if let Some(f) = a.wrapped {
                        v.o2.sync(f);
                    }
                }
                let b = v.o2.next();
                let o1 = (if self.o1_waves[0] { a.saw } else { 0.0 }
                    + if self.o1_waves[1] { a.pulse } else { 0.0 })
                    * n1;
                let o2 = (if self.o2_waves[0] { b.saw } else { 0.0 }
                    + if self.o2_waves[1] { b.pulse } else { 0.0 })
                    * n2;
                v.o2_last = o2;

                if v.counter == 0 || (audio_pm && self.pm_filter) {
                    let mut oct = self.env_amt * fenv * 7.0
                        + self.kbd * (pitch - 60.0) / 12.0
                        + v.cut_off
                        + v.wander_value * DRIFT_OCT
                        + lfo_oct
                        - self.vel_filter * VEL_FILTER_OCT * (1.0 - v.velocity);
                    if self.pm_filter {
                        oct += (self.pm_fenv * fenv + self.pm_osc2 * o2) * 4.0;
                    }
                    let fc = self.cutoff * oct.clamp(-12.0, 12.0).exp2();
                    v.f1.set(fc, res, sr);
                    if mode == LP24 {
                        v.f2.set(fc, res2, sr);
                    }
                }
                v.counter = (v.counter + 1) % CONTROL;

                let mix = soft(
                    (o1 * self.levels[0] + o2 * self.levels[1] + noise * self.levels[2]) * MIX,
                );
                let y = v.f1.process(mix);
                let filtered = match mode {
                    LP24 => v.f2.process(y.low).low,
                    BAND => y.band * 1.4,
                    HIGH => y.high,
                    NOTCH => y.low + y.high,
                    _ => y.low,
                } * res_loss;
                v.fenv_value = v.fenv.next();
                let vel = 1.0 - self.vel_sens * (1.0 - v.velocity);
                let s = filtered * v.aenv.next() * vel;
                sl += s * v.pan[0];
                sr_ += s * v.pan[1];
            }
            // Pan gains are equal-power; bring a centred voice back to unity on each side.
            *l += self.dc[0].process(sl * out * std::f32::consts::SQRT_2);
            *r += self.dc[1].process(sr_ * out * std::f32::consts::SQRT_2);
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "OB Brass",
        tags: &["brass", "80s", "poly", "classic", "bright"],
        params: &[
            ("vel_sens", 0.3),
            ("o2_detune", 9.0),
            ("o2_level", 0.9),
            ("cutoff", 450.0),
            ("resonance", 0.1),
            ("f_mode", 1.0),
            ("env_amt", 0.6),
            ("f_attack", 0.09),
            ("f_decay", 0.7),
            ("f_sustain", 0.55),
            ("f_release", 0.3),
            ("amp_attack", 0.03),
            ("amp_sustain", 1.0),
            ("amp_release", 0.3),
            ("vel_filter", 0.5),
        ],
    },
    Preset {
        name: "Big Jump Brass",
        tags: &["brass", "jump", "stab", "80s", "anthem", "bright"],
        params: &[
            ("vel_sens", 0.2),
            ("o1_pulse", 1.0),
            ("o2_freq", 12.0),
            ("o2_detune", 6.0),
            ("o2_level", 0.7),
            ("pw", 0.45),
            ("cutoff", 900.0),
            ("resonance", 0.2),
            ("f_mode", 0.0),
            ("env_amt", 0.5),
            ("f_attack", 0.01),
            ("f_decay", 0.45),
            ("f_sustain", 0.6),
            ("amp_attack", 0.005),
            ("amp_sustain", 1.0),
            ("amp_release", 0.25),
            ("spread", 0.7),
            ("slop", 0.35),
        ],
    },
    Preset {
        name: "Fanfare Swell",
        tags: &["brass", "swell", "cinematic", "poly"],
        params: &[
            ("vel_sens", 0.3),
            ("o2_detune", 12.0),
            ("o2_level", 1.0),
            ("cutoff", 350.0),
            ("f_mode", 1.0),
            ("env_amt", 0.55),
            ("f_attack", 0.45),
            ("f_decay", 1.5),
            ("f_sustain", 0.6),
            ("amp_attack", 0.25),
            ("amp_release", 0.6),
            ("lfo_rate", 5.0),
            ("lfo_freq", 0.04),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "Sync Brass",
        tags: &["brass", "sync", "aggressive", "80s"],
        params: &[
            ("vel_sens", 0.3),
            ("sync", 1.0),
            ("o2_freq", 7.0),
            ("o2_detune", 0.0),
            ("o1_level", 0.6),
            ("pm_fenv", 0.12),
            ("pm_freq1", 0.0),
            ("cutoff", 1_200.0),
            ("f_mode", 1.0),
            ("env_amt", 0.4),
            ("f_decay", 0.8),
            ("f_sustain", 0.5),
            ("amp_sustain", 1.0),
            ("vel_filter", 0.3),
        ],
    },
    Preset {
        name: "OB Strings",
        tags: &["strings", "80s", "lush", "pad", "classic"],
        params: &[
            ("vel_sens", 0.2),
            ("o2_detune", 14.0),
            ("o2_level", 1.0),
            ("cutoff", 2_600.0),
            ("resonance", 0.05),
            ("env_amt", 0.15),
            ("f_attack", 0.5),
            ("f_sustain", 0.85),
            ("amp_attack", 0.4),
            ("amp_release", 1.2),
            ("lfo_rate", 5.8),
            ("lfo_freq", 0.05),
            ("spread", 0.9),
            ("slop", 0.6),
        ],
    },
    Preset {
        name: "Notch Strings",
        tags: &["strings", "notch", "airy", "vintage"],
        params: &[
            ("vel_sens", 0.2),
            ("o1_pulse", 1.0),
            ("o1_saw", 0.0),
            ("pw", 0.4),
            ("o2_detune", 10.0),
            ("o2_level", 1.0),
            ("f_mode", 4.0),
            ("cutoff", 1_100.0),
            ("resonance", 0.35),
            ("env_amt", 0.1),
            ("amp_attack", 0.35),
            ("amp_release", 1.0),
            ("lfo_rate", 0.4),
            ("lfo_filter", 0.3),
            ("lfo_pwm", 0.3),
            ("spread", 0.8),
        ],
    },
    Preset {
        name: "Chamber Strings",
        tags: &["strings", "soft", "slow", "orchestral"],
        params: &[
            ("vel_sens", 0.3),
            ("o2_freq", 12.0),
            ("o2_detune", 8.0),
            ("o2_level", 0.6),
            ("cutoff", 1_600.0),
            ("f_mode", 1.0),
            ("env_amt", 0.2),
            ("f_attack", 0.8),
            ("f_sustain", 0.8),
            ("amp_attack", 0.7),
            ("amp_release", 1.5),
            ("lfo_rate", 5.2),
            ("lfo_freq", 0.06),
            ("slop", 0.5),
            ("vel_filter", 0.3),
        ],
    },
    Preset {
        name: "Warm Pad",
        tags: &["pad", "warm", "soft", "lush"],
        params: &[
            ("vel_sens", 0.2),
            ("o1_pulse", 1.0),
            ("o1_saw", 0.0),
            ("pw", 0.35),
            ("o2_detune", 11.0),
            ("o2_level", 0.9),
            ("cutoff", 1_200.0),
            ("f_mode", 1.0),
            ("env_amt", 0.2),
            ("f_attack", 1.2),
            ("f_sustain", 0.7),
            ("amp_attack", 0.9),
            ("amp_release", 1.8),
            ("lfo_rate", 0.6),
            ("lfo_pwm", 0.4),
            ("spread", 0.9),
            ("slop", 0.5),
        ],
    },
    Preset {
        name: "Sweep Pad",
        tags: &["pad", "sweep", "movement", "resonant"],
        params: &[
            ("vel_sens", 0.2),
            ("o2_detune", 9.0),
            ("o2_level", 1.0),
            ("cutoff", 500.0),
            ("resonance", 0.6),
            ("env_amt", 0.45),
            ("f_attack", 2.5),
            ("f_decay", 3.0),
            ("f_sustain", 0.3),
            ("f_release", 1.5),
            ("amp_attack", 0.6),
            ("amp_release", 1.8),
            ("lfo_rate", 0.2),
            ("lfo_filter", 0.2),
            ("spread", 1.0),
        ],
    },
    Preset {
        name: "Band Choir",
        tags: &["pad", "band", "vocal", "breathy"],
        params: &[
            ("vel_sens", 0.2),
            ("o2_freq", 12.0),
            ("o2_detune", 5.0),
            ("o2_level", 0.7),
            ("noise", 0.15),
            ("f_mode", 2.0),
            ("cutoff", 900.0),
            ("resonance", 0.5),
            ("env_amt", 0.1),
            ("kbd", 2.0),
            ("amp_attack", 0.5),
            ("amp_release", 1.4),
            ("lfo_rate", 4.8),
            ("lfo_freq", 0.05),
            ("spread", 0.8),
        ],
    },
    Preset {
        name: "Unison Lead",
        tags: &["lead", "unison", "fat", "mono"],
        params: &[
            ("unison", 1.0),
            ("unison_detune", 0.35),
            ("vel_sens", 0.3),
            ("gain", 2.0),
            ("o2_detune", 5.0),
            ("cutoff", 1_500.0),
            ("resonance", 0.3),
            ("f_mode", 1.0),
            ("env_amt", 0.35),
            ("f_decay", 0.8),
            ("f_sustain", 0.5),
            ("glide", 0.08),
            ("spread", 0.8),
        ],
    },
    Preset {
        name: "Poly-Mod Bell",
        tags: &["bell", "metallic", "poly-mod", "fm"],
        params: &[
            ("vel_sens", 0.4),
            ("o1_saw", 0.0),
            ("o1_pulse", 1.0),
            ("o2_freq", 19.0),
            ("o2_detune", 0.0),
            ("o2_level", 0.0),
            ("pm_osc2", 0.55),
            ("pm_freq1", 1.0),
            ("cutoff", 4_500.0),
            ("env_amt", 0.1),
            ("amp_attack", 0.001),
            ("amp_decay", 2.2),
            ("amp_sustain", 0.0),
            ("amp_release", 1.5),
        ],
    },
    Preset {
        name: "House Stab",
        tags: &["stab", "chord", "house", "percussive"],
        params: &[
            ("vel_sens", 0.4),
            ("o1_pulse", 1.0),
            ("o2_freq", 7.0),
            ("o2_level", 0.7),
            ("cutoff", 1_000.0),
            ("resonance", 0.45),
            ("env_amt", 0.45),
            ("f_decay", 0.3),
            ("f_sustain", 0.0),
            ("amp_decay", 0.4),
            ("amp_sustain", 0.0),
            ("amp_release", 0.2),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "OB Bass",
        tags: &["bass", "unison", "fat", "punchy"],
        params: &[
            ("unison", 1.0),
            ("unison_detune", 0.25),
            ("gain", 2.0),
            ("octave", -1.0),
            ("o1_pulse", 1.0),
            ("o2_freq", -12.0),
            ("cutoff", 300.0),
            ("resonance", 0.25),
            ("f_mode", 1.0),
            ("env_amt", 0.55),
            ("f_decay", 0.35),
            ("f_sustain", 0.15),
            ("amp_sustain", 0.8),
            ("amp_release", 0.12),
            ("glide", 0.03),
            ("spread", 0.2),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "Sync Lead",
        tags: &["lead", "sync", "screaming", "80s"],
        params: &[
            ("vel_sens", 0.3),
            ("sync", 1.0),
            ("o1_level", 0.3),
            ("o2_freq", 12.0),
            ("o2_detune", 0.0),
            ("pm_fenv", 0.35),
            ("pm_freq1", 0.0),
            ("cutoff", 3_000.0),
            ("resonance", 0.2),
            ("env_amt", 0.2),
            ("f_decay", 1.2),
            ("f_sustain", 0.3),
            ("glide", 0.05),
            ("lfo_rate", 5.5),
            ("lfo_freq", 0.04),
        ],
    },
    Preset {
        name: "Hollow Keys",
        tags: &["keys", "hollow", "pulse", "70s"],
        params: &[
            ("vel_sens", 0.5),
            ("o1_saw", 0.0),
            ("o1_pulse", 1.0),
            ("pw", 0.2),
            ("o2_saw", 0.0),
            ("o2_pulse", 1.0),
            ("o2_freq", 12.0),
            ("o2_level", 0.5),
            ("f_mode", 3.0),
            ("cutoff", 250.0),
            ("resonance", 0.2),
            ("env_amt", 0.3),
            ("f_decay", 1.0),
            ("f_sustain", 0.2),
            ("amp_decay", 1.6),
            ("amp_sustain", 0.25),
            ("amp_release", 0.4),
            ("vel_filter", 0.5),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn render(s: &mut Obx, n: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        (l, r)
    }

    /// High-frequency share of a signal: energy of its first difference over its energy.
    fn brightness(x: &[f32]) -> f32 {
        let e: f32 = x.iter().map(|v| v * v).sum();
        let d: f32 = x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
        d / e.max(1e-12)
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Obx::new(48_000.0);
        s.note_on(60, 1.0);
        let (l, r) = render(&mut s, 9_600);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        let p = peak(&l).max(peak(&r));
        assert!(p > 0.1 && p < 0.9, "peak {p}");
        s.note_off(60);
        for _ in 0..10 {
            render(&mut s, 9_600);
        }
        let (l, r) = render(&mut s, 4_800);
        assert!(peak(&l).max(peak(&r)) < 1e-3);
    }

    #[test]
    fn renders_are_reproducible_and_independent_of_block_size() {
        let play = |block: usize| {
            let mut s = Obx::new(48_000.0);
            s.set_param("slop", 1.0);
            for p in [48, 55, 60, 64] {
                s.note_on(p, 0.9);
            }
            let mut out = Vec::new();
            let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
            while out.len() < 24_000 {
                l.fill(0.0);
                r.fill(0.0);
                s.render(&mut l, &mut r);
                out.extend(l.iter().zip(&r).map(|(a, b)| a + b));
            }
            out.truncate(24_000);
            out
        };
        let a = play(512);
        assert_eq!(a, play(512), "same input, same output");
        let b = play(64);
        let diff = a
            .iter()
            .zip(&b)
            .fold(0f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(diff < 1e-4, "block size changed the output by {diff}");
    }

    #[test]
    fn every_filter_mode_is_stable_at_full_resonance() {
        for mode in 0..5 {
            let mut s = Obx::new(48_000.0);
            s.set_param("f_mode", mode as f32);
            s.set_param("resonance", 1.0);
            s.set_param("env_amt", 1.0);
            s.set_param("lfo_filter", 1.0);
            s.set_param("lfo_rate", 20.0);
            s.set_param("noise", 1.0);
            for p in [36, 60, 84, 96] {
                s.note_on(p, 1.0);
            }
            let (l, r) = render(&mut s, 48_000);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "mode {mode}");
            let p = peak(&l).max(peak(&r));
            assert!(p > 0.01 && p < 1.5, "mode {mode}: peak {p}");
        }
    }

    #[test]
    fn low_pass_24_is_darker_than_12_and_notch_differs_from_band() {
        let tone = |mode: f32| {
            let mut s = Obx::new(48_000.0);
            s.set_param("slop", 0.0);
            s.set_param("f_mode", mode);
            s.set_param("cutoff", 1_000.0);
            s.set_param("env_amt", 0.0);
            s.note_on(48, 1.0);
            let (l, _) = render(&mut s, 9_600);
            brightness(&l[4_800..])
        };
        assert!(tone(1.0) < 0.7 * tone(0.0), "24 dB darker than 12 dB");
        assert!(tone(3.0) > tone(0.0), "high-pass brighter than low-pass");
        assert!((tone(4.0) - tone(2.0)).abs() > 1e-3, "notch is not band");
    }

    #[test]
    fn sync_changes_the_tone() {
        let tone = |sync: f32| {
            let mut s = Obx::new(48_000.0);
            s.set_param("slop", 0.0);
            s.set_param("o1_level", 0.0);
            s.set_param("o2_freq", 7.0);
            s.set_param("o2_detune", 0.0);
            s.set_param("sync", sync);
            s.set_param("cutoff", 18_000.0);
            s.note_on(48, 1.0);
            render(&mut s, 4_800).0
        };
        let diff = tone(0.0)
            .iter()
            .zip(&tone(1.0))
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>();
        assert!(diff > 10.0, "sync made no difference ({diff})");
    }

    #[test]
    fn voice_pan_spreads_a_chord_across_the_stereo_field() {
        let side = |spread: f32| {
            let mut s = Obx::new(48_000.0);
            s.set_param("spread", spread);
            for p in [48, 55, 60, 64] {
                s.note_on(p, 1.0);
            }
            let (l, r) = render(&mut s, 9_600);
            l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum::<f32>()
        };
        assert!(side(0.0) < 1e-3, "no spread is mono");
        assert!(side(1.0) > 10.0, "full spread is wide");
    }

    #[test]
    fn unison_stacks_every_voice_and_returns_to_the_held_note() {
        let mut s = Obx::new(48_000.0);
        s.set_param("unison", 1.0);
        s.note_on(48, 1.0);
        s.note_on(55, 1.0);
        assert!(s.voices.iter().all(|v| v.pitch == 55 && v.aenv.is_active()));
        s.note_off(55);
        assert!(s.voices.iter().all(|v| v.pitch == 48 && v.held));
        s.note_off(48);
        assert!(s.voices.iter().all(|v| !v.held));
    }

    #[test]
    fn velocity_to_filter_darkens_soft_notes_only() {
        let tone = |vel_filter: f32, velocity: f32| {
            let mut s = Obx::new(48_000.0);
            s.set_param("slop", 0.0);
            s.set_param("cutoff", 2_000.0);
            s.set_param("vel_filter", vel_filter);
            s.note_on(48, velocity);
            let (l, _) = render(&mut s, 9_600);
            brightness(&l[4_800..])
        };
        assert!(
            tone(1.0, 0.2) < 0.5 * tone(1.0, 1.0),
            "a soft note is darker"
        );
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = Obx::new(48_000.0);
        s.set_param("slop", 0.0);
        s.set_param("o2_detune", 0.0);
        s.set_param("spread", 0.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.9);
    }

    #[test]
    fn sixteen_tagged_presets_are_valid_and_a_chord_stays_in_range() {
        assert_eq!(PRESETS.len(), 16);
        for tag in ["brass", "strings", "pad", "jump"] {
            assert!(
                PRESETS.iter().any(|p| p.tags.contains(&tag)),
                "no {tag} preset"
            );
        }
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}", preset.name);
            let mut s = Obx::new(48_000.0);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            for pitch in [48, 55, 60, 64, 67] {
                s.note_on(pitch, 1.0);
            }
            let (l, r) = render(&mut s, 12_000);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", preset.name);
            let p = peak(&l).max(peak(&r));
            assert!(p > 0.03 && p < 1.0, "{}: peak {p}", preset.name);
        }
    }
}
