//! Sound-chip noise: the 15-bit linear-feedback shift registers of the NES 2A03 (long and the
//! metallic 93-step short mode) and the Game Boy DMG (15-bit and 7-bit), clocked at a chip rate
//! that is usually far above the sample rate.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LfsrKind {
    /// NES: feedback from bits 0 and 1, 32767-step hiss.
    NesLong,
    /// NES "mode" flag: feedback from bits 0 and 6, a pitched, metallic 93-step loop.
    NesShort,
    /// Game Boy: bits 0 xor 1 into bit 14.
    Gb15,
    /// Game Boy width flag: the same, also into bit 6, a buzzy 127-step loop.
    Gb7,
}

#[derive(Debug, Clone)]
pub struct Lfsr {
    state: u16,
    pub kind: LfsrKind,
}

impl Lfsr {
    pub fn new(kind: LfsrKind) -> Self {
        Self { state: 1, kind }
    }

    pub fn reset(&mut self) {
        self.state = match self.kind {
            LfsrKind::NesLong | LfsrKind::NesShort => 1,
            LfsrKind::Gb15 | LfsrKind::Gb7 => 0x7fff,
        };
    }

    /// The output: high while bit 0 is clear, as both chips gate their volume.
    #[inline]
    pub fn high(&self) -> bool {
        self.state & 1 == 0
    }

    #[inline]
    pub fn clock(&mut self) {
        let s = self.state;
        match self.kind {
            LfsrKind::NesLong | LfsrKind::NesShort => {
                let tap = if self.kind == LfsrKind::NesShort {
                    6
                } else {
                    1
                };
                let fb = (s ^ (s >> tap)) & 1;
                self.state = (s >> 1) | (fb << 14);
            }
            LfsrKind::Gb15 | LfsrKind::Gb7 => {
                let x = (s ^ (s >> 1)) & 1;
                let mut n = (s >> 1) | (x << 14);
                if self.kind == LfsrKind::Gb7 {
                    n = (n & !(1 << 6)) | (x << 6);
                }
                self.state = n;
            }
        }
    }
}

/// An [`Lfsr`] clocked at `rate` Hz, read at the sample rate. Clocks between samples are
/// averaged (a box filter), which tames the aliasing of fast noise without dulling slow noise.
#[derive(Debug, Clone)]
pub struct ChipNoise {
    pub lfsr: Lfsr,
    /// Clocks per sample.
    step: f32,
    acc: f32,
}

impl ChipNoise {
    pub fn new(kind: LfsrKind) -> Self {
        Self {
            lfsr: Lfsr::new(kind),
            step: 0.0,
            acc: 0.0,
        }
    }

    pub fn set_rate(&mut self, clock_hz: f32, sample_rate: f32) {
        // Above ~64 clocks a sample the average is just its mean; cap the work.
        self.step = (clock_hz / sample_rate).clamp(0.0, 64.0);
    }

    pub fn reset(&mut self) {
        self.lfsr.reset();
        self.acc = 0.0;
    }

    /// Unipolar 0..1.
    #[inline]
    pub fn next(&mut self) -> f32 {
        self.acc += self.step;
        if self.acc < 1.0 {
            return if self.lfsr.high() { 1.0 } else { 0.0 };
        }
        let mut sum = 0.0;
        let mut n = 0.0;
        while self.acc >= 1.0 {
            self.lfsr.clock();
            self.acc -= 1.0;
            sum += if self.lfsr.high() { 1.0 } else { 0.0 };
            n += 1.0;
        }
        sum / n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn period(kind: LfsrKind) -> usize {
        let mut l = Lfsr::new(kind);
        l.reset();
        for _ in 0..500 {
            l.clock();
        }
        let start = l.state;
        (1..40_000)
            .find(|_| {
                l.clock();
                l.state == start
            })
            .unwrap_or(0)
    }

    #[test]
    fn registers_loop_at_their_chip_lengths() {
        assert_eq!(period(LfsrKind::NesLong), 32767);
        assert_eq!(period(LfsrKind::Gb15), 32767);
        assert!([31, 93].contains(&period(LfsrKind::NesShort)));
        assert_eq!(period(LfsrKind::Gb7), 127);
        let mut n = ChipNoise::new(LfsrKind::NesLong);
        n.set_rate(447_443.0, 48_000.0);
        let mean = (0..4800).map(|_| n.next()).sum::<f32>() / 4800.0;
        assert!((mean - 0.5).abs() < 0.05, "mean {mean}");
    }
}
