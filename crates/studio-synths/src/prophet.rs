//! Prophet-5-style polysynth: two VCOs per voice (A: saw + pulse with hard sync to B; B: saw,
//! triangle, pulse, low-frequency mode, keyboard switch), noise, a 4-pole resonant low-pass,
//! filter and amp ADSRs, Poly-Mod (filter envelope and osc B, per voice, into osc A pitch,
//! osc A pulse width and the filter), Wheel-Mod (LFO / noise into pitch, PW, filter), glide,
//! unison and a vintage control for per-voice drift.

use crate::arp::{self, Arp};
use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, DcBlocker, Glide, OtaLowpass, Vco};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.prophet",
    name: "Prophet",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "Prophet-5-style 10-voice poly: two VCOs with sync, Poly-Mod (filter env and \
                  osc B into osc A and the filter), 4-pole filter, unison. Brass, sync leads, \
                  bells, pads.",
    params: &[
        ParamInfo::new("a_freq", "Frequency", -24.0, 24.0, 0.0, Unit::Semitones).group("Osc A"),
        ParamInfo::new("a_saw", "Saw", 0.0, 1.0, 1.0, Unit::Toggle).group("Osc A"),
        ParamInfo::new("a_pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Toggle).group("Osc A"),
        ParamInfo::new("a_pw", "Pulse Width", 0.0, 1.0, 0.5, Unit::Normal).group("Osc A"),
        ParamInfo::new("a_sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("Osc A"),
        ParamInfo::new("b_freq", "Frequency", -24.0, 24.0, 0.0, Unit::Semitones).group("Osc B"),
        ParamInfo::new("b_fine", "Fine", -50.0, 50.0, 6.0, Unit::Cents).group("Osc B"),
        ParamInfo::new("b_saw", "Saw", 0.0, 1.0, 1.0, Unit::Toggle).group("Osc B"),
        ParamInfo::new("b_tri", "Triangle", 0.0, 1.0, 0.0, Unit::Toggle).group("Osc B"),
        ParamInfo::new("b_pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Toggle).group("Osc B"),
        ParamInfo::new("b_pw", "Pulse Width", 0.0, 1.0, 0.5, Unit::Normal).group("Osc B"),
        ParamInfo::new("b_lofreq", "Lo Freq", 0.0, 1.0, 0.0, Unit::Toggle).group("Osc B"),
        ParamInfo::new("b_kbd", "Keyboard", 0.0, 1.0, 1.0, Unit::Toggle).group("Osc B"),
        ParamInfo::new("a_level", "Osc A", 0.0, 1.0, 1.0, Unit::Normal).group("Mixer"),
        ParamInfo::new("b_level", "Osc B", 0.0, 1.0, 0.0, Unit::Normal).group("Mixer"),
        ParamInfo::new("noise", "Noise", 0.0, 1.0, 0.0, Unit::Normal).group("Mixer"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 2_500.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.1, Unit::Normal).group("Filter"),
        ParamInfo::new("env_amt", "Env Amount", 0.0, 1.0, 0.4, Unit::Normal).group("Filter"),
        ParamInfo::choice("kbd", "Keyboard", &["Off", "Half", "Full"], 1).group("Filter"),
        ParamInfo::new("f_attack", "Attack", 0.001, 10.0, 0.005, Unit::Seconds).group("Filter Env"),
        ParamInfo::new("f_decay", "Decay", 0.005, 10.0, 0.5, Unit::Seconds).group("Filter Env"),
        ParamInfo::new("f_sustain", "Sustain", 0.0, 1.0, 0.4, Unit::Normal).group("Filter Env"),
        ParamInfo::new("f_release", "Release", 0.005, 10.0, 0.4, Unit::Seconds).group("Filter Env"),
        ParamInfo::new("amp_attack", "Attack", 0.001, 10.0, 0.003, Unit::Seconds).group("Amp Env"),
        ParamInfo::new("amp_decay", "Decay", 0.005, 10.0, 0.5, Unit::Seconds).group("Amp Env"),
        ParamInfo::new("amp_sustain", "Sustain", 0.0, 1.0, 0.9, Unit::Normal).group("Amp Env"),
        ParamInfo::new("amp_release", "Release", 0.005, 10.0, 0.3, Unit::Seconds).group("Amp Env"),
        ParamInfo::new("pm_fenv", "Filter Env", 0.0, 1.0, 0.0, Unit::Normal).group("Poly-Mod"),
        ParamInfo::new("pm_oscb", "Osc B", 0.0, 1.0, 0.0, Unit::Normal).group("Poly-Mod"),
        ParamInfo::new("pm_freq_a", "Freq A", 0.0, 1.0, 0.0, Unit::Toggle).group("Poly-Mod"),
        ParamInfo::new("pm_pw_a", "PW A", 0.0, 1.0, 0.0, Unit::Toggle).group("Poly-Mod"),
        ParamInfo::new("pm_filter", "Filter", 0.0, 1.0, 0.0, Unit::Toggle).group("Poly-Mod"),
        ParamInfo::new("lfo_rate", "LFO Rate", 0.05, 30.0, 5.0, Unit::Hz).group("Wheel-Mod"),
        ParamInfo::choice("lfo_wave", "LFO Wave", &["Triangle", "Saw", "Square"], 0)
            .group("Wheel-Mod"),
        ParamInfo::new("wm_mix", "LFO / Noise", 0.0, 1.0, 0.0, Unit::Normal).group("Wheel-Mod"),
        ParamInfo::new("wm_amount", "Amount", 0.0, 1.0, 0.0, Unit::Normal).group("Wheel-Mod"),
        ParamInfo::new("wm_freq_a", "Freq A", 0.0, 1.0, 1.0, Unit::Toggle).group("Wheel-Mod"),
        ParamInfo::new("wm_freq_b", "Freq B", 0.0, 1.0, 1.0, Unit::Toggle).group("Wheel-Mod"),
        ParamInfo::new("wm_pw", "PW A/B", 0.0, 1.0, 0.0, Unit::Toggle).group("Wheel-Mod"),
        ParamInfo::new("wm_filter", "Filter", 0.0, 1.0, 0.0, Unit::Toggle).group("Wheel-Mod"),
        ParamInfo::new("glide", "Glide", 0.0, 2.0, 0.0, Unit::Seconds).group("Performance"),
        ParamInfo::choice("voice_mode", "Mode", &["Poly", "Mono", "Legato"], 0)
            .group("Performance"),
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
        ParamInfo::new("vintage", "Vintage", 0.0, 1.0, 0.3, Unit::Normal).group("Performance"),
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
        arp::MODE,
        arp::RANGE,
        arp::RATE,
        arp::GATE,
        arp::HOLD,
    ],
};

/// How far the filter closes for the softest note at full `vel_filter`.
const VEL_FILTER_OCT: f32 = 3.0;
const VOICES: usize = 10;
const CONTROL: usize = 4;
/// The arpeggiator steps once per sub-block of at most this many samples.
const ARP_BLOCK: usize = 16;
const STACK: usize = 16;
const MIX: f32 = 0.4;
const OUT: f32 = 0.4;

struct Voice {
    pitch: u8,
    velocity: f32,
    age: u64,
    held: bool,
    glide: Glide,
    a: Vco,
    b: Vco,
    filter: OtaLowpass,
    fenv: Adsr,
    aenv: Adsr,
    /// Fixed per-voice offsets from the vintage control: semitones and filter octaves.
    drift: f32,
    cut_drift: f32,
    /// Unison spread in semitones.
    spread: f32,
    counter: usize,
    hz_a: f32,
    fenv_value: f32,
}

pub struct Prophet {
    sr: f32,
    /// Output coupling: pulse waves off 50% duty carry an offset.
    dc: DcBlocker,
    voices: Vec<Voice>,
    clock: u64,
    rng: u32,
    noise_state: u32,

    a_freq: f32,
    a_saw: bool,
    a_pulse: bool,
    a_pw: f32,
    a_sync: bool,
    b_freq: f32,
    b_fine: f32,
    b_waves: [bool; 3],
    b_pw: f32,
    b_lofreq: bool,
    b_kbd: bool,
    levels: [f32; 3],
    cutoff: f32,
    resonance: f32,
    env_amt: f32,
    kbd: f32,
    f_adsr: [f32; 4],
    a_adsr: [f32; 4],
    pm_fenv: f32,
    pm_oscb: f32,
    pm_freq_a: bool,
    pm_pw_a: bool,
    pm_filter: bool,
    lfo_inc: f32,
    lfo_phase: f32,
    lfo_wave: u8,
    wm_mix: f32,
    wm_amount: f32,
    wm_dest: [bool; 4],
    glide_time: f32,
    unison: bool,
    /// 0 Poly, 1 Mono (every key retriggers), 2 Legato (overlapping keys glide, no retrigger).
    voice_mode: u8,
    unison_detune: f32,
    vintage: f32,
    vel_sens: f32,
    /// Softer notes close the filter by up to `VEL_FILTER_OCT` octaves; full velocity is as set.
    vel_filter: f32,
    gain: f32,
    /// Bend, and the mod wheel, which adds to the Wheel-Mod amount.
    wheels: Wheels,

    stack: [u8; STACK],
    held: usize,
    arp: Arp,
}

impl Prophet {
    pub fn new(sample_rate: f32) -> Self {
        let voices = (0..VOICES)
            .map(|_| Voice {
                pitch: 60,
                velocity: 0.0,
                age: 0,
                held: false,
                glide: Glide::new(60.0),
                a: Vco::default(),
                b: Vco::default(),
                filter: OtaLowpass::default(),
                fenv: Adsr::default(),
                aenv: Adsr::default(),
                drift: 0.0,
                cut_drift: 0.0,
                spread: 0.0,
                counter: 0,
                hz_a: 0.0,
                fenv_value: 0.0,
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            dc: DcBlocker::new(5.0, sample_rate),
            voices,
            clock: 0,
            rng: 0x51A3_C0DE,
            noise_state: 0x0BAD_5EED,
            a_freq: 0.0,
            a_saw: true,
            a_pulse: false,
            a_pw: 0.5,
            a_sync: false,
            b_freq: 0.0,
            b_fine: 6.0,
            b_waves: [true, false, false],
            b_pw: 0.5,
            b_lofreq: false,
            b_kbd: true,
            levels: [1.0, 0.0, 0.0],
            cutoff: 2_500.0,
            resonance: 0.1,
            env_amt: 0.4,
            kbd: 0.5,
            f_adsr: [0.005, 0.5, 0.4, 0.4],
            a_adsr: [0.003, 0.5, 0.9, 0.3],
            pm_fenv: 0.0,
            pm_oscb: 0.0,
            pm_freq_a: false,
            pm_pw_a: false,
            pm_filter: false,
            lfo_inc: 0.0,
            lfo_phase: 0.0,
            lfo_wave: 0,
            wm_mix: 0.0,
            wm_amount: 0.0,
            wm_dest: [true, true, false, false],
            glide_time: 0.0,
            voice_mode: 0,
            unison: false,
            unison_detune: 0.3,
            vintage: 0.3,
            vel_sens: 0.0,
            vel_filter: 0.0,
            gain: 1.0,
            wheels: Wheels::new(sample_rate),
            stack: [0; STACK],
            held: 0,
            arp: Arp::new(),
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        // The wheel drives the Wheel-Mod section here rather than a vibrato of its own.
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

    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }

    fn start_voice(&mut self, i: usize, pitch: u8, velocity: f32, retrigger: bool) {
        let drift = self.rand() * self.vintage * 0.12;
        let cut_drift = self.rand() * self.vintage * 0.15;
        // Free-running analog oscillators: a fresh voice starts at a random phase.
        let (pa, pb) = (self.rand(), self.rand());
        let glide = self.glide_time;
        let v = &mut self.voices[i];
        let first = !v.aenv.is_active();
        v.pitch = pitch;
        v.velocity = velocity.clamp(0.0, 1.0);
        v.held = true;
        v.drift = drift;
        v.cut_drift = cut_drift;
        if first {
            v.a.set_phase(pa);
            v.b.set_phase(pb);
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

    /// Mono and Legato: voice 0 plays the newest held key. Legato glides to it without a new
    /// envelope attack while another key is still down.
    fn play_mono(&mut self, pitch: u8, velocity: f32, retrigger: bool) {
        self.clock += 1;
        let vel = if retrigger {
            velocity
        } else {
            self.voices[0].velocity
        };
        self.voices[0].age = self.clock;
        self.start_voice(0, pitch, vel, retrigger);
    }

    fn voice_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        if self.voice_mode != 0 && !self.unison {
            let legato = self.voice_mode == 2 && self.held > 0;
            self.remove(pitch);
            if self.held == STACK {
                self.stack.copy_within(1.., 0);
                self.held -= 1;
            }
            self.stack[self.held] = pitch;
            self.held += 1;
            self.play_mono(pitch, velocity, !legato);
            return;
        }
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

    fn voice_off(&mut self, pitch: u8) {
        if self.voice_mode != 0 && !self.unison {
            let was_top = self.held > 0 && self.stack[self.held - 1] == pitch;
            self.remove(pitch);
            if !was_top {
                return;
            }
            if self.held > 0 {
                // Fall back to the latest key still held: Mono retriggers, Legato does not.
                let note = self.stack[self.held - 1];
                let vel = self.voices[0].velocity;
                self.play_mono(note, vel, self.voice_mode == 1);
            } else {
                let v = &mut self.voices[0];
                v.held = false;
                v.fenv.gate_off();
                v.aenv.gate_off();
            }
            return;
        }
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

    fn release_voices(&mut self) {
        self.held = 0;
        for v in &mut self.voices {
            v.held = false;
            v.fenv.gate_off();
            v.aenv.gate_off();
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
}

impl Instrument for Prophet {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let on = value >= 0.5;
        match id {
            "a_freq" => self.a_freq = value.round(),
            "a_saw" => self.a_saw = on,
            "a_pulse" => self.a_pulse = on,
            "a_pw" => self.a_pw = value,
            "a_sync" => self.a_sync = on,
            "b_freq" => self.b_freq = value.round(),
            "b_fine" => self.b_fine = value,
            "b_saw" => self.b_waves[0] = on,
            "b_tri" => self.b_waves[1] = on,
            "b_pulse" => self.b_waves[2] = on,
            "b_pw" => self.b_pw = value,
            "b_lofreq" => self.b_lofreq = on,
            "b_kbd" => self.b_kbd = on,
            "a_level" => self.levels[0] = value,
            "b_level" => self.levels[1] = value,
            "noise" => self.levels[2] = value,
            "cutoff" => self.cutoff = value,
            "resonance" => self.resonance = value,
            "env_amt" => self.env_amt = value,
            "kbd" => self.kbd = value.round().clamp(0.0, 2.0) * 0.5,
            "f_attack" => self.f_adsr[0] = value,
            "f_decay" => self.f_adsr[1] = value,
            "f_sustain" => self.f_adsr[2] = value,
            "f_release" => self.f_adsr[3] = value,
            "amp_attack" => self.a_adsr[0] = value,
            "amp_decay" => self.a_adsr[1] = value,
            "amp_sustain" => self.a_adsr[2] = value,
            "amp_release" => self.a_adsr[3] = value,
            "pm_fenv" => self.pm_fenv = value,
            "pm_oscb" => self.pm_oscb = value,
            "pm_freq_a" => self.pm_freq_a = on,
            "pm_pw_a" => self.pm_pw_a = on,
            "pm_filter" => self.pm_filter = on,
            "lfo_rate" => self.lfo_inc = value / self.sr,
            "lfo_wave" => self.lfo_wave = value.round().clamp(0.0, 2.0) as u8,
            "wm_mix" => self.wm_mix = value,
            "wm_amount" => self.wm_amount = value,
            "wm_freq_a" => self.wm_dest[0] = on,
            "wm_freq_b" => self.wm_dest[1] = on,
            "wm_pw" => self.wm_dest[2] = on,
            "wm_filter" => self.wm_dest[3] = on,
            "glide" => {
                self.glide_time = value;
                for v in &mut self.voices {
                    v.glide.set_time(value, self.sr);
                }
            }
            "voice_mode" => {
                let mode = value.round().clamp(0.0, 2.0) as u8;
                if mode != self.voice_mode {
                    self.voice_mode = mode;
                    self.release_voices();
                }
            }
            "unison" => {
                self.unison = on;
                self.held = 0;
            }
            "unison_detune" => self.unison_detune = value,
            "vintage" => self.vintage = value,
            "vel_sens" => self.vel_sens = value,
            "vel_filter" => self.vel_filter = value,
            "gain" => self.gain = db_to_gain(value),
            "bend_range" => {
                self.wheels.set_param(id, value);
            }
            _ => {
                let was = self.arp.enabled();
                if self.arp.set_param(id, value) && !was && self.arp.enabled() {
                    // Notes played straight on the voices give way to the arpeggio.
                    self.release_voices();
                }
                return;
            }
        }
        if id.starts_with("f_") || id.starts_with("amp_") {
            self.update_envs();
        }
        if id == "unison" || id == "unison_detune" {
            let n = (VOICES - 1) as f32;
            for (i, v) in self.voices.iter_mut().enumerate() {
                v.spread = if self.unison {
                    (i as f32 / n * 2.0 - 1.0) * self.unison_detune * 0.25
                } else {
                    0.0
                };
            }
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.arp.key_on(pitch, velocity);
        if !self.arp.enabled() {
            self.voice_on(pitch, velocity);
        }
    }

    fn note_off(&mut self, pitch: u8) {
        self.arp.key_off(pitch);
        if !self.arp.enabled() {
            self.voice_off(pitch);
        }
    }

    fn all_notes_off(&mut self) {
        self.arp.clear();
        self.release_voices();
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
                self.voice_off(pitch);
            }
            if let Some((pitch, velocity)) = step.on {
                self.voice_on(pitch, velocity);
            }
            let end = start + len;
            self.render_block(&mut left[start..end], &mut right[start..end]);
            start = end;
        }
    }
}

impl Prophet {
    fn render_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        let sr = self.sr;
        let b_count = self.b_waves.iter().filter(|&&w| w).count().max(1) as f32;
        let b_norm = 1.0 / b_count.sqrt();
        let a_norm = if self.a_saw && self.a_pulse {
            std::f32::consts::FRAC_1_SQRT_2
        } else {
            1.0
        };
        let out = OUT * self.gain
            / if self.unison {
                VOICES as f32 * 0.4
            } else {
                1.0
            };
        let audio_rate_pm = self.pm_oscb > 0.0 && (self.pm_freq_a || self.pm_filter);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            // Global wheel-mod source.
            self.lfo_phase += self.lfo_inc;
            if self.lfo_phase >= 1.0 {
                self.lfo_phase -= 1.0;
            }
            let p = self.lfo_phase;
            let lfo = match self.lfo_wave {
                1 => 2.0 * p - 1.0,
                2 => {
                    if p < 0.5 {
                        1.0
                    } else {
                        -1.0
                    }
                }
                _ => 1.0 - 4.0 * (p - 0.5).abs(),
            };
            let noise = self.noise();
            let bend = self.wheels.tick();
            let wm_amount = (self.wm_amount + self.wheels.wheel()).min(1.0);
            let wm = wm_amount * ((1.0 - self.wm_mix) * lfo + self.wm_mix * noise);

            let mut sum = 0.0;
            for v in self.voices.iter_mut() {
                if !v.aenv.is_active() {
                    continue;
                }
                let pitch = v.glide.next() + v.drift + v.spread + bend;
                let fenv = v.fenv_value;
                if v.counter == 0 {
                    let b_base = if self.b_kbd { pitch } else { 60.0 };
                    let lo = if self.b_lofreq { -84.0 } else { 0.0 };
                    let mut b_semis = b_base + self.b_freq + self.b_fine * 0.01 + lo;
                    let mut a_semis = pitch + self.a_freq;
                    if self.wm_dest[0] {
                        a_semis += wm * 2.0;
                    }
                    if self.wm_dest[1] {
                        b_semis += wm * 2.0;
                    }
                    if self.pm_freq_a {
                        a_semis += self.pm_fenv * fenv * 48.0;
                    }
                    v.hz_a = midi_to_hz(a_semis);
                    v.b.set_freq(midi_to_hz(b_semis), sr);
                    let wm_pw = if self.wm_dest[2] { wm * 0.4 } else { 0.0 };
                    let pw = |x: f32| 0.05 + 0.9 * x;
                    v.b.pw = pw(self.b_pw) + wm_pw;
                    let mut a_pw = pw(self.a_pw) + wm_pw;
                    if self.pm_pw_a {
                        a_pw += self.pm_fenv * fenv * 0.45;
                    }
                    v.a.pw = a_pw;
                }
                let bo = v.b.next();
                let b_val = (if self.b_waves[0] { bo.saw } else { 0.0 }
                    + if self.b_waves[1] { bo.tri } else { 0.0 }
                    + if self.b_waves[2] { bo.pulse } else { 0.0 })
                    * b_norm;
                let mut hz_a = v.hz_a;
                if audio_rate_pm && self.pm_freq_a {
                    hz_a *= (self.pm_oscb * b_val * 2.0).exp2();
                }
                v.a.set_freq(hz_a, sr);
                if self.a_sync {
                    if let Some(f) = bo.wrapped {
                        v.a.sync(f);
                    }
                }
                let ao = v.a.next();
                let a_val = (if self.a_saw { ao.saw } else { 0.0 }
                    + if self.a_pulse { ao.pulse } else { 0.0 })
                    * a_norm;

                if v.counter == 0 || (audio_rate_pm && self.pm_filter) {
                    let mut oct =
                        self.env_amt * fenv * 7.0 + self.kbd * (pitch - 60.0) / 12.0 + v.cut_drift
                            - self.vel_filter * VEL_FILTER_OCT * (1.0 - v.velocity);
                    if self.pm_filter {
                        oct += (self.pm_fenv * fenv + self.pm_oscb * b_val) * 4.0;
                    }
                    if self.wm_dest[3] {
                        oct += wm * 3.0;
                    }
                    v.filter.set(self.cutoff * oct.exp2(), self.resonance, sr);
                }
                v.counter = (v.counter + 1) % CONTROL;

                let mix =
                    (a_val * self.levels[0] + b_val * self.levels[1] + noise * self.levels[2])
                        * MIX;
                v.fenv_value = v.fenv.next();
                let vel = 1.0 - self.vel_sens * (1.0 - v.velocity);
                sum += v.filter.process(mix) * v.aenv.next() * vel;
            }
            let y = self.dc.process(sum) * out;
            *l += y;
            *r += y;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Prophet Brass",
        tags: &["brass", "80s", "poly", "classic", "bright"],
        params: &[
            ("vel_sens", 0.3),
            ("a_pulse", 0.0),
            ("b_level", 0.9),
            ("b_fine", 8.0),
            ("cutoff", 500.0),
            ("resonance", 0.1),
            ("env_amt", 0.6),
            ("f_attack", 0.12),
            ("f_decay", 0.8),
            ("f_sustain", 0.5),
            ("f_release", 0.3),
            ("amp_attack", 0.05),
            ("amp_sustain", 1.0),
            ("amp_release", 0.3),
            ("vel_filter", 0.5),
        ],
    },
    Preset {
        name: "Sync Lead",
        tags: &["lead", "sync", "80s", "aggressive", "bright"],
        params: &[
            ("vel_sens", 0.3),
            ("a_sync", 1.0),
            ("a_freq", 12.0),
            ("b_fine", 0.0),
            ("pm_fenv", 0.5),
            ("pm_freq_a", 1.0),
            ("cutoff", 3_500.0),
            ("resonance", 0.2),
            ("env_amt", 0.2),
            ("f_decay", 1.2),
            ("f_sustain", 0.2),
            ("glide", 0.06),
            ("wm_amount", 0.08),
        ],
    },
    Preset {
        name: "Poly-Mod Bells",
        tags: &["bell", "metallic", "fm", "poly-mod"],
        params: &[
            ("b_tri", 1.0),
            ("b_saw", 0.0),
            ("b_freq", 19.0),
            ("b_fine", 0.0),
            ("pm_oscb", 0.6),
            ("pm_freq_a", 1.0),
            ("a_saw", 0.0),
            ("a_pulse", 1.0),
            ("cutoff", 5_000.0),
            ("env_amt", 0.1),
            ("amp_attack", 0.001),
            ("amp_decay", 2.5),
            ("amp_sustain", 0.0),
            ("amp_release", 1.5),
            ("vel_sens", 0.4),
        ],
    },
    Preset {
        name: "Soft Pad",
        tags: &["pad", "warm", "soft", "lush"],
        params: &[
            ("vel_sens", 0.2),
            ("a_pulse", 1.0),
            ("a_pw", 0.3),
            ("b_level", 0.8),
            ("b_fine", 9.0),
            ("wm_amount", 0.15),
            ("wm_pw", 1.0),
            ("wm_freq_a", 0.0),
            ("wm_freq_b", 0.0),
            ("lfo_rate", 0.7),
            ("cutoff", 1_400.0),
            ("env_amt", 0.2),
            ("f_attack", 1.2),
            ("f_sustain", 0.7),
            ("amp_attack", 0.8),
            ("amp_release", 1.8),
            ("vintage", 0.5),
        ],
    },
    Preset {
        name: "Unison Bass",
        tags: &["bass", "unison", "fat", "mono"],
        params: &[
            ("unison", 1.0),
            ("unison_detune", 0.4),
            ("gain", 2.0),
            ("a_freq", -12.0),
            ("b_freq", -12.0),
            ("b_level", 1.0),
            ("b_pulse", 1.0),
            ("b_saw", 0.0),
            ("cutoff", 350.0),
            ("resonance", 0.25),
            ("env_amt", 0.55),
            ("f_decay", 0.35),
            ("f_sustain", 0.15),
            ("amp_sustain", 0.8),
            ("amp_release", 0.12),
            ("glide", 0.04),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "Fifths Lead",
        tags: &["lead", "fifths", "70s", "prog"],
        params: &[
            ("vel_sens", 0.3),
            ("b_freq", 7.0),
            ("b_level", 0.8),
            ("b_fine", 3.0),
            ("cutoff", 1_800.0),
            ("resonance", 0.3),
            ("env_amt", 0.35),
            ("glide", 0.12),
            ("wm_amount", 0.06),
            ("kbd", 2.0),
        ],
    },
    Preset {
        name: "Clav Pluck",
        tags: &["pluck", "keys", "funk", "percussive"],
        params: &[
            ("a_saw", 0.0),
            ("a_pulse", 1.0),
            ("a_pw", 0.15),
            ("cutoff", 700.0),
            ("resonance", 0.35),
            ("env_amt", 0.6),
            ("f_decay", 0.25),
            ("f_sustain", 0.0),
            ("amp_decay", 0.5),
            ("amp_sustain", 0.0),
            ("amp_release", 0.15),
            ("vel_sens", 0.5),
            ("vel_filter", 0.6),
            ("gain", 3.8),
        ],
    },
    Preset {
        name: "Analog Strings",
        tags: &["strings", "pad", "80s", "vintage"],
        params: &[
            ("vel_sens", 0.2),
            ("b_level", 1.0),
            ("b_fine", 12.0),
            ("cutoff", 2_200.0),
            ("env_amt", 0.15),
            ("f_attack", 0.5),
            ("f_sustain", 0.8),
            ("amp_attack", 0.45),
            ("amp_release", 1.2),
            ("wm_amount", 0.05),
            ("lfo_rate", 5.5),
            ("vintage", 0.6),
            ("vel_filter", 0.3),
        ],
    },
    Preset {
        name: "Vintage Keys",
        tags: &["keys", "warm", "70s", "soft"],
        params: &[
            ("a_saw", 0.0),
            ("a_pulse", 1.0),
            ("a_pw", 0.4),
            ("b_tri", 1.0),
            ("b_saw", 0.0),
            ("b_freq", 12.0),
            ("b_level", 0.5),
            ("cutoff", 900.0),
            ("env_amt", 0.4),
            ("f_decay", 1.2),
            ("f_sustain", 0.2),
            ("amp_decay", 2.0),
            ("amp_sustain", 0.3),
            ("amp_release", 0.4),
            ("vel_sens", 0.5),
            ("vel_filter", 0.5),
        ],
    },
    Preset {
        name: "Wah Pulse",
        tags: &["pulse", "pwm", "funky", "movement"],
        params: &[
            ("vel_sens", 0.3),
            ("a_saw", 0.0),
            ("a_pulse", 1.0),
            ("wm_amount", 0.5),
            ("wm_pw", 1.0),
            ("wm_filter", 1.0),
            ("wm_freq_a", 0.0),
            ("wm_freq_b", 0.0),
            ("lfo_rate", 2.5),
            ("cutoff", 900.0),
            ("resonance", 0.5),
            ("env_amt", 0.2),
        ],
    },
    Preset {
        name: "Laser Harp",
        tags: &["fx", "sweep", "resonant", "80s"],
        params: &[
            ("vel_sens", 0.3),
            ("a_sync", 1.0),
            ("pm_fenv", 0.8),
            ("pm_freq_a", 1.0),
            ("pm_filter", 1.0),
            ("cutoff", 600.0),
            ("resonance", 0.6),
            ("env_amt", 0.5),
            ("f_decay", 0.6),
            ("f_sustain", 0.0),
            ("amp_decay", 1.0),
            ("amp_sustain", 0.0),
            ("amp_release", 0.8),
            ("gain", 4.0),
        ],
    },
    Preset {
        name: "Detroit Chord",
        tags: &["stab", "chord", "techno", "house"],
        params: &[
            ("vel_sens", 0.4),
            ("a_pulse", 1.0),
            ("b_level", 0.7),
            ("b_freq", 7.0),
            ("cutoff", 1_100.0),
            ("resonance", 0.45),
            ("env_amt", 0.45),
            ("f_decay", 0.3),
            ("f_sustain", 0.0),
            ("amp_decay", 0.35),
            ("amp_sustain", 0.0),
            ("amp_release", 0.2),
            ("vel_filter", 0.4),
            ("gain", 6.5),
        ],
    },
    Preset {
        name: "Sync Sweep",
        tags: &["lead", "80s", "aggressive"],
        params: &[
            ("a_sync", 1.0),
            ("b_fine", 0.0),
            ("pm_fenv", 0.7),
            ("pm_freq_a", 1.0),
            ("cutoff", 4_000.0),
            ("resonance", 0.15),
            ("env_amt", 0.1),
            ("f_attack", 0.5),
            ("f_decay", 1.0),
            ("f_sustain", 0.3),
            ("glide", 0.04),
            ("gain", -0.5),
        ],
    },
    Preset {
        name: "Pulse Keys",
        tags: &["keys", "80s", "warm"],
        params: &[
            ("vel_sens", 0.4),
            ("a_saw", 0.0),
            ("a_pulse", 1.0),
            ("a_pw", 0.5),
            ("b_level", 0.5),
            ("b_saw", 0.0),
            ("b_pulse", 1.0),
            ("b_pw", 0.5),
            ("b_fine", 7.0),
            ("cutoff", 1_500.0),
            ("env_amt", 0.4),
            ("f_decay", 0.6),
            ("f_sustain", 0.2),
            ("amp_decay", 1.2),
            ("amp_sustain", 0.3),
            ("amp_release", 0.4),
            ("gain", 0.5),
        ],
    },
    Preset {
        name: "Wide Unison Lead",
        tags: &["lead", "wide", "mono", "bright"],
        params: &[
            ("unison", 1.0),
            ("unison_detune", 0.45),
            ("b_level", 0.8),
            ("cutoff", 2_800.0),
            ("resonance", 0.2),
            ("env_amt", 0.3),
            ("f_decay", 0.8),
            ("f_sustain", 0.5),
            ("glide", 0.05),
            ("gain", 3.5),
        ],
    },
    Preset {
        name: "Warm Analog Pad",
        tags: &["pad", "warm", "vintage", "80s"],
        params: &[
            ("b_level", 0.8),
            ("b_fine", 10.0),
            ("cutoff", 900.0),
            ("env_amt", 0.25),
            ("f_attack", 1.2),
            ("f_decay", 2.0),
            ("f_sustain", 0.7),
            ("f_release", 1.5),
            ("amp_attack", 0.8),
            ("amp_sustain", 1.0),
            ("amp_release", 1.5),
            ("vintage", 0.6),
            ("gain", 0.0),
        ],
    },
    Preset {
        name: "Triangle Sub Bass",
        tags: &["bass", "dark", "clean"],
        params: &[
            ("a_saw", 0.0),
            ("a_pulse", 1.0),
            ("a_pw", 0.5),
            ("a_freq", -12.0),
            ("b_saw", 0.0),
            ("b_tri", 1.0),
            ("b_level", 0.6),
            ("b_freq", -12.0),
            ("b_fine", 3.0),
            ("cutoff", 500.0),
            ("env_amt", 0.4),
            ("f_decay", 0.25),
            ("f_sustain", 0.2),
            ("amp_sustain", 1.0),
            ("amp_release", 0.1),
            ("gain", -3.5),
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
            let mut s = Prophet::new(48_000.0);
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
        let mut s = Prophet::new(48_000.0);
        s.note_on(60, 1.0);
        let (mut l, mut r) = (vec![0.0; 9_600], vec![0.0; 9_600]);
        s.render(&mut l, &mut r);
        let p = peak(&l);
        assert!(l.iter().all(|x| x.is_finite()));
        assert!(p > 0.1 && p < 0.8, "peak {p}");
        s.note_off(60);
        for _ in 0..10 {
            l.fill(0.0);
            r.fill(0.0);
            s.render(&mut l, &mut r);
        }
        assert!(peak(&l) < 1e-3);
    }

    #[test]
    fn unison_stacks_every_voice_and_returns_to_the_held_note() {
        let mut s = Prophet::new(48_000.0);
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
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = Prophet::new(48_000.0);
        s.set_param("vintage", 0.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.8);
    }

    #[test]
    fn presets_are_valid_and_a_chord_stays_in_range() {
        assert!((10..=32).contains(&PRESETS.len()));
        for preset in PRESETS {
            let mut s = Prophet::new(48_000.0);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            for pitch in [48, 55, 60, 64, 67] {
                s.note_on(pitch, 1.0);
            }
            let (mut l, mut r) = (vec![0.0; 12_000], vec![0.0; 12_000]);
            s.render(&mut l, &mut r);
            let p = peak(&l);
            assert!(l.iter().all(|x| x.is_finite()), "{}", preset.name);
            assert!(p > 0.03 && p < 1.0, "{}: peak {p}", preset.name);
        }
    }

    #[test]
    fn the_arpeggiator_plays_held_keys_one_at_a_time_and_stops_on_release() {
        let mut s = Prophet::new(48_000.0);
        s.set_param("arp", 1.0);
        s.set_param("amp_release", 0.01);
        s.set_tempo(120.0);
        for p in [60, 64, 67] {
            s.note_on(p, 1.0);
        }
        let render = |s: &mut Prophet, frames: usize| {
            let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
            s.render(&mut l, &mut r);
            l
        };
        // 1/16 at 120 bpm = 6000 samples: within each step only that step's key is held.
        let mut held = Vec::new();
        for _ in 0..6 {
            let l = render(&mut s, 6_000);
            assert!(peak(&l) > 0.01 && peak(&l) < 1.0);
            let keys: Vec<u8> = s
                .voices
                .iter()
                .filter(|v| v.held)
                .map(|v| v.pitch)
                .collect();
            assert!(keys.len() <= 1, "{keys:?}");
            held.extend(keys);
        }
        assert!(held.is_empty() || held.iter().all(|p| [60, 64, 67].contains(p)));
        for p in [60, 64, 67] {
            s.note_off(p);
        }
        render(&mut s, 4_800);
        assert_eq!(s.voices.iter().filter(|v| v.aenv.is_active()).count(), 0);
        // Switched off, notes play straight on the voices again.
        s.set_param("arp", 0.0);
        s.note_on(60, 1.0);
        s.note_on(64, 1.0);
        render(&mut s, 480);
        assert_eq!(s.voices.iter().filter(|v| v.held).count(), 2);
    }

    #[test]
    fn mono_and_legato_play_one_voice_and_return_to_held_keys() {
        for mode in [1.0, 2.0] {
            let mut s = Prophet::new(48_000.0);
            s.set_param("voice_mode", mode);
            s.note_on(60, 1.0);
            s.note_on(64, 1.0);
            s.note_on(67, 1.0);
            let sounding = |s: &Prophet| s.voices.iter().filter(|v| v.held).count();
            assert_eq!(sounding(&s), 1, "mode {mode}");
            assert_eq!(s.voices[0].pitch, 67, "the newest key sounds");
            s.note_off(67);
            assert_eq!(sounding(&s), 1, "mode {mode}");
            assert_eq!(
                s.voices[0].pitch, 64,
                "returns to the latest key still held"
            );
            s.note_off(60);
            assert_eq!(
                s.voices[0].pitch, 64,
                "a lower key coming up changes nothing"
            );
            s.note_off(64);
            assert_eq!(sounding(&s), 0, "mode {mode}");
        }
    }

    #[test]
    fn legato_moves_the_held_note_to_the_new_key() {
        let mut s = Prophet::new(48_000.0);
        s.set_param("voice_mode", 2.0);
        s.set_param("amp_release", 0.5);
        s.note_on(60, 1.0);
        let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
        s.render(&mut l, &mut r);
        let gated_before = s.voices[0].aenv.is_active();
        s.note_on(64, 1.0);
        assert!(gated_before && s.voices[0].aenv.is_active());
        assert_eq!(s.voices[0].pitch, 64);
        assert_eq!(s.voices.iter().filter(|v| v.held).count(), 1);
    }

    #[test]
    fn poly_is_the_default_and_plays_chords() {
        let mut s = Prophet::new(48_000.0);
        s.note_on(60, 1.0);
        s.note_on(64, 1.0);
        assert_eq!(s.voices.iter().filter(|v| v.held).count(), 2);
    }
}
