//! The mix doctor: find what is wrong with a mix (tracks masking each other by band, clipping,
//! gain staging, mono compatibility, too much reverb) and fix it in one undo step.
//!
//! `analyse_mix_issues` renders offline clones only; `fix_mix` turns the suggested fixes into
//! commands (track faders and pans, the master fader, an EQ and a utility the doctor owns on
//! each track it treats, reverb mix and send levels) and runs them as one batch.

use super::analysis::{db, par_map};
use super::reference::{band_centre, isolate, sounding_tracks, Profile};
use super::render::{range, SAMPLE_RATE};
use crate::plan::{reply, Plan};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use studio_core::{Command, Device, Id, Project, Source};
use studio_engine::Stereo;

/// Names of the devices `fix_mix` puts on a track (and finds there again next time).
pub const EQ_NAME: &str = "Mix Fix EQ";
pub const UTILITY_NAME: &str = "Mix Fix Utility";

/// The issue kinds, as `kinds` filters them.
const KINDS: [&str; 5] = ["masking", "clipping", "gain_staging", "mono", "reverb"];
/// Bands where two tracks can mask each other (air rarely matters for masking).
const MASKING_BANDS: [&str; 5] = ["sub", "bass", "low_mid", "mid", "high_mid"];
/// A band is a track's own if it is within this of the track's loudest band...
const OCCUPIES_WITHIN_DB: f32 = 6.0;
/// ...and not this far under the master in that band (else nobody hears it there).
const AUDIBLE_IN_MIX_DB: f32 = 12.0;
/// Two tracks mask when their levels in a shared band are this close.
const MASKING_CLOSE_DB: f32 = 6.0;
const MAX_MASKING_ISSUES: usize = 8;
/// Master peak above this (dBFS) is clipping or about to.
const CLIP_DB: f32 = -0.1;
/// Master peak below this wastes headroom.
const QUIET_PEAK_DB: f32 = -12.0;
const TARGET_PEAK_DB: f32 = -3.0;
/// A track this far under the loudest track is probably buried.
const BURIED_DB: f32 = 25.0;
/// Low-end (sub+bass) width above this (side vs mid, dB) is not mono-safe.
const WIDE_LOW_DB: f32 = -12.0;
const LOW_CORRELATION: f32 = 0.2;
/// Reverb wet level (relative to dry, dB) above this washes the track out.
const WET_TOO_MUCH_DB: f32 = -4.0;
const WET_TARGET_DB: f32 = -9.0;

#[derive(Debug, Clone, PartialEq)]
enum Fix {
    Volume {
        track: Id,
        delta_db: f32,
    },
    MasterVolume {
        delta_db: f32,
    },
    Pan {
        track: Id,
        pan: f32,
    },
    Eq {
        track: Id,
        band: &'static str,
        gain_db: f32,
    },
    BassMono {
        track: Id,
        hz: f32,
    },
    Width {
        track: Id,
        width: f32,
    },
    ReverbMix {
        device: Id,
        from: f32,
        to: f32,
    },
    Send {
        track: Id,
        target: Id,
        from_db: f32,
        to_db: f32,
        pre_fader: bool,
    },
}

#[derive(Debug, Clone)]
struct Issue {
    kind: &'static str,
    severity: &'static str,
    tracks: Vec<Id>,
    band: Option<&'static str>,
    detail: String,
    fixes: Vec<Fix>,
}

struct TrackScan {
    id: Id,
    name: String,
    pan: f32,
    p: Profile,
}

impl TrackScan {
    fn band(&self, name: &str) -> (f32, f32) {
        self.p
            .bands
            .iter()
            .find(|b| b.name == name)
            .map(|b| (b.rms_db, b.rel_db))
            .unwrap_or((-180.0, -180.0))
    }

    fn dominant(&self) -> Option<&'static str> {
        self.p
            .bands
            .iter()
            .filter(|b| b.rms_db > -100.0)
            .max_by(|a, b| a.rms_db.total_cmp(&b.rms_db))
            .map(|b| b.name)
    }
}

struct Scan {
    seconds: f64,
    master: Profile,
    tracks: Vec<TrackScan>,
    issues: Vec<Issue>,
}

fn is_reverb(d: &Device) -> bool {
    !d.bypass && studio_engine::device_info(&d.kind).is_some_and(|i| i.category == "Reverb")
}

pub(crate) fn param(d: &Device, id: &str) -> f32 {
    d.params.get(id).copied().unwrap_or_else(|| {
        studio_engine::device_info(&d.kind)
            .and_then(|i| i.params.iter().find(|p| p.id == id))
            .map(|p| p.default)
            .unwrap_or(0.0)
    })
}

fn energy(a: &Stereo) -> f64 {
    a.left
        .iter()
        .zip(&a.right)
        .map(|(l, r)| (l * l + r * r) as f64)
        .sum()
}

