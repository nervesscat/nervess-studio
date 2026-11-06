//! Mastering checks: is the mix ready to ship? Measures the master's loudness, true peak, tonal
//! balance and stereo image against a delivery target and says what to change, in words an
//! agent can act on.

use super::analysis::{db, solo};
use super::render::{range, SAMPLE_RATE};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Project, Source};
use studio_engine::analysis::{analyze, spectrum_bands, Band};
use studio_engine::loudness::{measure, LoudnessReport};
use studio_engine::Stereo;

/// Delivery targets: name, integrated loudness (LUFS), true-peak ceiling (dBTP), what it is.
const TARGETS: [(&str, f32, f32, &str); 7] = [
    ("streaming", -14.0, -1.0, "streaming services in general"),
    ("spotify", -14.0, -1.0, "Spotify's normalization"),
    ("apple_music", -16.0, -1.0, "Apple Music's Sound Check"),
    ("youtube", -14.0, -1.0, "YouTube's normalization"),
    ("club", -8.0, -0.3, "a loud club master"),
    ("broadcast_ebu", -23.0, -1.0, "EBU R128 broadcast"),
    ("podcast", -16.0, -1.0, "podcasts"),
];

/// Integrated loudness within this many LU of the target is on target.
const LOUDNESS_TOLERANCE: f32 = 1.0;
/// EBU R128 allows less.
const BROADCAST_TOLERANCE: f32 = 0.5;

/// A balanced mix per band of [`studio_engine::analysis::BANDS`]: the expected level relative
/// to the others (dB; a pink spectrum, equal energy per octave, tilted darker the way finished
/// mixes are) and how far either side still reads as balanced.
const REFERENCE: [(&str, f32, f32); 6] = [
    ("sub", -4.0, 6.0),
    ("bass", 1.0, 5.0),
    ("low_mid", -3.0, 4.0),
    ("mid", 0.0, 4.0),
    ("high_mid", -4.0, 5.0),
    ("air", -9.0, 6.0),
];

fn round1(x: f32) -> f64 {
    db(x)
}

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "check_master",
        description: "Is the mix ready to ship? Renders the master (or one `track` alone, through the master chain) and checks it against a delivery `target`: \"streaming\" (default) / \"spotify\" / \"youtube\" -14 LUFS and -1 dBTP, \"apple_music\" -16 / -1, \"podcast\" -16 / -1, \"club\" -8 / -0.3, \"broadcast_ebu\" -23 / -1; `lufs` and `true_peak` override either number. Returns verdicts with what to change: `loudness` (integrated LUFS vs target, within 1 LU is on target, 0.5 for broadcast; `verdict` e.g. \"too quiet by 4.2 LU\", `suggest`), `true_peak` (dBTP vs ceiling, 4x oversampled), `dynamics` (loudness range LU, loudest 3 s), `tonal` (each band's deviation from a balanced mix in dB after lining the bands up on their median, flags muddy / boomy / thin / harsh / bright / dull, and `notes` with the band, how far off and what to cut or boost), and `stereo` (correlation with a verdict). `ok` is true when loudness, true peak and tonal balance all pass. Nothing in the project changes.",
        input_schema: || json!({
            "type": "object",
            "properties": {
                "target": { "type": "string", "enum": TARGETS.iter().map(|t| t.0).collect::<Vec<_>>(), "description": "Delivery target, default streaming" },
                "lufs": { "type": "number", "description": "Custom integrated loudness target (LUFS), overrides the target's" },
                "true_peak": { "type": "number", "description": "Custom true-peak ceiling (dBTP), overrides the target's" },
                "track": { "description": "Track id or name to check alone; omit for the master" },
                "from_beats": { "type": "number", "description": "Where to start, default 0" },
                "seconds": { "type": "number", "description": "How long; default to the end plus a 2 s tail" }
            }
        }),
        call: check_master,
    }]
}

/// What a check is measured against.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Target {
    pub name: &'static str,
    pub lufs: f32,
    pub true_peak: f32,
    pub tolerance: f32,
}

