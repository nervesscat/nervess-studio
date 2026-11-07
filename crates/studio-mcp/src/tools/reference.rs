//! Mixing against a reference track: import a WAV, measure it like the mix (loudness, tonal
//! balance by band, stereo width, dynamics) and say concretely what to change to get closer.
//!
//! The measurements here ([`Profile`]) are shared with the mix doctor in `mixfix.rs`. Nothing in
//! the project changes: the mix is rendered offline from a clone.

use super::analysis::{db, lufs, DOMINANT_WITHIN_DB};
use super::render::{range, SAMPLE_RATE};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{Id, Project, Source, TrackKind};
use studio_engine::analysis::{analyze, dominant_bands, rms_envelope, spectrum_bands, Band, BANDS};
use studio_engine::Stereo;

/// Where imported references are kept, under the data directory.
const REFERENCES_DIR: &str = "references";
/// Differences smaller than this (dB) are not worth a suggestion.
const BAND_TOLERANCE_DB: f32 = 1.5;
const LOUDNESS_TOLERANCE_LU: f32 = 1.0;
const WIDTH_TOLERANCE_DB: f32 = 3.0;
const DYNAMICS_TOLERANCE_DB: f32 = 2.0;
/// Width (side relative to mid, dB) reported for a mono signal.
const MONO_WIDTH_DB: f32 = -60.0;
/// Longest reference measured (s): a whole album side is not a reference.
const MAX_REFERENCE_SECONDS: f64 = 900.0;

/// Centre frequency (Hz) of each of [`BANDS`], for EQ suggestions.
pub(crate) fn band_centre(name: &str) -> f32 {
    match name {
        "sub" => 45.0,
        "bass" => 120.0,
        "low_mid" => 350.0,
        "mid" => 1000.0,
        "high_mid" => 3500.0,
        _ => 10_000.0,
    }
}