/// How loud the reverb on `track` is against its dry sound (dB), with the reverbs it uses: on its
/// own chain and on the returns it sends to. `None` without any reverb.
fn reverb_wet(p: &Project, track: Id, from: f64, seconds: f64) -> Option<(f32, Vec<Fix>)> {
    let t = p.track(track)?;
    let inline: Vec<&Device> = t.bus.effects.iter().filter(|d| is_reverb(d)).collect();
    let sends: Vec<(&studio_core::Send, &Device)> = t
        .sends
        .iter()
        .filter_map(|s| {
            let r = p.track(s.target)?;
            if r.mute {
                return None;
            }
            r.bus.effects.iter().find(|d| is_reverb(d)).map(|d| (s, d))
        })
        .collect();
    if inline.is_empty() && sends.is_empty() {
        return None;
    }
    let mut wet = isolate(p, track);
    for s in &sends {
        if let Some(r) = wet.tracks.iter_mut().find(|r| r.id == s.0.target) {
            r.mute = false;
        }
    }
    let mut dry = wet.clone();
    let ids: Vec<Id> = inline
        .iter()
        .map(|d| d.id)
        .chain(sends.iter().map(|s| s.1.id))
        .collect();
    for t in &mut dry.tracks {
        for d in &mut t.bus.effects {
            if ids.contains(&d.id) {
                d.bypass = true;
            }
        }
    }
    let a = studio_engine::render(&wet, SAMPLE_RATE, from, Some(seconds));
    let b = studio_engine::render(&dry, SAMPLE_RATE, from, Some(seconds));
    let diff = Stereo {
        sample_rate: a.sample_rate,
        left: a.left.iter().zip(&b.left).map(|(x, y)| x - y).collect(),
        right: a.right.iter().zip(&b.right).map(|(x, y)| x - y).collect(),
    };
    let (e_wet, e_dry) = (energy(&diff), energy(&b));
    if e_dry <= 1e-12 {
        return None;
    }
    let wet_db = (10.0 * (e_wet / e_dry).log10()) as f32;
    let lower = wet_db - WET_TARGET_DB;
    let mut fixes: Vec<Fix> = inline
        .iter()
        .map(|d| {
            let from = param(d, "mix");
            let to = (from * 10f32.powf(-lower / 20.0)).clamp(0.05, from);
            Fix::ReverbMix {
                device: d.id,
                from,
                to,
            }
        })
        .collect();
    fixes.extend(sends.iter().map(|(s, _)| Fix::Send {
        track,
        target: s.target,
        from_db: s.level_db,
        to_db: (s.level_db - lower).max(-60.0),
        pre_fader: s.pre_fader,
    }));
    Some((wet_db, fixes))
}

fn scan(p: &Project, from: f64, seconds: Option<f64>, kinds: &[&str]) -> Scan {
    let mix = studio_engine::render(p, SAMPLE_RATE, from, seconds);
    let secs = mix.seconds();
    let master = Profile::measure(&mix);
    // Each track alone renders side by side.
    let tracks: Vec<TrackScan> = par_map(&sounding_tracks(p), |&id| {
        let t = p.track(id)?;
        let alone = studio_engine::render(&isolate(p, id), SAMPLE_RATE, from, Some(secs));
        let prof = Profile::measure(&alone);
        (prof.peak_db > -100.0).then(|| TrackScan {
            id,
            name: t.name.clone(),
            pan: t.bus.pan,
            p: prof,
        })
    })
    .into_iter()
    .flatten()
    .collect();
    let want = |k: &str| kinds.contains(&k);
    let mut issues = Vec::new();
    if want("clipping") {
        clipping(&master, &tracks, &mut issues);
    }
    if want("gain_staging") {
        gain_staging(&master, &tracks, &mut issues);
    }
    if want("masking") {
        masking(p, &master, &tracks, &mut issues);
    }
    if want("mono") {
        mono(&master, &tracks, &mut issues);
    }
    if want("reverb") {
        // Each track's wet and dry renders run side by side.
        let wets = par_map(&tracks, |t| reverb_wet(p, t.id, from, secs));
        for (t, wet) in tracks.iter().zip(wets) {
            if let Some((wet_db, fixes)) = wet {
                if wet_db > WET_TOO_MUCH_DB {
                    issues.push(Issue {
                        kind: "reverb",
                        severity: if wet_db > 0.0 { "high" } else { "medium" },
                        tracks: vec![t.id],
                        band: None,
                        detail: format!("{}'s reverb is {:.1} dB against its dry sound (more than {WET_TOO_MUCH_DB} dB washes it out and pushes it back): bring the wet level down about {:.1} dB.", t.name, wet_db, wet_db - WET_TARGET_DB),
                        fixes,
                    });
                }
            }
        }
    }
    let rank = |s: &str| match s {
        "high" => 0,
        "medium" => 1,
        _ => 2,
    };
    issues.sort_by_key(|i| rank(i.severity));
    Scan {
        seconds: secs,
        master,
        tracks,
        issues,
    }
}

