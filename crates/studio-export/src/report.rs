//! The loudness report after an export: integrated and short-term loudness, loudness range,
//! true peak, and what each streaming platform (and broadcast) will do to the file.

use serde::Serialize;
use studio_engine::loudness::LoudnessMeter;
use studio_engine::Stereo;

/// A delivery target: the loudness a platform normalises playback to, and the true peak it
/// asks for.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Platform {
    pub name: &'static str,
    pub lufs: f32,
    pub true_peak_db: f32,
    /// Whether it turns quiet masters up (else it only turns loud ones down).
    pub turns_up: bool,
}

pub const PLATFORMS: &[Platform] = &[
    Platform {
        name: "Spotify",
        lufs: -14.0,
        true_peak_db: -1.0,
        turns_up: true,
    },
    Platform {
        name: "Apple Music",
        lufs: -16.0,
        true_peak_db: -1.0,
        turns_up: true,
    },
    Platform {
        name: "YouTube",
        lufs: -14.0,
        true_peak_db: -1.0,
        turns_up: false,
    },
    Platform {
        name: "Amazon Music",
        lufs: -14.0,
        true_peak_db: -2.0,
        turns_up: false,
    },
    Platform {
        name: "Tidal",
        lufs: -14.0,
        true_peak_db: -1.0,
        turns_up: false,
    },
    Platform {
        name: "Deezer",
        lufs: -15.0,
        true_peak_db: -1.0,
        turns_up: false,
    },
    Platform {
        name: "SoundCloud",
        lufs: -14.0,
        true_peak_db: -1.0,
        turns_up: false,
    },
    Platform {
        name: "Podcast",
        lufs: -16.0,
        true_peak_db: -1.0,
        turns_up: false,
    },
    Platform {
        name: "EBU R128 broadcast",
        lufs: -23.0,
        true_peak_db: -1.0,
        turns_up: true,
    },
    Platform {
        name: "ATSC A/85 broadcast",
        lufs: -24.0,
        true_peak_db: -2.0,
        turns_up: true,
    },
];

