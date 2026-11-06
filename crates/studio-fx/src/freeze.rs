//! Granular freeze / smear. The input is written continuously into a few seconds of buffer, and a
//! pool of Hann-windowed grains reads it back: each grain starts a little behind the write head
//! (plus a random `spray`), plays `size` long at the `pitch` ratio and sits somewhere in the
//! stereo field set by `spread`.
//!
//! With Freeze off the grains follow the live input, smearing it into a cloud a grain or so
//! behind. With Freeze on the buffer stops recording, and the grains keep drawing from what it
//! held at that moment: a sustained cloud of the captured sound, for as long as Freeze stays on.

use std::f32::consts::FRAC_PI_4;
use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::Rng;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.freeze",
    name: "Freeze",
    role: DeviceRole::Effect,
    category: "Granular",
    description: "Granular freeze and smear: a cloud of grains drawn from the last few seconds, \
                  held as an endless drone when Freeze is on. Grain size, density, spray, \
                  pitch and stereo spread.",
    params: &[
        ParamInfo::new("freeze", "Freeze", 0.0, 1.0, 0.0, Unit::Toggle),
        ParamInfo::new("size", "Grain Size", 10.0, 500.0, 120.0, Unit::Ms).group("Grains"),
        ParamInfo::new("density", "Density", 0.0, 1.0, 0.5, Unit::Normal).group("Grains"),
        ParamInfo::new("spray", "Spray", 0.0, 1_000.0, 60.0, Unit::Ms).group("Grains"),
        ParamInfo::new("pitch", "Pitch", -24.0, 24.0, 0.0, Unit::Semitones).group("Grains"),
        ParamInfo::new("spread", "Stereo Spread", 0.0, 1.0, 0.5, Unit::Normal),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.5, Unit::Normal),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Infinite Pad",
        tags: &["freeze", "pad", "drone", "ambient", "sustain"],
        params: &[
            ("freeze", 1.0),
            ("size", 250.0),
            ("density", 0.8),
            ("spray", 300.0),
            ("spread", 0.8),
            ("mix", 0.7),
        ],
    },
    Preset {
        name: "Soft Smear",
        tags: &["smear", "blur", "subtle", "vocal"],
        params: &[
            ("size", 90.0),
            ("density", 0.6),
            ("spray", 40.0),
            ("mix", 0.35),
        ],
    },
    Preset {
        name: "Octave Shimmer Cloud",
        tags: &["shimmer", "octave", "up", "bright", "ambient"],
        params: &[
            ("pitch", 12.0),
            ("size", 180.0),
            ("density", 0.7),
            ("spray", 200.0),
            ("spread", 1.0),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Sub Drone",
        tags: &["drone", "down", "dark", "freeze", "cinematic"],
        params: &[
            ("freeze", 1.0),
            ("pitch", -12.0),
            ("size", 400.0),
            ("density", 0.7),
            ("spray", 500.0),
            ("mix", 0.6),
        ],
    },
    Preset {
        name: "Glitch Dust",
        tags: &["glitch", "sparse", "texture", "idm"],
        params: &[
            ("size", 20.0),
            ("density", 0.1),
            ("spray", 800.0),
            ("spread", 1.0),
            ("mix", 0.6),
        ],
    },
    Preset {
        name: "Frozen Chord",
        tags: &["freeze", "chord", "hold", "keys"],
        params: &[
            ("freeze", 1.0),
            ("size", 150.0),
            ("density", 0.9),
            ("spray", 80.0),
            ("spread", 0.4),
            ("mix", 1.0),
        ],
    },
    Preset {
        name: "Wide Wash",
        tags: &["wide", "wash", "stereo", "reverb-like"],
        params: &[
            ("size", 300.0),
            ("density", 1.0),
            ("spray", 600.0),
            ("spread", 1.0),
            ("mix", 0.5),
        ],
    },
    Preset {
        name: "Fifth Above Smear",
        tags: &["fifth", "harmony", "smear", "lead"],
        params: &[
            ("pitch", 7.0),
            ("size", 110.0),
            ("density", 0.6),
            ("spray", 100.0),
            ("mix", 0.35),
        ],
    },
];

