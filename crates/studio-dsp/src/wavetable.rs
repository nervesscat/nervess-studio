//! Mip-mapped wavetables: a table of [`WAVES`] single-cycle waves of [`WAVE_LEN`] samples, each
//! stored once per octave with the harmonics above that octave's Nyquist removed, so a sweep
//! through the table stays alias-free across the keyboard. Built once (allocates); reading does
//! not allocate.

use crate::TAU;

pub const WAVE_LEN: usize = 256;
pub const WAVES: usize = 64;
/// Octave levels: level `m` keeps `128 >> m` harmonics.
pub const MIPS: usize = 8;
const HARMONICS: usize = WAVE_LEN / 2;

pub struct Wavetable {
    /// `[wave][mip][sample]`, flattened.
    data: Box<[f32]>,
}

impl Wavetable {
    /// Builds a table from `shape(position, x)`: the wave at `position` 0..1 (first to last
    /// wave), evaluated at `x` 0..1 through one cycle. Each wave is normalised to peak 1 and its
    /// DC removed.
    pub fn from_fn(shape: impl Fn(f32, f32) -> f32) -> Self {
        let sin: Vec<f32> = (0..WAVE_LEN)
            .map(|i| (TAU * i as f32 / WAVE_LEN as f32).sin())
            .collect();
        let cos = |i: usize| sin[(i + WAVE_LEN / 4) % WAVE_LEN];
        let mut data = vec![0.0; WAVES * MIPS * WAVE_LEN].into_boxed_slice();
        let mut raw = [0f32; WAVE_LEN];
        let mut re = [0f32; HARMONICS + 1];
        let mut im = [0f32; HARMONICS + 1];
        for w in 0..WAVES {
            let pos = w as f32 / (WAVES - 1) as f32;
            for (i, r) in raw.iter_mut().enumerate() {
                *r = shape(pos, i as f32 / WAVE_LEN as f32);
            }
            // DFT (exact on the 256-point grid via the lookup table).
            for k in 1..=HARMONICS {
                let (mut a, mut b) = (0.0, 0.0);
                for (n, r) in raw.iter().enumerate() {
                    let idx = (k * n) % WAVE_LEN;
                    a += r * cos(idx);
                    b += r * sin[idx];
                }
                // The Nyquist bin is real-only and counted once.
                let scale = if k == HARMONICS { 1.0 } else { 2.0 } / WAVE_LEN as f32;
                re[k] = a * scale;
                im[k] = b * scale;
            }
            let mut norm = 1.0;
            for m in 0..MIPS {
                let top = (HARMONICS >> m).max(1);
                let out = &mut data[(w * MIPS + m) * WAVE_LEN..][..WAVE_LEN];
                for (n, o) in out.iter_mut().enumerate() {
                    let mut s = 0.0;
                    for k in 1..=top {
                        let idx = (k * n) % WAVE_LEN;
                        s += re[k] * cos(idx) + im[k] * sin[idx];
                    }
                    *o = s;
                }
                if m == 0 {
                    let peak = out.iter().fold(0f32, |p, x| p.max(x.abs()));
                    norm = if peak > 1e-6 { 1.0 / peak } else { 0.0 };
                }
                out.iter_mut().for_each(|x| *x *= norm);
            }
        }
        Self { data }
    }

    /// The octave level that keeps a wave at `hz` below Nyquist.
    #[inline]
    pub fn mip_for(hz: f32, sample_rate: f32) -> usize {
        let ratio = HARMONICS as f32 * hz / (0.5 * sample_rate);
        if ratio <= 1.0 {
            0
        } else {
            (ratio.log2().ceil() as usize).min(MIPS - 1)
        }
    }

    #[inline]
    fn wave(&self, wave: usize, mip: usize) -> &[f32] {
        let i = (wave.min(WAVES - 1) * MIPS + mip.min(MIPS - 1)) * WAVE_LEN;
        &self.data[i..i + WAVE_LEN]
    }

    /// Linear-interpolated read at `phase` 0..1.
    #[inline]
    pub fn read(&self, wave: usize, mip: usize, phase: f32) -> f32 {
        let w = self.wave(wave, mip);
        let x = phase * WAVE_LEN as f32;
        let i = x as usize % WAVE_LEN;
        let f = x - crate::math::floor(x);
        w[i] + (w[(i + 1) % WAVE_LEN] - w[i]) * f
    }

    /// Nearest-sample read, for a deliberately gritty, early-digital sound.
    #[inline]
    pub fn read_nearest(&self, wave: usize, mip: usize, phase: f32) -> f32 {
        self.wave(wave, mip)[(phase * WAVE_LEN as f32) as usize % WAVE_LEN]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mips_drop_harmonics_and_waves_are_normalised() {
        // Position 0 a sine, position 1 a saw.
        let t = Wavetable::from_fn(|pos, x| {
            if pos < 0.5 {
                (TAU * x).sin()
            } else {
                1.0 - 2.0 * x
            }
        });
        let peak = |w: usize, m: usize| t.wave(w, m).iter().fold(0f32, |p, x| p.max(x.abs()));
        assert!((peak(0, 0) - 1.0).abs() < 1e-3);
        assert!((peak(WAVES - 1, 0) - 1.0).abs() < 1e-3);
        // The top level of the saw keeps only the fundamental: a sine of the saw's level.
        let top = t.wave(WAVES - 1, MIPS - 1);
        let rough = top
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0f32, f32::max);
        assert!(rough < 0.05, "top mip not smooth: {rough}");
        assert_eq!(Wavetable::mip_for(50.0, 48_000.0), 0);
        assert_eq!(Wavetable::mip_for(5_000.0, 48_000.0), 5);
        assert!((t.read(0, 0, 0.25) - 1.0).abs() < 1e-3);
    }
}
