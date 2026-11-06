//! String machine in the spirit of the ARP Solina, Elka Rhapsody and Roland RS-505: fully
//! polyphonic divide-down-style saws (violin 8' + 4', viola 8' pulse, bass 16'), the Solina's
//! brass section (an 8' saw through a per-key low-pass that swells open as the note speaks), an
//! attack/release envelope per key, a brightness low-pass with a body formant, and the
//! three-line BBD ensemble that makes it sing, then the four-stage phaser string machines were
//! so often played through (the Small Stone sound of late-70s synth records).

use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::ensemble::EnsembleRates;
use studio_dsp::{Adsr, Allpass1, Ensemble, PolyBlepOsc, Svf, Waveform, TAU};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.strings",
    name: "Strings",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "70s string machine (Solina / RS-505 style): violin, viola and bass registers \
                  through a lush three-line BBD ensemble, plus a brass section with a swelling filter. \
                  Oxygene pads, disco strings, string-and-horn stabs.",
    params: &[
        ParamInfo::new("violin", "Violin", 0.0, 1.0, 0.8, Unit::Normal).group("Registers"),
        ParamInfo::new("viola", "Viola", 0.0, 1.0, 0.5, Unit::Normal).group("Registers"),
        ParamInfo::new("bass", "Bass 16'", 0.0, 1.0, 0.0, Unit::Normal).group("Registers"),
        ParamInfo::new("brass", "Brass", 0.0, 1.0, 0.0, Unit::Normal).group("Brass"),
        ParamInfo::new("brass_tone", "Brass Tone", 0.0, 1.0, 0.5, Unit::Normal).group("Brass"),
        ParamInfo::new("brass_swell", "Swell", 0.01, 2.0, 0.25, Unit::Seconds).group("Brass"),
        ParamInfo::new("brightness", "Brightness", 0.0, 1.0, 0.6, Unit::Normal).group("Tone"),
        ParamInfo::new("formant", "Body", 0.0, 1.0, 0.3, Unit::Normal).group("Tone"),
        ParamInfo::new("attack", "Attack", 0.001, 5.0, 0.15, Unit::Seconds).group("Envelope"),
        ParamInfo::new("release", "Release", 0.01, 10.0, 0.8, Unit::Seconds).group("Envelope"),
        ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 0.0, Unit::Normal).group("Envelope"),
        ParamInfo::choice("ens_mode", "Ensemble", &["Off", "Solina", "RS"], 1).group("Ensemble"),
        ParamInfo::new("ens_depth", "Depth", 0.0, 1.0, 0.7, Unit::Normal).group("Ensemble"),
        ParamInfo::new("ens_speed", "Slow / Fast", 0.0, 1.0, 0.5, Unit::Normal).group("Ensemble"),
        ParamInfo::new("width", "Width", 0.0, 1.0, 0.8, Unit::Normal).group("Ensemble"),
        ParamInfo::new("phaser_mix", "Phaser", 0.0, 1.0, 0.0, Unit::Normal).group("Phaser"),
        ParamInfo::new("phaser_rate", "Phaser Rate", 0.05, 5.0, 0.3, Unit::Hz).group("Phaser"),
        ParamInfo::new("phaser_color", "Color", 0.0, 1.0, 0.4, Unit::Normal).group("Phaser"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
    ],
};

const VOICES: usize = 16;
const CHUNK: usize = 64;
/// Scales the register mix so one key peaks around 0.3.
const MIX: f32 = 0.22;
/// The phaser's sweep range (Hz) for its stages' break frequency.
const PHASER_LOW: f32 = 200.0;
const PHASER_HIGH: f32 = 3_200.0;
/// The brass filter's resting cutoff, as a multiple of the note's pitch, before the swell opens
/// it by up to `BRASS_OPEN` times.
const BRASS_REST: f32 = 1.5;
const BRASS_OPEN: f32 = 6.0;

