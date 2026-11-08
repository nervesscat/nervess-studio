//! Every project file format nervess-studio ever wrote still opens, as the same project.
//!
//! `fixtures/projects/` holds files written by earlier builds (see its README and `make.sh`),
//! one per change to the saved shape, from the bare project of the first model on. Each must
//! open, hold what the commands that made it put in it, save and open again unchanged, and open
//! exactly as its `.expected.nervess` says (`UPDATE_GOLDEN=1` rewrites those: check the diff).

use std::path::{Path, PathBuf};
use studio_core::*;
use studio_files::project::{self, from_json, to_json, VERSION};

/// The fixtures, oldest first, and from which one on each later feature is in them.
const FIXTURES: &[&str] = &[
    "v0-skeleton",
    "v0-device-data",
    "v1-header",
    "v1-markers",
    "v1-sidechain",
    "v1-sends",
    "v1-audio-fades",
    "v1-tempo-map",
    "v1-groups",
    "v1-freeze",
    "v1-live",
    "v1-latest",
];

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/projects")
}

fn since(fixture: usize, name: &str) -> bool {
    fixture >= FIXTURES.iter().position(|f| *f == name).unwrap()
}

fn track<'a>(p: &'a Project, name: &str) -> &'a Track {
    p.tracks
        .iter()
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("no track {name}"))
}

/// What `commands.jsonl` put in the project, as far as the build that wrote fixture `i` knew.
fn check_contents(i: usize, p: &Project) {
    let at = FIXTURES[i];
    assert_eq!(p.name, "Golden", "{at}");
    assert_eq!(p.tempo_bpm, 98.0, "{at}");
    assert_eq!(p.time_signature, (3, 4), "{at}");
    assert_eq!(p.loop_region, Some((0.0, 8.0)), "{at}");
    assert_eq!(p.master.volume_db, -1.0, "{at}");
    assert_eq!(p.master.effects[0].kind, "fx.delay", "{at}");

    let lead = track(p, "Lead");
    assert_eq!(lead.kind, TrackKind::Instrument, "{at}");
    assert_eq!((lead.bus.volume_db, lead.bus.pan), (-3.5, 0.25), "{at}");
    let synth = lead.instrument.as_ref().expect("Lead's instrument");
    assert_eq!(synth.kind, "synth.fm4", "{at}");
    assert_eq!(synth.params.get("cutoff"), Some(&0.25), "{at}");
    let chorus = &lead.bus.effects[0];
    assert_eq!(
        (chorus.kind.as_str(), chorus.bypass),
        ("fx.chorus", true),
        "{at}"
    );

    let riff = p.clips.iter().find(|c| c.name == "Riff").expect("Riff");
    let ClipContent::Midi { notes } = &riff.content else {
        panic!("{at}: Riff is not MIDI");
    };
    let pitches: Vec<u8> = notes.iter().map(|n| n.pitch).collect();
    assert_eq!(pitches, [60, 63, 67], "{at}");
    assert_eq!((notes[2].start, notes[2].length), (2.5, 1.25), "{at}");
    assert_eq!(notes[1].velocity, 0.6, "{at}");

    let drums = track(p, "Drums");
    assert!(drums.mute, "{at}");
    let loop_clip = p.clips.iter().find(|c| c.track == drums.id).expect("loop");
    let ClipContent::Audio {
        source,
        offset_seconds,
        gain_db,
        fade_in_beats,
        fade_out_beats,
        ..
    } = &loop_clip.content
    else {
        panic!("{at}: the loop is not audio");
    };
    assert_eq!(source, "Samples/loop.wav", "{at}");

    // Later features: there from the build that had them on, defaults before.
    let data = synth.data.get("patch").map(String::as_str);
    assert_eq!(
        data,
        since(i, "v0-device-data").then_some("Bright Keys"),
        "{at}"
    );
    assert_eq!(p.markers.len(), since(i, "v1-markers") as usize, "{at}");
    if since(i, "v1-markers") {
        assert_eq!(
            (p.markers[0].beat, p.markers[0].name.as_str()),
            (4.0, "Verse")
        );
    }
    let sidechain = since(i, "v1-sidechain").then_some(drums.id);
    assert_eq!(chorus.sidechain, sidechain, "{at}");
    if since(i, "v1-sends") {
        let reverb = track(p, "Reverb");
        assert_eq!(reverb.kind, TrackKind::Return, "{at}");
        assert_eq!(lead.sends.len(), 1, "{at}");
        assert_eq!(
            (lead.sends[0].target, lead.sends[0].level_db),
            (reverb.id, -12.0)
        );
    } else {
        assert!(lead.sends.is_empty(), "{at}");
    }
    let fades = (*offset_seconds, *gain_db, *fade_in_beats, *fade_out_beats);
    if since(i, "v1-audio-fades") {
        assert_eq!(fades, (0.5, -2.0, 0.5, 1.0), "{at}");
    } else {
        assert_eq!(fades, (0.0, 0.0, 0.0, 0.0), "{at}");
    }
    let tempo_map: Vec<(f64, f64)> = p.tempo_changes.iter().map(|c| (c.beat, c.bpm)).collect();
    let want: &[(f64, f64)] = if since(i, "v1-tempo-map") {
        &[(8.0, 120.0)]
    } else {
        &[]
    };
    assert_eq!(tempo_map, want, "{at}");
    if since(i, "v1-groups") {
        let bus = track(p, "Bus");
        assert_eq!(
            (bus.kind, lead.group),
            (TrackKind::Group, Some(bus.id)),
            "{at}"
        );
    } else {
        assert_eq!(lead.group, None, "{at}");
    }
    let frozen = since(i, "v1-freeze").then_some("Freeze/Drums.wav");
    assert_eq!(drums.frozen.as_deref(), frozen, "{at}");
    if since(i, "v1-live") {
        assert_eq!(p.midi_mappings.len(), 1, "{at}");
        assert_eq!(p.midi_mappings[0].cc, 74);
        assert!(
            p.metronome.enabled && p.metronome.count_in_bars == 2,
            "{at}"
        );
        assert_eq!(p.metronome.sound, ClickSound::Beep, "{at}");
        let take_clip = p.clips.iter().find(|c| !c.takes.is_empty()).expect("takes");
        assert_eq!(take_clip.takes.len(), 2, "{at}");
        assert_eq!(take_clip.active_take, Some(take_clip.takes[1].id), "{at}");
    } else {
        assert!(p.midi_mappings.is_empty(), "{at}");
        assert_eq!(p.metronome, Metronome::default(), "{at}");
        assert!(p.clips.iter().all(|c| c.takes.is_empty()), "{at}");
    }
    // Ids handed out from now on are new.
    let mut ids: Vec<Id> = p.tracks.iter().map(|t| t.id).collect();
    ids.extend(p.clips.iter().map(|c| c.id));
    assert!(ids.iter().all(|&id| id < p.next_id), "{at}");
}

