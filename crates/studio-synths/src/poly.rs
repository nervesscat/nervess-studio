//! Juno-style polysynth, after the Roland Juno-60/106: one DCO per voice (saw, PWM pulse,
//! sub-octave square, noise), the IR3109-style 4-pole low-pass, one ADSR shared by VCF and VCA
//! (or a plain gate on the VCA), one delayed triangle LFO, a global high-pass and the BBD
//! chorus I / II / I+II. Unison stacks up to four detuned voices per note, panned across the
//! stereo field ahead of the chorus. Mono and Legato modes play one note (stacked
//! in unison) that returns to earlier held keys, with constant-time portamento.

use crate::arp::{self, Arp};
use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{
    Adsr, Blep, DcBlocker, Glide, JunoChorus, JunoChorusMode, Lfo, LfoShape, OnePole, OtaLowpass,
    Oversampler, Vco, BLEP_LATENCY,
};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.poly",
    name: "Poly",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "Juno-style 8-voice polysynth: DCO saw/pulse/sub/noise, resonant 4-pole \
                  low-pass, one ADSR, delayed LFO, up to 4-voice stereo unison and the lush \
                  BBD chorus I/II.",
    params: &[
        ParamInfo::choice("range", "Range", &["16'", "8'", "4'"], 1).group("DCO"),
        ParamInfo::new("lfo_pitch", "LFO", 0.0, 1.0, 0.0, Unit::Normal).group("DCO"),
        ParamInfo::new("pwm", "PWM", 0.0, 1.0, 0.0, Unit::Normal).group("DCO"),
        ParamInfo::choice("pwm_src", "PWM Mode", &["LFO", "Manual", "Env"], 1).group("DCO"),
        ParamInfo::new("saw", "Saw", 0.0, 1.0, 1.0, Unit::Toggle).group("DCO"),
        ParamInfo::new("pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Toggle).group("DCO"),
        ParamInfo::new("sub", "Sub", 0.0, 1.0, 0.0, Unit::Normal).group("DCO"),
        ParamInfo::new("noise", "Noise", 0.0, 1.0, 0.0, Unit::Normal).group("DCO"),
        ParamInfo::new("drift", "Drift", 0.0, 1.0, 0.3, Unit::Normal).group("DCO"),
        ParamInfo::new("unison", "Voices", 1.0, 4.0, 1.0, Unit::Generic).group("Unison"),
        ParamInfo::new("detune", "Detune", 0.0, 50.0, 10.0, Unit::Cents).group("Unison"),
        ParamInfo::new("spread", "Spread", 0.0, 1.0, 0.6, Unit::Normal).group("Unison"),
        ParamInfo::choice("hpf", "HPF", &["0 (Boost)", "1 (Flat)", "2", "3"], 1).group("HPF"),
        ParamInfo::new("cutoff", "Freq", 20.0, 20_000.0, 3_000.0, Unit::Hz).group("VCF"),
        ParamInfo::new("resonance", "Res", 0.0, 1.0, 0.1, Unit::Normal).group("VCF"),
        ParamInfo::new("env_amt", "Env", 0.0, 1.0, 0.3, Unit::Normal).group("VCF"),
        ParamInfo::choice("env_pol", "Env Polarity", &["+", "-"], 0).group("VCF"),
        ParamInfo::new("vcf_lfo", "LFO", 0.0, 1.0, 0.0, Unit::Normal).group("VCF"),
        ParamInfo::new("key_follow", "Kybd", 0.0, 1.0, 0.5, Unit::Normal).group("VCF"),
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
        ParamInfo::new("attack", "A", 0.001, 3.0, 0.005, Unit::Seconds).group("ENV"),
        ParamInfo::new("decay", "D", 0.002, 12.0, 0.5, Unit::Seconds).group("ENV"),
        ParamInfo::new("sustain", "S", 0.0, 1.0, 0.7, Unit::Normal).group("ENV"),
        ParamInfo::new("release", "R", 0.002, 12.0, 0.3, Unit::Seconds).group("ENV"),
        ParamInfo::new("lfo_rate", "Rate", 0.1, 30.0, 4.0, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_delay", "Delay", 0.0, 3.0, 0.0, Unit::Seconds).group("LFO"),
        ParamInfo::choice("chorus", "Chorus", &["Off", "I", "II", "I+II"], 1).group("Chorus"),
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

const VOICES: usize = 8;
/// Pitch, PWM and filter modulation are updated every this many samples.
const CONTROL: usize = 16;
/// Room for the VCA delay ([`BLEP_LATENCY`] plus the 2x oversampler's latency).
const VCA_DELAY_MAX: usize = 32;
/// Scales the DCO mix so one full note peaks around 0.3.
const MIX: f32 = 0.35;
/// Most voices one note can stack in unison.
const MAX_UNISON: usize = 4;
/// How far the filter closes for the softest note at full `vel_filter`.
const VEL_FILTER_OCT: f32 = 3.0;
/// Keys the Mono and Legato modes remember, for returning to an earlier held key.
const MAX_KEYS: usize = 16;

/// The voices sounding in one control block, in voice order, with their gains: what the
/// audio-rate loop runs side by side.
struct Lanes {
    n: usize,
    voice: [usize; VOICES],
    mid: [f32; VOICES],
    side: [f32; VOICES],
    /// The envelope's last value, written back to the voice after the block.
    env: [f32; VOICES],
    /// The voice's VCA delay length.
    latency: [usize; VOICES],
}

impl Default for Lanes {
    fn default() -> Self {
        Self {
            n: 0,
            voice: [0; VOICES],
            mid: [0.0; VOICES],
            side: [0.0; VOICES],
            env: [0.0; VOICES],
            latency: [1; VOICES],
        }
    }
}

impl Lanes {
    fn push(&mut self, voice: usize, mid: f32, side: f32, env: f32, latency: usize) {
        if self.n < VOICES {
            self.voice[self.n] = voice;
            self.mid[self.n] = mid;
            self.side[self.n] = side;
            self.env[self.n] = env;
            self.latency[self.n] = latency;
            self.n += 1;
        }
    }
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
    /// The DCO: saw and pulse off one band-limited core.
    dco: Vco,
    /// The sub-octave square, a flip-flop toggled by the DCO's wrap (low when set), with a
    /// band-limited edge in time with the DCO's outputs.
    sub_low: bool,
    sub: Blep,
    noise: u32,
    filter: OtaLowpass,
    /// The filter's saturating input runs 2x oversampled so its harmonics do not fold back.
    os: Oversampler,
    /// The VCA gain, delayed by the DCO's and the oversampler's latency so the envelope meets
    /// the sound it was meant for (a fast attack on the filter's first overshoot otherwise).
    vca_delay: [f32; VCA_DELAY_MAX],
    vca_pos: usize,
    env: Adsr,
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
            dco: Vco::default(),
            sub_low: false,
            sub: Blep::default(),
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
}

pub struct Poly {
    sr: f32,
    voices: Vec<Voice>,
    /// Voices a note may take (the live cap, see [`Instrument::set_voice_limit`]).
    voice_limit: usize,
    clock: u64,
    rng: u32,

    range: f32,
    lfo_pitch: f32,
    pwm: f32,
    pwm_src: u8,
    saw: bool,
    pulse: bool,
    sub: f32,
    noise: f32,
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
    /// Softer notes close the filter by up to `VEL_FILTER_OCT` octaves; full velocity is as set.
    vel_filter: f32,
    adsr: [f32; 4],
    lfo_delay: f32,
    gain: f32,

    lfo: Lfo,
    /// Seconds since the LFO delay was retriggered.
    lfo_time: f32,
    hpf_mode: u8,
    hpf: OnePole,
    boost: OnePole,
    /// The same filters for the side (L-R) signal of panned unison voices.
    hpf_side: OnePole,
    boost_side: OnePole,
    /// The output coupling: pulse waves off 50% duty carry an offset.
    dc: DcBlocker,
    dc_side: DcBlocker,
    chorus: JunoChorus,
    wheels: Wheels,
    arp: Arp,
    /// 0 Poly, 1 Mono (every key retriggers), 2 Legato (overlapping keys glide, no retrigger).
    voice_mode: u8,
    portamento: f32,
    /// The last note played, where portamento glides from.
    last_pitch: Option<u8>,
    /// Keys held in Mono/Legato, oldest first, with their velocities: the top one sounds.
    keys: [(u8, f32); MAX_KEYS],
    nkeys: usize,
}

impl Poly {
    pub fn new(sample_rate: f32) -> Self {
        let voices = (0..VOICES as u32)
            .map(|i| {
                let mut v = Voice::new(0x9E37_79B9 ^ (i + 1).wrapping_mul(0x85EB_CA6B));
                v.gate.set(0.002, 0.001, 1.0, 0.004, sample_rate);
                v
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            voices,
            voice_limit: VOICES,
            clock: 0,
            rng: 0x2545_F491,
            range: 0.0,
            lfo_pitch: 0.0,
            pwm: 0.0,
            pwm_src: 1,
            saw: true,
            pulse: false,
            sub: 0.0,
            noise: 0.0,
            drift: 0.3,
            unison: 1,
            detune: 10.0,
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
            adsr: [0.005, 0.5, 0.7, 0.3],
            lfo_delay: 0.0,
            gain: 1.0,
            lfo: Lfo::new(LfoShape::Triangle),
            lfo_time: 0.0,
            hpf_mode: 1,
            hpf: OnePole::default(),
            boost: OnePole::new(110.0, sample_rate),
            hpf_side: OnePole::default(),
            boost_side: OnePole::new(110.0, sample_rate),
            dc: DcBlocker::new(5.0, sample_rate),
            dc_side: DcBlocker::new(5.0, sample_rate),
            chorus: JunoChorus::new(sample_rate),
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

    /// The LFO's depth after its delay: silent for the first half, then a linear fade-in.
    fn lfo_fade(&self) -> f32 {
        if self.lfo_delay <= 0.0 {
            1.0
        } else {
            ((self.lfo_time / self.lfo_delay) * 2.0 - 1.0).clamp(0.0, 1.0)
        }
    }

    fn voice_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        // Like the Juno-106, the LFO delay restarts when a note is played with no key held.
        if !self.voices.iter().any(|v| v.held) {
            self.lfo_time = 0.0;
        }
        // A note takes `unison` voices; each is the same note again, else a free voice, else
        // the oldest (all voices of a note share its age, so the oldest note goes first).
        let limit = self.voice_limit;
        let n = self.unison.min(limit);
        let mut taken = [usize::MAX; MAX_UNISON];
        for k in 0..n {
            let untaken = |i: &usize| !taken[..k].contains(i);
            // A key already held retriggers its own voice, in any slot (a cap lowered while
            // it is held can leave it above the cap).
            let i = (0..VOICES)
                .filter(untaken)
                .find(|&i| self.voices[i].pitch == pitch && self.voice_active(&self.voices[i]))
                .or_else(|| {
                    (0..limit)
                        .filter(untaken)
                        .find(|&i| !self.voice_active(&self.voices[i]))
                })
                // The oldest note of all, held above the cap or not: a cap lowered while
                // notes sound must steal the oldest one, not the oldest in the first `limit`.
                .or_else(|| {
                    (0..VOICES)
                        .filter(untaken)
                        .filter(|&i| self.voice_active(&self.voices[i]))
                        .min_by_key(|&i| self.voices[i].age)
                })
                .unwrap_or(0);
            taken[k] = i;
            let was_active = self.voice_active(&self.voices[i]);
            let drift = self.rand() * self.drift * 0.08;
            // Stacked voices start at their own phase so they do not lock up on the attack;
            // a voice still sounding keeps running, so it does not click.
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
                v.dco.set_phase(phase);
                if v.sub_low {
                    v.sub_low = false;
                    v.sub.step(0.0, 2.0);
                }
            }
            v.env.gate_on();
            v.gate.gate_on();
        }
        self.last_pitch = Some(pitch);
    }

    /// Moves the held voices to `pitch` (gliding with portamento), retriggering their
    /// envelopes in Mono; plays it afresh when nothing is held.
    fn retune(&mut self, pitch: u8, velocity: f32, retrigger: bool) {
        if !self.voices.iter().any(|v| v.held) {
            self.voice_on(pitch, velocity);
            return;
        }
        self.clock += 1;
        for v in self.voices.iter_mut().filter(|v| v.held) {
            v.pitch = pitch;
            v.glide.set_target(pitch as f32);
            v.age = self.clock;
            if retrigger {
                v.velocity = velocity.clamp(0.0, 1.0);
                v.env.gate_on();
                v.gate.gate_on();
            }
        }
        self.last_pitch = Some(pitch);
    }

    /// A key (or an arpeggio step) goes down: Poly plays it on its own voices; Mono and
    /// Legato move the one sounding note to it.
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

    /// A key comes up: in Mono and Legato the note returns to the latest key still held.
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

impl Instrument for Poly {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "range" => self.range = (value.round().clamp(0.0, 2.0) - 1.0) * 12.0,
            "lfo_pitch" => self.lfo_pitch = value,
            "pwm" => self.pwm = value,
            "pwm_src" => self.pwm_src = value.round().clamp(0.0, 2.0) as u8,
            "saw" => self.saw = value >= 0.5,
            "pulse" => self.pulse = value >= 0.5,
            "sub" => self.sub = value,
            "noise" => self.noise = value,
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
            "attack" => self.adsr[0] = value,
            "decay" => self.adsr[1] = value,
            "sustain" => self.adsr[2] = value,
            "release" => self.adsr[3] = value,
            // The LFO ticks once per control period.
            "lfo_rate" => self.lfo.set_rate(value * CONTROL as f32, self.sr),
            "lfo_delay" => self.lfo_delay = value,
            "chorus" => self.chorus.set_mode(match value.round() as i32 {
                0 => JunoChorusMode::Off,
                2 => JunoChorusMode::II,
                3 => JunoChorusMode::Both,
                _ => JunoChorusMode::I,
            }),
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
                        // Notes played straight on the voices give way to the arpeggio.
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

    fn set_voice_limit(&mut self, limit: Option<usize>) -> bool {
        self.voice_limit = limit.map_or(VOICES, |n| n.clamp(1, VOICES));
        true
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
            let wheel_semis = self.wheels.tick();
            // The mod wheel also opens the filter, up to half an octave.
            let wheel_open = self.wheels.wheel() * 0.5;
            self.lfo_time += len as f32 / self.sr;

            // Mid (L+R)/2 and side (L-R)/2 of the voice sum: the chorus takes the mid, the
            // side carries the pan of stacked unison voices (zero without unison).
            let mut buf = [0.0f32; CONTROL];
            let mut side = [0.0f32; CONTROL];
            let env_sign = if self.env_neg { -1.0 } else { 1.0 };
            let vca_gate = self.vca_gate;
            // Control rate first, per voice; then the audio-rate loop runs every sounding
            // voice side by side, one sample at a time (see `Lanes`).
            let mut lanes = Lanes::default();
            for (vi, v) in self.voices.iter_mut().enumerate() {
                let latency = (BLEP_LATENCY + v.os.latency()).min(VCA_DELAY_MAX);
                let active = if vca_gate {
                    v.gate.is_active()
                } else {
                    v.env.is_active()
                };
                if !active {
                    continue;
                }
                // Control-rate modulation.
                let pitch = v.glide.next();
                let lfo_semis = lfo * self.lfo_pitch * self.lfo_pitch * 3.0;
                let unison_semis = v.uni_pos * self.detune * 0.01;
                let hz = midi_to_hz(
                    pitch + self.range + v.drift + unison_semis + lfo_semis + wheel_semis,
                );
                v.dco.set_freq(hz, self.sr);
                let pwm_mod = match self.pwm_src {
                    0 => 0.5 + 0.5 * lfo,
                    2 => v.env_value,
                    _ => 1.0,
                };
                v.dco.pw = (0.5 - 0.45 * self.pwm * pwm_mod).clamp(0.05, 0.5);
                let octaves = env_sign * self.env_amt * v.env_value * 7.0
                    + self.vcf_lfo * lfo * 2.5
                    + self.key_follow * (pitch - 60.0) / 12.0
                    - self.vel_filter * VEL_FILTER_OCT * (1.0 - v.velocity)
                    + wheel_open;
                // At the oversampled rate, with the cutoff capped as at the base rate.
                let fc = (self.cutoff * octaves.exp2()).min(self.sr * 0.45);
                v.filter.set(fc, self.resonance, 2.0 * self.sr);
                let amp = (1.0 - self.vel_sens * (1.0 - v.velocity)) * self.level * MIX;
                // Equal-power pan, unity on both sides at the centre.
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

                lanes.push(vi, mid_amp, side_amp, v.env_value, latency);
            }
            // Each voice's oversampled filter is a long chain of dependent steps; running the
            // voices side by side lets the CPU overlap them. Per voice the arithmetic is
            // unchanged, and each sample still sums the voices in voice order, so the output is
            // the same.
            let (sub_level, use_saw, use_pulse, noise) =
                (self.sub, self.saw, self.pulse, self.noise);
            for (out, out_side) in buf.iter_mut().zip(side.iter_mut()).take(len) {
                for k in 0..lanes.n {
                    let v = &mut self.voices[lanes.voice[k]];
                    let latency = lanes.latency[k];
                    let e = v.env.next();
                    lanes.env[k] = e;
                    let g = if vca_gate { v.gate.next() } else { e };
                    let o = v.dco.next();
                    let sub = v.sub.push(if v.sub_low { -1.0 } else { 1.0 });
                    if let Some(past) = o.wrapped {
                        v.sub_low = !v.sub_low;
                        v.sub.step(past, if v.sub_low { -2.0 } else { 2.0 });
                    }
                    let mut x = sub * sub_level;
                    if use_saw {
                        x += o.saw;
                    }
                    if use_pulse {
                        x += o.pulse;
                    }
                    if noise > 0.0 {
                        x += v.white() * noise;
                    }
                    let filter = &mut v.filter;
                    let y = v.os.process(x, |x| filter.process(x));
                    // The gain from `latency` samples ago, in time with `y`.
                    v.vca_delay[v.vca_pos] = g;
                    v.vca_pos = (v.vca_pos + 1) % latency;
                    let y = y * v.vca_delay[v.vca_pos];
                    *out += y * lanes.mid[k];
                    *out_side += y * lanes.side[k];
                }
            }
            for k in 0..lanes.n {
                self.voices[lanes.voice[k]].env_value = lanes.env[k];
            }

            // The chorus mixes its dry signal at 0.6 beside the wet; the side matches its power.
            let side_gain = if self.chorus.mode() == JunoChorusMode::Off {
                1.0
            } else {
                0.85
            };
            for (i, (&x, &sd)) in buf.iter().zip(&side).take(len).enumerate() {
                let (x, sd) = match self.hpf_mode {
                    0 => (
                        x + 0.7 * self.boost.lowpass(x),
                        sd + 0.7 * self.boost_side.lowpass(sd),
                    ),
                    1 => (x, sd),
                    _ => (self.hpf.highpass(x), self.hpf_side.highpass(sd)),
                };
                let (x, sd) = (self.dc.process(x), self.dc_side.process(sd));
                let (l, r) = self.chorus.process(x);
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
        name: "Brass Section",
        tags: &["brass", "80s", "bright", "poly"],
        params: &[
            ("cutoff", 550.0),
            ("resonance", 0.15),
            ("env_amt", 0.55),
            ("attack", 0.06),
            ("decay", 0.6),
            ("sustain", 0.6),
            ("release", 0.3),
            ("chorus", 1.0),
        ],
    },
    Preset {
        name: "Lush Strings",
        tags: &["strings", "pad", "80s", "warm", "wide"],
        params: &[
            ("pulse", 1.0),
            ("pwm", 0.6),
            ("pwm_src", 0.0),
            ("lfo_rate", 0.8),
            ("cutoff", 3_500.0),
            ("env_amt", 0.1),
            ("hpf", 2.0),
            ("attack", 0.6),
            ("decay", 2.0),
            ("sustain", 0.9),
            ("release", 1.2),
            ("chorus", 2.0),
        ],
    },
    Preset {
        name: "Juno Bass",
        tags: &["bass", "80s", "warm", "classic"],
        params: &[
            ("range", 0.0),
            ("saw", 0.0),
            ("pulse", 1.0),
            ("pwm", 0.3),
            ("sub", 1.0),
            ("cutoff", 380.0),
            ("resonance", 0.25),
            ("env_amt", 0.45),
            ("key_follow", 0.3),
            ("attack", 0.001),
            ("decay", 0.35),
            ("sustain", 0.2),
            ("release", 0.1),
            ("vel_sens", 0.5),
            ("chorus", 0.0),
            ("level", 0.38),
            ("gain", 1.0),
        ],
    },
    Preset {
        name: "Hoover",
        tags: &["lead", "rave", "90s", "bright", "wide"],
        params: &[
            ("range", 0.0),
            ("pulse", 1.0),
            ("pwm", 0.9),
            ("pwm_src", 2.0),
            ("sub", 0.6),
            ("lfo_pitch", 0.25),
            ("lfo_rate", 5.5),
            ("cutoff", 2_500.0),
            ("resonance", 0.2),
            ("env_amt", 0.25),
            ("attack", 0.05),
            ("decay", 0.8),
            ("sustain", 0.5),
            ("release", 0.4),
            ("chorus", 3.0),
            ("level", 0.55),
        ],
    },
    Preset {
        name: "Glass Pluck",
        tags: &["pluck", "keys", "80s", "bright"],
        params: &[
            ("saw", 0.0),
            ("pulse", 1.0),
            ("pwm", 0.4),
            ("cutoff", 700.0),
            ("resonance", 0.5),
            ("env_amt", 0.6),
            ("attack", 0.001),
            ("decay", 0.45),
            ("sustain", 0.0),
            ("release", 0.4),
            ("chorus", 1.0),
            ("gain", 1.0),
        ],
    },
    Preset {
        name: "Poly Lead",
        tags: &["lead", "80s", "bright", "vibrato"],
        params: &[
            ("pulse", 1.0),
            ("pwm", 0.25),
            ("lfo_pitch", 0.3),
            ("lfo_rate", 5.8),
            ("lfo_delay", 0.8),
            ("cutoff", 2_200.0),
            ("resonance", 0.3),
            ("env_amt", 0.2),
            ("attack", 0.01),
            ("decay", 1.0),
            ("sustain", 0.8),
            ("release", 0.35),
            ("chorus", 1.0),
        ],
    },
    Preset {
        name: "Warm Keys",
        tags: &["keys", "warm", "soft", "80s"],
        params: &[
            ("saw", 0.0),
            ("pulse", 1.0),
            ("pwm", 0.5),
            ("sub", 0.3),
            ("cutoff", 1_000.0),
            ("env_amt", 0.35),
            ("vel_sens", 0.6),
            ("attack", 0.003),
            ("decay", 1.4),
            ("sustain", 0.3),
            ("release", 0.5),
            ("chorus", 2.0),
            ("level", 0.65),
        ],
    },
    Preset {
        name: "Sweep Pad",
        tags: &["pad", "sweep", "dark", "wide"],
        params: &[
            ("pulse", 1.0),
            ("pwm", 0.5),
            ("pwm_src", 0.0),
            ("lfo_rate", 0.18),
            ("cutoff", 380.0),
            ("resonance", 0.6),
            ("env_amt", 0.15),
            ("vcf_lfo", 0.6),
            ("attack", 1.5),
            ("decay", 3.0),
            ("sustain", 0.8),
            ("release", 2.0),
            ("chorus", 2.0),
            ("gain", 2.0),
        ],
    },
    Preset {
        name: "Choir Pad",
        tags: &["pad", "choir", "soft", "airy"],
        params: &[
            ("saw", 0.0),
            ("pulse", 1.0),
            ("pwm", 0.7),
            ("pwm_src", 0.0),
            ("lfo_rate", 0.6),
            ("noise", 0.08),
            ("hpf", 3.0),
            ("cutoff", 1_800.0),
            ("resonance", 0.35),
            ("env_amt", 0.0),
            ("attack", 0.9),
            ("decay", 2.0),
            ("sustain", 1.0),
            ("release", 1.5),
            ("chorus", 2.0),
        ],
    },
    Preset {
        name: "Square Organ",
        tags: &["organ", "keys", "gate"],
        params: &[
            ("saw", 0.0),
            ("pulse", 1.0),
            ("sub", 0.7),
            ("cutoff", 4_500.0),
            ("env_amt", 0.0),
            ("vca_mode", 1.0),
            ("vel_sens", 0.0),
            ("chorus", 3.0),
            ("level", 0.7),
            ("gain", -3.0),
        ],
    },
    Preset {
        name: "House Stab",
        tags: &["stab", "house", "chord", "90s"],
        params: &[
            ("pulse", 1.0),
            ("pwm", 0.2),
            ("cutoff", 1_300.0),
            ("resonance", 0.4),
            ("env_amt", 0.35),
            ("attack", 0.001),
            ("decay", 0.25),
            ("sustain", 0.0),
            ("release", 0.2),
            ("chorus", 2.0),
            ("gain", 5.5),
        ],
    },
    Preset {
        name: "Wind Noise",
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
            ("attack", 1.0),
            ("sustain", 1.0),
            ("release", 2.5),
            ("chorus", 1.0),
        ],
    },
    Preset {
        name: "Acid Saw Bass",
        tags: &["bass", "acid", "resonant", "bright"],
        params: &[
            ("range", 0.0),
            ("cutoff", 260.0),
            ("resonance", 0.75),
            ("env_amt", 0.6),
            ("key_follow", 0.2),
            ("attack", 0.001),
            ("decay", 0.22),
            ("sustain", 0.1),
            ("release", 0.08),
            ("vel_sens", 0.6),
            ("chorus", 0.0),
            ("level", 0.65),
            ("gain", 1.0),
        ],
    },
    Preset {
        name: "Fat Unison Pad",
        tags: &["pad", "warm", "analog", "wide"],
        params: &[
            ("pulse", 1.0),
            ("pwm", 0.35),
            ("pwm_src", 0.0),
            ("lfo_rate", 0.4),
            ("sub", 0.5),
            ("drift", 0.8),
            ("unison", 2.0),
            ("detune", 12.0),
            ("spread", 0.7),
            ("hpf", 0.0),
            ("cutoff", 1_400.0),
            ("resonance", 0.15),
            ("env_amt", 0.2),
            ("attack", 0.4),
            ("decay", 2.5),
            ("sustain", 0.85),
            ("release", 1.6),
            ("chorus", 1.0),
            ("level", 0.6),
        ],
    },
    Preset {
        name: "Unison Lead",
        tags: &["lead", "wide", "80s", "unison"],
        params: &[
            ("pulse", 1.0),
            ("pwm", 0.3),
            ("unison", 4.0),
            ("detune", 18.0),
            ("spread", 0.8),
            ("lfo_pitch", 0.2),
            ("lfo_rate", 5.5),
            ("lfo_delay", 0.6),
            ("cutoff", 2_400.0),
            ("resonance", 0.25),
            ("env_amt", 0.25),
            ("attack", 0.005),
            ("decay", 0.9),
            ("sustain", 0.75),
            ("release", 0.3),
            ("chorus", 1.0),
            ("level", 0.6),
        ],
    },
    Preset {
        name: "Huge Unison Brass",
        tags: &["brass", "pad", "wide", "80s", "unison"],
        params: &[
            ("sub", 0.3),
            ("unison", 3.0),
            ("detune", 25.0),
            ("spread", 1.0),
            ("drift", 0.5),
            ("cutoff", 650.0),
            ("resonance", 0.15),
            ("env_amt", 0.5),
            ("attack", 0.08),
            ("decay", 0.8),
            ("sustain", 0.7),
            ("release", 0.5),
            ("chorus", 2.0),
            ("level", 0.6),
        ],
    },
    Preset {
        name: "Saw Arp Pluck",
        tags: &["pluck", "arp", "80s", "bright"],
        params: &[
            ("cutoff", 600.0),
            ("resonance", 0.35),
            ("env_amt", 0.55),
            ("attack", 0.001),
            ("decay", 0.5),
            ("sustain", 0.0),
            ("release", 0.15),
            ("chorus", 1.0),
            ("gain", 4.5),
        ],
    },
    Preset {
        name: "Soft Square Keys",
        tags: &["keys", "soft", "80s"],
        params: &[
            ("saw", 0.0),
            ("pulse", 1.0),
            ("pwm", 0.0),
            ("cutoff", 1_200.0),
            ("env_amt", 0.35),
            ("key_follow", 0.6),
            ("attack", 0.002),
            ("decay", 1.2),
            ("sustain", 0.25),
            ("release", 0.5),
            ("chorus", 1.0),
            ("gain", -0.5),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Poly::new(48_000.0);
        s.note_on(60, 1.0);
        let (mut l, mut r) = (vec![0.0; 9_600], vec![0.0; 9_600]);
        s.render(&mut l, &mut r);
        let p = peak(&l).max(peak(&r));
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        assert!(p > 0.1 && p < 0.8, "peak {p}");
        s.note_off(60);
        for _ in 0..10 {
            l.fill(0.0);
            r.fill(0.0);
            s.render(&mut l, &mut r);
        }
        assert!(peak(&l) < 1e-3 && peak(&r) < 1e-3);
    }

    fn render_secs(s: &mut Poly, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        s.render(&mut l, &mut r);
        (l, r)
    }

    fn sounding(s: &Poly) -> usize {
        s.voices.iter().filter(|v| s.voice_active(v)).count()
    }

    #[test]
    fn a_live_voice_limit_caps_the_notes_sounding() {
        let mut s = Poly::new(48_000.0);
        s.set_voice_limit(Some(4));
        for pitch in 60..68 {
            s.note_on(pitch, 0.8);
        }
        render_secs(&mut s, 256);
        assert_eq!(sounding(&s), 4);
    }

    #[test]
    fn a_held_key_above_a_lowered_cap_retriggers_its_own_voice() {
        let mut s = Poly::new(48_000.0);
        for pitch in 60..68 {
            s.note_on(pitch, 0.8);
        }
        render_secs(&mut s, 256);
        s.set_voice_limit(Some(4));
        s.note_on(66, 0.8);
        assert_eq!(
            s.voices.iter().filter(|v| v.held && v.pitch == 66).count(),
            1
        );
        assert_eq!(s.voices.iter().filter(|v| v.held).count(), 8);
    }

    #[test]
    fn a_cap_lowered_while_notes_sound_steals_the_oldest_note() {
        let mut s = Poly::new(48_000.0);
        for pitch in 60..68 {
            s.note_on(pitch, 0.8);
        }
        render_secs(&mut s, 256);
        s.set_voice_limit(Some(4));
        s.note_on(68, 0.8);
        // The oldest held note, 60, gives its voice up; the others keep theirs.
        assert!(!s.voices.iter().any(|v| v.held && v.pitch == 60));
        assert_eq!(
            s.voices.iter().filter(|v| v.held && v.pitch == 68).count(),
            1
        );
        assert_eq!(s.voices.iter().filter(|v| v.held).count(), 8);
    }

    #[test]
    fn unison_spread_widens_the_image_and_releases() {
        let mut s = Poly::new(48_000.0);
        s.set_param("chorus", 0.0);
        s.set_param("unison", 3.0);
        s.set_param("detune", 20.0);
        s.set_param("spread", 1.0);
        for pitch in [48, 55, 60, 64, 67] {
            s.note_on(pitch, 1.0);
        }
        let (l, r) = render_secs(&mut s, 24_000);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        let p = peak(&l).max(peak(&r));
        assert!(p > 0.05 && p < 1.0, "peak {p}");
        let diff = l
            .iter()
            .zip(&r)
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(diff > 0.02, "L and R should differ, max diff {diff}");
        for pitch in [48, 55, 60, 64, 67] {
            s.note_off(pitch);
        }
        let (l, r) = render_secs(&mut s, 48_000);
        assert!(peak(&l[40_000..]) < 1e-3 && peak(&r[40_000..]) < 1e-3);
        assert_eq!(sounding(&s), 0);
    }

    #[test]
    fn without_unison_or_spread_the_dry_image_stays_mono() {
        for (unison, spread) in [(1.0, 1.0), (3.0, 0.0)] {
            let mut s = Poly::new(48_000.0);
            s.set_param("chorus", 0.0);
            s.set_param("unison", unison);
            s.set_param("spread", spread);
            s.note_on(60, 1.0);
            let (l, r) = render_secs(&mut s, 4_800);
            assert!(peak(&l) > 0.05);
            assert_eq!(l, r, "unison {unison}, spread {spread}");
        }
    }

    #[test]
    fn unison_voice_accounting_when_the_pool_fills() {
        let mut s = Poly::new(48_000.0);
        s.set_param("unison", 4.0);
        s.note_on(60, 1.0);
        s.note_on(64, 1.0);
        render_secs(&mut s, 480);
        assert_eq!(sounding(&s), VOICES);
        assert_eq!(s.voices.iter().filter(|v| v.pitch == 60).count(), 4);
        // Same note again retriggers its own stack, no extra voices.
        s.note_on(64, 1.0);
        assert_eq!(s.voices.iter().filter(|v| v.pitch == 64).count(), 4);
        assert_eq!(s.voices.iter().filter(|v| v.pitch == 60).count(), 4);
        // A third note steals the oldest note's whole stack.
        s.note_on(67, 1.0);
        assert_eq!(s.voices.iter().filter(|v| v.pitch == 67).count(), 4);
        assert_eq!(s.voices.iter().filter(|v| v.pitch == 64).count(), 4);
        // Releasing a note releases every voice of it.
        s.note_off(67);
        assert!(s.voices.iter().filter(|v| v.pitch == 67).all(|v| !v.held));
        assert_eq!(s.voices.iter().filter(|v| v.held).count(), 4);
        s.note_off(64);
        let (l, r) = render_secs(&mut s, 48_000);
        assert!(peak(&l[40_000..]) < 1e-3 && peak(&r[40_000..]) < 1e-3);
        assert_eq!(sounding(&s), 0);
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = Poly::new(48_000.0);
        s.set_param("chorus", 0.0);
        s.set_param("drift", 0.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.8);
    }

    #[test]
    fn presets_are_valid_and_a_chord_stays_in_range() {
        assert!((10..=32).contains(&PRESETS.len()));
        for preset in PRESETS {
            let mut s = Poly::new(48_000.0);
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
            let p = peak(&l).max(peak(&r));
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", preset.name);
            assert!(p > 0.005 && p < 1.0, "{}: peak {p}", preset.name);
        }
    }

    #[test]
    fn the_arpeggiator_plays_held_keys_one_at_a_time_and_stops_on_release() {
        let mut s = Poly::new(48_000.0);
        s.set_param("arp", 1.0);
        s.set_param("release", 0.01);
        s.set_tempo(120.0);
        for p in [60, 64, 67] {
            s.note_on(p, 1.0);
        }
        // 1/16 at 120 bpm = 6000 samples: within each step only that step's key is held.
        let mut held = Vec::new();
        for _ in 0..6 {
            let (l, _) = render_secs(&mut s, 6_000);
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
        render_secs(&mut s, 4_800);
        assert_eq!(sounding(&s), 0);
        // Switched off, notes play straight on the voices again.
        s.set_param("arp", 0.0);
        s.note_on(60, 1.0);
        s.note_on(64, 1.0);
        render_secs(&mut s, 480);
        assert_eq!(s.voices.iter().filter(|v| v.held).count(), 2);
    }

    fn held(s: &Poly) -> Vec<u8> {
        s.voices
            .iter()
            .filter(|v| v.held)
            .map(|v| v.pitch)
            .collect()
    }

    #[test]
    fn mono_and_legato_play_one_note_and_return_to_held_keys() {
        for mode in [1.0, 2.0] {
            let mut s = Poly::new(48_000.0);
            s.set_param("voice_mode", mode);
            s.set_param("release", 0.01);
            s.note_on(60, 1.0);
            s.note_on(64, 1.0);
            s.note_on(67, 1.0);
            let (l, _) = render_secs(&mut s, 4_800);
            assert!(peak(&l) > 0.01 && peak(&l) < 1.0);
            assert_eq!(held(&s), [67]);
            assert_eq!(sounding(&s), 1, "mode {mode}");
            // Releasing the top key goes back to the latest key still held.
            s.note_off(67);
            assert_eq!(held(&s), [64]);
            s.note_off(60);
            assert_eq!(held(&s), [64]);
            s.note_off(64);
            assert!(held(&s).is_empty());
            render_secs(&mut s, 4_800);
            assert_eq!(sounding(&s), 0);
        }
    }

    #[test]
    fn portamento_glides_from_the_last_note() {
        let mut s = Poly::new(48_000.0);
        s.set_param("voice_mode", 2.0);
        s.set_param("portamento", 0.1);
        s.note_on(48, 1.0);
        render_secs(&mut s, 480);
        s.note_on(60, 1.0);
        // Half way through the glide the voice sits between the two notes; at its end, on the
        // new one.
        render_secs(&mut s, 2_400);
        let v = s.voices.iter().find(|v| v.held).unwrap();
        let mid = v.glide.value();
        assert!(mid > 50.0 && mid < 58.0, "{mid}");
        render_secs(&mut s, 4_800);
        let v = s.voices.iter().find(|v| v.held).unwrap();
        assert_eq!(v.glide.value(), 60.0);
        // Without portamento a new note jumps.
        s.set_param("portamento", 0.0);
        s.note_on(72, 1.0);
        render_secs(&mut s, 16);
        assert_eq!(
            s.voices.iter().find(|v| v.held).unwrap().glide.value(),
            72.0
        );
    }

    #[test]
    fn velocity_to_filter_darkens_soft_notes() {
        // High-frequency content: the energy of the first difference of the output.
        let bright = |vel_filter: f32, velocity: f32| {
            let mut s = Poly::new(48_000.0);
            s.set_param("vel_filter", vel_filter);
            s.set_param("vel_sens", 0.0);
            s.set_param("chorus", 0.0);
            s.note_on(48, velocity);
            let (l, _) = render_secs(&mut s, 12_000);
            let diff: f32 = l.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
            let level: f32 = l.iter().map(|x| x * x).sum();
            assert!(l.iter().all(|x| x.is_finite() && x.abs() < 1.0));
            diff / level
        };
        // Off by default: velocity leaves the tone alone.
        assert!((bright(0.0, 0.2) / bright(0.0, 1.0) - 1.0).abs() < 0.05);
        // On: full velocity is as set, soft notes are darker.
        assert!((bright(1.0, 1.0) / bright(0.0, 1.0) - 1.0).abs() < 0.05);
        assert!(bright(1.0, 0.2) < 0.5 * bright(1.0, 1.0));
    }
}