/// What the measurements of one piece of audio say about it.
#[derive(Debug, Clone)]
pub(crate) struct Profile {
    pub seconds: f64,
    pub peak_db: f32,
    pub rms_db: f32,
    pub loudness_lufs: Option<f32>,
    pub clipped_samples: usize,
    /// Peak to RMS: how much the transients stick out (dB).
    pub crest_db: f32,
    /// Spread of the 1 s RMS windows that carry music (95th minus 10th percentile, dB): how much
    /// the level moves between quiet and loud parts.
    pub range_db: f32,
    pub correlation: f32,
    /// Side relative to mid energy (dB): -60 is mono, 0 is as much side as mid.
    pub width_db: f32,
    /// [`Profile::width_db`] in three regions: low (sub+bass), mid (low_mid+mid), high (high_mid+air).
    pub width_by_region: [(&'static str, f32); 3],
    pub bands: Vec<Band>,
}

impl Profile {
    pub fn measure(a: &Stereo) -> Profile {
        let an = analyze(a);
        let bands = spectrum_bands(a);
        let m: Vec<f32> = a
            .left
            .iter()
            .zip(&a.right)
            .map(|(l, r)| (l + r) * 0.5)
            .collect();
        let side: Vec<f32> = a
            .left
            .iter()
            .zip(&a.right)
            .map(|(l, r)| (l - r) * 0.5)
            .collect();
        let mid = Stereo {
            sample_rate: a.sample_rate,
            left: m.clone(),
            right: m,
        };
        let side = Stereo {
            sample_rate: a.sample_rate,
            left: side.clone(),
            right: side,
        };
        let power = |s: &[f32]| s.iter().map(|&x| (x * x) as f64).sum::<f64>();
        let width_db = ratio_db(power(&side.left), power(&mid.left));
        let (mb, sb) = (spectrum_bands(&mid), spectrum_bands(&side));
        let region = |names: [&str; 2]| {
            let p = |bands: &[Band]| {
                bands
                    .iter()
                    .filter(|b| names.contains(&b.name))
                    .map(|b| 10f64.powf(b.rms_db as f64 / 10.0))
                    .sum::<f64>()
            };
            ratio_db(p(&sb), p(&mb))
        };
        Profile {
            seconds: an.seconds,
            peak_db: an.peak_db,
            rms_db: an.rms_db,
            loudness_lufs: an.loudness_lufs,
            clipped_samples: an.clipped_samples,
            crest_db: (an.peak_db - an.rms_db).max(0.0),
            range_db: level_range(a),
            correlation: an.stereo_correlation,
            width_db,
            width_by_region: [
                ("low", region(["sub", "bass"])),
                ("mid", region(["low_mid", "mid"])),
                ("high", region(["high_mid", "air"])),
            ],
            bands,
        }
    }

    /// The level each band sits at relative to the whole (band RMS minus overall RMS, dB): the
    /// tonal balance, independent of how loud the audio is.
    pub fn balance(&self) -> Vec<(&'static str, f32)> {
        self.bands
            .iter()
            .map(|b| (b.name, (b.rms_db - self.rms_db).max(-60.0)))
            .collect()
    }

    pub fn to_json(&self) -> Value {
        json!({
            "seconds": (self.seconds * 10.0).round() / 10.0,
            "loudness_lufs": lufs(self.loudness_lufs),
            "peak_db": db(self.peak_db),
            "rms_db": db(self.rms_db),
            "clipped_samples": self.clipped_samples,
            "dynamics": { "crest_db": db(self.crest_db), "range_db": db(self.range_db) },
            "stereo": {
                "correlation": (self.correlation as f64 * 100.0).round() / 100.0,
                "width_db": db(self.width_db),
                "width_by_region": self.width_by_region.iter()
                    .map(|(n, w)| ((*n).to_string(), json!(db(*w))))
                    .collect::<serde_json::Map<_, _>>(),
            },
            "balance_db": self.balance().iter()
                .map(|(n, d)| ((*n).to_string(), json!(db(*d))))
                .collect::<serde_json::Map<_, _>>(),
        })
    }
}

/// `a` relative to `b` in dB within ±60: silence of `a` reads as mono, silence of `b` as all side.
fn ratio_db(a: f64, b: f64) -> f32 {
    if a <= 1e-18 {
        return MONO_WIDTH_DB;
    }
    if b <= 1e-18 {
        return -MONO_WIDTH_DB;
    }
    ((10.0 * (a / b).log10()) as f32).clamp(MONO_WIDTH_DB, -MONO_WIDTH_DB)
}

/// 95th minus 10th percentile of the 1 s RMS windows within 40 dB of the loudest one.
fn level_range(a: &Stereo) -> f32 {
    let mut w = rms_envelope(a, a.sample_rate as usize);
    let Some(top) = w.iter().cloned().reduce(f32::max) else {
        return 0.0;
    };
    w.retain(|&x| x > top - 40.0 && x > -100.0);
    if w.len() < 2 {
        return 0.0;
    }
    w.sort_by(f32::total_cmp);
    let at = |q: f32| w[((w.len() - 1) as f32 * q).round() as usize];
    at(0.95) - at(0.10)
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "compare_to_reference",
            description: "Mix against a reference: import a reference WAV (`path`, absolute or under the data directory; it is copied to <data>/references, so later calls can give just its file name), measure it and the current mix (rendered offline, or a range of it) the same way, and compare: integrated loudness (LUFS) and peak, tonal balance per band (sub 20-60 Hz, bass 60-250, low_mid 250-500, mid 500-2k, high_mid 2k-6k, air 6k-20k; each band relative to the whole, so loudness does not skew it), stereo width (correlation and side-vs-mid in dB, overall and for low/mid/high) and dynamics (crest factor and the spread between quiet and loud seconds). `suggestions` lists concrete moves, biggest first, each with the measured difference and, for tonal ones, the tracks that carry that band. Measure the same part of both: `ref_from_seconds`/`ref_seconds` pick a section of the reference (e.g. its chorus) to set against `from_beats`/`seconds` of the mix. Nothing in the project changes.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "Reference WAV: absolute, under the data directory, or the file name of one imported before" },
                "from_beats": { "type": "number", "description": "Where the mix starts, default 0" },
                "seconds": { "type": "number", "description": "How much of the mix; default to the end plus a 2 s tail" },
                "ref_from_seconds": { "type": "number", "description": "Where the reference starts, default 0" },
                "ref_seconds": { "type": "number", "description": "How much of the reference, default all of it" },
                "tracks": { "type": "boolean", "description": "Name the tracks behind each tonal suggestion (one render per track), default true" },
            }, "required": ["path"] }),
            call: compare_to_reference,
        },
        Tool {
            name: "list_references",
            description: "The reference WAVs imported so far (in <data>/references), with their length and sample rate: pass a `name` to compare_to_reference as its `path`.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: list_references,
        },
    ]
}

