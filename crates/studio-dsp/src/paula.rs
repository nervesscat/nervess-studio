//! Amiga Paula output stage: the A500's fixed 1-pole RC low-pass (~4.4 kHz) and the switchable
//! "LED" filter (a 12 dB/oct Butterworth around 3.3 kHz), plus the PAL period clock that sets a
//! channel's playback rate. Shared by anything that wants the Amiga's sound.

use crate::{biquad::Shape, Biquad, OnePole};

/// Paula's PAL period clock: a channel plays `PAL_CLOCK / period` samples per second
/// (the 7.09 MHz system clock over two times the period).
pub const PAL_CLOCK: f32 = 3_546_895.0;
/// Corner of the A500's output RC low-pass (as measured for UAE).
pub const A500_CUTOFF: f32 = 4_420.97;
/// Corner of the LED filter's 2-pole Sallen-Key Butterworth.
pub const LED_CUTOFF: f32 = 3_275.0;

/// The period (rounded to the hardware's whole clock ticks, at least 1) that plays samples at
/// `rate` per second.
pub fn period_for(rate: f32) -> f32 {
    (PAL_CLOCK / rate.max(1.0)).round().clamp(1.0, 65_535.0)
}

/// Samples per second a channel plays at `period`.
pub fn rate_of(period: f32) -> f32 {
    PAL_CLOCK / period.max(1.0)
}

/// One output channel's analogue filtering: the A500 RC and the LED filter, each switchable.
#[derive(Debug, Clone)]
pub struct PaulaFilter {
    rc: OnePole,
    led: Biquad,
    pub a500: bool,
    pub led_on: bool,
}

impl PaulaFilter {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            rc: OnePole::new(A500_CUTOFF, sample_rate),
            led: Biquad::with(
                Shape::LowPass,
                LED_CUTOFF.min(sample_rate * 0.45),
                std::f32::consts::FRAC_1_SQRT_2,
                0.0,
                sample_rate,
            ),
            a500: true,
            led_on: false,
        }
    }

    pub fn reset(&mut self) {
        self.rc.reset();
        self.led.reset();
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = if self.a500 { self.rc.lowpass(x) } else { x };
        if self.led_on {
            self.led.process(y)
        } else {
            y
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain_at(f: &mut PaulaFilter, hz: f32) -> f32 {
        let sr = 48_000.0;
        f.reset();
        let mut peak = 0f32;
        for i in 0..24_000 {
            let y = f.process((crate::TAU * hz * i as f32 / sr).sin());
            if i > 12_000 {
                peak = peak.max(y.abs());
            }
        }
        peak
    }

    #[test]
    fn periods_round_trip() {
        assert_eq!(period_for(8287.14), 428.0);
        assert!((rate_of(428.0) - 8287.1).abs() < 1.0);
    }

    #[test]
    fn filters_cut_highs_and_pass_lows() {
        let mut f = PaulaFilter::new(48_000.0);
        f.a500 = false;
        assert!((gain_at(&mut f, 10_000.0) - 1.0).abs() < 0.02);
        f.a500 = true;
        assert!((gain_at(&mut f, 200.0) - 1.0).abs() < 0.02);
        let rc = gain_at(&mut f, 10_000.0);
        assert!(rc < 0.5, "rc {rc}");
        f.led_on = true;
        let both = gain_at(&mut f, 10_000.0);
        assert!(both < rc * 0.2, "led {both}");
        let corner = gain_at(&mut f, LED_CUTOFF);
        assert!(corner < 0.71 * 0.9, "corner {corner}");
    }
}
