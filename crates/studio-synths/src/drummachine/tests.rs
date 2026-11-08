use super::*;

const SR: f32 = 48_000.0;
/// One 1/16 at 120 bpm.
const STEP: usize = 6_000;

/// A machine whose pads play one-sample clicks, pad n at level n/16, so onsets are exact and
/// tell which pad played.
fn clicks() -> DrumMachine {
    let mut d = DrumMachine::new(SR);
    for (i, slot) in d.loaded.iter_mut().enumerate() {
        *slot = Some(Arc::new(SampleBuf {
            left: vec![(i + 1) as f32 / 16.0, 0.0, 0.0, 0.0],
            right: Vec::new(),
            rate: SR,
            file_loop: None,
            file_root: None,
        }));
    }
    for i in 1..=PADS {
        d.set_param(&format!("p{i}_vel"), 0.0);
        d.set_param(&format!("p{i}_choke"), 0.0);
    }
    d.set_param("gain", 0.0);
    d.set_tempo(120.0);
    d
}

/// Renders `frames` while the transport plays from beat `from`, told the position before every
/// 256-frame block as the engine does. Left channel.
fn play(d: &mut DrumMachine, from: f64, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames];
    let mut right = vec![0.0; frames];
    let bpf = d.bpm / 60.0 / SR as f64;
    for start in (0..frames).step_by(256) {
        let end = (start + 256).min(frames);
        d.set_position(Some(from + start as f64 * bpf));
        d.render(&mut out[start..end], &mut right[start..end]);
    }
    out
}

/// Frames that start a click, with the pad (1..16) the level says played.
fn onsets(x: &[f32]) -> Vec<(usize, usize)> {
    let pan = std::f32::consts::FRAC_1_SQRT_2;
    x.iter()
        .enumerate()
        .filter(|(_, v)| v.abs() > 1e-6)
        .map(|(i, v)| (i, (v.abs() / pan * 16.0).round() as usize))
        .collect()
}

fn frames(x: &[(usize, usize)]) -> Vec<usize> {
    x.iter().map(|o| o.0).collect()
}

#[test]
fn steps_land_on_their_exact_frames() {
    let mut d = clicks();
    d.set_data("pattern.A", "1:xxxx x... x.x. ....");
    let got = onsets(&play(&mut d, 0.0, 2 * 16 * STEP));
    let one: Vec<usize> = [0, 1, 2, 3, 4, 8, 10].iter().map(|s| s * STEP).collect();
    let mut want = one.clone();
    want.extend(one.iter().map(|f| f + 16 * STEP));
    assert_eq!(frames(&got), want);
    assert!(got.iter().all(|o| o.1 == 1), "pad 1: {got:?}");
    // Starting mid-pattern (a seek) picks up on the next step.
    let mut d = clicks();
    d.set_data("pattern.A", "1:xxxxxxxxxxxxxxxx");
    let got = onsets(&play(&mut d, 0.3, 3 * STEP));
    assert_eq!(frames(&got), vec![4_800, 4_800 + STEP, 4_800 + 2 * STEP]);
}

#[test]
fn rates_and_lengths_set_the_grid() {
    let mut d = clicks();
    d.set_data("pattern.A", "rate=1/8t length=3; 2:x.x");
    // A triplet eighth at 120 bpm is 8000 frames; three steps loop every 24000.
    let got = onsets(&play(&mut d, 0.0, 48_000));
    assert_eq!(frames(&got), vec![0, 16_000, 24_000, 40_000]);
    assert!(got.iter().all(|o| o.1 == 2));
}

#[test]
fn swing_delays_every_second_step() {
    let mut d = clicks();
    d.set_data("pattern.A", "swing=60; 1:xxxx");
    let got = frames(&onsets(&play(&mut d, 0.0, 4 * STEP)));
    // 60 %: the pair's first step takes 7200 of its 12000 frames.
    assert_eq!(got, vec![0, STEP + 1_200, 2 * STEP, 3 * STEP + 1_200]);
}

#[test]
fn accents_are_louder_by_the_accent_amount() {
    let mut d = clicks();
    d.set_param("p1_vel", 1.0);
    d.set_data("pattern.A", "accent=100; 1:xX");
    let out = play(&mut d, 0.0, 2 * STEP);
    let (plain, accent) = (out[0].abs(), out[STEP].abs());
    let vel = |v: f32| v * v;
    let want = 2.0 * vel(1.0) / vel(pattern::HIT_VELOCITY);
    assert!(
        (accent / plain - want).abs() < 1e-3,
        "{plain} {accent} {want}"
    );
}

