//! Commodore 64 SID-style synth: three oscillators per voice (triangle, saw, pulse, noise and
//! the combined waves), ring modulation and hard sync from the previous oscillator, the SID's
//! nibble-valued ADSR rates, a 12 dB multimode filter with per-oscillator routing and the
//! 6581's darker, driven character or the cleaner 8580, PWM LFO, vibrato, the tracker
//! arpeggio that made C64 chords (chord shapes or the held keys, direction, octave range, Hz or
//! frames), mono/legato play and portamento stepped in the SID's 16-bit frequency register.

use crate::chipseq::{
    Arp, ArpState, Glide, HeldNotes, VoiceMode, P_ARP_DIR, P_ARP_FRAMES, P_ARP_MODE, P_ARP_OCTAVES,
    P_ARP_RETRIG, P_ARP_SYNC, P_GLIDE, P_GLIDE_MODE, VOICE_MODES,
};
use studio_device::{DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit};
use studio_dsp::sid_osc::{NOISE, PULSE, SAW, TRI};
use studio_dsp::{Adsr, DcBlocker, Oversampler, SidOsc, Svf, TAU};

const WAVES: [&str; 8] = [
    "Off",
    "Triangle",
    "Saw",
    "Pulse",
    "Noise",
    "Saw + Tri",
    "Pulse + Tri",
    "Pulse + Saw",
];
const WAVE_BITS: [u8; 8] = [
    0,
    TRI,
    SAW,
    PULSE,
    NOISE,
    SAW | TRI,
    PULSE | TRI,
    PULSE | SAW,
];

macro_rules! sid_params {
    ($($n:literal $g:literal $wave:literal $level:literal),* ; $($extra:expr),* $(,)?) => {
        &[
            $(
                ParamInfo::choice(concat!("osc", $n, "_wave"), "Wave", &WAVES, $wave).group($g),
                ParamInfo::new(concat!("osc", $n, "_pw"), "Pulse Width", 0.0, 1.0, 0.5, Unit::Normal)
                    .group($g),
                ParamInfo::new(concat!("osc", $n, "_coarse"), "Coarse", -24.0, 24.0, 0.0, Unit::Semitones)
                    .group($g),
                ParamInfo::new(concat!("osc", $n, "_fine"), "Fine", -50.0, 50.0, 0.0, Unit::Cents)
                    .group($g),
                ParamInfo::new(concat!("osc", $n, "_level"), "Level", 0.0, 1.0, $level, Unit::Normal)
                    .group($g),
                ParamInfo::new(concat!("osc", $n, "_ring"), "Ring Mod", 0.0, 1.0, 0.0, Unit::Toggle)
                    .group($g),
                ParamInfo::new(concat!("osc", $n, "_sync"), "Sync", 0.0, 1.0, 0.0, Unit::Toggle)
                    .group($g),
                ParamInfo::new(concat!("osc", $n, "_filter"), "To Filter", 0.0, 1.0, 1.0, Unit::Toggle)
                    .group($g),
            )*
            $($extra),*
        ]
    };
}

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.sid",
    name: "SID 6581",
    role: DeviceRole::Instrument,
    category: "Chip",
    description: "C64 SID-style synth: 3 oscillators (tri/saw/pulse/noise, combined waves) with \
                  ring mod and sync, SID ADSR rates (0-15), 12 dB multimode filter, 6581/8580 \
                  models, PWM, vibrato, chord or held-key arpeggio, poly/mono/legato and a \
                  register-stepped glide. Osc 1 is modulated by osc 3.",
    params: sid_params!(
        "1" "Osc 1" 3 1.0, "2" "Osc 2" 2 0.0, "3" "Osc 3" 1 0.0;
        ParamInfo::choice("model", "Model", &["6581", "8580"], 0).group("Filter"),
        ParamInfo::choice("filter_mode", "Mode", &["Low-pass", "Band-pass", "High-pass", "Notch"], 0)
            .group("Filter"),
        ParamInfo::new("cutoff", "Cutoff", 30.0, 12_000.0, 3_000.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.3, Unit::Normal).group("Filter"),
        ParamInfo::new("env_amount", "Env Amount", -6.0, 6.0, 0.0, Unit::Generic).group("Filter"),
        ParamInfo::new("attack", "Attack", 0.0, 15.0, 0.0, Unit::Generic).group("ADSR"),
        ParamInfo::new("decay", "Decay", 0.0, 15.0, 9.0, Unit::Generic).group("ADSR"),
        ParamInfo::new("sustain", "Sustain", 0.0, 15.0, 10.0, Unit::Generic).group("ADSR"),
        ParamInfo::new("release", "Release", 0.0, 15.0, 6.0, Unit::Generic).group("ADSR"),
        ParamInfo::new("pwm_rate", "PWM Rate", 0.05, 10.0, 0.5, Unit::Hz).group("Modulation"),
        ParamInfo::new("pwm_depth", "PWM Depth", 0.0, 0.45, 0.0, Unit::Normal).group("Modulation"),
        ParamInfo::new("vib_depth", "Vibrato", 0.0, 2.0, 0.0, Unit::Semitones).group("Modulation"),
        ParamInfo::new("vib_rate", "Vibrato Rate", 0.5, 12.0, 6.0, Unit::Hz).group("Modulation"),
        ParamInfo::choice(
            "arp",
            "Arpeggio",
            &["Off", "Major", "Minor", "Octave", "Maj7", "Min7", "Power", "Dom7", "Sus4", "Dim"],
            0,
        )
        .group("Arp"),
        ParamInfo::new("arp_rate", "Arp Rate", 1.0, 60.0, 50.0, Unit::Hz).group("Arp"),
        ParamInfo::new("voices", "Voices", 1.0, 8.0, 3.0, Unit::Generic),
        ParamInfo::choice("voice_mode", "Voice Mode", VOICE_MODES, 0),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, -6.0, Unit::Db),
        P_GLIDE,
        P_GLIDE_MODE,
        P_ARP_MODE,
        P_ARP_DIR,
        P_ARP_OCTAVES,
        P_ARP_SYNC,
        P_ARP_FRAMES,
        P_ARP_RETRIG,
    ),
};

