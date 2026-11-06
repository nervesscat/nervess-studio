//! Measurements of rendered audio, so agents (who cannot listen) can judge what they made:
//! levels, clipping, silence, and how the loudness moves over time.

use crate::Stereo;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Analysis {
    pub seconds: f64,
    pub peak_db: f32,
    pub rms_db: f32,
    /// Samples at or above full scale.
    pub clipped_samples: usize,
    /// RMS per 100 ms window, in dB: the shape of the track over time.
    pub rms_envelope_db: Vec<f32>,
    /// Correlation of left and right (1 mono, 0 wide, negative phasey).
    pub stereo_correlation: f32,
}

pub fn to_db(x: f32) -> f32 {
    if x <= 1e-9 {
        -180.0
    } else {
        20.0 * x.log10()
    }
}

pub fn analyze(a: &Stereo) -> Analysis {
    let n = a.len().max(1);
    let mut peak = 0f32;
    let mut sum = 0f64;
    let mut clipped = 0;
    let (mut lr, mut ll, mut rr) = (0f64, 0f64, 0f64);
    for (&l, &r) in a.left.iter().zip(&a.right) {
        peak = peak.max(l.abs()).max(r.abs());
        sum += (l * l + r * r) as f64 * 0.5;
        if l.abs() >= 1.0 || r.abs() >= 1.0 {
            clipped += 1;
        }
        lr += (l * r) as f64;
        ll += (l * l) as f64;
        rr += (r * r) as f64;
    }
    let win = (a.sample_rate as usize / 10).max(1);
    let rms_envelope_db = a
        .left
        .chunks(win)
        .zip(a.right.chunks(win))
        .map(|(l, r)| {
            let s: f32 = l.iter().zip(r).map(|(x, y)| (x * x + y * y) * 0.5).sum();
            (to_db((s / l.len() as f32).sqrt()) * 10.0).round() / 10.0
        })
        .collect();
    let corr = if ll > 0.0 && rr > 0.0 {
        (lr / (ll * rr).sqrt()) as f32
    } else {
        1.0
    };
    Analysis {
        seconds: a.seconds(),
        peak_db: to_db(peak),
        rms_db: to_db((sum / n as f64).sqrt() as f32),
        clipped_samples: clipped,
        rms_envelope_db,
        stereo_correlation: corr,
    }
}