#[test]
fn a_flam_is_a_soft_hit_then_the_hit() {
    let mut d = clicks();
    d.set_param("p1_vel", 1.0);
    d.set_data("pattern.A", "flam=25; 1:f...");
    let out = play(&mut d, 0.0, STEP);
    let got = frames(&onsets(&out));
    assert_eq!(got, vec![0, 1_200], "25 ms apart");
    assert!(out[0].abs() < out[1_200].abs());
}

#[test]
fn a_ratchet_is_two_hits_in_one_step() {
    let mut d = clicks();
    d.set_param("p1_vel", 1.0);
    d.set_data("pattern.A", "1:r...R...");
    let got = frames(&onsets(&play(&mut d, 0.0, STEP * 5)));
    assert_eq!(
        got,
        vec![0, STEP / 2, STEP * 4, STEP * 4 + STEP / 2],
        "two hits per ratchet step"
    );
}

#[test]
fn humanize_moves_hits_off_the_grid_and_keeps_every_one() {
    let mut d = clicks();
    d.set_param("p1_vel", 1.0);
    d.set_data("pattern.A", "humanize=100; 1:x.x.x.x.x.x.x.x.");
    let got = frames(&onsets(&play(&mut d, 0.0, STEP * 16)));
    assert_eq!(got.len(), 8, "no hit is lost at a block edge");
    assert!(got.iter().any(|f| f % STEP != 0), "{got:?}");
    let mut exact = clicks();
    exact.set_param("p1_vel", 1.0);
    exact.set_data("pattern.A", "1:x.x.x.x.x.x.x.x.");
    let got = frames(&onsets(&play(&mut exact, 0.0, STEP * 16)));
    assert!(got.iter().all(|f| f % STEP == 0), "{got:?}");
}

#[test]
fn probability_zero_never_plays_and_full_always_does() {
    let all = "1:xxxxxxxxxxxxxxxx";
    let mut d = clicks();
    d.set_data("pattern.A", &format!("{all}; 1%:0000000000000000"));
    assert!(onsets(&play(&mut d, 0.0, 4 * 16 * STEP)).is_empty());
    d.set_data("pattern.A", all);
    assert_eq!(onsets(&play(&mut d, 0.0, 4 * 16 * STEP)).len(), 64);
    // 50 %: some, and the same ones every render.
    d.set_data("pattern.A", "1:5555555555555555");
    let a = onsets(&play(&mut d, 0.0, 8 * 16 * STEP));
    let b = onsets(&play(&mut d, 0.0, 8 * 16 * STEP));
    assert_eq!(a, b);
    assert!((30..=98).contains(&a.len()), "{}", a.len());
    // Another seed rolls other dice.
    d.set_param("seed", 7.0);
    assert_ne!(onsets(&play(&mut d, 0.0, 8 * 16 * STEP)), a);
}

#[test]
fn a_chain_plays_patterns_in_turn_and_the_param_picks_one_without_it() {
    let mut d = clicks();
    d.set_data("pattern.A", "length=4; 1:x...");
    d.set_data("pattern.B", "length=4; 2:x...");
    d.set_data("pattern.C", "length=8; 3:x...x...");
    d.set_data("chain", "A B*2 C");
    let got = onsets(&play(&mut d, 0.0, 24 * STEP));
    let want: Vec<(usize, usize)> = [(0, 1), (4, 2), (8, 2), (12, 3), (16, 3), (20, 1)]
        .iter()
        .map(|&(s, p)| (s * STEP, p))
        .collect();
    assert_eq!(got, want);
    d.set_data("chain", "");
    d.set_param("pattern", 2.0);
    let got = onsets(&play(&mut d, 0.0, 8 * STEP));
    assert_eq!(got, vec![(0, 3), (4 * STEP, 3)]);
}

