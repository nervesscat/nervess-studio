//! Rotary speaker (Leslie 122/147): the organ's tube preamp, then a treble horn and a bass
//! drum spinning at their own speeds with their own inertia, picked up by two microphones
//! and darkened by the cabinet. Switching Slow (chorale) and Fast (tremolo) ramps the rotors
//! like the real motors: the light horn in about a second, the heavy drum over several, so
//! the speed-up and the brake are part of the sound.
//!
//! No latency is reported: the rotors' Doppler delay (about a millisecond around the mic
//! distance) is part of the sound, as it is for a miked cabinet next to a DI.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::saturate::{tanh_fast, tube};
use studio_dsp::{Rotary as RotaryDsp, RotarySpeed, Smoother, Svf};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.rotary",
    name: "Rotary",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Leslie 122/147 rotary speaker: horn and drum with real spin-up and brake \
                  ramps between chorale and tremolo, tube preamp drive, mic spread and \
                  cabinet tone. Organ, Rhodes, guitar, vocals.",
    params: &[
        ParamInfo::choice("speed", "Speed", &["Stop", "Slow", "Fast"], 1),
        ParamInfo::new("ramp", "Ramp", 0.0, 1.0, 0.5, Unit::Normal),
        ParamInfo::new("balance", "Horn/Drum", -1.0, 1.0, 0.0, Unit::Normal),
        ParamInfo::new("drive", "Drive", 0.0, 1.0, 0.0, Unit::Normal),
        ParamInfo::new("spread", "Mic Spread", 0.0, 1.0, 0.8, Unit::Normal),
        ParamInfo::new("tone", "Cabinet", 1_500.0, 16_000.0, 7_000.0, Unit::Hz),
        ParamInfo::new("horn_slow", "Horn Slow", 0.3, 2.0, 0.8, Unit::Hz).group("Rotors"),
        ParamInfo::new("horn_fast", "Horn Fast", 4.0, 9.0, 6.7, Unit::Hz).group("Rotors"),
        ParamInfo::new("drum_slow", "Drum Slow", 0.2, 2.0, 0.7, Unit::Hz).group("Rotors"),
        ParamInfo::new("drum_fast", "Drum Fast", 3.0, 8.0, 5.9, Unit::Hz).group("Rotors"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Chorale",
        tags: &["organ", "slow", "classic", "gospel"],
        params: &[("speed", 1.0)],
    },
    Preset {
        name: "Tremolo",
        tags: &["organ", "fast", "classic", "rock"],
        params: &[("speed", 2.0)],
    },
    Preset {
        name: "Gritty 122",
        tags: &["organ", "drive", "rock", "overdrive"],
        params: &[("speed", 2.0), ("drive", 0.65), ("tone", 5_500.0)],
    },
    Preset {
        name: "Brake",
        tags: &["stop", "brake", "organ", "static"],
        params: &[("speed", 0.0), ("ramp", 0.35), ("drive", 0.2)],
    },
    Preset {
        name: "Lazy Ramp",
        tags: &["slow ramp", "organ", "swell", "dramatic"],
        params: &[("speed", 2.0), ("ramp", 0.1)],
    },
    Preset {
        name: "Quick Switch",
        tags: &["fast ramp", "organ", "punchy"],
        params: &[("speed", 2.0), ("ramp", 0.9)],
    },
    Preset {
        name: "Rhodes Swirl",
        tags: &["rhodes", "keys", "soft", "wide"],
        params: &[
            ("speed", 1.0),
            ("horn_slow", 1.1),
            ("spread", 1.0),
            ("tone", 9_000.0),
            ("mix", 0.75),
        ],
    },
    Preset {
        name: "Guitar Vibratone",
        tags: &["guitar", "vibratone", "70s", "mid"],
        params: &[
            ("speed", 2.0),
            ("balance", 0.6),
            ("drive", 0.3),
            ("tone", 4_500.0),
            ("horn_fast", 5.5),
        ],
    },
    Preset {
        name: "Vocal Leslie",
        tags: &["vocal", "psychedelic", "60s", "beatles"],
        params: &[
            ("speed", 2.0),
            ("balance", 0.4),
            ("tone", 6_000.0),
            ("mix", 0.8),
        ],
    },
    Preset {
        name: "Drum Only",
        tags: &["bass", "drum rotor", "dark", "throb"],
        params: &[("speed", 1.0), ("balance", -1.0), ("tone", 3_000.0)],
    },
];