fn clipping(master: &Profile, tracks: &[TrackScan], out: &mut Vec<Issue>) {
    for t in tracks {
        if t.p.peak_db > 0.0 {
            out.push(Issue {
                kind: "clipping",
                severity: "high",
                tracks: vec![t.id],
                band: None,
                detail: format!("{} alone peaks at {:+.1} dBFS, over full scale before anything else is added: lower its fader about {:.1} dB.", t.name, t.p.peak_db, t.p.peak_db + 1.0),
                fixes: vec![Fix::Volume { track: t.id, delta_db: -(t.p.peak_db + 1.0) }],
            });
        }
    }
    if master.clipped_samples > 0 || master.peak_db > CLIP_DB {
        let over = master.peak_db + 1.0;
        out.push(Issue {
            kind: "clipping",
            severity: "high",
            tracks: Vec::new(),
            band: None,
            detail: format!("The master peaks at {:+.1} dBFS ({} samples at or over full scale): it will distort on export. Lower the master fader {:.1} dB (to peak at -1 dB), or put fx.limiter last on the master.", master.peak_db, master.clipped_samples, over),
            fixes: vec![Fix::MasterVolume { delta_db: -over }],
        });
    }
}

fn gain_staging(master: &Profile, tracks: &[TrackScan], out: &mut Vec<Issue>) {
    if master.peak_db < QUIET_PEAK_DB && master.peak_db > -100.0 {
        let up = TARGET_PEAK_DB - master.peak_db;
        out.push(Issue {
            kind: "gain_staging",
            severity: "low",
            tracks: Vec::new(),
            band: None,
            detail: format!("The master only peaks at {:.1} dBFS: {up:.1} dB of headroom is wasted (and limiters, meters and listeners get a weak signal). Raise the master fader {up:.1} dB to peak around {TARGET_PEAK_DB} dB.", master.peak_db),
            fixes: vec![Fix::MasterVolume { delta_db: up }],
        });
    }
    let Some(loudest) = tracks.iter().map(|t| t.p.rms_db).reduce(f32::max) else {
        return;
    };
    for t in tracks {
        let under = loudest - t.p.rms_db;
        if under > BURIED_DB && tracks.len() > 1 {
            out.push(Issue {
                kind: "gain_staging",
                severity: "low",
                tracks: vec![t.id],
                band: None,
                detail: format!("{} sits {under:.1} dB under the loudest track: it may be inaudible in the mix. If it should be heard, raise it 6-10 dB (not done automatically: quiet can be intended).", t.name),
                fixes: Vec::new(),
            });
        }
    }
}

/// Whether `track` already has a Mix Fix EQ cut (2 dB or more) at `band`: a masking issue there
/// was treated, so it is not raised again (a second fix_mix does not keep cutting).
fn already_cut(p: &Project, track: Id, band: &str) -> bool {
    let freq = band_centre(band);
    p.track(track).is_some_and(|t| {
        t.bus
            .effects
            .iter()
            .filter(|d| d.kind == "fx.eq" && d.name == EQ_NAME && !d.bypass)
            .any(|d| {
                ["b1", "b2", "b3", "b4"].iter().any(|b| {
                    param(d, &format!("{b}_gain")) <= -2.0
                        && (param(d, &format!("{b}_freq")) - freq).abs() < 1.0
                })
            })
    })
}

