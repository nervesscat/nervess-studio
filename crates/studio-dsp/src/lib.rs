//! DSP building blocks shared by the built-in synths and effects. No allocation after
//! construction; everything is per-sample and `f32`.
//!
//! One module per kind of block. Add new blocks as new modules (osc, filter, env, lfo, delay,
//! saturate, ...) rather than growing existing ones.

pub mod allpass;
pub mod comb;
pub mod delay;
pub mod env;
pub mod filter;
pub mod lfo;
pub mod onepole;
pub mod osc;

pub use allpass::{Allpass, Allpass1};
pub use comb::Comb;
pub use delay::DelayLine;
pub use env::Adsr;
pub use filter::Svf;
pub use lfo::{Drift, Lfo, LfoShape, Noise};
pub use onepole::{OnePole, Smoother};
pub use osc::{PolyBlepOsc, Waveform};

pub const TAU: f32 = std::f32::consts::TAU;
