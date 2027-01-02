//! Listening without ears: per-track levels, the balance across frequency bands, and the
//! loudness of each section.
//!
//! Every measurement renders a clone of the project; per-track renders mute the other tracks on
//! that clone (solo semantics) and never touch the session.

use super::render::{bar_frames, range, SAMPLE_RATE};
use crate::notation::{format_position, Bars, Meter};
use crate::{resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Id, Project, Source};
use studio_engine::analysis::{
    analyze, dominant_bands, loudness_lufs, spectrum_bands, to_db, Analysis, Band,
};
use studio_engine::loudness::{measure, LoudnessReport};
use studio_engine::Stereo;

/// Bands within this many dB of a track's loudest band are its dominant ones.
pub(crate) const DOMINANT_WITHIN_DB: f32 = 6.0;
/// Bars per section when the project has no markers.
const SECTION_BARS: usize = 8;
/// Most sections one analysis lists (600 s at 999 bpm is about 300).
const MAX_SECTIONS: usize = 1000;

fn range_props() -> Value {
    json!({
        "from_beats": { "type": "number", "description": "Where to start, default 0" },
        "seconds": { "type": "number", "description": "How long; default to the end plus a 2 s tail" }
    })
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "analyze_mix",
            description: "Render the project (or a range) offline and report the mix compactly, in dB rounded to 0.1. `master`: peak, RMS, integrated loudness (LUFS, BS.1770 gated), true_peak_dbtp (BS.1770-4, 4x oversampled: keep it under -1 for streaming), short_term_max_lufs (the loudest 3 s), lra (loudness range in LU after EBU Tech 3342, null under 3 s), clipped samples, stereo correlation and the energy in six bands (sub 20-60 Hz, bass 60-250, low_mid 250-500, mid 500-2k, high_mid 2k-6k, air 6k-20k; rel_db is relative to the loudest band, peak_db and crest_db show short sounds that RMS hides). `tracks`: each track rendered alone through its own chain and fader, before the master effects and fader (what it sends into the master bus, so a master limiter does not hide a hot track; a return track is measured with the tracks that send to it feeding it, i.e. its wet signal), with peak, RMS and its dominant bands (within 6 dB of its loudest). `sections`: peak, RMS and loudness from each marker to the next, or per 8 bars without markers (the render tail joins the last section). Nothing in the project changes.",
            input_schema: || {
                let mut props = range_props();
                props["tracks"] = json!({ "type": "boolean", "description": "Measure each track alone (one render per track), default true" });
                json!({ "type": "object", "properties": props })
            },
            call: analyze_mix,
        },
        Tool {
            name: "spectrum",
            description: "Energy in six frequency bands (sub 20-60 Hz, bass 60-250, low_mid 250-500, mid 500-2k, high_mid 2k-6k, air 6k-20k) of the master, or of one `track` (id or name) rendered alone, before the master effects. Each band has rms_db, rel_db (relative to the loudest band), peak_db and crest_db (peak minus RMS: short sounds such as hats read low in RMS but high in crest, so judge brightness from both); `dominant` lists the bands within 6 dB of the loudest.",
            input_schema: || {
                let mut props = range_props();
                props["track"] = json!({ "description": "Track id or name; omit for the master" });
                json!({ "type": "object", "properties": props })
            },
            call: spectrum,
        },
    ]
}

/// A clone of `p` in which only `track` is audible (unmuted even if it was muted), through the
/// groups it sits in; a group is audible with the tracks in it.
pub(crate) fn solo(p: &Project, track: Id) -> Project {
    // The track sounds through its groups, and a group through the tracks in it: those stay
    // unmuted (a muted group would silence what it holds).
    let up = p.ancestors(track);
    let heard: Vec<bool> = p
        .tracks
        .iter()
        .map(|t| t.id == track || up.contains(&t.id) || p.ancestors(t.id).contains(&track))
        .collect();
    let mut p = p.clone();
    for (t, heard) in p.tracks.iter_mut().zip(heard) {
        t.solo = false;
        t.mute = !heard;
    }
    p
}

