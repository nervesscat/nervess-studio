//! `nervess compare`: two files (or projects) side by side: loudness, peaks, range, width and
//! the band spectrum, with the differences B minus A, so a change or a reference is a number.

use crate::analyse::Report;
use serde_json::{json, Value};
use std::fmt::Write;

fn d(a: Option<f32>, b: Option<f32>) -> Option<f32> {
    a.zip(b).map(|(a, b)| ((b - a) * 10.0).round() / 10.0)
}

pub fn compare(a: &Report, b: &Report) -> Value {
    let bands: Vec<Value> = a
        .spectrum
        .iter()
        .zip(&b.spectrum)
        .map(|(x, y)| {
            json!({
                "band": x.name,
                "a_db": x.rms_db,
                "b_db": y.rms_db,
                // Against each file's own loudest band: the tonal balance, level aside.
                "balance_delta_db": ((y.rel_db - x.rel_db) * 10.0).round() / 10.0,
            })
        })
        .collect();
    json!({
        "a": a.file,
        "b": b.file,
        "loudness_delta_lu": d(a.loudness_lufs, b.loudness_lufs),
        "true_peak_delta_db": d(Some(a.true_peak_db), Some(b.true_peak_db)),
        "loudness_range_delta_lu": d(a.loudness_range_lu, b.loudness_range_lu),
        "plr_delta_db": d(a.plr_db, b.plr_db),
        "correlation_delta": d(Some(a.stereo_correlation), Some(b.stereo_correlation)),
        "seconds": [a.seconds, b.seconds],
        "bands": bands,
        "summary": summary(a, b),
    })
}

/// Plain sentences on the differences that matter (more than about 1 dB or LU).
fn summary(a: &Report, b: &Report) -> Vec<String> {
    let mut s = Vec::new();
    if let Some(x) = d(a.loudness_lufs, b.loudness_lufs).filter(|x| x.abs() >= 1.0) {
        s.push(format!(
            "B is {:.1} LU {} than A",
            x.abs(),
            if x > 0.0 { "louder" } else { "quieter" }
        ));
    }
    if let Some(x) = d(a.loudness_range_lu, b.loudness_range_lu).filter(|x| x.abs() >= 1.0) {
        s.push(format!(
            "B is {} ({:+.1} LU of loudness range)",
            if x < 0.0 {
                "more compressed"
            } else {
                "more dynamic"
            },
            x
        ));
    }
    for (x, y) in a.spectrum.iter().zip(&b.spectrum) {
        let delta = y.rel_db - x.rel_db;
        if delta.abs() >= 2.0 {
            s.push(format!(
                "B has {:.1} dB {} {} against its loudest band",
                delta.abs(),
                if delta > 0.0 { "more" } else { "less" },
                x.name.replace('_', " ")
            ));
        }
    }
    let w = b.stereo_correlation - a.stereo_correlation;
    if w.abs() >= 0.15 {
        s.push(format!(
            "B is {} (correlation {:+.2})",
            if w < 0.0 { "wider" } else { "narrower" },
            w
        ));
    }
    if s.is_empty() {
        s.push("No difference over 1 dB in level, range or balance".into());
    }
    s
}

pub fn markdown(v: &Value) -> String {
    let mut s = format!(
        "A: {}\nB: {}\n\n",
        v["a"].as_str().unwrap_or(""),
        v["b"].as_str().unwrap_or("")
    );
    for line in v["summary"].as_array().into_iter().flatten() {
        let _ = writeln!(s, "- {}", line.as_str().unwrap_or(""));
    }
    s.push_str("\n| Band | A dB | B dB | Balance B-A |\n|---|---|---|---|\n");
    for b in v["bands"].as_array().into_iter().flatten() {
        let _ = writeln!(
            s,
            "| {} | {} | {} | {:+} |",
            b["band"].as_str().unwrap_or(""),
            b["a_db"],
            b["b_db"],
            b["balance_delta_db"].as_f64().unwrap_or(0.0)
        );
    }
    let num = |k: &str| v[k].as_f64().map_or("-".into(), |x| format!("{x:+}"));
    let _ = writeln!(
        s,
        "\nLoudness {} LU, true peak {} dB, range {} LU, correlation {}",
        num("loudness_delta_lu"),
        num("true_peak_delta_db"),
        num("loudness_range_delta_lu"),
        num("correlation_delta")
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_engine::Stereo;

    fn tone(hz: f32, amp: f32) -> Stereo {
        let v: Vec<f32> = (0..48_000)
            .map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin())
            .collect();
        Stereo {
            sample_rate: 48_000,
            left: v.clone(),
            right: v,
        }
    }

    #[test]
    fn a_louder_copy_reads_as_louder_with_the_same_balance() {
        let a = crate::analyse::analyse("a", &tone(1000.0, 0.1)).unwrap();
        let b = crate::analyse::analyse("b", &tone(1000.0, 0.4)).unwrap();
        let v = compare(&a, &b);
        let l = v["loudness_delta_lu"].as_f64().unwrap();
        assert!((l - 12.0).abs() < 0.5, "{v}");
        let s = v["summary"].to_string();
        assert!(s.contains("louder"), "{s}");
        assert!(!s.contains("against its loudest band"), "{s}");
    }
}
