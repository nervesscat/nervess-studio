//! Speaker cabinet simulation as a fixed cascade of biquads: a low cut for the cabinet's
//! low-frequency limit, a resonance bump, mid notches and presence peaks for the cone and
//! the box, and a steep low-pass where the speaker stops reproducing (around 4-6 kHz for
//! guitar cones). Not an impulse response, but cheap, allocation-free and smooth to change.
//!
//! The overall gain is normalised so the midrange sits near 0 dB whichever model is chosen.
//!
//! ```
//! # use studio_dsp::cabinet::{Cabinet, CabModel};
//! let mut cab = Cabinet::new(CabModel::Closed4x12, 48_000.0);
//! let y = cab.process(0.5);
//! # let _ = y;
//! ```

use crate::biquad::{Biquad, Shape};

/// Longest cascade any model uses.
const MAX_STAGES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CabModel {
    /// Open-back 1x12 combo: looser lows, airy, a little brighter.
    Open1x12,
    /// Closed 2x12: balanced, punchy low mids.
    Closed2x12,
    /// Closed 4x12: tight thump around 100 Hz, scooped low mids, strong upper-mid bite.
    #[default]
    Closed4x12,
    /// 1x15 bass cabinet: deep, round, rolls off early.
    Bass1x15,
    /// 8x10 bass fridge: punchy low mids, more growl and top.
    Bass8x10,
    /// No cabinet: the signal passes through unchanged (for DI or an external IR).
    Off,
}

impl CabModel {
    /// The models in their choice order (as an amp's `cab` parameter lists them).
    pub const ALL: [CabModel; 6] = [
        CabModel::Open1x12,
        CabModel::Closed2x12,
        CabModel::Closed4x12,
        CabModel::Bass1x15,
        CabModel::Bass8x10,
        CabModel::Off,
    ];

    pub const LABELS: [&'static str; 6] = [
        "1x12 Open",
        "2x12",
        "4x12 Closed",
        "1x15 Bass",
        "8x10 Bass",
        "Off",
    ];

    /// Model by choice index; out-of-range indices are clamped.
    pub fn from_index(i: usize) -> Self {
        Self::ALL[i.min(Self::ALL.len() - 1)]
    }

    /// True for the guitar cabinets (the ones with a steep roll-off around 5 kHz).
    pub fn is_guitar(self) -> bool {
        matches!(
            self,
            CabModel::Open1x12 | CabModel::Closed2x12 | CabModel::Closed4x12
        )
    }
}

/// One fixed filter stage of a model: shape, frequency, Q, gain (peaks and shelves).
type Stage = (Shape, f32, f32, f32);

use Shape::{HighPass as Hp, LowPass as Lp, Peak as Pk};

/// The cascades, before the mic adjustment. Low-passes are listed last (they move with `mic`)
/// and the first peak above 1.5 kHz is the presence peak (its gain moves with `mic`).
fn stages(model: CabModel) -> &'static [Stage] {
    match model {
        CabModel::Open1x12 => &[
            (Hp, 70.0, 0.6, 0.0),
            (Pk, 110.0, 1.2, 2.5),
            (Pk, 500.0, 1.0, -3.0),
            (Pk, 2_400.0, 1.4, 4.0),
            (Lp, 5_600.0, 0.8, 0.0),
            (Lp, 5_600.0, 0.6, 0.0),
            (Lp, 7_000.0, 0.7, 0.0),
        ],
        CabModel::Closed2x12 => &[
            (Hp, 80.0, 0.8, 0.0),
            (Pk, 120.0, 1.5, 4.0),
            (Pk, 420.0, 1.2, -4.0),
            (Pk, 1_900.0, 1.2, 3.0),
            (Pk, 3_500.0, 2.0, 3.0),
            (Lp, 5_000.0, 0.8, 0.0),
            (Lp, 5_000.0, 0.6, 0.0),
            (Lp, 6_500.0, 0.7, 0.0),
        ],
        CabModel::Closed4x12 => &[
            (Hp, 75.0, 1.0, 0.0),
            (Pk, 105.0, 1.8, 5.0),
            (Pk, 600.0, 1.0, -5.0),
            (Pk, 2_800.0, 1.8, 5.0),
            (Pk, 1_300.0, 1.5, 1.5),
            (Lp, 4_600.0, 0.9, 0.0),
            (Lp, 4_600.0, 0.6, 0.0),
            (Lp, 6_000.0, 0.7, 0.0),
        ],
        CabModel::Bass1x15 => &[
            (Hp, 38.0, 0.8, 0.0),
            (Pk, 70.0, 1.2, 4.0),
            (Pk, 800.0, 1.0, -4.0),
            (Pk, 1_700.0, 1.5, 2.0),
            (Lp, 3_200.0, 0.7, 0.0),
            (Lp, 4_500.0, 0.7, 0.0),
        ],
        CabModel::Bass8x10 => &[
            (Hp, 45.0, 0.8, 0.0),
            (Pk, 90.0, 1.3, 3.0),
            (Pk, 350.0, 1.2, -3.0),
            (Pk, 2_000.0, 1.3, 4.0),
            (Lp, 4_800.0, 0.7, 0.0),
            (Lp, 6_500.0, 0.7, 0.0),
        ],
        CabModel::Off => &[],
    }
}

