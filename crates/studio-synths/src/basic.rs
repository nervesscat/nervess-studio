//! A plain polyphonic subtractive synth: one oscillator, a state-variable filter, an amp envelope.
//! The reference for how an instrument is written; the retro synths build on the same pieces.

use studio_device::{midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Unit};
use studio_dsp::{Adsr, PolyBlepOsc, Svf, Waveform};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.basic",
    name: "Basic",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "Simple polyphonic subtractive synth: one oscillator, resonant low-pass, ADSR.",
    params: &[
        ParamInfo::choice("wave", "Wave", &["Sine", "Saw", "Square", "Triangle"], 1).group("Osc"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 2_000.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.2, Unit::Normal).group("Filter"),
        ParamInfo::new("attack", "Attack", 0.0, 5.0, 0.005, Unit::Seconds).group("Amp"),
        ParamInfo::new("decay", "Decay", 0.0, 5.0, 0.3, Unit::Seconds).group("Amp"),
        ParamInfo::new("sustain", "Sustain", 0.0, 1.0, 0.7, Unit::Normal).group("Amp"),
        ParamInfo::new("release", "Release", 0.0, 10.0, 0.3, Unit::Seconds).group("Amp"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, -12.0, Unit::Db),
    ],
};

const VOICES: usize = 8;

struct Voice {
    pitch: u8,
    velocity: f32,
    osc: PolyBlepOsc,
    filter: Svf,
    env: Adsr,
    age: u64,
}

pub struct Basic {
    sr: f32,
    voices: Vec<Voice>,
    wave: Waveform,
    cutoff: f32,
    resonance: f32,
    adsr: [f32; 4],
    gain: f32,
    clock: u64,
}

impl Basic {
    pub fn new(sample_rate: f32) -> Self {
        let voices = (0..VOICES)
            .map(|_| Voice {
                pitch: 0,
                velocity: 0.0,
                osc: PolyBlepOsc::new(Waveform::Saw),
                filter: Svf::default(),
                env: Adsr::default(),
                age: 0,
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            voices,
            wave: Waveform::Saw,
            cutoff: 2_000.0,
            resonance: 0.2,
            adsr: [0.005, 0.3, 0.7, 0.3],
            gain: studio_device::db_to_gain(-12.0),
            clock: 0,
        };
        s.update_envs();
        s
    }

    fn update_envs(&mut self) {
        let [a, d, s, r] = self.adsr;
        for v in &mut self.voices {
            v.env.set(a, d, s, r, self.sr);
        }
    }
}

impl Instrument for Basic {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "wave" => {
                self.wave = match value.round() as i32 {
                    0 => Waveform::Sine,
                    2 => Waveform::Square,
                    3 => Waveform::Triangle,
                    _ => Waveform::Saw,
                }
            }
            "cutoff" => self.cutoff = value,
            "resonance" => self.resonance = value,
            "attack" => self.adsr[0] = value,
            "decay" => self.adsr[1] = value,
            "sustain" => self.adsr[2] = value,
            "release" => self.adsr[3] = value,
            "gain" => self.gain = studio_device::db_to_gain(value),
            _ => return,
        }
        self.update_envs();
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        // Free voice, else the oldest one.
        let i = self
            .voices
            .iter()
            .position(|v| !v.env.is_active())
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        let v = &mut self.voices[i];
        v.pitch = pitch;
        v.velocity = velocity;
        v.age = self.clock;
        v.osc.waveform = self.wave;
        v.osc.set_freq(midi_to_hz(pitch as f32), self.sr);
        v.env.gate_on();
    }

    fn note_off(&mut self, pitch: u8) {
        for v in self.voices.iter_mut().filter(|v| v.pitch == pitch) {
            v.env.gate_off();
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.env.gate_off();
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        for v in self.voices.iter_mut().filter(|v| v.env.is_active()) {
            v.filter.set(self.cutoff, self.resonance, self.sr);
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                let s = v.filter.process(v.osc.next()).low * v.env.next() * v.velocity * self.gain;
                *l += s;
                *r += s;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Basic::new(48_000.0);
        s.note_on(60, 1.0);
        let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
        s.render(&mut l, &mut r);
        let peak = l.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.01, "peak {peak}");
        s.note_off(60);
        for _ in 0..20 {
            l.fill(0.0);
            r.fill(0.0);
            s.render(&mut l, &mut r);
        }
        assert!(l.iter().all(|x| x.abs() < 1e-3));
    }
}