fn without_saved_with(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("\"saved_with\":"))
        .collect();
    lines.join("\n")
}

fn version_of(text: &str) -> u32 {
    let doc: serde_json::Value = serde_json::from_str(text).unwrap();
    doc.get("version").and_then(|v| v.as_u64()).unwrap_or(0) as u32
}

#[test]
fn every_old_format_opens_as_the_same_project() {
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let mut versions = Vec::new();
    for (i, name) in FIXTURES.iter().enumerate() {
        let path = dir().join(format!("{name}.nervess"));
        let text = std::fs::read_to_string(&path).unwrap();
        versions.push(version_of(&text));
        let p = project::open(&path).unwrap_or_else(|e| panic!("{name} does not open: {e}"));
        check_contents(i, &p);

        // Saved again by this build, it opens as the same project.
        let saved = to_json(&p);
        assert_eq!(
            from_json(&path, &saved).unwrap(),
            p,
            "{name}: save and open"
        );
        assert_eq!(
            version_of(&saved),
            VERSION,
            "{name}: saved as today's version"
        );

        // The header's `saved_with` names this build, which changes with each release.
        let saved = without_saved_with(&saved);
        let golden = dir().join(format!("{name}.expected.nervess"));
        if update {
            std::fs::write(&golden, &saved).unwrap();
        } else {
            let want = std::fs::read_to_string(&golden)
                .unwrap_or_else(|_| panic!("no {name}.expected.nervess: run with UPDATE_GOLDEN=1"));
            assert!(
                want == saved,
                "{name} opens differently from {name}.expected.nervess; if that is meant, \
                 rerun with UPDATE_GOLDEN=1 and check the diff"
            );
        }
    }
    // A fixture for every version there has been, so a format bump comes with its old files.
    for v in 0..=VERSION {
        assert!(versions.contains(&v), "no fixture of format version {v}");
    }
    assert_eq!(
        versions.last(),
        Some(&VERSION),
        "the newest fixture is today's format"
    );
}

#[test]
fn the_fixture_list_is_the_folder() {
    let mut on_disk: Vec<String> = std::fs::read_dir(dir())
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(".nervess").map(String::from))
        .filter(|n| !n.ends_with(".expected"))
        .collect();
    on_disk.sort();
    let mut listed: Vec<String> = FIXTURES.iter().map(|s| s.to_string()).collect();
    listed.sort();
    assert_eq!(on_disk, listed);
}
