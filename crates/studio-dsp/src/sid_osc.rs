//! MOS 6581/8580 (SID) oscillator: a 24-bit phase accumulator read as triangle, sawtooth,
//! pulse or the 23-bit LFSR noise, the combined waveforms (the chip ANDs the selected outputs),
//! ring modulation (the triangle's fold flips with the previous oscillator's top bit) and hard
//! sync (reset when the previous oscillator's top bit rises). Pure saw and pulse get PolyBLEP
//! edges; everything else is as gritty as the chip.

pub const TRI: u8 = 1;
pub const SAW: u8 = 2;
pub const PULSE: u8 = 4;
pub const NOISE: u8 = 8;

const ACC: f32 = 16_777_216.0;
const MASK: u32 = 0x00ff_ffff;

#[derive(Debug, Clone)]
pub struct SidOsc {
    acc: u32,
    inc: u32,
    /// Bitmask of [`TRI`], [`SAW`], [`PULSE`], [`NOISE`]; 0 is silent.
    pub wave: u8,
    /// Pulse width 0..1.
    pub pulse_width: f32,
    pub ring: bool,
    pub sync: bool,
    lfsr: u32,
}

impl Default for SidOsc {
    fn default() -> Self {
        Self {
            acc: 0,
            inc: 0,
            wave: SAW,
            pulse_width: 0.5,
            ring: false,
            sync: false,
            lfsr: 0x7f_fff8,
        }
    }
}

#[inline]
fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        2.0 * x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + 2.0 * x + 1.0
    } else {
        0.0
    }
}

impl SidOsc {
    pub fn set_freq(&mut self, hz: f32, sample_rate: f32) {
        self.inc = ((hz / sample_rate).clamp(0.0, 0.49) * ACC) as u32;
    }

    pub fn reset(&mut self) {
        self.acc = 0;
    }

    /// The accumulator's top bit, the ring-modulation and sync source for the next oscillator.
    #[inline]
    pub fn msb(&self) -> bool {
        self.acc & 0x80_0000 != 0
    }

    /// Advances one sample; returns whether the top bit rose (a sync pulse).
    #[inline]
    pub fn step(&mut self) -> bool {
        let old = self.acc as u64;
        let new = old + self.inc as u64;
        // The noise register clocks on every rise of accumulator bit 19.
        let clocks = ((new + 0x8_0000) >> 20) - ((old + 0x8_0000) >> 20);
        for _ in 0..clocks.min(8) {
            let bit = ((self.lfsr >> 22) ^ (self.lfsr >> 17)) & 1;
            self.lfsr = ((self.lfsr << 1) | bit) & 0x7f_ffff;
        }
        self.acc = (new as u32) & MASK;
        ((new + 0x80_0000) >> 24) > ((old + 0x80_0000) >> 24)
    }

    fn noise8(&self) -> u32 {
        let r = self.lfsr;
        ((r >> 22) & 1) << 7
            | ((r >> 20) & 1) << 6
            | ((r >> 16) & 1) << 5
            | ((r >> 13) & 1) << 4
            | ((r >> 11) & 1) << 3
            | ((r >> 7) & 1) << 2
            | ((r >> 4) & 1) << 1
            | ((r >> 2) & 1)
    }

    /// Output -1..1. `ring_msb` is the previous oscillator's [`msb`](Self::msb).
    #[inline]
    pub fn output(&self, ring_msb: bool) -> f32 {
        let t = self.acc as f32 / ACC;
        let dt = self.inc as f32 / ACC;
        match self.wave {
            0 => 0.0,
            SAW => 2.0 * t - 1.0 - blep(t, dt),
            PULSE => {
                let pw = self.pulse_width.clamp(0.01, 0.99);
                let mut y = if t >= pw { 1.0 } else { -1.0 };
                y -= blep(t, dt);
                y += blep(crate::math::wrap01(t - pw), dt);
                y
            }
            NOISE => self.noise8() as f32 / 127.5 - 1.0,
            _ => {
                let msb = self.msb() ^ (self.ring && ring_msb);
                let mut v = 0xfff;
                if self.wave & TRI != 0 {
                    let a = if msb { !self.acc } else { self.acc };
                    v &= (a >> 11) & 0xfff;
                }
                if self.wave & SAW != 0 {
                    v &= self.acc >> 12;
                }
                if self.wave & PULSE != 0 {
                    let pw = (self.pulse_width.clamp(0.0, 1.0) * 4095.0) as u32;
                    v &= if (self.acc >> 12) >= pw { 0xfff } else { 0 };
                }
                if self.wave & NOISE != 0 {
                    v &= self.noise8() << 4;
                }
                v as f32 / 2047.5 - 1.0
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_stay_in_range_and_sync_resets_the_slave() {
        for wave in [TRI, SAW, PULSE, NOISE, SAW | TRI, PULSE | TRI] {
            let mut o = SidOsc {
                wave,
                ..Default::default()
            };
            o.set_freq(440.0, 48_000.0);
            let mut sum = 0.0;
            for _ in 0..4800 {
                o.step();
                let y = o.output(false);
                assert!((-1.6..=1.6).contains(&y), "wave {wave}: {y}");
                sum += y.abs();
            }
            assert!(sum > 100.0, "wave {wave} is silent");
        }
        let mut master = SidOsc::default();
        master.set_freq(100.0, 48_000.0);
        let mut slave = SidOsc::default();
        slave.set_freq(330.0, 48_000.0);
        let mut syncs = 0;
        for _ in 0..4800 {
            slave.step();
            if master.step() {
                slave.reset();
                syncs += 1;
            }
        }
        assert_eq!(syncs, 10);
    }
}