/// `f` of each item, on up to [`studio_engine::default_threads`] threads at once, in order: one
/// offline render per track runs on one core, so measuring tracks side by side is what makes
/// a many-track analysis quick.
pub(crate) fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;
    let threads = studio_engine::default_threads().clamp(1, items.len().max(1));
    if threads == 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<R>>> = Mutex::new((0..items.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                let r = f(item);
                out.lock().expect("no worker panics holding it")[i] = Some(r);
            });
        }
    });
    out.into_inner()
        .expect("workers are done")
        .into_iter()
        .map(|r| r.expect("every item was measured"))
        .collect()
}

/// [`solo`] with the master effects and fader left out: the track as it reaches the master bus,
/// so a master limiter does not hide how hot it is. A return track is soloed instead of muting
/// the rest, so the tracks sending to it keep feeding it and its wet signal is what is measured
/// (muting them would silence it).
fn pre_master(p: &Project, track: Id) -> Project {
    let is_return = p
        .track(track)
        .is_some_and(|t| t.kind == studio_core::TrackKind::Return);
    let mut p = if is_return {
        let mut p = p.clone();
        for t in &mut p.tracks {
            t.solo = t.id == track;
            if t.id == track {
                t.mute = false;
            }
        }
        p
    } else {
        solo(p, track)
    };
    p.master.effects.clear();
    p.master.volume_db = 0.0;
    p
}

/// A level in dB as JSON, rounded to 0.1 (via f64, so it prints as `-12.3`, not `-12.300000190734863`).
pub(crate) fn db(x: f32) -> f64 {
    (x as f64 * 10.0).round() / 10.0
}

pub(crate) fn lufs(x: Option<f32>) -> Option<f64> {
    x.map(db)
}

pub(crate) fn bands_json(bands: &[Band]) -> Value {
    Value::Array(
        bands
            .iter()
            .map(|b| {
                json!({
                    "name": b.name,
                    "rms_db": db(b.rms_db),
                    "rel_db": db(b.rel_db),
                    "peak_db": db(b.peak_db),
                    "crest_db": db((b.peak_db - b.rms_db).max(0.0)),
                })
            })
            .collect(),
    )
}

fn slice(a: &Stereo, from: usize, to: usize) -> Stereo {
    let to = to.min(a.len());
    let from = from.min(to);
    Stereo {
        sample_rate: a.sample_rate,
        left: a.left[from..to].to_vec(),
        right: a.right[from..to].to_vec(),
    }
}

pub(crate) fn peak_rms(a: &Stereo) -> (f64, f64) {
    let mut peak = 0f32;
    let mut sum = 0f64;
    for (&l, &r) in a.left.iter().zip(&a.right) {
        peak = peak.max(l.abs()).max(r.abs());
        sum += (l * l + r * r) as f64 * 0.5;
    }
    let rms = (sum / a.len().max(1) as f64).sqrt() as f32;
    (db(to_db(peak)), db(to_db(rms)))
}

