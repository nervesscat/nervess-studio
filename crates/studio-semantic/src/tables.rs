//! Per-device adjective tables for every built-in instrument and effect.
//!
//! Each entry lists, for an adjective, the parameter moves at amount 1 with their musical
//! ranges. An adjective missing from a device's table falls back to its opposite, negated
//! (a device that only lists "brighter" gets "darker" for free); a device with a table never
//! falls back to the generic mapping, so a table is the whole truth for its device.
//! FM synths (`synth.fm4`, `synth.dx`) are computed: which operators are modulators depends
//! on the algorithm.

use crate::Adjective::{self, *};
use crate::{add, mul, set, set_if, steps, Move};
use studio_device::DeviceInfo;

type Table = &'static [(Adjective, &'static [Move])];

const HZ_TOP: f32 = 16_000.0;

/// A subtractive synth's filter: open for brighter, close for darker.
macro_rules! filter_brighter {
    ($cut:literal) => {
        mul($cut, 1.6, 300.0, HZ_TOP)
    };
}

static TABLES: &[(&str, Table)] = &[
    // ---- instruments ----
    (
        "synth.alphajuno",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("env_amt", 0.08, 0.0, 0.8)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 20_000.0),
                    add("env_amt", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                    set_if("sub", 0.0, 1.0),
                    add("sub_level", 0.15, 0.0, 0.7),
                    add("drift", 0.1, 0.0, 0.6),
                ],
            ),
            (
                Punchier,
                &[
                    mul("t1", 0.4, 0.001, 10.0),
                    mul("t2", 0.75, 0.05, 10.0),
                    add("env_amt", 0.15, 0.0, 0.8),
                    add("vel_sens", 0.15, 0.0, 0.8),
                ],
            ),
            (
                Wider,
                &[
                    steps("unison", 1.0, 1.0, 6.0),
                    mul("detune", 1.3, 8.0, 40.0),
                    add("spread", 0.2, 0.0, 1.0),
                    set_if("chorus", 0.0, 1.0),
                ],
            ),
            (
                MoreSpace,
                &[mul("t4", 1.5, 0.1, 4.0), set_if("chorus", 0.0, 1.0)],
            ),
            (
                Dirtier,
                &[
                    add("resonance", 0.15, 0.0, 0.8),
                    add("noise", 0.05, 0.0, 0.3),
                    add("drift", 0.1, 0.0, 0.7),
                ],
            ),
            (
                Softer,
                &[
                    mul("t1", 3.0, 0.01, 1.0),
                    mul("t4", 1.5, 0.1, 3.0),
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                    add("env_amt", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "synth.basic",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("resonance", 0.05, 0.0, 0.5)],
            ),
            (Darker, &[mul("cutoff", 0.62, 150.0, 20_000.0)]),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                    set_if("wave", 2.0, 1.0),
                ],
            ),
            (
                Punchier,
                &[
                    mul("attack", 0.4, 0.001, 5.0),
                    mul("decay", 0.8, 0.08, 5.0),
                    add("sustain", -0.1, 0.3, 1.0),
                ],
            ),
            (MoreSpace, &[mul("release", 1.5, 0.1, 4.0)]),
            (
                Dirtier,
                &[add("resonance", 0.15, 0.0, 0.8), set_if("wave", 0.0, 1.0)],
            ),
            (
                Softer,
                &[
                    mul("attack", 2.5, 0.01, 0.5),
                    mul("release", 1.3, 0.1, 3.0),
                    mul("cutoff", 0.85, 400.0, 20_000.0),
                ],
            ),
        ],
    ),
    (
        "synth.obx",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("env_amt", 0.08, 0.0, 0.85)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 18000.0),
                    add("env_amt", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 18000.0),
                    add("slop", 0.15, 0.0, 0.7),
                ],
            ),
            (
                Punchier,
                &[
                    mul("amp_attack", 0.4, 0.001, 10.0),
                    mul("f_decay", 0.75, 0.05, 10.0),
                    add("env_amt", 0.15, 0.0, 0.85),
                ],
            ),
            (Wider, &[add("spread", 0.3, 0.0, 1.0)]),
            (MoreSpace, &[mul("amp_release", 1.5, 0.1, 4.0)]),
            (
                Dirtier,
                &[
                    add("resonance", 0.15, 0.0, 0.8),
                    add("noise", 0.05, 0.0, 0.3),
                ],
            ),
            (
                Softer,
                &[
                    mul("amp_attack", 3.0, 0.01, 1.0),
                    mul("amp_release", 1.5, 0.1, 3.0),
                    mul("cutoff", 0.8, 400.0, 18000.0),
                ],
            ),
        ],
    ),
    (
        "synth.chip",
        &[
            (
                Brighter,
                &[set_if("duty", 2.0, 1.0), set_if("duty", 3.0, 1.0)],
            ),
            (
                Darker,
                &[set_if("duty", 0.0, 2.0), set_if("duty", 1.0, 2.0)],
            ),
            (
                Warmer,
                &[set_if("duty", 0.0, 2.0), set_if("duty", 1.0, 2.0)],
            ),
            (
                Punchier,
                &[
                    mul("attack", 0.3, 0.0, 2.0),
                    mul("decay", 0.7, 0.05, 4.0),
                    add("sustain", -0.15, 0.2, 1.0),
                ],
            ),
            (Wider, &[mul("detune", 1.5, 4.0, 30.0)]),
            (MoreSpace, &[mul("release", 1.6, 0.05, 2.0)]),
            (
                Dirtier,
                &[set_if("duty", 2.0, 0.0), mul("detune", 1.4, 4.0, 40.0)],
            ),
            (
                Softer,
                &[
                    mul("attack", 3.0, 0.01, 0.3),
                    mul("release", 2.0, 0.05, 2.0),
                ],
            ),
        ],
    ),
    (
        "synth.cs80",
        &[
            (Brighter, &[add("brilliance", 0.25, -1.0, 1.0)]),
            (Darker, &[add("brilliance", -0.25, -1.0, 1.0)]),
            (
                Warmer,
                &[
                    mul("i_lpf", 0.8, 400.0, 18000.0),
                    add("slop", 0.15, 0.0, 0.7),
                    add("detune", 0.1, 0.0, 0.6),
                ],
            ),
            (
                Punchier,
                &[
                    mul("i_attack", 0.4, 0.001, 10.0),
                    mul("i_f_decay", 0.75, 0.05, 10.0),
                    add("i_env_amt", 0.1, 0.0, 0.85),
                ],
            ),
            (Wider, &[add("stereo", 0.3, 0.0, 1.0)]),
            (
                MoreSpace,
                &[
                    mul("i_release", 1.5, 0.1, 4.0),
                    mul("ii_release", 1.5, 0.1, 4.0),
                ],
            ),
            (
                Dirtier,
                &[
                    add("resonance", 0.15, 0.0, 0.8),
                    add("i_noise", 0.05, 0.0, 0.3),
                ],
            ),
            (
                Softer,
                &[
                    mul("i_attack", 3.0, 0.01, 1.0),
                    mul("i_release", 1.5, 0.1, 3.0),
                    add("brilliance", -0.15, -1.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "synth.mono",
        &[
            (
                Brighter,
                &[
                    filter_brighter!("cutoff"),
                    add("contour", 0.1, 0.0, 0.9),
                    add("emphasis", 0.05, 0.0, 0.6),
                ],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 20_000.0),
                    add("contour", -0.1, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                    add("drive", 0.15, 0.0, 0.6),
                ],
            ),
            (
                Punchier,
                &[
                    mul("a_attack", 0.4, 0.001, 10.0),
                    mul("f_decay", 0.75, 0.05, 20.0),
                    add("contour", 0.15, 0.0, 0.9),
                ],
            ),
            (
                Dirtier,
                &[
                    add("drive", 0.25, 0.0, 1.0),
                    add("emphasis", 0.1, 0.0, 0.85),
                    add("noise_level", 0.05, 0.0, 0.3),
                ],
            ),
            (
                Softer,
                &[
                    mul("a_attack", 3.0, 0.01, 0.5),
                    mul("f_attack", 3.0, 0.01, 1.0),
                    mul("cutoff", 0.8, 300.0, 20_000.0),
                    add("drive", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "synth.jupiter",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("env_amt", 0.08, 0.0, 0.85)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 18000.0),
                    add("env_amt", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 18000.0),
                    add("slop", 0.15, 0.0, 0.7),
                ],
            ),
            (
                Punchier,
                &[
                    mul("e2_attack", 0.4, 0.001, 10.0),
                    mul("e1_decay", 0.75, 0.05, 10.0),
                    add("env_amt", 0.15, 0.0, 0.85),
                ],
            ),
            (Wider, &[add("spread", 0.3, 0.0, 1.0)]),
            (MoreSpace, &[mul("e2_release", 1.5, 0.1, 4.0)]),
            (
                Dirtier,
                &[
                    add("resonance", 0.15, 0.0, 0.8),
                    add("cross_mod", 0.1, 0.0, 0.5),
                ],
            ),
            (
                Softer,
                &[
                    mul("e2_attack", 3.0, 0.01, 1.0),
                    mul("e2_release", 1.5, 0.1, 3.0),
                    mul("cutoff", 0.8, 400.0, 18000.0),
                ],
            ),
        ],
    ),
    (
        "synth.organ",
        &[
            (
                Brighter,
                &[
                    steps("db_4", 2.0, 0.0, 8.0),
                    steps("db_2", 2.0, 0.0, 8.0),
                    steps("db_1", 1.0, 0.0, 8.0),
                ],
            ),
            (
                Darker,
                &[
                    steps("db_2", -2.0, 0.0, 8.0),
                    steps("db_1_3_5", -2.0, 0.0, 8.0),
                    steps("db_1_1_3", -2.0, 0.0, 8.0),
                    steps("db_1", -2.0, 0.0, 8.0),
                    steps("db_16", 1.0, 0.0, 8.0),
                ],
            ),
            (
                Warmer,
                &[
                    steps("db_16", 1.0, 0.0, 8.0),
                    steps("db_5_1_3", 1.0, 0.0, 8.0),
                    add("drive", 0.1, 0.0, 0.5),
                    add("click", -0.1, 0.1, 1.0),
                ],
            ),
            (Punchier, &[set("perc", 1.0), add("click", 0.15, 0.0, 0.8)]),
            (
                Wider,
                &[set_if("rotary", 0.0, 1.0), add("rotary_mix", 0.2, 0.0, 1.0)],
            ),
            (
                MoreSpace,
                &[set_if("rotary", 0.0, 1.0), add("rotary_mix", 0.2, 0.0, 1.0)],
            ),
            (
                Dirtier,
                &[add("drive", 0.25, 0.0, 1.0), add("leakage", 0.15, 0.0, 0.7)],
            ),
            (
                Softer,
                &[
                    add("click", -0.2, 0.0, 1.0),
                    set("perc", 0.0),
                    add("drive", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "synth.ms20",
        &[
            (Brighter, &[filter_brighter!("lp_cutoff")]),
            (Darker, &[mul("lp_cutoff", 0.62, 150.0, 18000.0)]),
            (
                Warmer,
                &[
                    mul("lp_cutoff", 0.8, 400.0, 18000.0),
                    add("drive", 0.1, 0.0, 0.6),
                ],
            ),
            (
                Punchier,
                &[
                    mul("eg2_attack", 0.4, 0.001, 10.0),
                    mul("eg2_decay", 0.75, 0.05, 10.0),
                    add("f_eg", 0.1, -1.0, 0.9),
                ],
            ),
            (MoreSpace, &[mul("eg2_release", 1.5, 0.1, 4.0)]),
            (
                Dirtier,
                &[add("drive", 0.2, 0.0, 1.0), add("lp_peak", 0.1, 0.0, 0.9)],
            ),
            (
                Softer,
                &[
                    mul("eg2_attack", 3.0, 0.01, 1.0),
                    mul("lp_cutoff", 0.8, 400.0, 18000.0),
                    add("drive", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "synth.poly",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("env_amt", 0.08, 0.0, 0.8)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 20_000.0),
                    add("env_amt", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                    add("sub", 0.2, 0.0, 0.7),
                    add("drift", 0.1, 0.0, 0.6),
                ],
            ),
            (
                Punchier,
                &[
                    mul("attack", 0.4, 0.001, 3.0),
                    mul("decay", 0.75, 0.05, 12.0),
                    add("env_amt", 0.15, 0.0, 0.8),
                    add("vel_sens", 0.15, 0.0, 0.8),
                ],
            ),
            (
                Wider,
                &[
                    steps("unison", 1.0, 1.0, 4.0),
                    mul("detune", 1.3, 8.0, 30.0),
                    add("spread", 0.2, 0.0, 1.0),
                    set_if("chorus", 0.0, 1.0),
                ],
            ),
            (
                MoreSpace,
                &[mul("release", 1.5, 0.1, 4.0), set_if("chorus", 0.0, 2.0)],
            ),
            (
                Dirtier,
                &[
                    add("resonance", 0.15, 0.0, 0.8),
                    add("noise", 0.05, 0.0, 0.3),
                    add("drift", 0.1, 0.0, 0.7),
                ],
            ),
            (
                Softer,
                &[
                    mul("attack", 3.0, 0.01, 1.0),
                    mul("release", 1.5, 0.1, 3.0),
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                    add("env_amt", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "synth.monopoly",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("env_amt", 0.08, 0.0, 0.85)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 20_000.0),
                    add("env_amt", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                    add("slop", 0.15, 0.0, 0.7),
                ],
            ),
            (
                Punchier,
                &[
                    mul("amp_attack", 0.4, 0.001, 10.0),
                    mul("f_decay", 0.75, 0.05, 10.0),
                    add("env_amt", 0.15, 0.0, 0.85),
                ],
            ),
            (
                MoreSpace,
                &[
                    mul("amp_release", 1.5, 0.1, 4.0),
                    mul("f_release", 1.3, 0.1, 4.0),
                ],
            ),
            (
                Dirtier,
                &[
                    add("resonance", 0.15, 0.0, 0.8),
                    add("xmod", 0.1, 0.0, 0.6),
                    add("slop", 0.2, 0.0, 1.0),
                ],
            ),
            (
                Softer,
                &[
                    mul("amp_attack", 3.0, 0.01, 1.0),
                    mul("f_attack", 3.0, 0.01, 1.0),
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                    add("env_amt", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "synth.prophet",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("env_amt", 0.08, 0.0, 0.85)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 20_000.0),
                    add("env_amt", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                    add("vintage", 0.15, 0.0, 0.7),
                    add("b_level", 0.2, 0.0, 0.7),
                ],
            ),
            (
                Punchier,
                &[
                    mul("amp_attack", 0.4, 0.001, 10.0),
                    mul("f_decay", 0.75, 0.05, 10.0),
                    add("env_amt", 0.15, 0.0, 0.85),
                ],
            ),
            (
                Wider,
                &[
                    add("b_level", 0.3, 0.0, 0.8),
                    mul("b_fine", 1.4, 4.0, 20.0),
                    add("unison_detune", 0.15, 0.0, 0.6),
                ],
            ),
            (
                MoreSpace,
                &[
                    mul("amp_release", 1.5, 0.1, 4.0),
                    mul("f_release", 1.3, 0.1, 4.0),
                ],
            ),
            (
                Dirtier,
                &[
                    add("resonance", 0.15, 0.0, 0.8),
                    add("noise", 0.05, 0.0, 0.3),
                    add("vintage", 0.2, 0.0, 1.0),
                ],
            ),
            (
                Softer,
                &[
                    mul("amp_attack", 3.0, 0.01, 1.0),
                    mul("f_attack", 3.0, 0.01, 1.0),
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                    add("env_amt", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "synth.memorymoog",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("contour", 0.08, 0.0, 0.85)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 18000.0),
                    add("contour", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 18000.0),
                    add("slop", 0.15, 0.0, 0.7),
                ],
            ),
            (
                Punchier,
                &[
                    mul("amp_attack", 0.4, 0.001, 10.0),
                    mul("f_decay", 0.75, 0.05, 10.0),
                    add("contour", 0.15, 0.0, 0.85),
                ],
            ),
            (Wider, &[add("spread", 0.3, 0.0, 1.0)]),
            (MoreSpace, &[mul("amp_release", 1.5, 0.1, 4.0)]),
            (
                Dirtier,
                &[
                    add("emphasis", 0.15, 0.0, 0.8),
                    add("noise", 0.05, 0.0, 0.3),
                ],
            ),
            (
                Softer,
                &[
                    mul("amp_attack", 3.0, 0.01, 1.0),
                    mul("amp_release", 1.5, 0.1, 3.0),
                    mul("cutoff", 0.8, 400.0, 18000.0),
                ],
            ),
        ],
    ),
    (
        "synth.drums",
        &[
            (
                Brighter,
                &[
                    add("closed_hat_tune", 2.0, -12.0, 12.0),
                    add("open_hat_tune", 2.0, -12.0, 12.0),
                    add("snare_snappy", 0.15, 0.0, 1.0),
                    add("kick_attack", 0.1, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("kick_decay", 1.2, 0.5, 2.5),
                    add("kick_tune", -1.0, -6.0, 12.0),
                    add("snare_tune", -1.0, -6.0, 12.0),
                    add("drive", 0.1, 0.0, 0.5),
                ],
            ),
            (
                Punchier,
                &[
                    add("kick_attack", 0.2, 0.0, 1.0),
                    add("snare_snappy", 0.1, 0.0, 1.0),
                    mul("kick_decay", 0.85, 0.4, 4.0),
                    add("velocity", 0.1, 0.0, 1.0),
                ],
            ),
            (
                Wider,
                &[
                    mul("snare_pan", 1.5, -1.0, 1.0),
                    mul("clap_pan", 1.5, -0.6, 0.6),
                    mul("rim_pan", 1.5, -1.0, 1.0),
                    mul("closed_hat_pan", 1.5, -1.0, 1.0),
                    mul("open_hat_pan", 1.5, -1.0, 1.0),
                    mul("low_tom_pan", 1.5, -1.0, 1.0),
                    mul("mid_tom_pan", 1.5, -1.0, 1.0),
                    mul("high_tom_pan", 1.5, -1.0, 1.0),
                    mul("cowbell_pan", 1.5, -1.0, 1.0),
                    mul("crash_pan", 1.5, -1.0, 1.0),
                ],
            ),
            (
                MoreSpace,
                &[
                    mul("crash_decay", 1.3, 0.1, 4.0),
                    mul("open_hat_decay", 1.3, 0.1, 3.0),
                    mul("snare_decay", 1.15, 0.1, 3.0),
                    mul("clap_decay", 1.2, 0.1, 3.0),
                ],
            ),
            (Dirtier, &[add("drive", 0.25, 0.0, 1.0)]),
            (
                Softer,
                &[
                    add("kick_attack", -0.2, 0.0, 1.0),
                    add("snare_snappy", -0.15, 0.0, 1.0),
                    add("drive", -0.15, 0.0, 1.0),
                    add("closed_hat_level", -2.0, -24.0, 6.0),
                ],
            ),
        ],
    ),
    (
        "synth.acid",
        &[
            (
                Brighter,
                &[
                    mul("cutoff", 1.6, 300.0, 6000.0),
                    add("env_mod", 0.08, 0.0, 0.9),
                ],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 60.0, 6000.0),
                    add("env_mod", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 100.0, 6000.0),
                    add("resonance", -0.1, 0.2, 1.0),
                ],
            ),
            (
                Punchier,
                &[
                    add("accent", 0.1, 0.0, 1.0),
                    add("env_mod", 0.1, 0.0, 0.9),
                    mul("amp_decay", 0.75, 0.15, 5.0),
                ],
            ),
            (MoreSpace, &[mul("release", 1.5, 0.005, 0.3)]),
            (
                Dirtier,
                &[
                    add("drive", 0.2, 0.0, 1.0),
                    add("resonance", 0.08, 0.0, 0.95),
                ],
            ),
            (
                Softer,
                &[
                    add("resonance", -0.1, 0.0, 1.0),
                    mul("cutoff", 0.8, 100.0, 6000.0),
                    add("drive", -0.1, 0.0, 1.0),
                    mul("amp_decay", 1.3, 0.1, 4.0),
                    add("env_mod", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "synth.strings",
        &[
            (
                Brighter,
                &[
                    add("brightness", 0.15, 0.0, 1.0),
                    add("formant", 0.1, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    add("brightness", -0.15, 0.1, 1.0),
                    add("viola", 0.15, 0.0, 1.0),
                    add("bass", 0.15, 0.0, 0.7),
                ],
            ),
            (
                Punchier,
                &[
                    mul("attack", 0.4, 0.005, 5.0),
                    mul("release", 0.8, 0.1, 10.0),
                ],
            ),
            (
                Wider,
                &[
                    add("width", 0.2, 0.0, 1.0),
                    add("ens_depth", 0.15, 0.0, 1.0),
                ],
            ),
            (
                MoreSpace,
                &[
                    mul("release", 1.5, 0.2, 6.0),
                    add("ens_depth", 0.1, 0.0, 1.0),
                ],
            ),
            (
                Dirtier,
                &[
                    add("formant", 0.2, 0.0, 1.0),
                    add("brightness", 0.1, 0.0, 1.0),
                ],
            ),
            (
                Softer,
                &[
                    mul("attack", 2.0, 0.05, 2.0),
                    add("brightness", -0.1, 0.1, 1.0),
                ],
            ),
        ],
    ),
    (
        "synth.sh101",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("env_amt", 0.08, 0.0, 0.85)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 18000.0),
                    add("env_amt", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 18000.0),
                    add("sub", 0.15, 0.0, 0.8),
                ],
            ),
            (
                Punchier,
                &[
                    mul("attack", 0.4, 0.001, 5.0),
                    mul("decay", 0.75, 0.05, 5.0),
                    add("env_amt", 0.15, 0.0, 0.85),
                ],
            ),
            (MoreSpace, &[mul("release", 1.5, 0.1, 4.0)]),
            (
                Dirtier,
                &[
                    add("resonance", 0.15, 0.0, 0.8),
                    add("noise", 0.05, 0.0, 0.3),
                ],
            ),
            (
                Softer,
                &[
                    mul("attack", 3.0, 0.01, 1.0),
                    mul("release", 1.5, 0.1, 3.0),
                    mul("cutoff", 0.8, 400.0, 18000.0),
                ],
            ),
        ],
    ),
    (
        "synth.sid",
        &[
            (
                Brighter,
                &[
                    mul("cutoff", 1.6, 300.0, 11_000.0),
                    add("resonance", 0.05, 0.0, 0.6),
                ],
            ),
            (Darker, &[mul("cutoff", 0.62, 150.0, 12_000.0)]),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 12_000.0),
                    set_if("model", 1.0, 0.0),
                ],
            ),
            (
                Punchier,
                &[
                    steps("attack", -2.0, 0.0, 15.0),
                    steps("decay", -1.0, 3.0, 15.0),
                    add("env_amount", 1.0, -6.0, 6.0),
                ],
            ),
            (
                Wider,
                &[
                    add("osc2_level", 0.3, 0.0, 0.7),
                    add("osc2_fine", 8.0, -20.0, 20.0),
                ],
            ),
            (MoreSpace, &[steps("release", 2.0, 0.0, 13.0)]),
            (
                Dirtier,
                &[add("resonance", 0.15, 0.0, 0.85), set_if("model", 1.0, 0.0)],
            ),
            (
                Softer,
                &[
                    steps("attack", 2.0, 0.0, 8.0),
                    mul("cutoff", 0.8, 400.0, 12_000.0),
                    steps("release", 1.0, 0.0, 12.0),
                ],
            ),
        ],
    ),
    (
        "synth.matrix",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("vcf_env1", 0.08, 0.0, 0.85)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 18000.0),
                    add("vcf_env1", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 18000.0),
                    add("slop", 0.15, 0.0, 0.7),
                ],
            ),
            (
                Punchier,
                &[
                    mul("e2_attack", 0.4, 0.001, 10.0),
                    mul("e1_decay", 0.75, 0.05, 10.0),
                    add("vcf_env1", 0.15, 0.0, 0.85),
                ],
            ),
            (MoreSpace, &[mul("e2_release", 1.5, 0.1, 4.0)]),
            (
                Dirtier,
                &[
                    add("resonance", 0.15, 0.0, 0.8),
                    add("vcf_fm", 0.1, 0.0, 0.5),
                ],
            ),
            (
                Softer,
                &[
                    mul("e2_attack", 3.0, 0.01, 1.0),
                    mul("e2_release", 1.5, 0.1, 3.0),
                    mul("cutoff", 0.8, 400.0, 18000.0),
                ],
            ),
        ],
    ),
    (
        "synth.wave",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("position", 0.1, 0.0, 1.0)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 20_000.0),
                    add("position", -0.1, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                    add("resonance", -0.05, 0.05, 1.0),
                ],
            ),
            (
                Punchier,
                &[
                    mul("attack", 0.4, 0.001, 10.0),
                    add("env_filter", 1.0, -6.0, 6.0),
                    mul("mod_decay", 0.75, 0.05, 10.0),
                ],
            ),
            (
                Wider,
                &[
                    add("osc2_mix", 0.2, 0.0, 0.6),
                    mul("osc2_detune", 1.3, 5.0, 25.0),
                ],
            ),
            (MoreSpace, &[mul("release", 1.5, 0.1, 5.0)]),
            (
                Dirtier,
                &[set("lofi", 1.0), add("resonance", 0.15, 0.0, 0.85)],
            ),
            (
                Softer,
                &[
                    mul("attack", 3.0, 0.01, 1.0),
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                    add("env_filter", -1.0, -6.0, 6.0),
                ],
            ),
        ],
    ),
    (
        "synth.polysix",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("eg_int", 0.08, 0.0, 0.85)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 18000.0),
                    add("eg_int", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 18000.0),
                    add("sub_level", 0.15, 0.0, 0.7),
                ],
            ),
            (
                Punchier,
                &[
                    mul("attack", 0.4, 0.001, 10.0),
                    mul("decay", 0.75, 0.05, 10.0),
                    add("eg_int", 0.15, 0.0, 0.85),
                ],
            ),
            (MoreSpace, &[mul("release", 1.5, 0.1, 4.0)]),
            (
                Dirtier,
                &[
                    add("resonance", 0.15, 0.0, 0.8),
                    add("noise", 0.05, 0.0, 0.3),
                ],
            ),
            (
                Softer,
                &[
                    mul("attack", 3.0, 0.01, 1.0),
                    mul("release", 1.5, 0.1, 3.0),
                    mul("cutoff", 0.8, 400.0, 18000.0),
                ],
            ),
        ],
    ),
    (
        "synth.gameboy",
        &[
            (
                Brighter,
                &[set_if("duty", 2.0, 1.0), set_if("duty", 3.0, 1.0)],
            ),
            (
                Darker,
                &[set_if("duty", 0.0, 2.0), set_if("duty", 1.0, 2.0)],
            ),
            (
                Warmer,
                &[set_if("duty", 0.0, 2.0), set_if("duty", 1.0, 2.0)],
            ),
            (
                Punchier,
                &[
                    add("velocity", 0.15, 0.0, 1.0),
                    steps("env_volume", 2.0, 0.0, 15.0),
                ],
            ),
            (MoreSpace, &[mul("release", 2.0, 0.05, 1.5)]),
            (
                Dirtier,
                &[set_if("duty", 2.0, 0.0), set("noise_width", 1.0)],
            ),
            (
                Softer,
                &[
                    mul("release", 2.0, 0.05, 1.0),
                    steps("env_volume", -2.0, 4.0, 15.0),
                ],
            ),
        ],
    ),
    (
        "synth.odyssey",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("f_env", 0.08, 0.0, 0.85)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 18000.0),
                    add("f_env", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 18000.0),
                    add("slop", 0.15, 0.0, 0.7),
                ],
            ),
            (
                Punchier,
                &[
                    mul("adsr_attack", 0.4, 0.001, 10.0),
                    mul("adsr_decay", 0.75, 0.05, 10.0),
                    add("f_env", 0.15, 0.0, 0.85),
                ],
            ),
            (MoreSpace, &[mul("adsr_release", 1.5, 0.1, 4.0)]),
            (
                Dirtier,
                &[
                    add("resonance", 0.15, 0.0, 0.8),
                    add("ring_level", 0.1, 0.0, 0.5),
                ],
            ),
            (
                Softer,
                &[
                    mul("adsr_attack", 3.0, 0.01, 1.0),
                    mul("adsr_release", 1.5, 0.1, 3.0),
                    mul("cutoff", 0.8, 400.0, 18000.0),
                ],
            ),
        ],
    ),
    (
        "synth.sampler",
        &[
            (Brighter, &[mul("cutoff", 1.6, 300.0, 20_000.0)]),
            (
                Darker,
                &[
                    set_if("filter", 0.0, 1.0),
                    mul("cutoff", 0.62, 150.0, 20_000.0),
                ],
            ),
            (
                Warmer,
                &[
                    set_if("filter", 0.0, 1.0),
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                ],
            ),
            (
                Punchier,
                &[
                    mul("attack", 0.4, 0.0, 10.0),
                    add("vel_sens", 0.15, 0.0, 1.0),
                    mul("decay", 0.85, 0.1, 20.0),
                ],
            ),
            (MoreSpace, &[mul("release", 1.6, 0.1, 5.0)]),
            (
                Dirtier,
                &[set("interp", 2.0), add("resonance", 0.15, 0.0, 0.8)],
            ),
            (
                Softer,
                &[mul("attack", 3.0, 0.01, 0.5), mul("release", 1.5, 0.1, 5.0)],
            ),
        ],
    ),
    // ---- effects ----
    (
        "synth.taurus",
        &[
            (
                Brighter,
                &[
                    mul("cutoff", 1.6, 100.0, 8000.0),
                    add("contour", 0.08, 0.0, 0.85),
                ],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 40.0, 8000.0),
                    add("contour", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[mul("cutoff", 0.8, 60.0, 8000.0), add("beat", 0.1, 0.0, 0.6)],
            ),
            (
                Punchier,
                &[
                    mul("attack", 0.4, 0.001, 5.0),
                    mul("f_decay", 0.75, 0.05, 5.0),
                    add("contour", 0.15, 0.0, 0.85),
                ],
            ),
            (MoreSpace, &[mul("release", 1.5, 0.05, 3.0)]),
            (Dirtier, &[add("emphasis", 0.15, 0.0, 0.8)]),
            (
                Softer,
                &[
                    mul("attack", 3.0, 0.01, 1.0),
                    mul("release", 1.5, 0.05, 3.0),
                    mul("cutoff", 0.8, 60.0, 8000.0),
                ],
            ),
        ],
    ),
    (
        "fx.bitcrush",
        &[
            (Brighter, &[mul("rate", 1.5, 4000.0, 48_000.0)]),
            (Darker, &[mul("rate", 0.66, 2000.0, 48_000.0)]),
            (
                Warmer,
                &[
                    mul("rate", 0.85, 3000.0, 48_000.0),
                    steps("bits", 1.0, 1.0, 16.0),
                ],
            ),
            (
                Dirtier,
                &[
                    steps("bits", -2.0, 2.0, 16.0),
                    mul("rate", 0.8, 3000.0, 48_000.0),
                ],
            ),
            (
                Softer,
                &[steps("bits", 2.0, 1.0, 16.0), add("mix", -0.15, 0.2, 1.0)],
            ),
        ],
    ),
    (
        "synth.proone",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("env_amt", 0.08, 0.0, 0.85)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 18000.0),
                    add("env_amt", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 18000.0),
                    add("b_level", 0.15, 0.0, 0.8),
                ],
            ),
            (
                Punchier,
                &[
                    mul("amp_attack", 0.4, 0.001, 10.0),
                    mul("f_decay", 0.75, 0.05, 10.0),
                    add("env_amt", 0.15, 0.0, 0.85),
                ],
            ),
            (MoreSpace, &[mul("amp_release", 1.5, 0.1, 4.0)]),
            (
                Dirtier,
                &[
                    add("resonance", 0.15, 0.0, 0.8),
                    add("noise", 0.05, 0.0, 0.3),
                ],
            ),
            (
                Softer,
                &[
                    mul("amp_attack", 3.0, 0.01, 1.0),
                    mul("amp_release", 1.5, 0.1, 3.0),
                    mul("cutoff", 0.8, 400.0, 18000.0),
                ],
            ),
        ],
    ),
    (
        "fx.chorus",
        &[
            (Brighter, &[mul("tone", 1.3, 3000.0, 16_000.0)]),
            (
                Warmer,
                &[
                    mul("tone", 0.8, 3000.0, 16_000.0),
                    add("noise", 0.05, 0.0, 0.4),
                ],
            ),
            (
                Wider,
                &[
                    add("width", 0.2, 0.0, 1.0),
                    add("depth", 0.1, 0.0, 0.9),
                    add("mix", 0.1, 0.0, 0.7),
                ],
            ),
            (
                MoreSpace,
                &[add("mix", 0.1, 0.0, 0.7), mul("delay", 1.3, 2.0, 20.0)],
            ),
            (Dirtier, &[add("noise", 0.15, 0.0, 0.6)]),
            (
                Softer,
                &[add("depth", -0.1, 0.1, 1.0), add("noise", -0.1, 0.0, 1.0)],
            ),
        ],
    ),
    (
        "fx.multi_chorus",
        &[
            (Brighter, &[mul("high_cut", 1.3, 4000.0, 20_000.0)]),
            (Darker, &[mul("high_cut", 0.75, 2000.0, 20_000.0)]),
            (
                Warmer,
                &[
                    mul("high_cut", 0.85, 3000.0, 20_000.0),
                    mul("low_cut", 0.75, 20.0, 1000.0),
                ],
            ),
            (
                Wider,
                &[
                    add("width", 0.2, 0.0, 1.0),
                    steps("voices", 1.0, 0.0, 6.0),
                    add("mix", 0.08, 0.0, 0.8),
                ],
            ),
            (
                MoreSpace,
                &[mul("delay", 1.3, 4.0, 30.0), add("mix", 0.1, 0.0, 0.8)],
            ),
            (Dirtier, &[add("feedback", 0.15, 0.0, 0.6)]),
            (
                Softer,
                &[add("depth", -0.1, 0.05, 1.0), add("mix", -0.1, 0.1, 1.0)],
            ),
        ],
    ),
    (
        "synth.jx8p",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("env_amt", 0.08, 0.0, 0.85)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 18000.0),
                    add("env_amt", -0.08, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 18000.0),
                    add("d2_level", 0.1, 0.0, 0.9),
                ],
            ),
            (
                Punchier,
                &[
                    mul("e2_attack", 0.4, 0.001, 10.0),
                    mul("e1_decay", 0.75, 0.05, 10.0),
                    add("env_amt", 0.15, 0.0, 0.85),
                ],
            ),
            (MoreSpace, &[mul("e2_release", 1.5, 0.1, 4.0)]),
            (
                Dirtier,
                &[
                    add("resonance", 0.15, 0.0, 0.8),
                    add("xmod_depth", 0.1, 0.0, 0.6),
                ],
            ),
            (
                Softer,
                &[
                    mul("e2_attack", 3.0, 0.01, 1.0),
                    mul("e2_release", 1.5, 0.1, 3.0),
                    mul("cutoff", 0.8, 400.0, 18000.0),
                ],
            ),
        ],
    ),
    (
        "fx.delay",
        &[
            (Brighter, &[mul("high_cut", 1.4, 2000.0, 18_000.0)]),
            (Darker, &[mul("high_cut", 0.7, 1500.0, 20_000.0)]),
            (
                Warmer,
                &[
                    mul("high_cut", 0.8, 2000.0, 20_000.0),
                    add("drive", 0.1, 0.0, 0.5),
                ],
            ),
            (Punchier, &[add("duck", 0.25, 0.0, 0.9)]),
            (
                Wider,
                &[add("width", 0.2, 0.0, 1.0), set_if("mode", 2.0, 0.0)],
            ),
            (
                MoreSpace,
                &[add("mix", 0.08, 0.0, 0.6), add("feedback", 0.1, 0.0, 0.8)],
            ),
            (
                Dirtier,
                &[add("drive", 0.2, 0.0, 1.0), add("mod_depth", 0.1, 0.0, 0.5)],
            ),
            (
                Softer,
                &[
                    add("mix", -0.08, 0.05, 1.0),
                    mul("high_cut", 0.85, 2000.0, 20_000.0),
                ],
            ),
        ],
    ),
    (
        "synth.sem",
        &[
            (
                Brighter,
                &[filter_brighter!("cutoff"), add("env_amt", 0.08, -1.0, 0.85)],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 18000.0),
                    add("env_amt", -0.08, -1.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 18000.0),
                    add("v2_level", 0.15, 0.0, 0.9),
                ],
            ),
            (
                Punchier,
                &[
                    mul("e2_attack", 0.4, 0.001, 10.0),
                    mul("e1_decay", 0.75, 0.05, 10.0),
                    add("env_amt", 0.15, -1.0, 0.85),
                ],
            ),
            (MoreSpace, &[mul("e2_decay", 1.5, 0.1, 4.0)]),
            (
                Dirtier,
                &[add("resonance", 0.15, 0.0, 0.8), add("fm", 0.1, 0.0, 0.5)],
            ),
            (
                Softer,
                &[
                    mul("e2_attack", 3.0, 0.01, 1.0),
                    mul("cutoff", 0.8, 400.0, 18000.0),
                ],
            ),
        ],
    ),
    (
        "fx.shimmer",
        &[
            (Brighter, &[mul("damping", 1.4, 2000.0, 18_000.0)]),
            (Darker, &[mul("damping", 0.7, 1500.0, 18_000.0)]),
            (
                Warmer,
                &[
                    mul("damping", 0.8, 2000.0, 18_000.0),
                    mul("low_cut", 0.8, 40.0, 1000.0),
                ],
            ),
            (
                Punchier,
                &[
                    mul("predelay", 1.5, 15.0, 120.0),
                    add("mix", -0.05, 0.05, 1.0),
                ],
            ),
            (Wider, &[add("width", 0.2, 0.0, 1.0)]),
            (
                MoreSpace,
                &[
                    add("mix", 0.08, 0.0, 0.7),
                    mul("decay", 1.3, 1.0, 20.0),
                    add("size", 0.1, 0.0, 1.0),
                ],
            ),
            (
                Softer,
                &[add("mix", -0.08, 0.05, 1.0), add("shimmer", -0.1, 0.0, 1.0)],
            ),
        ],
    ),
    (
        "fx.drive",
        &[
            (Brighter, &[mul("tone", 1.4, 2000.0, 20_000.0)]),
            (Darker, &[mul("tone", 0.7, 1500.0, 20_000.0)]),
            (
                Warmer,
                &[
                    mul("tone", 0.8, 1500.0, 20_000.0),
                    add("bias", 0.1, 0.0, 0.5),
                ],
            ),
            (Punchier, &[mul("tighten", 1.6, 60.0, 400.0)]),
            (
                Dirtier,
                &[
                    add("drive", 6.0, 0.0, 48.0),
                    add("output", -2.0, -24.0, 12.0),
                ],
            ),
            (
                Softer,
                &[add("drive", -6.0, 0.0, 48.0), add("mix", -0.15, 0.2, 1.0)],
            ),
        ],
    ),
    (
        "fx.ensemble",
        &[
            (Brighter, &[mul("tone", 1.3, 3000.0, 16_000.0)]),
            (Warmer, &[add("mix", 0.1, 0.0, 1.0)]),
            (
                Wider,
                &[
                    add("spread", 0.2, 0.0, 1.0),
                    add("mix", 0.1, 0.0, 1.0),
                    add("slow_depth", 0.1, 0.0, 0.9),
                ],
            ),
            (
                MoreSpace,
                &[add("mix", 0.1, 0.0, 1.0), mul("delay", 1.2, 3.0, 15.0)],
            ),
            (
                Softer,
                &[
                    add("fast_depth", -0.1, 0.0, 1.0),
                    add("mix", -0.1, 0.2, 1.0),
                ],
            ),
        ],
    ),
    (
        "fx.flanger",
        &[
            (Brighter, &[mul("tone", 1.3, 3000.0, 20_000.0)]),
            (Warmer, &[mul("tone", 0.8, 2000.0, 20_000.0)]),
            (
                Wider,
                &[add("stereo", 0.2, 0.0, 0.5), add("mix", 0.1, 0.0, 0.7)],
            ),
            (MoreSpace, &[add("mix", 0.1, 0.0, 0.7)]),
            (Dirtier, &[mul("feedback", 1.25, -0.95, 0.95)]),
            (
                Softer,
                &[
                    add("depth", -0.15, 0.1, 1.0),
                    add("mix", -0.1, 0.1, 1.0),
                    mul("feedback", 0.7, -0.95, 0.95),
                ],
            ),
        ],
    ),
    (
        "fx.phaser",
        &[
            (Brighter, &[mul("centre", 1.4, 300.0, 4000.0)]),
            (Warmer, &[mul("centre", 0.8, 150.0, 4000.0)]),
            (
                Wider,
                &[add("stereo", 0.3, 0.0, 1.0), add("mix", 0.1, 0.0, 0.7)],
            ),
            (MoreSpace, &[add("mix", 0.1, 0.0, 0.7)]),
            (Dirtier, &[mul("feedback", 1.3, -0.95, 0.95)]),
            (
                Softer,
                &[
                    add("depth", -0.15, 0.1, 1.0),
                    mul("feedback", 0.7, -0.95, 0.95),
                ],
            ),
        ],
    ),
    (
        "fx.rotary",
        &[
            (
                Brighter,
                &[
                    mul("tone", 1.3, 2000.0, 16_000.0),
                    add("balance", 0.2, -1.0, 1.0),
                ],
            ),
            (
                Darker,
                &[
                    mul("tone", 0.75, 1500.0, 16_000.0),
                    add("balance", -0.2, -1.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[add("drive", 0.1, 0.0, 0.6), add("balance", -0.1, -1.0, 1.0)],
            ),
            // The stereo image is widest near 0.8 mic spread; past it the mics start to cancel.
            (Wider, &[add("spread", 0.2, 0.0, 0.8)]),
            (MoreSpace, &[set_if("speed", 0.0, 1.0)]),
            (Dirtier, &[add("drive", 0.2, 0.0, 1.0)]),
            (
                Softer,
                &[add("drive", -0.15, 0.0, 1.0), set_if("speed", 2.0, 1.0)],
            ),
        ],
    ),
    (
        "fx.compressor",
        &[
            (
                Punchier,
                &[
                    mul("attack", 2.0, 5.0, 40.0),
                    mul("ratio", 1.3, 2.0, 8.0),
                    add("threshold", -3.0, -40.0, 0.0),
                    mul("release", 0.8, 40.0, 2000.0),
                ],
            ),
            (
                Softer,
                &[
                    mul("attack", 0.4, 0.5, 100.0),
                    add("knee", 4.0, 0.0, 24.0),
                    mul("ratio", 0.8, 1.5, 20.0),
                ],
            ),
            (
                Warmer,
                &[set_if("mode", 0.0, 1.0), add("knee", 3.0, 0.0, 18.0)],
            ),
            (
                Dirtier,
                &[
                    set("mode", 1.0),
                    add("threshold", -4.0, -40.0, 0.0),
                    mul("ratio", 1.5, 2.0, 12.0),
                ],
            ),
        ],
    ),
    (
        "fx.ducker",
        &[
            (
                Punchier,
                &[
                    add("depth", -4.0, -40.0, 0.0),
                    mul("release", 0.8, 80.0, 2000.0),
                ],
            ),
            (
                Softer,
                &[add("depth", 4.0, -60.0, -3.0), add("curve", 0.1, 0.0, 1.0)],
            ),
        ],
    ),
    (
        "fx.opto",
        &[
            (Warmer, &[add("color", 0.15, 0.0, 1.0)]),
            (
                Dirtier,
                &[
                    add("color", 0.25, 0.0, 1.0),
                    add("peak_reduction", 10.0, 0.0, 100.0),
                ],
            ),
            (
                Softer,
                &[
                    add("peak_reduction", 8.0, 0.0, 80.0),
                    set_if("mode", 1.0, 0.0),
                ],
            ),
            (Punchier, &[add("peak_reduction", -8.0, 10.0, 100.0)]),
        ],
    ),
    (
        "fx.gate",
        &[
            (
                Punchier,
                &[
                    add("threshold", 4.0, -60.0, -10.0),
                    mul("release", 0.7, 20.0, 2000.0),
                    mul("hold", 0.7, 2.0, 500.0),
                ],
            ),
            (
                Softer,
                &[
                    mul("release", 1.6, 20.0, 800.0),
                    add("range", 12.0, -80.0, -10.0),
                    mul("attack", 2.0, 0.1, 10.0),
                ],
            ),
            (
                MoreSpace,
                &[
                    mul("release", 1.6, 20.0, 800.0),
                    add("range", 10.0, -80.0, -10.0),
                ],
            ),
        ],
    ),
    (
        "fx.eq",
        &[
            (Brighter, &[add("b4_gain", 2.0, -18.0, 9.0)]),
            (
                Warmer,
                &[
                    add("b1_gain", 1.5, -18.0, 6.0),
                    add("b2_gain", 1.0, -18.0, 4.0),
                    add("b4_gain", -1.0, -6.0, 18.0),
                ],
            ),
            (
                Punchier,
                &[
                    add("b1_gain", 1.5, -18.0, 6.0),
                    add("b2_gain", -1.5, -6.0, 18.0),
                    add("b3_gain", 1.0, -18.0, 6.0),
                ],
            ),
            (
                Softer,
                &[
                    add("b3_gain", -1.5, -6.0, 18.0),
                    add("b4_gain", -1.0, -6.0, 18.0),
                ],
            ),
        ],
    ),
    (
        "fx.dynamic_eq",
        &[
            (Brighter, &[add("b4_gain", 2.0, -18.0, 9.0)]),
            (
                Warmer,
                &[
                    add("b1_gain", 1.5, -18.0, 6.0),
                    add("b4_gain", -1.0, -6.0, 18.0),
                ],
            ),
            (
                Punchier,
                &[
                    add("b1_gain", 1.5, -18.0, 6.0),
                    add("b2_gain", -1.5, -6.0, 18.0),
                ],
            ),
            (Softer, &[add("b3_gain", -2.0, -8.0, 18.0)]),
        ],
    ),
    (
        "fx.vintage_eq",
        &[
            (
                Brighter,
                &[
                    add("high_boost", 1.5, 0.0, 8.0),
                    add("high_atten", -1.5, 0.0, 10.0),
                ],
            ),
            (
                Darker,
                &[
                    add("high_boost", -1.5, 0.0, 10.0),
                    add("high_atten", 1.5, 0.0, 8.0),
                ],
            ),
            (
                Warmer,
                &[add("low_boost", 1.5, 0.0, 7.0), add("drive", 0.1, 0.0, 0.6)],
            ),
            (
                Punchier,
                &[
                    add("low_boost", 1.5, 0.0, 7.0),
                    add("low_atten", 1.0, 0.0, 6.0),
                ],
            ),
            (Dirtier, &[add("drive", 0.25, 0.0, 1.0)]),
            (
                Softer,
                &[
                    add("high_atten", 1.0, 0.0, 6.0),
                    add("drive", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "fx.lofi",
        &[
            (Brighter, &[mul("high_cut", 1.4, 2000.0, 20_000.0)]),
            (Darker, &[mul("high_cut", 0.7, 2000.0, 20_000.0)]),
            (
                Warmer,
                &[
                    mul("high_cut", 0.85, 2000.0, 20_000.0),
                    add("drive", 0.1, 0.0, 0.6),
                    mul("low_cut", 0.8, 20.0, 1000.0),
                ],
            ),
            (
                Dirtier,
                &[
                    add("crackle", 0.15, 0.0, 1.0),
                    add("drive", 0.15, 0.0, 1.0),
                    add("age", 0.15, 0.0, 1.0),
                    add("hiss", 6.0, -90.0, -30.0),
                ],
            ),
            (
                Softer,
                &[
                    add("crackle", -0.1, 0.0, 1.0),
                    add("drive", -0.1, 0.0, 1.0),
                    add("hiss", -6.0, -90.0, -20.0),
                ],
            ),
        ],
    ),
    (
        "fx.clipper",
        &[
            (Punchier, &[add("input", 2.0, 0.0, 12.0)]),
            (
                Dirtier,
                &[
                    add("input", 3.0, 0.0, 18.0),
                    add("softness", -0.15, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[add("softness", 0.1, 0.0, 1.0), set_if("shape", 0.0, 4.0)],
            ),
            (
                Softer,
                &[
                    add("input", -3.0, 0.0, 24.0),
                    add("softness", 0.15, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "fx.limiter",
        &[
            (
                Punchier,
                &[
                    add("input", 2.0, 0.0, 12.0),
                    mul("release", 0.8, 20.0, 1000.0),
                ],
            ),
            (Dirtier, &[add("input", 4.0, 0.0, 18.0)]),
            (
                Softer,
                &[
                    add("input", -2.0, 0.0, 24.0),
                    mul("release", 1.3, 20.0, 600.0),
                ],
            ),
        ],
    ),
    (
        "fx.utility",
        &[
            (Wider, &[add("width", 0.25, 0.0, 1.6), set("mono", 0.0)]),
            (Softer, &[add("gain", -2.0, -24.0, 24.0)]),
            (Punchier, &[add("gain", 1.0, -60.0, 6.0)]),
        ],
    ),
    (
        "fx.vibrato",
        &[
            (Wider, &[add("stereo", 0.2, 0.0, 1.0)]),
            (Dirtier, &[mul("depth", 1.3, 10.0, 60.0)]),
            (Softer, &[mul("depth", 0.7, 0.0, 100.0)]),
        ],
    ),
    (
        "fx.filter",
        &[
            (
                Brighter,
                &[mul("cutoff", 1.6, 200.0, 18_000.0).when("mode", 0.0)],
            ),
            (
                Darker,
                &[mul("cutoff", 0.62, 150.0, 20_000.0).when("mode", 0.0)],
            ),
            (
                Warmer,
                &[
                    add("drive", 3.0, 0.0, 12.0),
                    mul("cutoff", 0.85, 300.0, 20_000.0).when("mode", 0.0),
                ],
            ),
            (Punchier, &[add("env_amount", 0.5, -4.0, 4.0)]),
            (
                Dirtier,
                &[
                    add("drive", 6.0, 0.0, 24.0),
                    add("resonance", 0.1, 0.0, 0.85),
                ],
            ),
            (
                Softer,
                &[
                    add("resonance", -0.1, 0.0, 1.0),
                    add("drive", -3.0, 0.0, 24.0),
                ],
            ),
        ],
    ),
    (
        "fx.ladder",
        &[
            (
                Brighter,
                &[mul("cutoff", 1.6, 200.0, 18_000.0).when("mode", 0.0)],
            ),
            (
                Darker,
                &[mul("cutoff", 0.62, 150.0, 20_000.0).when("mode", 0.0)],
            ),
            (
                Warmer,
                &[
                    add("drive", 3.0, 0.0, 12.0),
                    add("bass", 0.2, 0.0, 1.0),
                    mul("cutoff", 0.85, 300.0, 20_000.0).when("mode", 0.0),
                ],
            ),
            (Punchier, &[add("env_amount", 0.5, -4.0, 4.0)]),
            (
                Dirtier,
                &[
                    add("drive", 6.0, 0.0, 30.0),
                    add("resonance", 0.1, 0.0, 0.9),
                ],
            ),
            (
                Softer,
                &[
                    add("resonance", -0.1, 0.0, 1.0),
                    add("drive", -3.0, 0.0, 36.0),
                ],
            ),
        ],
    ),
    (
        "fx.transient",
        &[
            (
                Punchier,
                &[
                    add("attack", 0.3, -1.0, 1.0),
                    add("sustain", -0.1, -1.0, 1.0),
                ],
            ),
            (Softer, &[add("attack", -0.3, -1.0, 1.0)]),
            (MoreSpace, &[add("sustain", 0.25, -1.0, 1.0)]),
        ],
    ),
    (
        "fx.tremolo",
        &[
            (
                Wider,
                &[set_if("mode", 0.0, 1.0), add("stereo", 0.2, 0.0, 1.0)],
            ),
            (
                Softer,
                &[add("depth", -0.15, 0.1, 1.0), add("smooth", 0.15, 0.0, 1.0)],
            ),
            (
                Punchier,
                &[add("smooth", -0.15, 0.0, 1.0), add("depth", 0.1, 0.0, 1.0)],
            ),
        ],
    ),
    (
        "fx.deesser",
        &[
            (Brighter, &[add("range", -3.0, 0.0, 24.0)]),
            (
                Softer,
                &[
                    add("range", 3.0, 0.0, 18.0),
                    add("threshold", -4.0, -50.0, 0.0),
                ],
            ),
        ],
    ),
    (
        "fx.tape",
        &[
            (
                Brighter,
                &[add("hf_loss", -0.15, 0.0, 1.0), set_if("speed", 0.0, 1.0)],
            ),
            (Darker, &[add("hf_loss", 0.15, 0.0, 0.9)]),
            (
                Warmer,
                &[
                    add("bump", 0.15, 0.0, 1.0),
                    add("saturation", 0.1, 0.0, 1.0),
                    add("hf_loss", 0.1, 0.0, 0.8),
                ],
            ),
            (
                Punchier,
                &[add("bump", 0.1, 0.0, 1.0), add("hf_loss", -0.1, 0.0, 1.0)],
            ),
            (
                Dirtier,
                &[
                    add("drive", 4.0, 0.0, 20.0),
                    add("saturation", 0.15, 0.0, 1.0),
                    add("flutter", 0.05, 0.0, 0.4),
                ],
            ),
            (
                Softer,
                &[
                    add("drive", -3.0, 0.0, 24.0),
                    add("saturation", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "fx.exciter",
        &[
            (Brighter, &[add("amount", 0.12, 0.0, 0.8)]),
            (Warmer, &[add("bass_amount", 0.15, 0.0, 0.7)]),
            (
                Punchier,
                &[
                    add("bass_amount", 0.1, 0.0, 0.7),
                    add("amount", 0.05, 0.0, 0.8),
                ],
            ),
            (Dirtier, &[add("drive", 6.0, 0.0, 30.0)]),
            (
                Softer,
                &[add("amount", -0.1, 0.0, 1.0), add("drive", -3.0, 0.0, 36.0)],
            ),
        ],
    ),
    (
        "fx.amp",
        &[
            (
                Brighter,
                &[
                    add("treble", 1.0, 0.0, 10.0),
                    add("presence", 1.0, 0.0, 10.0),
                ],
            ),
            (
                Warmer,
                &[
                    add("bass", 1.0, 0.0, 9.0),
                    add("treble", -0.5, 1.0, 10.0),
                    add("sag", 0.1, 0.0, 0.8),
                ],
            ),
            (
                Punchier,
                &[add("mid", 1.0, 0.0, 10.0), add("sag", -0.1, 0.0, 1.0)],
            ),
            (MoreSpace, &[add("mic", 0.2, 0.0, 1.0)]),
            (
                Dirtier,
                &[add("gain", 1.5, 0.0, 10.0), set_if("model", 0.0, 1.0)],
            ),
            (
                Softer,
                &[
                    add("gain", -1.5, 0.0, 10.0),
                    add("presence", -1.0, 0.0, 10.0),
                ],
            ),
        ],
    ),
    (
        "fx.multiband",
        &[
            (Brighter, &[add("hi_gain", 1.5, -12.0, 6.0)]),
            (
                Warmer,
                &[
                    add("lo_gain", 1.5, -12.0, 6.0),
                    add("hi_gain", -0.5, -6.0, 12.0),
                ],
            ),
            (
                Punchier,
                &[
                    mul("lo_ratio", 1.3, 1.5, 6.0),
                    add("hi_gain", 1.0, -12.0, 6.0),
                ],
            ),
            (
                Softer,
                &[
                    add("hi_gain", -1.5, -6.0, 12.0),
                    mul("mid_ratio", 1.2, 1.5, 4.0),
                ],
            ),
        ],
    ),
    (
        "fx.ms_eq",
        &[
            (
                Brighter,
                &[
                    add("m_hs_gain", 1.5, -12.0, 6.0),
                    add("s_hs_gain", 1.0, -12.0, 6.0),
                ],
            ),
            (
                Warmer,
                &[
                    add("m_ls_gain", 1.5, -12.0, 5.0),
                    add("m_hs_gain", -0.5, -6.0, 12.0),
                ],
            ),
            (
                Punchier,
                &[
                    add("m_ls_gain", 1.0, -12.0, 5.0),
                    add("m_b1_gain", -1.0, -5.0, 12.0),
                ],
            ),
            (
                Wider,
                &[
                    add("s_hs_gain", 1.5, -12.0, 6.0),
                    add("s_b2_gain", 1.0, -12.0, 5.0),
                    mul("mono_bass", 1.3, 80.0, 200.0),
                ],
            ),
            (
                Softer,
                &[
                    add("m_b2_gain", -1.5, -6.0, 12.0),
                    add("s_hs_gain", -1.0, -6.0, 12.0),
                ],
            ),
        ],
    ),
    (
        "fx.master_limiter",
        &[
            (
                Punchier,
                &[
                    add("input", 1.5, 0.0, 9.0),
                    mul("release", 0.8, 30.0, 1000.0),
                ],
            ),
            (
                Dirtier,
                &[
                    add("input", 3.0, 0.0, 15.0),
                    mul("release", 0.7, 10.0, 1000.0),
                ],
            ),
            (
                Softer,
                &[
                    add("input", -1.5, 0.0, 24.0),
                    mul("release", 1.3, 10.0, 400.0),
                ],
            ),
        ],
    ),
    (
        "fx.tape_echo",
        &[
            (Brighter, &[add("treble", 2.0, -12.0, 6.0)]),
            (
                Warmer,
                &[
                    add("bass", 1.5, -12.0, 6.0),
                    add("treble", -1.0, -6.0, 12.0),
                    add("saturation", 0.1, 0.0, 0.7),
                ],
            ),
            (Wider, &[add("width", 0.2, 0.0, 1.0)]),
            (
                MoreSpace,
                &[add("mix", 0.08, 0.0, 0.6), add("intensity", 0.1, 0.0, 0.8)],
            ),
            (
                Dirtier,
                &[
                    add("saturation", 0.2, 0.0, 1.0),
                    add("wow", 0.1, 0.0, 0.7),
                    add("hiss", 0.1, 0.0, 0.5),
                ],
            ),
            (
                Softer,
                &[
                    add("mix", -0.08, 0.05, 1.0),
                    add("saturation", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "fx.ringmod",
        &[
            (Wider, &[add("stereo", 0.2, 0.0, 1.0)]),
            (
                Dirtier,
                &[add("drive", 0.2, 0.0, 1.0), add("mix", 0.1, 0.0, 1.0)],
            ),
            (
                Softer,
                &[add("mix", -0.15, 0.1, 1.0), add("bias", 0.15, 0.0, 0.8)],
            ),
        ],
    ),
    (
        "fx.vocoder",
        &[
            (
                Brighter,
                &[
                    mul("high", 1.3, 3000.0, 16_000.0),
                    add("unvoiced", 0.1, 0.0, 0.8),
                ],
            ),
            (
                Darker,
                &[
                    mul("high", 0.75, 2000.0, 16_000.0),
                    add("unvoiced", -0.1, 0.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    add("formant", -1.0, -6.0, 12.0),
                    mul("low", 0.85, 50.0, 1000.0),
                ],
            ),
            (
                Punchier,
                &[
                    mul("attack", 0.6, 0.5, 100.0),
                    mul("release", 0.75, 15.0, 1000.0),
                ],
            ),
            (Wider, &[add("spread", 0.2, 0.0, 1.0)]),
            (MoreSpace, &[mul("release", 1.4, 5.0, 400.0)]),
            (
                Softer,
                &[
                    mul("attack", 1.6, 0.5, 30.0),
                    add("unvoiced", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "synth.vector",
        &[
            (
                Brighter,
                &[
                    filter_brighter!("cutoff"),
                    add("env_filter", 0.1, -1.0, 0.8),
                ],
            ),
            (
                Darker,
                &[
                    mul("cutoff", 0.62, 150.0, 20_000.0),
                    add("env_filter", -0.1, -1.0, 1.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                    add("resonance", -0.05, 0.05, 1.0),
                ],
            ),
            (
                Punchier,
                &[
                    mul("attack", 0.4, 0.001, 10.0),
                    mul("f_decay", 0.75, 0.05, 10.0),
                    add("env_filter", 0.15, -1.0, 0.9),
                ],
            ),
            (
                Wider,
                &[
                    add("spread", 0.2, 0.0, 1.0),
                    mul("b_fine", 1.4, -20.0, 20.0),
                    mul("d_fine", 1.4, -20.0, 20.0),
                ],
            ),
            (MoreSpace, &[mul("release", 1.5, 0.1, 5.0)]),
            (Dirtier, &[add("resonance", 0.15, 0.0, 0.85)]),
            (
                Softer,
                &[
                    mul("attack", 3.0, 0.01, 1.0),
                    mul("cutoff", 0.8, 400.0, 20_000.0),
                    add("env_filter", -0.1, -1.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "synth.amiga",
        &[
            (
                Brighter,
                &[
                    set("led_filter", 0.0),
                    set("a500_filter", 0.0),
                    set_if("rate", 3.0, 2.0),
                ],
            ),
            (Darker, &[set("a500_filter", 1.0), set("led_filter", 1.0)]),
            (Warmer, &[set("a500_filter", 1.0)]),
            (Punchier, &[add("velocity", 0.15, 0.0, 1.0)]),
            (Wider, &[add("separation", 0.2, 0.0, 1.0)]),
            (MoreSpace, &[mul("release", 1.6, 0.05, 2.0)]),
            (
                Dirtier,
                &[set_if("rate", 2.0, 3.0), set("a500_filter", 0.0)],
            ),
            (
                Softer,
                &[mul("release", 2.0, 0.05, 1.5), set("a500_filter", 1.0)],
            ),
        ],
    ),
    (
        "synth.drumkit",
        &[
            (
                Brighter,
                &[
                    add("closed_hat_tune", 3.0, -12.0, 12.0),
                    add("open_hat_tune", 3.0, -12.0, 12.0),
                    add("ride_tune", 1.0, -12.0, 12.0),
                    add("snare_tune", 1.0, -12.0, 12.0),
                    add("closed_hat_level", 1.0, -48.0, 3.0),
                    mul("rate", 1.3, 8000.0, 32_000.0),
                ],
            ),
            (
                Darker,
                &[
                    mul("rate", 0.75, 8000.0, 32_000.0),
                    add("closed_hat_tune", -2.0, -12.0, 12.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("kick_decay", 1.15, 0.5, 2.0),
                    add("kick_tune", -1.0, -6.0, 12.0),
                    add("drive", 0.1, 0.0, 0.5),
                ],
            ),
            (
                Punchier,
                &[
                    add("accent", 0.15, 0.0, 1.0),
                    mul("kick_decay", 0.85, 0.4, 2.0),
                    mul("snare_decay", 0.85, 0.4, 2.0),
                ],
            ),
            (
                MoreSpace,
                &[
                    mul("crash_decay", 1.25, 0.1, 2.0),
                    mul("ride_decay", 1.25, 0.1, 2.0),
                    mul("open_hat_decay", 1.25, 0.1, 2.0),
                    mul("snare_decay", 1.15, 0.1, 2.0),
                ],
            ),
            (
                Dirtier,
                &[add("drive", 0.25, 0.0, 1.0), steps("bits", -2.0, 4.0, 16.0)],
            ),
            (
                Softer,
                &[
                    add("accent", -0.15, 0.0, 1.0),
                    add("drive", -0.15, 0.0, 1.0),
                    steps("bits", 2.0, 4.0, 16.0),
                ],
            ),
        ],
    ),
    (
        "fx.beat_repeat",
        &[
            (
                Brighter,
                &[mul("freq", 1.4, 200.0, 18_000.0).when("filter", 1.0)],
            ),
            (
                Darker,
                &[set("filter", 1.0), mul("freq", 0.7, 200.0, 18_000.0)],
            ),
            (Punchier, &[add("volume", 2.0, -36.0, 3.0)]),
            (MoreSpace, &[add("decay", -0.15, 0.0, 1.0)]),
            (
                Softer,
                &[
                    add("volume", -3.0, -24.0, 6.0),
                    add("decay", 0.15, 0.0, 1.0),
                ],
            ),
            (Dirtier, &[add("pitch_decay", 2.0, 0.0, 12.0)]),
        ],
    ),
    (
        "fx.pitch",
        &[
            (Wider, &[mul("spread", 1.5, 5.0, 30.0)]),
            (MoreSpace, &[add("feedback", 0.1, 0.0, 0.6)]),
            (
                Dirtier,
                &[
                    mul("window", 0.7, 15.0, 200.0),
                    add("feedback", 0.1, 0.0, 0.7),
                ],
            ),
            (
                Softer,
                &[mul("window", 1.3, 10.0, 150.0), add("mix", -0.1, 0.2, 1.0)],
            ),
        ],
    ),
    (
        "fx.widener",
        &[
            (Wider, &[add("width", 0.2, 0.0, 1.9)]),
            (
                MoreSpace,
                &[add("haas", 0.1, 0.0, 1.0), mul("delay", 1.2, 5.0, 30.0)],
            ),
            (Punchier, &[mul("bass_mono", 1.3, 80.0, 250.0)]),
            (Warmer, &[mul("side_hp", 1.3, 100.0, 600.0)]),
            (Softer, &[add("width", -0.15, 1.0, 2.0)]),
        ],
    ),
    (
        "synth.additive",
        &[
            (
                Brighter,
                &[
                    add("brightness", 0.2, -1.0, 0.9),
                    add("hi_decay", -0.1, 0.0, 1.0),
                ],
            ),
            (
                Darker,
                &[
                    add("brightness", -0.2, -0.9, 1.0),
                    add("hi_decay", 0.1, 0.0, 0.9),
                ],
            ),
            (
                Warmer,
                &[
                    add("brightness", -0.1, -0.8, 1.0),
                    add("odd_even", -0.15, -0.7, 1.0),
                ],
            ),
            (
                Punchier,
                &[
                    mul("attack", 0.4, 0.001, 10.0),
                    add("atk_amount", 0.15, 0.0, 0.9),
                    add("velocity", 0.1, 0.0, 1.0),
                ],
            ),
            (Wider, &[add("spread", 0.2, 0.0, 1.0)]),
            (MoreSpace, &[mul("release", 1.5, 0.1, 5.0)]),
            (
                Dirtier,
                &[
                    add("stretch", 0.15, 0.0, 0.7),
                    add("odd_even", 0.2, -1.0, 0.8),
                ],
            ),
            (
                Softer,
                &[
                    mul("attack", 3.0, 0.01, 1.0),
                    add("brightness", -0.1, -0.8, 1.0),
                    add("atk_amount", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "fx.gated_verb",
        &[
            (Brighter, &[mul("tone", 1.3, 2000.0, 16_000.0)]),
            (Darker, &[mul("tone", 0.75, 1500.0, 16_000.0)]),
            (Warmer, &[mul("tone", 0.85, 2000.0, 16_000.0)]),
            (
                Punchier,
                &[
                    add("threshold", 4.0, -50.0, -10.0),
                    mul("release", 0.7, 5.0, 500.0),
                ],
            ),
            (Wider, &[add("width", 0.2, 0.0, 1.0)]),
            (
                MoreSpace,
                &[
                    add("mix", 0.08, 0.0, 0.6),
                    mul("hold", 1.3, 50.0, 800.0),
                    add("size", 0.1, 0.0, 1.0),
                ],
            ),
            (
                Softer,
                &[
                    mul("release", 1.6, 5.0, 300.0),
                    add("mix", -0.05, 0.05, 1.0),
                ],
            ),
        ],
    ),
    (
        "fx.console",
        &[
            (
                Warmer,
                &[add("iron", 0.15, 0.0, 1.0), add("even", 0.1, 0.0, 0.8)],
            ),
            (
                Dirtier,
                &[add("drive", 6.0, 0.0, 24.0), add("even", 0.15, 0.0, 1.0)],
            ),
            (
                Punchier,
                &[add("drive", 2.0, 0.0, 15.0), add("iron", -0.1, 0.2, 1.0)],
            ),
            (
                Softer,
                &[add("drive", -4.0, 0.0, 24.0), add("even", -0.1, 0.0, 1.0)],
            ),
        ],
    ),
    (
        "fx.dimension",
        &[
            (Brighter, &[mul("tone", 1.25, 4000.0, 16_000.0)]),
            (Darker, &[mul("tone", 0.8, 3000.0, 16_000.0)]),
            (
                Warmer,
                &[
                    mul("low_cut", 0.75, 20.0, 500.0),
                    mul("tone", 0.9, 3000.0, 16_000.0),
                ],
            ),
            (
                Wider,
                &[add("mix", 0.12, 0.0, 0.9), steps("mode", 1.0, 0.0, 3.0)],
            ),
            (MoreSpace, &[add("mix", 0.1, 0.0, 0.9)]),
            (Softer, &[add("mix", -0.1, 0.1, 1.0)]),
        ],
    ),
    (
        "fx.ce1",
        &[
            (Warmer, &[add("level", 0.1, 0.0, 0.8)]),
            (MoreSpace, &[add("intensity", 0.1, 0.0, 0.9)]),
            (Dirtier, &[add("level", 0.2, 0.0, 1.0)]),
            (
                Softer,
                &[
                    add("intensity", -0.1, 0.05, 1.0),
                    add("level", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "fx.doubler",
        &[
            (Brighter, &[mul("tone", 1.3, 3000.0, 20_000.0)]),
            (Darker, &[mul("tone", 0.75, 2000.0, 20_000.0)]),
            (
                Warmer,
                &[
                    mul("tone", 0.85, 2500.0, 20_000.0),
                    add("drift", 0.1, 0.0, 0.8),
                ],
            ),
            (
                Wider,
                &[add("spread", 0.15, 0.0, 1.0), mul("offset", 1.3, 1.0, 20.0)],
            ),
            (MoreSpace, &[mul("delay", 1.3, 10.0, 60.0)]),
            (
                Dirtier,
                &[add("drift", 0.2, 0.0, 1.0), add("detune", 4.0, 0.0, 25.0)],
            ),
            (Softer, &[add("level", -0.1, 0.2, 1.0)]),
        ],
    ),
    (
        "fx.wah",
        &[
            (Brighter, &[add("pedal", 0.15, 0.0, 1.0)]),
            (Darker, &[add("pedal", -0.15, 0.0, 1.0)]),
            (Warmer, &[add("pedal", -0.1, 0.0, 1.0)]),
            (
                Punchier,
                &[mul("attack", 0.6, 1.0, 50.0), add("sens", 0.1, 0.0, 1.0)],
            ),
            (Dirtier, &[add("output", 2.0, -12.0, 6.0)]),
            (
                Softer,
                &[
                    add("mix", -0.15, 0.3, 1.0),
                    mul("release", 1.3, 20.0, 800.0),
                ],
            ),
        ],
    ),
    (
        "fx.expander",
        &[
            (
                Punchier,
                &[
                    add("threshold", 3.0, -60.0, -10.0),
                    mul("ratio", 1.3, 1.5, 6.0),
                    mul("release", 0.75, 20.0, 2000.0),
                ],
            ),
            (
                Softer,
                &[add("range", -8.0, 6.0, 60.0), add("knee", 4.0, 0.0, 24.0)],
            ),
            (
                MoreSpace,
                &[
                    mul("release", 1.5, 20.0, 800.0),
                    add("range", -6.0, 6.0, 60.0),
                ],
            ),
        ],
    ),
    (
        "fx.freeze",
        &[
            (Wider, &[add("spread", 0.2, 0.0, 1.0)]),
            (
                MoreSpace,
                &[add("mix", 0.1, 0.0, 0.8), mul("size", 1.3, 40.0, 500.0)],
            ),
            (
                Dirtier,
                &[
                    mul("spray", 1.5, 20.0, 600.0),
                    add("density", -0.1, 0.1, 1.0),
                ],
            ),
            (
                Softer,
                &[
                    add("density", 0.15, 0.0, 1.0),
                    mul("size", 1.3, 40.0, 500.0),
                ],
            ),
        ],
    ),
    (
        "fx.freqshift",
        &[
            (Brighter, &[mul("tone", 1.3, 3000.0, 20_000.0)]),
            (Darker, &[mul("tone", 0.7, 2000.0, 20_000.0)]),
            (Wider, &[add("spread", 0.2, 0.0, 1.0)]),
            (MoreSpace, &[add("feedback", 0.1, -0.95, 0.7)]),
            (
                Dirtier,
                &[mul("feedback", 1.3, -0.9, 0.9), add("mix", 0.1, 0.0, 1.0)],
            ),
            (
                Softer,
                &[
                    add("mix", -0.15, 0.1, 1.0),
                    mul("feedback", 0.7, -0.95, 0.95),
                ],
            ),
        ],
    ),
    (
        "fx.comb_filter",
        &[
            (
                Brighter,
                &[
                    mul("freq", 1.4, 60.0, 5000.0),
                    add("damping", -0.1, 0.0, 1.0),
                ],
            ),
            (
                Darker,
                &[
                    mul("freq", 0.7, 30.0, 5000.0),
                    add("damping", 0.1, 0.0, 1.0),
                ],
            ),
            (Warmer, &[add("damping", 0.15, 0.0, 0.9)]),
            (Wider, &[mul("spread", 1.5, 5.0, 60.0)]),
            (MoreSpace, &[add("feedback", 0.06, 0.0, 0.95)]),
            (
                Dirtier,
                &[
                    add("feedback", 0.08, 0.0, 0.97),
                    add("damping", -0.1, 0.0, 1.0),
                ],
            ),
            (
                Softer,
                &[
                    add("feedback", -0.1, 0.1, 0.98),
                    add("damping", 0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "fx.filter_seq",
        &[
            (Brighter, &[mul("cutoff", 1.5, 300.0, 16_000.0)]),
            (Darker, &[mul("cutoff", 0.66, 150.0, 20_000.0)]),
            (
                Warmer,
                &[
                    mul("cutoff", 0.85, 300.0, 20_000.0),
                    add("resonance", -0.05, 0.05, 1.0),
                ],
            ),
            (
                Punchier,
                &[
                    mul("glide", 0.6, 0.5, 500.0),
                    add("resonance", 0.05, 0.0, 0.8),
                ],
            ),
            (Dirtier, &[add("resonance", 0.15, 0.0, 0.85)]),
            (
                Softer,
                &[
                    mul("glide", 2.0, 1.0, 200.0),
                    add("resonance", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "fx.formant",
        &[
            (Warmer, &[add("resonance", 0.1, 0.0, 0.9)]),
            (Punchier, &[add("env_amount", 0.2, -1.0, 0.9)]),
            (
                Dirtier,
                &[
                    add("drive", 0.2, 0.0, 1.0),
                    add("resonance", 0.1, 0.0, 0.95),
                ],
            ),
            (
                Softer,
                &[
                    add("resonance", -0.15, 0.1, 1.0),
                    add("mix", -0.1, 0.2, 1.0),
                ],
            ),
        ],
    ),
    (
        "fx.imager",
        &[
            (
                Wider,
                &[
                    add("mid_width", 0.15, 0.0, 1.6),
                    add("high_width", 0.2, 0.0, 1.8),
                ],
            ),
            (MoreSpace, &[add("high_width", 0.1, 0.0, 1.7)]),
            (Punchier, &[add("low_width", -0.2, 0.2, 2.0)]),
            (
                Warmer,
                &[
                    add("low_width", -0.1, 0.4, 2.0),
                    add("high_width", -0.05, 0.8, 2.0),
                ],
            ),
            (Softer, &[add("high_width", -0.15, 0.8, 2.0)]),
        ],
    ),
    (
        "fx.dual_filter",
        &[
            (
                Brighter,
                &[mul("a_cutoff", 1.5, 300.0, 18_000.0).when("a_mode", 0.0)],
            ),
            (
                Darker,
                &[mul("a_cutoff", 0.66, 150.0, 20_000.0).when("a_mode", 0.0)],
            ),
            (
                Warmer,
                &[
                    mul("a_cutoff", 0.85, 300.0, 20_000.0).when("a_mode", 0.0),
                    mul("b_cutoff", 0.8, 20.0, 2000.0).when("b_mode", 1.0),
                ],
            ),
            (Punchier, &[add("env_a", 0.5, -4.0, 4.0)]),
            (
                Dirtier,
                &[
                    add("a_resonance", 0.1, 0.0, 0.85),
                    add("b_resonance", 0.1, 0.0, 0.85),
                ],
            ),
            (
                Softer,
                &[
                    add("a_resonance", -0.1, 0.0, 1.0),
                    add("b_resonance", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "fx.hall",
        &[
            (Brighter, &[mul("damping", 1.4, 2000.0, 18_000.0)]),
            (Darker, &[mul("damping", 0.7, 1500.0, 20_000.0)]),
            (
                Warmer,
                &[
                    add("bass_mult", 0.15, 0.5, 2.0),
                    mul("damping", 0.85, 2000.0, 20_000.0),
                ],
            ),
            (
                Punchier,
                &[
                    mul("predelay", 1.5, 15.0, 120.0),
                    add("mix", -0.04, 0.05, 1.0),
                ],
            ),
            (Wider, &[add("width", 0.2, 0.0, 1.0)]),
            (
                MoreSpace,
                &[
                    add("mix", 0.08, 0.0, 0.6),
                    mul("decay", 1.3, 0.5, 8.0),
                    add("size", 0.1, 0.0, 1.0),
                ],
            ),
            (Dirtier, &[add("vintage", 0.25, 0.0, 1.0)]),
            (
                Softer,
                &[
                    add("diffusion", 0.1, 0.0, 1.0),
                    add("early", -0.1, 0.0, 1.0),
                ],
            ),
        ],
    ),
    (
        "fx.ms20",
        &[
            (Brighter, &[mul("lp_cutoff", 1.6, 200.0, 18_000.0)]),
            (Darker, &[mul("lp_cutoff", 0.62, 150.0, 20_000.0)]),
            (
                Warmer,
                &[
                    mul("lp_cutoff", 0.85, 300.0, 20_000.0),
                    set_if("model", 0.0, 1.0),
                ],
            ),
            (Punchier, &[add("env_amount", 0.5, -4.0, 4.0)]),
            (
                Dirtier,
                &[
                    add("drive", 6.0, 0.0, 24.0),
                    add("lp_peak", 0.1, 0.0, 0.9),
                    set_if("model", 1.0, 0.0),
                ],
            ),
            (
                Softer,
                &[
                    add("lp_peak", -0.1, 0.0, 1.0),
                    add("drive", -3.0, 0.0, 24.0),
                ],
            ),
        ],
    ),
    (
        "fx.plate",
        &[
            (
                Brighter,
                &[
                    mul("damping", 1.4, 2000.0, 18_000.0),
                    mul("bandwidth", 1.3, 2000.0, 20_000.0),
                ],
            ),
            (
                Warmer,
                &[
                    mul("damping", 0.85, 2000.0, 18_000.0),
                    mul("low_cut", 0.8, 20.0, 1000.0),
                ],
            ),
            (
                Punchier,
                &[
                    mul("predelay", 1.5, 15.0, 120.0),
                    add("mix", -0.04, 0.05, 1.0),
                ],
            ),
            (Wider, &[add("width", 0.2, 0.0, 1.0)]),
            (
                MoreSpace,
                &[
                    add("mix", 0.08, 0.0, 0.6),
                    mul("decay", 1.3, 0.5, 6.0),
                    add("size", 0.1, 0.0, 1.0),
                ],
            ),
            (Dirtier, &[add("modulation", 0.2, 0.0, 1.0)]),
            (
                Softer,
                &[
                    add("diffusion", 0.1, 0.0, 1.0),
                    mul("damping", 0.85, 2000.0, 18_000.0),
                ],
            ),
        ],
    ),
    (
        "fx.spring",
        &[
            (Brighter, &[mul("tone", 1.3, 2000.0, 8000.0)]),
            (
                Warmer,
                &[
                    mul("tone", 0.85, 1500.0, 8000.0),
                    mul("low_cut", 0.8, 50.0, 800.0),
                ],
            ),
            (
                Punchier,
                &[add("drip", 0.15, 0.0, 1.0), add("mix", -0.04, 0.05, 1.0)],
            ),
            (Wider, &[add("width", 0.2, 0.0, 1.0)]),
            (
                MoreSpace,
                &[add("mix", 0.08, 0.0, 0.6), mul("decay", 1.3, 0.5, 6.0)],
            ),
            (
                Dirtier,
                &[add("drip", 0.2, 0.0, 1.0), add("dwell", 0.15, 0.0, 1.0)],
            ),
            (
                Softer,
                &[
                    add("drip", -0.2, 0.0, 1.0),
                    mul("tone", 0.85, 1500.0, 8000.0),
                ],
            ),
        ],
    ),
    (
        "fx.channel_strip",
        &[
            (Brighter, &[add("hf_gain", 2.0, -15.0, 9.0)]),
            (
                Warmer,
                &[
                    add("lf_gain", 1.5, -15.0, 6.0),
                    add("drive", 2.0, 0.0, 12.0),
                    add("hf_gain", -0.5, -6.0, 15.0),
                ],
            ),
            (
                Punchier,
                &[
                    add("comp_threshold", -8.0, -30.0, 10.0),
                    add("lf_gain", 1.0, -15.0, 6.0),
                    add("lmf_gain", -1.0, -6.0, 18.0),
                ],
            ),
            (Dirtier, &[add("drive", 4.0, 0.0, 18.0)]),
            (
                Softer,
                &[
                    add("hmf_gain", -1.5, -6.0, 18.0),
                    add("hf_gain", -1.0, -6.0, 15.0),
                ],
            ),
        ],
    ),
    (
        "fx.glue",
        &[
            (
                Punchier,
                &[
                    add("threshold", -3.0, -30.0, 0.0),
                    steps("attack", 1.0, 0.0, 5.0),
                ],
            ),
            (
                Softer,
                &[
                    add("threshold", -2.0, -30.0, 0.0),
                    steps("attack", -1.0, 1.0, 5.0),
                ],
            ),
            (Warmer, &[add("drive", 0.1, 0.0, 0.6)]),
            (Dirtier, &[add("drive", 0.2, 0.0, 1.0)]),
        ],
    ),
];

const FM: &[&str] = &["synth.fm4", "synth.dx"];

/// Devices whose moves are computed from their state (FM algorithms, pads, enabled bands).
const COMPUTED: &[&str] = &[
    "synth.fm4",
    "synth.dx",
    "synth.drumsampler",
    "synth.drummachine",
    "fx.pro_eq",
];

/// Whether `kind` has a table (and so never uses the generic mapping).
pub fn has_table(kind: &str) -> bool {
    COMPUTED.contains(&kind) || TABLES.iter().any(|(k, _)| *k == kind)
}

/// Every kind with a table, for tests and docs.
pub fn kinds() -> impl Iterator<Item = &'static str> {
    TABLES
        .iter()
        .map(|(k, _)| *k)
        .chain(COMPUTED.iter().copied())
}

/// The table's moves for `adjective`, or `None` when the device lists none for it.
pub fn moves(
    info: &'static DeviceInfo,
    values: &dyn Fn(&str) -> f32,
    adjective: Adjective,
) -> Option<Vec<Move>> {
    match info.kind {
        "synth.drumsampler" => return crate::computed::drumsampler(info, values, adjective),
        "synth.drummachine" => return crate::computed::drummachine(info, values, adjective),
        "fx.pro_eq" => return crate::computed::pro_eq(info, values, adjective),
        k if FM.contains(&k) => return fm_moves(info, values, adjective),
        _ => {}
    }
    let (_, table) = TABLES.iter().find(|(k, _)| *k == info.kind)?;
    table
        .iter()
        .find(|(a, _)| *a == adjective)
        .map(|(_, m)| m.to_vec())
}

/// The carriers of an FM algorithm label such as "2>1 + 6>5>4>3" or "3>(1+2) + 6>(4+5)": in
/// each `+`-separated chain, the operators of its last `>` stage.
pub fn carriers(label: &str) -> Vec<u8> {
    let body = label.split_once(':').map_or(label, |(_, b)| b);
    let mut chains = Vec::new();
    let (mut depth, mut start) = (0i32, 0usize);
    for (i, c) in body.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            '+' if depth == 0 => {
                chains.push(&body[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    chains.push(&body[start..]);
    let mut out = Vec::new();
    for chain in chains {
        let (mut depth, mut last) = (0i32, 0usize);
        for (i, c) in chain.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                '>' if depth == 0 => last = i + 1,
                _ => {}
            }
        }
        out.extend(
            chain[last..]
                .chars()
                .filter_map(|c| c.to_digit(10))
                .map(|d| d as u8),
        );
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The `'static` id of a parameter by its formatted name, if the device has it.
fn pid(info: &'static DeviceInfo, id: &str) -> Option<&'static str> {
    info.params.iter().find(|p| p.id == id).map(|p| p.id)
}

fn fm_moves(
    info: &'static DeviceInfo,
    values: &dyn Fn(&str) -> f32,
    adjective: Adjective,
) -> Option<Vec<Move>> {
    let dx = info.kind == "synth.dx";
    let ops: u8 = if dx { 6 } else { 4 };
    let algo = info.params.iter().find(|p| p.id == "algorithm")?;
    let label = algo
        .choices
        .get(values("algorithm").round().max(0.0) as usize)
        .copied()
        .unwrap_or("");
    let car = carriers(label);
    let is_car = |op: u8| car.contains(&op);
    let mut out = Vec::new();
    let each = |out: &mut Vec<Move>,
                carrier: Option<bool>,
                param: &str,
                mk: &dyn Fn(&'static str) -> Move| {
        for op in 1..=ops {
            if carrier.is_some_and(|c| c != is_car(op)) {
                continue;
            }
            if let Some(id) = pid(info, &format!("op{op}_{param}")) {
                out.push(mk(id));
            }
        }
    };
    // Levels: the DX's are 0..99 steps, the FM4's 0..1.
    let level = |d: f32| -> Box<dyn Fn(&'static str) -> Move> {
        if dx && d > 0.0 {
            // DX levels are logarithmic: a silent modulator comes in from 50.
            Box::new(move |id| steps(id, d * 6.0, 50.0, 99.0))
        } else if dx {
            Box::new(move |id| steps(id, d * 6.0, 0.0, 99.0))
        } else {
            Box::new(move |id| add(id, d * 0.08, 0.0, 1.0))
        }
    };
    let feedback = |d: f32| {
        if dx {
            steps("feedback", d, 0.0, 7.0)
        } else {
            add("feedback", d * 0.1, 0.0, 0.8)
        }
    };
    match adjective {
        Brighter => {
            each(&mut out, Some(false), "level", &*level(1.0));
            out.push(feedback(1.0));
        }
        Darker => {
            each(&mut out, Some(false), "level", &*level(-1.0));
            out.push(feedback(-1.0));
        }
        Warmer => {
            each(&mut out, Some(false), "level", &*level(-0.5));
            if !dx {
                out.push(add("vib_depth", 0.05, 0.0, 0.3));
            }
        }
        Dirtier => {
            out.push(feedback(2.0));
            each(&mut out, Some(false), "level", &*level(0.5));
        }
        Punchier => {
            if dx {
                // Faster attack on carriers; modulators' first decay faster for a bright pluck.
                each(&mut out, Some(true), "r1", &|id| steps(id, 10.0, 0.0, 99.0));
                each(&mut out, Some(false), "r2", &|id| steps(id, 8.0, 0.0, 99.0));
            } else {
                each(&mut out, Some(true), "attack", &|id| {
                    mul(id, 0.4, 0.0, 10.0)
                });
                each(&mut out, Some(false), "decay", &|id| {
                    mul(id, 0.75, 0.05, 20.0)
                });
                each(&mut out, Some(false), "level", &*level(0.5));
            }
        }
        Softer => {
            if dx {
                each(&mut out, Some(true), "r1", &|id| {
                    steps(id, -15.0, 30.0, 99.0)
                });
                each(&mut out, Some(false), "level", &*level(-0.7));
            } else {
                each(&mut out, Some(true), "attack", &|id| {
                    mul(id, 3.0, 0.01, 0.5)
                });
                each(&mut out, Some(false), "level", &*level(-0.6));
            }
        }
        MoreSpace => {
            if dx {
                each(&mut out, Some(true), "r4", &|id| {
                    steps(id, -10.0, 20.0, 99.0)
                });
            } else {
                each(&mut out, Some(true), "release", &|id| {
                    mul(id, 1.5, 0.1, 4.0)
                });
            }
        }
        Wider => {
            if dx {
                // Spread the carriers' detune apart, alternately up and down.
                let mut sign = 1.0;
                for op in 1..=ops {
                    if is_car(op) {
                        if let Some(id) = pid(info, &format!("op{op}_detune")) {
                            out.push(steps(id, 2.0 * sign, -7.0, 7.0));
                            sign = -sign;
                        }
                    }
                }
            } else {
                out.push(steps("unison", 1.0, 1.0, 4.0));
                out.push(mul("detune", 1.3, 8.0, 30.0));
                out.push(add("spread", 0.2, 0.0, 1.0));
            }
        }
    }
    Some(out)
}
