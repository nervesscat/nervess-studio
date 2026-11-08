//! Step-sequence oscillator: plays a short table of levels (an NES duty pattern, its 4-bit
//! triangle, a Game Boy wave RAM) like a sound chip's sequencer does, with a band-limited step
//! ([`Blep`]) at every level change so the edges keep their grit without folding back into the
//! audio band (the real chips reach the speaker through analog filtering too). The output is
//! [`BLEP_LATENCY`](crate::BLEP_LATENCY) samples late.

use crate::blep::Blep;

/// Longest pattern a chip sequencer uses (the NES triangle and the Game Boy wave RAM are 32).
pub const MAX_STEPS: usize = 32;

#[derive(Debug, Clone)]
pub struct StepOsc {
    pattern: [f32; MAX_STEPS],
    len: usize,
    /// Position in steps, 0..len.
    phase: f32,
    /// Steps per sample.
    inc: f32,
    /// The last sample out (naive, with its gain), so a reset, a new pattern or a volume change
    /// is an edge too.
    last: f32,
    blep: Blep,
}

impl Default for StepOsc {
    fn default() -> Self {
        Self {
            pattern: [0.0; MAX_STEPS],
            len: 1,
            phase: 0.0,
            inc: 0.0,
            last: 0.0,
            blep: Blep::default(),
        }
    }
}

impl StepOsc {
    /// Copies up to [`MAX_STEPS`] levels; does not allocate.
    pub fn set_pattern(&mut self, levels: &[f32]) {
        let n = levels.len().clamp(1, MAX_STEPS);
        self.pattern[..n].copy_from_slice(&levels[..n]);
        if levels.is_empty() {
            self.pattern[0] = 0.0;
        }
        self.len = n;
        if self.phase >= n as f32 {
            self.phase = 0.0;
        }
    }

    /// `hz` is how often the whole pattern repeats.
    pub fn set_freq(&mut self, hz: f32, sample_rate: f32) {
        self.inc = (hz.max(0.0) * self.len as f32 / sample_rate).min(self.len as f32);
    }

    pub fn reset(&mut self) {
        self.phase = 0.0;
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        self.next_with_gain(1.0)
    }

    /// The next sample scaled by `gain` (a chip's volume register): the gain is applied before
    /// the band-limiting, so a stepped volume change is a band-limited edge too and the volume
    /// stays in time with the [`BLEP_LATENCY`](crate::BLEP_LATENCY)-late waveform.
    #[inline]
    pub fn next_with_gain(&mut self, gain: f32) -> f32 {
        let len = self.len;
        let start = self.phase;
        let end = start + self.inc;
        let mut cur = (start as usize).min(len - 1);
        // A reset, a pattern change or a volume change since the last sample: an edge half way
        // between.
        self.blep.step(0.5, gain * self.pattern[cur] - self.last);
        let mut boundary = cur + 1;
        let mut crossed = 0;
        // Every step boundary crossed since the last sample is an edge `past` of a sample ago.
        while (boundary as f32) <= end && crossed < len {
            let past = (end - boundary as f32) / self.inc;
            let next = boundary % len;
            self.blep
                .step(past, gain * (self.pattern[next] - self.pattern[cur]));
            cur = next;
            boundary += 1;
            crossed += 1;
        }
        self.phase = end % len as f32;
        self.last = gain * self.pattern[cur];
        self.blep.push(self.last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_the_pattern_at_its_frequency_and_stays_bounded() {
        let mut o = StepOsc::default();
        o.set_pattern(&[0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
        o.set_freq(100.0, 48_000.0);
        let out: Vec<f32> = (0..4800).map(|_| o.next()).collect();
        let mean = out.iter().sum::<f32>() / out.len() as f32;
        assert!((mean - 0.5).abs() < 0.02, "mean {mean}");
        assert!(out.iter().all(|x| (-0.2..=1.2).contains(x)));
        // 100 Hz for 0.1 s: ten rising edges through 0.5.
        let rises = out.windows(2).filter(|w| w[0] < 0.5 && w[1] >= 0.5).count();
        assert_eq!(rises, 10);
    }
}
