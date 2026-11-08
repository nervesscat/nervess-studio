//! Automatic crossfades: where two audio clips on one track overlap, the earlier one fades out
//! and the later one fades in across the overlap, so an edit never clicks or doubles up.
//!
//! The clips' own fades are kept when they are already longer than the overlap. A fade that
//! has to grow takes an equal-power curve unless the clip asked for a curve of its own, which
//! keeps the level steady through the crossfade.

use crate::samples::AudioClipPlan;
use studio_core::FadeCurve;

/// Lengthens the fades of overlapping plans (one track's clips) to cover each overlap. A clip
/// lying wholly inside another is layered on purpose and left alone. Runs off the audio thread.
pub fn auto_crossfade(plans: &mut [AudioClipPlan]) {
    let n = plans.len();
    // The fades each overlap needs, applied after the scan.
    let mut fade_in = vec![0.0f64; n];
    let mut fade_out = vec![0.0f64; n];
    for a in 0..n {
        for b in 0..n {
            if a == b {
                continue;
            }
            let (pa, pb) = (&plans[a], &plans[b]);
            // `b` starts inside `a` and runs past its end: a crossfade from a to b.
            let partial = pb.start > pa.start && pb.start < pa.end && pb.end > pa.end;
            if partial {
                let overlap = pa.end - pb.start;
                fade_out[a] = fade_out[a].max(overlap);
                fade_in[b] = fade_in[b].max(overlap);
            }
        }
    }
    for (i, p) in plans.iter_mut().enumerate() {
        if fade_in[i] > p.fade_in {
            p.fade_in = fade_in[i];
            if p.fade_in_curve == FadeCurve::Linear {
                p.fade_in_curve = FadeCurve::EqualPower;
            }
        }
        if fade_out[i] > p.fade_out {
            p.fade_out = fade_out[i];
            if p.fade_out_curve == FadeCurve::Linear {
                p.fade_out_curve = FadeCurve::EqualPower;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Stereo;
    use std::sync::Arc;

    fn plan(start: f64, end: f64, value: f32) -> AudioClipPlan {
        AudioClipPlan {
            clip: 1,
            sample: Arc::new(Stereo {
                sample_rate: 48_000,
                left: vec![value; 96_000],
                right: vec![value; 96_000],
            }),
            start,
            end,
            offset_seconds: 0.0,
            gain: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
            fade_in_curve: FadeCurve::Linear,
            fade_out_curve: FadeCurve::Linear,
            reversed: false,
            reverse_anchor: 0.0,
            dc: [0.0; 2],
            envelope: Vec::new(),
            rendered: false,
        }
    }

    fn render(plans: &[AudioClipPlan]) -> Vec<f32> {
        let (mut l, mut r) = (vec![0f32; 96_000], vec![0f32; 96_000]);
        for p in plans {
            p.render(0.0, 48_000.0, &mut l, &mut r);
        }
        l
    }

    #[test]
    fn overlapping_clips_crossfade_at_steady_power_without_a_step() {
        // A sine on both: a hard cut between two takes of it would step.
        let sine = |phase: f32| -> Vec<f32> {
            (0..96_000)
                .map(|i| (i as f32 * 220.0 * std::f32::consts::TAU / 48_000.0 + phase).sin())
                .collect()
        };
        let mut a = plan(0.0, 1.0, 0.0);
        let mut b = plan(0.8, 1.8, 0.0);
        a.sample = Arc::new(Stereo {
            sample_rate: 48_000,
            left: sine(0.0),
            right: sine(0.0),
        });
        b.sample = Arc::new(Stereo {
            sample_rate: 48_000,
            left: sine(1.3),
            right: sine(1.3),
        });
        let mut plans = vec![a, b];
        auto_crossfade(&mut plans);
        assert!((plans[0].fade_out - 0.2).abs() < 1e-9);
        assert!((plans[1].fade_in - 0.2).abs() < 1e-9);
        assert_eq!(plans[0].fade_out_curve, FadeCurve::EqualPower);
        let l = render(&plans);
        let own = 220.0 * std::f32::consts::TAU / 48_000.0 * 1.6;
        let jump = l[1000..86_000]
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0f32, f32::max);
        assert!(jump < own, "a step of {jump}");
    }

    #[test]
    fn constant_material_stays_near_constant_through_the_crossfade() {
        let mut plans = vec![plan(0.0, 1.0, 0.5), plan(0.5, 1.5, 0.5)];
        plans[0].fade_out_curve = FadeCurve::Linear;
        // A clip that asked for a curve keeps it: linear for correlated material sums flat.
        plans[0].fade_out = 0.1;
        plans[1].fade_in_curve = FadeCurve::SCurve;
        auto_crossfade(&mut plans);
        assert_eq!(plans[1].fade_in_curve, FadeCurve::SCurve);
        assert_eq!(plans[0].fade_out_curve, FadeCurve::EqualPower);
        let l = render(&plans);
        // Mid-crossfade (0.75 s): equal power + s-curve halves of identical audio.
        let mid = l[36_000];
        assert!(mid > 0.45 && mid < 0.75, "{mid}");
        // No dip to silence anywhere between the clips.
        assert!(l[2000..70_000].iter().all(|v| *v > 0.3));
    }

    #[test]
    fn layered_and_apart_clips_are_left_alone() {
        let mut plans = vec![
            plan(0.0, 2.0, 0.5),
            plan(0.5, 1.0, 0.5),
            plan(3.0, 4.0, 0.5),
        ];
        auto_crossfade(&mut plans);
        assert!(plans.iter().all(|p| p.fade_in == 0.0 && p.fade_out == 0.0));
    }
}
