//! Delivery checks on an analysis (`nervess analyze --lufs -14 --max-true-peak -1 --no-clip`):
//! each check passes or fails with the measured value, and any failure makes the run exit 1.

use crate::analyse::Report;
use serde::Serialize;
use std::fmt::Write;

#[derive(Debug, Clone, Default)]
pub struct Spec {
    /// Integrated loudness target and how far from it is allowed (LU).
    pub lufs: Option<f32>,
    pub tolerance: f32,
    pub max_true_peak: Option<f32>,
    pub no_clip: bool,
}

impl Spec {
    pub fn is_empty(&self) -> bool {
        self.lufs.is_none() && self.max_true_peak.is_none() && !self.no_clip
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub check: &'static str,
    pub pass: bool,
    pub detail: String,
}

pub fn check(r: &Report, spec: &Spec) -> Vec<Check> {
    let mut out = Vec::new();
    if let Some(target) = spec.lufs {
        let (pass, detail) = match r.loudness_lufs {
            Some(l) => (
                (l - target).abs() <= spec.tolerance + 1e-3,
                format!("{l} LUFS (target {target} ± {})", spec.tolerance),
            ),
            None => (false, "silent: no loudness".into()),
        };
        out.push(Check {
            check: "loudness",
            pass,
            detail,
        });
    }
    if let Some(max) = spec.max_true_peak {
        out.push(Check {
            check: "true_peak",
            pass: r.true_peak_db <= max + 1e-3,
            detail: format!("{} dBTP (max {max})", r.true_peak_db),
        });
    }
    if spec.no_clip {
        out.push(Check {
            check: "clipping",
            pass: r.clipped_samples == 0,
            detail: format!("{} clipped samples", r.clipped_samples),
        });
    }
    out
}

/// One row per file: the headline numbers and, with checks, the verdict.
pub fn table(rows: &[(Report, Vec<Check>)]) -> String {
    let with_checks = rows.iter().any(|(_, c)| !c.is_empty());
    let mut s = String::from("| File | LUFS | LRA | True peak | Peak | Clipped |");
    s.push_str(if with_checks { " Result |\n" } else { "\n" });
    s.push_str("|---|---|---|---|---|---|");
    s.push_str(if with_checks { "---|\n" } else { "\n" });
    let opt = |v: Option<f32>| v.map_or("-".to_string(), |v| v.to_string());
    for (r, checks) in rows {
        let _ = write!(
            s,
            "| {} | {} | {} | {} | {} | {} |",
            r.file,
            opt(r.loudness_lufs),
            opt(r.loudness_range_lu),
            r.true_peak_db,
            r.peak_db,
            r.clipped_samples
        );
        if with_checks {
            let failed: Vec<_> = checks.iter().filter(|c| !c.pass).collect();
            if failed.is_empty() {
                s.push_str(" pass |");
            } else {
                let why: Vec<_> = failed
                    .iter()
                    .map(|c| format!("{}: {}", c.check, c.detail))
                    .collect();
                let _ = write!(s, " FAIL ({}) |", why.join("; "));
            }
        }
        s.push('\n');
    }
    s
}
