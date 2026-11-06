//! A tempo estimate from audio, for agents that cannot tap along: a WAV file (a loop or a
//! sample about to be imported), an audio clip in the project, or one track rendered alone.
//!
//! The estimate is the classic onset-autocorrelation one: a log-energy novelty curve at ~5 ms
//! hops, autocorrelated over the lags of `min_bpm..max_bpm`, each lag scored together with its
//! double (so a beat that also has accents every two beats wins over its own eighth notes), and
//! refined to a fraction of a hop by a parabola through the peak.

use super::hints::isolate;
use super::render::SAMPLE_RATE;
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{ClipContent, Project, Source};
use studio_engine::Stereo;

/// Novelty-curve hop, in seconds.
const HOP_SECONDS: f64 = 0.005;
/// Shortest audio worth estimating, in seconds.
const MIN_SECONDS: f64 = 1.5;
/// Longest stretch analysed (the start of longer audio), in seconds.
const MAX_SECONDS: f64 = 60.0;

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "tempo_hint",
        description: "Estimate the tempo (BPM) of audio, from the audio itself: a WAV `path` (absolute or under the data directory), an audio `clip` (id or name) in the project, or a `track` (id or name) rendered alone (its effects and fader included). Give exactly one. Searches `min_bpm`..`max_bpm` (default 70..180). Answers `bpm` (0.1 resolution), `confidence` 0..1 (below ~0.3 there is no clear pulse), `alternatives` (other likely tempos, often half or double), `beats` and `bars` the audio spans at that tempo, and against the project's tempo `project_bpm` and `stretch` (project_bpm / bpm: the speed factor that makes the audio fit; near 0.5 or 2 means it fits at half or double time). Example: {\"path\": \"samples/break.wav\"}. Nothing in the project changes.",
        input_schema: || json!({ "type": "object", "properties": {
            "path": { "type": "string", "description": "WAV file: absolute or relative to the data directory" },
            "clip": { "type": ["integer", "string"], "description": "Audio clip id or name" },
            "track": { "type": ["integer", "string"], "description": "Track id or name, rendered alone" },
            "min_bpm": { "type": "number", "description": "Slowest tempo considered, default 70" },
            "max_bpm": { "type": "number", "description": "Fastest tempo considered, default 180" },
        } }),
        call: tempo_hint,
    }]
}

/// What a tempo estimate found.
#[derive(Debug, Clone, PartialEq)]
pub struct Estimate {
    pub bpm: f64,
    /// 0..1: how much the winning lag stands out of the novelty curve's autocorrelation.
    pub confidence: f64,
    /// Other tempos with a strong score, best first.
    pub alternatives: Vec<f64>,
}

/// Mono log-energy novelty, one value per hop (half-wave rectified differences).
fn novelty(audio: &Stereo) -> (Vec<f64>, f64) {
    let sr = audio.sample_rate.max(1) as f64;
    let hop = ((HOP_SECONDS * sr).round() as usize).max(1);
    let frames = audio.left.len().min(audio.right.len());
    let frames = frames.min((MAX_SECONDS * sr) as usize);
    let mut energy = Vec::with_capacity(frames / hop + 1);
    let mut i = 0;
    while i + hop <= frames {
        let e: f64 = (i..i + hop)
            .map(|j| {
                let m = 0.5 * (audio.left[j] as f64 + audio.right[j] as f64);
                m * m
            })
            .sum::<f64>()
            / hop as f64;
        energy.push((e + 1e-10).log10());
        i += hop;
    }
    let mut nov: Vec<f64> = energy.windows(2).map(|w| (w[1] - w[0]).max(0.0)).collect();
    // Remove the mean so silence and steady tones do not autocorrelate.
    let mean = nov.iter().sum::<f64>() / nov.len().max(1) as f64;
    for x in &mut nov {
        *x -= mean;
    }
    (nov, hop as f64 / sr)
}