/// Grains alive at once at most.
const MAX_GRAINS: usize = 32;
const MAX_SIZE_MS: f32 = 500.0;
const MAX_SPRAY_MS: f32 = 1_000.0;
const MAX_RATIO: f32 = 4.0;
/// Overlapping grains at density 0 and 1.
const MIN_OVERLAP: f32 = 1.0;
const MAX_OVERLAP: f32 = 12.0;

#[derive(Clone, Copy, Default)]
struct Grain {
    active: bool,
    /// Read position in the buffer, in samples (fractional, wrapped on read).
    pos: f32,
    rate: f32,
    age: usize,
    len: usize,
    gain_l: f32,
    gain_r: f32,
}

pub struct Freeze {
    sr: f32,
    frozen: bool,
    size_ms: f32,
    density: f32,
    spray_ms: f32,
    ratio: f32,
    spread: f32,
    mix: f32,
    buf: [Vec<f32>; 2],
    mask: usize,
    /// Index of the latest sample written.
    head: usize,
    grains: [Grain; MAX_GRAINS],
    until_next: f32,
    rng: Rng,
}

impl Freeze {
    pub fn new(sample_rate: f32) -> Self {
        let need = (MAX_SIZE_MS * MAX_RATIO + MAX_SPRAY_MS) * 0.001 * sample_rate;
        let len = (need.ceil() as usize + 64).next_power_of_two();
        Self {
            sr: sample_rate,
            frozen: false,
            size_ms: 120.0,
            density: 0.5,
            spray_ms: 60.0,
            ratio: 1.0,
            spread: 0.5,
            mix: 0.5,
            buf: [vec![0.0; len], vec![0.0; len]],
            mask: len - 1,
            head: 0,
            grains: [Grain::default(); MAX_GRAINS],
            until_next: 0.0,
            rng: Rng::new(0xf2ee2e),
        }
    }

    fn overlap(&self) -> f32 {
        MIN_OVERLAP + (MAX_OVERLAP - MIN_OVERLAP) * self.density
    }

    fn spawn(&mut self) {
        let Some(slot) = self.grains.iter().position(|g| !g.active) else {
            return;
        };
        let len = (self.size_ms * 0.001 * self.sr).max(16.0);
        // Far enough behind the head that the grain never reads past it, live or frozen.
        let behind = len * self.ratio.max(1.0)
            + self.rng.next_unit() * self.spray_ms * 0.001 * self.sr
            + 4.0;
        let pan = self.rng.next_f32() * self.spread;
        let angle = (pan + 1.0) * FRAC_PI_4;
        self.grains[slot] = Grain {
            active: true,
            pos: self.head as f32 - behind + self.buf[0].len() as f32,
            rate: self.ratio,
            age: 0,
            len: len as usize,
            gain_l: angle.cos() * std::f32::consts::SQRT_2,
            gain_r: angle.sin() * std::f32::consts::SQRT_2,
        };
    }

    #[inline]
    fn read(&self, ch: usize, pos: f32) -> f32 {
        let i = pos as usize;
        let f = pos - i as f32;
        let b = &self.buf[ch];
        let a = b[i & self.mask];
        a + (b[(i + 1) & self.mask] - a) * f
    }
}