fn references_dir(ctx: &Ctx) -> PathBuf {
    std::path::absolute(&ctx.data_dir)
        .unwrap_or_else(|_| ctx.data_dir.clone())
        .join(REFERENCES_DIR)
}

/// The reference file `p` names: absolute, under the data directory, or in `references/`.
fn reference_path(ctx: &Ctx, p: &str) -> Result<PathBuf, String> {
    let p = p.trim();
    if p.is_empty() {
        return Err("`path` is empty: give a reference WAV".into());
    }
    let given = Path::new(p);
    let candidates = if given.is_absolute() {
        vec![given.to_path_buf()]
    } else {
        let data = references_dir(ctx);
        let base = data.parent().map(Path::to_path_buf).unwrap_or_default();
        vec![base.join(given), data.join(given)]
    };
    candidates
        .into_iter()
        .find(|c| c.is_file())
        .ok_or_else(|| format!("no reference WAV at {p}: give an absolute path, a path under the data directory, or a name from list_references"))
}

/// Copies `path` into `references/` (once) and returns where it lives there.
fn import(ctx: &Ctx, path: &Path) -> Result<PathBuf, String> {
    let dir = references_dir(ctx);
    if path.parent() == Some(dir.as_path()) {
        return Ok(path.to_path_buf());
    }
    let name = path
        .file_name()
        .ok_or_else(|| format!("{} is not a file", path.display()))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    let dest = dir.join(name);
    std::fs::copy(path, &dest).map_err(|e| format!("importing {}: {e}", path.display()))?;
    Ok(dest)
}

fn slice_seconds(a: Stereo, from: f64, seconds: Option<f64>) -> Stereo {
    let sr = a.sample_rate as f64;
    let start = ((from.max(0.0) * sr) as usize).min(a.len());
    let len = seconds
        .unwrap_or(MAX_REFERENCE_SECONDS)
        .min(MAX_REFERENCE_SECONDS);
    let end = (start + (len.max(0.0) * sr) as usize).min(a.len());
    Stereo {
        sample_rate: a.sample_rate,
        left: a.left[start..end].to_vec(),
        right: a.right[start..end].to_vec(),
    }
}

/// A clone of `p` in which only `track` (and the groups it sits in) is audible.
pub(crate) fn isolate(p: &Project, track: Id) -> Project {
    let mut keep = vec![track];
    let mut at = p.track(track).and_then(|t| t.group);
    while let Some(g) = at {
        if keep.contains(&g) {
            break;
        }
        keep.push(g);
        at = p.track(g).and_then(|t| t.group);
    }
    let mut p = p.clone();
    for t in &mut p.tracks {
        t.solo = false;
        t.mute = !keep.contains(&t.id);
    }
    p
}

/// The tracks that make sound of their own (instruments and audio), unmuted and audible.
pub(crate) fn sounding_tracks(p: &Project) -> Vec<Id> {
    let any_solo = p.tracks.iter().any(|t| t.solo);
    p.tracks
        .iter()
        .filter(|t| matches!(t.kind, TrackKind::Instrument | TrackKind::Audio))
        .filter(|t| !t.mute && (!any_solo || t.solo))
        .map(|t| t.id)
        .collect()
}

fn name_of(p: &Project, id: Id) -> String {
    p.track(id).map(|t| t.name.clone()).unwrap_or_default()
}

/// One suggestion: how far off it is (for ordering) and what to do.
struct Suggestion {
    weight: f32,
    area: &'static str,
    text: String,
    diff_db: f32,
}

