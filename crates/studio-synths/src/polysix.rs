//! Polysix-style polysynth, after the Korg Polysix: six voices of one VCO each (saw, square,
//! pulse or PWM from its own PWM LFO) at 16' / 8' / 4', a sub-oscillator one or two octaves
//! down, noise, the SSM-style 24 dB resonant low-pass, one ADSR on the filter with the VCA on
//! that envelope or a plain gate, a delayed MG (LFO) into the VCO, VCF and VCA, and the
//! effects section: BBD Chorus, a swept Phase and the three-line Ensemble. Key assign plays
//! Poly, Unison (all six voices on one note) or Chord Memory: a chord captured from held keys,
//! then played by single keys transposed. The shared arpeggiator, velocity, glide and slop sit
//! on top.

use crate::arp::{self, Arp};
use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{
    Adsr, Allpass1, Bbd, Drift, Ensemble, Glide, Lfo, LfoShape, OnePole, OtaLowpass, Oversampler,
    Vco, BLEP_LATENCY,
};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.polysix",
    name: "Polysix",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "Polysix-style 6-voice poly: one VCO per voice (saw / square / pulse / PWM), \
                  sub-oscillator, 24 dB resonant filter, one ADSR, delayed MG, Chorus / Phase / \
                  Ensemble effects, Unison and Chord Memory key assign.",
    params: &[
        ParamInfo::choice("footage", "Octave", &["16'", "8'", "4'"], 1).group("VCO"),
        ParamInfo::choice("wave", "Waveform", &["Saw", "Square", "Pulse", "PWM"], 0).group("VCO"),
        ParamInfo::new("pw", "PW / PWM", 0.0, 1.0, 0.5, Unit::Normal).group("VCO"),
        ParamInfo::new("pwm_speed", "PWM Speed", 0.05, 10.0, 1.0, Unit::Hz).group("VCO"),
        ParamInfo::choice("sub", "Sub Osc", &["Off", "1 Oct", "2 Oct"], 0).group("VCO"),
        ParamInfo::new("sub_level", "Sub Level", 0.0, 1.0, 0.5, Unit::Normal).group("VCO"),
        ParamInfo::new("noise", "Noise", 0.0, 1.0, 0.0, Unit::Normal).group("VCO"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 2_500.0, Unit::Hz).group("VCF"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.1, Unit::Normal).group("VCF"),
        ParamInfo::new("eg_int", "EG Intensity", 0.0, 1.0, 0.3, Unit::Normal).group("VCF"),
        ParamInfo::new("kbd_track", "Kbd Track", 0.0, 1.0, 0.5, Unit::Normal).group("VCF"),
        ParamInfo::new("attack", "Attack", 0.001, 10.0, 0.005, Unit::Seconds).group("EG"),
        ParamInfo::new("decay", "Decay", 0.002, 10.0, 0.5, Unit::Seconds).group("EG"),
        ParamInfo::new("sustain", "Sustain", 0.0, 1.0, 0.7, Unit::Normal).group("EG"),
        ParamInfo::new("release", "Release", 0.002, 10.0, 0.3, Unit::Seconds).group("EG"),
        ParamInfo::choice("vca_mode", "VCA Mode", &["Envelope", "Gate"], 0).group("VCA"),
        ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 0.3, Unit::Normal).group("VCA"),
        ParamInfo::new("vel_filter", "Velocity > VCF", 0.0, 1.0, 0.0, Unit::Normal).group("VCA"),
        ParamInfo::new("mg_freq", "Frequency", 0.05, 20.0, 4.0, Unit::Hz).group("MG"),
        ParamInfo::new("mg_delay", "Delay", 0.0, 5.0, 0.0, Unit::Seconds).group("MG"),
        ParamInfo::new("mg_vco", "VCO", 0.0, 1.0, 0.0, Unit::Normal).group("MG"),
        ParamInfo::new("mg_vcf", "VCF", 0.0, 1.0, 0.0, Unit::Normal).group("MG"),
        ParamInfo::new("mg_vca", "VCA", 0.0, 1.0, 0.0, Unit::Normal).group("MG"),
        ParamInfo::choice("fx", "Effect", &["Off", "Chorus", "Phase", "Ensemble"], 1)
            .group("Effects"),
        ParamInfo::new("fx_speed", "Speed", 0.0, 1.0, 0.4, Unit::Normal).group("Effects"),
        ParamInfo::new("fx_intensity", "Intensity", 0.0, 1.0, 0.5, Unit::Normal).group("Effects"),
        ParamInfo::choice(
            "key_mode",
            "Key Assign",
            &["Poly", "Unison", "Chord Memory"],
            0,
        )
        .group("Key Assign"),
        ParamInfo::new("detune", "Unison Detune", 0.0, 50.0, 12.0, Unit::Cents).group("Key Assign"),
        ParamInfo::new("chord_learn", "Chord Learn", 0.0, 1.0, 0.0, Unit::Toggle)
            .group("Key Assign"),
        ParamInfo::new("glide", "Glide", 0.0, 2.0, 0.0, Unit::Seconds).group("Performance"),
        ParamInfo::new("slop", "Slop", 0.0, 1.0, 0.3, Unit::Normal).group("Performance"),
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

const VOICES: usize = 6;
/// Pitch, PWM, filter and MG modulation are updated every this many samples.
const CONTROL: usize = 16;
/// Scales the voice mix so one full note peaks around 0.2 (a six-note chord stays under 1).
const MIX: f32 = 0.2;
/// Room for the VCA delay ([`BLEP_LATENCY`] plus the 2x oversampler's latency).
const VCA_DELAY_MAX: usize = 32;
/// Keys the Unison and Chord Memory modes remember, for returning to an earlier held key.
const MAX_KEYS: usize = 16;
/// Notes a memorised chord can hold (one per voice).
const MAX_CHORD: usize = VOICES;
/// The chord Chord Memory plays until one is captured: a minor seventh.
const DEFAULT_CHORD: [u8; 4] = [0, 3, 7, 10];
/// Octaves the softest note closes the filter at full `vel_filter`.
const VEL_FILTER_OCT: f32 = 3.0;
/// Phase-shift stages per side of the Phase effect.
const PHASE_STAGES: usize = 6;