/// Sections of the rendered range: from each marker to the next (with a leading "start" section
/// when the first marker is not at the top), or every [`SECTION_BARS`] bars. Without markers the
/// render tail after the song's last clip joins the last section instead of opening its own
/// (a 16-bar song is "bars 1-8" and "bars 9-16", not also "bars 17-24").
fn sections(p: &Project, audio: &Stereo, from: f64) -> Vec<Value> {
    let ruler = Bars::of(p);
    let start = p.beats_to_seconds(from);
    let end = p.seconds_to_beats(start + audio.seconds());
    let mut starts: Vec<(String, f64)> = if p.markers.is_empty() {
        // From the section the range starts in, not from beat 0: a start far into the song
        // would otherwise list every section before it (billions for `from_beats: 1e12`).
        let group = SECTION_BARS as f64;
        let first = ((ruler.locate(from).0 - 1.0) / group).floor();
        let song_end = p.length_beats();
        // A range that starts past the song keeps its sections: it has no song to fold into.
        let stop = if song_end > from {
            end.min(song_end - 1e-9)
        } else {
            end
        };
        (0..MAX_SECTIONS)
            .map(|i| (first + i as f64) * group + 1.0)
            .map(|bar| (bar, ruler.bar(bar).0))
            .take_while(|&(_, b)| b < stop)
            .map(|(bar, b)| {
                let bar = bar as usize;
                let last = bar.saturating_add(SECTION_BARS - 1);
                (format!("bars {bar}-{last}"), b)
            })
            .collect()
    } else {
        let mut m: Vec<(String, f64)> =
            p.markers.iter().map(|m| (m.name.clone(), m.beat)).collect();
        m.sort_by(|a, b| a.1.total_cmp(&b.1));
        if m[0].1 > 0.0 {
            m.insert(0, ("start".into(), 0.0));
        }
        m
    };
    starts.push((String::new(), f64::INFINITY));
    let frame = |beat: f64| {
        ((p.beats_to_seconds(beat) - start).max(0.0) * audio.sample_rate as f64).round() as usize
    };
    starts
        .windows(2)
        .filter(|w| w[1].1 > from && w[0].1 < end)
        .filter_map(|w| {
            let part = slice(audio, frame(w[0].1), frame(w[1].1.min(end)));
            if part.is_empty() {
                return None;
            }
            let (peak_db, rms_db) = peak_rms(&part);
            Some(json!({
                "name": w[0].0,
                "start": format_position(w[0].1, &ruler),
                "peak_db": peak_db,
                "rms_db": rms_db,
                "loudness_lufs": lufs(loudness_lufs(&part)),
            }))
        })
        .collect()
}

fn analyze_mix(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let (from, seconds) = range(args)?;
    let per_track = crate::args::bool_or(args, "tracks", true)?;
    let p = ctx.session.project();
    // The mix and each track alone render side by side; a clone keeps the project's length,
    // so every render covers the same range.
    let mut jobs: Vec<Option<Project>> = vec![None];
    if per_track {
        jobs.extend(p.tracks.iter().map(|t| Some(pre_master(p, t.id))));
    }
    enum Measured {
        Mix(Box<(Stereo, Analysis, LoudnessReport, Vec<Band>)>),
        Track((f64, f64), Vec<&'static str>),
    }
    let mut measured = par_map(&jobs, |job| match job {
        None => {
            let audio = studio_engine::render(p, SAMPLE_RATE, from, seconds);
            // Three passes over the whole mix: side by side too.
            let (a, loud, bands) = std::thread::scope(|s| {
                let a = s.spawn(|| analyze(&audio));
                let loud = s.spawn(|| measure(&audio));
                let bands = spectrum_bands(&audio);
                (a.join().unwrap(), loud.join().unwrap(), bands)
            });
            Measured::Mix(Box::new((audio, a, loud, bands)))
        }
        Some(q) => {
            let audio = studio_engine::render(q, SAMPLE_RATE, from, seconds);
            Measured::Track(
                peak_rms(&audio),
                dominant_bands(&spectrum_bands(&audio), DOMINANT_WITHIN_DB),
            )
        }
    })
    .into_iter();
    let Some(Measured::Mix(mix)) = measured.next() else {
        unreachable!("the mix is the first job")
    };
    let (audio, a, loud, bands) = *mix;
    let seconds = audio.seconds();
    let master = json!({
        "peak_db": db(a.peak_db),
        "rms_db": db(a.rms_db),
        "loudness_lufs": lufs(a.loudness_lufs),
        "true_peak_dbtp": db(loud.true_peak_dbtp),
        "short_term_max_lufs": lufs(loud.short_term_max),
        "lra": lufs(loud.lra),
        "clipped_samples": a.clipped_samples,
        "stereo_correlation": (a.stereo_correlation * 100.0).round() / 100.0,
        "bands": bands_json(&bands),
    });
    let tracks: Vec<Value> = p
        .tracks
        .iter()
        .zip(measured)
        .map(|(t, m)| {
            let Measured::Track((peak_db, rms_db), dominant) = m else {
                unreachable!("one mix, then the tracks")
            };
            let mut v = json!({
                "id": t.id,
                "name": t.name,
                "peak_db": peak_db,
                "rms_db": rms_db,
                "dominant": dominant,
            });
            if t.mute {
                v["muted"] = json!(true);
            }
            v
        })
        .collect();
    let out = json!({
        "seconds": (seconds * 10.0).round() / 10.0,
        "master": master,
        "tracks": tracks,
        "sections": sections(p, &audio, from),
        "bar_seconds": (bar_frames(p) as f64 / SAMPLE_RATE as f64 * 100.0).round() / 100.0,
    });
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "seconds": seconds, "tool": "analyze_mix" }),
    );
    Ok(out)
}

