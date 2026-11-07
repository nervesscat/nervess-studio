//! Alpha Juno-style polysynth, after the Roland JU-1 / JU-2 / MKS-50: six voices of one DCO
//! each with the Alpha Juno's waveform selectors (pulse: square, PWM, pulse-saw; saw: plain,
//! PWM saw, notched saw; a sub-oscillator one or two octaves down as a square or a narrow
//! pulse), noise, a 4-step non-resonant high-pass, the 24 dB resonant low-pass and the
//! Alpha Juno's one 4-segment envelope (T1/L1, T2/L2, T3/L3 sustain, T4 release) shared by
//! DCO, VCF and VCA. A BBD stereo chorus with its own rate follows. Unison stacks up to all six
//! voices on one note, detuned and panned: the detuned PWM-saw "Hoover" of rave records.

use crate::arp::{self, Arp};
use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{
    Adsr, Bbd, Blep, DcBlocker, Glide, Lfo, LfoShape, OnePole, OtaLowpass, Oversampler,
    BLEP_LATENCY,
};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.alphajuno",
    name: "Alpha Juno",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "Alpha Juno-style 6-voice DCO polysynth: pulse / PWM / pulse-saw, saw / PWM \
                  saw / notched saw, sub-oscillator and noise, 4-step HPF, resonant 24 dB \
                  low-pass, the 4-segment envelope, BBD chorus and a detuned unison stack for \
                  the rave 'Hoover'.",
    params: &[
        ParamInfo::choice("range", "Range", &["4'", "8'", "16'", "32'"], 1).group("DCO"),
        ParamInfo::choice("pulse", "Pulse", &["Off", "Square", "PWM", "Pulse-Saw"], 0).group("DCO"),
        ParamInfo::choice("saw", "Saw", &["Off", "Saw", "PWM Saw", "Notch Saw"], 1).group("DCO"),
        ParamInfo::choice(
            "sub",
            "Sub Osc",
            &["Off", "Square -1", "Pulse -1", "Square -2", "Pulse -2"],
            0,
        )
        .group("DCO"),
        ParamInfo::new("sub_level", "Sub Level", 0.0, 1.0, 0.5, Unit::Normal).group("DCO"),
        ParamInfo::new("noise", "Noise", 0.0, 1.0, 0.0, Unit::Normal).group("DCO"),
        ParamInfo::new("pw", "PW/PWM Depth", 0.0, 1.0, 0.5, Unit::Normal).group("DCO"),
        ParamInfo::new("pwm_rate", "PWM Rate", 0.0, 10.0, 1.0, Unit::Hz).group("DCO"),
        ParamInfo::new("dco_lfo", "LFO Mod", 0.0, 1.0, 0.0, Unit::Normal).group("DCO"),
        ParamInfo::new("dco_env", "Env Mod", -1.0, 1.0, 0.0, Unit::Normal).group("DCO"),
        ParamInfo::new("drift", "Drift", 0.0, 1.0, 0.2, Unit::Normal).group("DCO"),
        ParamInfo::new("unison", "Voices", 1.0, 6.0, 1.0, Unit::Generic).group("Unison"),
        ParamInfo::new("detune", "Detune", 0.0, 50.0, 15.0, Unit::Cents).group("Unison"),
        ParamInfo::new("spread", "Spread", 0.0, 1.0, 0.6, Unit::Normal).group("Unison"),
        ParamInfo::choice("hpf", "HPF", &["0 (Boost)", "1 (Flat)", "2", "3"], 1).group("HPF"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 3_000.0, Unit::Hz).group("VCF"),
        ParamInfo::new("resonance", "Res", 0.0, 1.0, 0.1, Unit::Normal).group("VCF"),
        ParamInfo::new("env_amt", "Env", 0.0, 1.0, 0.3, Unit::Normal).group("VCF"),
        ParamInfo::choice("env_pol", "Env Polarity", &["+", "-"], 0).group("VCF"),
        ParamInfo::new("vcf_lfo", "LFO", 0.0, 1.0, 0.0, Unit::Normal).group("VCF"),
        ParamInfo::new("key_follow", "Key Follow", 0.0, 1.0, 0.5, Unit::Normal).group("VCF"),
        ParamInfo::new(
            "vel_filter",
            "Velocity > Filter",
            0.0,
            1.0,
            0.0,
            Unit::Normal,
        )
        .group("VCF"),
        ParamInfo::choice("vca_mode", "VCA Mode", &["Env", "Gate"], 0).group("VCA"),
        ParamInfo::new("level", "Level", 0.0, 1.0, 0.8, Unit::Normal).group("VCA"),
        ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 0.3, Unit::Normal).group("VCA"),
        ParamInfo::new("t1", "T1", 0.001, 10.0, 0.005, Unit::Seconds).group("ENV"),
        ParamInfo::new("l1", "L1", 0.0, 1.0, 1.0, Unit::Normal).group("ENV"),
        ParamInfo::new("t2", "T2", 0.001, 10.0, 0.3, Unit::Seconds).group("ENV"),
        ParamInfo::new("l2", "L2", 0.0, 1.0, 0.8, Unit::Normal).group("ENV"),
        ParamInfo::new("t3", "T3", 0.001, 10.0, 0.5, Unit::Seconds).group("ENV"),
        ParamInfo::new("l3", "L3 (Sustain)", 0.0, 1.0, 0.7, Unit::Normal).group("ENV"),
        ParamInfo::new("t4", "T4 (Release)", 0.002, 10.0, 0.3, Unit::Seconds).group("ENV"),
        ParamInfo::new("env_kf", "Key Follow", 0.0, 1.0, 0.0, Unit::Normal).group("ENV"),
        ParamInfo::new("lfo_rate", "Rate", 0.1, 30.0, 4.0, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_delay", "Delay", 0.0, 3.0, 0.0, Unit::Seconds).group("LFO"),
        ParamInfo::new("chorus", "Chorus", 0.0, 1.0, 1.0, Unit::Toggle).group("Chorus"),
        ParamInfo::new("chorus_rate", "Rate", 0.1, 10.0, 0.5, Unit::Hz).group("Chorus"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
        wheels::BEND_RANGE,
        wheels::WHEEL_VIB,
        ParamInfo::choice("voice_mode", "Mode", &["Poly", "Mono", "Legato"], 0).group("Voice"),
        ParamInfo::new("portamento", "Portamento", 0.0, 2.0, 0.0, Unit::Seconds).group("Voice"),
        arp::MODE,
        arp::RANGE,
        arp::RATE,
        arp::GATE,
        arp::HOLD,
    ],
};