/// Level makeup for the rotors' average amplitude modulation, so the wet sits at about the
/// input's level.
const MAKEUP: f32 = 1.15;

/// The cabinet's power amp: clean up to full scale, rounding peaks beyond it off into ±2
/// (the band split and the rotors' differing delays let sharp edges overshoot).
#[inline]
fn power_amp(x: f32) -> f32 {
    let a = x.abs();
    if a <= 1.0 {
        x
    } else {
        (1.0 + tanh_fast(a - 1.0)).copysign(x)
    }
}

pub struct Rotary {
    sr: f32,
    dsp: RotaryDsp,
    speed: usize,
    ramp: f32,
    horn_gain: Smoother,
    drum_gain: Smoother,
    drive: f32,
    mix: Smoother,
    rates: [f32; 4],
    tone: [Svf; 2],
}

impl Rotary {
    pub fn new(sample_rate: f32) -> Self {
        let mut r = Self {
            sr: sample_rate,
            dsp: RotaryDsp::new(sample_rate),
            speed: 1,
            ramp: 0.5,
            horn_gain: Smoother::new(1.0, 20.0, sample_rate),
            drum_gain: Smoother::new(1.0, 20.0, sample_rate),
            drive: 0.0,
            mix: Smoother::new(1.0, 20.0, sample_rate),
            rates: [0.8, 6.7, 0.7, 5.9],
            tone: [Svf::default(), Svf::default()],
        };
        r.dsp.set_mic_spread(0.8);
        r.set_tone(7_000.0);
        r.update_ramp();
        r
    }

    fn set_tone(&mut self, hz: f32) {
        for f in &mut self.tone {
            f.set(hz, 0.0, self.sr);
        }
    }

    /// Ramp 0.5 is the real motors: the horn's time constant 0.35 s up (it gets to speed in
    /// about a second) and 0.45 s braking, the drum's 1.8 s up and 2.4 s braking (five to
    /// seven seconds). Each step of 0.25 halves or doubles them.
    fn update_ramp(&mut self) {
        let k = 4f32.powf(1.0 - 2.0 * self.ramp);
        self.dsp
            .set_spin_times((0.35 * k, 0.45 * k), (1.8 * k, 2.4 * k));
    }

    fn update_speed(&mut self) {
        let [hs, hf, ds, df] = self.rates;
        self.dsp.set_rates((hs, ds), (hf, df));
        self.dsp.set_speed(match self.speed {
            0 => RotarySpeed::Stop,
            1 => RotarySpeed::Slow,
            _ => RotarySpeed::Fast,
        });
    }

    /// Current horn and drum speeds in Hz.
    pub fn rotor_hz(&self) -> (f32, f32) {
        (self.dsp.horn_hz(), self.dsp.drum_hz())
    }
}