impl Effect for Freeze {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "freeze" => self.frozen = value >= 0.5,
            "size" => self.size_ms = value.clamp(10.0, MAX_SIZE_MS),
            "density" => self.density = value.clamp(0.0, 1.0),
            "spray" => self.spray_ms = value.clamp(0.0, MAX_SPRAY_MS),
            "pitch" => self.ratio = (value.clamp(-24.0, 24.0) / 12.0).exp2(),
            "spread" => self.spread = value.clamp(0.0, 1.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let overlap = self.overlap();
        let interval = (self.size_ms * 0.001 * self.sr / overlap).max(1.0);
        // Hann grains overlapping `overlap` deep sum to about overlap/2 when correlated and
        // sqrt(3 * overlap / 8) when not; scale between the two.
        let norm = 1.0 / (0.5 * overlap).sqrt().max(0.5);
        let wrap = self.buf[0].len() as f32;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if !self.frozen {
                self.head = (self.head + 1) & self.mask;
                self.buf[0][self.head] = *l;
                self.buf[1][self.head] = *r;
            }
            self.until_next -= 1.0;
            if self.until_next <= 0.0 {
                self.spawn();
                self.until_next += interval * (0.75 + 0.5 * self.rng.next_unit());
            }
            let (mut wl, mut wr) = (0.0, 0.0);
            for k in 0..MAX_GRAINS {
                let g = self.grains[k];
                if !g.active {
                    continue;
                }
                let phase = g.age as f32 / g.len as f32;
                let s = (std::f32::consts::PI * phase).sin();
                let w = s * s;
                wl += self.read(0, g.pos) * w * g.gain_l;
                wr += self.read(1, g.pos) * w * g.gain_r;
                let g = &mut self.grains[k];
                g.age += 1;
                g.pos += g.rate;
                if g.pos >= wrap * 2.0 {
                    g.pos -= wrap;
                }
                if g.age >= g.len {
                    g.active = false;
                }
            }
            *l = *l * (1.0 - self.mix) + wl * norm * self.mix;
            *r = *r * (1.0 - self.mix) + wr * norm * self.mix;
        }
    }

    fn reset(&mut self) {
        for b in &mut self.buf {
            b.fill(0.0);
        }
        for g in &mut self.grains {
            g.active = false;
        }
        self.head = 0;
        self.until_next = 0.0;
        self.rng = Rng::new(0xf2ee2e);
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 * 330.0 * studio_dsp::TAU / SR).sin() * 0.5)
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn run(f: &mut Freeze, l: &mut [f32], r: &mut [f32]) {
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            f.process(a, b);
        }
    }

    #[test]
    fn presets_in_range() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
    }

    #[test]
    fn smear_makes_sound_and_its_tail_dies_without_freeze() {
        let mut f = Freeze::new(SR);
        f.set_param("mix", 1.0);
        let mut l = sine(12_000);
        let mut r = l.clone();
        run(&mut f, &mut l, &mut r);
        let level = rms(&l[6_000..]);
        assert!(level > 0.1 && level < 1.0, "cloud rms {level}");
        let mut l = vec![0.0; 36_000];
        let mut r = l.clone();
        run(&mut f, &mut l, &mut r);
        let tail = l[24_000..]
            .iter()
            .chain(&r[24_000..])
            .fold(0f32, |m, x| m.max(x.abs()));
        assert_eq!(tail, 0.0);
    }

    #[test]
    fn freeze_holds_the_captured_sound_then_reset_clears() {
        let mut f = Freeze::new(SR);
        f.set_param("mix", 1.0);
        f.set_param("density", 1.0);
        let mut l = sine(12_000);
        let mut r = l.clone();
        run(&mut f, &mut l, &mut r);
        f.set_param("freeze", 1.0);
        let mut l = vec![0.0; 36_000];
        let mut r = l.clone();
        run(&mut f, &mut l, &mut r);
        let held = rms(&l[24_000..]);
        assert!(held > 0.1, "frozen cloud rms {held}");
        assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 2.0));
        f.reset();
        let mut l = vec![0.0; 4_800];
        let mut r = l.clone();
        run(&mut f, &mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0));
    }

    #[test]
    fn extremes_stay_finite_and_spread_widens() {
        for (size, density, pitch) in [(10.0, 1.0, 24.0), (500.0, 1.0, -24.0), (500.0, 0.0, 24.0)] {
            let mut f = Freeze::new(SR);
            f.set_param("size", size);
            f.set_param("density", density);
            f.set_param("pitch", pitch);
            f.set_param("spray", 1_000.0);
            f.set_param("spread", 1.0);
            f.set_param("mix", 1.0);
            let mut l = sine(24_000);
            let mut r = l.clone();
            run(&mut f, &mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 3.0));
            // Long grains still read the silence before the input in half a second.
            if size < 100.0 {
                let diff = l
                    .iter()
                    .zip(&r)
                    .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
                assert!(diff > 0.01, "sides identical at size {size}");
            }
        }
    }
}