const VOICES: usize = 6;
/// Pitch, PWM and filter modulation are updated every this many samples.
const CONTROL: usize = 16;
/// Scales the DCO mix so one full note peaks around 0.3.
const MIX: f32 = 0.3;
/// Room for the VCA delay ([`BLEP_LATENCY`] plus the 2x oversampler's latency).
const VCA_DELAY_MAX: usize = 32;
/// Most voices one note can stack in unison: all of them.
const MAX_UNISON: usize = VOICES;
/// How far the filter closes for the softest note at full `vel_filter`.
const VEL_FILTER_OCT: f32 = 3.0;
/// Keys the Mono and Legato modes remember, for returning to an earlier held key.
const MAX_KEYS: usize = 16;
/// Semitones of DCO pitch at full envelope and `dco_env` of ±1.
const DCO_ENV_SEMIS: f32 = 12.0;

/// The Alpha Juno's envelope: three timed segments to levels L1, L2 and L3 (held as the
/// sustain), then T4 back to zero on release. Segments are linear, so each level is reached
/// exactly at the end of its time.
#[derive(Debug, Clone, Default)]
struct Env4 {
    /// 0 idle, 1..=3 the segments to L1..L3, 4 sustain, 5 release.
    stage: u8,
    level: f32,
    inc: f32,
    target: f32,
    remaining: u32,
    times: [f32; 4],
    levels: [f32; 3],
    sr: f32,
}

impl Env4 {
    fn begin(&mut self, seconds: f32, target: f32) {
        let n = (seconds * self.sr).round().max(1.0) as u32;
        self.remaining = n;
        self.target = target;
        self.inc = (target - self.level) / n as f32;
    }

    /// Starts from the current level (no click on a retrigger); `times` are already scaled
    /// by key follow.
    fn gate_on(&mut self, times: [f32; 4], levels: [f32; 3], sr: f32) {
        self.times = times;
        self.levels = levels;
        self.sr = sr;
        self.stage = 1;
        self.begin(times[0], levels[0]);
    }

    fn gate_off(&mut self) {
        if self.stage != 0 && self.stage != 5 {
            self.stage = 5;
            self.begin(self.times[3], 0.0);
        }
    }

    fn is_active(&self) -> bool {
        self.stage != 0
    }

    #[inline]
    fn next(&mut self) -> f32 {
        match self.stage {
            0 | 4 => {}
            _ => {
                self.level += self.inc;
                self.remaining -= 1;
                if self.remaining == 0 {
                    self.level = self.target;
                    match self.stage {
                        1 | 2 => {
                            let s = self.stage as usize;
                            self.stage += 1;
                            self.begin(self.times[s], self.levels[s]);
                        }
                        3 => self.stage = 4,
                        _ => {
                            self.stage = 0;
                            self.level = 0.0;
                        }
                    }
                }
            }
        }
        self.level
    }
}

#[inline]
fn fract(x: f32) -> f32 {
    x - x.floor()
}

/// Naive saw at phase `t`.
#[inline]
fn saw(t: f32) -> f32 {
    2.0 * t - 1.0
}

/// Naive pulse, high for the first `w` of the cycle.
#[inline]
fn pulse(t: f32, w: f32) -> f32 {
    if t < w {
        1.0
    } else {
        -1.0
    }
}

/// Waveform settings shared by every voice for one control period.
#[derive(Clone, Copy)]
struct Dco {
    pulse: u8,
    saw: u8,
    sub: u8,
    sub_level: f32,
    noise: f32,
    /// Pulse width (and PWM-saw offset), 0.05..0.5.
    width: f32,
}

struct Voice {
    pitch: u8,
    velocity: f32,
    age: u64,
    held: bool,
    /// Fixed detune in semitones, drawn at note-on.
    drift: f32,
    /// Place in the note's unison stack, -1..1 (0 for a lone voice): sets detune and pan.
    uni_pos: f32,
    /// 1/sqrt(n) for a note of n stacked voices.
    uni_gain: f32,
    phase: f32,
    dt: f32,
    /// Main-cycle count mod 4: the sub-oscillators' phase, locked to the DCO.
    cycle: u8,
    noise: u32,
    /// Band-limits the DCO mix's edges.
    blep: Blep,
    filter: OtaLowpass,
    /// Runs the filter at 2x: its input saturation would alias at the base rate.
    os: Oversampler,
    /// The VCA gain, delayed by the DCO's and the oversampler's latency so the envelope meets
    /// the note it shapes.
    vca_delay: [f32; VCA_DELAY_MAX],
    vca_pos: usize,
    env: Env4,
    gate: Adsr,
    env_value: f32,
    /// The pitch it sounds at (semitones), gliding to `pitch` with portamento.
    glide: Glide,
}

