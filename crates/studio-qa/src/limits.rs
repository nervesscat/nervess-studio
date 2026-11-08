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
/// Aliasing of a 3.5 kHz sine at -6 dBFS through a nonlinear effect at its defaults, dB.
pub const MAX_FX_ALIASING_DB: f32 = -60.0;
/// The same with its drive parameters at half their range: hot, but a setting people use.
pub const MAX_FX_ALIASING_DRIVEN_DB: f32 = -40.0;
/// A reverb tail's strongest narrow peak over its local median, dB: above this it rings.
pub const MAX_RINGING_DB: f32 = 20.0;
/// Measured amp attack (to 90 %) over the nominal time.
pub const ATTACK_RATIO: (f32, f32) = (0.5, 2.0);
/// Measured release to -40 dB over the nominal time. The shared envelope's release time is the
/// time to -80 dB, so an exact one reads 0.5 here.
pub const RELEASE_RATIO: (f32, f32) = (0.25, 1.0);

/// Parameters set before click measurements, so a feature that clicks on purpose does not
/// count (the organ's key click is the Hammond's contact bounce).
///
/// The monophonic analogs retrigger their filter envelope on every legato key (the SH-101's
/// Gate + Trig, the Mono/Poly's multi-trigger): each new note opens the filter octaves above
/// the held note's sustain within a few ms, which reads as "top end above the held note" but
/// is the envelope's snap, not a step. They are measured with the filter open and still, so
/// what is left is the VCA and oscillators.
const OPEN_STILL_FILTER: &[(&str, f32)] = &[("env_amt", 0.0), ("cutoff", 8_000.0)];
pub const CLICK_SETUP: &[(&str, &[(&str, f32)])] = &[
    ("synth.organ", &[("click", 0.0)]),
    ("synth.sh101", OPEN_STILL_FILTER),
    ("synth.monopoly", OPEN_STILL_FILTER),
    // The Pro-One's Multiple trigger and the Odyssey's duophonic retrigger do the same: with
    // the filter envelope at zero their steal reads 1.4 and 1.7 dB (13.7 and 7.3 with it).
    ("synth.proone", OPEN_STILL_FILTER),
    ("synth.odyssey", &[("f_env", 0.0), ("cutoff", 8_000.0)]),
];

/// Parameters set before the envelope timing measurements, so a slow level swing that is not
/// the envelope's does not count: synth.monopoly's three detuned VCOs beat (its level swings
/// by half over a second), and synth.poly's chorus I sweeps a comb through the mono sum at
/// 0.5 Hz (+-6 dB on a held C4). With them off, both attacks reach 90 % in about 85 ms of 100.
/// synth.polysix's default BBD Chorus does the same (its mono sum swings by 2x on a held C4,
/// so the held median sits low and the attack read 49 ms); with the effect off, 90 ms.
pub const ENVELOPE_SETUP: &[(&str, &[(&str, f32)])] = &[
    (
        "synth.monopoly",
        &[("v2_detune", 0.0), ("v3_detune", 0.0), ("v4_detune", 0.0)],
    ),
    ("synth.poly", &[("chorus", 0.0)]),
    // The Taurus's second VCO beats against the first (`beat`).
    ("synth.taurus", &[("beat", 0.0)]),
    ("synth.polysix", &[("fx", 0.0)]),
];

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
    (
        "synth.slicer",
        "not measurable here: the bench times C4, and the default loop's slices sit on notes \
         36..43, so C4 is silent (its attack and release are tested in the slicer's own tests)",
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

/// Effects excused from the aliasing limits: (kind, why).
pub const FX_ALIASING_EXEMPT: &[(&str, &str)] = &[
    (
        "fx.bitcrush",
        "by design: sample-rate reduction without a filter is aliasing, and that is the sound",
    ),
    (
        "fx.lofi",
        "by design: its sample-rate reduction aliases on purpose",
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
    // The MS-20's oscillators alias at the top of the keyboard.
    ("synth.ms20", "aliasing"),
    // Its envelopes click on a voice steal.
    ("synth.ms20", "steal click"),
    // The multisampler reads octave mip-maps when pitched up; three octaves up the cubic
    // interpolation still leaves some aliasing.
    ("synth.multisampler", "aliasing"),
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
