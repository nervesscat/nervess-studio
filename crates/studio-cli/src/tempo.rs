//! `nervess tempo`: the BPM of audio files (WAV, FLAC, or a project rendered), from the
//! studio's onset-autocorrelation estimate (`studio_mcp::tools::tempo::estimate`).

use serde::Serialize;
use studio_engine::Stereo;

#[derive(Debug, Serialize)]
pub struct Found {
    pub file: String,
    /// `None` when no pulse stands out.
    pub bpm: Option<f64>,
    pub confidence: f64,
    pub alternatives: Vec<f64>,
    pub seconds: f64,
    /// The length in beats and 4/4 bars at that tempo.
    pub beats: Option<f64>,
    pub bars: Option<f64>,
}

pub fn detect(file: &str, a: &Stereo, min_bpm: f64, max_bpm: f64) -> Found {
    let est = studio_mcp::tools::tempo::estimate(a, min_bpm, max_bpm);
    let seconds = a.seconds();
    let r1 = |x: f64| (x * 10.0).round() / 10.0;
    match est {
        Some(e) => {
            let beats = seconds * e.bpm / 60.0;
            Found {
                file: file.into(),
                bpm: Some(r1(e.bpm)),
                confidence: (e.confidence * 100.0).round() / 100.0,
                alternatives: e.alternatives.iter().map(|&b| r1(b)).collect(),
                seconds: (seconds * 1000.0).round() / 1000.0,
                beats: Some(r1(beats)),
                bars: Some(r1(beats / 4.0)),
            }
        }
        None => Found {
            file: file.into(),
            bpm: None,
            confidence: 0.0,
            alternatives: Vec::new(),
            seconds: (seconds * 1000.0).round() / 1000.0,
            beats: None,
            bars: None,
        },
    }
}

pub fn markdown(rows: &[Found]) -> String {
    let mut s = String::from("| File | BPM | Confidence | Also | Bars |\n|---|---|---|---|---|\n");
    for r in rows {
        let alt: Vec<String> = r.alternatives.iter().map(|b| b.to_string()).collect();
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            r.file,
            r.bpm.map_or("-".into(), |b| b.to_string()),
            r.confidence,
            alt.join(", "),
            r.bars.map_or("-".into(), |b| b.to_string())
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clicks at `bpm` for `secs`.
    fn clicks(bpm: f64, secs: f64) -> Stereo {
        let sr = 48_000;
        let n = (secs * sr as f64) as usize;
        let every = (60.0 / bpm * sr as f64) as usize;
        let v: Vec<f32> = (0..n)
            .map(|i| {
                let k = i % every;
                if k < 400 {
                    (1.0 - k as f32 / 400.0) * ((i as f32) * 0.3).sin()
                } else {
                    0.0
                }
            })
            .collect();
        Stereo {
            sample_rate: sr,
            left: v.clone(),
            right: v,
        }
    }

    #[test]
    fn a_click_track_reads_at_its_tempo() {
        let f = detect("clicks", &clicks(128.0, 8.0), 70.0, 180.0);
        let bpm = f.bpm.unwrap();
        assert!((bpm - 128.0).abs() < 1.0, "{f:?}");
        assert!((f.bars.unwrap() - 8.0 * 128.0 / 240.0).abs() < 0.3);
    }
}