/// The reference the `path`, `ref_from_seconds` and `ref_seconds` arguments pick, imported into
/// `references/`, with where it now lives. Fails for a missing, unreadable or silent one.
pub(crate) fn load_reference(ctx: &Ctx, a: &Value) -> Result<(Stereo, PathBuf), String> {
    let given = args::str(a, "path")?;
    let found = reference_path(ctx, given)?;
    let audio = studio_engine::wav::read(&found)
        .map_err(|e| format!("reading {} as WAV: {e}", found.display()))?;
    let imported = import(ctx, &found)?;
    let ref_from = args::f64_or(a, "ref_from_seconds", 0.0)?.max(0.0);
    let ref_len = args::opt_f64(a, "ref_seconds")?.map(|s| s.clamp(0.1, MAX_REFERENCE_SECONDS));
    let reference = slice_seconds(audio, ref_from, ref_len);
    if reference.is_empty() {
        return Err(format!(
            "the reference has nothing from {ref_from} s (it is shorter)"
        ));
    }
    if studio_engine::analysis::loudness_lufs(&reference).is_none() {
        return Err("the reference is silent in that range".into());
    }
    Ok((reference, imported))
}

fn compare_to_reference(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (reference, imported) = load_reference(ctx, a)?;
    let rp = Profile::measure(&reference);

    let (from, seconds) = range(a)?;
    let per_track = args::bool_or(a, "tracks", true)?;
    let p = ctx.session.project();
    let mix = studio_engine::render(p, SAMPLE_RATE, from, seconds);
    let mp = Profile::measure(&mix);
    if mp.loudness_lufs.is_none() {
        return Err("the mix is silent in that range: nothing to compare".into());
    }
    // Where each track sits, for naming who carries a band.
    let carriers: Vec<(String, Vec<&'static str>)> = if per_track {
        sounding_tracks(p)
            .into_iter()
            .map(|id| {
                let alone =
                    studio_engine::render(&isolate(p, id), SAMPLE_RATE, from, Some(mix.seconds()));
                (
                    name_of(p, id),
                    dominant_bands(&spectrum_bands(&alone), DOMINANT_WITHIN_DB),
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    let carrying = |band: &str| -> Vec<String> {
        carriers
            .iter()
            .filter(|(_, d)| d.contains(&band))
            .map(|(n, _)| n.clone())
            .collect()
    };

    let mut out: Vec<Suggestion> = Vec::new();
    let mut deltas = serde_json::Map::new();

    // Loudness and peak.
    let (ml, rl) = (mp.loudness_lufs.unwrap(), rp.loudness_lufs.unwrap());
    let dl = ml - rl;
    deltas.insert("loudness_lu".into(), json!(db(dl)));
    if dl.abs() > LOUDNESS_TOLERANCE_LU {
        let has_limiter = p
            .master
            .effects
            .iter()
            .any(|d| !d.bypass && matches!(d.kind.as_str(), "fx.limiter" | "fx.clipper"));
        let headroom = -mp.peak_db;
        let text = if dl < 0.0 {
            let need = -dl;
            if need <= headroom - 0.5 {
                format!("The mix is {need:.1} LU quieter than the reference ({ml:.1} vs {rl:.1} LUFS) and has {headroom:.1} dB of peak headroom: raise the master fader about {need:.1} dB.")
            } else if has_limiter {
                format!("The mix is {need:.1} LU quieter than the reference ({ml:.1} vs {rl:.1} LUFS) but peaks at {:.1} dB: drive the master limiter about {need:.1} dB harder (raise its input/gain), keeping its ceiling under -1 dB.", mp.peak_db)
            } else {
                format!("The mix is {need:.1} LU quieter than the reference ({ml:.1} vs {rl:.1} LUFS) but peaks at {:.1} dB: add fx.limiter at the end of the master chain and push about {need:.1} dB into it (ceiling -1 dB) instead of raising the fader.", mp.peak_db)
            }
        } else {
            format!("The mix is {dl:.1} LU louder than the reference ({ml:.1} vs {rl:.1} LUFS): back off the master limiter or fader about {dl:.1} dB; level-match before judging tone, louder always sounds better.")
        };
        out.push(Suggestion {
            weight: dl.abs(),
            area: "loudness",
            text,
            diff_db: dl,
        });
    }
    if mp.clipped_samples > 0 && rp.clipped_samples == 0 {
        out.push(Suggestion {
            weight: 10.0,
            area: "loudness",
            text: format!("The mix clips ({} samples at full scale) and the reference does not: lower the master fader or add a limiter with a -1 dB ceiling.", mp.clipped_samples),
            diff_db: mp.peak_db,
        });
    }

    // Tonal balance, loudness-independent.
    let mut balance = serde_json::Map::new();
    for ((name, m), (_, r)) in mp.balance().into_iter().zip(rp.balance()) {
        let d = m - r;
        balance.insert(
            name.into(),
            json!({ "mix_db": db(m), "reference_db": db(r), "diff_db": db(d) }),
        );
        if d.abs() <= BAND_TOLERANCE_DB || (m < -45.0 && r < -45.0) {
            continue;
        }
        let (lo, hi) = BANDS
            .iter()
            .find(|b| b.0 == name)
            .map(|b| (b.1, b.2))
            .unwrap_or_default();
        let f = band_centre(name);
        let gain = (-d).clamp(-6.0, 6.0);
        let shape = match name {
            "sub" | "bass" => {
                if gain < 0.0 {
                    "low shelf"
                } else {
                    "bell"
                }
            }
            "air" => "high shelf",
            _ => "bell",
        };
        let who = carrying(name);
        let mut text = if d > 0.0 {
            format!("{name} ({lo:.0}-{hi:.0} Hz) is {d:.1} dB heavier than the reference: cut about {:.1} dB with a {shape} near {f:.0} Hz on the master EQ (fx.eq)", -gain)
        } else {
            format!("{name} ({lo:.0}-{hi:.0} Hz) is {:.1} dB lighter than the reference: boost about {gain:.1} dB with a {shape} near {f:.0} Hz on the master EQ (fx.eq)", -d)
        };
        if !who.is_empty() {
            text += &format!(
                ", or {} it at the source: {}",
                if d > 0.0 { "tame" } else { "bring up" },
                who.join(", ")
            );
        } else if d < 0.0 && m < -35.0 {
            text += ": nothing in the mix plays there much, so EQ will not create it; add a part (or a sub/air layer) that does";
        }
        text.push('.');
        out.push(Suggestion {
            weight: d.abs(),
            area: "tone",
            text,
            diff_db: d,
        });
    }

    // Stereo width.
    let dw = mp.width_db - rp.width_db;
    deltas.insert("width_db".into(), json!(db(dw)));
    let mut width = serde_json::Map::new();
    for ((region, m), (_, r)) in mp.width_by_region.iter().zip(rp.width_by_region.iter()) {
        let d = m - r;
        width.insert(
            (*region).into(),
            json!({ "mix_db": db(*m), "reference_db": db(*r), "diff_db": db(d) }),
        );
        if d.abs() <= WIDTH_TOLERANCE_DB {
            continue;
        }
        let text = match (*region, d > 0.0) {
            ("low", true) => format!("The low end is {d:.1} dB wider than the reference: keep bass and kick in the middle (fx.utility bass_mono around 120-150 Hz on the wide tracks or the master); wide lows vanish in mono and on club systems."),
            ("low", false) => format!("The low end is {:.1} dB narrower than the reference; usually fine, the reference may have wide pads reaching low.", -d),
            (r, true) => format!("The {r} range is {d:.1} dB wider than the reference: narrow the widest parts (fx.utility width below 1, less chorus/ensemble), or pan fewer things hard."),
            (r, false) => format!("The {r} range is {:.1} dB narrower than the reference: pan doubled or similar parts apart (e.g. ±0.4-0.7), widen pads with fx.utility width 1.3-1.5, fx.chorus or fx.ensemble, or send more to a stereo reverb.", -d),
        };
        out.push(Suggestion {
            weight: d.abs() * 0.5,
            area: "width",
            text,
            diff_db: d,
        });
    }
    if mp.correlation < 0.0 && rp.correlation >= 0.0 {
        out.push(Suggestion {
            weight: 8.0,
            area: "width",
            text: format!("The mix's stereo correlation is negative ({:.2}; reference {:.2}): something is out of phase and will cancel in mono; find the track with analyse_mix_issues and narrow it or flip one side's phase (fx.utility).", mp.correlation, rp.correlation),
            diff_db: mp.correlation - rp.correlation,
        });
    }

    // Dynamics.
    let dc = mp.crest_db - rp.crest_db;
    let dr = mp.range_db - rp.range_db;
    deltas.insert("crest_db".into(), json!(db(dc)));
    deltas.insert("range_db".into(), json!(db(dr)));
    if dc.abs() > DYNAMICS_TOLERANCE_DB {
        let text = if dc > 0.0 {
            format!("Transients stick out {dc:.1} dB more than the reference (crest {:.1} vs {:.1} dB): glue the mix with gentle bus compression (fx.glue, 2:1, 2-4 dB of reduction) and/or a limiter on the master; on drums, fx.compressor or fx.clipper.", mp.crest_db, rp.crest_db)
        } else {
            format!("The mix is {:.1} dB more squashed than the reference (crest {:.1} vs {:.1} dB): ease off master limiting/compression, or restore punch with fx.transient on the drums.", -dc, mp.crest_db, rp.crest_db)
        };
        out.push(Suggestion {
            weight: dc.abs() * 0.7,
            area: "dynamics",
            text,
            diff_db: dc,
        });
    }
    if dr.abs() > DYNAMICS_TOLERANCE_DB * 2.0 && mp.seconds > 8.0 && rp.seconds > 8.0 {
        let text = if dr > 0.0 {
            format!("Quiet and loud parts are {dr:.1} dB further apart than in the reference: bring up the quiet sections or ride the loud ones down (automate or rebalance per section; analyze_mix lists section loudness).")
        } else {
            format!("Sections differ {:.1} dB less than in the reference: let the verses breathe (pull them down) so the chorus lands.", -dr)
        };
        out.push(Suggestion {
            weight: dr.abs() * 0.3,
            area: "dynamics",
            text,
            diff_db: dr,
        });
    }

    out.sort_by(|x, y| y.weight.total_cmp(&x.weight));
    let close = out.is_empty();
    let reply = json!({
        "reference": {
            "path": imported.display().to_string(),
            "name": imported.file_name().map(|n| n.to_string_lossy().into_owned()),
            "sample_rate": reference.sample_rate,
            "measured": rp.to_json(),
        },
        "mix": mp.to_json(),
        "differences": {
            "summary": Value::Object(deltas),
            "balance": Value::Object(balance),
            "width": Value::Object(width),
        },
        "suggestions": out.iter().map(|s| json!({
            "area": s.area,
            "diff_db": db(s.diff_db),
            "suggestion": s.text,
        })).collect::<Vec<_>>(),
        "verdict": if close {
            "Within tolerance of the reference on loudness, tone, width and dynamics.".to_string()
        } else {
            format!("{} differences worth fixing, biggest first.", out.len())
        },
    });
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({
            "from_beats": from,
            "seconds": mix.seconds(),
            "tool": "compare_to_reference",
            "reference": imported.file_name().map(|n| n.to_string_lossy().into_owned()),
        }),
    );
    Ok(reply)
}

fn list_references(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let dir = references_dir(ctx);
    let mut list: Vec<Value> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let path = e.path();
            let is_wav = path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("wav"));
            if !is_wav {
                continue;
            }
            let info = hound_info(&path);
            list.push(json!({
                "name": path.file_name().map(|n| n.to_string_lossy().into_owned()),
                "path": path.display().to_string(),
                "seconds": info.map(|i| (i.0 * 10.0).round() / 10.0),
                "sample_rate": info.map(|i| i.1),
            }));
        }
    }
    list.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(json!({ "references": list, "dir": dir.display().to_string() }))
}

