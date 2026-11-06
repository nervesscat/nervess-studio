//! Bit depth and sample-rate reduction: the sound of early samplers and game consoles.
//! The reference for how an effect is written.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};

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

static PRESETS: &[Preset] = &[
    Preset {
        name: "8-Bit Console",
        tags: &["chiptune", "lofi", "synth"],
        params: &[("bits", 8.0), ("rate", 16_000.0), ("mix", 1.0)],
    },
    Preset {
        name: "NES Crunch",
        tags: &["chiptune", "aggressive", "synth"],
        params: &[("bits", 4.0), ("rate", 11_025.0), ("mix", 1.0)],
    },
    Preset {
        name: "12-Bit Drum Sampler",
        tags: &["drums", "vintage", "80s", "lofi"],
        params: &[("bits", 12.0), ("rate", 26_040.0), ("mix", 1.0)],
    },
    Preset {
        name: "Drum Bus Grit",
        tags: &["drums", "bus", "lofi"],
        params: &[("bits", 10.0), ("rate", 18_000.0), ("mix", 0.5)],
    },
    Preset {
        name: "Telephone Crush",
        tags: &["vocal", "lofi", "dark", "fx"],
        params: &[("bits", 6.0), ("rate", 6000.0), ("mix", 1.0)],
    },
    Preset {
        name: "Gentle Dust",
        tags: &["subtle", "lofi", "warm", "mix"],
        params: &[("bits", 12.0), ("rate", 32_000.0), ("mix", 0.35)],
    },
    Preset {
        name: "Total Destroyer",
        tags: &["aggressive", "fx", "lofi"],
        params: &[("bits", 3.0), ("rate", 2500.0), ("mix", 1.0)],
    },
    Preset {
        name: "Parallel Fizz",
        tags: &["bright", "aggressive", "drums", "bus"],
        params: &[("bits", 5.0), ("rate", 48_000.0), ("mix", 0.4)],
    },
    Preset {
        name: "Aliased Bass",
        tags: &["bass", "dark", "aggressive"],
        params: &[("bits", 7.0), ("rate", 4000.0), ("mix", 0.6)],
    },
    Preset {
        name: "Handheld Voice",
        tags: &["chiptune", "vocal", "lofi"],
        params: &[("bits", 4.0), ("rate", 8192.0), ("mix", 1.0)],
    },
];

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

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_use_real_params_in_range() {
        assert!((6..=32).contains(&PRESETS.len()));
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!((info.min..=info.max).contains(v), "{} {id}", p.name);
            }
        }
    }
}