fn masking(p: &Project, master: &Profile, tracks: &[TrackScan], out: &mut Vec<Issue>) {
    let master_band = |name: &str| {
        master
            .bands
            .iter()
            .find(|b| b.name == name)
            .map(|b| b.rms_db)
            .unwrap_or(-180.0)
    };
    let mut found: Vec<(f32, Issue)> = Vec::new();
    let mut eq_done: Vec<(Id, &str)> = Vec::new();
    let mut panned: Vec<Id> = Vec::new();
    // Pans as the fixes so far leave them, so two moves do not stack on one side.
    let mut pans: BTreeMap<Id, f32> = tracks.iter().map(|t| (t.id, t.pan)).collect();
    for band in MASKING_BANDS {
        let floor = master_band(band) - AUDIBLE_IN_MIX_DB;
        let occupants: Vec<&TrackScan> = tracks
            .iter()
            .filter(|t| {
                let (lvl, rel) = t.band(band);
                rel >= -OCCUPIES_WITHIN_DB && lvl >= floor && lvl > -60.0
            })
            .collect();
        for (i, a) in occupants.iter().enumerate() {
            for b in &occupants[i + 1..] {
                let ((la, ra), (lb, rb)) = (a.band(band), b.band(band));
                if (la - lb).abs() > MASKING_CLOSE_DB {
                    continue;
                }
                // The one for whom the band matters less yields; on a tie, the quieter.
                let (keep, give) = if (ra, la) >= (rb, lb) { (a, b) } else { (b, a) };
                if already_cut(p, give.id, band) || already_cut(p, keep.id, band) {
                    continue;
                }
                let close = (la - lb).abs();
                let cut = if close < 2.0 { -4.0 } else { -3.0 };
                let mut fixes = Vec::new();
                let mut how = Vec::new();
                let upper = matches!(band, "mid" | "high_mid");
                let low_dominant = |t: &TrackScan| matches!(t.dominant(), Some("sub" | "bass"));
                let (kp, gp) = (pans[&keep.id], pans[&give.id]);
                if upper
                    && (kp - gp).abs() < 0.3
                    && !low_dominant(give)
                    && !panned.contains(&give.id)
                {
                    let dir = if kp > 0.05 {
                        -1.0
                    } else if kp < -0.05 || panned.len() % 2 == 1 {
                        1.0
                    } else {
                        -1.0
                    };
                    let pan = (gp + dir * 0.4).clamp(-1.0, 1.0);
                    fixes.push(Fix::Pan {
                        track: give.id,
                        pan,
                    });
                    panned.push(give.id);
                    pans.insert(give.id, pan);
                    how.push(format!("pan {} to {pan:+.2}", give.name));
                }
                if !eq_done.contains(&(give.id, band)) {
                    let gain_db = if fixes.is_empty() { cut } else { cut + 1.5 };
                    fixes.push(Fix::Eq {
                        track: give.id,
                        band,
                        gain_db,
                    });
                    eq_done.push((give.id, band));
                    how.push(format!(
                        "cut {:.1} dB near {:.0} Hz on {}",
                        -gain_db,
                        band_centre(band),
                        give.name
                    ));
                }
                if fixes.is_empty() {
                    continue;
                }
                found.push((
                    la.max(lb),
                    Issue {
                        kind: "masking",
                        severity: if close < 3.0 && !upper { "high" } else { "medium" },
                        tracks: vec![keep.id, give.id],
                        band: Some(band),
                        detail: format!("{} and {} both live in {band} ({:.1} and {:.1} dB there, {close:.1} dB apart), so they blur into each other. {} keeps the band (it is more central to its sound); {}.", a.name, b.name, la, lb, keep.name, how.join(" and ")),
                        fixes,
                    },
                ));
            }
        }
    }
    found.sort_by(|x, y| y.0.total_cmp(&x.0));
    out.extend(found.into_iter().take(MAX_MASKING_ISSUES).map(|(_, i)| i));
}

fn mono(master: &Profile, tracks: &[TrackScan], out: &mut Vec<Issue>) {
    let mut culprits = Vec::new();
    let mut fixes = Vec::new();
    for t in tracks {
        let low = t.p.width_by_region[0].1;
        let (sub, _) = t.band("sub");
        let (bass, _) = t.band("bass");
        let has_low = sub.max(bass) > t.p.rms_db - 10.0;
        if low > WIDE_LOW_DB && has_low {
            out.push(Issue {
                kind: "mono",
                severity: "medium",
                tracks: vec![t.id],
                band: Some("bass"),
                detail: format!("{}'s low end is wide (side {:.1} dB against mid below 250 Hz): in mono, and on club and phone speakers, its bass thins out or cancels. Make it mono below 150 Hz (fx.utility bass_mono).", t.name, low),
                fixes: vec![Fix::BassMono { track: t.id, hz: 150.0 }],
            });
        }
        if t.p.correlation < 0.0 {
            culprits.push(t.name.clone());
            let width = if t.p.correlation < -0.5 { 0.4 } else { 0.7 };
            fixes.push(Fix::Width { track: t.id, width });
        }
    }
    if !culprits.is_empty() || master.correlation < LOW_CORRELATION {
        let detail = if culprits.is_empty() {
            format!("The master's stereo correlation is {:.2}: much of the mix lives in the sides and will drop out when summed to mono. Narrow the widest parts (fx.utility width under 1, less chorus) and check with the Utility's Mono Check preset.", master.correlation)
        } else {
            format!("Out of phase between left and right (negative correlation): {}. Summed to mono they cancel and vanish; narrow them (fx.utility width) or flip one side's phase. Master correlation {:.2}.", culprits.join(", "), master.correlation)
        };
        out.push(Issue {
            kind: "mono",
            severity: if master.correlation < 0.0 || !culprits.is_empty() {
                "high"
            } else {
                "medium"
            },
            tracks: tracks
                .iter()
                .filter(|t| t.p.correlation < 0.0)
                .map(|t| t.id)
                .collect(),
            band: None,
            detail,
            fixes,
        });
    }
}

fn name_of(p: &Project, id: Id) -> String {
    p.track(id).map(|t| t.name.clone()).unwrap_or_default()
}

fn device_name(p: &Project, id: Id) -> String {
    p.tracks
        .iter()
        .flat_map(|t| t.bus.effects.iter().map(move |d| (t, d)))
        .find(|(_, d)| d.id == id)
        .map(|(t, d)| format!("{} on {}", d.name, t.name))
        .unwrap_or_default()
}