/// SID attack times per nibble (seconds); decay and release take three times as long.
const ATTACK: [f32; 16] = [
    0.002, 0.008, 0.016, 0.024, 0.038, 0.056, 0.068, 0.08, 0.1, 0.25, 0.5, 0.8, 1.0, 3.0, 5.0, 8.0,
];
const ARPS: [&[f32]; 10] = [
    &[0.0],
    &[0.0, 4.0, 7.0],
    &[0.0, 3.0, 7.0],
    &[0.0, 12.0],
    &[0.0, 4.0, 7.0, 11.0],
    &[0.0, 3.0, 7.0, 10.0],
    &[0.0, 7.0, 12.0],
    &[0.0, 4.0, 7.0, 10.0],
    &[0.0, 5.0, 7.0],
    &[0.0, 3.0, 6.0],
];
/// The PAL C64's system clock: the SID's frequency register holds Hz * 2^24 / clock.
const SID_CLOCK: f32 = 985_248.0;
const REG_PER_HZ: f32 = 16_777_216.0 / SID_CLOCK;

/// A note's value in the SID's frequency register, the domain the glide slides in.
fn reg_of(pitch: u8) -> f32 {
    studio_device::midi_to_hz(pitch as f32) * REG_PER_HZ
}
const MAX_VOICES: usize = 8;
const CHUNK: usize = 32;

#[derive(Debug, Clone, Copy, Default)]
struct OscParams {
    wave: u8,
    pw: f32,
    coarse: f32,
    fine: f32,
    level: f32,
    ring: bool,
    sync: bool,
    filter: bool,
}

