//! Thresholds every device is held to, and the devices excused from one, with why.
//!
//! Two kinds of excuse: **by design** (the sound is the point: Paula's raw sample playback
//! aliases, a drum's attack is a transient) and **open** (a real defect not fixed yet; it is
//! still printed by the tests and the report, and the fix removes the line).

/// Aliasing of a held C7 at 48 kHz (off-grid power above what 192 kHz leaves), dB re harmonics.
pub const MAX_ALIASING_DB: f32 = -50.0;
/// A note on, note off (at the shortest attack/release) or voice steal may stand this far above
/// the held note's own top end (> 8 kHz), dB.
pub const MAX_CLICK_DB: f32 = 6.0;
/// DC of a held chord or of an effect's output for a sine in, dBFS.
pub const MAX_DC_DB: f32 = -40.0;
/// L/R correlation must not go below this (out-of-phase stereo vanishes in mono).
pub const MIN_CORRELATION: f32 = -0.2;
/// The mono sum may lose at most this much against the louder channel, dB.
pub const MIN_MONO_LOSS_DB: f32 = -6.0;
/// A parameter swept min → max in automation steps may raise the high-frequency content this
/// far above the effect held still at either end, dB.
pub const MAX_ZIPPER_DB: f32 = 6.0;
/// An effect at its defaults keeps -18 dBFS programme within this many dB.
pub const MAX_EFFECT_GAIN_DB: f32 = 6.0;
/// A reverb tail's strongest narrow peak over its local median, dB: above this it rings.
pub const MAX_RINGING_DB: f32 = 20.0;
/// Measured amp attack (to 90 %) over the nominal time.
pub const ATTACK_RATIO: (f32, f32) = (0.5, 2.0);
/// Measured release to -40 dB over the nominal time. The shared envelope's release time is the
/// time to -80 dB, so an exact one reads 0.5 here.
pub const RELEASE_RATIO: (f32, f32) = (0.25, 1.0);

/// Parameters set before click measurements, so a feature that clicks on purpose does not
/// count (the organ's key click is the Hammond's contact bounce).
pub const CLICK_SETUP: &[(&str, &[(&str, f32)])] = &[("synth.organ", &[("click", 0.0)])];

/// Instruments not measured for clicks at all: drum voices are all transient.
pub fn click_exempt(kind: &str, category: &str) -> bool {
    category == "Drums" || kind == "synth.drums"
}

/// Instruments excused from the aliasing limit.
pub const ALIASING_EXEMPT: &[(&str, &str)] = &[(
    "synth.amiga",
    "by design: Paula plays 8-bit samples by sample-and-hold with no interpolation; its \
     aliasing is the sound (the `filter` LED emulation softens it)",
)];

/// Instruments excused from the click limits: (kind, which check, why).
pub const CLICK_EXEMPT: &[(&str, &str, &str)] = &[];

/// Instruments whose envelope timing does not follow the documented times: (kind, why).
pub const ENVELOPE_EXEMPT: &[(&str, &str)] = &[
    (
        "synth.chip",
        "by design: the NES-style envelope steps volume in 1/15ths, so -40 dB comes early",
    ),
    (
        "synth.gameboy",
        "by design: the Game Boy envelope steps volume in 1/15ths at 64 Hz",
    ),
    (
        "synth.amiga",
        "by design: the Paula volume register is 6-bit, so the release floor comes early",
    ),
];

/// Effects excused from the zipper limit for one parameter: (kind, param, why).
pub const ZIPPER_EXEMPT: &[(&str, &str, &str)] = &[
    (
        "fx.bitcrush",
        "bits",
        "by design: bit depth is a whole number of bits, each step is audible",
    ),
    (
        "fx.gate",
        "lookahead",
        "a lookahead change moves the latency; hosts compensate it, it is not automated",
    ),
    (
        "fx.limiter",
        "lookahead",
        "a lookahead change moves the latency; hosts compensate it, it is not automated",
    ),
    (
        "fx.master_limiter",
        "lookahead",
        "a lookahead change moves the latency; hosts compensate it, it is not automated",
    ),
];