fn fix_json(p: &Project, f: &Fix) -> Value {
    match f {
        Fix::Volume { track, delta_db } => {
            json!({ "action": "volume", "track": track, "track_name": name_of(p, *track), "delta_db": db(*delta_db) })
        }
        Fix::MasterVolume { delta_db } => {
            json!({ "action": "master_volume", "delta_db": db(*delta_db) })
        }
        Fix::Pan { track, pan } => {
            json!({ "action": "pan", "track": track, "track_name": name_of(p, *track), "pan": (*pan as f64 * 100.0).round() / 100.0 })
        }
        Fix::Eq {
            track,
            band,
            gain_db,
        } => {
            json!({ "action": "eq", "track": track, "track_name": name_of(p, *track), "band": band, "freq_hz": band_centre(band), "gain_db": db(*gain_db) })
        }
        Fix::BassMono { track, hz } => {
            json!({ "action": "bass_mono", "track": track, "track_name": name_of(p, *track), "below_hz": hz })
        }
        Fix::Width { track, width } => {
            json!({ "action": "width", "track": track, "track_name": name_of(p, *track), "width": width })
        }
        Fix::ReverbMix { device, from, to } => {
            json!({ "action": "reverb_mix", "device": device, "device_name": device_name(p, *device), "from": (*from as f64 * 100.0).round() / 100.0, "to": (*to as f64 * 100.0).round() / 100.0 })
        }
        Fix::Send {
            track,
            target,
            from_db,
            to_db,
            ..
        } => {
            json!({ "action": "send", "track": track, "track_name": name_of(p, *track), "to": target, "to_name": name_of(p, *target), "from_db": db(*from_db), "to_db": db(*to_db) })
        }
    }
}

fn issue_json(p: &Project, i: &Issue) -> Value {
    let mut v = json!({
        "kind": i.kind,
        "severity": i.severity,
        "tracks": i.tracks.iter().map(|t| json!({ "id": t, "name": name_of(p, *t) })).collect::<Vec<_>>(),
        "detail": i.detail,
        "fixes": i.fixes.iter().map(|f| fix_json(p, f)).collect::<Vec<_>>(),
    });
    if let Some(b) = i.band {
        v["band"] = json!(b);
    }
    v
}

fn summary(s: &Scan) -> Value {
    let mut by_kind = BTreeMap::new();
    for i in &s.issues {
        *by_kind.entry(i.kind).or_insert(0) += 1;
    }
    json!({
        "issues": s.issues.len(),
        "by_kind": by_kind,
        "master": {
            "peak_db": db(s.master.peak_db),
            "loudness_lufs": s.master.loudness_lufs.map(db),
            "correlation": (s.master.correlation as f64 * 100.0).round() / 100.0,
            "low_width_db": db(s.master.width_by_region[0].1),
        },
    })
}

fn kinds_arg(a: &Value) -> Result<Vec<&'static str>, String> {
    match a.get("kinds") {
        None | Some(Value::Null) => Ok(KINDS.to_vec()),
        Some(Value::Array(list)) => {
            list.iter()
                .map(|k| {
                    let k = k.as_str().unwrap_or("");
                    KINDS.iter().find(|x| **x == k).copied().ok_or_else(|| {
                        format!("unknown issue kind {k:?}: one of {}", KINDS.join(", "))
                    })
                })
                .collect()
        }
        Some(_) => Err(format!("`kinds` is a list of {}", KINDS.join(", "))),
    }
}

fn schema(extra: Value) -> Value {
    let mut props = json!({
        "from_beats": { "type": "number", "description": "Where to start, default 0" },
        "seconds": { "type": "number", "description": "How long; default to the end plus a 2 s tail" },
        "kinds": { "type": "array", "items": { "type": "string", "enum": KINDS }, "description": "Only these kinds of issue, default all" },
    });
    if let (Some(p), Some(e)) = (props.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    json!({ "type": "object", "properties": props })
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "analyse_mix_issues",
            description: "The mix doctor's diagnosis: render the mix (and each sounding track alone) offline and list what is wrong, worst first, each with a plain explanation and the concrete fixes fix_mix would apply. Kinds: `masking` (two tracks crowding the same band - sub, bass, low_mid, mid, high_mid - at similar levels; fix: EQ cut on the one the band matters less to, and for mid/high_mid a pan apart), `clipping` (master or a track alone over full scale; fix: faders), `gain_staging` (master peaking far under full scale; a track buried 25 dB under the loudest), `mono` (wide low end on a track, negative correlation; fix: fx.utility bass_mono / width), `reverb` (a track's reverb, inline or via its sends, nearly as loud as its dry sound; fix: lower the reverb's mix or the send). Nothing changes.",
            input_schema: || schema(json!({})),
            call: analyse_mix_issues,
        },
        Tool {
            name: "fix_mix",
            description: "Apply the fixes analyse_mix_issues suggests, as ONE undo step, and explain each change: track faders and pans, the master fader, cuts on a \"Mix Fix EQ\" (fx.eq) and bass mono/width on a \"Mix Fix Utility\" (fx.utility) it adds to (or reuses on) each treated track, reverb mix and send levels. Then measures again and reports what is left. `kinds` limits it to some issue kinds; `dry_run: true` only lists the changes. Undo reverts all of it.",
            input_schema: || schema(json!({ "dry_run": { "type": "boolean", "description": "List the changes without making them, default false" } })),
            call: fix_mix,
        },
    ]
}

