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
    ///
    /// The block goes into the ring and comes back out as at most two slice copies each (the
    /// ring's size is a power of two), not a modulo per sample: most tracks have no latency to
    /// make up, and this runs for every one of them on every block.
    pub fn process(&mut self, delay: usize, left: &mut [f32], right: &mut [f32]) {
        let size = self.left.len();
        if size == 0 {
            return;
        }
        let n = left.len().min(right.len());
        let delay = delay.min(size - 1);
        if n > size || delay + n > size {
            // The block would overwrite what it still has to read: one frame at a time.
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                self.left[self.write] = *l;
                self.right[self.write] = *r;
                let read = (self.write + size - delay) % size;
                *l = self.left[read];
                *r = self.right[read];
                self.write = (self.write + 1) % size;
            }
            return;
        }
        let w = self.write;
        ring_write(&mut self.left, w, &left[..n]);
        ring_write(&mut self.right, w, &right[..n]);
        if delay > 0 {
            let from = (w + size - delay) % size;
            ring_read(&self.left, from, &mut left[..n]);
            ring_read(&self.right, from, &mut right[..n]);
        }
        self.write = (w + n) % size;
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

/// Copies `x` into `ring` from `at` on, wrapping (`x` no longer than the ring).
fn ring_write(ring: &mut [f32], at: usize, x: &[f32]) {
    let first = x.len().min(ring.len() - at);
    ring[at..at + first].copy_from_slice(&x[..first]);
    ring[..x.len() - first].copy_from_slice(&x[first..]);
}

/// Fills `out` from `ring` starting at `at`, wrapping.
fn ring_read(ring: &[f32], at: usize, out: &mut [f32]) {
    let first = out.len().min(ring.len() - at);
    out[..first].copy_from_slice(&ring[at..at + first]);
    let rest = out.len() - first;
    out[first..].copy_from_slice(&ring[..rest]);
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

    /// The frame-at-a-time line `process` replaced, as the reference.
    struct Reference {
        left: Vec<f32>,
        right: Vec<f32>,
        write: usize,
    }

    impl Reference {
        fn process(&mut self, delay: usize, left: &mut [f32], right: &mut [f32]) {
            let size = self.left.len();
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
    }

    #[test]
    fn block_copies_match_frame_by_frame_whatever_the_delay_and_block() {
        let mut d = DelayLine::new();
        let mut reference = Reference {
            left: vec![0.0; MAX_COMPENSATION],
            right: vec![0.0; MAX_COMPENSATION],
            write: 0,
        };
        let mut seed = 1u32;
        let mut next = |m: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % m
        };
        // Enough blocks to wrap the ring several times, with delays changing as a chain's
        // latency would, up to and past the cap, and blocks long enough to need the fallback.
        let mut frame = 0f32;
        for round in 0..900 {
            let n = [1, 64, 256, 511, 4_096][next(5)];
            let delay = match round % 9 {
                0 => MAX_COMPENSATION + 7,
                1 => MAX_COMPENSATION - 1 - next(300),
                2 | 3 => 0,
                _ => next(2_000),
            };
            let l: Vec<f32> = (0..n).map(|i| frame + i as f32).collect();
            let r: Vec<f32> = l.iter().map(|x| -x).collect();
            frame += n as f32;
            let (mut al, mut ar) = (l.clone(), r.clone());
            let (mut bl, mut br) = (l, r);
            d.process(delay, &mut al, &mut ar);
            reference.process(delay, &mut bl, &mut br);
            assert_eq!(
                (al, ar),
                (bl, br),
                "round {round}, block {n}, delay {delay}"
            );
        }
    }
}
