//! Dynamics effects report their gain reduction for the rack's meters: something on a hot
//! signal, nothing on silence, always finite.

use studio_fx::create;

const SR: f32 = 48_000.0;

fn run(kind: &str, params: &[(&str, f32)], amp: f32) -> f32 {
    let mut fx = create(kind, SR).unwrap_or_else(|| panic!("{kind} is not registered"));
    for (id, v) in params {
        fx.set_param(id, *v);
    }
    let mut last = 0.0;
    // Half a second in 512-frame blocks of a 6 kHz sine (inside a de-esser's band).
    for b in 0..47 {
        let mut l: Vec<f32> = (0..512)
            .map(|i| amp * (std::f32::consts::TAU * 6000.0 * (b * 512 + i) as f32 / SR).sin())
            .collect();
        let mut r = l.clone();
        fx.process(&mut l, &mut r);
        last = fx.gain_reduction_db();
        assert!(last.is_finite() && last >= 0.0, "{kind}: {last}");
    }
    last
}

#[test]
fn dynamics_report_reduction_on_a_hot_signal_and_none_on_silence() {
    let cases: &[(&str, &[(&str, f32)])] = &[
        ("fx.compressor", &[("threshold", -30.0), ("ratio", 8.0)]),
        ("fx.limiter", &[("input", 12.0), ("ceiling", -6.0)]),
        ("fx.deesser", &[("threshold", -40.0), ("range", 12.0)]),
        (
            "fx.multiband",
            &[("hi_threshold", -40.0), ("hi_ratio", 8.0)],
        ),
        ("fx.glue", &[("threshold", -30.0)]),
        ("fx.master_limiter", &[("input", 12.0), ("ceiling", -6.0)]),
        ("fx.clipper", &[("input", 12.0), ("ceiling", -6.0)]),
        (
            "fx.dynamic_eq",
            &[("b4_threshold", -40.0), ("b4_range", -12.0)],
        ),
    ];
    for (kind, params) in cases {
        let hot = run(kind, params, 0.9);
        assert!(hot > 1.0, "{kind}: {hot} dB on a hot signal");
        let quiet = run(kind, params, 0.0);
        assert!(quiet < 0.1, "{kind}: {quiet} dB on silence");
    }
}

#[test]
fn a_gate_reports_its_closed_range_and_opens_on_signal() {
    let params: &[(&str, f32)] = &[("threshold", -30.0), ("range", -40.0)];
    let closed = run("fx.gate", params, 0.0);
    assert!(closed > 30.0, "closed: {closed}");
    let open = run("fx.gate", params, 0.9);
    assert!(open < 1.0, "open: {open}");
}

#[test]
fn an_expander_reports_what_it_takes_from_the_quiet() {
    let params: &[(&str, f32)] = &[("threshold", -30.0), ("ratio", 3.0), ("range", 40.0)];
    let quiet = run("fx.expander", params, 0.01);
    assert!(quiet > 10.0, "quiet: {quiet}");
    let loud = run("fx.expander", params, 0.9);
    assert!(loud < 0.1, "loud: {loud}");
    let up = [params, &[("mode", 1.0)]].concat();
    assert!(run("fx.expander", &up, 0.01) < 0.1);
}

#[test]
fn a_swell_reports_how_far_it_still_has_to_open() {
    let closed = run("fx.swell", &[("depth", 1.0)], 0.0);
    assert!(closed > 30.0, "closed: {closed}");
}
