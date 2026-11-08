//! Roland SH-101-style monosynth: one VCO whose saw, pulse, sub-oscillator and noise are
//! mixed on sliders (pulse width manual, from the LFO or from the envelope; sub one octave
//! down square, two octaves down square or two octaves down pulse), an IR3109-style 24 dB
//! low-pass with env, LFO and key follow, one ADSR, a VCA on the envelope or the gate, an LFO
//! (triangle, square, random, noise) into pitch and filter, envelope triggering by gate, gate
//! + trigger or the LFO, portamento off / on / auto (legato only), and the shared arpeggiator.

use crate::arp::{self, Arp};
use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, Blep, DcBlocker, Glide, OtaLowpass, Oversampler, Vco, BLEP_LATENCY};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.sh101",
    name: "SH-101",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "SH-101-style monosynth: one VCO mixing saw, pulse (PWM), sub-oscillator and \
                  noise into a 24 dB IR3109-style filter, ADSR, LFO, LFO-triggered envelope, \
                  auto portamento and a tempo-synced arpeggiator. Basses, sequences, blips.",
    params: &[
        ParamInfo::choice("range", "Range", &["16'", "8'", "4'", "2'"], 1).group("VCO"),
        ParamInfo::new("lfo_pitch", "Mod", 0.0, 1.0, 0.0, Unit::Normal).group("VCO"),
        ParamInfo::new("pw", "Pulse Width", 0.0, 1.0, 0.0, Unit::Normal).group("VCO"),
        ParamInfo::choice("pwm_src", "PWM", &["Manual", "LFO", "Env"], 0).group("VCO"),
        ParamInfo::choice("sub_mode", "Sub", &["-1 Oct", "-2 Oct", "-2 Oct Pulse"], 0).group("VCO"),
        ParamInfo::new("saw", "Saw", 0.0, 1.0, 1.0, Unit::Normal).group("Source Mixer"),
        ParamInfo::new("pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Normal).group("Source Mixer"),
        ParamInfo::new("sub", "Sub", 0.0, 1.0, 0.0, Unit::Normal).group("Source Mixer"),
        ParamInfo::new("noise", "Noise", 0.0, 1.0, 0.0, Unit::Normal).group("Source Mixer"),
        ParamInfo::new("cutoff", "Freq", 30.0, 18_000.0, 1_500.0, Unit::Hz).group("VCF"),
        ParamInfo::new("resonance", "Res", 0.0, 1.0, 0.2, Unit::Normal).group("VCF"),
        ParamInfo::new("env_amt", "Env", 0.0, 1.0, 0.4, Unit::Normal).group("VCF"),
        ParamInfo::new("lfo_filter", "Mod", 0.0, 1.0, 0.0, Unit::Normal).group("VCF"),
        ParamInfo::new("kbd", "Kybd", 0.0, 1.0, 0.5, Unit::Normal).group("VCF"),
        ParamInfo::new("attack", "Attack", 0.001, 5.0, 0.002, Unit::Seconds).group("Env"),
        ParamInfo::new("decay", "Decay", 0.005, 5.0, 0.3, Unit::Seconds).group("Env"),
        ParamInfo::new("sustain", "Sustain", 0.0, 1.0, 0.5, Unit::Normal).group("Env"),
        ParamInfo::new("release", "Release", 0.005, 5.0, 0.15, Unit::Seconds).group("Env"),
        ParamInfo::choice("trigger", "Env Trigger", &["Gate + Trig", "Gate", "LFO"], 0)
            .group("Env"),
        ParamInfo::choice("vca", "VCA", &["Env", "Gate"], 0).group("VCA"),
        ParamInfo::new("lfo_rate", "Rate", 0.1, 30.0, 4.0, Unit::Hz).group("LFO"),
        ParamInfo::choice(
            "lfo_wave",
            "Wave",
            &["Triangle", "Square", "Random", "Noise"],
            0,
        )
        .group("LFO"),
        ParamInfo::choice("portamento", "Portamento", &["Off", "On", "Auto"], 0)
            .group("Performance"),
        ParamInfo::new("glide", "Time", 0.0, 1.5, 0.1, Unit::Seconds).group("Performance"),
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
        arp::MODE,
        arp::RANGE,
        arp::RATE,
        arp::GATE,
        arp::HOLD,
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
        wheels::BEND_RANGE,
        wheels::WHEEL_VIB,
    ],
};

