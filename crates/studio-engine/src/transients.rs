//! Transient (onset) detection and zero-crossing search, for slicing audio clips at their hits
//! and trimming edits to click-free points. Offline analysis: it allocates, never run it on
//! the audio thread.
//!
//! The detector follows the energy of the signal's first difference (which weights the bright
//! attack of a hit over sustained lows) frame by frame, takes the rise of its log from one frame
//! to the next as novelty, and picks peaks of that novelty that stand out from their
//! neighbourhood. Each hit is then placed at the sample where it starts to rise, moved back to
//! the zero crossing just before it.

/// One detected hit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transient {
    /// Sample (frame) index where the hit starts.
    pub frame: usize,
    /// How strongly it stands out, 0..1 (1 = the clearest hit in the audio).
    pub strength: f32,
}

/// Detection settings.
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    /// 0..1: higher finds softer hits. 0.5 suits drums; raise it for ghost notes.
    pub sensitivity: f32,
    /// Hits closer than this to the previous one are dropped, in seconds.
    pub min_gap_seconds: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sensitivity: 0.5,
            min_gap_seconds: 0.05,
        }
    }
}

/// The hits in `mono` (sampled at `rate`), in order.
pub fn detect(mono: &[f32], rate: u32, s: Settings) -> Vec<Transient> {
    let hop = ((rate as usize) / 375).max(16);
    let frames = mono.len() / hop;
    if frames < 3 {
        return Vec::new();
    }
    // Energy of the first difference per hop.
    let mut energy = vec![0f32; frames];
    for (k, e) in energy.iter_mut().enumerate() {
        let a = k * hop;
        let mut sum = 0f32;
        for n in a.max(1)..a + hop {
            let d = mono[n] - mono[n - 1];
            sum += d * d;
        }
        *e = sum;
    }
    let peak = energy.iter().cloned().fold(0f32, f32::max);
    if peak <= 1e-12 {
        return Vec::new();
    }
    // Floor at -50 dB under the loudest frame, so noise in silence is not novelty.
    let floor = peak * 1e-5;
    let log: Vec<f32> = energy.iter().map(|e| (e + floor).ln()).collect();
    let mut novelty = vec![0f32; frames];
    for k in 1..frames {
        // Against the quieter of the two frames before, so a hit spread over two hops counts.
        let before = if k >= 2 {
            log[k - 1].min(log[k - 2])
        } else {
            log[k - 1]
        };
        novelty[k] = (log[k] - before).max(0.0);
    }
    // A hit from silence at the very start counts too.
    novelty[0] = (log[0] - floor.ln()).max(0.0);
    let top = novelty.iter().cloned().fold(0f32, f32::max);
    if top <= 0.0 {
        return Vec::new();
    }
    for n in &mut novelty {
        *n /= top;
    }
    let sens = s.sensitivity.clamp(0.0, 1.0);
    let delta = 0.05 + (1.0 - sens) * 0.35;
    let min_gap = ((s.min_gap_seconds.max(0.0) * rate as f64) as usize).max(1);
    let mut out: Vec<Transient> = Vec::new();
    const AROUND: usize = 3;
    const MEAN: usize = 12;
    for k in 0..frames {
        let v = novelty[k];
        let (lo, hi) = (k.saturating_sub(AROUND), (k + AROUND + 1).min(frames));
        if novelty[lo..hi].iter().any(|x| *x > v) {
            continue;
        }
        let (mlo, mhi) = (k.saturating_sub(MEAN), (k + MEAN + 1).min(frames));
        let mean = novelty[mlo..mhi].iter().sum::<f32>() / (mhi - mlo) as f32;
        if v < mean + delta {
            continue;
        }
        let frame = onset_in(mono, k, hop);
        if let Some(last) = out.last_mut() {
            if frame < last.frame + min_gap {
                if v > last.strength {
                    *last = Transient { frame, strength: v };
                }
                continue;
            }
        }
        out.push(Transient { frame, strength: v });
    }
    out
}

/// Where the hit found at hop `k` starts: the first sample that reaches a quarter of the peak
/// around it, moved back to the zero crossing before it.
fn onset_in(mono: &[f32], k: usize, hop: usize) -> usize {
    let a = k.saturating_sub(1) * hop;
    let b = ((k + 2) * hop).min(mono.len());
    let peak = mono[a..b].iter().fold(0f32, |m, x| m.max(x.abs()));
    let first = (a..b)
        .find(|&n| mono[n].abs() >= peak * 0.25)
        .unwrap_or(k * hop);
    zero_crossing_before(mono, first, hop * 2)
}