struct Voice {
    /// The key it plays for (note-off matching); it sounds at `key + offset`.
    key: u8,
    offset: f32,
    velocity: f32,
    age: u64,
    held: bool,
    /// Fixed detune in semitones and cutoff offset in octaves, drawn at note-on.
    drift: f32,
    cut_drift: f32,
    /// Slow random pitch wander.
    wander: Drift,
    /// Place in a unison stack, -1..1 (0 otherwise): sets the detune.
    uni_pos: f32,
    /// 1/sqrt(n) in an n-voice unison stack.
    uni_gain: f32,
    vco: Vco,
    sub: Vco,
    noise: u32,
    filter: OtaLowpass,
    /// Runs the filter at 2x: its input saturation would alias at the base rate.
    os: Oversampler,
    /// The VCA gain, delayed by the VCO's and the oversampler's latency so the envelope meets
    /// the note it shapes.
    vca_delay: [f32; VCA_DELAY_MAX],
    vca_pos: usize,
    env: Adsr,
    gate: Adsr,
    env_value: f32,
    glide: Glide,
}

impl Voice {
    fn new(seed: u32) -> Self {
        Self {
            key: 0,
            offset: 0.0,
            velocity: 0.0,
            age: 0,
            held: false,
            drift: 0.0,
            cut_drift: 0.0,
            wander: Drift::new(seed ^ 0x5bd1_e995),
            uni_pos: 0.0,
            uni_gain: 1.0,
            vco: Vco::default(),
            sub: Vco::default(),
            noise: seed,
            filter: OtaLowpass::default(),
            os: Oversampler::new(2),
            vca_delay: [0.0; VCA_DELAY_MAX],
            vca_pos: 0,
            env: Adsr::default(),
            gate: Adsr::default(),
            env_value: 0.0,
            glide: Glide::new(60.0),
        }
    }

    #[inline]
    fn white(&mut self) -> f32 {
        let mut x = self.noise;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.noise = x;
        (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }

    fn release(&mut self) {
        self.held = false;
        self.env.gate_off();
        self.gate.gate_off();
    }
}

/// The Polysix effects section: one mono input, stereo out.
struct Effects {
    mode: u8,
    speed: f32,
    intensity: f32,
    sr: f32,
    chorus_l: Bbd,
    chorus_r: Bbd,
    chorus_lfo: Lfo,
    phase_l: [Allpass1; PHASE_STAGES],
    phase_r: [Allpass1; PHASE_STAGES],
    phase_lfo: Lfo,
    phase_fb: [f32; 2],
    phase_counter: usize,
    ensemble: Ensemble,
}

impl Effects {
    fn new(sr: f32) -> Self {
        let mut e = Self {
            mode: 1,
            speed: 0.4,
            intensity: 0.5,
            sr,
            chorus_l: Bbd::new(14.0, sr),
            chorus_r: Bbd::new(14.0, sr),
            chorus_lfo: Lfo::new(LfoShape::Triangle),
            phase_l: Default::default(),
            phase_r: Default::default(),
            phase_lfo: Lfo::new(LfoShape::Triangle),
            phase_fb: [0.0; 2],
            phase_counter: 0,
            ensemble: Ensemble::new(sr),
        };
        e.update();
        e
    }

    fn update(&mut self) {
        let s = self.speed.clamp(0.0, 1.0);
        // Chorus 0.1..6 Hz, Phase 0.03..3 Hz (exponential knob).
        self.chorus_lfo.set_rate(0.1 * 60f32.powf(s), self.sr);
        self.phase_lfo.set_rate(0.03 * 100f32.powf(s), self.sr);
        self.ensemble.set(0.3 + 0.7 * self.intensity, s, 1.0);
    }

    fn clear(&mut self) {
        self.chorus_l.clear();
        self.chorus_r.clear();
        for ap in self.phase_l.iter_mut().chain(self.phase_r.iter_mut()) {
            ap.clear();
        }
        self.phase_fb = [0.0; 2];
        self.ensemble.clear();
    }

    #[inline]
    fn process(&mut self, x: f32) -> (f32, f32) {
        match self.mode {
            1 => {
                let ms = self.sr * 0.001;
                let m = self.chorus_lfo.next();
                let depth = (0.5 + 3.5 * self.intensity) * ms;
                let centre = 6.0 * ms;
                let l = self.chorus_l.process(x, centre + depth * m);
                let r = self.chorus_r.process(x, centre - depth * m);
                (0.7 * x + 0.7 * l, 0.7 * x + 0.7 * r)
            }
            2 => {
                self.phase_lfo.advance();
                if self.phase_counter == 0 {
                    // Sweep 250 Hz up by one to five octaves; the right side a quarter turn on.
                    let span = 1.0 + 4.0 * self.intensity;
                    for (side, offset) in [(0usize, 0.0f32), (1, 0.25)] {
                        let m = 0.5 + 0.5 * self.phase_lfo.value_at(offset);
                        let hz = 250.0 * (m * span).exp2();
                        let stages = if side == 0 {
                            &mut self.phase_l
                        } else {
                            &mut self.phase_r
                        };
                        for (i, ap) in stages.iter_mut().enumerate() {
                            ap.set(hz * (1.0 + 0.3 * i as f32), self.sr);
                        }
                    }
                }
                self.phase_counter = (self.phase_counter + 1) % CONTROL;
                let fb = 0.2 + 0.45 * self.intensity;
                let mut out = [0.0f32; 2];
                for (side, o) in out.iter_mut().enumerate() {
                    let stages = if side == 0 {
                        &mut self.phase_l
                    } else {
                        &mut self.phase_r
                    };
                    let mut y = x + fb * self.phase_fb[side];
                    for ap in stages.iter_mut() {
                        y = ap.process(y);
                    }
                    self.phase_fb[side] = y;
                    *o = 0.6 * (x + y);
                }
                (out[0], out[1])
            }
            3 => {
                let (l, r) = self.ensemble.process(x);
                (0.45 * x + 0.8 * l, 0.45 * x + 0.8 * r)
            }
            _ => (x, x),
        }
    }
}

pub struct Polysix {
    sr: f32,
    voices: Vec<Voice>,
    clock: u64,
    rng: u32,

