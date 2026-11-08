//! Finding the sounding parts of audio, for Strip Silence: everything below a threshold for long
//! enough is silence; what is left are the regions to keep, padded so a soft attack or a tail
//! is not cut. Offline analysis: it allocates, never run it on the audio thread.

/// Strip Silence settings.
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    /// Below this peak level (dBFS) the audio counts as silent.
    pub threshold_db: f32,
    /// Silence shorter than this is kept (a gap between words, a breath), in seconds.
    pub min_silence_seconds: f64,
    /// Sounding regions shorter than this are dropped as clicks, in seconds.
    pub min_region_seconds: f64,
    /// Kept before each region's start and after its end, in seconds.
    pub pre_pad_seconds: f64,
    pub post_pad_seconds: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            threshold_db: -48.0,
            min_silence_seconds: 0.25,
            min_region_seconds: 0.02,
            pre_pad_seconds: 0.005,
            post_pad_seconds: 0.05,
        }
    }
}

/// The regions of `mono` (sampled at `rate`) that sound, as frame ranges in order. Silence
/// throughout gives none; no silence long enough gives the whole.
pub fn sounding_regions(mono: &[f32], rate: u32, s: Settings) -> Vec<std::ops::Range<usize>> {
    let rate_f = rate as f64;
    // Peak per 1 ms window: fine enough for edits, robust against zero crossings.
    let win = ((rate as usize) / 1000).max(1);
    let threshold = 10f32.powf(s.threshold_db / 20.0);
    let loud: Vec<bool> = mono
        .chunks(win)
        .map(|c| c.iter().any(|x| x.abs() >= threshold))
        .collect();
    let min_gap = ((s.min_silence_seconds.max(0.0) * rate_f) as usize)
        .div_ceil(win)
        .max(1);
    let min_len = (s.min_region_seconds.max(0.0) * rate_f) as usize;
    // Runs of loud windows, joined across gaps shorter than `min_gap` windows.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < loud.len() {
        if !loud[i] {
            i += 1;
            continue;
        }
        let a = i;
        while i < loud.len() && loud[i] {
            i += 1;
        }
        match runs.last_mut() {
            Some(last) if a - last.1 < min_gap => last.1 = i,
            _ => runs.push((a, i)),
        }
    }
    let pre = (s.pre_pad_seconds.max(0.0) * rate_f) as usize;
    let post = (s.post_pad_seconds.max(0.0) * rate_f) as usize;
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for (a, b) in runs {
        let (a, b) = (a * win, (b * win).min(mono.len()));
        if b - a < min_len {
            continue;
        }
        let a = a.saturating_sub(pre);
        let b = (b + post).min(mono.len());
        match out.last_mut() {
            // Pads that meet join the regions.
            Some(last) if a <= last.end => last.end = b,
            _ => out.push(a..b),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn burst(x: &mut [f32], from: f64, to: f64, amp: f32) {
        let (a, b) = ((from * 48_000.0) as usize, (to * 48_000.0) as usize);
        for (n, v) in x[a..b].iter_mut().enumerate() {
            *v = amp * (n as f32 * 300.0 * std::f32::consts::TAU / 48_000.0).sin();
        }
    }

    #[test]
    fn keeps_the_sounding_parts_with_their_pads() {
        let mut x = vec![0f32; 96_000];
        burst(&mut x, 0.2, 0.5, 0.5);
        burst(&mut x, 1.2, 1.6, 0.5);
        let r = sounding_regions(&x, RATE, Settings::default());
        assert_eq!(r.len(), 2, "{r:?}");
        let s = |f: usize| f as f64 / 48_000.0;
        assert!((s(r[0].start) - 0.195).abs() < 0.003, "{}", s(r[0].start));
        assert!((s(r[0].end) - 0.55).abs() < 0.003, "{}", s(r[0].end));
        assert!((s(r[1].start) - 1.195).abs() < 0.003);
    }

    #[test]
    fn short_gaps_and_clicks_do_not_count() {
        let mut x = vec![0f32; 96_000];
        burst(&mut x, 0.2, 0.5, 0.5);
        // A 0.1 s gap: shorter than the 0.25 s minimum silence, so one region.
        burst(&mut x, 0.6, 0.9, 0.5);
        // A 2 ms click alone: dropped.
        burst(&mut x, 1.5, 1.502, 0.9);
        let r = sounding_regions(&x, RATE, Settings::default());
        assert_eq!(r.len(), 1, "{r:?}");
        // Below the threshold is silence; all silence is no region.
        assert!(sounding_regions(&vec![0.001; 48_000], RATE, Settings::default()).is_empty());
        let loud = vec![0.5f32; 4800];
        assert_eq!(
            sounding_regions(&loud, RATE, Settings::default()),
            vec![0..4800]
        );
    }
}
