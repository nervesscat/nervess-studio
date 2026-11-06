# Adding a DSP block

`crates/studio-dsp` holds the building blocks the synths and effects share: oscillators
(`PolyBlepOsc`, `Vco`, `SidOsc`, `StepOsc`, `Wavetable`, `FmOp`), filters (`Svf`, `Ladder`,
`OtaLowpass`, `Biquad`, `OnePole`, `Allpass`, `Comb`, crossovers), envelopes and modulation
(`Adsr`, `Lfo`, `Drift`, `Glide`, `EnvelopeFollower`), delays and BBDs (`DelayLine`, `Bbd`,
`JunoChorus`, `Ensemble`), noise (`WhiteNoise`, `PinkNoise`, `Lfsr`, `ChipNoise`), `Oversampler`,
`Rotary`, saturation, `Smoother` and `FlushDenormals`. It has no dependencies.

From `crates/studio-dsp/src/lib.rs`:

> No allocation after construction; everything is per-sample and `f32`.
> One module per kind of block. Add new blocks as new modules (osc, filter, env, lfo, delay,
> saturate, ...) rather than growing existing ones.

## Steps

1. Check the block does not already exist (the `pub use` list in `lib.rs` is the index).
2. Create `crates/studio-dsp/src/<block>.rs`. Allocate only in the constructor (a delay line's
   buffer, a table); every per-sample method is `#[inline]`, takes and returns `f32`, and never
   allocates, locks or blocks.
3. Take the sample rate where the block needs it (`new(.., sample_rate)` or
   `set(.., sample_rate)`, as `OnePole::set(cutoff_hz, sample_rate)` does), and clamp inputs that
   would make it unstable (`OnePole` clamps the cutoff to `1.0..sample_rate * 0.49`).
4. Give it a `reset()` if it holds state, so effects can clear it in `Effect::reset`.
5. In `lib.rs`: `pub mod <block>;` in the sorted list, and a `pub use` of its main types.
6. A test or two in the module: a known input gives a known output (DC through a low pass,
   convergence of a smoother, an impulse response), and output stays finite and bounded.
   Render at most 1 s at 48 kHz.
7. `cargo test -p studio-dsp` and `cargo fmt --all`. Changing an existing block's public API
   means also testing its direct dependents (`studio-synths`, `studio-fx`, `studio-engine`).

## Example: a DC blocker

```rust
//! DC blocker: a one-zero, one-pole high pass at a few Hz, for feedback loops and asymmetric
//! saturation that drift off zero.

#[derive(Debug, Clone)]
pub struct DcBlock {
    r: f32,
    x1: f32,
    y1: f32,
}

impl DcBlock {
    /// `cutoff_hz` around 5-20 Hz.
    pub fn new(cutoff_hz: f32, sample_rate: f32) -> Self {
        let fc = cutoff_hz.clamp(0.1, sample_rate * 0.1);
        Self {
            r: (-crate::TAU * fc / sample_rate).exp(),
            x1: 0.0,
            y1: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.y1 = 0.0;
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = x - self.x1 + self.r * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_dc_and_passes_audio() {
        let mut f = DcBlock::new(10.0, 48_000.0);
        let mut y = 0.0;
        for _ in 0..48_000 {
            y = f.process(1.0);
        }
        assert!(y.abs() < 1e-3, "dc left: {y}");
        f.reset();
        let peak = (0..4_800)
            .map(|i| f.process((i as f32 * crate::TAU * 1_000.0 / 48_000.0).sin()).abs())
            .fold(0f32, f32::max);
        assert!(peak > 0.95 && peak < 1.05, "1 kHz peak {peak}");
    }
}
```

And in `lib.rs`:

```rust
pub mod dcblock;
// ...
pub use dcblock::DcBlock;
```

Look at `crates/studio-dsp/src/onepole.rs` for a complete small module in the house style, and
[`../PERFORMANCE.md`](../PERFORMANCE.md) for the per-sample cost rules (no `sin`/`exp`/`pow`
per sample per voice when a table or polynomial will do; coefficients per block, not per
sample).