struct Voice {
    pitch: u8,
    vel: f32,
    age: u64,
    osc: [SidOsc; 3],
    filter: Svf,
    /// The C64's output coupling capacitor: combined waveforms and pulse carry an offset.
    dc: DcBlocker,
    /// The filter input stage saturates; 2x oversampled so its harmonics do not fold back.
    os: Oversampler,
    env: Adsr,
    last_env: f32,
    t: f32,
    /// The key is down (or, mono, some key still holds the voice).
    gate: bool,
    glide: Glide,
    arp: ArpState,
}

pub struct Sid {
    sr: f32,
    voices: Vec<Voice>,
    osc: [OscParams; 3],
    is_8580: bool,
    filter_mode: usize,
    cutoff: f32,
    resonance: f32,
    env_amount: f32,
    adsr: [f32; 4],
    pwm: (f32, f32),
    pwm_phase: f32,
    vib: (f32, f32),
    arp_shape: usize,
    arp: Arp,
    voice_mode: VoiceMode,
    glide_time: f32,
    glide_legato_only: bool,
    /// Keys down now, and the last non-empty set (the held-notes arp keeps it through release).
    held: HeldNotes,
    arp_notes: HeldNotes,
    last_pitch: Option<u8>,
    poly: usize,
    gain: f32,
    clock: u64,
}

impl Sid {
    pub fn new(sample_rate: f32) -> Self {
        let voices = (0..MAX_VOICES)
            .map(|i| Voice {
                pitch: 0,
                vel: 0.0,
                age: 0,
                osc: Default::default(),
                filter: Svf::default(),
                dc: DcBlocker::new(5.0, sample_rate),
                os: Oversampler::new(2),
                env: Adsr::default(),
                last_env: 0.0,
                t: 0.0,
                gate: false,
                glide: Glide::default(),
                arp: ArpState::new(i as u32),
            })
            .collect();
        let osc = |wave: u8, level: f32| OscParams {
            wave,
            pw: 0.5,
            coarse: 0.0,
            fine: 0.0,
            level,
            ring: false,
            sync: false,
            filter: true,
        };
        let mut s = Self {
            sr: sample_rate,
            voices,
            osc: [osc(PULSE, 1.0), osc(SAW, 0.0), osc(TRI, 0.0)],
            is_8580: false,
            filter_mode: 0,
            cutoff: 3_000.0,
            resonance: 0.3,
            env_amount: 0.0,
            adsr: [0.0, 9.0, 10.0, 6.0],
            pwm: (0.5, 0.0),
            pwm_phase: 0.0,
            vib: (0.0, 6.0),
            arp_shape: 0,
            arp: Arp::new(50.0),
            voice_mode: VoiceMode::Poly,
            glide_time: 0.0,
            glide_legato_only: false,
            held: HeldNotes::default(),
            arp_notes: HeldNotes::default(),
            last_pitch: None,
            poly: 3,
            gain: studio_device::db_to_gain(-6.0),
            clock: 0,
        };
        s.update_envs();
        s
    }

    /// Mono, Legato and the held-notes arpeggio all play on one voice.
    fn single_voice(&self) -> bool {
        self.voice_mode != VoiceMode::Poly || self.arp.held
    }

    fn update_envs(&mut self) {
        let nib = |x: f32| x.round().clamp(0.0, 15.0) as usize;
        let [a, d, s, r] = self.adsr;
        let (a, d, r) = (ATTACK[nib(a)], 3.0 * ATTACK[nib(d)], 3.0 * ATTACK[nib(r)]);
        let s = nib(s) as f32 / 15.0;
        for v in &mut self.voices {
            v.env.set(a, d, s, r, self.sr);
        }
    }
}

