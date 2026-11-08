//! The master's loudness while it plays (BS.1770 / EBU R128), shared between the audio thread
//! (writer) and any number of readers. Lock-free: each value is an atomic; a reset is a flag the
//! audio thread picks up on its next block.

use crate::loudness::LoudnessMeter;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// Loudness of the master as the UI shows it: LUFS (`None` below the gate or when silent) and
/// the true peak in dBTP (`None` while nothing has played).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct LoudnessReadout {
    pub momentary: Option<f32>,
    pub short_term: Option<f32>,
    pub integrated: Option<f32>,
    pub true_peak: Option<f32>,
    /// Loudness range (LU), when there is enough to measure.
    pub range: Option<f32>,
}

/// NaN stands for "none".
fn store(a: &AtomicU32, v: Option<f32>) {
    a.store(v.unwrap_or(f32::NAN).to_bits(), Relaxed);
}

fn load(a: &AtomicU32) -> Option<f32> {
    let v = f32::from_bits(a.load(Relaxed));
    v.is_finite().then_some(v)
}

/// The atomics the audio thread publishes a [`LoudnessReadout`] through.
pub struct LiveLoudness {
    momentary: AtomicU32,
    short_term: AtomicU32,
    integrated: AtomicU32,
    true_peak: AtomicU32,
    range: AtomicU32,
    reset: AtomicBool,
}

impl Default for LiveLoudness {
    fn default() -> Self {
        let none = || AtomicU32::new(f32::NAN.to_bits());
        Self {
            momentary: none(),
            short_term: none(),
            integrated: none(),
            true_peak: none(),
            range: none(),
            reset: AtomicBool::new(false),
        }
    }
}

impl LiveLoudness {
    /// The latest readout.
    pub fn read(&self) -> LoudnessReadout {
        LoudnessReadout {
            momentary: load(&self.momentary),
            short_term: load(&self.short_term),
            integrated: load(&self.integrated),
            true_peak: load(&self.true_peak),
            range: load(&self.range),
        }
    }

    /// Asks the audio thread to start the integrated loudness, range and true peak afresh.
    pub fn request_reset(&self) {
        self.reset.store(true, Relaxed);
    }

    /// Audio thread: measures one block of the master and publishes. Does not allocate.
    pub(crate) fn process(&self, meter: &mut LoudnessMeter, left: &[f32], right: &[f32]) {
        if self.reset.swap(false, Relaxed) {
            meter.reset();
        }
        meter.process(left, right);
        self.publish(meter);
    }

    fn publish(&self, meter: &LoudnessMeter) {
        store(&self.momentary, meter.momentary());
        store(&self.short_term, meter.short_term());
        store(&self.integrated, meter.integrated());
        // dBTP; -180 means nothing above silence has played.
        let tp = meter.true_peak();
        store(&self.true_peak, (tp > -150.0).then_some(tp));
        store(&self.range, meter.loudness_range());
    }

    /// Audio thread: the momentary and short-term readings fall silent (transport stopped);
    /// what was integrated stays until a reset.
    pub(crate) fn silence(&self) {
        store(&self.momentary, None);
        store(&self.short_term, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_half_scale_sine_reads_near_minus_six_and_resets() {
        let live = LiveLoudness::default();
        assert_eq!(live.read(), LoudnessReadout::default());
        let mut meter = LoudnessMeter::new(48_000);
        // 1 kHz at half scale on both channels: about -6 LUFS, -6 dBTP.
        let sine: Vec<f32> = (0..48_000)
            .map(|i| (i as f32 * 2.0 * std::f32::consts::PI * 1000.0 / 48_000.0).sin() * 0.5)
            .collect();
        for block in sine.chunks(512) {
            live.process(&mut meter, block, block);
        }
        let r = live.read();
        let m = r.momentary.expect("momentary");
        assert!((-10.0..0.0).contains(&m), "momentary {m}");
        assert!(r.integrated.is_some() && r.short_term.is_none_or(|s| s < 0.0));
        let tp = r.true_peak.unwrap();
        assert!((-7.0..-5.0).contains(&tp), "true peak {tp}");
        live.request_reset();
        live.process(&mut meter, &[0.0; 64], &[0.0; 64]);
        assert_eq!(live.read().integrated, None);
        live.silence();
        assert_eq!(live.read().momentary, None);
    }
}
