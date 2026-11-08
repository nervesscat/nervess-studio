//! Oberheim SEM-style monosynth: the Synthesizer Expander Module that became each voice of the
//! Four- and Eight-Voice. Two VCOs (saw and pulse each, VCO-2 detune / interval, VCO-1 synced
//! to VCO-2, VCO-1 FM from VCO-2), a 12 dB state-variable filter whose Mode knob sweeps
//! continuously from low-pass through notch to high-pass (with a separate band-pass switch),
//! two ADS envelopes (release equals decay when Sustain is set, as on the SEM), an LFO, glide
//! and a last-note stack.

use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, Glide, Svf, Vco};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.sem",
    name: "SEM",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "Oberheim SEM-style mono: two VCOs with sync and FM, a 12 dB state-variable \
                  filter that morphs low-pass to notch to high-pass, plus band-pass, two ADS \
                  envelopes, LFO, glide. Round basses, vocal sweeps, brassy leads.",
    params: &[
        ParamInfo::new("v1_saw", "Saw", 0.0, 1.0, 1.0, Unit::Toggle).group("VCO-1"),
        ParamInfo::new("v1_pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO-1"),
        ParamInfo::new("v1_pw", "Pulse Width", 0.0, 1.0, 0.5, Unit::Normal).group("VCO-1"),
        ParamInfo::new("v1_level", "Level", 0.0, 1.0, 1.0, Unit::Normal).group("VCO-1"),
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO-1"),
        ParamInfo::new("fm", "FM from VCO-2", 0.0, 1.0, 0.0, Unit::Normal).group("VCO-1"),
        ParamInfo::new("v2_interval", "Interval", -24.0, 24.0, 0.0, Unit::Semitones).group("VCO-2"),
        ParamInfo::new("v2_detune", "Detune", -50.0, 50.0, 8.0, Unit::Cents).group("VCO-2"),
        ParamInfo::new("v2_saw", "Saw", 0.0, 1.0, 1.0, Unit::Toggle).group("VCO-2"),
        ParamInfo::new("v2_pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO-2"),
        ParamInfo::new("v2_pw", "Pulse Width", 0.0, 1.0, 0.5, Unit::Normal).group("VCO-2"),
        ParamInfo::new("v2_level", "Level", 0.0, 1.0, 0.8, Unit::Normal).group("VCO-2"),
        ParamInfo::new("cutoff", "Frequency", 30.0, 18_000.0, 1_200.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.3, Unit::Normal).group("Filter"),
        ParamInfo::new("mode", "Mode (LP-N-HP)", 0.0, 1.0, 0.0, Unit::Normal).group("Filter"),
        ParamInfo::new("bandpass", "Band Pass", 0.0, 1.0, 0.0, Unit::Toggle).group("Filter"),
        ParamInfo::new("env_amt", "Env 1 Mod", -1.0, 1.0, 0.5, Unit::Normal).group("Filter"),
        ParamInfo::new("lfo_filter", "LFO Mod", 0.0, 1.0, 0.0, Unit::Normal).group("Filter"),
        ParamInfo::new("kbd", "Key Track", 0.0, 1.0, 0.5, Unit::Normal).group("Filter"),
        ParamInfo::new("e1_attack", "Attack", 0.001, 10.0, 0.01, Unit::Seconds).group("Env 1"),
        ParamInfo::new("e1_decay", "Decay", 0.005, 10.0, 0.5, Unit::Seconds).group("Env 1"),
        ParamInfo::new("e1_sustain", "Sustain", 0.0, 1.0, 0.3, Unit::Normal).group("Env 1"),
        ParamInfo::new("e2_attack", "Attack", 0.001, 10.0, 0.004, Unit::Seconds).group("Env 2"),
        ParamInfo::new("e2_decay", "Decay", 0.005, 10.0, 0.3, Unit::Seconds).group("Env 2"),
        ParamInfo::new("e2_sustain", "Sustain", 0.0, 1.0, 0.9, Unit::Normal).group("Env 2"),
        ParamInfo::new("lfo_rate", "Rate", 0.05, 30.0, 5.0, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_pitch", "Pitch", 0.0, 1.0, 0.0, Unit::Normal).group("LFO"),
        ParamInfo::new("lfo_pw", "PW", 0.0, 1.0, 0.0, Unit::Normal).group("LFO"),
        ParamInfo::new("glide", "Glide", 0.0, 2.0, 0.0, Unit::Seconds).group("Performance"),
        ParamInfo::new("legato", "Legato", 0.0, 1.0, 0.0, Unit::Toggle).group("Performance"),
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

const CONTROL: usize = 8;
const STACK: usize = 16;
const MIX: f32 = 0.4;
const OUT: f32 = 0.5;
const ENV_OCT: f32 = 6.0;
const VEL_FILTER_OCT: f32 = 2.5;

#[inline]
fn soft(x: f32) -> f32 {
    x / (1.0 + x * x * 0.25).sqrt()
}

pub struct Sem {
    sr: f32,
    v1: Vco,
    v2: Vco,
    filter: Svf,
    env1: Adsr,
    env2: Adsr,
    glide: Glide,
    wheels: Wheels,
    velocity: f32,
    e1_value: f32,
    lfo_phase: f32,

    v1_waves: [bool; 2],
    v1_pw: f32,
    v2_waves: [bool; 2],
    v2_pw: f32,
    levels: [f32; 2],
    sync: bool,
    fm: f32,
    v2_offset: [f32; 2],
    cutoff: f32,
    resonance: f32,
    mode: f32,
    bandpass: bool,
    env_amt: f32,
    lfo_filter: f32,
    kbd: f32,
    e1: [f32; 3],
    e2: [f32; 3],
    lfo_inc: f32,
    lfo_pitch: f32,
    lfo_pw: f32,
    glide_time: f32,
    legato: bool,
    vel_sens: f32,
    vel_filter: f32,
    gain: f32,

    stack: [u8; STACK],
    held: usize,
}

impl Sem {
    pub fn new(sample_rate: f32) -> Self {
        let control_rate = sample_rate / CONTROL as f32;
        let mut s = Self {
            sr: sample_rate,
            v1: Vco::default(),
            v2: Vco::default(),
            filter: Svf::default(),
            env1: Adsr::default(),
            env2: Adsr::default(),
            glide: Glide::new(48.0),
            wheels: Wheels::new(control_rate),
            velocity: 1.0,
            e1_value: 0.0,
            lfo_phase: 0.0,
            v1_waves: [true, false],
            v1_pw: 0.5,
            v2_waves: [true, false],
            v2_pw: 0.5,
            levels: [1.0, 0.8],
            sync: false,
            fm: 0.0,
            v2_offset: [0.0, 0.08],
            cutoff: 1_200.0,
            resonance: 0.3,
            mode: 0.0,
            bandpass: false,
            env_amt: 0.5,
            lfo_filter: 0.0,
            kbd: 0.5,
            e1: [0.01, 0.5, 0.3],
            e2: [0.004, 0.3, 0.9],
            lfo_inc: 0.0,
            lfo_pitch: 0.0,
            lfo_pw: 0.0,
            glide_time: 0.0,
            legato: false,
            vel_sens: 0.0,
            vel_filter: 0.0,
            gain: 1.0,
            stack: [0; STACK],
            held: 0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    /// The SEM's ADS: the release time is the decay time.
    fn update_envs(&mut self) {
        let [a, d, s] = self.e1;
        self.env1.set(a, d, s, d, self.sr);
        let [a, d, s] = self.e2;
        self.env2.set(a, d, s, d, self.sr);
    }

    fn play(&mut self, pitch: u8, velocity: f32, retrigger: bool) {
        let sounding = self.env2.is_active();
        if sounding && self.glide_time > 0.0 {
            self.glide.set_target(pitch as f32);
        } else {
            self.glide.jump(pitch as f32);
        }
        if !sounding {
            self.filter.reset();
        }
        if retrigger || !sounding {
            self.velocity = velocity.clamp(0.0, 1.0);
            self.env1.gate_on();
            self.env2.gate_on();
        }
    }

    fn remove(&mut self, pitch: u8) {
        if let Some(i) = self.stack[..self.held].iter().position(|&p| p == pitch) {
            self.stack.copy_within(i + 1..self.held, i);
            self.held -= 1;
        }
    }
}

impl Instrument for Sem {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let on = value >= 0.5;
        let control_rate = self.sr / CONTROL as f32;
        match id {
            "v1_saw" => self.v1_waves[0] = on,
            "v1_pulse" => self.v1_waves[1] = on,
            "v1_pw" => self.v1_pw = value.clamp(0.0, 1.0),
            "v1_level" => self.levels[0] = value.clamp(0.0, 1.0),
            "sync" => self.sync = on,
            "fm" => self.fm = value.clamp(0.0, 1.0),
            "v2_interval" => self.v2_offset[0] = value.round().clamp(-24.0, 24.0),
            "v2_detune" => self.v2_offset[1] = value.clamp(-50.0, 50.0) * 0.01,
            "v2_saw" => self.v2_waves[0] = on,
            "v2_pulse" => self.v2_waves[1] = on,
            "v2_pw" => self.v2_pw = value.clamp(0.0, 1.0),
            "v2_level" => self.levels[1] = value.clamp(0.0, 1.0),
            "cutoff" => self.cutoff = value.clamp(30.0, 18_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "mode" => self.mode = value.clamp(0.0, 1.0),
            "bandpass" => self.bandpass = on,
            "env_amt" => self.env_amt = value.clamp(-1.0, 1.0),
            "lfo_filter" => self.lfo_filter = value.clamp(0.0, 1.0),
            "kbd" => self.kbd = value.clamp(0.0, 1.0),
            "e1_attack" => self.e1[0] = value,
            "e1_decay" => self.e1[1] = value,
            "e1_sustain" => self.e1[2] = value.clamp(0.0, 1.0),
            "e2_attack" => self.e2[0] = value,
            "e2_decay" => self.e2[1] = value,
            "e2_sustain" => self.e2[2] = value.clamp(0.0, 1.0),
            "lfo_rate" => self.lfo_inc = value.clamp(0.05, 30.0) / control_rate,
            "lfo_pitch" => self.lfo_pitch = value.clamp(0.0, 1.0),
            "lfo_pw" => self.lfo_pw = value.clamp(0.0, 1.0),
            "glide" => {
                self.glide_time = value.clamp(0.0, 2.0);
                self.glide.set_time(self.glide_time, control_rate);
            }
            "legato" => self.legato = on,
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "vel_filter" => self.vel_filter = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
            _ => {
                self.wheels.set_param(id, value);
                return;
            }
        }
        if id.starts_with("e1_") || id.starts_with("e2_") {
            self.update_envs();
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.remove(pitch);
        if self.held == STACK {
            self.stack.copy_within(1.., 0);
            self.held -= 1;
        }
        let legato = self.legato && self.held > 0;
        self.stack[self.held] = pitch;
        self.held += 1;
        self.play(pitch, velocity, !legato);
    }

    fn note_off(&mut self, pitch: u8) {
        let top = self.held > 0 && self.stack[self.held - 1] == pitch;
        self.remove(pitch);
        if !top {
            return;
        }
        if self.held > 0 {
            let note = self.stack[self.held - 1];
            let vel = self.velocity;
            self.play(note, vel, false);
        } else {
            self.env1.gate_off();
            self.env2.gate_off();
        }
    }

    fn all_notes_off(&mut self) {
        self.held = 0;
        self.env1.gate_off();
        self.env2.gate_off();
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
        let norm = |w: [bool; 2]| {
            if w[0] && w[1] {
                std::f32::consts::FRAC_1_SQRT_2
            } else {
                1.0
            }
        };
        let (n1, n2) = (norm(self.v1_waves), norm(self.v2_waves));
        // Mode: 0 low-pass, 0.5 notch (low + high), 1 high-pass, crossfaded.
        let lp_gain =
            (1.0 - 2.0 * self.mode).clamp(0.0, 1.0) + (1.0 - (2.0 * self.mode - 1.0).abs());
        let hp_gain =
            (2.0 * self.mode - 1.0).clamp(0.0, 1.0) + (1.0 - (2.0 * self.mode - 1.0).abs());
        let res = self.resonance * 0.94;
        let res_loss = 1.0 - 0.4 * self.resonance;
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CONTROL);
            let bend = self.wheels.tick();
            self.lfo_phase += self.lfo_inc;
            if self.lfo_phase >= 1.0 {
                self.lfo_phase -= 1.0;
            }
            let lfo = 1.0 - 4.0 * (self.lfo_phase - 0.5).abs();
            let pitch = self.glide.next() + bend + lfo * self.lfo_pitch * 2.0;
            if !self.env2.is_active() {
                start += len;
                continue;
            }
            let hz1 = midi_to_hz(pitch);
            self.v2.set_freq(
                midi_to_hz(pitch + self.v2_offset[0] + self.v2_offset[1]),
                sr,
            );
            let pwm = lfo * self.lfo_pw * 0.4;
            self.v1.pw = (0.05 + 0.9 * self.v1_pw + pwm).clamp(0.05, 0.95);
            self.v2.pw = (0.05 + 0.9 * self.v2_pw + pwm).clamp(0.05, 0.95);
            let oct = self.env_amt * self.e1_value * ENV_OCT
                + self.kbd * (pitch - 60.0) / 12.0
                + lfo * self.lfo_filter * 3.0
                - self.vel_filter * VEL_FILTER_OCT * (1.0 - self.velocity);
            self.filter
                .set(self.cutoff * oct.clamp(-12.0, 12.0).exp2(), res, sr);
            let vel = 1.0 - self.vel_sens * (1.0 - self.velocity);
            let gain = OUT * self.gain * vel * res_loss;
            for i in start..start + len {
                let b = self.v2.next();
                let w2 = (if self.v2_waves[0] { b.saw } else { 0.0 }
                    + if self.v2_waves[1] { b.pulse } else { 0.0 })
                    * n2;
                let hz = if self.fm > 0.0 {
                    hz1 * (w2 * self.fm * 2.0).exp2()
                } else {
                    hz1
                };
                self.v1.set_freq(hz, sr);
                if self.sync {
                    if let Some(f) = b.wrapped {
                        self.v1.sync(f);
                    }
                }
                let a = self.v1.next();
                let w1 = (if self.v1_waves[0] { a.saw } else { 0.0 }
                    + if self.v1_waves[1] { a.pulse } else { 0.0 })
                    * n1;
                let x = soft((w1 * self.levels[0] + w2 * self.levels[1]) * MIX);
                let y = self.filter.process(x);
                let f = if self.bandpass {
                    y.band * 1.4
                } else {
                    y.low * lp_gain.min(1.0) + y.high * hp_gain.min(1.0)
                };
                self.e1_value = self.env1.next();
                let s = f * self.env2.next() * gain;
                left[i] += s;
                right[i] += s;
            }
            start += len;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "SEM Bass",
        tags: &["bass", "round", "warm", "mono"],
        params: &[
            ("v2_interval", -12.0),
            ("cutoff", 350.0),
            ("resonance", 0.25),
            ("env_amt", 0.5),
            ("e1_decay", 0.35),
            ("e1_sustain", 0.1),
            ("e2_decay", 0.25),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "Notch Sweep",
        tags: &["lead", "notch", "vocal", "movement"],
        params: &[
            ("mode", 0.5),
            ("resonance", 0.6),
            ("cutoff", 800.0),
            ("lfo_filter", 0.4),
            ("lfo_rate", 0.5),
            ("env_amt", 0.1),
        ],
    },
    Preset {
        name: "Brassy Lead",
        tags: &["lead", "brass", "bright", "70s"],
        params: &[
            ("cutoff", 600.0),
            ("resonance", 0.2),
            ("env_amt", 0.6),
            ("e1_attack", 0.08),
            ("e1_decay", 0.8),
            ("e1_sustain", 0.5),
            ("e2_attack", 0.03),
            ("glide", 0.06),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "Band Pass Voice",
        tags: &["lead", "band", "vocal", "nasal"],
        params: &[
            ("bandpass", 1.0),
            ("cutoff", 1_000.0),
            ("resonance", 0.55),
            ("env_amt", 0.3),
            ("lfo_pitch", 0.03),
            ("lfo_rate", 5.5),
        ],
    },
    Preset {
        name: "High-Pass Pluck",
        tags: &["pluck", "thin", "percussive", "bright"],
        params: &[
            ("mode", 1.0),
            ("cutoff", 300.0),
            ("resonance", 0.4),
            ("env_amt", 0.6),
            ("e1_decay", 0.2),
            ("e1_sustain", 0.0),
            ("e2_decay", 0.4),
            ("e2_sustain", 0.0),
        ],
    },
    Preset {
        name: "Sync Scream",
        tags: &["lead", "sync", "aggressive", "sweep"],
        params: &[
            ("sync", 1.0),
            ("v2_interval", -12.0),
            ("v2_detune", 0.0),
            ("v2_level", 0.0),
            ("fm", 0.3),
            ("cutoff", 2_500.0),
            ("resonance", 0.3),
            ("env_amt", 0.3),
        ],
    },
    Preset {
        name: "FM Clang",
        tags: &["bell", "fm", "metallic", "percussive"],
        params: &[
            ("fm", 0.6),
            ("v2_interval", 7.0),
            ("v2_detune", 0.0),
            ("v2_level", 0.0),
            ("cutoff", 4_000.0),
            ("env_amt", 0.2),
            ("e2_decay", 1.5),
            ("e2_sustain", 0.0),
        ],
    },
    Preset {
        name: "Inverted Wah",
        tags: &["lead", "wah", "inverted", "funky"],
        params: &[
            ("env_amt", -0.6),
            ("cutoff", 4_000.0),
            ("resonance", 0.5),
            ("e1_attack", 0.15),
            ("e1_decay", 0.6),
            ("e1_sustain", 0.4),
            ("v1_pulse", 1.0),
            ("v1_saw", 0.0),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn render(s: &mut Sem, n: usize) -> Vec<f32> {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        l
    }

    fn brightness(x: &[f32]) -> f32 {
        let e: f32 = x.iter().map(|v| v * v).sum();
        let d: f32 = x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
        d / e.max(1e-12)
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Sem::new(48_000.0);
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
    fn the_mode_knob_sweeps_from_low_to_high_pass() {
        let tone = |mode: f32| {
            let mut s = Sem::new(48_000.0);
            s.set_param("mode", mode);
            s.set_param("env_amt", 0.0);
            s.set_param("cutoff", 800.0);
            s.note_on(48, 1.0);
            brightness(&render(&mut s, 9_600)[4_800..])
        };
        let (lp, notch, hp) = (tone(0.0), tone(0.5), tone(1.0));
        assert!(lp < notch && notch < hp, "{lp} {notch} {hp}");
    }

    #[test]
    fn sync_and_fm_change_the_tone() {
        let tone = |id: &str, v: f32| {
            let mut s = Sem::new(48_000.0);
            s.set_param("v2_interval", -7.0);
            s.set_param("v2_level", 0.0);
            s.set_param("cutoff", 8_000.0);
            s.set_param(id, v);
            s.note_on(48, 1.0);
            render(&mut s, 4_800)
        };
        let base = tone("gain", 0.0);
        for (id, v) in [("sync", 1.0), ("fm", 0.5), ("bandpass", 1.0)] {
            let diff: f32 = base
                .iter()
                .zip(&tone(id, v))
                .map(|(a, b)| (a - b).abs())
                .sum();
            assert!(diff > 10.0, "{id} made no difference ({diff})");
        }
    }

    #[test]
    fn full_resonance_stays_finite() {
        let mut s = Sem::new(48_000.0);
        for (id, v) in [
            ("resonance", 1.0),
            ("env_amt", 1.0),
            ("fm", 1.0),
            ("lfo_filter", 1.0),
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
        let mut s = Sem::new(48_000.0);
        s.set_param("v2_detune", 0.0);
        s.set_param("cutoff", 4_000.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.9);
    }

    #[test]
    fn presets_are_valid_tagged_and_in_range() {
        assert!((8..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}", preset.name);
            let mut s = Sem::new(48_000.0);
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
