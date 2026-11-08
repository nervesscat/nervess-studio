//! Levelling an export: to a peak, or to a loudness target under a true-peak ceiling (with a
//! look-ahead true-peak limiter when the gain alone would pass the ceiling).

use crate::resample::Resampler;
use serde::{Deserialize, Serialize};
use studio_engine::loudness::measure;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Normalize {
    /// Leave the level as mixed.
    #[default]
    None,
    /// Scale so the sample peak sits at `db` dBFS.
    Peak {
        #[serde(default = "minus_one")]
        db: f32,
    },
    /// Gain to `lufs` integrated loudness; peaks that would then pass `true_peak_db` (dBTP) are
    /// limited (or, with `limit: false`, the gain stops at the ceiling).
    Lufs {
        lufs: f32,
        #[serde(default = "minus_one")]
        true_peak_db: f32,
        #[serde(default = "yes")]
        limit: bool,
    },
}

fn minus_one() -> f32 {
    -1.0
}

fn yes() -> bool {
    true
}

/// What levelling did.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Levelled {
    /// The gain applied, in dB.
    pub gain_db: f32,
    /// The most the limiter reduced a peak by, in dB (0 when it did not act).
    pub limited_db: f32,
    /// The loudness target was not reached: no limiting, and the gain stopped at the ceiling.
    pub short_of_target: bool,
}

fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn sample_peak(channels: &[Vec<f32>]) -> f32 {
    channels.iter().flatten().fold(0f32, |m, s| m.max(s.abs()))
}

/// The true-peak meter's reading of `channels` (dBTP), mono read as both sides.
pub fn true_peak_db(channels: &[Vec<f32>], sample_rate: u32) -> f32 {
    measure(&crate::stereo(channels, sample_rate)).true_peak_dbtp
}

pub fn integrated(channels: &[Vec<f32>], sample_rate: u32) -> Option<f32> {
    measure(&crate::stereo(channels, sample_rate)).integrated
}

fn scale(channels: &mut [Vec<f32>], gain: f32) {
    channels.iter_mut().flatten().for_each(|s| *s *= gain);
}

/// The gain `normalize` calls for, given the gain that is fixed elsewhere (`None`: measure).
pub fn apply(
    channels: &mut [Vec<f32>],
    sample_rate: u32,
    normalize: &Normalize,
    fixed_gain_db: Option<f32>,
) -> Levelled {
    if let Some(db) = fixed_gain_db {
        scale(channels, db_to_gain(db));
        return Levelled {
            gain_db: db,
            ..Default::default()
        };
    }
    match *normalize {
        Normalize::None => Levelled::default(),
        Normalize::Peak { db } => {
            let peak = sample_peak(channels);
            if peak < 1e-6 {
                return Levelled::default();
            }
            let gain_db = db.min(0.0) - 20.0 * peak.log10();
            scale(channels, db_to_gain(gain_db));
            Levelled {
                gain_db,
                ..Default::default()
            }
        }
        Normalize::Lufs {
            lufs,
            true_peak_db: ceiling,
            limit,
        } => {
            let Some(now) = integrated(channels, sample_rate) else {
                return Levelled::default();
            };
            let ceiling = ceiling.min(0.0);
            let mut gain_db = lufs.clamp(-70.0, 0.0) - now;
            let tp = true_peak_db(channels, sample_rate);
            let mut out = Levelled::default();
            if tp + gain_db > ceiling && !limit {
                gain_db = ceiling - tp;
                out.short_of_target = true;
            }
            scale(channels, db_to_gain(gain_db));
            out.gain_db = gain_db;
            if limit && tp + gain_db > ceiling {
                // The limiter estimates peaks with its own interpolator; the meter's can read a
                // little higher on near-Nyquist transients, so aim lower until the meter agrees.
                let mut aim = ceiling;
                for _ in 0..4 {
                    let reduced = limit_true_peak(channels, sample_rate, aim);
                    out.limited_db += reduced;
                    let over = true_peak_db(channels, sample_rate) - ceiling;
                    if over <= 0.02 {
                        break;
                    }
                    aim -= over;
                }
                let over = true_peak_db(channels, sample_rate) - ceiling;
                if over > 0.02 {
                    scale(channels, db_to_gain(-over));
                    out.gain_db -= over;
                }
            }
            out
        }
    }
}