/// Estimates the tempo of `audio` within `min_bpm..max_bpm`; `None` when it is too short or has
/// no onsets at all.
pub fn estimate(audio: &Stereo, min_bpm: f64, max_bpm: f64) -> Option<Estimate> {
    if audio.seconds() < MIN_SECONDS {
        return None;
    }
    let (nov, hop_s) = novelty(audio);
    let n = nov.len();
    let energy0: f64 = nov.iter().map(|x| x * x).sum();
    if energy0 < 1e-9 {
        return None;
    }
    let lag_of = |bpm: f64| 60.0 / bpm / hop_s;
    let lo = lag_of(max_bpm).floor().max(1.0) as usize;
    let hi = (lag_of(min_bpm).ceil() as usize).min(n / 2);
    if lo >= hi {
        return None;
    }
    // Normalised autocorrelation up to twice the longest lag (for the double-lag support).
    let max_lag = (2 * hi + 2).min(n - 1);
    let ac: Vec<f64> = (0..=max_lag)
        .map(|l| {
            let s: f64 = (0..n - l).map(|i| nov[i] * nov[i + l]).sum();
            s / (n - l) as f64 * n as f64 / energy0
        })
        .collect();
    let score = |l: usize| ac[l] + 0.5 * ac.get(2 * l).copied().unwrap_or(0.0);
    let scores: Vec<(usize, f64)> = (lo..=hi).map(|l| (l, score(l))).collect();
    // Local maxima, best first.
    let mut peaks: Vec<(usize, f64)> = scores
        .iter()
        .enumerate()
        .filter(|(i, (_, s))| {
            let left = i.checked_sub(1).map_or(f64::MIN, |j| scores[j].1);
            let right = scores.get(i + 1).map_or(f64::MIN, |x| x.1);
            *s >= left && *s >= right && *s > 0.0
        })
        .map(|(_, &p)| p)
        .collect();
    peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
    let &(best, best_score) = peaks.first()?;
    // Sub-hop refinement: a parabola through the peak and its neighbours.
    let refined = if best > lo && best < hi {
        let (a, b, c) = (score(best - 1), best_score, score(best + 1));
        let d = a - 2.0 * b + c;
        if d.abs() > 1e-12 {
            best as f64 + (0.5 * (a - c) / d).clamp(-0.5, 0.5)
        } else {
            best as f64
        }
    } else {
        best as f64
    };
    let bpm_of = |lag: f64| 60.0 / (lag * hop_s);
    let round = |x: f64| (x * 10.0).round() / 10.0;
    let bpm = round(bpm_of(refined));
    let mean = scores.iter().map(|s| s.1.max(0.0)).sum::<f64>() / scores.len() as f64;
    let confidence = if best_score > 0.0 {
        ((best_score - mean) / best_score).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut alternatives: Vec<f64> = Vec::new();
    for &(l, s) in peaks.iter().skip(1) {
        if s < 0.5 * best_score || alternatives.len() == 3 {
            break;
        }
        let alt = round(bpm_of(l as f64));
        let distinct = |x: f64| (x - alt).abs() > 0.03 * alt;
        if distinct(bpm) && alternatives.iter().all(|&a| distinct(a)) {
            alternatives.push(alt);
        }
    }
    Some(Estimate {
        bpm,
        confidence: (confidence * 100.0).round() / 100.0,
        alternatives,
    })
}

/// A path argument: absolute as given, else under the data directory.
fn resolve_path(data_dir: &Path, p: &str) -> PathBuf {
    let p = Path::new(p.trim());
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        data_dir.join(p)
    }
}