fn note(ctx: &mut Ctx, tool: &str, from: f64, seconds: f64) {
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "seconds": seconds, "tool": tool }),
    );
}

fn analyse_mix_issues(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (from, seconds) = range(a)?;
    let kinds = kinds_arg(a)?;
    let p = ctx.session.project();
    let s = scan(p, from, seconds, &kinds);
    let out = json!({
        "seconds": (s.seconds * 10.0).round() / 10.0,
        "summary": summary(&s),
        "issues": s.issues.iter().map(|i| issue_json(p, i)).collect::<Vec<_>>(),
        "tracks": s.tracks.iter().map(|t| json!({
            "id": t.id,
            "name": t.name,
            "peak_db": db(t.p.peak_db),
            "rms_db": db(t.p.rms_db),
            "dominant": t.dominant(),
            "correlation": (t.p.correlation as f64 * 100.0).round() / 100.0,
        })).collect::<Vec<_>>(),
    });
    note(ctx, "analyse_mix_issues", from, s.seconds);
    Ok(out)
}

/// The device named `name` of `kind` on `track`'s chain, added at the end if missing.
fn own_device(plan: &mut Plan, track: Id, kind: &str, name: &str) -> Result<Id, String> {
    let found = plan.project().track(track).and_then(|t| {
        t.bus
            .effects
            .iter()
            .find(|d| d.kind == kind && d.name == name)
            .map(|d| d.id)
    });
    match found {
        Some(id) => Ok(id),
        None => plan.create(Command::AddEffect {
            track: Some(track),
            kind: kind.into(),
            name: Some(name.into()),
            index: None,
        }),
    }
}

pub(crate) fn find_device(p: &Project, id: Id) -> Option<&Device> {
    p.tracks
        .iter()
        .flat_map(|t| t.bus.effects.iter())
        .chain(p.master.effects.iter())
        .find(|d| d.id == id)
}

/// Puts a bell of `gain_db` at `band`'s centre on the track's Mix Fix EQ: in the band already
/// at that frequency (adding to its gain), else in a free one. `None` when all four are in use.
fn push_eq(plan: &mut Plan, track: Id, band: &str, gain_db: f32) -> Result<Option<f32>, String> {
    let eq = own_device(plan, track, "fx.eq", EQ_NAME)?;
    let d = find_device(plan.project(), eq)
        .ok_or("the EQ vanished")?
        .clone();
    let freq = band_centre(band);
    let slots = ["b2", "b3", "b1", "b4"];
    let same = slots.iter().find(|b| {
        param(&d, &format!("{b}_gain")) != 0.0
            && (param(&d, &format!("{b}_freq")) - freq).abs() < 1.0
    });
    let free = slots
        .iter()
        .find(|b| param(&d, &format!("{b}_gain")) == 0.0);
    let Some(slot) = same.or(free) else {
        return Ok(None);
    };
    let gain = (param(&d, &format!("{slot}_gain")) + gain_db).clamp(-18.0, 18.0);
    let mut params = BTreeMap::from([
        (format!("{slot}_freq"), freq),
        (format!("{slot}_gain"), gain),
        (format!("{slot}_q"), 1.0),
    ]);
    if matches!(*slot, "b1" | "b4") {
        params.insert(format!("{slot}_shape"), 0.0);
    }
    plan.push(Command::SetParams { device: eq, params })?;
    Ok(Some(gain))
}

