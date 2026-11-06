//! DSP building blocks shared by the built-in synths and effects. No allocation after
//! construction; everything is per-sample and `f32`. The exceptions are offline tools for
//! background threads: `fft` plans and the `stretch` time-stretch / pitch-shift engine.
//!
//! One module per kind of block. Add new blocks as new modules (osc, filter, env, lfo, delay,
//! saturate, ...) rather than growing existing ones.

pub mod allpass;
pub mod bbd;
pub mod biquad;
pub mod blep;
pub mod cabinet;
pub mod comb;
pub mod crossover;
pub mod dc_block;
pub mod delay;
pub mod denormal;
pub mod dx_env;
pub mod ensemble;
pub mod env;
pub mod fdn;
pub mod fft;
pub mod filter;
pub mod fm_op;
pub mod follower;
pub mod glide;
pub mod ladder;
pub mod lfo;
pub mod lfsr;
pub mod math;
pub mod noise;
pub mod onepole;
pub mod osc;
pub mod ota;
pub mod oversample;
pub mod paula;
pub mod pitch_shift;
pub mod rotary;
pub mod saturate;
pub mod shaped_lfo;
pub mod sid_osc;
pub mod step_osc;
pub mod stretch;
pub mod vco;
pub mod wavetable;

pub use allpass::{Allpass, Allpass1};
pub use bbd::{Bbd, JunoChorus, JunoChorusMode};
pub use biquad::Biquad;
pub use blep::{Blep, BLEP_LATENCY};
pub use cabinet::{CabModel, Cabinet};
pub use comb::Comb;
pub use crossover::{Crossover2, Crossover3};
pub use dc_block::DcBlocker;
pub use delay::DelayLine;
pub use denormal::FlushDenormals;
pub use dx_env::DxEnv;
pub use ensemble::Ensemble;
pub use env::{Adsr, StealFade};
pub use fdn::{Fdn, FDN_LINES};
pub use filter::Svf;
pub use fm_op::FmOp;
pub use follower::{EnvelopeFollower, GainComputer};
pub use glide::Glide;
pub use ladder::Ladder;
pub use lfo::{Drift, Lfo, LfoShape};
pub use lfsr::{ChipNoise, Lfsr, LfsrKind};
pub use noise::{Crackle, PinkNoise, Rng, WhiteNoise};
pub use onepole::{OnePole, Smoother};
pub use osc::{PolyBlepOsc, Waveform};
pub use ota::OtaLowpass;
pub use oversample::Oversampler;
pub use paula::PaulaFilter;
pub use pitch_shift::PitchShifter;
pub use rotary::{Rotary, RotarySpeed};
pub use shaped_lfo::{LfoWave, ShapedLfo};
pub use sid_osc::SidOsc;
pub use step_osc::StepOsc;
pub use stretch::{stretch, stretch_mapped, StretchMode, StretchOptions, StretchSettings};
pub use vco::{Vco, VcoOut};
pub use wavetable::Wavetable;

pub const TAU: f32 = std::f32::consts::TAU;
