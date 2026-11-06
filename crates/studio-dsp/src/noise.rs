//! Noise sources: a seedable random generator, white and pink noise, and vinyl crackle.
//! All are allocation-free and deterministic for a given seed.

/// xorshift32: fast, small, good enough for audio noise.
#[derive(Debug, Clone)]
pub struct Rng {
    state: u32,
}

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self { state: seed.max(1) }
    }

    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        x
    }

    /// Uniform in 0..1.
    #[inline]
    pub fn next_unit(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16_777_216.0)
    }

    /// Uniform in -1..1.
    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        self.next_unit() * 2.0 - 1.0
    }
}

/// Flat-spectrum noise, -1..1.
#[derive(Debug, Clone)]
pub struct WhiteNoise {
    rng: Rng,
}

impl WhiteNoise {
    pub fn new(seed: u32) -> Self {
        Self {
            rng: Rng::new(seed),
        }
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        self.rng.next_f32()
    }
}

/// -3 dB/octave noise (Paul Kellet's refined filter), roughly -1..1: tape hiss, air.
#[derive(Debug, Clone)]
pub struct PinkNoise {
    rng: Rng,
    /// The generator as seeded, to start the same sequence again on reset.
    start: Rng,
    b: [f32; 7],
}

impl PinkNoise {
    pub fn new(seed: u32) -> Self {
        Self {
            rng: Rng::new(seed),
            start: Rng::new(seed),
            b: [0.0; 7],
        }
    }

    /// Back to the start of the sequence, so renders after a reset repeat exactly.
    pub fn reset(&mut self) {
        self.rng = self.start.clone();
        self.b = [0.0; 7];
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        let w = self.rng.next_f32();
        let b = &mut self.b;
        b[0] = 0.99886 * b[0] + w * 0.055_517_9;
        b[1] = 0.99332 * b[1] + w * 0.075_075_9;
        b[2] = 0.969 * b[2] + w * 0.153_852;
        b[3] = 0.8665 * b[3] + w * 0.310_485_6;
        b[4] = 0.55 * b[4] + w * 0.532_952_2;
        b[5] = -0.7616 * b[5] - w * 0.016_898;
        let y = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + w * 0.5362;
        b[6] = w * 0.115_926;
        (y * 0.11).clamp(-1.0, 1.0)
    }
}

/// Vinyl surface noise: sparse random clicks (short decaying bursts) and the occasional
/// bigger, longer pop. `density` is clicks per second, `size` (0..1) scales their level and
/// length.
#[derive(Debug, Clone)]
pub struct Crackle {
    rng: Rng,
    start: Rng,
    chance: f32,
    size: f32,
    sr: f32,
    env: f32,
    decay: f32,
    polarity: f32,
    clicks: u32,
}

impl Crackle {
    pub fn new(seed: u32, sample_rate: f32) -> Self {
        let mut c = Self {
            rng: Rng::new(seed),
            start: Rng::new(seed),
            chance: 0.0,
            size: 0.5,
            sr: sample_rate,
            env: 0.0,
            decay: 0.0,
            polarity: 1.0,
            clicks: 0,
        };
        c.set(5.0, 0.5);
        c
    }

    pub fn set(&mut self, density: f32, size: f32) {
        self.chance = (density.max(0.0) / self.sr).min(1.0);
        self.size = size.clamp(0.0, 1.0);
    }

    /// Clicks started since construction (for tests and meters).
    pub fn clicks(&self) -> u32 {
        self.clicks
    }

    /// Back to the start of the sequence, so renders after a reset repeat exactly.
    pub fn reset(&mut self) {
        self.rng = self.start.clone();
        self.env = 0.0;
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        if self.rng.next_unit() < self.chance {
            self.clicks += 1;
            let pop = self.rng.next_unit() < 0.04;
            let level = self.rng.next_unit();
            let (amp, ms) = if pop {
                (0.6 + 0.4 * level, 1.5 + 2.5 * self.size)
            } else {
                (0.05 + 0.45 * level * level, 0.05 + 0.4 * self.size)
            };
            self.env = amp * (0.3 + 0.7 * self.size);
            self.decay = (-1.0 / (ms * 0.001 * self.sr)).exp();
            self.polarity = if self.rng.next_u32() & 1 == 0 {
                1.0
            } else {
                -1.0
            };
        }
        if self.env < 1e-5 {
            return 0.0;
        }
        // A crackle is a burst, not a pure impulse: a little noise rides on the decay.
        let y = self.env * (0.7 * self.polarity + 0.3 * self.rng.next_f32());
        self.env *= self.decay;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_in_range_and_crackle_density() {
        let mut w = WhiteNoise::new(3);
        let mut p = PinkNoise::new(4);
        let (mut sum_w, mut sum_p) = (0.0f32, 0.0f32);
        for _ in 0..48_000 {
            let (a, b) = (w.next(), p.next());
            assert!(a.abs() <= 1.0 && b.abs() <= 1.0);
            sum_w += a * a;
            sum_p += b * b;
        }
        assert!(sum_w > 1000.0 && sum_p > 100.0);

        let sr = 48_000.0;
        let mut c = Crackle::new(9, sr);
        c.set(20.0, 0.5);
        let mut peak = 0f32;
        for _ in 0..(sr as usize) {
            peak = peak.max(c.next().abs());
        }
        // ~20 clicks in a second (Poisson: well within 8..35).
        assert!((8..=35).contains(&c.clicks()), "{}", c.clicks());
        assert!(peak > 0.01 && peak <= 1.0);
    }
}