/// Turns one fix into commands; returns what changed, or `None` when it could not be applied.
fn push_fix(plan: &mut Plan, f: &Fix) -> Result<Option<String>, String> {
    let p = plan.project();
    Ok(Some(match f {
        Fix::Volume { track, delta_db } => {
            let Some(t) = p.track(*track) else {
                return Ok(None);
            };
            let (name, from) = (t.name.clone(), t.bus.volume_db);
            let to = (from + delta_db).clamp(-144.0, 24.0);
            plan.push(Command::SetTrackVolume {
                track: *track,
                volume_db: to,
            })?;
            format!("{name} fader {from:.1} → {to:.1} dB")
        }
        Fix::MasterVolume { delta_db } => {
            let from = p.master.volume_db;
            let to = (from + delta_db).clamp(-144.0, 24.0);
            plan.push(Command::SetMasterVolume { volume_db: to })?;
            format!("master fader {from:.1} → {to:.1} dB")
        }
        Fix::Pan { track, pan } => {
            let Some(t) = p.track(*track) else {
                return Ok(None);
            };
            let (name, from) = (t.name.clone(), t.bus.pan);
            plan.push(Command::SetTrackPan {
                track: *track,
                pan: *pan,
            })?;
            format!("{name} pan {from:+.2} → {pan:+.2}")
        }
        Fix::Eq {
            track,
            band,
            gain_db,
        } => {
            let name = name_of(p, *track);
            match push_eq(plan, *track, band, *gain_db)? {
                Some(g) => format!(
                    "{name}: {EQ_NAME} bell {g:+.1} dB at {:.0} Hz (Q 1)",
                    band_centre(band)
                ),
                None => return Ok(None),
            }
        }
        Fix::BassMono { track, hz } => {
            let name = name_of(p, *track);
            let u = own_device(plan, *track, "fx.utility", UTILITY_NAME)?;
            plan.push(Command::SetParam {
                device: u,
                param: "bass_mono".into(),
                value: *hz,
            })?;
            format!("{name}: {UTILITY_NAME} mono below {hz:.0} Hz")
        }
        Fix::Width { track, width } => {
            let name = name_of(p, *track);
            let u = own_device(plan, *track, "fx.utility", UTILITY_NAME)?;
            plan.push(Command::SetParam {
                device: u,
                param: "width".into(),
                value: *width,
            })?;
            format!("{name}: {UTILITY_NAME} width {width:.2}")
        }
        Fix::ReverbMix { device, from, to } => {
            let what = device_name(p, *device);
            plan.push(Command::SetParam {
                device: *device,
                param: "mix".into(),
                value: *to,
            })?;
            format!("{what}: mix {from:.2} → {to:.2}")
        }
        Fix::Send {
            track,
            target,
            from_db,
            to_db,
            pre_fader,
        } => {
            let (name, ret) = (name_of(p, *track), name_of(p, *target));
            plan.push(Command::SetSend {
                track: *track,
                target: *target,
                level_db: *to_db,
                pre_fader: *pre_fader,
            })?;
            format!("{name} send to {ret} {from_db:.1} → {to_db:.1} dB")
        }
    }))
}