/// Look-ahead limiting of the true (4x oversampled) peak to `ceiling` dBTP. The gain reaches
/// each peak's reduction over the 1.5 ms before it and recovers over about 50 ms. Returns the
/// largest reduction, in dB.
pub fn limit_true_peak(channels: &mut [Vec<f32>], sample_rate: u32, ceiling_db: f32) -> f32 {
    let n = channels.first().map_or(0, Vec::len);
    if n == 0 {
        return 0.0;
    }
    // Aim a little under, since the meter's interpolator is not the one estimating here.
    let ceiling = db_to_gain(ceiling_db - 0.15);
    let up = Resampler::new(sample_rate, sample_rate * 4);
    let mut need = vec![1f32; n];
    for ch in channels.iter() {
        let over = up.process(ch);
        for (i, g) in need.iter_mut().enumerate() {
            let peak = over[i * 4..(i * 4 + 4).min(over.len())]
                .iter()
                .fold(ch[i].abs(), |m, s| m.max(s.abs()));
            if peak > ceiling {
                *g = g.min(ceiling / peak);
            }
        }
    }
    let worst = need.iter().copied().fold(1f32, f32::min);
    if worst >= 1.0 {
        return 0.0;
    }
    let look = ((0.0015 * sample_rate as f64) as usize).max(1);
    // The least gain needed over the next `look` samples (a sliding minimum, by a monotonic
    // queue), then a release toward unity, then a `look`-long average: never above `need`.
    let mut ahead = vec![1f32; n];
    let mut q: std::collections::VecDeque<usize> = Default::default();
    for j in (0..n).rev() {
        while q.back().is_some_and(|&k| need[k] >= need[j]) {
            q.pop_back();
        }
        q.push_back(j);
        while q.front().is_some_and(|&k| k > j + look) {
            q.pop_front();
        }
        ahead[j] = need[*q.front().unwrap()];
    }
    let release = 1.0 - (-1.0 / (0.05 * sample_rate as f32)).exp();
    let mut env = 1f32;
    for a in ahead.iter_mut() {
        env = (env + (1.0 - env) * release).min(*a);
        *a = env;
    }
    let mut sum = 0f64;
    let mut gain = vec![1f32; n];
    for i in 0..n {
        sum += ahead[i] as f64;
        if i > look {
            sum -= ahead[i - look - 1] as f64;
        }
        let count = (i + 1).min(look + 1);
        // Before the window fills, the samples "before the start" count as unity: take the
        // window's minimum instead, which is at most `need[i]` too.
        gain[i] = if i < look {
            ahead[..=i].iter().copied().fold(1f32, f32::min)
        } else {
            (sum / count as f64) as f32
        };
    }
    for ch in channels.iter_mut() {
        for (s, g) in ch.iter_mut().zip(&gain) {
            *s *= g;
        }
    }
    -20.0 * worst.log10()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn tone(sr: u32, seconds: f64, amp: f64) -> Vec<Vec<f32>> {
        let x: Vec<f32> = (0..(sr as f64 * seconds) as usize)
            .map(|i| (amp * (TAU * 220.0 * i as f64 / sr as f64).sin()) as f32)
            .collect();
        vec![x.clone(), x]
    }

    #[test]
    fn peak_normalises_to_the_level() {
        let mut a = tone(48_000, 0.2, 0.25);
        let l = apply(&mut a, 48_000, &Normalize::Peak { db: -1.0 }, None);
        assert!((sample_peak(&a) - db_to_gain(-1.0)).abs() < 1e-4);
        assert!((l.gain_db - (12.04 - 1.0)).abs() < 0.05, "{l:?}");
    }

    #[test]
    fn lufs_reaches_the_target_and_keeps_true_peak_under_the_ceiling() {
        // A quiet tone with one loud click: the gain to -14 LUFS would push the click past 0.
        let mut a = tone(48_000, 4.0, 0.05);
        for ch in &mut a {
            ch[96_000] = 0.6;
            ch[96_001] = -0.6;
        }
        let n = Normalize::Lufs {
            lufs: -14.0,
            true_peak_db: -1.0,
            limit: true,
        };
        let l = apply(&mut a, 48_000, &n, None);
        assert!(l.limited_db > 3.0, "{l:?}");
        let i = integrated(&a, 48_000).unwrap();
        assert!((i + 14.0).abs() < 0.3, "{i}");
        let tp = true_peak_db(&a, 48_000);
        assert!(tp <= -1.0 + 0.05, "{tp}");

        // Without the limiter the gain stops at the ceiling instead.
        let mut b = tone(48_000, 4.0, 0.05);
        b[0][96_000] = 0.6;
        let n = Normalize::Lufs {
            lufs: -14.0,
            true_peak_db: -1.0,
            limit: false,
        };
        let l = apply(&mut b, 48_000, &n, None);
        assert!(l.short_of_target && l.limited_db == 0.0);
        assert!((true_peak_db(&b, 48_000) + 1.0).abs() < 0.1);
    }

    #[test]
    fn silence_and_a_fixed_gain() {
        let mut s = vec![vec![0f32; 1_000]; 2];
        let n = Normalize::Lufs {
            lufs: -14.0,
            true_peak_db: -1.0,
            limit: true,
        };
        assert_eq!(apply(&mut s, 48_000, &n, None), Levelled::default());
        let mut a = tone(48_000, 0.1, 0.5);
        apply(&mut a, 48_000, &n, Some(-6.0206));
        assert!((sample_peak(&a) - 0.25).abs() < 1e-3);
    }
}