/// Room for the VCA delay ([`BLEP_LATENCY`] plus the 2x oversampler's latency).
const VCA_DELAY_MAX: usize = 32;
const CONTROL: usize = 8;
const STACK: usize = 16;
const MIX: f32 = 0.4;
const OUT: f32 = 0.5;
const ENV_OCT: f32 = 7.0;
const VEL_FILTER_OCT: f32 = 3.0;

pub struct Sh101 {
    sr: f32,
    vco: Vco,
    /// The sub-oscillator's flip-flop divider: counts VCO cycles.
    divider: u8,
    sub_blep: Blep,
    filter: OtaLowpass,
    /// The filter's saturating loop runs 2x oversampled so its harmonics do not fold back.
    os: Oversampler,
    /// The VCA gain, delayed by the VCO's and the oversampler's latency so the envelope meets
    /// the sound it was meant for.
    vca_delay: [f32; VCA_DELAY_MAX],
    vca_pos: usize,
    env: Adsr,
    glide: Glide,
    wheels: Wheels,
    arp: Arp,
    rng: u32,
    noise_state: u32,

    gate: bool,
    /// The VCA in Gate mode, smoothed over a couple of milliseconds so it does not click.
    gate_amp: f32,
    velocity: f32,
    env_value: f32,
    lfo_phase: f32,
    lfo_inc: f32,
    lfo_hold: f32,
    lfo_value: f32,

    range: f32,
    lfo_pitch: f32,
    pw: f32,
    pwm_src: u8,
    sub_mode: u8,
    levels: [f32; 4],
    cutoff: f32,
    resonance: f32,
    env_amt: f32,
    lfo_filter: f32,
    kbd: f32,
    adsr: [f32; 4],
    trigger: u8,
    vca_gate: bool,
    lfo_wave: u8,
    portamento: u8,
    glide_time: f32,
    vel_sens: f32,
    vel_filter: f32,
    gain: f32,
    /// The output coupling: a pulse off 50% duty carries an offset.
    dc: DcBlocker,

    stack: [u8; STACK],
    held: usize,
}