/// Effects excused from the default gain window: (kind, why).
pub const GAIN_EXEMPT: &[(&str, &str)] = &[
    (
        "fx.vocoder",
        "needs a carrier: with programme alone it passes only what its own carrier lets through",
    ),
    (
        "fx.wah",
        "a wah is a swept band pass: at its defaults it passes the band around the pedal, not all",
    ),
];

/// Effect categories not held to the gain window: a filter at its defaults removes part of the
/// spectrum on purpose.
pub const GAIN_EXEMPT_CATEGORIES: &[&str] = &["Filter"];

/// Open defects: (kind, check). Printed, not failed; the PR that fixes one removes its line.
pub const OPEN: &[(&str, &str)] = &[
    // Analog and chip oscillators alias at the top of the keyboard.
    ("synth.monopoly", "aliasing"),
    ("synth.chip", "aliasing"),
    ("synth.acid", "aliasing"),
    ("synth.organ", "aliasing"),
    ("synth.poly", "aliasing"),
    ("synth.matrix", "aliasing"),
    ("synth.sid", "aliasing"),
    ("synth.sh101", "aliasing"),
    ("synth.obx", "aliasing"),
    ("synth.odyssey", "aliasing"),
    // Instrument envelopes click on note off, note on or voice steal.
    ("synth.proone", "release click"),
    ("synth.proone", "attack click"),
    ("synth.proone", "steal click"),
    ("synth.monopoly", "release click"),
    ("synth.monopoly", "steal click"),
    ("synth.organ", "steal click"),
    ("synth.odyssey", "steal click"),
    ("synth.dx", "release click"),
    ("synth.dx", "steal click"),
    ("synth.fm4", "steal click"),
    ("synth.sh101", "attack click"),
    ("synth.sh101", "steal click"),
    ("synth.wave", "release click"),
    ("synth.wave", "attack click"),
    ("synth.wave", "steal click"),
    ("synth.vector", "release click"),
    ("synth.sampler", "release click"),
    ("synth.sampler", "attack click"),
    ("synth.sampler", "steal click"),
    ("synth.additive", "release click"),
    ("synth.additive", "attack click"),
    ("synth.additive", "steal click"),
    ("synth.cz", "steal click"),
    ("synth.odyssey", "steal click"),
    // Amp attack slower than its knob says.
    ("synth.monopoly", "attack time"),
    ("synth.poly", "attack time"),
    ("synth.taurus", "attack time"),
    ("synth.taurus", "attack time"),
    // Dynamics: output, makeup and threshold gains step per block.
    ("fx.compressor", "zipper"),
    ("fx.opto", "zipper"),
    ("fx.expander", "zipper"),
    ("fx.limiter", "zipper"),
    ("fx.master_limiter", "zipper"),
    ("fx.transient", "zipper"),
    ("fx.channel_strip", "zipper"),
    ("fx.glue", "zipper"),
    // EQ: band and output gains step per block.
    ("fx.eq", "zipper"),
    ("fx.dynamic_eq", "zipper"),
    ("fx.vintage_eq", "zipper"),
    // Saturation and distortion: output gain steps per block.
    ("fx.drive", "zipper"),
    ("fx.tape", "zipper"),
    ("fx.exciter", "zipper"),
    ("fx.amp", "zipper"),
    ("fx.console", "zipper"),
    // Ring modulator drive.
    ("fx.ringmod", "zipper"),
    // Plate size jumps its delay lines.
    ("fx.plate", "zipper"),
];

pub fn exempt<'a>(list: &'a [(&str, &str)], kind: &str) -> Option<&'a str> {
    list.iter().find(|(k, _)| *k == kind).map(|(_, why)| *why)
}

pub fn zipper_exempt(kind: &str, param: &str) -> Option<&'static str> {
    ZIPPER_EXEMPT
        .iter()
        .find(|(k, p, _)| *k == kind && *p == param)
        .map(|(_, _, why)| *why)
}

pub fn click_exempt_why(kind: &str, check: &str) -> Option<&'static str> {
    CLICK_EXEMPT
        .iter()
        .find(|(k, c, _)| *k == kind && *c == check)
        .map(|(_, _, why)| *why)
}
