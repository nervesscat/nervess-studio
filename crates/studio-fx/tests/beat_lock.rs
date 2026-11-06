//! Tempo-synced LFOs follow the song position: playback started (or looped, or sought) in the
//! middle of a song sounds as it does when the song plays through to there.

const SR: f32 = 48_000.0;
const BLOCK: usize = 256;
/// Samples per beat at 120 BPM.
const BEAT: f64 = 24_000.0;

fn input(i: usize) -> f32 {
    0.4 * (std::f32::consts::TAU * 220.0 * i as f32 / SR).sin()
}

/// Renders blocks `from..to` of the song, as the renderer does: position, then process.
fn play(fx: &mut dyn studio_device::Effect, from: usize, to: usize) -> Vec<f32> {
    let mut out = Vec::new();
    for n in from..to {
        let (mut l, mut r): (Vec<f32>, Vec<f32>) = (0..BLOCK)
            .map(|i| (input(n * BLOCK + i), input(n * BLOCK + i)))
            .unzip();
        fx.set_position((n * BLOCK) as f64 / BEAT);
        fx.process(&mut l, &mut r);
        out.extend(l.iter().zip(&r).map(|(a, b)| a + b));
    }
    out
}

#[test]
fn synced_lfos_follow_the_song_position() {
    let setups: &[(&str, &[(&str, f32)])] = &[
        ("fx.tremolo", &[("depth", 1.0)]),
        ("fx.vibrato", &[("depth", 50.0)]),
        ("fx.chorus", &[("mode", 3.0), ("noise", 0.0)]),
        ("fx.flanger", &[]),
        ("fx.phaser", &[]),
    ];
    for (kind, params) in setups {
        let make = || {
            let mut fx = studio_fx::create(kind, SR).unwrap();
            fx.set_param("sync", 1.0);
            fx.set_param("division", 4.0);
            for (id, v) in *params {
                fx.set_param(id, *v);
            }
            fx.set_tempo(120.0);
            fx.reset();
            fx
        };
        let mut through = make();
        let all = play(through.as_mut(), 0, 600);
        // Joins at block 300 (beat 3.2) after playing somewhere else, as after a seek.
        let mut joined = make();
        play(joined.as_mut(), 1_000, 1_040);
        joined.reset();
        let part = play(joined.as_mut(), 300, 600);
        let settle = 12_000;
        let diff = all[300 * BLOCK + settle..]
            .iter()
            .zip(&part[settle..])
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(diff < 2e-3, "{kind}: {diff}");
        // Not trivially equal: the LFO moves the sound.
        let moved = all[300 * BLOCK..]
            .iter()
            .zip(&all[300 * BLOCK - 7_000..])
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(moved > 1e-2, "{kind}: the LFO does not move the sound");
    }
}
