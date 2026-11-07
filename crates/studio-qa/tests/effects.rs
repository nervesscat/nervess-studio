//! Every built-in effect on the bench: zipper noise of every continuous parameter, gain at
//! defaults, DC, stereo phase and reverb tail ringing, held to the limits in
//! `studio_qa::limits`. Open defects listed there are printed and do not fail; an open entry
//! that passes fails, so a fix removes its line.

use studio_qa::checks::*;

#[test]
fn every_effect_meets_the_sound_quality_limits() {
    let benches = bench_effects();
    let failures: Vec<Failure> = benches.iter().flat_map(effect_failures).collect();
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
