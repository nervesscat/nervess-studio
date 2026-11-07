//! Plugin delay compensation. Every device reports its latency
//! ([`studio_device::Instrument::latency`], [`studio_device::Effect::latency`]) and the renderer
//! works out, every block, how late each point of the routing graph is: each track's input and
//! output, each group's and return's input, the master's input, and the input of every effect
//! that listens to a sidechain. Everything summed at one of those points is delayed to arrive
//! with the slowest path there: a track's output into its group or the master, a send into its
//! return, a key into the effect it keys (or, when the key is the slow one, the keyed track's
//! own input). A latency that changes while playing realigns from the next block on.
//!
//! The delay lines are allocated on the control side when a track, send or sidechain first
//! appears and move from one renderer snapshot to the next, so the audio thread only reads and
//! writes them.

/// The most latency compensated, in frames (~0.34 s at 48 kHz); longer chains are capped.
pub const MAX_COMPENSATION: usize = 1 << 14;

/// A stereo delay of up to [`MAX_COMPENSATION`] frames.
#[derive(Default)]
pub struct DelayLine {
    left: Vec<f32>,
    right: Vec<f32>,
    write: usize,
}

impl DelayLine {
    /// A delay line with its buffers allocated (control side).
    pub fn new() -> Self {
        Self {
            left: vec![0.0; MAX_COMPENSATION],
            right: vec![0.0; MAX_COMPENSATION],
            write: 0,
        }
    }

    /// Delays `left`/`right` in place by `delay` frames (capped at [`MAX_COMPENSATION`] - 1).
    /// A line without buffers (never allocated) passes audio through. Does not allocate.
    pub fn process(&mut self, delay: usize, left: &mut [f32], right: &mut [f32]) {
        let size = self.left.len();
        if size == 0 {
            return;
        }
        let delay = delay.min(size - 1);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.left[self.write] = *l;
            self.right[self.write] = *r;
            let read = (self.write + size - delay) % size;
            *l = self.left[read];
            *r = self.right[read];
            self.write = (self.write + 1) % size;
        }
    }

    /// Whether the buffers were never allocated.
    pub fn is_unallocated(&self) -> bool {
        self.left.is_empty()
    }

    /// Silences what is in the line (on stop / seek).
    pub fn clear(&mut self) {
        self.left.fill(0.0);
        self.right.fill(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_by_whole_frames_across_blocks() {
        let mut d = DelayLine::new();
        let input: Vec<f32> = (1..=100).map(|i| i as f32).collect();
        let mut out = Vec::new();
        for chunk in input.chunks(7) {
            let (mut l, mut r) = (chunk.to_vec(), chunk.to_vec());
            d.process(10, &mut l, &mut r);
            assert_eq!(l, r);
            out.extend(l);
        }
        assert!(out[..10].iter().all(|x| *x == 0.0));
        assert_eq!(&out[10..], &input[..90]);
    }

    #[test]
    fn zero_delay_and_unallocated_lines_pass_through() {
        let (mut l, mut r) = (vec![1.0, 2.0], vec![3.0, 4.0]);
        DelayLine::new().process(0, &mut l, &mut r);
        DelayLine::default().process(5, &mut l, &mut r);
        assert_eq!((l, r), (vec![1.0, 2.0], vec![3.0, 4.0]));
    }
}