/// How a file fares on one platform.
#[derive(Debug, Clone, Serialize)]
pub struct PlatformFit {
    pub name: &'static str,
    pub target_lufs: f32,
    pub max_true_peak_db: f32,
    /// The playback gain the platform applies, in dB (negative: turned down).
    pub gain_db: f32,
    /// The file's true peak is above what the platform asks for.
    pub true_peak_over: bool,
    /// One line: "turned down 4.2 dB", "as is", "true peak 0.3 dB over -1 dBTP".
    pub verdict: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LoudnessReport {
    /// Integrated loudness, LUFS (`None`: silent).
    pub integrated_lufs: Option<f32>,
    /// The loudest 3 s, LUFS.
    pub short_term_max_lufs: Option<f32>,
    /// The loudest 400 ms, LUFS.
    pub momentary_max_lufs: Option<f32>,
    /// Loudness range, LU (`None` under 3 s).
    pub lra: Option<f32>,
    pub true_peak_db: f32,
    pub sample_peak_db: f32,
    /// Peak to loudness ratio: true peak minus integrated, dB.
    pub plr_db: Option<f32>,
    /// Short-term loudness once a second (`None`: silent then), for a graph.
    pub short_term_lufs: Vec<Option<f32>>,
    pub platforms: Vec<PlatformFit>,
}

fn round1(x: f32) -> f32 {
    (x * 10.0).round() / 10.0
}

/// Measures `a` and fits it to every platform.
pub fn report(a: &Stereo) -> LoudnessReport {
    let mut m = LoudnessMeter::new(a.sample_rate);
    let step = a.sample_rate as usize;
    let mut short_term = Vec::new();
    for (l, r) in a.left.chunks(step).zip(a.right.chunks(step)) {
        m.process(l, r);
        short_term.push(m.short_term().map(round1));
    }
    let r = m.report();
    let sample_peak = a
        .left
        .iter()
        .chain(&a.right)
        .fold(0f32, |p, s| p.max(s.abs()));
    let sample_peak_db = studio_engine::analysis::to_db(sample_peak);
    let tp = r.true_peak_dbtp;
    let platforms = PLATFORMS
        .iter()
        .map(|p| {
            let gain = match r.integrated {
                Some(i) if i > p.lufs || p.turns_up => {
                    let g = p.lufs - i;
                    // Platforms that turn up stop at the true-peak ceiling.
                    if g > 0.0 {
                        g.min((p.true_peak_db - tp).max(0.0))
                    } else {
                        g
                    }
                }
                _ => 0.0,
            };
            let over = tp > p.true_peak_db + 0.05;
            let mut verdict = if gain < -0.05 {
                format!("turned down {:.1} dB", -gain)
            } else if gain > 0.05 {
                format!("turned up {gain:.1} dB")
            } else {
                "played as is".to_string()
            };
            if let Some(i) = r.integrated.filter(|&i| p.lufs - i - gain > 0.5) {
                verdict.push_str(&format!(
                    ", {:.1} LU quieter than others",
                    p.lufs - i - gain
                ));
            }
            if over {
                verdict.push_str(&format!(
                    "; true peak {:.1} dB over {} dBTP",
                    tp - p.true_peak_db,
                    p.true_peak_db
                ));
            }
            PlatformFit {
                name: p.name,
                target_lufs: p.lufs,
                max_true_peak_db: p.true_peak_db,
                gain_db: round1(gain),
                true_peak_over: over,
                verdict,
            }
        })
        .collect();
    LoudnessReport {
        integrated_lufs: r.integrated.map(round1),
        short_term_max_lufs: r.short_term_max.map(round1),
        momentary_max_lufs: r.momentary_max.map(round1),
        lra: r.lra.map(round1),
        true_peak_db: round1(tp),
        sample_peak_db: round1(sample_peak_db),
        plr_db: r.integrated.map(|i| round1(tp - i)),
        short_term_lufs: short_term,
        platforms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn tone(amp_db: f64, seconds: f64) -> Stereo {
        let a = 10f64.powf(amp_db / 20.0);
        let x: Vec<f32> = (0..(48_000.0 * seconds) as usize)
            .map(|i| (a * (TAU * 1_000.0 * i as f64 / 48_000.0).sin()) as f32)
            .collect();
        Stereo {
            sample_rate: 48_000,
            left: x.clone(),
            right: x,
        }
    }

    #[test]
    fn a_loud_master_is_turned_down_everywhere_and_flagged_for_peaks() {
        // A 1 kHz sine at -8 dBFS reads -8 LUFS, peaking at -8 dBTP.
        let r = report(&tone(-8.0, 4.0));
        assert!((r.integrated_lufs.unwrap() + 8.0).abs() < 0.2, "{r:?}");
        assert_eq!(r.short_term_lufs.len(), 4);
        assert!(r.short_term_lufs[3].is_some());
        let spotify = &r.platforms[0];
        assert_eq!(spotify.name, "Spotify");
        assert!((spotify.gain_db + 6.0).abs() < 0.3, "{spotify:?}");
        assert!(spotify.verdict.starts_with("turned down"));
        assert!(!spotify.true_peak_over);
        let full = report(&tone(-0.1, 1.0));
        assert!(full.platforms.iter().all(|p| p.true_peak_over));
    }

    #[test]
    fn a_quiet_master_is_turned_up_only_where_platforms_do_that() {
        let r = report(&tone(-24.0, 4.0));
        let by = |n: &str| r.platforms.iter().find(|p| p.name == n).unwrap();
        assert!((by("Spotify").gain_db - 10.0).abs() < 0.3);
        assert_eq!(by("YouTube").gain_db, 0.0);
        assert!(by("YouTube").verdict.contains("quieter"));
        assert!((by("EBU R128 broadcast").gain_db - 1.0).abs() < 0.3);
        // Silence: no loudness, nothing applied.
        let s = report(&tone(-200.0, 1.0));
        assert_eq!(s.integrated_lufs, None);
        assert!(s.platforms.iter().all(|p| p.gain_db == 0.0));
    }
}
