//! Moog Taurus-style bass pedals: a monophonic low-end voice of two sawtooth VCOs (VCO-2 with
//! a beat detune and an interval), a 32' / 16' / 8' octave switch, the 24 dB Moog ladder with
//! emphasis and its own contour, a loudness contour with a sustain switch (off: every note
//! decays like a plucked string; on: it holds), glide and lowest-note priority, so a bass line
//! under held chords stays on the bottom note, as feet on pedals do.

use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, Glide, Ladder, Vco};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.taurus",
    name: "Taurus",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "Taurus-style bass pedals: two detuned saw VCOs, 32'/16'/8' octave, Moog \
                  ladder with emphasis and contour, loudness decay or sustain, glide, lowest-note \
                  priority. Huge, deep bass that sits under everything.",
    params: &[
        ParamInfo::choice("octave", "Octave", &["32'", "16'", "8'"], 1).group("VCO"),
        ParamInfo::new("beat", "Beat", 0.0, 1.0, 0.25, Unit::Normal).group("VCO"),
        ParamInfo::new(
            "interval",
            "VCO-2 Interval",
            -12.0,
            12.0,
            0.0,
            Unit::Semitones,
        )
        .group("VCO"),
        ParamInfo::new("mix", "VCO Mix", 0.0, 1.0, 0.5, Unit::Normal).group("VCO"),
        ParamInfo::new("pulse", "Pulse VCO-2", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 8_000.0, 250.0, Unit::Hz).group("Filter"),
        ParamInfo::new("emphasis", "Emphasis", 0.0, 1.0, 0.2, Unit::Normal).group("Filter"),
        ParamInfo::new("contour", "Contour", 0.0, 1.0, 0.5, Unit::Normal).group("Filter"),
        ParamInfo::new("f_attack", "Attack", 0.001, 5.0, 0.01, Unit::Seconds)
            .group("Filter Contour"),
        ParamInfo::new("f_decay", "Decay", 0.01, 5.0, 0.5, Unit::Seconds).group("Filter Contour"),
        ParamInfo::new("f_sustain", "Sustain", 0.0, 1.0, 0.3, Unit::Normal).group("Filter Contour"),
        ParamInfo::new("attack", "Attack", 0.001, 5.0, 0.005, Unit::Seconds)
            .group("Loudness Contour"),
        ParamInfo::new("decay", "Decay", 0.05, 8.0, 1.5, Unit::Seconds).group("Loudness Contour"),
        ParamInfo::new("sustain", "Sustain", 0.0, 1.0, 1.0, Unit::Toggle).group("Loudness Contour"),
        ParamInfo::new("release", "Release", 0.01, 3.0, 0.25, Unit::Seconds)
            .group("Loudness Contour"),
        ParamInfo::new("glide", "Glide", 0.0, 1.0, 0.0, Unit::Seconds).group("Performance"),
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
const OUT: f32 = 0.5;
const ENV_OCT: f32 = 5.0;
const VEL_FILTER_OCT: f32 = 2.5;
/// Cents between the VCOs at full beat.
const BEAT_CENTS: f32 = 30.0;

pub struct Taurus {
    sr: f32,
    v1: Vco,
    v2: Vco,
    filter: Ladder,
    fenv: Adsr,
    aenv: Adsr,
    glide: Glide,
    wheels: Wheels,
    /// Keys down, as bits by pitch: the lowest one sounds.
    down: u128,
    velocity: f32,

    octave: f32,
    beat: f32,
    interval: f32,
    mix: f32,
    pulse: bool,
    cutoff: f32,
    emphasis: f32,
    contour: f32,
    f_adsr: [f32; 3],
    a_times: [f32; 3],
    sustain: bool,
    glide_time: f32,
    vel_sens: f32,
    vel_filter: f32,
    gain: f32,
}

impl Taurus {
    pub fn new(sample_rate: f32) -> Self {
        let control_rate = sample_rate / CONTROL as f32;
        let mut s = Self {
            sr: sample_rate,
            v1: Vco::default(),
            v2: Vco::default(),
            filter: Ladder::new(sample_rate),
            fenv: Adsr::default(),
            aenv: Adsr::default(),
            glide: Glide::new(36.0),
            wheels: Wheels::new(control_rate),
            down: 0,
            velocity: 1.0,
            octave: 0.0,
            beat: 0.25,
            interval: 0.0,
            mix: 0.5,
            pulse: false,
            cutoff: 250.0,
            emphasis: 0.2,
            contour: 0.5,
            f_adsr: [0.01, 0.5, 0.3],
            a_times: [0.005, 1.5, 0.25],
            sustain: true,
            glide_time: 0.0,
            vel_sens: 0.0,
            vel_filter: 0.0,
            gain: 1.0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn update_envs(&mut self) {
        let [fa, fd, fs] = self.f_adsr;
        let [a, d, r] = self.a_times;
        // The filter contour releases with the loudness contour.
        self.fenv.set(fa, fd, fs, r, self.sr);
        let sustain = if self.sustain { 1.0 } else { 0.0 };
        self.aenv.set(a, d, sustain, r, self.sr);
    }

    fn lowest(&self) -> Option<u8> {
        (self.down != 0).then(|| self.down.trailing_zeros() as u8)
    }

    fn play(&mut self, pitch: u8, retrigger: bool) {
        let sounding = self.aenv.is_active();
        if sounding && self.glide_time > 0.0 {
            self.glide.set_target(pitch as f32);
        } else {
            self.glide.jump(pitch as f32);
        }
        if !sounding {
            self.filter.reset();
            self.v2.set_phase(0.37);
        }
        if retrigger {
            self.fenv.gate_on();
            self.aenv.gate_on();
        }
    }
}

impl Instrument for Taurus {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let control_rate = self.sr / CONTROL as f32;
        match id {
            "octave" => self.octave = (value.round().clamp(0.0, 2.0) - 1.0) * 12.0,
            "beat" => self.beat = value.clamp(0.0, 1.0),
            "interval" => self.interval = value.round().clamp(-12.0, 12.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            "pulse" => self.pulse = value >= 0.5,
            "cutoff" => self.cutoff = value.clamp(20.0, 8_000.0),
            "emphasis" => self.emphasis = value.clamp(0.0, 1.0),
            "contour" => self.contour = value.clamp(0.0, 1.0),
            "f_attack" => self.f_adsr[0] = value,
            "f_decay" => self.f_adsr[1] = value,
            "f_sustain" => self.f_adsr[2] = value.clamp(0.0, 1.0),
            "attack" => self.a_times[0] = value,
            "decay" => self.a_times[1] = value,
            "sustain" => self.sustain = value >= 0.5,
            "release" => self.a_times[2] = value,
            "glide" => {
                self.glide_time = value.clamp(0.0, 1.0);
                self.glide.set_time(self.glide_time, control_rate);
            }
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "vel_filter" => self.vel_filter = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
            _ => {
                self.wheels.set_param(id, value);
                return;
            }
        }
        if id.starts_with("f_") || matches!(id, "attack" | "decay" | "sustain" | "release") {
            self.update_envs();
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        if pitch > 127 {
            return;
        }
        let before = self.lowest();
        self.down |= 1u128 << pitch;
        if before.is_none_or(|low| pitch < low) {
            // A new bottom note (or the first): it sounds, retriggered as a fresh pedal press.
            self.velocity = velocity.clamp(0.0, 1.0);
            self.play(pitch, true);
        }
    }

    fn note_off(&mut self, pitch: u8) {
        if pitch > 127 {
            return;
        }
        let before = self.lowest();
        self.down &= !(1u128 << pitch);
        match self.lowest() {
            None => {
                self.fenv.gate_off();
                self.aenv.gate_off();
            }
            Some(low) if before != Some(low) => self.play(low, false),
            _ => {}
        }
    }

    fn all_notes_off(&mut self) {
        self.down = 0;
        self.fenv.gate_off();
        self.aenv.gate_off();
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
        let (g1, g2) = ((1.0 - self.mix).sqrt(), self.mix.sqrt());
        let vel = 1.0 - self.vel_sens * (1.0 - self.velocity);
        let gain = OUT * self.gain * vel;
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CONTROL);
            let bend = self.wheels.tick();
            let pitch = self.glide.next() + bend + self.octave;
            if !self.aenv.is_active() {
                start += len;
                continue;
            }
            self.v1.set_freq(midi_to_hz(pitch), sr);
            let beat = self.beat * BEAT_CENTS * 0.01;
            self.v2
                .set_freq(midi_to_hz(pitch + self.interval + beat), sr);
            let fenv = self.fenv.next();
            for _ in 1..len {
                self.fenv.next();
            }
            let oct = fenv * self.contour * ENV_OCT + (pitch - 36.0) / 36.0
                - self.vel_filter * VEL_FILTER_OCT * (1.0 - self.velocity);
            self.filter.set(
                self.cutoff * oct.clamp(-8.0, 8.0).exp2(),
                self.emphasis * 0.97,
            );
            for i in start..start + len {
                let a = self.v1.next();
                let b = self.v2.next();
                let w2 = if self.pulse { b.pulse } else { b.saw };
                let y = self.filter.process((a.saw * g1 + w2 * g2) * 0.45);
                let s = y * self.aenv.next() * gain;
                left[i] += s;
                right[i] += s;
            }
            start += len;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Pedal Bass",
        tags: &["bass", "deep", "classic", "pedal"],
        params: &[],
    },
    Preset {
        name: "Arena Drone",
        tags: &["bass", "drone", "huge", "prog"],
        params: &[
            ("octave", 0.0),
            ("beat", 0.4),
            ("cutoff", 180.0),
            ("emphasis", 0.3),
            ("contour", 0.3),
            ("f_attack", 0.5),
            ("attack", 0.2),
            ("release", 1.5),
        ],
    },
    Preset {
        name: "Plucked Pedal",
        tags: &["bass", "pluck", "percussive", "decay"],
        params: &[
            ("sustain", 0.0),
            ("decay", 0.8),
            ("cutoff", 200.0),
            ("contour", 0.7),
            ("f_decay", 0.25),
            ("f_sustain", 0.0),
            ("vel_sens", 0.4),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "Fifth Pedal",
        tags: &["bass", "fifths", "power", "rock"],
        params: &[
            ("interval", 7.0),
            ("beat", 0.1),
            ("cutoff", 300.0),
            ("emphasis", 0.15),
        ],
    },
    Preset {
        name: "Tuba",
        tags: &["brass", "bass", "tuba", "warm"],
        params: &[
            ("pulse", 1.0),
            ("mix", 0.4),
            ("cutoff", 150.0),
            ("contour", 0.6),
            ("f_attack", 0.08),
            ("f_decay", 0.6),
            ("f_sustain", 0.4),
            ("attack", 0.04),
            ("vel_filter", 0.5),
        ],
    },
    Preset {
        name: "Resonant Sweep Bass",
        tags: &["bass", "sweep", "resonant", "synthwave"],
        params: &[
            ("cutoff", 120.0),
            ("emphasis", 0.65),
            ("contour", 0.8),
            ("f_attack", 0.3),
            ("f_decay", 1.0),
            ("f_sustain", 0.1),
        ],
    },
    Preset {
        name: "Gliding Sub",
        tags: &["bass", "sub", "glide", "smooth"],
        params: &[
            ("octave", 0.0),
            ("beat", 0.05),
            ("cutoff", 120.0),
            ("contour", 0.2),
            ("emphasis", 0.0),
            ("glide", 0.15),
            ("gain", 3.0),
        ],
    },
    Preset {
        name: "Octave Growl",
        tags: &["bass", "growl", "aggressive", "octave"],
        params: &[
            ("octave", 2.0),
            ("interval", -12.0),
            ("pulse", 1.0),
            ("cutoff", 400.0),
            ("emphasis", 0.45),
            ("contour", 0.5),
            ("f_decay", 0.3),
            ("f_sustain", 0.2),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn render(s: &mut Taurus, n: usize) -> Vec<f32> {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        l
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Taurus::new(48_000.0);
        s.note_on(36, 1.0);
        let l = render(&mut s, 9_600);
        assert!(l.iter().all(|x| x.is_finite()));
        let p = peak(&l);
        assert!(p > 0.05 && p < 0.9, "peak {p}");
        s.note_off(36);
        render(&mut s, 24_000);
        assert!(peak(&render(&mut s, 4_800)) < 1e-3);
    }

    #[test]
    fn the_lowest_held_key_sounds() {
        let mut s = Taurus::new(48_000.0);
        s.note_on(43, 1.0);
        assert_eq!(s.glide.target(), 43.0);
        s.note_on(48, 1.0);
        assert_eq!(s.glide.target(), 43.0, "a higher key does not take over");
        s.note_on(36, 1.0);
        assert_eq!(s.glide.target(), 36.0);
        s.note_off(36);
        assert_eq!(s.glide.target(), 43.0, "back to the lowest still held");
        s.note_off(43);
        s.note_off(48);
        assert_eq!(s.down, 0);
    }

    #[test]
    fn sustain_off_lets_a_held_note_decay() {
        let held = |sustain: f32| {
            let mut s = Taurus::new(48_000.0);
            s.set_param("sustain", sustain);
            s.set_param("decay", 0.3);
            s.note_on(36, 1.0);
            render(&mut s, 24_000);
            peak(&render(&mut s, 4_800))
        };
        assert!(held(0.0) < 0.1 * held(1.0));
    }

    #[test]
    fn full_emphasis_stays_finite() {
        let mut s = Taurus::new(48_000.0);
        s.set_param("emphasis", 1.0);
        s.set_param("contour", 1.0);
        for p in [12, 36, 60, 96] {
            s.note_on(p, 1.0);
            let l = render(&mut s, 9_600);
            assert!(l.iter().all(|x| x.is_finite()));
            assert!(peak(&l) < 1.5);
            s.note_off(p);
        }
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = Taurus::new(48_000.0);
        s.set_param("beat", 0.0);
        s.set_param("octave", 2.0);
        s.set_param("cutoff", 2_000.0);
        crate::wheels::test_util::check_wheels(&mut s, 45, 0.9);
    }

    #[test]
    fn presets_are_valid_tagged_and_in_range() {
        assert!((8..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}", preset.name);
            let mut s = Taurus::new(48_000.0);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            for pitch in [24, 36, 48] {
                s.note_on(pitch, 1.0);
                let l = render(&mut s, 12_000);
                assert!(l.iter().all(|x| x.is_finite()), "{}", preset.name);
                let p = peak(&l);
                assert!(p > 0.02 && p < 1.0, "{} at {pitch}: peak {p}", preset.name);
                s.note_off(pitch);
                render(&mut s, 4_800);
            }
        }
    }
}