/// The zero crossing at or before `at`, looking back at most `max_back` samples (else `at`).
fn zero_crossing_before(mono: &[f32], at: usize, max_back: usize) -> usize {
    let lo = at.saturating_sub(max_back);
    let mut n = at.min(mono.len().saturating_sub(1));
    while n > lo {
        if mono[n] == 0.0 || (mono[n] > 0.0) != (mono[n - 1] > 0.0) {
            return n;
        }
        n -= 1;
    }
    at
}

/// The zero crossing nearest `at` within `max_dist` samples either way (else `at`): the sample
/// on the crossing's side closest to zero. Trimming an edit there does not click.
pub fn nearest_zero_crossing(mono: &[f32], at: usize, max_dist: usize) -> usize {
    if mono.len() < 2 {
        return at;
    }
    let at = at.min(mono.len() - 1);
    let crosses = |n: usize| n >= 1 && (mono[n] == 0.0 || (mono[n] > 0.0) != (mono[n - 1] > 0.0));
    let pick = |n: usize| {
        if n >= 1 && mono[n - 1].abs() < mono[n].abs() {
            n - 1
        } else {
            n
        }
    };
    for d in 0..=max_dist {
        if at + d < mono.len() && crosses(at + d) {
            return pick(at + d);
        }
        if d <= at && crosses(at - d) {
            return pick(at - d);
        }
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// Decaying noise-tone hits at `at` seconds, with level `amp`.
    fn hits(at: &[(f64, f32)], seconds: f64) -> Vec<f32> {
        let mut x = vec![0f32; (seconds * RATE as f64) as usize];
        let mut seed = 1u32;
        for &(t, amp) in at {
            let s = (t * RATE as f64) as usize;
            for n in 0..(RATE as usize / 8) {
                if s + n >= x.len() {
                    break;
                }
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 9) as f32 / (1u32 << 23) as f32 - 1.0;
                let tone = (n as f32 * 180.0 * std::f32::consts::TAU / RATE as f32).sin();
                let env = (-(n as f32) / 2000.0).exp();
                x[s + n] += amp * env * (0.6 * tone + 0.4 * noise);
            }
        }
        x
    }

    #[test]
    fn finds_each_hit_close_to_where_it_starts() {
        let at = [(0.1, 0.9), (0.35, 0.8), (0.5, 0.6), (0.8, 0.9)];
        let x = hits(&at, 1.0);
        let found = detect(&x, RATE, Settings::default());
        assert_eq!(found.len(), at.len(), "{found:?}");
        for (t, (want, _)) in found.iter().zip(at) {
            let got = t.frame as f64 / RATE as f64;
            assert!((got - want).abs() < 0.004, "{got} vs {want}");
            assert!(t.strength > 0.0 && t.strength <= 1.0);
        }
    }

    #[test]
    fn sensitivity_decides_about_soft_hits() {
        let x = hits(&[(0.1, 0.9), (0.4, 0.03), (0.7, 0.9)], 1.0);
        let low = detect(
            &x,
            RATE,
            Settings {
                sensitivity: 0.0,
                ..Settings::default()
            },
        );
        let high = detect(
            &x,
            RATE,
            Settings {
                sensitivity: 1.0,
                ..Settings::default()
            },
        );
        assert!(high.len() >= low.len());
        assert_eq!(high.len(), 3, "{high:?}");
    }

    #[test]
    fn silence_and_a_steady_tone_have_no_hits_after_the_start() {
        assert!(detect(&vec![0.0; 48_000], RATE, Settings::default()).is_empty());
        let tone: Vec<f32> = (0..48_000)
            .map(|n| 0.5 * (n as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin())
            .collect();
        let found = detect(&tone, RATE, Settings::default());
        assert!(found.iter().all(|t| t.frame < 600), "{found:?}");
    }

    #[test]
    fn zero_crossings_are_found_nearby() {
        let sine: Vec<f32> = (0..4800)
            .map(|n| (n as f32 * 100.0 * std::f32::consts::TAU / RATE as f32).sin())
            .collect();
        // 100 Hz at 48 kHz crosses zero every 240 samples.
        let z = nearest_zero_crossing(&sine, 1000, 300);
        assert!(sine[z].abs() < 0.02, "{}", sine[z]);
        assert!((z as i64 - 960).abs() <= 1, "{z}");
        // Nothing in reach: stays put.
        let dc = vec![0.5f32; 100];
        assert_eq!(nearest_zero_crossing(&dc, 50, 10), 50);
    }
}