/// Length (s) and sample rate of a WAV, from its header via a full read only when small.
fn hound_info(path: &Path) -> Option<(f64, u32)> {
    let bytes = std::fs::read(path).ok()?;
    studio_files::samples::probe(&bytes)
        .ok()
        .map(|(sr, _, _, secs)| (secs, sr))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Studio;

    /// A stereo test signal: a sine at `hz` with `amp`, the right channel `right` times the left.
    fn tone(hz: f32, amp: f32, right: f32, seconds: f32) -> Stereo {
        let sr = 48_000u32;
        let n = (seconds * sr as f32) as usize;
        let left: Vec<f32> = (0..n)
            .map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / sr as f32).sin())
            .collect();
        let right = left.iter().map(|x| x * right).collect();
        Stereo {
            sample_rate: sr,
            left,
            right,
        }
    }

    fn write_ref(s: &Studio, name: &str, audio: &Stereo) -> PathBuf {
        std::fs::create_dir_all(&s.data_dir).unwrap();
        let path = s.data_dir.join(name);
        studio_engine::wav::write(&path, audio).unwrap();
        path
    }

    fn studio() -> Studio {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "notes": "C2:4 C2:4" }),
        );
        s
    }

    #[test]
    fn profiles_measure_width_and_balance() {
        let mono = Profile::measure(&tone(1000.0, 0.5, 1.0, 1.0));
        assert!(mono.width_db <= -59.0, "{}", mono.width_db);
        assert!(mono.correlation > 0.99);
        let bal = mono.balance();
        let mid = bal.iter().find(|b| b.0 == "mid").unwrap().1;
        let sub = bal.iter().find(|b| b.0 == "sub").unwrap().1;
        assert!(mid > sub + 20.0, "{bal:?}");
        let anti = Profile::measure(&tone(1000.0, 0.5, -1.0, 1.0));
        assert!(anti.correlation < -0.99);
        assert!(anti.width_db > 30.0, "{}", anti.width_db);
        assert!((mono.crest_db - 3.0).abs() < 0.5, "a sine's crest is 3 dB");
    }

    #[test]
    fn a_quieter_mix_is_told_to_get_louder_and_the_reference_is_imported() {
        let mut s = studio();
        let before = s.project().clone();
        // A loud, bright, wide reference against a quiet, dark, mono bass line.
        let mut r = tone(3000.0, 0.7, 1.0, 3.0);
        let other = tone(4400.0, 0.5, -1.0, 3.0);
        for (x, y) in r.right.iter_mut().zip(&other.right) {
            *x += y;
        }
        for (x, y) in r.left.iter_mut().zip(&other.left) {
            *x += y;
        }
        let path = write_ref(&s, "bright.wav", &r);
        let v = s.ok(
            "compare_to_reference",
            json!({ "path": path.display().to_string(), "seconds": 3.0 }),
        );
        assert_eq!(s.project(), &before, "comparing changes nothing");
        let areas: Vec<&str> = v["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["area"].as_str().unwrap())
            .collect();
        assert!(areas.contains(&"loudness"), "{v}");
        assert!(areas.contains(&"tone"), "{v}");
        assert!(areas.contains(&"width"), "{v}");
        assert!(v["differences"]["summary"]["loudness_lu"].as_f64().unwrap() < -1.0);
        let hm = &v["differences"]["balance"]["high_mid"];
        assert!(hm["diff_db"].as_f64().unwrap() < -3.0, "{hm}");
        // The bass is too heavy compared to a reference with no bass; the Bass track is named.
        let bass_tip = v["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["suggestion"].as_str().unwrap().starts_with("bass"))
            .unwrap_or_else(|| panic!("{v}"));
        assert!(bass_tip["suggestion"].as_str().unwrap().contains("Bass"));
        // Imported: a second call finds it by name, and it is listed.
        assert!(s.data_dir.join("references/bright.wav").is_file());
        s.ok(
            "compare_to_reference",
            json!({ "path": "bright.wav", "seconds": 1.0, "tracks": false }),
        );
        let list = s.ok("list_references", json!({}));
        assert_eq!(list["references"][0]["name"], "bright.wav");
        assert!(list["references"][0]["seconds"].as_f64().unwrap() > 2.9);
    }

    #[test]
    fn a_rendered_mix_is_close_to_itself() {
        let mut s = studio();
        let audio = studio_engine::render(s.project(), SAMPLE_RATE, 0.0, Some(3.0));
        let path = write_ref(&s, "self.wav", &audio);
        let v = s.ok(
            "compare_to_reference",
            json!({ "path": path.display().to_string(), "seconds": 3.0 }),
        );
        assert!(v["suggestions"].as_array().unwrap().is_empty(), "{v}");
        assert!(v["verdict"].as_str().unwrap().starts_with("Within"));
    }

    #[test]
    fn bad_references_are_refused() {
        let mut s = studio();
        assert!(s
            .call("compare_to_reference", json!({ "path": "missing.wav" }))
            .unwrap_err()
            .contains("no reference"));
        let path = write_ref(&s, "silent.wav", &tone(100.0, 0.0, 1.0, 1.0));
        assert!(s
            .call(
                "compare_to_reference",
                json!({ "path": path.display().to_string() })
            )
            .unwrap_err()
            .contains("silent"));
        assert!(s
            .call(
                "compare_to_reference",
                json!({ "path": path.display().to_string(), "ref_from_seconds": 50.0 })
            )
            .is_err());
    }
}