struct Voice {
    pitch: u8,
    velocity: f32,
    age: u64,
    held: bool,
    saw8: PolyBlepOsc,
    saw4: PolyBlepOsc,
    pulse8: PolyBlepOsc,
    saw16: PolyBlepOsc,
    env: Adsr,
    hz: f32,
    /// 0..1: how far the brass filter has opened since the key went down.
    swell: f32,
    brass_f: Svf,
}

pub struct Strings {
    sr: f32,
    voices: Vec<Voice>,
    clock: u64,
    violin: f32,
    viola: f32,
    bass: f32,
    brass: f32,
    brass_tone: f32,
    brass_swell: f32,
    formant: f32,
    attack: f32,
    release: f32,
    vel_sens: f32,
    ens_on: bool,
    ens_depth: f32,
    ens_speed: f32,
    width: f32,
    gain: f32,
    tone: Svf,
    body: Svf,
    ensemble: Ensemble,
    phaser_mix: f32,
    phaser_rate: f32,
    phaser_color: f32,
    phaser_phase: f32,
    /// Four first-order stages per side, and each side's feedback sample.
    phaser: [[Allpass1; 4]; 2],
    phaser_fb: [f32; 2],
}

impl Strings {
    pub fn new(sample_rate: f32) -> Self {
        let voices = (0..VOICES)
            .map(|_| Voice {
                pitch: 0,
                velocity: 0.0,
                age: 0,
                held: false,
                saw8: PolyBlepOsc::new(Waveform::Saw),
                saw4: PolyBlepOsc::new(Waveform::Saw),
                pulse8: PolyBlepOsc::new(Waveform::Square),
                saw16: PolyBlepOsc::new(Waveform::Saw),
                env: Adsr::default(),
                hz: 440.0,
                swell: 0.0,
                brass_f: Svf::default(),
            })
            .collect();
        let mut body = Svf::default();
        body.set(1_100.0, 0.5, sample_rate);
        let mut s = Self {
            sr: sample_rate,
            voices,
            clock: 0,
            violin: 0.8,
            viola: 0.5,
            bass: 0.0,
            brass: 0.0,
            brass_tone: 0.5,
            brass_swell: 0.25,
            formant: 0.3,
            attack: 0.15,
            release: 0.8,
            vel_sens: 0.0,
            ens_on: true,
            ens_depth: 0.7,
            ens_speed: 0.5,
            width: 0.8,
            gain: 1.0,
            tone: Svf::default(),
            body,
            ensemble: Ensemble::new(sample_rate),
            phaser_mix: 0.0,
            phaser_rate: 0.3,
            phaser_color: 0.4,
            phaser_phase: 0.0,
            phaser: Default::default(),
            phaser_fb: [0.0; 2],
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn update_envs(&mut self) {
        for v in &mut self.voices {
            v.env.set(self.attack, 0.01, 1.0, self.release, self.sr);
        }
    }
}

impl Strings {
    /// One stereo sample through the phaser: the right side's sweep runs a quarter cycle
    /// behind the left, and Color feeds the last stage back into the first.
    #[inline]
    fn phase(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.phaser_phase = (self.phaser_phase + self.phaser_rate / self.sr).fract();
        let fb = 0.7 * self.phaser_color;
        let mix = self.phaser_mix;
        let mut out = [l, r];
        for (side, x) in out.iter_mut().enumerate() {
            let lfo = 0.5 - 0.5 * (TAU * (self.phaser_phase + 0.25 * side as f32)).cos();
            let hz = PHASER_LOW * (PHASER_HIGH / PHASER_LOW).powf(lfo);
            let mut y = *x + fb * self.phaser_fb[side];
            for stage in &mut self.phaser[side] {
                stage.set(hz, self.sr);
                y = stage.process(y);
            }
            self.phaser_fb[side] = y;
            // Dry plus the phase-shifted copy: notches where they cancel.
            *x = (*x + mix * y) / (1.0 + mix);
        }
        (out[0], out[1])
    }
}

impl Instrument for Strings {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "violin" => self.violin = value,
            "viola" => self.viola = value,
            "bass" => self.bass = value,
            "brass" => self.brass = value,
            "brass_tone" => self.brass_tone = value.clamp(0.0, 1.0),
            "brass_swell" => self.brass_swell = value.max(0.01),
            "brightness" => {
                let hz = 800.0 * (value.clamp(0.0, 1.0) * 4.0).exp2();
                self.tone.set(hz, 0.15, self.sr);
            }
            "formant" => self.formant = value,
            "attack" => {
                self.attack = value;
                self.update_envs();
            }
            "release" => {
                self.release = value;
                self.update_envs();
            }
            "vel_sens" => self.vel_sens = value,
            "ens_mode" => {
                let mode = value.round() as i32;
                self.ens_on = mode != 0;
                self.ensemble.set_rates(if mode == 2 {
                    EnsembleRates::RS
                } else {
                    EnsembleRates::SOLINA
                });
            }
            "ens_depth" => self.ens_depth = value,
            "ens_speed" => self.ens_speed = value,
            "width" => self.width = value,
            "gain" => self.gain = db_to_gain(value),
            "phaser_mix" => self.phaser_mix = value.clamp(0.0, 1.0),
            "phaser_rate" => self.phaser_rate = value.max(0.01),
            "phaser_color" => self.phaser_color = value.clamp(0.0, 1.0),
            _ => return,
        }
        if matches!(id, "ens_depth" | "ens_speed" | "width") {
            self.ensemble
                .set(self.ens_depth, self.ens_speed, self.width);
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        let i = self
            .voices
            .iter()
            .position(|v| v.pitch == pitch && v.env.is_active())
            .or_else(|| self.voices.iter().position(|v| !v.env.is_active()))
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        let sr = self.sr;
        let v = &mut self.voices[i];
        let hz = midi_to_hz(pitch as f32);
        // Divide-down: every register is an exact octave of the same top-octave clock.
        v.saw8.set_freq(hz, sr);
        v.saw4.set_freq(hz * 2.0, sr);
        v.pulse8.set_freq(hz, sr);
        v.saw16.set_freq(hz * 0.5, sr);
        if !(v.env.is_active() && v.pitch == pitch) {
            v.swell = 0.0;
            v.brass_f.reset();
        }
        v.hz = hz;
        v.pitch = pitch;
        v.velocity = velocity.clamp(0.0, 1.0);
        v.age = self.clock;
        v.held = true;
        v.env.gate_on();
    }

    fn note_off(&mut self, pitch: u8) {
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.pitch == pitch && v.held)
        {
            v.held = false;
            v.env.gate_off();
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.held = false;
            v.env.gate_off();
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let (violin, viola, bass, brass) = (self.violin, self.viola, self.bass, self.brass);
        // The swell's per-chunk step, and the brass filter's open cutoff for its tone.
        let swell_k = 1.0 - (-(CHUNK as f32) / (self.brass_swell * self.sr)).exp();
        let open = BRASS_OPEN * (0.4 + 1.2 * self.brass_tone);
        let nyquist = 0.45 * self.sr;
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CHUNK);
            let mut buf = [0.0f32; CHUNK];
            let mut any = false;
            for v in self.voices.iter_mut().filter(|v| v.env.is_active()) {
                any = true;
                let amp = (1.0 - self.vel_sens * (1.0 - v.velocity)) * MIX;
                if brass > 0.0 {
                    // Once per chunk: the filter opens towards its swell target.
                    v.swell += (1.0 - v.swell) * swell_k;
                    let cutoff = v.hz * BRASS_REST * (1.0 + (open - 1.0) * v.swell);
                    v.brass_f.set(cutoff.min(nyquist), 0.35, self.sr);
                }
                for out in buf.iter_mut().take(len) {
                    let saw8 = v.saw8.next();
                    let mut x = violin * (saw8 + 0.6 * v.saw4.next())
                        + viola * 0.8 * v.pulse8.next()
                        + bass * v.saw16.next();
                    if brass > 0.0 {
                        x += brass * 1.4 * v.brass_f.process(saw8).low;
                    }
                    *out += x * v.env.next() * amp;
                }
            }
            let phasing = self.phaser_mix > 0.0;
            if any || self.ens_on || phasing {
                for (i, &x) in buf.iter().take(len).enumerate() {
                    let t = self.tone.process(x).low;
                    let y = t + self.formant * self.body.process(t).band;
                    let (mut l, mut r) = if self.ens_on {
                        self.ensemble.process(y)
                    } else {
                        (y, y)
                    };
                    if phasing {
                        (l, r) = self.phase(l, r);
                    }
                    left[start + i] += l * self.gain;
                    right[start + i] += r * self.gain;
                }
            }
            start += len;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Oxygene Strings",
        tags: &["strings", "70s", "pad", "classic", "lush", "phaser"],
        params: &[
            ("violin", 0.8),
            ("viola", 0.6),
            ("brightness", 0.55),
            ("attack", 0.3),
            ("release", 1.2),
            ("ens_depth", 0.8),
            ("phaser_mix", 0.8),
            ("phaser_rate", 0.15),
            ("phaser_color", 0.5),
        ],
    },
    Preset {
        name: "ARP Ensemble",
        tags: &["strings", "70s", "warm", "classic"],
        params: &[
            ("violin", 0.7),
            ("viola", 0.7),
            ("bass", 0.3),
            ("brightness", 0.5),
            ("formant", 0.4),
            ("attack", 0.2),
            ("release", 0.9),
        ],
    },
    Preset {
        name: "Cello Section",
        tags: &["strings", "cello", "dark", "low"],
        params: &[
            ("violin", 0.0),
            ("viola", 0.6),
            ("bass", 1.0),
            ("brightness", 0.35),
            ("formant", 0.5),
            ("attack", 0.25),
            ("release", 0.7),
            ("ens_depth", 0.6),
            ("width", 0.6),
        ],
    },
    Preset {
        name: "Slow Swell",
        tags: &["strings", "pad", "swell", "ambient"],
        params: &[
            ("violin", 0.8),
            ("viola", 0.5),
            ("brightness", 0.5),
            ("attack", 2.5),
            ("release", 3.0),
            ("ens_depth", 0.9),
            ("ens_speed", 0.3),
            ("gain", 8.0),
        ],
    },
    Preset {
        name: "Bright Violins",
        tags: &["strings", "bright", "violin", "lead"],
        params: &[
            ("violin", 1.0),
            ("viola", 0.2),
            ("brightness", 0.85),
            ("formant", 0.5),
            ("attack", 0.12),
            ("release", 0.6),
            ("ens_speed", 0.6),
        ],
    },
    Preset {
        name: "Dark 70s Strings",
        tags: &["strings", "70s", "dark", "warm", "lofi"],
        params: &[
            ("violin", 0.6),
            ("viola", 0.8),
            ("bass", 0.2),
            ("brightness", 0.25),
            ("formant", 0.2),
            ("attack", 0.35),
            ("release", 1.0),
            ("ens_depth", 0.85),
        ],
    },
    Preset {
        name: "Disco Strings",
        tags: &["strings", "disco", "70s", "bright", "stab"],
        params: &[
            ("violin", 1.0),
            ("viola", 0.4),
            ("brightness", 0.75),
            ("attack", 0.02),
            ("release", 0.4),
            ("ens_mode", 2.0),
            ("ens_depth", 0.6),
            ("ens_speed", 0.7),
            ("vel_sens", 0.3),
        ],
    },
    Preset {
        name: "Wide Ensemble Pad",
        tags: &["pad", "wide", "lush", "80s"],
        params: &[
            ("violin", 0.7),
            ("viola", 0.7),
            ("bass", 0.2),
            ("brightness", 0.6),
            ("attack", 0.8),
            ("release", 2.0),
            ("ens_mode", 2.0),
            ("ens_depth", 1.0),
            ("ens_speed", 0.4),
            ("width", 1.0),
        ],
    },
    Preset {
        name: "Dry Divide-Down",
        tags: &["strings", "dry", "organ", "raw"],
        params: &[
            ("violin", 0.8),
            ("viola", 0.4),
            ("brightness", 0.6),
            ("attack", 0.05),
            ("release", 0.4),
            ("ens_mode", 0.0),
        ],
    },
    Preset {
        name: "Vox Strings",
        tags: &["choir", "pad", "vocal", "soft"],
        params: &[
            ("violin", 0.3),
            ("viola", 1.0),
            ("brightness", 0.4),
            ("formant", 0.9),
            ("attack", 0.6),
            ("release", 1.5),
            ("ens_mode", 2.0),
            ("ens_depth", 0.8),
            ("ens_speed", 0.2),
        ],
    },
    Preset {
        name: "Staccato Stabs",
        tags: &["strings", "disco", "stab", "bright", "short"],
        params: &[
            ("violin", 0.9),
            ("viola", 0.6),
            ("brightness", 0.8),
            ("formant", 0.2),
            ("attack", 0.005),
            ("release", 0.15),
            ("vel_sens", 0.6),
            ("ens_depth", 0.6),
            ("ens_speed", 0.7),
        ],
    },
    Preset {
        name: "Synthwave Pad",
        tags: &["pad", "80s", "wide", "lush", "bright"],
        params: &[
            ("violin", 0.7),
            ("viola", 0.7),
            ("bass", 0.2),
            ("brightness", 0.7),
            ("attack", 0.6),
            ("release", 2.0),
            ("ens_mode", 2.0),
            ("ens_depth", 0.9),
            ("width", 1.0),
        ],
    },
    Preset {
        name: "Bass Drone",
        tags: &["drone", "dark", "ambient", "pad", "low"],
        params: &[
            ("violin", 0.0),
            ("viola", 0.4),
            ("bass", 1.0),
            ("brightness", 0.3),
            ("formant", 0.6),
            ("attack", 1.5),
            ("release", 3.0),
            ("ens_depth", 0.8),
            ("ens_speed", 0.2),
            ("gain", 3.0),
        ],
    },
    Preset {
        name: "Velvet Ballad",
        tags: &["strings", "soft", "ballad", "warm", "expressive"],
        params: &[
            ("violin", 0.6),
            ("viola", 0.8),
            ("bass", 0.15),
            ("brightness", 0.45),
            ("formant", 0.45),
            ("attack", 0.25),
            ("release", 1.5),
            ("vel_sens", 0.7),
        ],
    },
    Preset {
        name: "Strings and Horns",
        tags: &["strings", "brass", "70s", "disco", "classic"],
        params: &[
            ("violin", 0.7),
            ("viola", 0.4),
            ("brass", 0.6),
            ("brass_tone", 0.6),
            ("brass_swell", 0.2),
            ("brightness", 0.65),
            ("attack", 0.08),
            ("release", 0.5),
        ],
    },
    Preset {
        name: "Solina Brass",
        tags: &["brass", "70s", "lead", "warm", "swell"],
        params: &[
            ("violin", 0.0),
            ("viola", 0.0),
            ("brass", 1.0),
            ("brass_tone", 0.45),
            ("brass_swell", 0.45),
            ("brightness", 0.8),
            ("formant", 0.45),
            ("attack", 0.05),
            ("release", 0.35),
            ("ens_depth", 0.4),
        ],
    },
    Preset {
        name: "Tape Warble Strings",
        tags: &["strings", "lofi", "vintage", "warm"],
        params: &[
            ("violin", 0.7),
            ("viola", 0.5),
            ("brightness", 0.25),
            ("formant", 0.5),
            ("attack", 0.2),
            ("release", 1.0),
            ("ens_mode", 1.0),
            ("ens_depth", 1.0),
            ("ens_speed", 0.85),
            ("gain", 1.5),
        ],
    },
    Preset {
        name: "Chamber Section",
        tags: &["strings", "clean", "subtle"],
        params: &[
            ("violin", 0.8),
            ("viola", 0.8),
            ("brightness", 0.55),
            ("formant", 0.7),
            ("attack", 0.1),
            ("release", 0.6),
            ("vel_sens", 0.5),
            ("ens_mode", 0.0),
            ("width", 0.2),
            ("gain", -6.0),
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
    fn a_note_makes_stereo_sound_and_release_ends_it() {
        let mut s = Strings::new(48_000.0);
        s.note_on(60, 1.0);
        let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
        s.render(&mut l, &mut r);
        let p = peak(&l).max(peak(&r));
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        assert!(p > 0.1 && p < 0.8, "peak {p}");
        assert!(
            l.iter().zip(&r).any(|(a, b)| (a - b).abs() > 0.01),
            "ensemble is stereo"
        );
        s.note_off(60);
        for _ in 0..8 {
            l.fill(0.0);
            r.fill(0.0);
            s.render(&mut l, &mut r);
        }
        assert!(peak(&l) < 1e-3 && peak(&r) < 1e-3);
    }

    #[test]
    fn presets_are_valid_and_a_chord_stays_in_range() {
        assert!((8..=32).contains(&PRESETS.len()));
        for preset in PRESETS {
            let mut s = Strings::new(48_000.0);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            for pitch in [48, 55, 60, 64, 67, 72] {
                s.note_on(pitch, 1.0);
            }
            let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
            s.render(&mut l, &mut r);
            let p = peak(&l).max(peak(&r));
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", preset.name);
            assert!(p > 0.01 && p < 2.5, "{}: peak {p}", preset.name);
        }
    }

    #[test]
    fn the_brass_filter_swells_open() {
        let mut s = Strings::new(48_000.0);
        for (id, v) in [
            ("violin", 0.0),
            ("viola", 0.0),
            ("brass", 1.0),
            ("ens_mode", 0.0),
        ] {
            s.set_param(id, v);
        }
        s.set_param("attack", 0.001);
        s.set_param("brass_swell", 0.3);
        s.note_on(48, 1.0);
        // Brightness: the energy of the signal's first difference over its own energy.
        let bright = |s: &mut Strings| {
            let (mut l, mut r) = (vec![0.0; 2_400], vec![0.0; 2_400]);
            s.render(&mut l, &mut r);
            assert!(l.iter().all(|x| x.is_finite()));
            let e: f32 = l.iter().map(|x| x * x).sum();
            let d: f32 = l.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
            (e, d / e.max(1e-12))
        };
        let (e0, early) = bright(&mut s);
        for _ in 0..20 {
            bright(&mut s);
        }
        let (_, late) = bright(&mut s);
        assert!(e0 > 1e-3, "brass is silent");
        assert!(late > 1.5 * early, "no swell: early {early} late {late}");
    }

    #[test]
    fn the_phaser_moves_notches_through_the_sound() {
        let render_with = |mix: f32| {
            let mut s = Strings::new(48_000.0);
            s.set_param("ens_mode", 0.0);
            s.set_param("phaser_mix", mix);
            s.set_param("phaser_rate", 2.0);
            s.note_on(60, 1.0);
            let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
            s.render(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 1.0));
            (l, r)
        };
        let (dry, dry_r) = render_with(0.0);
        let (wet, wet_r) = render_with(1.0);
        let diff =
            |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f32>();
        assert!(diff(&dry, &dry_r) < 1e-9, "dry without ensemble is mono");
        assert!(diff(&dry, &wet) > 1.0, "phaser does nothing");
        // The two sides sweep apart, so it widens the sound.
        assert!(diff(&wet, &wet_r) > 0.1, "phaser is mono");
    }
}