fn target(args: &Value) -> Result<Target, String> {
    let name = args::opt_str(args, "target")?.unwrap_or("streaming");
    let &(name, lufs, true_peak, _) = TARGETS.iter().find(|t| t.0 == name).ok_or_else(|| {
        let names: Vec<&str> = TARGETS.iter().map(|t| t.0).collect();
        format!("`target` is one of {}, got {name:?}", names.join(", "))
    })?;
    let custom_lufs = args::opt_f64(args, "lufs")?;
    let custom_tp = args::opt_f64(args, "true_peak")?;
    if custom_lufs.is_some_and(|l| !(-70.0..=0.0).contains(&l)) {
        return Err("`lufs` is between -70 and 0".into());
    }
    if custom_tp.is_some_and(|t| !(-20.0..=0.0).contains(&t)) {
        return Err("`true_peak` is between -20 and 0 dBTP".into());
    }
    let custom = custom_lufs.is_some() || custom_tp.is_some();
    Ok(Target {
        name: if custom { "custom" } else { name },
        lufs: custom_lufs.map_or(lufs, |l| l as f32),
        true_peak: custom_tp.map_or(true_peak, |t| t as f32),
        tolerance: if name == "broadcast_ebu" {
            BROADCAST_TOLERANCE
        } else {
            LOUDNESS_TOLERANCE
        },
    })
}

/// The master limiter, if the master chain has one: its name, input and ceiling.
fn master_limiter(p: &Project) -> Option<(String, f32, f32)> {
    p.master
        .effects
        .iter()
        .find(|d| !d.bypass && d.kind.contains("limiter"))
        .map(|d| {
            let get = |k: &str, default: f32| d.params.get(k).copied().unwrap_or(default);
            let default_ceiling = studio_engine::device_info(&d.kind)
                .and_then(|i| i.params.iter().find(|p| p.id == "ceiling"))
                .map_or(-1.0, |p| p.default);
            (
                d.name.clone(),
                get("input", 0.0),
                get("ceiling", default_ceiling),
            )
        })
}

fn loudness_verdict(r: &LoudnessReport, t: &Target, limiter: Option<&(String, f32, f32)>) -> Value {
    let Some(lufs) = r.integrated else {
        return json!({
            "lufs": null, "target": t.lufs, "ok": false,
            "verdict": "silent: nothing above the -70 LUFS gate",
            "suggest": "check that tracks have notes or audio and are not muted",
        });
    };
    let off = lufs - t.lufs;
    let headroom = t.true_peak - r.true_peak_dbtp;
    let (ok, verdict, suggest) = if off.abs() <= t.tolerance {
        (
            true,
            format!("on target ({:+.1} LU)", off),
            "leave the level as it is".to_string(),
        )
    } else if off < 0.0 {
        let need = -off;
        let suggest = if headroom >= need {
            format!(
                "raise the master volume ~{need:.1} dB: the true peak has {headroom:.1} dB to the ceiling"
            )
        } else if let Some((name, input, ceiling)) = limiter {
            format!(
                "raise the master limiter ({name}) input ~{need:.1} dB (from {input:.1} to {:.1}), ceiling at {:.1} dB",
                input + need,
                ceiling.min(t.true_peak)
            )
        } else {
            format!(
                "add fx.master_limiter (true-peak) to the master with its ceiling at {:.1} dB and its input ~{need:.1} dB up: the peaks only have {:.1} dB of headroom",
                t.true_peak,
                headroom.max(0.0)
            )
        };
        (false, format!("too quiet by {need:.1} LU"), suggest)
    } else {
        let suggest = match limiter {
            Some((name, input, _)) if *input >= off => format!(
                "lower the master limiter ({name}) input ~{off:.1} dB (from {input:.1} to {:.1})",
                input - off
            ),
            _ => format!("lower the master volume ~{off:.1} dB"),
        };
        let mut verdict = format!("too loud by {off:.1} LU");
        if t.name != "club" && t.name != "custom" && t.name != "broadcast_ebu" {
            verdict.push_str(
                ": the platform will turn it down, so the extra loudness only costs dynamics",
            );
        }
        (false, verdict, suggest)
    };
    json!({
        "lufs": round1(lufs),
        "target": t.lufs,
        "ok": ok,
        "verdict": verdict,
        "suggest": suggest,
    })
}