impl Sh101 {
    pub fn new(sample_rate: f32) -> Self {
        let control_rate = sample_rate / CONTROL as f32;
        let mut s = Self {
            sr: sample_rate,
            vco: Vco::default(),
            divider: 0,
            sub_blep: Blep::default(),
            filter: OtaLowpass::default(),
            os: Oversampler::new(2),
            vca_delay: [0.0; VCA_DELAY_MAX],
            vca_pos: 0,
            env: Adsr::default(),
            glide: Glide::new(48.0),
            wheels: Wheels::new(control_rate),
            arp: Arp::new(),
            rng: 0x5101_0101,
            noise_state: 0x0101_5101,
            gate: false,
            gate_amp: 0.0,
            velocity: 1.0,
            env_value: 0.0,
            lfo_phase: 0.0,
            lfo_inc: 0.0,
            lfo_hold: 0.0,
            lfo_value: 0.0,
            range: 0.0,
            lfo_pitch: 0.0,
            pw: 0.0,
            pwm_src: 0,
            sub_mode: 0,
            levels: [1.0, 0.0, 0.0, 0.0],
            cutoff: 1_500.0,
            resonance: 0.2,
            env_amt: 0.4,
            lfo_filter: 0.0,
            kbd: 0.5,
            adsr: [0.002, 0.3, 0.5, 0.15],
            trigger: 0,
            vca_gate: false,
            lfo_wave: 0,
            portamento: 0,
            glide_time: 0.1,
            vel_sens: 0.0,
            vel_filter: 0.0,
            gain: 1.0,
            dc: DcBlocker::new(5.0, sample_rate),
            stack: [0; STACK],
            held: 0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }

    #[inline]
    /// The sub-oscillator's level now: flip-flops off the VCO, one octave down a square
    /// toggling every cycle, two down every other cycle; the pulse sub is high one cycle in four.
    fn sub_level(&self) -> f32 {
        match self.sub_mode {
            0 => {
                if self.divider & 1 == 0 {
                    1.0
                } else {
                    -1.0
                }
            }
            1 => {
                if self.divider & 2 == 0 {
                    1.0
                } else {
                    -1.0
                }
            }
            _ => {
                if self.divider & 3 == 0 {
                    1.0
                } else {
                    -0.5
                }
            }
        }
    }

    fn noise(&mut self) -> f32 {
        let mut x = self.noise_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.noise_state = x;
        (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }

    /// Plays `pitch` on the one voice. `legato`: a key was already down.
    fn voice_on(&mut self, pitch: u8, velocity: f32, legato: bool) {
        let glide = match self.portamento {
            1 => self.gate || self.env.is_active(),
            2 => legato,
            _ => false,
        };
        if glide && self.glide_time > 0.0 {
            self.glide.set_target(pitch as f32);
        } else {
            self.glide.jump(pitch as f32);
        }
        // Gate + Trig retriggers on every key; Gate only from silence; LFO leaves it to the LFO.
        let retrigger = match self.trigger {
            0 => true,
            1 => !self.gate,
            _ => !self.gate,
        };
        if !self.env.is_active() {
            self.filter.reset();
        }
        self.velocity = velocity.clamp(0.0, 1.0);
        self.gate = true;
        if retrigger {
            self.env.gate_on();
        }
    }

    fn voice_off(&mut self) {
        self.gate = false;
        self.env.gate_off();
    }

    fn key_on(&mut self, pitch: u8, velocity: f32) {
        self.remove(pitch);
        if self.held == STACK {
            self.stack.copy_within(1.., 0);
            self.held -= 1;
        }
        let legato = self.held > 0;
        self.stack[self.held] = pitch;
        self.held += 1;
        self.voice_on(pitch, velocity, legato);
    }

    fn key_off(&mut self, pitch: u8) {
        let top = self.held > 0 && self.stack[self.held - 1] == pitch;
        self.remove(pitch);
        if !top {
            return;
        }
        if self.held > 0 {
            let note = self.stack[self.held - 1];
            let glide = self.portamento > 0 && self.glide_time > 0.0;
            if glide {
                self.glide.set_target(note as f32);
            } else {
                self.glide.jump(note as f32);
            }
        } else {
            self.voice_off();
        }
    }

    fn remove(&mut self, pitch: u8) {
        if let Some(i) = self.stack[..self.held].iter().position(|&p| p == pitch) {
            self.stack.copy_within(i + 1..self.held, i);
            self.held -= 1;
        }
    }

    /// Advances the LFO one control period; returns its value and whether a cycle began.
    fn lfo(&mut self) -> (f32, bool) {
        self.lfo_phase += self.lfo_inc;
        let wrapped = self.lfo_phase >= 1.0;
        if wrapped {
            self.lfo_phase -= 1.0;
            if self.lfo_wave == 2 {
                self.lfo_hold = self.rand();
            }
        }
        let p = self.lfo_phase;
        let v = match self.lfo_wave {
            1 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            2 => self.lfo_hold,
            3 => self.rand(),
            _ => 1.0 - 4.0 * (p - 0.5).abs(),
        };
        (v, wrapped)
    }
}

impl Instrument for Sh101 {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let control_rate = self.sr / CONTROL as f32;
        let pick = |n: u8| value.round().clamp(0.0, (n - 1) as f32) as u8;
        match id {
            "range" => self.range = (pick(4) as f32 - 1.0) * 12.0,
            "lfo_pitch" => self.lfo_pitch = value.clamp(0.0, 1.0),
            "pw" => self.pw = value.clamp(0.0, 1.0),
            "pwm_src" => self.pwm_src = pick(3),
            "sub_mode" => self.sub_mode = pick(3),
            "saw" => self.levels[0] = value.clamp(0.0, 1.0),
            "pulse" => self.levels[1] = value.clamp(0.0, 1.0),
            "sub" => self.levels[2] = value.clamp(0.0, 1.0),
            "noise" => self.levels[3] = value.clamp(0.0, 1.0),
            "cutoff" => self.cutoff = value.clamp(30.0, 18_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "env_amt" => self.env_amt = value.clamp(0.0, 1.0),
            "lfo_filter" => self.lfo_filter = value.clamp(0.0, 1.0),
            "kbd" => self.kbd = value.clamp(0.0, 1.0),
            "attack" => self.adsr[0] = value,
            "decay" => self.adsr[1] = value,
            "sustain" => self.adsr[2] = value.clamp(0.0, 1.0),
            "release" => self.adsr[3] = value,
            "trigger" => self.trigger = pick(3),
            "vca" => self.vca_gate = pick(2) == 1,
            "lfo_rate" => self.lfo_inc = value.clamp(0.1, 30.0) / control_rate,
            "lfo_wave" => self.lfo_wave = pick(4),
            "portamento" => self.portamento = pick(3),
            "glide" => {
                self.glide_time = value.clamp(0.0, 1.5);
                self.glide.set_time(self.glide_time, control_rate);
            }
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "vel_filter" => self.vel_filter = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
            _ => {
                if !self.wheels.set_param(id, value) {
                    let was = self.arp.enabled();
                    if self.arp.set_param(id, value) && !was && self.arp.enabled() {
                        self.held = 0;
                        self.voice_off();
                    }
                }
                return;
            }
        }
        if matches!(id, "attack" | "decay" | "sustain" | "release") {
            let [a, d, s, r] = self.adsr;
            self.env.set(a, d, s, r, self.sr);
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
        self.held = 0;
        self.voice_off();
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
        let sr = self.sr;
        let n = left.len().min(right.len());
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CONTROL);
            let step = self.arp.step(len, sr);
            if step.off.is_some() {
                self.voice_off();
            }
            if let Some((pitch, velocity)) = step.on {
                self.voice_on(pitch, velocity, false);
            }
            let bend = self.wheels.tick();
            let (lfo, cycle) = self.lfo();
            self.lfo_value = lfo;
            if self.trigger == 2 && cycle && self.gate {
                // LFO trigger: each LFO cycle restarts the envelope while a key is held.
                self.env.gate_on();
            }
            let pitch = self.glide.next() + bend;
            let active = if self.vca_gate {
                self.gate || self.gate_amp > 1e-5
            } else {
                self.env.is_active()
            };
            if !active {
                self.gate_amp = 0.0;
                start += len;
                continue;
            }
            let semis = pitch + self.range + lfo * self.lfo_pitch * 2.0;
            self.vco.set_freq(midi_to_hz(semis), sr);
            let pwm = match self.pwm_src {
                1 => 0.5 + 0.5 * lfo,
                2 => self.env_value,
                _ => 1.0,
            };
            self.vco.pw = (0.5 - 0.45 * self.pw * pwm).clamp(0.05, 0.95);
            let oct = self.env_amt * self.env_value * ENV_OCT
                + self.lfo_filter * lfo * 3.0
                + self.kbd * (pitch - 60.0) / 12.0
                - self.vel_filter * VEL_FILTER_OCT * (1.0 - self.velocity);
            // At the oversampled rate, with the cutoff capped as at the base rate.
            self.filter.set(
                (self.cutoff * oct.clamp(-12.0, 12.0).exp2()).min(sr * 0.45),
                self.resonance * 0.98,
                2.0 * sr,
            );
            let vel = 1.0 - self.vel_sens * (1.0 - self.velocity);
            let gain = OUT * self.gain * vel;
            let [saw_l, pulse_l, sub_l, noise_l] = self.levels;
            for i in start..start + len {
                let o = self.vco.next();
                let sub = self.sub_blep.push(self.sub_level());
                if let Some(past) = o.wrapped {
                    // The flip-flops toggle on the VCO's wrap: a band-limited edge, in time with
                    // the (equally late) VCO outputs.
                    let before = self.sub_level();
                    self.divider = self.divider.wrapping_add(1);
                    self.sub_blep.step(past, self.sub_level() - before);
                }
                let noise = self.noise();
                let x = (o.saw * saw_l + o.pulse * pulse_l + sub * sub_l + noise * noise_l) * MIX;
                let filter = &mut self.filter;
                let y = self.os.process(x, |x| filter.process(x));
                self.env_value = self.env.next();
                let target = if self.gate { 1.0 } else { 0.0 };
                self.gate_amp += (target - self.gate_amp) * 0.01;
                let amp = if self.vca_gate {
                    self.gate_amp
                } else {
                    self.env_value
                };
                // The gain from `latency` samples ago, in time with `y`.
                let latency = (BLEP_LATENCY + self.os.latency()).min(VCA_DELAY_MAX);
                self.vca_delay[self.vca_pos] = amp;
                self.vca_pos = (self.vca_pos + 1) % latency;
                let amp = self.vca_delay[self.vca_pos];
                let s = self.dc.process(y * amp * gain);
                left[i] += s;
                right[i] += s;
            }
            start += len;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "101 Bass",
        tags: &["bass", "classic", "punchy", "mono"],
        params: &[
            ("range", 0.0),
            ("saw", 0.6),
            ("pulse", 0.0),
            ("sub", 0.9),
            ("cutoff", 350.0),
            ("resonance", 0.3),
            ("env_amt", 0.5),
            ("decay", 0.25),
            ("sustain", 0.3),
            ("release", 0.06),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "Sub Wobble",
        tags: &["bass", "sub", "wobble", "movement"],
        params: &[
            ("range", 0.0),
            ("saw", 0.3),
            ("sub", 1.0),
            ("sub_mode", 1.0),
            ("cutoff", 300.0),
            ("resonance", 0.5),
            ("env_amt", 0.2),
            ("lfo_filter", 0.5),
            ("lfo_rate", 3.0),
            ("sustain", 0.9),
        ],
    },
    Preset {
        name: "Arp Blips",
        tags: &["arp", "sequence", "pluck", "bright"],
        params: &[
            ("arp", 1.0),
            ("arp_range", 2.0),
            ("arp_gate", 0.4),
            ("saw", 0.0),
            ("pulse", 1.0),
            ("pw", 0.4),
            ("cutoff", 900.0),
            ("resonance", 0.45),
            ("env_amt", 0.5),
            ("decay", 0.15),
            ("sustain", 0.0),
            ("release", 0.08),
        ],
    },
    Preset {
        name: "PWM Lead",
        tags: &["lead", "pwm", "vintage", "solo"],
        params: &[
            ("saw", 0.0),
            ("pulse", 1.0),
            ("pw", 0.8),
            ("pwm_src", 1.0),
            ("lfo_rate", 2.0),
            ("cutoff", 2_000.0),
            ("resonance", 0.25),
            ("env_amt", 0.2),
            ("sustain", 0.9),
            ("portamento", 2.0),
            ("glide", 0.08),
        ],
    },
    Preset {
        name: "Env PWM Pluck",
        tags: &["pluck", "pwm", "percussive", "funky"],
        params: &[
            ("saw", 0.0),
            ("pulse", 1.0),
            ("pw", 0.9),
            ("pwm_src", 2.0),
            ("cutoff", 700.0),
            ("resonance", 0.35),
            ("env_amt", 0.55),
            ("decay", 0.3),
            ("sustain", 0.0),
            ("release", 0.1),
        ],
    },
    Preset {
        name: "Squelch Mono",
        tags: &["acid", "squelch", "resonant", "bass"],
        params: &[
            ("range", 0.0),
            ("saw", 1.0),
            ("cutoff", 250.0),
            ("resonance", 0.8),
            ("env_amt", 0.7),
            ("decay", 0.2),
            ("sustain", 0.0),
            ("release", 0.05),
            ("portamento", 2.0),
            ("glide", 0.05),
            ("gain", 4.0),
        ],
    },
    Preset {
        name: "LFO Trigger Pulse",
        tags: &["sequence", "rhythmic", "gated", "trance"],
        params: &[
            ("trigger", 2.0),
            ("lfo_rate", 8.0),
            ("saw", 0.8),
            ("sub", 0.5),
            ("cutoff", 600.0),
            ("resonance", 0.4),
            ("env_amt", 0.6),
            ("decay", 0.08),
            ("sustain", 0.0),
            ("release", 0.1),
            ("gain", 4.0),
        ],
    },
    Preset {
        name: "Noise Hat",
        tags: &["drum", "noise", "hat", "percussive"],
        params: &[
            ("saw", 0.0),
            ("noise", 1.0),
            ("cutoff", 9_000.0),
            ("resonance", 0.2),
            ("kbd", 0.0),
            ("env_amt", 0.1),
            ("attack", 0.001),
            ("decay", 0.06),
            ("sustain", 0.0),
            ("release", 0.05),
            ("gain", 8.0),
        ],
    },
    Preset {
        name: "Gated Organ",
        tags: &["keys", "organ", "gated", "square"],
        params: &[
            ("vca", 1.0),
            ("saw", 0.0),
            ("pulse", 0.8),
            ("sub", 0.6),
            ("cutoff", 3_000.0),
            ("env_amt", 0.0),
            ("resonance", 0.0),
        ],
    },
    Preset {
        name: "Siren Sweep",
        tags: &["fx", "siren", "lfo", "sweep"],
        params: &[
            ("lfo_pitch", 1.0),
            ("lfo_rate", 1.0),
            ("lfo_wave", 0.0),
            ("range", 2.0),
            ("cutoff", 4_000.0),
            ("env_amt", 0.0),
            ("sustain", 1.0),
            ("release", 0.3),
        ],
    },
    Preset {
        name: "Random Bleeps",
        tags: &["fx", "random", "sample-hold", "sci-fi"],
        params: &[
            ("lfo_wave", 2.0),
            ("lfo_rate", 9.0),
            ("lfo_filter", 0.6),
            ("trigger", 2.0),
            ("saw", 0.0),
            ("pulse", 1.0),
            ("cutoff", 1_200.0),
            ("resonance", 0.6),
            ("decay", 0.1),
            ("sustain", 0.0),
            ("release", 0.1),
        ],
    },
    Preset {
        name: "Fat Glide Lead",
        tags: &["lead", "fat", "portamento", "sub"],
        params: &[
            ("saw", 1.0),
            ("sub", 0.7),
            ("cutoff", 1_500.0),
            ("resonance", 0.3),
            ("env_amt", 0.3),
            ("sustain", 0.8),
            ("portamento", 1.0),
            ("glide", 0.12),
            ("wheel_vib", 0.4),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn render(s: &mut Sh101, n: usize) -> Vec<f32> {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        l
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Sh101::new(48_000.0);
        s.note_on(48, 1.0);
        let l = render(&mut s, 9_600);
        assert!(l.iter().all(|x| x.is_finite()));
        let p = peak(&l);
        assert!(p > 0.05 && p < 0.9, "peak {p}");
        s.note_off(48);
        render(&mut s, 24_000);
        assert!(peak(&render(&mut s, 4_800)) < 1e-3);
    }

    #[test]
    fn the_sub_oscillator_plays_an_octave_down() {
        let mut s = Sh101::new(48_000.0);
        s.set_param("saw", 0.0);
        s.set_param("sub", 1.0);
        s.set_param("cutoff", 12_000.0);
        s.set_param("env_amt", 0.0);
        s.set_param("sustain", 1.0);
        s.note_on(57, 1.0);
        render(&mut s, 4_800);
        let hz = crate::wheels::test_util::pitch(&render(&mut s, 9_600), 48_000.0);
        assert!((hz - 110.0).abs() < 3.0, "sub at {hz} Hz");
    }

    #[test]
    fn auto_portamento_glides_only_on_legato() {
        let mut s = Sh101::new(48_000.0);
        s.set_param("portamento", 2.0);
        s.set_param("glide", 0.2);
        s.note_on(48, 1.0);
        render(&mut s, 960);
        s.note_on(60, 1.0);
        render(&mut s, 960);
        let v = s.glide.value();
        assert!(v > 48.0 && v < 60.0, "legato glides: {v}");
        s.note_off(60);
        s.note_off(48);
        render(&mut s, 24_000);
        s.note_on(36, 1.0);
        assert_eq!(s.glide.value(), 36.0, "a detached note jumps");
    }

    #[test]
    fn lfo_trigger_restarts_the_envelope() {
        let mut s = Sh101::new(48_000.0);
        s.set_param("trigger", 2.0);
        s.set_param("lfo_rate", 20.0);
        s.set_param("decay", 0.02);
        s.set_param("sustain", 0.0);
        s.set_param("env_amt", 0.0);
        s.set_param("cutoff", 5_000.0);
        s.note_on(48, 1.0);
        render(&mut s, 2_400);
        // Well past one decay (~0.001): only an LFO retrigger can bring it back. Where a
        // retrigger's peak lands in the oscillator's cycle varies, so the bar is well below it.
        let l = render(&mut s, 9_600);
        let late: Vec<f32> = l.chunks(480).map(peak).collect();
        assert!(late.iter().filter(|&&p| p > 0.02).count() >= 3, "{late:?}");
    }

    #[test]
    fn gate_vca_holds_full_level_and_does_not_click() {
        let mut s = Sh101::new(48_000.0);
        s.set_param("vca", 1.0);
        s.set_param("sustain", 0.0);
        s.note_on(48, 1.0);
        render(&mut s, 24_000);
        assert!(
            peak(&render(&mut s, 4_800)) > 0.05,
            "gate holds after the env decays"
        );
        s.note_off(48);
        let l = render(&mut s, 2_400);
        let jump = l.windows(2).fold(0f32, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(jump < 0.2, "release jump {jump}");
        assert!(peak(&l[1_200..]) < 1e-3);
    }

    #[test]
    fn the_arpeggiator_plays_held_keys_and_stops() {
        let mut s = Sh101::new(48_000.0);
        s.set_param("arp", 1.0);
        s.set_tempo(120.0);
        s.note_on(48, 1.0);
        s.note_on(55, 1.0);
        assert!(peak(&render(&mut s, 12_000)) > 0.05);
        s.note_off(48);
        s.note_off(55);
        render(&mut s, 24_000);
        assert!(peak(&render(&mut s, 4_800)) < 1e-3);
    }

    #[test]
    fn renders_are_reproducible_and_identical_across_block_sizes() {
        let play = |block: usize| {
            let mut s = Sh101::new(48_000.0);
            s.set_param("noise", 0.3);
            s.set_param("lfo_wave", 2.0);
            s.set_param("lfo_filter", 0.5);
            s.note_on(48, 1.0);
            let mut out = Vec::new();
            let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
            for _ in 0..(24_000 / block) {
                l.fill(0.0);
                r.fill(0.0);
                s.render(&mut l, &mut r);
                out.extend_from_slice(&l);
            }
            out
        };
        let a = play(480);
        assert_eq!(a, play(480));
        assert_eq!(a, play(48));
    }

    #[test]
    fn full_resonance_stays_finite() {
        let mut s = Sh101::new(48_000.0);
        for (id, v) in [
            ("resonance", 1.0),
            ("env_amt", 1.0),
            ("noise", 1.0),
            ("sub", 1.0),
        ] {
            s.set_param(id, v);
        }
        for p in [24, 48, 72, 96] {
            s.note_on(p, 1.0);
            let l = render(&mut s, 12_000);
            assert!(l.iter().all(|x| x.is_finite()));
            assert!(peak(&l) < 1.5);
            s.note_off(p);
        }
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = Sh101::new(48_000.0);
        s.set_param("sustain", 1.0);
        s.set_param("cutoff", 4_000.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.9);
    }

    #[test]
    fn presets_are_valid_tagged_and_in_range() {
        assert!((10..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}", preset.name);
            let mut s = Sh101::new(48_000.0);
            s.set_tempo(120.0);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            for pitch in [36, 48, 60, 72] {
                s.note_on(pitch, 1.0);
                let l = render(&mut s, 12_000);
                assert!(l.iter().all(|x| x.is_finite()), "{}", preset.name);
                let p = peak(&l);
                assert!(p > 0.02 && p < 1.0, "{} at {pitch}: peak {p}", preset.name);
                s.note_off(pitch);
            }
        }
    }
}