impl Instrument for Sid {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let i = value.round().max(0.0) as usize;
        if let Some(rest) = id.strip_prefix("osc") {
            let n = match rest.as_bytes().first() {
                Some(b'1') => 0,
                Some(b'2') => 1,
                Some(b'3') => 2,
                _ => return,
            };
            let o = &mut self.osc[n];
            match &rest[1..] {
                "_wave" => o.wave = WAVE_BITS[i.min(WAVE_BITS.len() - 1)],
                "_pw" => o.pw = value,
                "_coarse" => o.coarse = value.round(),
                "_fine" => o.fine = value / 100.0,
                "_level" => o.level = value,
                "_ring" => o.ring = value >= 0.5,
                "_sync" => o.sync = value >= 0.5,
                "_filter" => o.filter = value >= 0.5,
                _ => {}
            }
            return;
        }
        match id {
            "model" => self.is_8580 = i == 1,
            "filter_mode" => self.filter_mode = i.min(3),
            "cutoff" => self.cutoff = value,
            "resonance" => self.resonance = value,
            "env_amount" => self.env_amount = value,
            "attack" => self.adsr[0] = value,
            "decay" => self.adsr[1] = value,
            "sustain" => self.adsr[2] = value,
            "release" => self.adsr[3] = value,
            "pwm_rate" => self.pwm.0 = value,
            "pwm_depth" => self.pwm.1 = value,
            "vib_depth" => self.vib.0 = value,
            "vib_rate" => self.vib.1 = value,
            "arp" => self.arp_shape = i.min(ARPS.len() - 1),
            "voices" => self.poly = i.clamp(1, MAX_VOICES),
            "voice_mode" => self.voice_mode = VoiceMode::from_index(i),
            "glide" => self.glide_time = value.max(0.0),
            "glide_mode" => self.glide_legato_only = i == 1,
            id if self.arp.set_param(id, value) => {}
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
        let n = self.poly;
        let i = if single {
            0
        } else {
            self.voices[..n]
                .iter()
                .position(|v| !v.env.is_active())
                .unwrap_or_else(|| (0..n).min_by_key(|&i| self.voices[i].age).unwrap_or(0))
        };
        let target = reg_of(pitch);
        let from = self.last_pitch.map(reg_of);
        let glide = self.glide_time > 0.0 && (!self.glide_legato_only || was_held);
        let glide_time = self.glide_time;
        let legato = self.voice_mode == VoiceMode::Legato;
        let retrig = self.arp.retrig;
        self.last_pitch = Some(pitch);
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
        v.age = self.clock;
        if retrig {
            v.arp.reset();
        }
        if legato && was_held && v.gate {
            // Legato: no new gate, so the envelope and oscillators carry on.
            return;
        }
        v.vel = velocity;
        v.t = 0.0;
        v.gate = true;
        if !active {
            for o in &mut v.osc {
                o.reset();
            }
            v.filter.reset();
        }
        v.env.gate_on();
    }

    fn note_off(&mut self, pitch: u8) {
        let was_top = self.held.last() == Some(pitch);
        if !self.held.remove(pitch) || !self.single_voice() {
            if !self.held.is_empty() {
                self.arp_notes = self.held;
            }
            // Poly, or a key not held (e.g. after all_notes_off): release whatever plays it.
            for v in self.voices.iter_mut().filter(|v| v.pitch == pitch) {
                v.gate = false;
                v.env.gate_off();
            }
            return;
        }
        let Some(top) = self.held.last() else {
            for v in &mut self.voices {
                v.gate = false;
                v.env.gate_off();
            }
            return;
        };
        self.arp_notes = self.held;
        if !was_top {
            return;
        }
        // Last-note priority: fall back to the newest key still down, gliding there if on.
        let target = reg_of(top);
        let (glide_time, mono) = (self.glide_time, self.voice_mode == VoiceMode::Mono);
        self.last_pitch = Some(top);
        let v = &mut self.voices[0];
        if glide_time > 0.0 {
            v.glide.start(v.glide.current(), target, glide_time);
        } else {
            v.glide.jump(target);
        }
        v.pitch = top;
        if mono && v.gate {
            // Mono re-gates the voice on the returning key.
            v.t = 0.0;
            v.env.gate_on();
        }
    }

