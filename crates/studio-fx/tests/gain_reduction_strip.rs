//! The channel strip's dynamics and the opto leveler report their gain reduction for the
//! rack's meters: something on a hot signal, nothing on silence, always finite.

use studio_fx::create;

const SR: f32 = 48_000.0;

fn run(kind: &str, params: &[(&str, f32)], amp: f32) -> f32 {
    let mut fx = create(kind, SR).unwrap_or_else(|| panic!("{kind} is not registered"));
    for (id, v) in params {
        fx.set_param(id, *v);
    }
    let mut last = 0.0;
    for b in 0..47 {
        let mut l: Vec<f32> = (0..512)
            .map(|i| amp * (std::f32::consts::TAU * 440.0 * (b * 512 + i) as f32 / SR).sin())
            .collect();
        let mut r = l.clone();
        fx.process(&mut l, &mut r);
        last = fx.gain_reduction_db();
        assert!(last.is_finite() && last >= 0.0, "{kind}: {last}");
    }
    last
}

#[test]
fn strip_and_opto_report_reduction() {
    let cases: &[(&str, &[(&str, f32)])] = &[
        (
            "fx.channel_strip",
            &[("comp_threshold", -30.0), ("comp_ratio", 8.0)],
        ),
        ("fx.opto", &[("peak_reduction", 90.0)]),
    ];
    for (kind, params) in cases {
        let hot = run(kind, params, 0.9);
        assert!(hot > 1.0, "{kind}: {hot} dB on a hot signal");
        let quiet = run(kind, params, 0.0);
        assert!(quiet < 0.1, "{kind}: {quiet} dB on silence");
    }
}