fn true_peak_verdict(r: &LoudnessReport, t: &Target) -> Value {
    let tp = r.true_peak_dbtp;
    let over = tp - t.true_peak;
    let (ok, verdict, suggest) = if r.integrated.is_none() && tp < -100.0 {
        (true, "silent".to_string(), None)
    } else if over > 0.05 {
        (
            false,
            format!("over the ceiling by {over:.1} dB"),
            Some(format!(
                "set the master limiter's ceiling to {:.1} dB or lower (true peaks overshoot sample peaks), or lower the master ~{over:.1} dB",
                t.true_peak - 0.2
            )),
        )
    } else {
        (true, format!("under the ceiling by {:.1} dB", -over), None)
    };
    let mut v = json!({
        "dbtp": round1(tp.max(-180.0)),
        "ceiling": t.true_peak,
        "ok": ok,
        "verdict": verdict,
    });
    if let Some(s) = suggest {
        v["suggest"] = json!(s);
    }
    v
}

/// The tonal balance against [`REFERENCE`]: each band's deviation after lining all of them up
/// on their median deviation, so an overall level does not count, and what it sounds like.
pub(crate) fn tonal(bands: &[Band]) -> Value {
    if bands.iter().all(|b| b.rms_db < -100.0) {
        return Value::Null;
    }
    let raw: Vec<f32> = REFERENCE
        .iter()
        .map(|&(name, expected, _)| {
            let b = bands.iter().find(|b| b.name == name);
            b.map_or(-180.0, |b| b.rms_db.max(-120.0)) - expected
        })
        .collect();
    let mut sorted = raw.clone();
    sorted.sort_by(f32::total_cmp);
    let median = (sorted[2] + sorted[3]) / 2.0;
    let dev: Vec<f32> = raw.iter().map(|d| d - median).collect();
    let over = |i: usize| (dev[i] > REFERENCE[i].2).then_some(dev[i]);
    let under = |i: usize| (dev[i] < -REFERENCE[i].2).then_some(-dev[i]);
    let mut notes = Vec::new();
    let mut note = |cond: Option<f32>, band: &str, what: &str, fix: &str| {
        if let Some(d) = cond {
            notes.push((d, format!("{band} {d:.0} dB {what}; {fix}")));
        }
    };
    // sub, bass, low_mid, mid, high_mid, air
    let sub_heavy = over(0);
    let boomy = over(1);
    let muddy = over(2);
    let boxy = over(3);
    let harsh = over(4);
    let bright = over(5).or(harsh.filter(|_| dev[5] > 0.0));
    let thin = under(1).or(under(0).filter(|_| dev[1] < 0.0));
    let dull = under(5).or(under(4).filter(|_| dev[5] < 0.0));
    let hollow = under(3);
    note(
        sub_heavy,
        "sub",
        "above a balanced mix: rumbly",
        "high-pass non-bass tracks at 30-40 Hz, or lower the sub on the bass/kick",
    );
    note(
        boomy,
        "bass",
        "above a balanced mix: boomy",
        "cut 80-200 Hz on the bass or kick, or lower them",
    );
    note(
        muddy,
        "low_mid",
        "above a balanced mix: muddy",
        "cut 250-500 Hz (pads, guitars, keys, the bass's upper harmonics)",
    );
    note(
        boxy,
        "mid",
        "above a balanced mix: boxy, honky",
        "cut 500 Hz-1.5 kHz a little on the busiest tracks",
    );
    note(
        harsh,
        "high_mid",
        "above a balanced mix: harsh",
        "cut 2-5 kHz on leads and cymbals, or tame them with fx.deesser",
    );
    note(
        over(5),
        "air",
        "above a balanced mix: bright, hissy",
        "shelve down above 8 kHz or lower hats and cymbals",
    );
    note(
        under(1),
        "bass",
        "below a balanced mix: thin",
        "boost 60-200 Hz on the bass or kick, or turn them up",
    );
    note(
        under(0).filter(|_| under(1).is_none()),
        "sub",
        "below a balanced mix: no deep low end",
        "boost 40-60 Hz on the bass or add a sub layer",
    );
    note(
        under(2),
        "low_mid",
        "below a balanced mix: scooped, cold",
        "ease cuts at 250-500 Hz or bring up the body of keys and pads",
    );
    note(
        hollow,
        "mid",
        "below a balanced mix: hollow, the lead may be buried",
        "boost 500 Hz-2 kHz on the lead or vocal, or turn it up",
    );
    note(
        under(4),
        "high_mid",
        "below a balanced mix: dull, unclear",
        "boost 2-5 kHz on the lead for presence",
    );
    note(
        under(5),
        "air",
        "below a balanced mix: dark",
        "shelve up above 8 kHz on the master or the hats",
    );
    notes.sort_by(|a, b| b.0.total_cmp(&a.0));
    let deviation: serde_json::Map<String, Value> = REFERENCE
        .iter()
        .zip(&dev)
        .map(|(r, &d)| (r.0.to_string(), json!(round1(d))))
        .collect();
    json!({
        "balanced": notes.is_empty(),
        "muddy": muddy.is_some(),
        "boomy": boomy.is_some(),
        "thin": thin.is_some(),
        "harsh": harsh.is_some(),
        "bright": bright.is_some(),
        "dull": dull.is_some(),
        "deviation_db": deviation,
        "notes": notes.into_iter().map(|n| n.1).collect::<Vec<_>>(),
    })
}