impl Effect for Rotary {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "speed" => {
                self.speed = value.round().clamp(0.0, 2.0) as usize;
                self.update_speed();
            }
            "ramp" => {
                self.ramp = value.clamp(0.0, 1.0);
                self.update_ramp();
            }
            "balance" => {
                let b = value.clamp(-1.0, 1.0);
                self.horn_gain.target = (1.0 + b).min(1.0);
                self.drum_gain.target = (1.0 - b).min(1.0);
            }
            "drive" => self.drive = value.clamp(0.0, 1.0),
            "spread" => self.dsp.set_mic_spread(value),
            "tone" => self.set_tone(value.clamp(1_500.0, 16_000.0)),
            "horn_slow" | "horn_fast" | "drum_slow" | "drum_fast" => {
                let (i, lo, hi) = match id {
                    "horn_slow" => (0, 0.3, 2.0),
                    "horn_fast" => (1, 4.0, 9.0),
                    "drum_slow" => (2, 0.2, 2.0),
                    _ => (3, 3.0, 8.0),
                };
                self.rates[i] = value.clamp(lo, hi);
                self.update_speed();
            }
            "mix" => self.mix.target = value.clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        // The 122's preamp: a biased tube stage, clean at 0 and growling towards 1.
        let gain = 1.0 + 11.0 * self.drive * self.drive;
        let bias = 0.25 * self.drive;
        let makeup = 1.0 / (1.0 + 1.5 * self.drive);
        let blend = (self.drive * 5.0).min(1.0);
        let [tl, tr] = &mut self.tone;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (dl, dr) = (*l, *r);
            let x = 0.5 * (dl + dr);
            let x = x + (tube(x * gain, bias) * makeup - x) * blend;
            let [(hl, hr), (ml, mr)] = self.dsp.process_split(x);
            let (gh, gd) = (self.horn_gain.next(), self.drum_gain.next());
            let wl = power_amp(tl.process((hl * gh + ml * gd) * MAKEUP).low);
            let wr = power_amp(tr.process((hr * gh + mr * gd) * MAKEUP).low);
            let mix = self.mix.next();
            *l = dl + (wl - dl) * mix;
            *r = dr + (wr - dr) * mix;
        }
    }

    fn reset(&mut self) {
        self.dsp.reset();
        for f in &mut self.tone {
            f.reset();
        }
        self.horn_gain.snap();
        self.drum_gain.snap();
        self.mix.snap();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn noise(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| ((i * 7919) % 200) as f32 / 100.0 - 1.0)
            .collect()
    }

    #[test]
    fn presets_in_range_bounded_and_tail_dies() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
        for (drive, balance, speed) in [(1.0, 1.0, 2.0), (1.0, -1.0, 0.0), (0.0, 0.0, 1.0)] {
            let mut fx = Rotary::new(SR);
            fx.set_param("drive", drive);
            fx.set_param("balance", balance);
            fx.set_param("speed", speed);
            fx.set_param("tone", 16_000.0);
            fx.set_param("ramp", 1.0);
            fx.reset();
            let mut l = noise(24_000);
            let mut r: Vec<f32> = l.iter().map(|x| -x).collect();
            r[..12_000].copy_from_slice(&l[..12_000]);
            fx.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 2.0));
            let mut l = vec![0.0; 4_800];
            let mut r = vec![0.0; 4_800];
            fx.process(&mut l, &mut r);
            let tail = l[2_400..]
                .iter()
                .chain(&r[2_400..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-3, "tail {tail}");
        }
    }

    #[test]
    fn horn_ramps_to_fast_and_the_drum_lags() {
        let mut fx = Rotary::new(SR);
        fx.reset();
        assert!((fx.rotor_hz().0 - 0.8).abs() < 1e-3);
        fx.set_param("speed", 2.0);
        let mut l = vec![0.0; 12_000];
        let mut r = vec![0.0; 12_000];
        fx.process(&mut l, &mut r);
        let (h, d) = fx.rotor_hz();
        assert!(h > 2.5 && h < 5.5, "horn part way after 250 ms: {h}");
        assert!(d < 2.0, "the heavy drum is still slow: {d}");
        for _ in 0..3 {
            fx.process(&mut l, &mut r);
        }
        let (h, d) = fx.rotor_hz();
        assert!(h > 6.3 && h <= 6.7, "horn near fast after 1 s: {h}");
        assert!(d > 1.5 && d < 4.5, "drum still ramping after 1 s: {d}");
        // The fastest ramp gets the horn all the way there.
        fx.set_param("ramp", 1.0);
        fx.process(&mut l, &mut r);
        fx.process(&mut l, &mut r);
        assert!((fx.rotor_hz().0 - 6.7).abs() < 0.01);
    }
}