fn spectrum(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let (from, seconds) = range(args)?;
    let p = ctx.session.project();
    let (target, audio) = match args.get("track") {
        None | Some(Value::Null) => (
            "master".to_string(),
            studio_engine::render(p, SAMPLE_RATE, from, seconds),
        ),
        Some(v) => {
            let id = resolve::track(p, v)?;
            let name = p.track(id).map(|t| t.name.clone()).unwrap_or_default();
            (
                name,
                studio_engine::render(&pre_master(p, id), SAMPLE_RATE, from, seconds),
            )
        }
    };
    let bands = spectrum_bands(&audio);
    let out = json!({
        "target": target,
        "seconds": (audio.seconds() * 10.0).round() / 10.0,
        "bands": bands_json(&bands),
        "dominant": dominant_bands(&bands, DOMINANT_WITHIN_DB),
    });
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "seconds": audio.seconds(), "tool": "spectrum", "target": target }),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::{json, Value};

    fn studio() -> Studio {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "notes": "C1:4 C1:4" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C6:1*8" }),
        );
        s
    }

    fn band<'a>(bands: &'a Value, name: &str) -> &'a Value {
        bands
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["name"] == name)
            .unwrap()
    }

    #[test]
    fn analyze_mix_reports_master_tracks_and_sections() {
        let mut s = studio();
        let before = s.project().clone();
        let v = s.ok("analyze_mix", json!({ "seconds": 4.0 }));
        assert_eq!(s.project(), &before, "measuring changes nothing");
        assert!(v["master"]["peak_db"].as_f64().unwrap() > -40.0);
        let m = &v["master"];
        let lufs = m["loudness_lufs"].as_f64().unwrap();
        assert!(m["true_peak_dbtp"].as_f64().unwrap() >= m["peak_db"].as_f64().unwrap() - 0.1);
        assert!(
            m["short_term_max_lufs"].as_f64().unwrap() >= lufs - 0.1,
            "{m}"
        );
        assert!(m["lra"].as_f64().unwrap() >= 0.0, "{m}");
        assert_eq!(v["master"]["bands"].as_array().unwrap().len(), 6);
        let tracks = v["tracks"].as_array().unwrap();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0]["name"], "Bass");
        let low = tracks[0]["dominant"][0].as_str().unwrap();
        assert!(["sub", "bass"].contains(&low), "{low}");
        let high = tracks[1]["dominant"][0].as_str().unwrap();
        assert!(["high_mid", "air", "mid"].contains(&high), "{high}");
        // No markers: one 8-bar section for 4 seconds.
        assert_eq!(v["sections"].as_array().unwrap().len(), 1);
        assert_eq!(v["sections"][0]["name"], "bars 1-8");

        s.ok(
            "execute",
            json!({ "commands": [{ "type": "add_marker", "beat": 4.0, "name": "Drop" }] }),
        );
        let v = s.ok("analyze_mix", json!({ "seconds": 4.0, "tracks": false }));
        let sections = v["sections"].as_array().unwrap();
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0]["name"], "start");
        assert_eq!(sections[1]["name"], "Drop");
        assert_eq!(sections[1]["start"], "2.1");
        assert!(v["tracks"].as_array().unwrap().is_empty());
    }

    #[test]
    fn the_render_tail_joins_the_last_section() {
        let mut s = Studio::new();
        // 16 bars; the default render adds a 2 s tail that reaches into bar 17.
        s.ok(
            "create_track",
            json!({ "name": "Pad", "instrument": "basic", "notes": "C4:4*16" }),
        );
        let v = s.ok("analyze_mix", json!({ "tracks": false }));
        let names: Vec<&str> = v["sections"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["bars 1-8", "bars 9-16"], "{v}");
    }

    #[test]
    fn sections_start_where_the_range_does() {
        let mut s = studio();
        let v = s.ok(
            "analyze_mix",
            json!({ "from_beats": 64.0, "seconds": 1.0, "tracks": false }),
        );
        let sections = v["sections"].as_array().unwrap();
        assert_eq!(sections.len(), 1, "{v}");
        assert_eq!(sections[0]["name"], "bars 17-24");
        // Far past the end used to list every section from bar 1: billions, aborting the studio.
        let v = s.ok(
            "analyze_mix",
            json!({ "from_beats": 1e12, "seconds": 0.1, "tracks": false }),
        );
        assert!(v["sections"].as_array().unwrap().len() <= 1, "{v}");
        let v = s.ok(
            "analyze_mix",
            json!({ "from_beats": 1e300, "seconds": 0.1, "tracks": false }),
        );
        assert!(v["sections"].is_array());
    }

    #[test]
    fn tracks_are_measured_before_the_master_chain() {
        let mut s = studio();
        let before = s.ok("analyze_mix", json!({ "seconds": 2.0 }));
        s.ok(
            "add_effect",
            json!({ "track": "master", "effect": "fx.limiter" }),
        );
        s.ok("mix", json!({ "master_volume_db": -12.0 }));
        let after = s.ok("analyze_mix", json!({ "seconds": 2.0 }));
        let peak = |v: &Value, i: usize| v["tracks"][i]["peak_db"].as_f64().unwrap();
        let master = |v: &Value| v["master"]["peak_db"].as_f64().unwrap();
        assert!(master(&after) < master(&before) - 11.0, "{before} {after}");
        for i in 0..2 {
            assert!(
                (peak(&after, i) - peak(&before, i)).abs() < 0.2,
                "{before} {after}"
            );
        }
    }

    #[test]
    fn spectrum_of_master_and_one_track() {
        let mut s = studio();
        let bass = s.ok("spectrum", json!({ "track": "bass", "seconds": 2.0 }));
        assert_eq!(bass["target"], "Bass");
        let lead = s.ok("spectrum", json!({ "track": "Lead", "seconds": 2.0 }));
        let master = s.ok("spectrum", json!({ "seconds": 2.0 }));
        assert_eq!(master["target"], "master");
        let db = |v: &Value, b: &str| band(&v["bands"], b)["rms_db"].as_f64().unwrap();
        assert!(db(&bass, "bass") > db(&lead, "bass") + 20.0);
        assert!(db(&lead, "mid") > db(&bass, "mid") + 10.0);
        assert_eq!(lead["dominant"][0], "mid");
        assert!(db(&master, "bass") >= db(&bass, "bass") - 1.0);
        assert!(s.call("spectrum", json!({ "track": "Nope" })).is_err());
    }
    #[test]
    fn a_return_is_measured_with_its_senders_feeding_it() {
        let mut s = studio();
        s.ok("create_track", json!({ "name": "Verb", "kind": "return" }));
        let p = s.project().clone();
        let id = |n: &str| p.tracks.iter().find(|t| t.name == n).unwrap().id;
        s.ok(
            "execute",
            json!({ "commands": [{ "type": "set_send", "track": id("Lead"), "target": id("Verb"),
                                   "level_db": -6.0, "pre_fader": false }] }),
        );
        let v = s.ok("analyze_mix", json!({ "seconds": 2.0 }));
        let verb = v["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "Verb")
            .unwrap();
        let lead = v["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "Lead")
            .unwrap();
        // No effects on the return: it is the lead 6 dB down.
        let diff = lead["peak_db"].as_f64().unwrap() - verb["peak_db"].as_f64().unwrap();
        assert!((diff - 6.0).abs() < 0.5, "{v}");
    }
}