fn fix_mix(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (from, seconds) = range(a)?;
    let kinds = kinds_arg(a)?;
    let dry_run = args::bool_or(a, "dry_run", false)?;
    let before = scan(ctx.session.project(), from, seconds, &kinds);
    let mut plan = Plan::new(ctx);
    let mut changes = Vec::new();
    let mut skipped = Vec::new();
    let mut applied: Vec<Fix> = Vec::new();
    for issue in &before.issues {
        for f in &issue.fixes {
            if applied.contains(f) {
                continue;
            }
            match push_fix(&mut plan, f)? {
                Some(change) => {
                    changes.push(json!({ "change": change, "why": issue.detail, "kind": issue.kind }));
                    applied.push(f.clone());
                }
                None => skipped.push(json!({ "fix": fix_json(plan.project(), f), "why": "no room: the Mix Fix EQ's four bands are in use" })),
            }
        }
    }
    let advisory: Vec<Value> = before
        .issues
        .iter()
        .filter(|i| i.fixes.is_empty())
        .map(|i| json!({ "kind": i.kind, "detail": i.detail }))
        .collect();
    let mut out = json!({
        "before": summary(&before),
        "changes": changes,
        "not_fixed_automatically": advisory,
    });
    if !skipped.is_empty() {
        out["skipped"] = json!(skipped);
    }
    if dry_run || plan.is_empty() {
        out["applied"] = json!(false);
        if plan.is_empty() {
            out["note"] = json!(if before.issues.is_empty() {
                "No issues found: nothing to fix."
            } else {
                "Nothing to apply automatically."
            });
        }
        note(ctx, "fix_mix", from, before.seconds);
        return Ok(out);
    }
    plan.commit(ctx)?;
    let after = scan(ctx.session.project(), from, seconds, &kinds);
    let p = ctx.session.project();
    out["applied"] = json!(true);
    out["undo"] = json!("All of these changes are one undo step.");
    out["after"] = summary(&after);
    out["remaining"] = json!(after
        .issues
        .iter()
        .map(|i| issue_json(p, i))
        .collect::<Vec<_>>());
    note(ctx, "fix_mix", from, after.seconds);
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::{json, Value};

    fn kinds(v: &Value) -> Vec<String> {
        v["issues"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["kind"].as_str().unwrap().to_string())
            .collect()
    }

    fn track_id(s: &Studio, name: &str) -> u64 {
        s.project()
            .tracks
            .iter()
            .find(|t| t.name == name)
            .unwrap()
            .id
    }

    #[test]
    fn two_basses_mask_each_other_and_fix_mix_cuts_one_in_one_undo_step() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "notes": "C2:4 C2:4" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Synth", "instrument": "basic", "notes": "C2:4 G2:4" }),
        );
        let before = s.project().clone();
        let v = s.ok(
            "analyse_mix_issues",
            json!({ "seconds": 2.0, "kinds": ["masking"] }),
        );
        assert_eq!(s.project(), &before, "diagnosing changes nothing");
        let issue = &v["issues"][0];
        assert_eq!(issue["kind"], "masking", "{v}");
        assert_eq!(issue["fixes"][0]["action"], "eq", "{v}");

        let f = s.ok("fix_mix", json!({ "seconds": 2.0, "kinds": ["masking"] }));
        assert_eq!(f["applied"], true, "{f}");
        assert!(!f["changes"].as_array().unwrap().is_empty());
        assert!(f["changes"][0]["why"]
            .as_str()
            .unwrap()
            .contains("both live in"));
        let eqs: Vec<_> = s
            .project()
            .tracks
            .iter()
            .flat_map(|t| t.bus.effects.iter())
            .filter(|d| d.name == super::EQ_NAME)
            .collect();
        assert_eq!(eqs.len(), 1);
        assert!(
            eqs[0].params.values().any(|&g| g < 0.0),
            "a cut: {:?}",
            eqs[0].params
        );

        // Treated: a second look does not cut again.
        let again = s.ok(
            "analyse_mix_issues",
            json!({ "seconds": 2.0, "kinds": ["masking"] }),
        );
        assert!(again["issues"].as_array().unwrap().is_empty(), "{again}");

        s.ok("undo", json!({}));
        assert_eq!(
            s.project().tracks,
            before.tracks,
            "one undo reverts every change"
        );
    }

    #[test]
    fn a_clipping_master_is_turned_down() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Loud", "instrument": "basic", "notes": "C3:4 E3:4" }),
        );
        s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Loud", "volume_db": 18.0 }] }),
        );
        let v = s.ok("analyse_mix_issues", json!({ "seconds": 2.0 }));
        assert!(kinds(&v).contains(&"clipping".to_string()), "{v}");
        let f = s.ok("fix_mix", json!({ "seconds": 2.0, "kinds": ["clipping"] }));
        assert!(
            f["after"]["master"]["peak_db"].as_f64().unwrap() <= 0.0,
            "{f}"
        );
        let loud = track_id(&s, "Loud");
        assert!(s.project().track(loud).unwrap().bus.volume_db < 18.0);
    }

    #[test]
    fn a_quiet_master_wastes_headroom_and_dry_run_changes_nothing() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Soft", "instrument": "basic", "notes": "C4:4" }),
        );
        s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Soft", "volume_db": -15.0 }] }),
        );
        let before = s.project().clone();
        let f = s.ok(
            "fix_mix",
            json!({ "seconds": 2.0, "kinds": ["gain_staging"], "dry_run": true }),
        );
        assert_eq!(f["applied"], false);
        assert!(
            f["changes"][0]["change"]
                .as_str()
                .unwrap()
                .starts_with("master fader"),
            "{f}"
        );
        assert_eq!(s.project(), &before);
        let f = s.ok(
            "fix_mix",
            json!({ "seconds": 2.0, "kinds": ["gain_staging"] }),
        );
        assert!(s.project().master.volume_db > 3.0, "{f}");
        let peak = f["after"]["master"]["peak_db"].as_f64().unwrap();
        assert!(peak > -6.0 && peak < 0.0, "{peak}");
    }

    #[test]
    fn heavy_reverb_is_pulled_back() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic", "notes": "C4:0.5 E4:0.5 G4:0.5" }),
        );
        s.ok(
            "add_effect",
            json!({ "track": "Keys", "effect": "fx.hall", "params": { "mix": 1.0 } }),
        );
        let v = s.ok(
            "analyse_mix_issues",
            json!({ "seconds": 3.0, "kinds": ["reverb"] }),
        );
        assert_eq!(kinds(&v), ["reverb"], "{v}");
        let f = s.ok("fix_mix", json!({ "seconds": 3.0, "kinds": ["reverb"] }));
        let keys = track_id(&s, "Keys");
        let hall = &s.project().track(keys).unwrap().bus.effects[0];
        assert!(hall.params["mix"] < 0.9, "{f}");
    }

    #[test]
    fn an_inverted_side_is_a_mono_problem() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Phasey", "instrument": "basic", "notes": "C3:4" }),
        );
        s.ok(
            "add_effect",
            json!({ "track": "Phasey", "effect": "fx.utility", "params": { "invert_r": 1.0 } }),
        );
        let v = s.ok(
            "analyse_mix_issues",
            json!({ "seconds": 2.0, "kinds": ["mono"] }),
        );
        assert!(kinds(&v).contains(&"mono".to_string()), "{v}");
        s.ok("fix_mix", json!({ "seconds": 2.0, "kinds": ["mono"] }));
        let t = track_id(&s, "Phasey");
        assert!(s
            .project()
            .track(t)
            .unwrap()
            .bus
            .effects
            .iter()
            .any(|d| d.name == super::UTILITY_NAME));
        assert!(s
            .call("analyse_mix_issues", json!({ "kinds": ["loud"] }))
            .is_err());
    }
}