#[derive(Debug, Clone)]
pub struct Cabinet {
    model: CabModel,
    mic: f32,
    sr: f32,
    filters: [Biquad; MAX_STAGES],
    n: usize,
    gain: f32,
}

impl Cabinet {
    pub fn new(model: CabModel, sample_rate: f32) -> Self {
        let mut c = Self {
            model,
            mic: 0.5,
            sr: sample_rate,
            filters: [Biquad::new(); MAX_STAGES],
            n: 0,
            gain: 1.0,
        };
        c.set(model, 0.5, sample_rate);
        c
    }

    pub fn model(&self) -> CabModel {
        self.model
    }

    /// Sets the model and the mic placement: `mic` 0..1, from off-axis (darker, presence
    /// peak down, roll-off lower) to on the cone's centre (brighter). Keeps the filter state
    /// unless the model changes.
    pub fn set(&mut self, model: CabModel, mic: f32, sample_rate: f32) {
        if model != self.model {
            self.reset();
        }
        self.model = model;
        self.mic = mic.clamp(0.0, 1.0);
        self.sr = sample_rate;
        let st = stages(model);
        self.n = st.len().min(MAX_STAGES);
        let lp_scale = 0.75 + 0.5 * self.mic;
        let presence_db = (self.mic - 0.5) * 6.0;
        let mut presence_done = false;
        for (f, &(shape, freq, q, gain)) in self.filters.iter_mut().zip(st) {
            let (freq, gain) = match shape {
                Shape::LowPass => (freq * lp_scale, gain),
                Shape::Peak if freq > 1_500.0 && !presence_done => {
                    presence_done = true;
                    (freq, gain + presence_db)
                }
                _ => (freq, gain),
            };
            f.set(shape, freq, q, gain, sample_rate);
        }
        // Normalise so the band where the ear is most sensitive to level sits at 0 dB.
        let probes = [250.0, 500.0, 1_000.0, 2_000.0];
        let mean_db =
            probes.iter().map(|&p| self.response_db(p)).sum::<f32>() / probes.len() as f32;
        self.gain = 10f32.powf(-mean_db / 20.0);
    }

    /// Gain of the cascade at `freq` Hz in dB, before the normalisation gain.
    fn response_db(&self, freq: f32) -> f32 {
        self.filters[..self.n]
            .iter()
            .map(|f| f.coeffs().magnitude_db(freq, self.sr))
            .sum()
    }

    /// The cabinet's response at `freq` Hz in dB, normalisation included (for tests and for
    /// drawing the curve).
    pub fn magnitude_db(&self, freq: f32) -> f32 {
        self.response_db(freq) + 20.0 * self.gain.log10()
    }

    pub fn reset(&mut self) {
        self.filters.iter_mut().for_each(Biquad::reset);
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let mut y = x;
        for f in &mut self.filters[..self.n] {
            y = f.process(y);
        }
        y * self.gain
    }
}

impl Default for Cabinet {
    fn default() -> Self {
        Self::new(CabModel::default(), 48_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guitar_cabs_roll_off_the_top_and_off_is_flat() {
        let sr = 48_000.0;
        for m in CabModel::ALL {
            let cab = Cabinet::new(m, sr);
            let (k1, k10) = (cab.magnitude_db(1_000.0), cab.magnitude_db(10_000.0));
            if m.is_guitar() {
                assert!(k1 - k10 > 20.0, "{m:?}: 1k {k1} 10k {k10}");
            }
            if m == CabModel::Off {
                for f in [50.0, 1_000.0, 10_000.0] {
                    assert!(cab.magnitude_db(f).abs() < 0.01);
                }
            }
            assert!(k1.abs() < 6.0, "{m:?}: 1k {k1}");
        }

        // The rendered signal agrees with the computed response at 10 kHz.
        let mut cab = Cabinet::new(CabModel::Closed4x12, sr);
        let x: Vec<f32> = (0..4800)
            .map(|i| (crate::TAU * 10_000.0 * i as f32 / sr).sin())
            .collect();
        let y: Vec<f32> = x.iter().map(|&s| cab.process(s)).collect();
        let peak = y[2400..].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak < 0.1, "{peak}");
    }
}