fn stereo_verdict(correlation: f32) -> Value {
    let verdict = if correlation < 0.0 {
        "out of phase: parts will cancel in mono; check polarity and very wide stereo effects"
    } else if correlation < 0.3 {
        "very wide: check it in mono, keep the bass and kick centred"
    } else if correlation > 0.95 {
        "near mono: pan or widen some parts (chorus, stereo delay, reverb) for space"
    } else {
        "healthy width"
    };
    json!({
        "correlation": (correlation * 100.0).round() / 100.0,
        "ok": correlation >= 0.0,
        "verdict": verdict,
    })
}

/// The full check of rendered `audio` against `t`.
pub(crate) fn check(audio: &Stereo, t: &Target, limiter: Option<&(String, f32, f32)>) -> Value {
    let r = measure(audio);
    let a = analyze(audio);
    let tonal = tonal(&spectrum_bands(audio));
    let loudness = loudness_verdict(&r, t, limiter);
    let true_peak = true_peak_verdict(&r, t);
    let ok = loudness["ok"] == true
        && true_peak["ok"] == true
        && tonal["balanced"].as_bool().unwrap_or(false);
    json!({
        "target": t.name,
        "ok": ok,
        "loudness": loudness,
        "true_peak": true_peak,
        "dynamics": {
            "lra": r.lra.map(round1),
            "short_term_max_lufs": r.short_term_max.map(round1),
            "momentary_max_lufs": r.momentary_max.map(round1),
        },
        "tonal": tonal,
        "stereo": stereo_verdict(a.stereo_correlation),
    })
}