    footage: f32,
    wave: u8,
    pw: f32,
    sub_mode: u8,
    sub_level: f32,
    noise: f32,
    cutoff: f32,
    resonance: f32,
    eg_int: f32,
    kbd_track: f32,
    adsr: [f32; 4],
    vca_gate: bool,
    vel_sens: f32,
    vel_filter: f32,
    mg_delay: f32,
    mg_vco: f32,
    mg_vcf: f32,
    mg_vca: f32,
    detune: f32,
    glide: f32,
    slop: f32,
    gain: f32,

    mg: Lfo,
    /// Seconds since the MG delay was retriggered.
    mg_time: f32,
    pwm_lfo: Lfo,
    /// The MG's VCA gain at the end of the last control period, ramped from per block.
    trem: f32,
    /// Removes the DC the sub-oscillator and pulse leave behind.
    dc: OnePole,
    fx: Effects,
    wheels: Wheels,
    arp: Arp,

    /// 0 Poly, 1 Unison, 2 Chord Memory.
    key_mode: u8,
    /// Keys held in Unison / Chord Memory, oldest first, with velocities: the top one sounds.
    keys: [(u8, f32); MAX_KEYS],
    nkeys: usize,
    /// Keys physically down (bit = pitch), for capturing a chord.
    down: u128,
    /// The memorised chord: semitones above its lowest note.
    chord: [u8; MAX_CHORD],
    chord_len: usize,
    chord_learn: bool,
    /// The chord changed since the project last set or read it.
    chord_dirty: bool,
    /// The last note played (a stack's root), where glide starts.
    last_pitch: Option<u8>,
}

impl Polysix {
    pub fn new(sample_rate: f32) -> Self {
        let control_rate = sample_rate / CONTROL as f32;
        let voices = (0..VOICES as u32)
            .map(|i| {
                let mut v = Voice::new(0x9E37_79B9 ^ (i + 1).wrapping_mul(0x85EB_CA6B));
                v.gate.set(0.002, 0.001, 1.0, 0.004, sample_rate);
                v.wander.set_rate(0.25 + 0.05 * i as f32, control_rate);
                v
            })
            .collect();
        let mut chord = [0u8; MAX_CHORD];
        chord[..DEFAULT_CHORD.len()].copy_from_slice(&DEFAULT_CHORD);
        let mut s = Self {
            sr: sample_rate,
            voices,
            clock: 0,
            rng: 0x2545_F491,
            footage: 0.0,
            wave: 0,
            pw: 0.5,
            sub_mode: 0,
            sub_level: 0.5,
            noise: 0.0,
            cutoff: 2_500.0,
            resonance: 0.1,
            eg_int: 0.3,
            kbd_track: 0.5,
            adsr: [0.005, 0.5, 0.7, 0.3],
            vca_gate: false,
            vel_sens: 0.3,
            vel_filter: 0.0,
            mg_delay: 0.0,
            mg_vco: 0.0,
            mg_vcf: 0.0,
            mg_vca: 0.0,
            detune: 12.0,
            glide: 0.0,
            slop: 0.3,
            gain: 1.0,
            mg: Lfo::new(LfoShape::Triangle),
            mg_time: 0.0,
            pwm_lfo: Lfo::new(LfoShape::Triangle),
            trem: 1.0,
            dc: OnePole::new(12.0, sample_rate),
            fx: Effects::new(sample_rate),
            wheels: Wheels::new(control_rate),
            arp: Arp::new(),
            key_mode: 0,
            keys: [(0, 0.0); MAX_KEYS],
            nkeys: 0,
            down: 0,
            chord,
            chord_len: DEFAULT_CHORD.len(),
            chord_learn: false,
            chord_dirty: false,
            last_pitch: None,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn update_envs(&mut self) {
        let [a, d, s, r] = self.adsr;
        for v in &mut self.voices {
            v.env.set(a, d, s, r, self.sr);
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

    fn voice_active(&self, v: &Voice) -> bool {
        if self.vca_gate {
            v.gate.is_active()
        } else {
            v.env.is_active()
        }
    }

    /// The MG's depth after its delay: silent for the first half, then a linear fade-in.
    fn mg_fade(&self) -> f32 {
        if self.mg_delay <= 0.0 {
            1.0
        } else {
            ((self.mg_time / self.mg_delay) * 2.0 - 1.0).clamp(0.0, 1.0)
        }
    }

    /// Captures the keys in `down` (two or more) as the memorised chord.
    fn capture_chord(&mut self, down: u128) {
        if down.count_ones() < 2 {
            return;
        }
        let low = down.trailing_zeros();
        let mut len = 0;
        let mut bits = down;
        while bits != 0 && len < MAX_CHORD {
            let p = bits.trailing_zeros();
            bits &= bits - 1;
            self.chord[len] = (p - low).min(127) as u8;
            len += 1;
        }
        self.chord_len = len;
        self.chord_dirty = true;
    }

    /// Starts voice `i` (or retunes it, when it is already sounding) at `key + offset`.
    fn start_voice(&mut self, i: usize, key: u8, offset: f32, velocity: f32, retrigger: bool) {
        let was_active = self.voice_active(&self.voices[i]);
        let drift = self.rand() * self.slop * 0.1;
        let cut_drift = self.rand() * self.slop * 0.15;
        let phase = self.rand() * 0.5 + 0.5;
        let from = self
            .last_pitch
            .filter(|_| self.glide > 0.0)
            .map(|p| p as f32 + offset);
        let target = key as f32 + offset;
        let v = &mut self.voices[i];
        v.key = key;
        v.offset = offset;
        match from {
            Some(from) => {
                if !was_active {
                    v.glide.jump(from);
                }
                v.glide.set_target(target);
            }
            None => v.glide.jump(target),
        }
        v.age = self.clock;
        if retrigger || !v.held {
            v.velocity = velocity.clamp(0.0, 1.0);
            if !was_active {
                v.drift = drift;
                v.cut_drift = cut_drift;
                // Stacked voices start at their own phase so they do not lock up.
                if v.uni_pos != 0.0 {
                    v.vco.set_phase(phase);
                }
            }
            v.env.gate_on();
            v.gate.gate_on();
        }
        v.held = true;
    }

    /// Poly: a key takes the voice already on it, else a free one, else the oldest.
    fn poly_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        let i = (0..VOICES)
            .find(|&i| {
                let v = &self.voices[i];
                v.key == pitch && v.offset == 0.0 && self.voice_active(v)
            })
            .or_else(|| (0..VOICES).find(|&i| !self.voice_active(&self.voices[i])))
            .or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age))
            .unwrap_or(0);
        let v = &mut self.voices[i];
        v.uni_pos = 0.0;
        v.uni_gain = 1.0;
        self.start_voice(i, pitch, 0.0, velocity, true);
        self.last_pitch = Some(pitch);
    }

    /// Unison and Chord Memory: every voice of the stack moves to `root` (all six voices in
    /// unison, one per chord note in Chord Memory); voices outside the stack are released.
    fn play_stack(&mut self, root: u8, velocity: f32, retrigger: bool) {
        self.clock += 1;
        let unison = self.key_mode == 1;
        let n = if unison { VOICES } else { self.chord_len };
        for i in 0..VOICES {
            if i >= n {
                if self.voices[i].held {
                    self.voices[i].release();
                }
                continue;
            }
            let (offset, pos, g) = if unison {
                let pos = 2.0 * i as f32 / (n - 1) as f32 - 1.0;
                (0.0, pos, 1.0 / (n as f32).sqrt())
            } else {
                (self.chord[i] as f32, 0.0, 1.0)
            };
            let v = &mut self.voices[i];
            v.uni_pos = pos;
            v.uni_gain = g;
            self.start_voice(i, root, offset, velocity, retrigger);
        }
        self.last_pitch = Some(root);
    }

    /// A key (or an arpeggio step) goes down.
    fn key_on(&mut self, pitch: u8, velocity: f32) {
        if self.mg_delay > 0.0 && !self.voices.iter().any(|v| v.held) {
            self.mg_time = 0.0;
        }
        if self.key_mode == 0 {
            self.poly_on(pitch, velocity);
            return;
        }
        self.forget_key(pitch);
        if self.nkeys == MAX_KEYS {
            self.keys.copy_within(1.., 0);
            self.nkeys -= 1;
        }
        self.keys[self.nkeys] = (pitch, velocity);
        self.nkeys += 1;
        self.play_stack(pitch, velocity, true);
    }

    /// A key comes up: in Unison and Chord Memory the stack returns to the latest key held.
    fn key_off(&mut self, pitch: u8) {
        if self.key_mode == 0 {
            for v in self.voices.iter_mut().filter(|v| v.key == pitch && v.held) {
                v.release();
            }
            return;
        }
        let was_top = self.nkeys > 0 && self.keys[self.nkeys - 1].0 == pitch;
        self.forget_key(pitch);
        if !was_top {
            return;
        }
        match self.nkeys {
            0 => self.release_voices(),
            n => {
                let (p, vel) = self.keys[n - 1];
                self.play_stack(p, vel, false);
            }
        }
    }

    fn forget_key(&mut self, pitch: u8) {
        if let Some(i) = self.keys[..self.nkeys].iter().position(|k| k.0 == pitch) {
            self.keys.copy_within(i + 1..self.nkeys, i);
            self.nkeys -= 1;
        }
    }

    fn release_voices(&mut self) {
        for v in &mut self.voices {
            v.release();
        }
    }
}

impl Instrument for Polysix {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "footage" => self.footage = (value.round().clamp(0.0, 2.0) - 1.0) * 12.0,
            "wave" => self.wave = value.round().clamp(0.0, 3.0) as u8,
            "pw" => self.pw = value.clamp(0.0, 1.0),
            // The PWM LFO ticks once per control period.
            "pwm_speed" => self.pwm_lfo.set_rate(value * CONTROL as f32, self.sr),
            "sub" => self.sub_mode = value.round().clamp(0.0, 2.0) as u8,
            "sub_level" => self.sub_level = value,
            "noise" => self.noise = value,
            "cutoff" => self.cutoff = value,
            "resonance" => self.resonance = value,
            "eg_int" => self.eg_int = value,
            "kbd_track" => self.kbd_track = value,
            "attack" => self.adsr[0] = value,
            "decay" => self.adsr[1] = value,
            "sustain" => self.adsr[2] = value,
            "release" => self.adsr[3] = value,
            "vca_mode" => self.vca_gate = value >= 0.5,
            "vel_sens" => self.vel_sens = value,
            "vel_filter" => self.vel_filter = value,
            "mg_freq" => self.mg.set_rate(value * CONTROL as f32, self.sr),
            "mg_delay" => self.mg_delay = value.max(0.0),
            "mg_vco" => self.mg_vco = value,
            "mg_vcf" => self.mg_vcf = value,
            "mg_vca" => self.mg_vca = value,
            "fx" => {
                let mode = value.round().clamp(0.0, 3.0) as u8;
                if mode != self.fx.mode {
                    self.fx.mode = mode;
                    self.fx.clear();
                }
            }
            "fx_speed" => {
                self.fx.speed = value.clamp(0.0, 1.0);
                self.fx.update();
            }
            "fx_intensity" => {
                self.fx.intensity = value.clamp(0.0, 1.0);
                self.fx.update();
            }
            "key_mode" => {
                let mode = value.round().clamp(0.0, 2.0) as u8;
                if mode != self.key_mode {
                    // Like the Polysix's button: a chord held while switching to Chord Memory
                    // is the one it memorises.
                    if mode == 2 {
                        self.capture_chord(self.down);
                    }
                    self.key_mode = mode;
                    self.nkeys = 0;
                    self.release_voices();
                }
            }
            "detune" => self.detune = value,
            "chord_learn" => self.chord_learn = value >= 0.5,
            "glide" => {
                self.glide = value.max(0.0);
                let rate = self.sr / CONTROL as f32;
                for v in &mut self.voices {
                    v.glide.set_time(self.glide, rate);
                }
            }
            "slop" => self.slop = value,
            "gain" => self.gain = db_to_gain(value),
            _ => {
                if !self.wheels.set_param(id, value) {
                    let was = self.arp.enabled();
                    if self.arp.set_param(id, value) && !was && self.arp.enabled() {
                        // Notes played straight on the voices give way to the arpeggio.
                        self.nkeys = 0;
                        self.release_voices();
                    }
                }
                return;
            }
        }
        if matches!(id, "attack" | "decay" | "sustain" | "release") {
            self.update_envs();
        }
    }