impl Voice {
    fn new(seed: u32) -> Self {
        Self {
            pitch: 0,
            velocity: 0.0,
            age: 0,
            held: false,
            drift: 0.0,
            uni_pos: 0.0,
            uni_gain: 1.0,
            phase: 0.0,
            dt: 0.0,
            cycle: 0,
            noise: seed,
            blep: Blep::default(),
            filter: OtaLowpass::default(),
            os: Oversampler::new(2),
            vca_delay: [0.0; VCA_DELAY_MAX],
            vca_pos: 0,
            env: Env4::default(),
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

    /// One sample of the DCO mix, [`BLEP_LATENCY`] samples late: the waves are written
    /// naive and every edge they cross (and the pulse-saw's corners) is band-limited.
    #[inline]
    fn dco(&mut self, d: &Dco) -> f32 {
        let (t0, dt, w) = (self.phase, self.dt, d.width);
        let mut t = t0 + dt;
        let wrapped = t >= 1.0;
        let cycle0 = self.cycle;
        if wrapped {
            t -= 1.0;
            self.cycle = (self.cycle + 1) % 4;
        }
        self.phase = t;
        // How far before this sample the phase passed `p` (0..1), and the cycle count then.
        let (cycle1, b) = (self.cycle, &mut self.blep);
        let cross = move |p: f32| -> Option<(f32, u8)> {
            if dt <= 0.0 {
                None
            } else if wrapped && p <= t {
                Some(((t - p) / dt, cycle1))
            } else if wrapped && p > t0 {
                Some(((t + 1.0 - p) / dt, cycle0))
            } else if !wrapped && t0 < p && p <= t {
                Some(((t - p) / dt, cycle0))
            } else {
                None
            }
        };
        let step = |b: &mut Blep, p: f32, jump: f32| {
            if let Some((past, _)) = cross(p) {
                b.step(past, jump);
            }
        };

        let mut x = match d.pulse {
            1 | 2 => {
                let w = if d.pulse == 1 { 0.5 } else { w };
                step(b, 0.0, 2.0);
                step(b, w, -2.0);
                pulse(t, w)
            }
            3 => {
                // A ramp across the high part of the pulse, -1 for the rest, DC removed.
                step(b, w, -2.0);
                if let Some((past, _)) = cross(0.0) {
                    b.ramp(past, 2.0 / w * dt);
                }
                if let Some((past, _)) = cross(w) {
                    b.ramp(past, -2.0 / w * dt);
                }
                let ramp = if t < w { 2.0 * t / w - 1.0 } else { -1.0 };
                ramp + (1.0 - w)
            }
            _ => 0.0,
        };
        x += match d.saw {
            1 => {
                step(b, 0.0, -2.0);
                saw(t)
            }
            2 => {
                // Two saws a pulse width apart: the PWM saw.
                step(b, 0.0, -1.4);
                step(b, 1.0 - w, -1.4);
                0.5 * (saw(t) + saw(fract(t + w))) * 1.4
            }
            3 => {
                // A saw notched by a narrow pulse at twice its frequency.
                step(b, 0.0, -3.0);
                step(b, 0.5, -1.0);
                step(b, 0.125, 1.0);
                step(b, 0.625, 1.0);
                saw(t) - 0.5 * pulse(fract(2.0 * t), 0.25) - 0.25
            }
            _ => 0.0,
        };
        if d.sub > 0 {
            let (div, ws) = match d.sub {
                1 => (2u8, 0.5),
                2 => (2, 0.25),
                3 => (4, 0.5),
                _ => (4, 0.25),
            };
            // It rises when the count wraps and falls `ws` of its own cycle on.
            let fall = ws * div as f32;
            let (fall_cycle, fall_p) = (fall.floor() as u8, fract(fall));
            if let Some((past, c)) = cross(0.0) {
                if c % div == 0 {
                    b.step(past, 2.0 * d.sub_level);
                }
            }
            if let Some((past, c)) = cross(fall_p) {
                if c % div == fall_cycle {
                    b.step(past, -2.0 * d.sub_level);
                }
            }
            let ts = ((self.cycle % div) as f32 + t) / div as f32;
            x += pulse(ts, ws) * d.sub_level;
        }
        if d.noise > 0.0 {
            x += self.white() * d.noise;
        }
        self.blep.push(x)
    }
}

pub struct AlphaJuno {
    sr: f32,
    voices: Vec<Voice>,
    clock: u64,
    rng: u32,

    range: f32,
    pulse: u8,
    saw: u8,
    sub: u8,
    sub_level: f32,
    noise: f32,
    pw: f32,
    pwm_rate: f32,
    dco_lfo: f32,
    dco_env: f32,
    drift: f32,
    unison: usize,
    /// Cents of the outermost unison voices from the note.
    detune: f32,
    spread: f32,
    cutoff: f32,
    resonance: f32,
    env_amt: f32,
    env_neg: bool,
    vcf_lfo: f32,
    key_follow: f32,
    vca_gate: bool,
    level: f32,
    vel_sens: f32,
    vel_filter: f32,
    /// T1..T4.
    times: [f32; 4],
    /// L1..L3.
    levels: [f32; 3],
    env_kf: f32,
    lfo_delay: f32,
    gain: f32,

    lfo: Lfo,
    pwm_lfo: Lfo,
    /// Seconds since the LFO delay was retriggered.
    lfo_time: f32,
    hpf_mode: u8,
    hpf: OnePole,
    boost: OnePole,
    /// The same filters for the side (L-R) signal of panned unison voices.
    hpf_side: OnePole,
    /// AC coupling on the voice bus, as the hardware's: a narrow pulse is partly DC otherwise.
    dc: DcBlocker,
    dc_side: DcBlocker,
    boost_side: OnePole,
    chorus_on: bool,
    chorus_l: Bbd,
    chorus_r: Bbd,
    chorus_lfo: Lfo,
    wheels: Wheels,
    arp: Arp,
    /// 0 Poly, 1 Mono (every key retriggers), 2 Legato (overlapping keys glide, no retrigger).
    voice_mode: u8,
    portamento: f32,
    last_pitch: Option<u8>,
    keys: [(u8, f32); MAX_KEYS],
    nkeys: usize,
}

impl AlphaJuno {
    pub fn new(sample_rate: f32) -> Self {
        let voices = (0..VOICES as u32)
            .map(|i| {
                let mut v = Voice::new(0x6A09_E667 ^ (i + 1).wrapping_mul(0x85EB_CA6B));
                v.gate.set(0.002, 0.001, 1.0, 0.004, sample_rate);
                v.env.sr = sample_rate;
                v
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            voices,
            clock: 0,
            rng: 0x2545_F491,
            range: 0.0,
            pulse: 0,
            saw: 1,
            sub: 0,
            sub_level: 0.5,
            noise: 0.0,
            pw: 0.5,
            pwm_rate: 1.0,
            dco_lfo: 0.0,
            dco_env: 0.0,
            drift: 0.2,
            unison: 1,
            detune: 15.0,
            spread: 0.6,
            cutoff: 3_000.0,
            resonance: 0.1,
            env_amt: 0.3,
            env_neg: false,
            vcf_lfo: 0.0,
            key_follow: 0.5,
            vca_gate: false,
            level: 0.8,
            vel_sens: 0.3,
            vel_filter: 0.0,
            times: [0.005, 0.3, 0.5, 0.3],
            levels: [1.0, 0.8, 0.7],
            env_kf: 0.0,
            lfo_delay: 0.0,
            gain: 1.0,
            lfo: Lfo::new(LfoShape::Triangle),
            pwm_lfo: Lfo::new(LfoShape::Triangle),
            lfo_time: 0.0,
            hpf_mode: 1,
            hpf: OnePole::default(),
            boost: OnePole::new(110.0, sample_rate),
            hpf_side: OnePole::default(),
            dc: DcBlocker::new(5.0, sample_rate),
            dc_side: DcBlocker::new(5.0, sample_rate),
            boost_side: OnePole::new(110.0, sample_rate),
            chorus_on: true,
            chorus_l: Bbd::new(10.0, sample_rate),
            chorus_r: Bbd::new(10.0, sample_rate),
            chorus_lfo: Lfo::new(LfoShape::Triangle),
            wheels: Wheels::new(sample_rate / CONTROL as f32),
            arp: Arp::new(),
            voice_mode: 0,
            portamento: 0.0,
            last_pitch: None,
            keys: [(0, 0.0); MAX_KEYS],
            nkeys: 0,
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

    fn voice_active(&self, v: &Voice) -> bool {
        if self.vca_gate {
            v.gate.is_active()
        } else {
            v.env.is_active()
        }
    }

    fn lfo_fade(&self) -> f32 {
        if self.lfo_delay <= 0.0 {
            1.0
        } else {
            ((self.lfo_time / self.lfo_delay) * 2.0 - 1.0).clamp(0.0, 1.0)
        }
    }

    /// Envelope times for `pitch` after key follow: higher keys run faster.
    fn env_times(&self, pitch: u8) -> [f32; 4] {
        let scale = (-self.env_kf * (pitch as f32 - 60.0) / 24.0).exp2();
        self.times.map(|t| t * scale)
    }

    fn trigger(&mut self, i: usize) {
        let times = self.env_times(self.voices[i].pitch);
        let (levels, sr) = (self.levels, self.sr);
        let v = &mut self.voices[i];
        v.env.gate_on(times, levels, sr);
        v.gate.gate_on();
    }

    fn voice_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        if !self.voices.iter().any(|v| v.held) {
            self.lfo_time = 0.0;
        }
        let n = self.unison.min(VOICES);
        let mut taken = [usize::MAX; MAX_UNISON];
        for k in 0..n {
            let untaken = |i: &usize| !taken[..k].contains(i);
            let i = (0..VOICES)
                .filter(untaken)
                .find(|&i| self.voices[i].pitch == pitch && self.voice_active(&self.voices[i]))
                .or_else(|| {
                    (0..VOICES)
                        .filter(untaken)
                        .find(|&i| !self.voice_active(&self.voices[i]))
                })
                .or_else(|| {
                    (0..VOICES)
                        .filter(untaken)
                        .min_by_key(|&i| self.voices[i].age)
                })
                .unwrap_or(0);
            taken[k] = i;
            let was_active = self.voice_active(&self.voices[i]);
            let drift = self.rand() * self.drift * 0.08;
            let phase = if n > 1 && !was_active {
                Some(self.rand() * 0.5 + 0.5)
            } else {
                None
            };
            let from = self.last_pitch.filter(|_| self.portamento > 0.0);
            let v = &mut self.voices[i];
            v.pitch = pitch;
            match from {
                Some(from) => {
                    v.glide.jump(from as f32);
                    v.glide.set_target(pitch as f32);
                }
                None => v.glide.jump(pitch as f32),
            }
            v.velocity = velocity.clamp(0.0, 1.0);
            v.age = self.clock;
            v.held = true;
            v.drift = drift;
            v.uni_pos = if n > 1 {
                2.0 * k as f32 / (n - 1) as f32 - 1.0
            } else {
                0.0
            };
            v.uni_gain = 1.0 / (n as f32).sqrt();
            if let Some(phase) = phase {
                v.phase = phase;
            }
            self.trigger(i);
        }
        self.last_pitch = Some(pitch);
    }

    fn retune(&mut self, pitch: u8, velocity: f32, retrigger: bool) {
        if !self.voices.iter().any(|v| v.held) {
            self.voice_on(pitch, velocity);
            return;
        }
        self.clock += 1;
        for i in 0..VOICES {
            if !self.voices[i].held {
                continue;
            }
            let v = &mut self.voices[i];
            v.pitch = pitch;
            v.glide.set_target(pitch as f32);
            v.age = self.clock;
            if retrigger {
                v.velocity = velocity.clamp(0.0, 1.0);
                self.trigger(i);
            }
        }
        self.last_pitch = Some(pitch);
    }

    fn key_on(&mut self, pitch: u8, velocity: f32) {
        if self.voice_mode == 0 {
            self.voice_on(pitch, velocity);
            return;
        }
        let legato = self.voice_mode == 2 && self.nkeys > 0;
        self.forget_key(pitch);
        if self.nkeys == MAX_KEYS {
            self.keys.copy_within(1.., 0);
            self.nkeys -= 1;
        }
        self.keys[self.nkeys] = (pitch, velocity);
        self.nkeys += 1;
        self.retune(pitch, velocity, !legato);
    }

    fn key_off(&mut self, pitch: u8) {
        if self.voice_mode == 0 {
            self.voice_off(pitch);
            return;
        }
        let was_top = self.nkeys > 0 && self.keys[self.nkeys - 1].0 == pitch;
        self.forget_key(pitch);
        if !was_top {
            return;
        }
        match self.nkeys {
            0 => self.voice_off(pitch),
            n => {
                let (p, vel) = self.keys[n - 1];
                self.retune(p, vel, self.voice_mode == 1);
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
            v.held = false;
            v.env.gate_off();
            v.gate.gate_off();
        }
    }

    fn voice_off(&mut self, pitch: u8) {
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.pitch == pitch && v.held)
        {
            v.held = false;
            v.env.gate_off();
            v.gate.gate_off();
        }
    }
}

impl Instrument for AlphaJuno {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "range" => self.range = (1.0 - value.round().clamp(0.0, 3.0)) * 12.0,
            "pulse" => self.pulse = value.round().clamp(0.0, 3.0) as u8,
            "saw" => self.saw = value.round().clamp(0.0, 3.0) as u8,
            "sub" => self.sub = value.round().clamp(0.0, 4.0) as u8,
            "sub_level" => self.sub_level = value,
            "noise" => self.noise = value,
            "pw" => self.pw = value,
            "pwm_rate" => {
                self.pwm_rate = value.max(0.0);
                self.pwm_lfo
                    .set_rate(self.pwm_rate * CONTROL as f32, self.sr);
            }
            "dco_lfo" => self.dco_lfo = value,
            "dco_env" => self.dco_env = value,
            "drift" => self.drift = value,
            "unison" => self.unison = value.round().clamp(1.0, MAX_UNISON as f32) as usize,
            "detune" => self.detune = value,
            "spread" => self.spread = value,
            "hpf" => {
                self.hpf_mode = value.round().clamp(0.0, 3.0) as u8;
                let hz = if self.hpf_mode == 3 { 720.0 } else { 240.0 };
                self.hpf.set(hz, self.sr);
                self.hpf_side.set(hz, self.sr);
            }
            "cutoff" => self.cutoff = value,
            "resonance" => self.resonance = value,
            "env_amt" => self.env_amt = value,
            "env_pol" => self.env_neg = value >= 0.5,
            "vcf_lfo" => self.vcf_lfo = value,
            "key_follow" => self.key_follow = value,
            "vca_mode" => self.vca_gate = value >= 0.5,
            "level" => self.level = value,
            "vel_sens" => self.vel_sens = value,
            "vel_filter" => self.vel_filter = value,
            "t1" => self.times[0] = value,
            "t2" => self.times[1] = value,
            "t3" => self.times[2] = value,
            "t4" => self.times[3] = value,
            "l1" => self.levels[0] = value,
            "l2" => self.levels[1] = value,
            "l3" => self.levels[2] = value,
            "env_kf" => self.env_kf = value,
            "lfo_rate" => self.lfo.set_rate(value * CONTROL as f32, self.sr),
            "lfo_delay" => self.lfo_delay = value,
            "chorus" => self.chorus_on = value >= 0.5,
            "chorus_rate" => self.chorus_lfo.set_rate(value, self.sr),
            "gain" => self.gain = db_to_gain(value),
            "voice_mode" => {
                let mode = value.round().clamp(0.0, 2.0) as u8;
                if mode != self.voice_mode {
                    self.voice_mode = mode;
                    self.nkeys = 0;
                    self.release_voices();
                }
            }
            "portamento" => {
                self.portamento = value.max(0.0);
                let rate = self.sr / CONTROL as f32;
                for v in &mut self.voices {
                    v.glide.set_time(self.portamento, rate);
                }
            }
            _ => {
                if !self.wheels.set_param(id, value) {
                    let was = self.arp.enabled();
                    if self.arp.set_param(id, value) && !was && self.arp.enabled() {
                        self.release_voices();
                    }
                }
            }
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
        self.nkeys = 0;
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
            let lfo = self.lfo.next() * self.lfo_fade();
            let pwm_mod = if self.pwm_rate > 0.0 {
                0.5 + 0.5 * self.pwm_lfo.next()
            } else {
                1.0
            };
            let wheel_semis = self.wheels.tick();
            let wheel_open = self.wheels.wheel() * 0.5;
            self.lfo_time += len as f32 / self.sr;
            let dco = Dco {
                pulse: self.pulse,
                saw: self.saw,
                sub: self.sub,
                sub_level: self.sub_level,
                noise: self.noise,
                width: (0.5 - 0.45 * self.pw * pwm_mod).clamp(0.05, 0.5),
            };

            let mut buf = [0.0f32; CONTROL];
            let mut side = [0.0f32; CONTROL];
            let env_sign = if self.env_neg { -1.0 } else { 1.0 };
            let vca_gate = self.vca_gate;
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
                let lfo_semis = lfo * self.dco_lfo * self.dco_lfo * 3.0;
                let env_semis = self.dco_env * v.env_value * DCO_ENV_SEMIS;
                let unison_semis = v.uni_pos * self.detune * 0.01;
                let hz = midi_to_hz(
                    pitch
                        + self.range
                        + v.drift
                        + unison_semis
                        + lfo_semis
                        + env_semis
                        + wheel_semis,
                );
                v.dt = (hz / self.sr).clamp(0.0, 0.45);
                let octaves = env_sign * self.env_amt * v.env_value * 7.0
                    + self.vcf_lfo * lfo * 2.5
                    + self.key_follow * (pitch - 60.0) / 12.0
                    - self.vel_filter * VEL_FILTER_OCT * (1.0 - v.velocity)
                    + wheel_open;
                // At the oversampled rate, with the cutoff capped as at the base rate.
                let fc = (self.cutoff * octaves.exp2()).min(self.sr * 0.45);
                v.filter.set(fc, self.resonance, 2.0 * self.sr);
                let latency = (BLEP_LATENCY + v.os.latency()).min(VCA_DELAY_MAX);
                let amp = (1.0 - self.vel_sens * (1.0 - v.velocity)) * self.level * MIX;
                let (gl, gr) = if v.uni_pos == 0.0 {
                    (1.0, 1.0)
                } else {
                    let theta = (1.0 + v.uni_pos * self.spread) * std::f32::consts::FRAC_PI_4;
                    let (sin, cos) = theta.sin_cos();
                    (
                        cos * std::f32::consts::SQRT_2,
                        sin * std::f32::consts::SQRT_2,
                    )
                };
                let amp = amp * v.uni_gain;
                let (mid_amp, side_amp) = (amp * 0.5 * (gl + gr), amp * 0.5 * (gl - gr));

                let mut e = v.env_value;
                for (out, out_side) in buf.iter_mut().zip(side.iter_mut()).take(len) {
                    e = v.env.next();
                    let g = if vca_gate { v.gate.next() } else { e };
                    let x = v.dco(&dco);
                    let filter = &mut v.filter;
                    let y = v.os.process(x, |x| filter.process(x));
                    // The gain from `latency` samples ago, in time with `y`.
                    v.vca_delay[v.vca_pos] = g;
                    v.vca_pos = (v.vca_pos + 1) % latency;
                    let y = y * v.vca_delay[v.vca_pos];
                    *out += y * mid_amp;
                    *out_side += y * side_amp;
                }
                v.env_value = e;
            }

            let side_gain = if self.chorus_on { 0.85 } else { 1.0 };
            let ms = self.sr * 0.001;
            let (centre, depth) = (3.5 * ms, 1.85 * ms);
            for (i, (&x, &sd)) in buf.iter().zip(&side).take(len).enumerate() {
                let (x, sd) = (self.dc.process(x), self.dc_side.process(sd));
                let (x, sd) = match self.hpf_mode {
                    0 => (
                        x + 0.7 * self.boost.lowpass(x),
                        sd + 0.7 * self.boost_side.lowpass(sd),
                    ),
                    1 => (x, sd),
                    _ => (self.hpf.highpass(x), self.hpf_side.highpass(sd)),
                };
                let (l, r) = if self.chorus_on {
                    let m = self.chorus_lfo.next();
                    let l = self.chorus_l.process(x, centre + depth * m);
                    let r = self.chorus_r.process(x, centre - depth * m);
                    ((x + l) * 0.6, (x + r) * 0.6)
                } else {
                    (x, x)
                };
                let sd = sd * side_gain;
                left[start + i] += (l + sd) * self.gain;
                right[start + i] += (r - sd) * self.gain;
            }
            start += len;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Hoover",
        tags: &["hoover", "rave", "lead", "90s", "unison", "wide"],
        params: &[
            ("range", 2.0),
            ("pulse", 3.0),
            ("saw", 2.0),
            ("pw", 0.8),
            ("pwm_rate", 1.6),
            ("dco_env", -0.12),
            ("unison", 6.0),
            ("detune", 35.0),
            ("spread", 0.9),
            ("cutoff", 2_800.0),
            ("resonance", 0.15),
            ("env_amt", 0.2),
            ("t1", 0.02),
            ("l1", 1.0),
            ("t2", 0.4),
            ("l2", 0.85),
            ("t3", 0.6),
            ("l3", 0.75),
            ("t4", 0.5),
            ("portamento", 0.08),
            ("bend_range", 12.0),
            ("level", 0.55),
        ],
    },
    Preset {
        name: "Rave Stab",
        tags: &["stab", "rave", "chord", "90s"],
        params: &[
            ("pulse", 2.0),
            ("saw", 2.0),
            ("pw", 0.6),
            ("pwm_rate", 0.0),
            ("unison", 2.0),
            ("detune", 18.0),
            ("cutoff", 1_400.0),
            ("resonance", 0.35),
            ("env_amt", 0.5),
            ("t1", 0.001),
            ("l1", 1.0),
            ("t2", 0.12),
            ("l2", 0.35),
            ("t3", 0.25),
            ("l3", 0.0),
            ("t4", 0.2),
            ("level", 0.6),
        ],
    },
    Preset {
        name: "Juno Brass",
        tags: &["brass", "80s", "bright", "poly"],
        params: &[
            ("cutoff", 600.0),
            ("resonance", 0.15),
            ("env_amt", 0.55),
            ("t1", 0.06),
            ("l1", 1.0),
            ("t2", 0.3),
            ("l2", 0.75),
            ("t3", 0.6),
            ("l3", 0.6),
            ("t4", 0.3),
            ("vel_sens", 0.4),
        ],
    },
    Preset {
        name: "PWM Pad",
        tags: &["pad", "warm", "wide", "80s"],
        params: &[
            ("pulse", 2.0),
            ("saw", 0.0),
            ("pw", 0.7),
            ("pwm_rate", 0.6),
            ("sub", 1.0),
            ("sub_level", 0.3),
            ("cutoff", 1_800.0),
            ("env_amt", 0.15),
            ("t1", 0.8),
            ("l1", 0.9),
            ("t2", 1.5),
            ("l2", 1.0),
            ("t3", 2.0),
            ("l3", 0.85),
            ("t4", 1.5),
            ("level", 0.7),
        ],
    },
    Preset {
        name: "String Machine",
        tags: &["strings", "pad", "80s", "wide"],
        params: &[
            ("saw", 2.0),
            ("pw", 0.4),
            ("pwm_rate", 0.4),
            ("hpf", 2.0),
            ("cutoff", 3_500.0),
            ("env_amt", 0.1),
            ("dco_lfo", 0.15),
            ("lfo_rate", 5.0),
            ("lfo_delay", 0.6),
            ("t1", 0.5),
            ("l1", 1.0),
            ("t2", 0.8),
            ("l2", 0.9),
            ("t3", 1.0),
            ("l3", 0.9),
            ("t4", 1.0),
            ("chorus_rate", 0.9),
        ],
    },
    Preset {
        name: "Sub Bass",
        tags: &["bass", "warm", "sub", "classic"],
        params: &[
            ("range", 2.0),
            ("pulse", 1.0),
            ("saw", 0.0),
            ("sub", 1.0),
            ("sub_level", 0.9),
            ("cutoff", 400.0),
            ("resonance", 0.2),
            ("env_amt", 0.45),
            ("key_follow", 0.3),
            ("t1", 0.001),
            ("l1", 1.0),
            ("t2", 0.2),
            ("l2", 0.5),
            ("t3", 0.4),
            ("l3", 0.3),
            ("t4", 0.1),
            ("vel_sens", 0.5),
            ("chorus", 0.0),
            ("level", 0.45),
        ],
    },
    Preset {
        name: "Notch Bass",
        tags: &["bass", "acid", "resonant", "bright"],
        params: &[
            ("range", 2.0),
            ("saw", 3.0),
            ("cutoff", 280.0),
            ("resonance", 0.7),
            ("env_amt", 0.6),
            ("key_follow", 0.2),
            ("t1", 0.001),
            ("l1", 1.0),
            ("t2", 0.18),
            ("l2", 0.2),
            ("t3", 0.3),
            ("l3", 0.1),
            ("t4", 0.08),
            ("vel_sens", 0.6),
            ("chorus", 0.0),
            ("level", 0.4),
        ],
    },
    Preset {
        name: "Pulse Saw Lead",
        tags: &["lead", "bright", "vibrato", "80s"],
        params: &[
            ("pulse", 3.0),
            ("saw", 0.0),
            ("pw", 0.5),
            ("pwm_rate", 0.0),
            ("dco_lfo", 0.3),
            ("lfo_rate", 5.8),
            ("lfo_delay", 0.8),
            ("cutoff", 2_400.0),
            ("resonance", 0.3),
            ("env_amt", 0.2),
            ("t1", 0.01),
            ("t4", 0.35),
            ("voice_mode", 2.0),
            ("portamento", 0.06),
        ],
    },
    Preset {
        name: "Glass Bell",
        tags: &["bell", "pluck", "keys", "bright"],
        params: &[
            ("range", 0.0),
            ("pulse", 2.0),
            ("saw", 0.0),
            ("pw", 0.85),
            ("pwm_rate", 0.0),
            ("hpf", 3.0),
            ("cutoff", 1_200.0),
            ("resonance", 0.45),
            ("env_amt", 0.5),
            ("env_kf", 0.6),
            ("t1", 0.001),
            ("l1", 1.0),
            ("t2", 0.4),
            ("l2", 0.4),
            ("t3", 2.0),
            ("l3", 0.0),
            ("t4", 0.8),
            ("level", 0.7),
        ],
    },
    Preset {
        name: "Organ Gate",
        tags: &["organ", "keys", "gate"],
        params: &[
            ("pulse", 1.0),
            ("saw", 0.0),
            ("sub", 3.0),
            ("sub_level", 0.6),
            ("cutoff", 4_500.0),
            ("env_amt", 0.0),
            ("vca_mode", 1.0),
            ("vel_sens", 0.0),
            ("chorus_rate", 6.0),
            ("level", 0.6),
        ],
    },
    Preset {
        name: "Sweep Pad",
        tags: &["pad", "sweep", "dark", "wide"],
        params: &[
            ("saw", 2.0),
            ("pw", 0.6),
            ("pwm_rate", 0.3),
            ("cutoff", 400.0),
            ("resonance", 0.6),
            ("env_amt", 0.4),
            ("vcf_lfo", 0.4),
            ("lfo_rate", 0.2),
            ("t1", 2.0),
            ("l1", 1.0),
            ("t2", 3.0),
            ("l2", 0.4),
            ("t3", 3.0),
            ("l3", 0.6),
            ("t4", 2.0),
        ],
    },
    Preset {
        name: "Noise Wind",
        tags: &["fx", "noise", "texture", "wind"],
        params: &[
            ("saw", 0.0),
            ("noise", 1.0),
            ("cutoff", 900.0),
            ("resonance", 0.85),
            ("env_amt", 0.0),
            ("key_follow", 1.0),
            ("vcf_lfo", 0.7),
            ("lfo_rate", 0.25),
            ("t1", 1.0),
            ("l1", 1.0),
            ("l2", 1.0),
            ("l3", 1.0),
            ("t4", 2.5),
            ("level", 0.7),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn render(s: &mut AlphaJuno, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        s.render(&mut l, &mut r);
        (l, r)
    }

    fn sounding(s: &AlphaJuno) -> usize {
        s.voices.iter().filter(|v| s.voice_active(v)).count()
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = AlphaJuno::new(48_000.0);
        s.note_on(60, 1.0);
        let (l, r) = render(&mut s, 9_600);
        let p = peak(&l).max(peak(&r));
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        assert!(p > 0.1 && p < 0.8, "peak {p}");
        s.note_off(60);
        render(&mut s, 24_000);
        let (l, r) = render(&mut s, 4_800);
        assert!(peak(&l) < 1e-3 && peak(&r) < 1e-3);
        assert_eq!(sounding(&s), 0);
    }

    #[test]
    fn renders_are_reproducible() {
        let run = || {
            let mut s = AlphaJuno::new(48_000.0);
            s.set_param("unison", 3.0);
            s.set_param("noise", 0.2);
            s.note_on(60, 0.9);
            s.note_on(64, 0.7);
            render(&mut s, 9_600)
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn every_saw_and_pulse_waveform_differs() {
        let tone = |pulse: f32, saw: f32| {
            let mut s = AlphaJuno::new(48_000.0);
            s.set_param("chorus", 0.0);
            s.set_param("drift", 0.0);
            s.set_param("pwm_rate", 0.0);
            s.set_param("pw", 0.6);
            s.set_param("cutoff", 12_000.0);
            s.set_param("pulse", pulse);
            s.set_param("saw", saw);
            s.note_on(57, 1.0);
            let (l, _) = render(&mut s, 4_800);
            assert!(l.iter().all(|x| x.is_finite()));
            l
        };
        let mut waves = vec![];
        for p in 1..=3 {
            waves.push(tone(p as f32, 0.0));
        }
        for w in 1..=3 {
            waves.push(tone(0.0, w as f32));
        }
        for (i, a) in waves.iter().enumerate() {
            assert!(peak(a) > 0.05, "wave {i} silent");
            for b in &waves[i + 1..] {
                let d = a.iter().zip(b).fold(0f32, |m, (x, y)| m.max((x - y).abs()));
                assert!(d > 0.02, "wave {i} matches another");
            }
        }
        // Every sub-oscillator setting changes the sound too.
        let sub = |sub: f32| {
            let mut s = AlphaJuno::new(48_000.0);
            s.set_param("chorus", 0.0);
            s.set_param("drift", 0.0);
            s.set_param("sub", sub);
            s.note_on(57, 1.0);
            render(&mut s, 4_800).0
        };
        let subs: Vec<_> = (0..5).map(|i| sub(i as f32)).collect();
        for (i, a) in subs.iter().enumerate() {
            for b in &subs[i + 1..] {
                assert_ne!(a, b, "sub {i}");
            }
        }
    }

    #[test]
    fn the_four_segment_envelope_reaches_each_level() {
        let sr = 48_000.0;
        let mut e = Env4::default();
        e.gate_on([0.01, 0.02, 0.03, 0.04], [0.9, 0.3, 0.6], sr);
        let mut run = |n: usize| (0..n).map(|_| e.next()).last().unwrap();
        assert!((run(480) - 0.9).abs() < 1e-4);
        assert!((run(960) - 0.3).abs() < 1e-4);
        assert!((run(1_440) - 0.6).abs() < 1e-4);
        // Sustain holds L3.
        assert!((run(4_800) - 0.6).abs() < 1e-6);
        e.gate_off();
        let last = (0..1_920).map(|_| e.next()).last().unwrap();
        assert_eq!(last, 0.0);
        assert!(!e.is_active());

        // In the synth, L1 above L3 shows as a louder attack than the sustain.
        let mut s = AlphaJuno::new(sr);
        s.set_param("chorus", 0.0);
        for (id, v) in [("t1", 0.01), ("l1", 1.0), ("t2", 0.05), ("l2", 0.2)] {
            s.set_param(id, v);
        }
        s.set_param("t3", 0.05);
        s.set_param("l3", 0.2);
        s.note_on(60, 1.0);
        let (l, _) = render(&mut s, 12_000);
        assert!(peak(&l[..1_200]) > 2.5 * peak(&l[9_600..]));
    }

    #[test]
    fn unison_stacks_every_voice_on_one_note_and_widens_it() {
        let mut s = AlphaJuno::new(48_000.0);
        s.set_param("chorus", 0.0);
        s.set_param("unison", 6.0);
        s.set_param("spread", 1.0);
        s.note_on(60, 1.0);
        let (l, r) = render(&mut s, 9_600);
        assert_eq!(sounding(&s), VOICES);
        assert!(s.voices.iter().all(|v| v.pitch == 60));
        let p = peak(&l).max(peak(&r));
        assert!(p > 0.05 && p < 1.0, "peak {p}");
        let diff = l
            .iter()
            .zip(&r)
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(diff > 0.02);
        // A second note steals the whole stack.
        s.note_on(67, 1.0);
        assert!(s.voices.iter().all(|v| v.pitch == 67));
        s.note_off(67);
        render(&mut s, 48_000);
        assert_eq!(sounding(&s), 0);
    }

    #[test]
    fn full_resonance_stays_finite() {
        let mut s = AlphaJuno::new(48_000.0);
        s.set_param("resonance", 1.0);
        s.set_param("cutoff", 800.0);
        s.set_param("pulse", 3.0);
        s.set_param("sub", 2.0);
        for p in [48, 60, 67] {
            s.note_on(p, 1.0);
        }
        let (l, r) = render(&mut s, 24_000);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        assert!(peak(&l).max(peak(&r)) < 4.0);
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = AlphaJuno::new(48_000.0);
        s.set_param("chorus", 0.0);
        s.set_param("drift", 0.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.8);
    }

    #[test]
    fn presets_are_valid_tagged_and_in_range() {
        assert!((10..=14).contains(&PRESETS.len()));
        assert!(PRESETS
            .iter()
            .any(|p| p.tags.contains(&"hoover") && p.tags.contains(&"rave")));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}", preset.name);
            let mut s = AlphaJuno::new(48_000.0);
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
            assert!(p > 0.005 && p < 1.0, "{}: peak {p}", preset.name);
        }
    }

    #[test]
    fn the_arpeggiator_and_mono_modes_play_one_note() {
        let mut s = AlphaJuno::new(48_000.0);
        s.set_param("arp", 1.0);
        s.set_param("t4", 0.01);
        s.set_tempo(120.0);
        for p in [60, 64, 67] {
            s.note_on(p, 1.0);
        }
        for _ in 0..4 {
            let (l, _) = render(&mut s, 6_000);
            assert!(peak(&l) < 1.0);
            assert!(s.voices.iter().filter(|v| v.held).count() <= 1);
        }
        s.all_notes_off();
        render(&mut s, 4_800);
        s.set_param("arp", 0.0);
        s.set_param("voice_mode", 2.0);
        s.note_on(60, 1.0);
        s.note_on(64, 1.0);
        render(&mut s, 480);
        assert_eq!(sounding(&s), 1);
        s.note_off(64);
        assert_eq!(s.voices.iter().find(|v| v.held).map(|v| v.pitch), Some(60));
    }
}