fn check_master(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let (from, seconds) = range(args)?;
    let t = target(args)?;
    let p = ctx.session.project();
    let (what, audio) = match args.get("track") {
        None | Some(Value::Null) => (
            "master".to_string(),
            studio_engine::render(p, SAMPLE_RATE, from, seconds),
        ),
        Some(v) => {
            let id = resolve::track(p, v)?;
            let name = p.track(id).map(|t| t.name.clone()).unwrap_or_default();
            (
                name,
                studio_engine::render(&solo(p, id), SAMPLE_RATE, from, seconds),
            )
        }
    };
    let limiter = master_limiter(p);
    let mut out = check(&audio, &t, limiter.as_ref());
    out["checked"] = json!(what);
    out["seconds"] = json!((audio.seconds() * 10.0).round() / 10.0);
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "seconds": audio.seconds(), "tool": "check_master", "target": what }),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Studio;

    const STREAMING: Target = Target {
        name: "streaming",
        lufs: -14.0,
        true_peak: -1.0,
        tolerance: LOUDNESS_TOLERANCE,
    };

    /// Sines at (frequency, amplitude), summed, the same in both channels.
    fn tones(parts: &[(f32, f32)], seconds: f32) -> Stereo {
        let sr = SAMPLE_RATE;
        let n = (seconds * sr as f32) as usize;
        let s: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / sr as f32;
                parts
                    .iter()
                    .map(|&(f, a)| a * (std::f32::consts::TAU * f * t).sin())
                    .sum()
            })
            .collect();
        Stereo {
            sample_rate: sr,
            left: s.clone(),
            right: s,
        }
    }

    /// A spread of tones roughly like a balanced mix.
    fn balanced(gain: f32) -> Vec<(f32, f32)> {
        [
            (45.0, 0.25),
            (110.0, 0.5),
            (350.0, 0.25),
            (1_000.0, 0.35),
            (3_500.0, 0.2),
            (10_000.0, 0.1),
        ]
        .iter()
        .map(|&(f, a)| (f, a * gain))
        .collect()
    }

    #[test]
    fn a_quiet_sine_is_too_quiet_for_streaming() {
        let v = check(&tones(&[(1_000.0, 0.03)], 1.0), &STREAMING, None);
        let l = &v["loudness"];
        assert_eq!(l["ok"], false, "{v}");
        let verdict = l["verdict"].as_str().unwrap();
        assert!(verdict.starts_with("too quiet by"), "{verdict}");
        // -30 dBFS sine: about -30 LUFS, 16 LU short.
        let lufs = l["lufs"].as_f64().unwrap();
        assert!((lufs + 30.3).abs() < 1.0, "{lufs}");
        // Plenty of peak headroom: just turn it up.
        assert!(
            l["suggest"].as_str().unwrap().contains("master volume"),
            "{l}"
        );
        assert_eq!(v["true_peak"]["ok"], true);
        assert!(v["stereo"]["verdict"]
            .as_str()
            .unwrap()
            .starts_with("near mono"));
        // A full-scale sine is too loud and over the ceiling.
        let v = check(&tones(&[(1_000.0, 1.0)], 1.0), &STREAMING, None);
        assert!(v["loudness"]["verdict"]
            .as_str()
            .unwrap()
            .starts_with("too loud"));
        assert_eq!(
            v["true_peak"]["verdict"], "over the ceiling by 1.0 dB",
            "{v}"
        );
        assert_eq!(v["ok"], false);
    }

    #[test]
    fn heavy_low_mids_read_muddy_and_a_spread_reads_balanced() {
        let v = check(&tones(&balanced(0.5), 1.0), &STREAMING, None);
        assert_eq!(v["tonal"]["balanced"], true, "{v}");
        let mut parts = balanced(0.5);
        parts[2].1 *= 4.0; // low_mid +12 dB
        let v = check(&tones(&parts, 1.0), &STREAMING, None);
        let t = &v["tonal"];
        assert_eq!(t["muddy"], true, "{t}");
        assert_eq!(t["bright"], false, "{t}");
        let notes = t["notes"].as_array().unwrap();
        assert!(notes[0].as_str().unwrap().starts_with("low_mid"), "{t}");
        assert!(notes[0].as_str().unwrap().contains("cut 250-500 Hz"), "{t}");
        assert_eq!(
            check(&tones(&[], 0.5), &STREAMING, None)["tonal"],
            Value::Null
        );
    }

    #[test]
    fn check_master_tool_targets_and_tracks() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "notes": "C2:4 C2:4" }),
        );
        let before = s.project().clone();
        let v = s.ok(
            "check_master",
            json!({ "seconds": 2.0, "target": "broadcast_ebu" }),
        );
        assert_eq!(s.project(), &before, "checking changes nothing");
        assert_eq!(v["target"], "broadcast_ebu");
        assert_eq!(v["loudness"]["target"], -23.0);
        assert!(v["loudness"]["lufs"].as_f64().is_some(), "{v}");
        let v = s.ok(
            "check_master",
            json!({ "seconds": 2.0, "track": "bass", "lufs": -10.0 }),
        );
        assert_eq!(v["checked"], "Bass");
        assert_eq!(v["target"], "custom");
        assert_eq!(v["loudness"]["target"], -10.0);
        assert_eq!(v["true_peak"]["ceiling"], -1.0);
        assert!(s
            .call("check_master", json!({ "target": "vinyl" }))
            .is_err());
        assert!(s.call("check_master", json!({ "track": "Nope" })).is_err());
    }
}
