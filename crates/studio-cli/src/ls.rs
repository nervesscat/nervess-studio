//! `nervess ls`: the projects under a folder, with tempo, length, tracks and the devices they
//! use, optionally only those using a device kind (or namespace, e.g. `fx.hall`, `clap:`).

use serde::Serialize;
use std::path::{Path, PathBuf};
use studio_core::Project;

#[derive(Debug, Serialize)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub tempo_bpm: f64,
    pub length_seconds: f64,
    pub tracks: usize,
    /// Every device kind used, sorted, once each.
    pub devices: Vec<String>,
    /// Seconds since the Unix epoch when the file was last written.
    pub modified: Option<u64>,
}

/// Project files under `dir` (by extension), at most `depth` folders down, sorted by path.
pub fn find(dir: &Path, depth: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((d, level)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let hidden = p
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'));
            if hidden {
                continue;
            }
            if p.is_dir() {
                if level < depth {
                    stack.push((p, level + 1));
                }
            } else if p
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case(studio_files::project::EXTENSION))
            {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

pub fn devices(p: &Project) -> Vec<String> {
    let mut v: Vec<String> = p
        .tracks
        .iter()
        .flat_map(|t| t.instrument.iter().chain(&t.bus.effects))
        .chain(&p.master.effects)
        .map(|d| d.kind.clone())
        .collect();
    v.sort();
    v.dedup();
    v
}

pub fn entry(path: &Path, p: &Project) -> Entry {
    Entry {
        path: path.to_path_buf(),
        name: p.name.clone(),
        tempo_bpm: p.tempo_bpm,
        length_seconds: (p.beats_to_seconds(p.length_beats()) * 10.0).round() / 10.0,
        tracks: p.tracks.len(),
        devices: devices(p),
        modified: std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs()),
    }
}

/// Whether a project uses `want`: a kind exactly, or a namespace prefix (`fx`, `synth.`, `clap:`).
pub fn uses(e: &Entry, want: &str) -> bool {
    e.devices.iter().any(|k| {
        k == want
            || (want.ends_with(['.', ':']) && k.starts_with(want))
            || k.strip_prefix(want)
                .is_some_and(|rest| rest.starts_with(['.', ':']))
    })
}

fn clock(seconds: f64) -> String {
    let m = (seconds / 60.0).floor();
    format!("{}:{:02}", m as u64, (seconds - m * 60.0).round() as u64)
}

pub fn markdown(rows: &[Entry], skipped: &[(PathBuf, String)]) -> String {
    let mut s = String::from(
        "| Project | Name | BPM | Length | Tracks | Devices |\n|---|---|---|---|---|---|\n",
    );
    for e in rows {
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} |\n",
            e.path.display(),
            e.name,
            e.tempo_bpm,
            clock(e.length_seconds),
            e.tracks,
            e.devices.join(", ")
        ));
    }
    for (p, why) in skipped {
        s.push_str(&format!(
            "\nNot a readable project: {} ({why})",
            p.display()
        ));
    }
    if !skipped.is_empty() {
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(devices: &[&str]) -> Entry {
        Entry {
            path: "x".into(),
            name: "x".into(),
            tempo_bpm: 120.0,
            length_seconds: 0.0,
            tracks: 0,
            devices: devices.iter().map(|d| d.to_string()).collect(),
            modified: None,
        }
    }

    #[test]
    fn device_filters_match_kinds_and_namespaces() {
        let x = e(&["fx.hall", "synth.dx", "clap:com.u-he.diva"]);
        assert!(uses(&x, "fx.hall"));
        assert!(uses(&x, "fx"));
        assert!(uses(&x, "clap:"));
        assert!(uses(&x, "clap"));
        assert!(!uses(&x, "fx.hal"));
        assert!(!uses(&x, "synth.poly"));
    }
}
