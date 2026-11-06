//! Every pitched instrument plays in tune (A4 = 440 Hz, ±5 cents at C2, A4 and C6, with its
//! detune and drift knobs at zero) and sounds the same at 44.1, 48 and 96 kHz.

use studio_qa::tuning::*;

#[test]
fn instruments_are_in_tune_and_sample_rate_independent() {
    let mut msg = String::new();
    for b in bench_tunings() {
        for (check, detail) in tuning_failures(&b) {
            msg += &format!("\n  {} {check}: {detail}", b.kind);
        }
    }
    assert!(msg.is_empty(), "tuning (see docs/sound-quality.md):{msg}");
}
