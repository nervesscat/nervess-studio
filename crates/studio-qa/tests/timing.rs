//! Time-based effects against their knobs (`studio_qa::timing`): reverb RT60 against Decay,
//! delay echoes against Time, free and tempo-synced. Open defects in `limits::OPEN` are printed;
//! an open entry that passes fails, so a fix removes its line.

use studio_qa::limits::OPEN;
use studio_qa::timing::time_checks;

#[test]
fn time_based_effects_follow_their_knobs() {
    let checks = time_checks();
    let mut msg = String::new();
    for c in &checks {
        let open = OPEN.iter().any(|(k, n)| *k == c.kind && *n == c.check);
        if !c.pass() {
            let line = format!(
                "\n  {} {}: {:?} {} for {} (window x{:.2}..x{:.2})",
                c.kind, c.what, c.measured, c.unit, c.nominal, c.ratio.0, c.ratio.1
            );
            if open {
                eprintln!("open:{line}");
            } else {
                msg += &line;
            }
        }
    }
    for (k, n) in OPEN
        .iter()
        .filter(|(_, n)| *n == "rt60" || *n == "delay time")
    {
        let all_pass = checks
            .iter()
            .filter(|c| c.kind == *k && c.check == *n)
            .all(|c| c.pass());
        if all_pass {
            msg += &format!("\n  {k} {n}: passes now, remove it from limits::OPEN");
        }
    }
    assert!(msg.is_empty(), "time-based effects:{msg}");
}