    /// `chord`: the memorised chord as semitones above its lowest note, e.g. `"0 3 7 10"`.
    fn set_data(&mut self, key: &str, value: &str) {
        if key != "chord" {
            return;
        }
        let mut chord = [0u8; MAX_CHORD];
        let mut len = 0;
        for n in value
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter_map(|t| t.parse::<u8>().ok())
        {
            if len < MAX_CHORD {
                chord[len] = n.min(48);
                len += 1;
            }
        }
        if len == 0 {
            chord[..DEFAULT_CHORD.len()].copy_from_slice(&DEFAULT_CHORD);
            len = DEFAULT_CHORD.len();
        }
        self.chord = chord;
        self.chord_len = len;
        self.chord_dirty = false;
    }

    fn take_data(&mut self) -> Vec<(String, String)> {
        if !self.chord_dirty {
            return Vec::new();
        }
        self.chord_dirty = false;
        let notes: Vec<String> = self.chord[..self.chord_len]
            .iter()
            .map(|n| n.to_string())
            .collect();
        vec![("chord".to_string(), notes.join(" "))]
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let pitch = pitch.min(127);
        self.down |= 1u128 << pitch;
        if self.chord_learn {
            self.capture_chord(self.down);
        }
        self.arp.key_on(pitch, velocity);
        if !self.arp.enabled() {
            self.key_on(pitch, velocity);
        }
    }