    fn all_notes_off(&mut self) {
        self.held.clear();
        for v in &mut self.voices {
            v.gate = false;
            v.env.gate_off();
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let sr = self.sr;
        let shape = ARPS[self.arp_shape];
        let held = self.arp_notes.sorted();
        // The 6581 filter tops out lower and its input stage saturates.
        let (cut_max, drive): (f32, f32) = if self.is_8580 {
            (12_000.0, 1.0)
        } else {
            (8_000.0, 1.6)
        };
        let res = self.resonance * if self.is_8580 { 0.9 } else { 0.8 };
        for (l, r) in left.chunks_mut(CHUNK).zip(right.chunks_mut(CHUNK)) {
            let n = l.len();
            let dt = n as f32 / sr;
            self.pwm_phase = (self.pwm_phase + self.pwm.0 * dt).fract();
            let pwm = self.pwm.1 * (TAU * self.pwm_phase).sin();
            for v in self.voices.iter_mut().filter(|v| v.env.is_active()) {
                v.t += dt;
                self.arp.advance(&mut v.arp, dt, shape.len(), held.len());
                v.glide.tick(dt);
                // The base pitch as the register holds it; arp, vibrato and tuning ride on top.
                let base_hz = v.glide.value(true) / REG_PER_HZ;
                let vib = self.vib.0 * (TAU * self.vib.1 * v.t).sin();
                let offset = self.arp.offset(&v.arp, shape, held, v.pitch) + vib;
                for (o, p) in v.osc.iter_mut().zip(&self.osc) {
                    o.wave = p.wave;
                    o.pulse_width = (p.pw + pwm).clamp(0.0, 1.0);
                    o.ring = p.ring;
                    o.sync = p.sync;
                    o.set_freq(base_hz * ((offset + p.coarse + p.fine) / 12.0).exp2(), sr);
                }
                let cutoff = (self.cutoff * 2f32.powf(self.env_amount * v.last_env)).min(cut_max);
                v.filter.set(cutoff, res, sr);
                for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                    let rose = [v.osc[0].step(), v.osc[1].step(), v.osc[2].step()];
                    // Osc 1 is modulated by osc 3, osc 2 by osc 1, osc 3 by osc 2.
                    let msb = [v.osc[2].msb(), v.osc[0].msb(), v.osc[1].msb()];
                    let (mut wet, mut dry) = (0.0, 0.0);
                    for k in 0..3 {
                        let p = &self.osc[k];
                        if p.level <= 0.0 || p.wave == 0 {
                            continue;
                        }
                        let m = (k + 2) % 3;
                        if p.sync && rose[m] {
                            let past = v.osc[m].rise_past();
                            v.osc[k].sync(past);
                        }
                        let y = v.osc[k].output(msb[k]) * p.level;
                        if p.filter {
                            wet += y;
                        } else {
                            dry += y;
                        }
                    }
                    let x = v.os.process(wet, |w| (w * 0.4 * drive).tanh() / drive);
                    let f = v.filter.process(x);
                    let filtered = match self.filter_mode {
                        1 => f.band,
                        2 => f.high,
                        3 => f.low + f.high,
                        _ => f.low,
                    };
                    let e = v.env.next();
                    v.last_env = e;
                    let s = v.dc.process(filtered + dry * 0.4) * e * v.vel * self.gain;
                    *l += s;
                    *r += s;
                }
            }
        }
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Hubbard Bass",
        tags: &["bass", "c64", "sid", "punchy"],
        params: &[
            ("osc1_wave", 3.0),
            ("osc1_pw", 0.3),
            ("cutoff", 900.0),
            ("resonance", 0.6),
            ("env_amount", 2.5),
            ("decay", 7.0),
            ("sustain", 6.0),
            ("release", 2.0),
            ("voices", 1.0),
            ("gain", -3.0),
        ],
    },
    Preset {
        name: "Saw Bass",
        tags: &["bass", "c64", "sid", "dark"],
        params: &[
            ("osc1_wave", 2.0),
            ("osc2_wave", 2.0),
            ("osc2_level", 0.7),
            ("osc2_coarse", -12.0),
            ("osc2_fine", 8.0),
            ("cutoff", 600.0),
            ("resonance", 0.5),
            ("env_amount", 2.0),
            ("decay", 8.0),
            ("sustain", 5.0),
            ("release", 3.0),
            ("gain", -3.0),
        ],
    },
    Preset {
        name: "PWM Lead",
        tags: &["lead", "c64", "sid", "pwm"],
        params: &[
            ("osc1_wave", 3.0),
            ("pwm_depth", 0.35),
            ("pwm_rate", 1.5),
            ("vib_depth", 0.3),
            ("cutoff", 6_000.0),
            ("sustain", 12.0),
        ],
    },
    Preset {
        name: "Sync Lead",
        tags: &["lead", "c64", "sid", "sync", "bright"],
        params: &[
            ("osc1_wave", 2.0),
            ("osc1_sync", 1.0),
            ("osc1_coarse", 7.0),
            ("osc3_wave", 1.0),
            ("model", 1.0),
            ("cutoff", 7_000.0),
            ("vib_depth", 0.2),
            ("sustain", 12.0),
        ],
    },
    Preset {
        name: "Ring Bell",
        tags: &["bell", "c64", "sid", "metallic"],
        params: &[
            ("osc1_wave", 1.0),
            ("osc1_ring", 1.0),
            ("osc3_wave", 1.0),
            ("osc3_coarse", 19.0),
            ("model", 1.0),
            ("cutoff", 10_000.0),
            ("decay", 11.0),
            ("sustain", 0.0),
            ("release", 10.0),
        ],
    },
    Preset {
        name: "Chord Arp",
        tags: &["arp", "chord", "c64", "sid"],
        params: &[
            ("osc1_wave", 3.0),
            ("osc1_pw", 0.25),
            ("arp", 1.0),
            ("cutoff", 5_000.0),
            ("sustain", 11.0),
            ("voices", 1.0),
        ],
    },
    Preset {
        name: "Minor Arp",
        tags: &["arp", "chord", "c64", "sid", "dark"],
        params: &[
            ("osc1_wave", 2.0),
            ("arp", 2.0),
            ("cutoff", 2_500.0),
            ("resonance", 0.5),
            ("sustain", 11.0),
            ("voices", 1.0),
        ],
    },
    Preset {
        name: "Filter Sweep Pad",
        tags: &["pad", "c64", "sid", "sweep", "warm"],
        params: &[
            ("osc1_wave", 2.0),
            ("osc2_wave", 3.0),
            ("osc2_level", 0.6),
            ("osc2_fine", 12.0),
            ("pwm_depth", 0.25),
            ("cutoff", 400.0),
            ("resonance", 0.7),
            ("env_amount", 4.0),
            ("attack", 11.0),
            ("decay", 11.0),
            ("sustain", 8.0),
            ("release", 10.0),
        ],
    },
    Preset {
        name: "Tri Flute",
        tags: &["lead", "flute", "c64", "sid", "soft"],
        params: &[
            ("osc1_wave", 1.0),
            ("attack", 5.0),
            ("sustain", 12.0),
            ("vib_depth", 0.25),
            ("vib_rate", 5.0),
        ],
    },
    Preset {
        name: "Combined Buzz",
        tags: &["lead", "c64", "sid", "gritty"],
        params: &[
            ("osc1_wave", 6.0),
            ("osc1_pw", 0.4),
            ("osc2_wave", 5.0),
            ("osc2_level", 0.6),
            ("osc2_fine", -10.0),
            ("cutoff", 5_000.0),
            ("sustain", 12.0),
        ],
    },
    Preset {
        name: "Noise Snare",
        tags: &["snare", "drum", "c64", "sid"],
        params: &[
            ("osc1_wave", 4.0),
            ("osc1_coarse", 24.0),
            ("osc3_wave", 1.0),
            ("osc3_level", 0.6),
            ("filter_mode", 2.0),
            ("cutoff", 800.0),
            ("decay", 6.0),
            ("sustain", 0.0),
            ("release", 6.0),
            ("gain", 0.0),
        ],
    },
    Preset {
        name: "Band Wah",
        tags: &["lead", "c64", "sid", "funky"],
        params: &[
            ("osc1_wave", 2.0),
            ("filter_mode", 1.0),
            ("cutoff", 300.0),
            ("resonance", 0.8),
            ("env_amount", 4.5),
            ("decay", 8.0),
            ("sustain", 4.0),
            ("gain", 2.0),
        ],
    },
    Preset {
        name: "Galway Glide Lead",
        tags: &["lead", "c64", "sid", "glide", "mono"],
        params: &[
            ("osc1_wave", 3.0),
            ("osc1_pw", 0.4),
            ("osc2_wave", 2.0),
            ("osc2_level", 0.5),
            ("osc2_fine", 7.0),
            ("pwm_depth", 0.2),
            ("pwm_rate", 0.8),
            ("vib_depth", 0.25),
            ("cutoff", 5_000.0),
            ("sustain", 12.0),
            ("release", 4.0),
            ("voice_mode", 2.0),
            ("glide", 0.12),
            ("glide_mode", 1.0),
        ],
    },
    Preset {
        name: "Held Key Arp",
        tags: &["arp", "c64", "sid", "chiptune", "bright"],
        params: &[
            ("osc1_wave", 3.0),
            ("osc1_pw", 0.25),
            ("cutoff", 7_000.0),
            ("sustain", 11.0),
            ("release", 3.0),
            ("arp_mode", 1.0),
            ("arp_dir", 2.0),
            ("arp_octaves", 2.0),
            ("arp_sync", 1.0),
            ("arp_frames", 2.0),
        ],
    },
    Preset {
        name: "Tri Sub Bass",
        tags: &["bass", "chiptune", "soft", "mono"],
        params: &[
            ("gain", -2.0),
            ("osc1_wave", 1.0),
            ("osc1_coarse", -12.0),
            ("osc2_wave", 3.0),
            ("osc2_pw", 0.5),
            ("osc2_coarse", -12.0),
            ("osc2_level", 0.25),
            ("cutoff", 1_500.0),
            ("resonance", 0.1),
            ("decay", 6.0),
            ("sustain", 11.0),
            ("release", 3.0),
            ("voices", 1.0),
        ],
    },
    Preset {
        name: "Maj7 Shimmer",
        tags: &["pad", "arp", "chiptune", "ambient"],
        params: &[
            ("gain", -8.0),
            ("osc1_wave", 3.0),
            ("osc1_pw", 0.5),
            ("pwm_depth", 0.3),
            ("pwm_rate", 0.7),
            ("arp", 4.0),
            ("arp_rate", 12.0),
            ("model", 1.0),
            ("cutoff", 2_500.0),
            ("resonance", 0.4),
            ("attack", 9.0),
            ("decay", 10.0),
            ("sustain", 10.0),
            ("release", 11.0),
            ("vib_depth", 0.1),
            ("voices", 2.0),
        ],
    },
    Preset {
        name: "Rez Zap",
        tags: &["fx", "chiptune", "aggressive"],
        params: &[
            ("gain", -3.0),
            ("osc1_wave", 2.0),
            ("osc1_ring", 1.0),
            ("osc3_wave", 2.0),
            ("osc3_coarse", 17.0),
            ("filter_mode", 0.0),
            ("cutoff", 800.0),
            ("resonance", 0.7),
            ("env_amount", 4.0),
            ("decay", 8.0),
            ("sustain", 6.0),
            ("release", 7.0),
            ("vib_depth", 2.0),
            ("vib_rate", 12.0),
        ],
    },
    Preset {
        name: "Sync Bass",
        tags: &["bass", "chiptune", "aggressive", "mono"],
        params: &[
            ("gain", 2.0),
            ("osc1_wave", 2.0),
            ("osc1_sync", 1.0),
            ("osc1_coarse", 5.0),
            ("osc3_wave", 1.0),
            ("osc3_coarse", -12.0),
            ("cutoff", 1_400.0),
            ("resonance", 0.55),
            ("env_amount", 3.0),
            ("decay", 7.0),
            ("sustain", 7.0),
            ("release", 2.0),
            ("voices", 1.0),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(s: &mut Sid, blocks: usize) -> f32 {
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
    fn a_chord_sounds_stays_in_range_and_releases() {
        let mut s = Sid::new(48_000.0);
        for n in [48, 55, 60] {
            s.note_on(n, 1.0);
        }
        let p = peak(&mut s, 2);
        assert!(p > 0.01 && p < 2.0, "peak {p}");
        for n in [48, 55, 60] {
            s.note_off(n);
        }
        peak(&mut s, 12);
        assert!(peak(&mut s, 1) < 1e-3, "still sounding");
        // Every preset makes sound in range.
        for preset in PRESETS {
            let mut s = Sid::new(48_000.0);
            for (id, v) in preset.params {
                s.set_param(id, *v);
            }
            s.note_on(60, 1.0);
            let p = peak(&mut s, 2);
            assert!(p > 0.01 && p < 2.0, "{} peak {p}", preset.name);
        }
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
        assert!((12..=32).contains(&PRESETS.len()));
    }

    /// The pitch voice `i` plays now, in Hz (before arp, vibrato and tuning).
    fn hz(s: &Sid, i: usize) -> f32 {
        s.voices[i].glide.value(true) / REG_PER_HZ
    }

    #[test]
    fn glide_slides_in_register_steps_to_the_new_note() {
        let mut s = Sid::new(48_000.0);
        s.set_param("voice_mode", 2.0);
        s.set_param("glide", 0.1);
        s.note_on(48, 1.0);
        peak(&mut s, 1);
        s.note_on(60, 1.0);
        // Legato: the same voice, still gated, slides up instead of jumping.
        s.render(&mut [0.0; 960], &mut [0.0; 960]);
        let mid = hz(&s, 0);
        let (lo, hi) = (130.81, 261.63);
        assert!(mid > lo * 1.05 && mid < hi * 0.95, "mid-glide at {mid} Hz");
        peak(&mut s, 2);
        assert!(
            (hz(&s, 0) / hi - 1.0).abs() < 1e-3,
            "settled at {}",
            hz(&s, 0)
        );
        // Releasing the top key returns (gliding) to the one still held.
        s.note_off(60);
        peak(&mut s, 2);
        assert!((hz(&s, 0) / lo - 1.0).abs() < 1e-3);
        assert!(s.voices[0].env.is_active());
        s.note_off(48);
        peak(&mut s, 12);
        assert!(peak(&mut s, 1) < 1e-3, "mono voice does not release");
    }

    #[test]
    fn held_notes_arp_cycles_the_keys_on_one_voice() {
        let mut s = Sid::new(48_000.0);
        s.set_param("arp_mode", 1.0);
        s.set_param("arp_rate", 50.0);
        for n in [60, 64, 67] {
            s.note_on(n, 1.0);
        }
        let mut seen = [false; 3];
        for _ in 0..12 {
            s.render(&mut [0.0; 240], &mut [0.0; 240]);
            let v = &s.voices[0];
            let off = s
                .arp
                .offset(&v.arp, ARPS[s.arp_shape], s.arp_notes.sorted(), v.pitch);
            let note = (v.pitch as f32 + off).round() as u8;
            if let Some(k) = [60, 64, 67].iter().position(|&p| p == note) {
                seen[k] = true;
            }
        }
        assert_eq!(seen, [true; 3], "arp skipped a held key");
        assert!(s.voices[1..].iter().all(|v| !v.env.is_active()));
        assert!(peak(&mut s, 1) > 0.01);
    }
}
