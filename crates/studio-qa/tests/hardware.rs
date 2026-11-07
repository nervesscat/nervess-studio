//! Each emulation's measurable traits against the published figures of the hardware it models
//! (`studio_qa::hardware`): low-pass slopes, resonance tracking at 44.1, 48 and 96 kHz, the
//! Juno-60 chorus's LFO rates and delay range.

#[test]
fn emulations_match_their_hardware() {
    let mut msg = String::new();
    for c in studio_qa::hardware::spec_checks() {
        if !c.pass() {
            msg += &format!(
                "\n  {} {}: {:.2} {} (spec {}, window {:.2}..{:.2})",
                c.kind, c.what, c.measured, c.unit, c.spec, c.range.0, c.range.1
            );
        }
    }
    assert!(msg.is_empty(), "off spec:{msg}");
}