fn read_wav(path: &Path) -> Result<Stereo, String> {
    studio_engine::wav::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// The audio to estimate and a description of where it came from.
fn source_audio(ctx: &Ctx, p: &Project, a: &Value) -> Result<(Stereo, Value), String> {
    let given = ["path", "clip", "track"]
        .iter()
        .filter(|k| a.get(**k).is_some_and(|v| !v.is_null()))
        .count();
    if given != 1 {
        return Err("give exactly one of `path`, `clip` or `track`".into());
    }
    if let Some(path) = args::opt_str(a, "path")? {
        if path.trim().is_empty() {
            return Err("`path` is empty".into());
        }
        let path = resolve_path(&ctx.data_dir, path);
        let audio = read_wav(&path)?;
        return Ok((audio, json!({ "path": path })));
    }
    if a.get("clip").is_some() {
        let id = resolve::clip_arg(p, a, "clip")?;
        let clip = p.clip(id).ok_or("no such clip")?;
        let ClipContent::Audio { source, .. } = &clip.content else {
            return Err(format!(
                "clip {id} holds notes, not audio: its tempo is the project's ({} bpm)",
                p.tempo_bpm
            ));
        };
        let path = resolve_path(&ctx.data_dir, source);
        let audio = read_wav(&path)?;
        return Ok((audio, json!({ "clip": id, "path": path })));
    }
    let id = resolve::track_arg(p, a, "track")?;
    let alone = isolate(p, id, true, true, false);
    let audio = studio_engine::render(&alone, SAMPLE_RATE, 0.0, None);
    let name = p.track(id).map(|t| t.name.clone()).unwrap_or_default();
    Ok((audio, json!({ "track": { "id": id, "name": name } })))
}

fn tempo_hint(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let min_bpm = args::in_range("min_bpm", args::f64_or(a, "min_bpm", 70.0)?, 20.0, 400.0)?;
    let max_bpm = args::in_range("max_bpm", args::f64_or(a, "max_bpm", 180.0)?, 20.0, 400.0)?;
    if max_bpm < min_bpm * 1.1 {
        return Err(format!(
            "max_bpm ({max_bpm}) must be at least 10% above min_bpm ({min_bpm})"
        ));
    }
    let p = ctx.session.project();
    let (audio, source) = source_audio(ctx, p, a)?;
    let seconds = audio.seconds();
    let project_bpm = p.tempo_bpm;
    let bpb = crate::notation::beats_per_bar(p.time_signature);
    let mut out = json!({
        "source": source,
        "seconds": (seconds * 100.0).round() / 100.0,
        "project_bpm": project_bpm,
    });
    match estimate(&audio, min_bpm, max_bpm) {
        Some(e) => {
            let beats = seconds * e.bpm / 60.0;
            out["bpm"] = json!(e.bpm);
            out["confidence"] = json!(e.confidence);
            out["alternatives"] = json!(e.alternatives);
            out["beats"] = json!((beats * 100.0).round() / 100.0);
            out["bars"] = json!((beats / bpb * 100.0).round() / 100.0);
            out["stretch"] = json!((project_bpm / e.bpm * 1000.0).round() / 1000.0);
        }
        None => {
            out["bpm"] = Value::Null;
            out["confidence"] = json!(0.0);
            out["note"] = json!(if seconds < MIN_SECONDS {
                "too short to estimate a tempo (under 1.5 s)"
            } else {
                "no onsets: silent or steady audio"
            });
        }
    }
    let actor = ctx.actor.clone();
    let detail = json!({ "tool": "tempo_hint", "source": out["source"], "bpm": out["bpm"] });
    ctx.session
        .note_event(&actor, Source::Mcp, "analysis", detail);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Studio;

    /// Decaying noise bursts every beat at `bpm`, accented on the first of every four.
    fn clicks(bpm: f64, seconds: f64) -> Stereo {
        let sr = 48_000usize;
        let n = (seconds * sr as f64) as usize;
        let period = 60.0 / bpm * sr as f64;
        let mut seed = 1u32;
        let mut left = vec![0.0f32; n];
        let mut beat = 0usize;
        loop {
            let start = (beat as f64 * period) as usize;
            if start >= n {
                break;
            }
            let gain = if beat % 4 == 0 { 0.9 } else { 0.5 };
            for (k, x) in left[start..(start + 2400).min(n)].iter_mut().enumerate() {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 9) as f32 / (1u32 << 23) as f32 * 2.0 - 1.0;
                *x = gain * noise * (-(k as f32) / 300.0).exp();
            }
            beat += 1;
        }
        Stereo {
            sample_rate: sr as u32,
            right: left.clone(),
            left,
        }
    }

    #[test]
    fn finds_the_tempo_of_click_tracks() {
        let near = |a: f64, b: f64| (a - b).abs() < 1.0;
        for bpm in [90.0, 124.0, 140.0] {
            let e = estimate(&clicks(bpm, 8.0), 70.0, 180.0).unwrap();
            assert!(near(e.bpm, bpm), "{bpm}: {e:?}");
            assert!(e.confidence > 0.3, "{bpm}: {e:?}");
        }
        // Fast tempos with accents every bar can read at half time: then the real tempo is the
        // first alternative.
        let e = estimate(&clicks(174.0, 8.0), 70.0, 180.0).unwrap();
        assert!(
            near(e.bpm, 174.0) || (near(e.bpm, 87.0) && near(e.alternatives[0], 174.0)),
            "{e:?}"
        );
        // Outside the range, the same pulse is found at double or half time.
        let e = estimate(&clicks(60.0, 8.0), 100.0, 200.0).unwrap();
        assert!((e.bpm - 120.0).abs() < 1.5, "{e:?}");
    }

    #[test]
    fn silence_and_short_audio_have_no_tempo() {
        let silent = Stereo {
            sample_rate: 48_000,
            left: vec![0.0; 96_000],
            right: vec![0.0; 96_000],
        };
        assert_eq!(estimate(&silent, 70.0, 180.0), None);
        assert_eq!(estimate(&clicks(120.0, 1.0), 70.0, 180.0), None);
    }

    #[test]
    fn tempo_hint_reads_a_wav_and_compares_with_the_project() {
        let mut s = Studio::new();
        std::fs::create_dir_all(&s.data_dir).unwrap();
        studio_engine::wav::write(&s.data_dir.join("loop.wav"), &clicks(100.0, 6.0)).unwrap();
        let r = s.ok("tempo_hint", json!({ "path": "loop.wav" }));
        assert!((r["bpm"].as_f64().unwrap() - 100.0).abs() < 1.0, "{r}");
        assert_eq!(r["project_bpm"], 120.0);
        let stretch = r["stretch"].as_f64().unwrap();
        assert!((stretch - 1.2).abs() < 0.02, "{r}");
        assert!((r["bars"].as_f64().unwrap() - 2.5).abs() < 0.1, "{r}");

        assert!(s.call("tempo_hint", json!({})).is_err());
        assert!(s
            .call("tempo_hint", json!({ "path": "loop.wav", "track": 1 }))
            .is_err());
        assert!(s
            .call("tempo_hint", json!({ "path": "missing.wav" }))
            .is_err());
        assert!(s
            .call(
                "tempo_hint",
                json!({ "path": "loop.wav", "min_bpm": 120, "max_bpm": 100 })
            )
            .is_err());
    }

    #[test]
    fn tempo_hint_renders_a_track() {
        let mut s = Studio::new();
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "set_tempo", "bpm": 132.0 }] }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Drums", "instrument": "drums", "grid": { "kick": "x...x...x...x...x...x...x...x..." } }),
        );
        let r = s.ok("tempo_hint", json!({ "track": "Drums" }));
        assert!((r["bpm"].as_f64().unwrap() - 132.0).abs() < 1.5, "{r}");
        assert!((r["stretch"].as_f64().unwrap() - 1.0).abs() < 0.02, "{r}");
    }
}
