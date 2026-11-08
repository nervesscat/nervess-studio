//! Automation moves parameters a block at a time. Sweeping any continuous parameter of the
//! time, modulation and space effects from its minimum to its maximum must not click: no jumps
//! when a delay time moves, no zipper steps when a level or depth moves.
//!
//! A click is measured as the output's second difference (its high-frequency content). The input
//! is a low sine, whose second difference is tiny; while the parameter moves, the output's may
//! not rise far above what the effect produces held still at either end of the sweep.

use studio_device::{Effect, Unit};

const SR: f32 = 48_000.0;
/// Automation updates a parameter once per block of this many samples.
const BLOCK: usize = 64;
const LEN: usize = SR as usize;
const SWEEP: std::ops::Range<usize> = (SR as usize * 3 / 10)..(SR as usize * 6 / 10);
/// How much more high-frequency content than at rest a sweep may make, and an absolute floor.
const RATIO: f32 = 4.0;
const FLOOR: f32 = 0.01;

const KINDS: &[&str] = &[
    "fx.chorus",
    "fx.ensemble",
    "fx.flanger",
    "fx.phaser",
    "fx.tremolo",
    "fx.vibrato",
    "fx.rotary",
    "fx.delay",
    "fx.tape_echo",
    "fx.spring",
    "fx.plate",
    "fx.hall",
    "fx.shimmer",
    "fx.dimension",
    "fx.freqshift",
    "fx.ringmod",
    "fx.comb_filter",
    "fx.filter_seq",
    "fx.pitch",
    "fx.freeze",
    "fx.gated_verb",
    "fx.formant",
];

/// Parameters whose sweep is allowed to be heard as a jump: noise floors that add their own
/// high-frequency content.
const EXEMPT: &[(&str, &str)] = &[("fx.chorus", "noise"), ("fx.tape_echo", "hiss")];

fn second_difference(x: &[f32]) -> Vec<f32> {
    x.windows(3)
        .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
        .collect()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(*v))
}

/// Renders a 110 Hz sine through `fx` while `param` moves from `min` to `max` across `SWEEP`.
fn render(fx: &mut dyn Effect, param: &str, min: f32, max: f32) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (vec![0.0; LEN], vec![0.0; LEN]);
    for (i, (a, b)) in l.iter_mut().zip(r.iter_mut()).enumerate() {
        let s = 0.4 * (std::f32::consts::TAU * 110.0 * i as f32 / SR).sin();
        (*a, *b) = (s, s);
    }
    for (n, (cl, cr)) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)).enumerate() {
        let at = n * BLOCK;
        let t = ((at as f32 - SWEEP.start as f32) / SWEEP.len() as f32).clamp(0.0, 1.0);
        fx.set_param(param, min + (max - min) * t);
        fx.process(cl, cr);
    }
    (l, r)
}

#[test]
fn sweeping_a_parameter_does_not_click() {
    let mut problems = Vec::new();
    for kind in KINDS {
        let Some(info) = studio_fx::infos().find(|i| i.kind == *kind) else {
            continue;
        };
        for p in info.params {
            if matches!(p.unit, Unit::Choice | Unit::Toggle) || EXEMPT.contains(&(kind, p.id)) {
                continue;
            }
            let mut fx = studio_fx::create(kind, SR).unwrap();
            fx.set_tempo(120.0);
            let (l, r) = render(fx.as_mut(), p.id, p.min, p.max);
            for (side, out) in [("L", &l), ("R", &r)] {
                let d = second_difference(out);
                let before = peak(&d[SR as usize / 10..SWEEP.start]);
                let after = peak(&d[SWEEP.end + SR as usize / 10..]);
                let during = peak(&d[SWEEP.start..SWEEP.end + SR as usize / 10]);
                let limit = RATIO * before.max(after) + FLOOR;
                if !(during <= limit) {
                    problems.push(format!(
                        "{kind} {} ({side}): {during:.4} while sweeping, {before:.4} / {after:.4} \
                         at rest",
                        p.id
                    ));
                }
            }
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}
