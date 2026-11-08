//! Every built-in instrument on the bench: aliasing, clicks, DC, stereo phase and envelope
//! timing, held to the limits in `studio_qa::limits`. Failures listed there as open defects are
//! printed and do not fail; an open entry that passes fails, so a fix removes its line.

use studio_qa::checks::*;

#[test]
fn every_instrument_meets_the_sound_quality_limits() {
    let benches = bench_instruments();
    let failures: Vec<Failure> = benches.iter().flat_map(instrument_failures).collect();
    let kinds: Vec<&str> = benches.iter().map(|b| b.kind).collect();
    let (new, open, stale) = triage(&failures, &kinds);
    for f in &open {
        eprintln!("open: {} {}: {}", f.kind, f.check, f.detail);
    }
    let mut msg = String::new();
    for f in &new {
        msg += &format!("\n  {} {}: {}", f.kind, f.check, f.detail);
    }
    for (k, c) in &stale {
        msg += &format!("\n  {k} {c}: passes now, remove it from limits::OPEN");
    }
    assert!(
        msg.is_empty(),
        "sound-quality limits (see docs/sound-quality.md for how each is measured, and \
         `cargo run -p studio-qa --bin sound-report -- --kind <kind>` for one device; fix the \
         device, or list a defect you cannot fix now in OPEN in crates/studio-qa/src/limits.rs):{msg}"
    );
}

#[test]
fn every_instrument_makes_sound_on_the_bench() {
    for b in bench_instruments() {
        // Drums may rest on the test phrase; an external instrument plays hardware over MIDI.
        if b.category != "Drums" && b.category != "External" {
            assert!(b.rms_db > -60.0, "{} rms {} dBFS", b.kind, b.rms_db);
        }
    }
}
