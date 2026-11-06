//! Bit depth and sample-rate reduction: the sound of early samplers and game consoles.
//! The reference for how an effect is written.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Unit};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.bitcrush",
    name: "Bitcrush",
    role: DeviceRole::Effect,
    category: "Lo-fi",
    description: "Reduces bit depth and sample rate for gritty 8-bit and early-sampler textures.",
    params: &[
        ParamInfo::new("bits", "Bits", 1.0, 16.0, 8.0, Unit::Generic),
        ParamInfo::new("rate", "Rate", 500.0, 48_000.0, 11_025.0, Unit::Hz),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal),
    ],
};

pub struct Bitcrush {
    sr: f32,
    bits: f32,
    rate: f32,
    mix: f32,
    phase: f32,
    hold: (f32, f32),
}

impl Bitcrush {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sr: sample_rate,
            bits: 8.0,
            rate: 11_025.0,
            mix: 1.0,
            phase: 1.0,
            hold: (0.0, 0.0),
        }
    }
}

impl Effect for Bitcrush {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "bits" => self.bits = value.clamp(1.0, 16.0),
            "rate" => self.rate = value.clamp(1.0, self.sr),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let step = self.rate / self.sr;
        let levels = 2f32.powf(self.bits - 1.0);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.phase += step;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                self.hold = (
                    (*l * levels).round() / levels,
                    (*r * levels).round() / levels,
                );
            }
            *l += (self.hold.0 - *l) * self.mix;
            *r += (self.hold.1 - *r) * self.mix;
        }
    }

    fn reset(&mut self) {
        self.phase = 1.0;
        self.hold = (0.0, 0.0);
    }
}