#[test]
fn the_sequencer_stops_with_the_transport_and_live_notes_play_on_top() {
    let mut d = clicks();
    d.set_data("pattern.A", "1:xxxxxxxxxxxxxxxx");
    play(&mut d, 0.0, 256);
    d.set_position(None);
    let (mut l, mut r) = (vec![0.0; 4 * STEP], vec![0.0; 4 * STEP]);
    d.render(&mut l, &mut r);
    assert!(onsets(&l).is_empty(), "stopped");
    // Playing: a live note on pad 5 (note 40) between steps sounds where it is played.
    d.set_position(Some(0.0));
    let (mut l, mut r) = (vec![0.0; STEP], vec![0.0; STEP]);
    d.render(&mut l[..1_000], &mut r[..1_000]);
    d.note_on(40, 1.0);
    d.render(&mut l[1_000..], &mut r[1_000..]);
    assert_eq!(onsets(&l), vec![(0, 1), (1_000, 5)]);
    // The sequencer can be switched off.
    d.set_param("seq", 0.0);
    assert!(!d.sequences());
    assert!(onsets(&play(&mut d, 0.0, 4 * STEP)).is_empty());
}

#[test]
fn a_choke_group_cuts_its_other_pads() {
    let mut d = DrumMachine::new(SR);
    d.set_param("p7_choke", 1.0);
    d.set_param("p11_choke", 1.0);
    let tail = |d: &mut DrumMachine, then: u8| {
        d.all_notes_off();
        let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
        d.render(&mut l, &mut r);
        d.note_on(46, 1.0); // open hat
        d.render(&mut l[..2_000], &mut r[..2_000]);
        d.note_on(then, 1.0);
        let (mut l, mut r) = (vec![0.0; 9_000], vec![0.0; 9_000]);
        d.render(&mut l, &mut r);
        l[4_000..].iter().fold(0f32, |m, x| m.max(x.abs()))
    };
    let rings = tail(&mut d, 37); // a short rim shot: not in the group
    let cut = tail(&mut d, 42); // the closed hat: same group
    assert!(rings > 0.01, "open hat rings on: {rings}");
    assert!(cut < rings * 0.1, "choked: {cut} vs {rings}");
}

#[test]
fn every_source_sounds_stays_finite_and_in_range() {
    for s in 0..SOURCES.len() {
        let mut d = DrumMachine::new(SR);
        d.set_param("p1_source", s as f32);
        d.note_on(36, 1.0);
        let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
        d.render(&mut l, &mut r);
        let peak = l.iter().chain(&r).fold(0f32, |m, x| m.max(x.abs()));
        assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", SOURCES[s]);
        assert!(peak > 0.005 && peak < 2.0, "{}: {peak}", SOURCES[s]);
    }
}

#[test]
fn a_busy_pattern_on_every_pad_and_filter_stays_finite() {
    let mut d = DrumMachine::new(SR);
    let mut text = String::from("swing=66 accent=100 rate=1/32");
    for pad in 1..=PADS {
        text.push_str(&format!("; {pad}:xXfF5xXfF5xXfF5x"));
        d.set_param(&format!("p{pad}_filter"), (pad % 4) as f32);
        d.set_param(&format!("p{pad}_res"), 1.0);
        d.set_param(&format!("p{pad}_cutoff"), 200.0 * pad as f32);
    }
    d.set_data("pattern.A", &text);
    d.set_param("gain", 12.0);
    let out = play(&mut d, 0.0, 48_000);
    assert!(out.iter().all(|x| x.is_finite()));
    assert!(out.iter().any(|x| x.abs() > 0.01));
}

#[test]
fn decay_shortens_a_sample_and_data_loads_one() {
    let ring = |decay: f32| {
        let mut d = DrumMachine::new(SR);
        d.set_data("pad.1", "factory:crash");
        d.set_param("p1_decay", decay);
        d.note_on(36, 1.0);
        let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
        d.render(&mut l, &mut r);
        l[24_000..].iter().fold(0f32, |m, x| m.max(x.abs()))
    };
    let (full, short) = (ring(1.0), ring(0.1));
    assert!(full > 0.01, "{full}");
    assert!(short < full * 0.1, "{short} vs {full}");
}

#[test]
fn presets_use_known_params_in_range() {
    for p in PRESETS {
        for (id, v) in p.params {
            let info = INFO
                .params
                .iter()
                .find(|i| i.id == *id)
                .unwrap_or_else(|| panic!("{}: {id}", p.name));
            assert!((info.min..=info.max).contains(v), "{}: {id}={v}", p.name);
        }
    }
}

#[test]
fn sample_sources_follow_the_factory_drums() {
    assert_eq!(&SOURCES[..SAMPLES], crate::factory::DRUM_LABELS);
    assert_eq!(SOURCES.len(), SAMPLES + 2 * SYNTHS);
}