    fn note_off(&mut self, pitch: u8) {
        let pitch = pitch.min(127);
        self.down &= !(1u128 << pitch);
        self.arp.key_off(pitch);
        if !self.arp.enabled() {
            self.key_off(pitch);
        }
    }

    fn all_notes_off(&mut self) {
        self.arp.clear();
        self.nkeys = 0;
        self.down = 0;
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
            let len = (n - start).min(CONTROL);
            let step = self.arp.step(len, self.sr);
            if let Some(pitch) = step.off {
                self.key_off(pitch);
            }
            if let Some((pitch, velocity)) = step.on {
                self.key_on(pitch, velocity);
            }
            let mg = self.mg.next() * self.mg_fade();
            let pwm = self.pwm_lfo.next();
            let wheel_semis = self.wheels.tick();
            // The mod wheel also opens the filter, up to half an octave.
            let wheel_open = self.wheels.wheel() * 0.5;
            self.mg_time += len as f32 / self.sr;

            let pw = match self.wave {
                0 | 1 => 0.5,
                2 => 0.5 - 0.45 * self.pw,
                _ => 0.5 - 0.45 * self.pw * (0.5 + 0.5 * pwm),
            };
            let use_saw = self.wave == 0;
            let sub_div = match self.sub_mode {
                1 => 0.5,
                2 => 0.25,
                _ => 0.0,
            };
            let sub_level = if sub_div > 0.0 { self.sub_level } else { 0.0 };
            let vca_gate = self.vca_gate;
            let mg_semis = mg * self.mg_vco * self.mg_vco * 2.0;

            let mut buf = [0.0f32; CONTROL];
            for v in self.voices.iter_mut() {
                let active = if vca_gate {
                    v.gate.is_active()
                } else {
                    v.env.is_active()
                };
                if !active {
                    continue;
                }
                let pitch = v.glide.next();
                let wander = v.wander.next() * self.slop * 0.06;
                let unison_semis = v.uni_pos * self.detune * 0.01;
                let hz = midi_to_hz(
                    pitch + self.footage + v.drift + wander + unison_semis + mg_semis + wheel_semis,
                );
                v.vco.set_freq(hz, self.sr);
                v.vco.pw = pw;
                if sub_div > 0.0 {
                    v.sub.set_freq(hz * sub_div, self.sr);
                }
                let octaves = self.eg_int * v.env_value * 7.0
                    + self.kbd_track * (pitch - 60.0) / 12.0
                    + self.mg_vcf * mg * 2.5
                    + self.vel_filter * (v.velocity - 1.0) * VEL_FILTER_OCT
                    + v.cut_drift
                    + wheel_open;
                // At the oversampled rate, with the cutoff capped as at the base rate.
                let fc = (self.cutoff * octaves.exp2()).min(self.sr * 0.45);
                v.filter.set(fc, self.resonance, 2.0 * self.sr);
                let amp = (1.0 - self.vel_sens * (1.0 - v.velocity)) * MIX * v.uni_gain;
                let latency = (BLEP_LATENCY + v.os.latency()).min(VCA_DELAY_MAX);

                let mut e = v.env_value;
                for out in buf.iter_mut().take(len) {
                    e = v.env.next();
                    let g = if vca_gate { v.gate.next() } else { e };
                    let o = v.vco.next();
                    let mut x = if use_saw { o.saw } else { o.pulse };
                    if sub_level > 0.0 {
                        x += v.sub.next().pulse * sub_level;
                    }
                    if self.noise > 0.0 {
                        x += v.white() * self.noise;
                    }
                    let filter = &mut v.filter;
                    let y = v.os.process(x, |x| filter.process(x));
                    // The gain from `latency` samples ago, in time with `y`.
                    v.vca_delay[v.vca_pos] = g;
                    v.vca_pos = (v.vca_pos + 1) % latency;
                    *out += y * v.vca_delay[v.vca_pos] * amp;
                }
                v.env_value = e;
            }

            // The MG on the VCA: a tremolo down to silence at full depth, ramped per block.
            let trem = 1.0 - self.mg_vca * 0.5 * (1.0 + mg);
            let (from, dt) = (self.trem, (trem - self.trem) / len as f32);
            self.trem = trem;
            for (i, &x) in buf.iter().take(len).enumerate() {
                let x = self.dc.highpass(x) * (from + dt * (i + 1) as f32);
                let (l, r) = self.fx.process(x);
                left[start + i] += l * self.gain;
                right[start + i] += r * self.gain;
            }
            start += len;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Polysix Strings",
        tags: &["strings", "pad", "80s", "warm", "ensemble"],
        params: &[
            ("wave", 0.0),
            ("cutoff", 3_200.0),
            ("eg_int", 0.1),
            ("attack", 0.5),
            ("decay", 2.0),
            ("sustain", 0.9),
            ("release", 0.9),
            ("fx", 3.0),
            ("fx_speed", 0.4),
            ("fx_intensity", 0.7),
        ],
    },
    Preset {
        name: "PWM Pad",
        tags: &["pad", "pwm", "80s", "lush", "wide"],
        params: &[
            ("wave", 3.0),
            ("pw", 0.8),
            ("pwm_speed", 0.7),
            ("cutoff", 1_800.0),
            ("resonance", 0.15),
            ("eg_int", 0.2),
            ("attack", 0.7),
            ("decay", 2.5),
            ("sustain", 0.85),
            ("release", 1.0),
            ("fx", 1.0),
            ("fx_speed", 0.3),
            ("fx_intensity", 0.6),
        ],
    },
    Preset {
        name: "Brass Six",
        tags: &["brass", "80s", "bright", "poly"],
        params: &[
            ("wave", 0.0),
            ("cutoff", 600.0),
            ("resonance", 0.15),
            ("eg_int", 0.55),
            ("attack", 0.07),
            ("decay", 0.6),
            ("sustain", 0.6),
            ("release", 0.3),
            ("vel_filter", 0.4),
            ("fx", 1.0),
            ("fx_intensity", 0.3),
        ],
    },
    Preset {
        name: "Chord Memory Stab",
        tags: &["stab", "chord", "house", "chord-memory", "90s"],
        params: &[
            ("key_mode", 2.0),
            ("wave", 0.0),
            ("cutoff", 1_200.0),
            ("resonance", 0.35),
            ("eg_int", 0.45),
            ("attack", 0.001),
            ("decay", 0.3),
            ("sustain", 0.0),
            ("release", 0.25),
            ("vel_filter", 0.5),
            ("fx", 1.0),
            ("fx_intensity", 0.4),
        ],
    },
    Preset {
        name: "Unison Bass",
        tags: &["bass", "unison", "fat", "80s"],
        params: &[
            ("key_mode", 1.0),
            ("footage", 0.0),
            ("wave", 0.0),
            ("sub", 1.0),
            ("sub_level", 0.6),
            ("detune", 10.0),
            ("cutoff", 350.0),
            ("resonance", 0.3),
            ("eg_int", 0.5),
            ("kbd_track", 0.3),
            ("attack", 0.001),
            ("decay", 0.35),
            ("sustain", 0.25),
            ("release", 0.12),
            ("vel_sens", 0.5),
            ("fx", 0.0),
        ],
    },
    Preset {
        name: "Square Bass",
        tags: &["bass", "classic", "warm", "sub"],
        params: &[
            ("footage", 0.0),
            ("wave", 1.0),
            ("sub", 2.0),
            ("sub_level", 0.5),
            ("cutoff", 420.0),
            ("resonance", 0.2),
            ("eg_int", 0.4),
            ("attack", 0.001),
            ("decay", 0.4),
            ("sustain", 0.3),
            ("release", 0.1),
            ("vel_sens", 0.5),
            ("fx", 0.0),
            ("gain", -4.0),
        ],
    },
    Preset {
        name: "Arp Pluck",
        tags: &["arp", "pluck", "sequence", "80s"],
        params: &[
            ("arp", 1.0),
            ("arp_range", 1.0),
            ("arp_rate", 3.0),
            ("arp_gate", 0.4),
            ("wave", 2.0),
            ("pw", 0.4),
            ("cutoff", 900.0),
            ("resonance", 0.45),
            ("eg_int", 0.5),
            ("attack", 0.001),
            ("decay", 0.25),
            ("sustain", 0.0),
            ("release", 0.2),
            ("fx", 1.0),
        ],
    },
    Preset {
        name: "Electric Keys",
        tags: &["keys", "piano", "soft", "80s"],
        params: &[
            ("wave", 2.0),
            ("pw", 0.3),
            ("cutoff", 1_100.0),
            ("eg_int", 0.35),
            ("vel_sens", 0.6),
            ("vel_filter", 0.5),
            ("attack", 0.002),
            ("decay", 1.6),
            ("sustain", 0.2),
            ("release", 0.5),
            ("fx", 2.0),
            ("fx_speed", 0.35),
            ("fx_intensity", 0.4),
        ],
    },
    Preset {
        name: "Phase Clav",
        tags: &["keys", "clav", "funk", "phase"],
        params: &[
            ("wave", 2.0),
            ("pw", 0.8),
            ("footage", 2.0),
            ("cutoff", 1_500.0),
            ("resonance", 0.3),
            ("eg_int", 0.4),
            ("attack", 0.001),
            ("decay", 0.3),
            ("sustain", 0.1),
            ("release", 0.1),
            ("vel_sens", 0.5),
            ("fx", 2.0),
            ("fx_speed", 0.5),
            ("fx_intensity", 0.7),
            ("gain", -2.0),
        ],
    },
    Preset {
        name: "Gate Organ",
        tags: &["organ", "keys", "gate"],
        params: &[
            ("wave", 1.0),
            ("sub", 1.0),
            ("sub_level", 0.6),
            ("cutoff", 4_000.0),
            ("eg_int", 0.0),
            ("vca_mode", 1.0),
            ("vel_sens", 0.0),
            ("mg_vco", 0.15),
            ("mg_freq", 6.0),
            ("fx", 3.0),
            ("fx_speed", 0.7),
            ("gain", -2.0),
        ],
    },
    Preset {
        name: "Sweep Pad",
        tags: &["pad", "sweep", "dark", "phase"],
        params: &[
            ("wave", 3.0),
            ("pw", 0.6),
            ("pwm_speed", 0.3),
            ("cutoff", 450.0),
            ("resonance", 0.6),
            ("eg_int", 0.15),
            ("mg_vcf", 0.5),
            ("mg_freq", 0.15),
            ("attack", 1.2),
            ("decay", 3.0),
            ("sustain", 0.8),
            ("release", 1.0),
            ("fx", 2.0),
            ("fx_speed", 0.2),
            ("fx_intensity", 0.6),
        ],
    },
    Preset {
        name: "Vibrato Lead",
        tags: &["lead", "80s", "vibrato", "unison"],
        params: &[
            ("key_mode", 1.0),
            ("wave", 2.0),
            ("pw", 0.3),
            ("detune", 15.0),
            ("mg_vco", 0.3),
            ("mg_freq", 5.5),
            ("mg_delay", 0.8),
            ("cutoff", 2_000.0),
            ("resonance", 0.25),
            ("eg_int", 0.25),
            ("attack", 0.01),
            ("decay", 1.0),
            ("sustain", 0.75),
            ("release", 0.3),
            ("glide", 0.06),
            ("fx", 1.0),
            ("gain", -2.0),
        ],
    },
    Preset {
        name: "Tremolo Choir",
        tags: &["pad", "choir", "airy", "tremolo"],
        params: &[
            ("wave", 3.0),
            ("pw", 0.7),
            ("pwm_speed", 0.5),
            ("noise", 0.08),
            ("cutoff", 1_600.0),
            ("resonance", 0.3),
            ("eg_int", 0.0),
            ("mg_vca", 0.25),
            ("mg_freq", 4.5),
            ("attack", 0.8),
            ("decay", 2.0),
            ("sustain", 1.0),
            ("release", 1.0),
            ("fx", 3.0),
            ("fx_intensity", 0.8),
        ],
    },
    Preset {
        name: "Resonant Sweep Bass",
        tags: &["bass", "acid", "resonant", "bright"],
        params: &[
            ("footage", 0.0),
            ("wave", 0.0),
            ("cutoff", 260.0),
            ("resonance", 0.75),
            ("eg_int", 0.6),
            ("kbd_track", 0.2),
            ("attack", 0.001),
            ("decay", 0.22),
            ("sustain", 0.1),
            ("release", 0.08),
            ("vel_sens", 0.6),
            ("vel_filter", 0.4),
            ("fx", 0.0),
            ("gain", 1.5),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn render(s: &mut Polysix, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        s.render(&mut l, &mut r);
        (l, r)
    }

    fn sounding(s: &Polysix) -> usize {
        s.voices.iter().filter(|v| s.voice_active(v)).count()
    }

    fn held_pitches(s: &Polysix) -> Vec<f32> {
        let mut p: Vec<f32> = s
            .voices
            .iter()
            .filter(|v| v.held)
            .map(|v| v.key as f32 + v.offset)
            .collect();
        p.sort_by(|a, b| a.partial_cmp(b).unwrap());
        p
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Polysix::new(SR);
        s.note_on(60, 1.0);
        let (l, r) = render(&mut s, 9_600);
        let p = peak(&l).max(peak(&r));
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        assert!(p > 0.1 && p < 0.8, "peak {p}");
        s.note_off(60);
        render(&mut s, 48_000);
        let (l, r) = render(&mut s, 4_800);
        assert!(peak(&l) < 1e-3 && peak(&r) < 1e-3);
        assert_eq!(sounding(&s), 0);
    }

    #[test]
    fn renders_are_reproducible() {
        let play = || {
            let mut s = Polysix::new(SR);
            s.set_param("slop", 1.0);
            s.set_param("noise", 0.3);
            for p in [48, 60, 64] {
                s.note_on(p, 0.9);
            }
            render(&mut s, 12_000)
        };
        assert_eq!(play(), play());
    }

    #[test]
    fn each_effect_mode_changes_the_sound_and_stays_finite() {
        let play = |mode: f32| {
            let mut s = Polysix::new(SR);
            s.set_param("fx", mode);
            s.set_param("fx_intensity", 0.8);
            s.set_param("slop", 0.0);
            for p in [48, 55, 60] {
                s.note_on(p, 1.0);
            }
            render(&mut s, 24_000)
        };
        let (dry_l, dry_r) = play(0.0);
        assert_eq!(dry_l, dry_r, "Off is mono");
        for mode in [1.0, 2.0, 3.0] {
            let (l, r) = play(mode);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "mode {mode}");
            let p = peak(&l).max(peak(&r));
            assert!(p > 0.05 && p < 1.0, "mode {mode}: peak {p}");
            let diff = l
                .iter()
                .zip(&dry_l)
                .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(diff > 0.02, "mode {mode} sounds like Off: {diff}");
            let wide = l
                .iter()
                .zip(&r)
                .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(wide > 0.005, "mode {mode} is not stereo: {wide}");
        }
    }

    #[test]
    fn chord_memory_plays_the_captured_chord_transposed() {
        let mut s = Polysix::new(SR);
        s.set_param("release", 0.01);
        // Hold a chord, switch to Chord Memory: it is memorised.
        for p in [60, 64, 67, 71] {
            s.note_on(p, 1.0);
        }
        s.set_param("key_mode", 2.0);
        for p in [60, 64, 67, 71] {
            s.note_off(p);
        }
        assert_eq!(&s.chord[..s.chord_len], &[0, 4, 7, 11]);
        assert_eq!(
            s.take_data(),
            vec![("chord".to_string(), "0 4 7 11".to_string())]
        );
        assert!(s.take_data().is_empty());
        s.note_on(50, 1.0);
        let (l, _) = render(&mut s, 4_800);
        assert!(peak(&l) > 0.05 && peak(&l) < 1.0);
        assert_eq!(held_pitches(&s), [50.0, 54.0, 57.0, 61.0]);
        // A second key moves the chord; releasing it returns to the first.
        s.note_on(55, 1.0);
        assert_eq!(held_pitches(&s), [55.0, 59.0, 62.0, 66.0]);
        s.note_off(55);
        assert_eq!(held_pitches(&s), [50.0, 54.0, 57.0, 61.0]);
        s.note_off(50);
        render(&mut s, 4_800);
        assert_eq!(sounding(&s), 0);

        // Chord Learn records a new chord from keys played together; set_data restores one.
        s.set_param("chord_learn", 1.0);
        s.note_on(62, 1.0);
        s.note_on(65, 1.0);
        s.note_on(69, 1.0);
        s.set_param("chord_learn", 0.0);
        for p in [62, 65, 69] {
            s.note_off(p);
        }
        assert_eq!(&s.chord[..s.chord_len], &[0, 3, 7]);
        s.set_data("chord", "0 5 10");
        s.note_on(40, 1.0);
        assert_eq!(held_pitches(&s), [40.0, 45.0, 50.0]);
    }

    #[test]
    fn unison_stacks_every_voice_on_one_note() {
        let mut s = Polysix::new(SR);
        s.set_param("key_mode", 1.0);
        s.set_param("release", 0.01);
        s.note_on(48, 1.0);
        s.note_on(52, 1.0);
        let (l, _) = render(&mut s, 4_800);
        assert!(peak(&l) > 0.05 && peak(&l) < 1.0, "{}", peak(&l));
        assert_eq!(held_pitches(&s), [52.0; VOICES]);
        s.note_off(52);
        assert_eq!(held_pitches(&s), [48.0; VOICES]);
        s.note_off(48);
        render(&mut s, 4_800);
        assert_eq!(sounding(&s), 0);
    }

    #[test]
    fn full_resonance_stays_finite() {
        let mut s = Polysix::new(SR);
        s.set_param("resonance", 1.0);
        s.set_param("cutoff", 20_000.0);
        s.set_param("eg_int", 1.0);
        s.set_param("mg_vcf", 1.0);
        s.set_param("fx", 2.0);
        s.set_param("fx_intensity", 1.0);
        for p in [36, 60, 84, 96] {
            s.note_on(p, 1.0);
        }
        let (l, r) = render(&mut s, 24_000);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        assert!(peak(&l).max(peak(&r)) < 4.0);
    }

    #[test]
    fn velocity_and_glide() {
        let mut s = Polysix::new(SR);
        s.set_param("vel_sens", 1.0);
        s.set_param("fx", 0.0);
        s.note_on(60, 1.0);
        let loud = peak(&render(&mut s, 4_800).0);
        let mut s = Polysix::new(SR);
        s.set_param("vel_sens", 1.0);
        s.set_param("fx", 0.0);
        s.note_on(60, 0.25);
        let soft = peak(&render(&mut s, 4_800).0);
        assert!(soft < loud * 0.5, "soft {soft} loud {loud}");

        let mut s = Polysix::new(SR);
        s.set_param("key_mode", 1.0);
        s.set_param("glide", 0.1);
        s.note_on(48, 1.0);
        render(&mut s, 480);
        s.note_on(60, 1.0);
        render(&mut s, 2_400);
        let mid = s.voices[0].glide.value();
        assert!(mid > 50.0 && mid < 58.0, "{mid}");
        render(&mut s, 4_800);
        assert_eq!(s.voices[0].glide.value(), 60.0);
    }

    #[test]
    fn the_arpeggiator_plays_one_key_at_a_time() {
        let mut s = Polysix::new(SR);
        s.set_param("arp", 1.0);
        s.set_param("release", 0.01);
        s.set_tempo(120.0);
        for p in [60, 64, 67] {
            s.note_on(p, 1.0);
        }
        for _ in 0..6 {
            let (l, _) = render(&mut s, 6_000);
            assert!(peak(&l) > 0.01 && peak(&l) < 1.0);
            assert!(s.voices.iter().filter(|v| v.held).count() <= 1);
        }
        for p in [60, 64, 67] {
            s.note_off(p);
        }
        render(&mut s, 4_800);
        assert_eq!(sounding(&s), 0);
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = Polysix::new(SR);
        s.set_param("fx", 0.0);
        s.set_param("slop", 0.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.8);
    }

    #[test]
    fn presets_are_valid_and_a_chord_stays_in_range() {
        assert!((12..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}", preset.name);
            let mut s = Polysix::new(SR);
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
            let p = peak(&l).max(peak(&r));
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", preset.name);
            assert!(p > 0.03 && p < 1.0, "{}: peak {p}", preset.name);
        }
    }
}
