//! Moog Memorymoog-style polysynth: six voices, each a small Minimoog of three VCOs (saw,
//! square and pulse switchable on each, footage 32'..4', VCO-2 and VCO-3 detunable, VCO-2
//! synced to VCO-1, VCO-3 optionally a low-frequency, keyboard-free modulator) and noise into
//! the 24 dB Moog ladder, with filter and loudness contours, poly-mod (filter contour and
//! VCO-3 into VCO-1 / VCO-2 pitch, pulse width and the filter), an LFO, mono / unison mode,
//! glide, voice pan spread and slop.

use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, Drift, Glide, Ladder, Vco};

const FEET: &[&str] = &["32'", "16'", "8'", "4'"];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.memorymoog",
    name: "Memorymoog",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "Memorymoog-style 6-voice poly: three VCOs per voice with sync and a low-freq \
                  VCO-3, noise, 24 dB Moog ladder, filter and loudness contours, poly-mod, \
                  LFO, mono/unison, glide. Huge basses, brass, leads, warm pads.",
    params: &[
        ParamInfo::choice("o1_feet", "Octave", FEET, 2).group("VCO-1"),
        ParamInfo::new("o1_saw", "Saw", 0.0, 1.0, 1.0, Unit::Toggle).group("VCO-1"),
        ParamInfo::new("o1_square", "Square", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO-1"),
        ParamInfo::new("o1_pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO-1"),
        ParamInfo::new("o1_pw", "Pulse Width", 0.0, 1.0, 0.3, Unit::Normal).group("VCO-1"),
        ParamInfo::new("o1_level", "Level", 0.0, 1.0, 1.0, Unit::Normal).group("VCO-1"),
        ParamInfo::choice("o2_feet", "Octave", FEET, 2).group("VCO-2"),
        ParamInfo::new("o2_saw", "Saw", 0.0, 1.0, 1.0, Unit::Toggle).group("VCO-2"),
        ParamInfo::new("o2_square", "Square", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO-2"),
        ParamInfo::new("o2_pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO-2"),
        ParamInfo::new("o2_pw", "Pulse Width", 0.0, 1.0, 0.3, Unit::Normal).group("VCO-2"),
        ParamInfo::new("o2_level", "Level", 0.0, 1.0, 0.8, Unit::Normal).group("VCO-2"),
        ParamInfo::new("o2_detune", "Detune", -50.0, 50.0, 6.0, Unit::Cents).group("VCO-2"),
        ParamInfo::new("o2_interval", "Interval", -12.0, 12.0, 0.0, Unit::Semitones).group("VCO-2"),
        ParamInfo::new("sync", "Sync 2 > 1", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO-2"),
        ParamInfo::choice("o3_feet", "Octave", FEET, 2).group("VCO-3"),
        ParamInfo::new("o3_saw", "Saw", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO-3"),
        ParamInfo::new("o3_square", "Square", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO-3"),
        ParamInfo::new("o3_pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO-3"),
        ParamInfo::new("o3_pw", "Pulse Width", 0.0, 1.0, 0.3, Unit::Normal).group("VCO-3"),
        ParamInfo::new("o3_level", "Level", 0.0, 1.0, 0.0, Unit::Normal).group("VCO-3"),
        ParamInfo::new("o3_detune", "Detune", -50.0, 50.0, -5.0, Unit::Cents).group("VCO-3"),
        ParamInfo::new("o3_interval", "Interval", -12.0, 12.0, 0.0, Unit::Semitones).group("VCO-3"),
        ParamInfo::new("o3_low", "Low Freq", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO-3"),
        ParamInfo::new("o3_kbd", "Kbd Track", 0.0, 1.0, 1.0, Unit::Toggle).group("VCO-3"),
        ParamInfo::new("noise", "Noise", 0.0, 1.0, 0.0, Unit::Normal).group("Mixer"),
        ParamInfo::new("cutoff", "Cutoff", 30.0, 18_000.0, 1_200.0, Unit::Hz).group("Filter"),
        ParamInfo::new("emphasis", "Emphasis", 0.0, 1.0, 0.15, Unit::Normal).group("Filter"),
        ParamInfo::new("contour", "Contour Amount", 0.0, 1.0, 0.45, Unit::Normal).group("Filter"),
        ParamInfo::choice("kbd", "Kbd Track", &["Off", "1/3", "2/3", "Full"], 2).group("Filter"),
        ParamInfo::new("f_attack", "Attack", 0.001, 10.0, 0.01, Unit::Seconds)
            .group("Filter Contour"),
        ParamInfo::new("f_decay", "Decay", 0.005, 10.0, 0.6, Unit::Seconds).group("Filter Contour"),
        ParamInfo::new("f_sustain", "Sustain", 0.0, 1.0, 0.4, Unit::Normal).group("Filter Contour"),
        ParamInfo::new("f_release", "Release", 0.005, 10.0, 0.4, Unit::Seconds)
            .group("Filter Contour"),
        ParamInfo::new("amp_attack", "Attack", 0.001, 10.0, 0.003, Unit::Seconds)
            .group("Loudness Contour"),
        ParamInfo::new("amp_decay", "Decay", 0.005, 10.0, 0.5, Unit::Seconds)
            .group("Loudness Contour"),
        ParamInfo::new("amp_sustain", "Sustain", 0.0, 1.0, 0.9, Unit::Normal)
            .group("Loudness Contour"),
        ParamInfo::new("amp_release", "Release", 0.005, 10.0, 0.3, Unit::Seconds)
            .group("Loudness Contour"),
        ParamInfo::new("pm_fenv", "Filter Contour", 0.0, 1.0, 0.0, Unit::Normal).group("Poly-Mod"),
        ParamInfo::new("pm_osc3", "VCO-3", 0.0, 1.0, 0.0, Unit::Normal).group("Poly-Mod"),
        ParamInfo::new("pm_freq1", "Freq 1", 0.0, 1.0, 0.0, Unit::Toggle).group("Poly-Mod"),
        ParamInfo::new("pm_freq2", "Freq 2", 0.0, 1.0, 0.0, Unit::Toggle).group("Poly-Mod"),
        ParamInfo::new("pm_pw", "PW 1/2", 0.0, 1.0, 0.0, Unit::Toggle).group("Poly-Mod"),
        ParamInfo::new("pm_filter", "Filter", 0.0, 1.0, 0.0, Unit::Toggle).group("Poly-Mod"),
        ParamInfo::new("lfo_rate", "Rate", 0.05, 30.0, 5.0, Unit::Hz).group("LFO"),
        ParamInfo::choice(
            "lfo_wave",
            "Wave",
            &["Triangle", "Saw Up", "Saw Down", "Square", "S/H"],
            0,
        )
        .group("LFO"),
        ParamInfo::new("lfo_pitch", "Pitch", 0.0, 1.0, 0.0, Unit::Normal).group("LFO"),
        ParamInfo::new("lfo_pw", "PW", 0.0, 1.0, 0.0, Unit::Normal).group("LFO"),
        ParamInfo::new("lfo_filter", "Filter", 0.0, 1.0, 0.0, Unit::Normal).group("LFO"),
        ParamInfo::new("glide", "Glide", 0.0, 2.0, 0.0, Unit::Seconds).group("Performance"),
        ParamInfo::new("unison", "Mono", 0.0, 1.0, 0.0, Unit::Toggle).group("Performance"),
        ParamInfo::new("unison_detune", "Mono Detune", 0.0, 1.0, 0.25, Unit::Normal)
            .group("Performance"),
        ParamInfo::new("spread", "Voice Pan", 0.0, 1.0, 0.3, Unit::Normal).group("Performance"),
        ParamInfo::new("slop", "Slop", 0.0, 1.0, 0.25, Unit::Normal).group("Performance"),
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
        wheels::WHEEL_VIB,
    ],
};

const VOICES: usize = 6;
const CONTROL: usize = 8;
const STACK: usize = 16;
const MIX: f32 = 0.3;
const OUT: f32 = 0.5;
const ENV_OCT: f32 = 7.0;
const VEL_FILTER_OCT: f32 = 3.0;

#[derive(Clone, Copy)]
struct Osc {
    transpose: f32,
    waves: [bool; 3],
    pw: f32,
    level: f32,
}

struct Voice {
    pitch: u8,
    velocity: f32,
    age: u64,
    held: bool,
    glide: Glide,
    vco: [Vco; 3],
    filter: Ladder,
    fenv: Adsr,
    aenv: Adsr,
    tune: [f32; 3],
    cut_off: f32,
    wander: Drift,
    spread: f32,
    pan: [f32; 2],
    noise: u32,
    o3_last: f32,
}

pub struct Memorymoog {
    sr: f32,
    voices: Vec<Voice>,
    clock: u64,
    rng: u32,
    osc: [Osc; 3],
    o2_offset: [f32; 2],
    o3_offset: [f32; 2],
    sync: bool,
    o3_low: bool,
    o3_kbd: bool,
    noise: f32,
    cutoff: f32,
    emphasis: f32,
    contour: f32,
    kbd: f32,
    f_adsr: [f32; 4],
    a_adsr: [f32; 4],
    pm_fenv: f32,
    pm_osc3: f32,
    pm_dest: [bool; 4],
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
    wheels: Wheels,
    stack: [u8; STACK],
    held: usize,
}

impl Memorymoog {
    pub fn new(sample_rate: f32) -> Self {
        let control_rate = sample_rate / CONTROL as f32;
        let voices = (0..VOICES)
            .map(|i| {
                let mut wander = Drift::new(0x3E30_0001 + 2_654_435 * i as u32);
                wander.set_rate(0.3 * (0.8 + 0.08 * i as f32), control_rate);
                Voice {
                    pitch: 60,
                    velocity: 0.0,
                    age: 0,
                    held: false,
                    glide: Glide::new(60.0),
                    vco: [Vco::default(), Vco::default(), Vco::default()],
                    filter: Ladder::new(sample_rate),
                    fenv: Adsr::default(),
                    aenv: Adsr::default(),
                    tune: [0.0; 3],
                    cut_off: 0.0,
                    wander,
                    spread: 0.0,
                    pan: [std::f32::consts::FRAC_1_SQRT_2; 2],
                    noise: 0x2545_F491 ^ (i as u32).wrapping_mul(0x9E37_79B9),
                    o3_last: 0.0,
                }
            })
            .collect();
        let osc = Osc {
            transpose: 0.0,
            waves: [true, false, false],
            pw: 0.3,
            level: 1.0,
        };
        let mut s = Self {
            sr: sample_rate,
            voices,
            clock: 0,
            rng: 0x3E30_1982,
            osc: [osc; 3],
            o2_offset: [0.06, 0.0],
            o3_offset: [-0.05, 0.0],
            sync: false,
            o3_low: false,
            o3_kbd: true,
            noise: 0.0,
            cutoff: 1_200.0,
            emphasis: 0.15,
            contour: 0.45,
            kbd: 2.0 / 3.0,
            f_adsr: [0.01, 0.6, 0.4, 0.4],
            a_adsr: [0.003, 0.5, 0.9, 0.3],
            pm_fenv: 0.0,
            pm_osc3: 0.0,
            pm_dest: [false; 4],
            lfo_inc: 0.0,
            lfo_phase: 0.0,
            lfo_wave: 0,
            lfo_hold: 0.0,
            lfo_depth: [0.0; 3],
            glide_time: 0.0,
            unison: false,
            unison_detune: 0.25,
            spread: 0.3,
            slop: 0.25,
            vel_sens: 0.0,
            vel_filter: 0.0,
            gain: 1.0,
            wheels: Wheels::new(control_rate),
            stack: [0; STACK],
            held: 0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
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

    fn update_layout(&mut self) {
        let n = (VOICES - 1) as f32;
        for (i, v) in self.voices.iter_mut().enumerate() {
            let x = i as f32 / n * 2.0 - 1.0;
            v.spread = if self.unison {
                x * self.unison_detune * 0.3
            } else {
                0.0
            };
            let angle = (x * self.spread + 1.0) * std::f32::consts::FRAC_PI_4;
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
            self.rand() * self.slop * 0.08,
            self.rand() * self.slop * 0.1,
            self.rand() * self.slop * 0.1,
        ];
        let cut_off = self.rand() * self.slop * 0.12;
        let phases = [self.rand(), self.rand(), self.rand()];
        let glide = self.glide_time > 0.0;
        let v = &mut self.voices[i];
        let first = !v.aenv.is_active();
        v.pitch = pitch;
        v.velocity = velocity.clamp(0.0, 1.0);
        v.held = true;
        v.tune = tune;
        v.cut_off = cut_off;
        if first {
            for (o, p) in v.vco.iter_mut().zip(phases) {
                o.set_phase(p);
            }
            v.filter.reset();
        }
        if first || !glide {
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

    fn lfo(&mut self) -> f32 {
        self.lfo_phase += self.lfo_inc;
        if self.lfo_phase >= 1.0 {
            self.lfo_phase -= 1.0;
            if self.lfo_wave == 4 {
                self.lfo_hold = self.rand();
            }
        }
        let p = self.lfo_phase;
        match self.lfo_wave {
            1 => 2.0 * p - 1.0,
            2 => 1.0 - 2.0 * p,
            3 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            4 => self.lfo_hold,
            _ => 1.0 - 4.0 * (p - 0.5).abs(),
        }
    }
}

#[inline]
fn white(state: &mut u32) -> f32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
}

impl Instrument for Memorymoog {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let on = value >= 0.5;
        let control_rate = self.sr / CONTROL as f32;
        if let Some(rest) = id.strip_prefix('o') {
            let n = rest.as_bytes().first().map(|b| b.wrapping_sub(b'1'));
            if let (Some(n @ 0..=2), Some(key)) = (n, rest.get(2..)) {
                let o = &mut self.osc[n as usize];
                let handled = match key {
                    "feet" => {
                        o.transpose = (value.round().clamp(0.0, 3.0) - 2.0) * 12.0;
                        true
                    }
                    "saw" => {
                        o.waves[0] = on;
                        true
                    }
                    "square" => {
                        o.waves[1] = on;
                        true
                    }
                    "pulse" => {
                        o.waves[2] = on;
                        true
                    }
                    "pw" => {
                        o.pw = value.clamp(0.0, 1.0);
                        true
                    }
                    "level" => {
                        o.level = value.clamp(0.0, 1.0);
                        true
                    }
                    _ => false,
                };
                if handled {
                    return;
                }
            }
        }
        match id {
            "o2_detune" => self.o2_offset[0] = value.clamp(-50.0, 50.0) * 0.01,
            "o2_interval" => self.o2_offset[1] = value.round().clamp(-12.0, 12.0),
            "o3_detune" => self.o3_offset[0] = value.clamp(-50.0, 50.0) * 0.01,
            "o3_interval" => self.o3_offset[1] = value.round().clamp(-12.0, 12.0),
            "sync" => self.sync = on,
            "o3_low" => self.o3_low = on,
            "o3_kbd" => self.o3_kbd = on,
            "noise" => self.noise = value.clamp(0.0, 1.0),
            "cutoff" => self.cutoff = value.clamp(30.0, 18_000.0),
            "emphasis" => self.emphasis = value.clamp(0.0, 1.0),
            "contour" => self.contour = value.clamp(0.0, 1.0),
            "kbd" => self.kbd = value.round().clamp(0.0, 3.0) / 3.0,
            "f_attack" => self.f_adsr[0] = value,
            "f_decay" => self.f_adsr[1] = value,
            "f_sustain" => self.f_adsr[2] = value,
            "f_release" => self.f_adsr[3] = value,
            "amp_attack" => self.a_adsr[0] = value,
            "amp_decay" => self.a_adsr[1] = value,
            "amp_sustain" => self.a_adsr[2] = value,
            "amp_release" => self.a_adsr[3] = value,
            "pm_fenv" => self.pm_fenv = value.clamp(0.0, 1.0),
            "pm_osc3" => self.pm_osc3 = value.clamp(0.0, 1.0),
            "pm_freq1" => self.pm_dest[0] = on,
            "pm_freq2" => self.pm_dest[1] = on,
            "pm_pw" => self.pm_dest[2] = on,
            "pm_filter" => self.pm_dest[3] = on,
            "lfo_rate" => self.lfo_inc = value.clamp(0.05, 30.0) / control_rate,
            "lfo_wave" => self.lfo_wave = value.round().clamp(0.0, 4.0) as u8,
            "lfo_pitch" => self.lfo_depth[0] = value.clamp(0.0, 1.0),
            "lfo_pw" => self.lfo_depth[1] = value.clamp(0.0, 1.0),
            "lfo_filter" => self.lfo_depth[2] = value.clamp(0.0, 1.0),
            "glide" => {
                self.glide_time = value;
                for v in &mut self.voices {
                    v.glide.set_time(value, control_rate);
                }
            }
            "unison" => {
                self.unison = on;
                self.held = 0;
                self.update_layout();
            }
            "unison_detune" => {
                self.unison_detune = value.clamp(0.0, 1.0);
                self.update_layout();
            }
            "spread" => {
                self.spread = value.clamp(0.0, 1.0);
                self.update_layout();
            }
            "slop" => self.slop = value.clamp(0.0, 1.0),
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "vel_filter" => self.vel_filter = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
            _ => {
                self.wheels.set_param(id, value);
                return;
            }
        }
        if id.starts_with("f_") || id.starts_with("amp_") {
            self.update_envs();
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
                let note = self.stack[self.held - 1];
                for i in 0..VOICES {
                    let vel = self.voices[i].velocity;
                    self.start_voice(i, note, vel, false);
                }
                return;
            }
            self.all_notes_off();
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
        let n = left.len().min(right.len());
        let out = OUT * self.gain * std::f32::consts::SQRT_2
            / if self.unison {
                VOICES as f32 * 0.4
            } else {
                1.0
            };
        let osc = self.osc;
        // Square and Pulse share the VCO's pulse output: Square holds it at 50 %.
        let pulse_on = osc.map(|o| o.waves[1] || o.waves[2]);
        let norms = osc.map(|o| {
            let count = (o.waves[0] as usize + (o.waves[1] || o.waves[2]) as usize).max(1);
            1.0 / (count as f32).sqrt()
        });
        let audio_pm = self.pm_osc3 > 0.0 && (self.pm_dest[0] || self.pm_dest[1]);
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CONTROL);
            let bend = self.wheels.tick();
            let lfo = self.lfo();
            for v in self.voices.iter_mut() {
                if !v.aenv.is_active() {
                    continue;
                }
                let pitch = v.glide.next() + v.spread + bend;
                let wander = v.wander.next() * self.slop;
                let fenv = v.fenv.next();
                let lfo_semis = lfo * self.lfo_depth[0] * 2.0;
                let pm_env = self.pm_fenv * fenv * 24.0;
                let base = [
                    pitch + osc[0].transpose + v.tune[0] + wander * 0.05,
                    pitch + osc[1].transpose + self.o2_offset[0] + self.o2_offset[1] + v.tune[1]
                        - wander * 0.05,
                    if self.o3_kbd { pitch } else { 48.0 }
                        + osc[2].transpose
                        + self.o3_offset[0]
                        + self.o3_offset[1]
                        + v.tune[2]
                        + if self.o3_low { -60.0 } else { 0.0 },
                ];
                let mut hz = [0.0f32; 3];
                for (k, (h, b)) in hz.iter_mut().zip(base).enumerate() {
                    let mut s = b + if k < 2 { lfo_semis } else { 0.0 };
                    if k < 2 && self.pm_dest[k] {
                        s += pm_env;
                    }
                    *h = midi_to_hz(s);
                }
                v.vco[2].set_freq(hz[2], sr);
                let pw_mod = lfo * self.lfo_depth[1] * 0.4
                    + if self.pm_dest[2] {
                        (self.pm_fenv * fenv + self.pm_osc3 * v.o3_last) * 0.4
                    } else {
                        0.0
                    };
                for (k, (vco, o)) in v.vco.iter_mut().zip(&osc).enumerate() {
                    let pw = if o.waves[1] {
                        0.5
                    } else {
                        0.5 - 0.45 * o.pw + if k < 2 { pw_mod } else { 0.0 }
                    };
                    vco.pw = pw.clamp(0.05, 0.95);
                }
                let mut oct = self.contour * fenv * ENV_OCT
                    + self.kbd * (pitch - 60.0) / 12.0
                    + lfo * self.lfo_depth[2] * 3.0
                    + v.cut_off
                    + wander * 0.1
                    - self.vel_filter * VEL_FILTER_OCT * (1.0 - v.velocity);
                if self.pm_dest[3] {
                    oct += (self.pm_fenv * fenv + self.pm_osc3 * v.o3_last) * 4.0;
                }
                let fc = self.cutoff * oct.clamp(-12.0, 12.0).exp2();
                v.filter.set(fc, self.emphasis * 0.98);
                let vel = 1.0 - self.vel_sens * (1.0 - v.velocity);
                let gain = out * vel;
                for i in start..start + len {
                    let o3 = v.vco[2].next();
                    let w3 = (if osc[2].waves[0] { o3.saw } else { 0.0 }
                        + if pulse_on[2] { o3.pulse } else { 0.0 })
                        * norms[2];
                    // As a modulator VCO-3 is always heard as its triangle when no wave is on.
                    let m3 = if osc[2].waves.iter().any(|&w| w) {
                        w3
                    } else {
                        o3.tri
                    };
                    v.o3_last = m3;
                    let xm = if audio_pm {
                        (self.pm_osc3 * m3 * 2.0).exp2()
                    } else {
                        1.0
                    };
                    v.vco[0].set_freq(hz[0] * if self.pm_dest[0] { xm } else { 1.0 }, sr);
                    v.vco[1].set_freq(hz[1] * if self.pm_dest[1] { xm } else { 1.0 }, sr);
                    let o1 = v.vco[0].next();
                    if self.sync {
                        if let Some(f) = o1.wrapped {
                            v.vco[1].sync(f);
                        }
                    }
                    let o2 = v.vco[1].next();
                    let wave = |o: &studio_dsp::VcoOut, k: usize| {
                        (if osc[k].waves[0] { o.saw } else { 0.0 }
                            + if pulse_on[k] { o.pulse } else { 0.0 })
                            * norms[k]
                    };
                    let mix = wave(&o1, 0) * osc[0].level
                        + wave(&o2, 1) * osc[1].level
                        + w3 * osc[2].level
                        + white(&mut v.noise) * self.noise;
                    let y = v.filter.process(mix * MIX);
                    let s = y * v.aenv.next() * gain;
                    left[i] += s * v.pan[0];
                    right[i] += s * v.pan[1];
                }
                for _ in 1..len {
                    v.fenv.next();
                }
            }
            start += len;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Memory Brass",
        tags: &["brass", "80s", "fat", "poly", "classic"],
        params: &[
            ("vel_sens", 0.3),
            ("o3_saw", 1.0),
            ("o3_level", 0.6),
            ("cutoff", 450.0),
            ("contour", 0.55),
            ("f_attack", 0.1),
            ("f_decay", 0.9),
            ("f_sustain", 0.55),
            ("amp_attack", 0.04),
            ("amp_sustain", 1.0),
            ("vel_filter", 0.5),
            ("gain", -3.0),
        ],
    },
    Preset {
        name: "Mono Thunder Bass",
        tags: &["bass", "mono", "unison", "huge"],
        params: &[
            ("unison", 1.0),
            ("unison_detune", 0.2),
            ("o1_feet", 1.0),
            ("o2_feet", 1.0),
            ("o3_feet", 0.0),
            ("o3_saw", 1.0),
            ("o3_level", 0.8),
            ("cutoff", 250.0),
            ("emphasis", 0.3),
            ("contour", 0.5),
            ("f_decay", 0.35),
            ("f_sustain", 0.15),
            ("amp_sustain", 0.85),
            ("amp_release", 0.12),
            ("glide", 0.04),
            ("spread", 0.15),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "Three-Osc Lead",
        tags: &["lead", "mono", "fat", "70s"],
        params: &[
            ("unison", 1.0),
            ("unison_detune", 0.1),
            ("o2_interval", 7.0),
            ("o3_saw", 1.0),
            ("o3_level", 0.6),
            ("o3_feet", 3.0),
            ("cutoff", 1_500.0),
            ("emphasis", 0.35),
            ("contour", 0.35),
            ("glide", 0.08),
            ("wheel_vib", 0.4),
        ],
    },
    Preset {
        name: "Warm Poly Pad",
        tags: &["pad", "warm", "lush", "soft"],
        params: &[
            ("vel_sens", 0.2),
            ("o2_detune", 9.0),
            ("o3_saw", 1.0),
            ("o3_detune", -11.0),
            ("o3_level", 0.6),
            ("cutoff", 900.0),
            ("contour", 0.2),
            ("f_attack", 1.0),
            ("f_sustain", 0.7),
            ("amp_attack", 0.8),
            ("amp_release", 1.8),
            ("lfo_rate", 4.5),
            ("lfo_pitch", 0.03),
            ("spread", 0.8),
            ("slop", 0.5),
        ],
    },
    Preset {
        name: "Analog Strings",
        tags: &["strings", "vintage", "pad", "80s"],
        params: &[
            ("vel_sens", 0.2),
            ("o1_saw", 0.0),
            ("o1_pulse", 1.0),
            ("o1_pw", 0.6),
            ("o2_detune", 12.0),
            ("lfo_rate", 0.7),
            ("lfo_pw", 0.4),
            ("cutoff", 2_200.0),
            ("contour", 0.1),
            ("amp_attack", 0.45),
            ("amp_release", 1.2),
            ("spread", 0.9),
        ],
    },
    Preset {
        name: "Sync Scream",
        tags: &["lead", "sync", "aggressive", "poly-mod"],
        params: &[
            ("vel_sens", 0.3),
            ("sync", 1.0),
            ("o1_level", 0.3),
            ("o2_interval", 12.0),
            ("pm_fenv", 0.6),
            ("pm_freq2", 1.0),
            ("f_decay", 1.2),
            ("f_sustain", 0.2),
            ("cutoff", 2_500.0),
            ("emphasis", 0.3),
            ("contour", 0.2),
            ("glide", 0.04),
        ],
    },
    Preset {
        name: "Poly-Mod Clang",
        tags: &["bell", "metallic", "poly-mod", "fm"],
        params: &[
            ("vel_sens", 0.4),
            ("o2_level", 0.0),
            ("o3_interval", 7.0),
            ("o3_feet", 3.0),
            ("o3_detune", 0.0),
            ("pm_osc3", 0.55),
            ("pm_freq1", 1.0),
            ("cutoff", 4_000.0),
            ("contour", 0.15),
            ("amp_attack", 0.001),
            ("amp_decay", 2.0),
            ("amp_sustain", 0.0),
            ("amp_release", 1.5),
        ],
    },
    Preset {
        name: "Wobble Keys",
        tags: &["keys", "movement", "filter", "funky"],
        params: &[
            ("vel_sens", 0.4),
            ("o1_saw", 0.0),
            ("o1_square", 1.0),
            ("o3_low", 1.0),
            ("o3_kbd", 0.0),
            ("o3_feet", 2.0),
            ("pm_osc3", 0.5),
            ("pm_filter", 1.0),
            ("cutoff", 700.0),
            ("emphasis", 0.45),
            ("contour", 0.3),
            ("amp_decay", 1.2),
            ("amp_sustain", 0.5),
            ("amp_release", 0.3),
        ],
    },
    Preset {
        name: "Ladder Pluck",
        tags: &["pluck", "percussive", "resonant", "bright"],
        params: &[
            ("vel_sens", 0.5),
            ("cutoff", 300.0),
            ("emphasis", 0.55),
            ("contour", 0.65),
            ("f_decay", 0.25),
            ("f_sustain", 0.0),
            ("amp_decay", 0.6),
            ("amp_sustain", 0.0),
            ("amp_release", 0.2),
            ("vel_filter", 0.6),
        ],
    },
    Preset {
        name: "Hollow Square",
        tags: &["keys", "hollow", "square", "retro"],
        params: &[
            ("vel_sens", 0.4),
            ("o1_saw", 0.0),
            ("o1_square", 1.0),
            ("o2_saw", 0.0),
            ("o2_square", 1.0),
            ("o2_feet", 3.0),
            ("o2_level", 0.5),
            ("cutoff", 1_800.0),
            ("contour", 0.2),
            ("amp_decay", 1.5),
            ("amp_sustain", 0.4),
            ("amp_release", 0.4),
        ],
    },
    Preset {
        name: "Sweep Pad",
        tags: &["pad", "sweep", "resonant", "evolving"],
        params: &[
            ("vel_sens", 0.2),
            ("o2_detune", 8.0),
            ("o3_saw", 1.0),
            ("o3_level", 0.5),
            ("o3_feet", 1.0),
            ("cutoff", 350.0),
            ("emphasis", 0.6),
            ("contour", 0.45),
            ("f_attack", 2.5),
            ("f_decay", 3.0),
            ("f_sustain", 0.3),
            ("amp_attack", 0.6),
            ("amp_release", 1.8),
            ("lfo_rate", 0.2),
            ("lfo_filter", 0.15),
            ("spread", 1.0),
        ],
    },
    Preset {
        name: "S/H Burble",
        tags: &["fx", "sample-hold", "random", "sci-fi"],
        params: &[
            ("lfo_wave", 4.0),
            ("lfo_rate", 9.0),
            ("lfo_filter", 0.5),
            ("cutoff", 900.0),
            ("emphasis", 0.7),
            ("contour", 0.1),
            ("amp_sustain", 1.0),
            ("amp_release", 0.5),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn render(s: &mut Memorymoog, n: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        (l, r)
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Memorymoog::new(48_000.0);
        s.note_on(48, 1.0);
        let (l, r) = render(&mut s, 9_600);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        let p = peak(&l).max(peak(&r));
        assert!(p > 0.05 && p < 0.9, "peak {p}");
        s.note_off(48);
        for _ in 0..6 {
            render(&mut s, 9_600);
        }
        let (l, r) = render(&mut s, 4_800);
        assert!(peak(&l).max(peak(&r)) < 1e-3);
    }

    #[test]
    fn every_vco_param_reaches_its_vco() {
        let mut s = Memorymoog::new(48_000.0);
        s.set_param("o3_feet", 0.0);
        s.set_param("o2_square", 1.0);
        s.set_param("o1_level", 0.25);
        assert_eq!(s.osc[2].transpose, -24.0);
        assert!(s.osc[1].waves[1]);
        assert_eq!(s.osc[0].level, 0.25);
    }

    #[test]
    fn renders_are_reproducible_and_identical_across_block_sizes() {
        let play = |block: usize| {
            let mut s = Memorymoog::new(48_000.0);
            s.set_param("slop", 1.0);
            s.set_param("pm_osc3", 0.4);
            s.set_param("pm_freq1", 1.0);
            s.set_param("o3_level", 0.5);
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
        assert_eq!(a, play(512));
        assert_eq!(a, play(64));
    }

    #[test]
    fn sync_and_poly_mod_change_the_tone() {
        let tone = |id: &str| {
            let mut s = Memorymoog::new(48_000.0);
            s.set_param("slop", 0.0);
            s.set_param("cutoff", 8_000.0);
            s.set_param("o2_interval", 7.0);
            s.set_param("o3_level", 0.0);
            s.set_param("pm_osc3", 0.6);
            s.set_param(id, 1.0);
            s.note_on(48, 1.0);
            render(&mut s, 4_800).0
        };
        let base = tone("gain");
        for id in ["sync", "pm_freq1"] {
            let diff: f32 = base.iter().zip(&tone(id)).map(|(a, b)| (a - b).abs()).sum();
            assert!(diff > 10.0, "{id} made no difference ({diff})");
        }
    }

    #[test]
    fn full_emphasis_and_modulation_stay_finite() {
        let mut s = Memorymoog::new(48_000.0);
        for (id, v) in [
            ("emphasis", 1.0),
            ("contour", 1.0),
            ("pm_osc3", 1.0),
            ("pm_fenv", 1.0),
            ("pm_freq1", 1.0),
            ("pm_freq2", 1.0),
            ("pm_pw", 1.0),
            ("pm_filter", 1.0),
            ("o3_level", 1.0),
            ("noise", 1.0),
            ("lfo_filter", 1.0),
            ("lfo_rate", 30.0),
        ] {
            s.set_param(id, v);
        }
        for p in [24, 48, 72, 96, 108] {
            s.note_on(p, 1.0);
        }
        let (l, r) = render(&mut s, 48_000);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        assert!(peak(&l).max(peak(&r)) < 2.0);
    }

    #[test]
    fn mono_stacks_every_voice_and_returns_to_the_held_note() {
        let mut s = Memorymoog::new(48_000.0);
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
        let mut s = Memorymoog::new(48_000.0);
        s.set_param("slop", 0.0);
        s.set_param("spread", 0.0);
        s.set_param("o2_detune", 0.0);
        s.set_param("cutoff", 4_000.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.9);
    }

    #[test]
    fn presets_are_valid_tagged_and_a_chord_stays_in_range() {
        assert!((10..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}", preset.name);
            let mut s = Memorymoog::new(48_000.0);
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
