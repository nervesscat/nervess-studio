//! Property tests for the command layer: random sequences of commands, mostly aimed at things that
//! exist and sometimes at things that do not, with hostile values (NaN, infinities, negatives,
//! huge numbers, out-of-range indexes and pitches, unknown device kinds).
//!
//! What must hold, whatever the sequence:
//! - nothing panics;
//! - a command that succeeds is one undo step: undo gives back exactly the project before it,
//!   redo exactly the one after it, and so on back through the whole history;
//! - a command or batch that fails changes nothing and adds no undo step (a batch with any
//!   failing command changes nothing at all);
//! - the project stays valid (finite tempo and levels, unique ids, notes in range, ...) and
//!   round-trips through JSON unchanged, so it can always be saved and opened again.

use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use studio_core::*;

// ---------------------------------------------------------------------------------------------
// Every command variant, by index. `variant_index` is an exhaustive match: a new variant does not
// compile until it is listed here, and `the_generator_builds_every_variant` then fails until
// `build` can make it.

const VARIANTS: usize = 120;

fn variant_index(c: &Command) -> usize {
    use Command::*;
    match c {
        SetProjectName { .. } => 0,
        SetTempo { .. } => 1,
        SetTimeSignature { .. } => 2,
        SetLoopRegion { .. } => 3,
        AddMarker { .. } => 4,
        MoveMarker { .. } => 5,
        RenameMarker { .. } => 6,
        SetMarkerColor { .. } => 7,
        RemoveMarker { .. } => 8,
        AddTrack { .. } => 9,
        RemoveTrack { .. } => 10,
        RenameTrack { .. } => 11,
        SetTrackColor { .. } => 12,
        MoveTrack { .. } => 13,
        SetTrackVolume { .. } => 14,
        SetTrackPan { .. } => 15,
        SetTrackMute { .. } => 16,
        SetTrackSolo { .. } => 17,
        SetTrackArmed { .. } => 18,
        SetMasterVolume { .. } => 19,
        SetInstrument { .. } => 20,
        AddEffect { .. } => 21,
        RemoveDevice { .. } => 22,
        MoveEffect { .. } => 23,
        SetParam { .. } => 24,
        SetParams { .. } => 25,
        SetBypass { .. } => 26,
        SetDeviceData { .. } => 27,
        AddMidiClip { .. } => 28,
        AddAudioClip { .. } => 29,
        MoveClip { .. } => 30,
        ResizeClip { .. } => 31,
        RenameClip { .. } => 32,
        DuplicateClip { .. } => 33,
        RemoveClip { .. } => 34,
        AddNotes { .. } => 35,
        UpdateNote { .. } => 36,
        RemoveNotes { .. } => 37,
        SetNotes { .. } => 38,
        SetSend { .. } => 39,
        RemoveSend { .. } => 40,
        SetSidechain { .. } => 41,
        SetAudioClip { .. } => 42,
        AddTempoChange { .. } => 43,
        RemoveTempoChange { .. } => 44,
        SetTrackGroup { .. } => 45,
        GroupTracks { .. } => 46,
        DuplicateTrack { .. } => 47,
        InsertTime { .. } => 48,
        RemoveTime { .. } => 49,
        DuplicateTime { .. } => 50,
        SplitClip { .. } => 51,
        JoinClips { .. } => 52,
        FreezeTrack { .. } => 53,
        UnfreezeTrack { .. } => 54,
        RecordMidi { .. } => 55,
        RecordAudio { .. } => 56,
        SelectTake { .. } => 57,
        RemoveTake { .. } => 58,
        AddMidiMapping { .. } => 59,
        RemoveMidiMapping { .. } => 60,
        SetMetronome { .. } => 61,
        MoveEffectToTrack { .. } => 62,
        TransformNotes { .. } => 63,
        MoveTime { .. } => 64,
        TrimClipStart { .. } => 65,
        AddAutomationLane { .. } => 66,
        RemoveAutomationLane { .. } => 67,
        SetAutomationPoints { .. } => 68,
        AddAutomationPoint { .. } => 69,
        RemoveAutomationPoints { .. } => 70,
        SetAutomationEnabled { .. } => 71,
        LinkClips { .. } => 72,
        MakeClipUnique { .. } => 73,
        SetAudioClipProps { .. } => 74,
        SetClipGainEnvelope { .. } => 75,
        CompTakes { .. } => 76,
        AddMeterChange { .. } => 77,
        RemoveMeterChange { .. } => 78,
        SetControllerLane { .. } => 79,
        SetTrackTrim { .. } => 80,
        SetTrackPhase { .. } => 81,
        SetTrackWidth { .. } => 82,
        SetPanLaw { .. } => 83,
        SetProjectInfo { .. } => 84,
        RelinkAudio { .. } => 85,
        ClearRange { .. } => 86,
        RemoveRange { .. } => 87,
        CopyRange { .. } => 88,
        SetAudioWarp { .. } => 89,
        SetAudioPitch { .. } => 90,
        AddWarpMarker { .. } => 91,
        MoveWarpMarker { .. } => 92,
        RemoveWarpMarker { .. } => 93,
        RenameTake { .. } => 94,
        FlattenTakes { .. } => 95,
        SetChannelMono { .. } => 96,
        SetTrackSoloSafe { .. } => 97,
        SetTrackLink { .. } => 98,
        AddVca { .. } => 99,
        RemoveVca { .. } => 100,
        RenameVca { .. } => 101,
        SetVcaVolume { .. } => 102,
        SetVcaMute { .. } => 103,
        SetTrackVca { .. } => 104,
        SetAutomationMode { .. } => 113,
        SetClipEnvelope { .. } => 114,
        RemoveClipEnvelope { .. } => 115,
        SaveMixerScene { .. } => 105,
        RecallMixerScene { .. } => 106,
        RenameMixerScene { .. } => 107,
        RemoveMixerScene { .. } => 108,
        SetTrackIcon { .. } => 109,
        BounceToTrack { .. } => 110,
        SetNotesMuted { .. } => 111,
        SetTrackDelay { .. } => 112,
        WriteAutomation { .. } => 116,
        ThinAutomation { .. } => 117,
        LinkSoundbank { .. } => 118,
        UnlinkSoundbank { .. } => 119,
    }
}

/// Variants that create things, weighted up so sequences build a project worth editing.
const CREATING: &[usize] = &[
    4, 9, 20, 21, 28, 29, 33, 35, 38, 39, 43, 46, 47, 55, 59, 91, 99, 105,
];

// ---------------------------------------------------------------------------------------------
// Seeds: the random part of a command. `build` turns one into a command against the current
// project, picking ids that exist most of the time.

/// An id choice: one that exists (of the right sort, picked by `n`), or a bogus one.
#[derive(Debug, Clone)]
enum Pick {
    Existing(usize),
    Bogus(u64),
}

#[derive(Debug, Clone)]
struct NoteSeed {
    pitch: u8,
    start: f64,
    length: f64,
    velocity: f32,
}

#[derive(Debug, Clone)]
struct Seed {
    variant: usize,
    picks: [Pick; 2],
    beats: [f64; 2],
    level: f32,
    u8s: [u8; 2],
    text: String,
    flag: bool,
    /// Whether each optional field is given.
    some: [bool; 4],
    index: usize,
    kind: usize,
    notes: Vec<NoteSeed>,
    params: Vec<(usize, f32)>,
}

#[derive(Debug, Clone)]
enum Op {
    One(Seed),
    Batch(Vec<Seed>),
    /// A fader drag: volume moves on the first track as one gesture, one undo step.
    Gesture(Vec<f32>),
    Undo,
    Redo,
}

fn pick() -> impl Strategy<Value = Pick> {
    prop_oneof![
        9 => any::<usize>().prop_map(Pick::Existing),
        1 => prop_oneof![
            Just(0u64),
            Just(u64::MAX),
            0u64..200,
            any::<u64>(),
        ]
        .prop_map(Pick::Bogus),
    ]
}

fn beat() -> impl Strategy<Value = f64> {
    prop_oneof![
        8 => (0u32..256).prop_map(|q| q as f64 / 4.0),
        2 => 0.0f64..64.0,
        1 => prop_oneof![
            Just(f64::NAN),
            Just(f64::INFINITY),
            Just(f64::NEG_INFINITY),
            Just(-1.0),
            Just(-0.0),
            Just(0.0),
            Just(1e300),
            Just(f64::MAX),
            Just(f64::MIN_POSITIVE),
            Just(-f64::MIN_POSITIVE),
            any::<f64>(),
        ],
    ]
}

fn level() -> impl Strategy<Value = f32> {
    prop_oneof![
        6 => -60.0f32..12.0,
        2 => -1.0f32..=1.0,
        1 => prop_oneof![
            Just(f32::NAN),
            Just(f32::INFINITY),
            Just(f32::NEG_INFINITY),
            Just(-1000.0),
            Just(1000.0),
            Just(f32::MAX),
            Just(f32::MIN),
            Just(1e-40), // denormal
            any::<f32>(),
        ],
    ]
}

fn pitch() -> impl Strategy<Value = u8> {
    prop_oneof![6 => 24u8..=108, 1 => prop_oneof![Just(0u8), Just(127), Just(128), Just(255)]]
}

fn velocity() -> impl Strategy<Value = f32> {
    prop_oneof![
        8 => 0.0f32..=1.0,
        1 => prop_oneof![
            Just(0.0f32),
            Just(1.0),
            Just(-0.01),
            Just(1.0001),
            Just(f32::NAN),
            Just(f32::INFINITY),
        ],
    ]
}

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => "[A-Za-z][A-Za-z0-9 ]{0,10}",
        1 => Just(String::new()),
        1 => Just("#e0a030".to_string()),
        1 => Just("  ünïcødé 🎹 \"quoted\" \\ \n\t\u{0}".to_string()),
        1 => Just("../../samples/kick.wav".to_string()),
        1 => "\\PC{0,24}",
    ]
}

fn index() -> impl Strategy<Value = usize> {
    prop_oneof![4 => 0usize..4, 1 => Just(usize::MAX), 1 => 4usize..1000]
}

fn note_seed() -> impl Strategy<Value = NoteSeed> {
    (
        pitch(),
        beat(),
        prop_oneof![9 => (1u32..16).prop_map(|q| q as f64 / 4.0), 1 => beat()],
        velocity(),
    )
        .prop_map(|(pitch, start, length, velocity)| NoteSeed {
            pitch,
            start,
            length,
            velocity,
        })
}

fn seed() -> impl Strategy<Value = Seed> {
    let variant = prop_oneof![
        2 => prop::sample::select(CREATING),
        5 => 0..VARIANTS,
    ];
    (
        (variant, [pick(), pick()], [beat(), beat()], level()),
        (
            [any::<u8>(), any::<u8>()],
            text(),
            any::<bool>(),
            [any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()],
            index(),
            any::<usize>(),
        ),
        (
            prop::collection::vec(note_seed(), 0..6),
            prop::collection::vec((any::<usize>(), level()), 0..4),
        ),
    )
        .prop_map(
            |(
                (variant, picks, beats, level),
                (u8s, text, flag, some, index, kind),
                (notes, params),
            )| {
                Seed {
                    variant,
                    picks,
                    beats,
                    level,
                    u8s,
                    text,
                    flag,
                    some,
                    index,
                    kind,
                    notes,
                    params,
                }
            },
        )
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        12 => seed().prop_map(Op::One),
        3 => prop::collection::vec(seed(), 0..5).prop_map(Op::Batch),
        1 => prop::collection::vec(level(), 1..5).prop_map(Op::Gesture),
        2 => Just(Op::Undo),
        1 => Just(Op::Redo),
    ]
}

/// Device kinds: every registered instrument and effect, plus kinds nothing knows.
fn kinds() -> Vec<String> {
    let mut k: Vec<String> = studio_synths::infos()
        .chain(studio_fx::infos())
        .map(|i| i.kind.to_string())
        .collect();
    k.extend(
        [
            "synth.nope",
            "fx.nope",
            "",
            "clap:missing",
            "vst3:missing",
            "synth.fm4 ",
        ]
        .map(String::from),
    );
    k
}

/// What the project holds, by sort, for picking ids.
#[derive(Default)]
struct Ids {
    tracks: Vec<Id>,
    returns: Vec<Id>,
    /// (track, return) for every send.
    sends: Vec<(Id, Id)>,
    clips: Vec<Id>,
    notes: Vec<(Id, Id)>,
    devices: Vec<Id>,
    effects: Vec<Id>,
    markers: Vec<Id>,
    groups: Vec<Id>,
    /// (clip, take) for every take.
    takes: Vec<(Id, Id)>,
    mappings: Vec<Id>,
}

/// An automation target from a seed: each kind, with ids that may or may not exist (a send
/// target is mostly a return the track may or may not send to).
fn auto_target(s: &Seed, ids: &Ids, track: Id, device: Id) -> AutomationTarget {
    match s.index % 5 {
        0 => AutomationTarget::TrackVolume { track },
        1 => AutomationTarget::TrackPan { track },
        2 => AutomationTarget::MasterVolume,
        3 => AutomationTarget::SendLevel {
            track,
            target: resolve(
                &s.picks[1],
                if s.some[3] { &ids.tracks } else { &ids.returns },
            ),
        },
        _ => AutomationTarget::DeviceParam {
            device,
            param: s.text.clone(),
        },
    }
}

/// Points for an automation lane from a seed: some valid, some out of order or not finite.
fn auto_points(s: &Seed) -> Vec<AutomationPoint> {
    s.notes
        .iter()
        .map(|n| AutomationPoint {
            beat: n.start,
            value: n.velocity * 12.0 - 6.0,
            curve: 0.0,
            shape: Default::default(),
        })
        .collect()
}

fn ids(p: &Project) -> Ids {
    let mut ids = Ids {
        tracks: p.tracks.iter().map(|t| t.id).collect(),
        returns: p
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Return)
            .map(|t| t.id)
            .collect(),
        sends: p
            .tracks
            .iter()
            .flat_map(|t| t.sends.iter().map(|s| (t.id, s.target)))
            .collect(),
        groups: p
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Group)
            .map(|t| t.id)
            .collect(),
        clips: p.clips.iter().map(|c| c.id).collect(),
        markers: p.markers.iter().map(|m| m.id).collect(),
        takes: p
            .clips
            .iter()
            .flat_map(|c| c.takes.iter().map(|t| (c.id, t.id)))
            .collect(),
        mappings: p.midi_mappings.iter().map(|m| m.id).collect(),
        ..Default::default()
    };
    for c in &p.clips {
        if let ClipContent::Midi { notes } = &c.content {
            ids.notes.extend(notes.iter().map(|n| (c.id, n.id)));
        }
    }
    for t in &p.tracks {
        ids.devices.extend(t.instrument.iter().map(|d| d.id));
        ids.effects.extend(t.bus.effects.iter().map(|d| d.id));
    }
    ids.effects.extend(p.master.effects.iter().map(|d| d.id));
    ids.devices.extend(ids.effects.iter().copied());
    ids
}

fn resolve(pick: &Pick, pool: &[Id]) -> Id {
    match pick {
        Pick::Existing(n) if !pool.is_empty() => pool[n % pool.len()],
        Pick::Existing(n) => *n as Id,
        Pick::Bogus(id) => *id,
    }
}

fn opt<T>(given: bool, v: T) -> Option<T> {
    given.then_some(v)
}

fn note_spec(n: &NoteSeed) -> NoteSpec {
    NoteSpec {
        pitch: n.pitch,
        start: n.start,
        length: n.length,
        velocity: n.velocity,
    }
}

/// Builds the command a seed describes, against the project as it is now.
fn build(s: &Seed, p: &Project, kinds: &[String]) -> Command {
    use Command::*;
    let ids = ids(p);
    let track = resolve(&s.picks[0], &ids.tracks);
    let clip = resolve(&s.picks[0], &ids.clips);
    let device = resolve(&s.picks[0], &ids.devices);
    let effect = resolve(&s.picks[0], &ids.effects);
    let marker = resolve(&s.picks[0], &ids.markers);
    let vcas: Vec<Id> = p.vcas.iter().map(|v| v.id).collect();
    let vca = resolve(&s.picks[1], &vcas);
    let scenes: Vec<Id> = p.scenes.iter().map(|v| v.id).collect();
    let scene = resolve(&s.picks[1], &scenes);
    let lanes: Vec<Id> = p.automation.iter().map(|l| l.id).collect();
    let lane = resolve(&s.picks[1], &lanes);
    let kind = kinds[s.kind % kinds.len()].clone();
    // An audio clip (on a MIDI clip the warp commands only ever fail), and one of its markers.
    let audio_clip = resolve(
        &match s.picks[0] {
            Pick::Bogus(id) if !s.flag => Pick::Existing(id as usize),
            ref other => other.clone(),
        },
        &p.clips
            .iter()
            .filter(|c| matches!(c.content, ClipContent::Audio { .. }))
            .map(|c| c.id)
            .collect::<Vec<_>>(),
    );
    let warp_marker = match p.clip(audio_clip).map(|c| &c.content) {
        Some(ClipContent::Audio { warp, .. }) => resolve(
            &s.picks[1],
            &warp.markers.iter().map(|m| m.id).collect::<Vec<_>>(),
        ),
        _ => resolve(&s.picks[1], &[]),
    };
    let name = opt(s.some[0], s.text.clone());
    let [b0, b1] = s.beats;
    let notes: Vec<NoteSpec> = s.notes.iter().map(note_spec).collect();
    // A note of the chosen clip (or any note when that clip has none).
    let (note_clip, note) = {
        let of_clip: Vec<&(Id, Id)> = ids.notes.iter().filter(|(c, _)| *c == clip).collect();
        match (&s.picks[1], of_clip.is_empty(), ids.notes.is_empty()) {
            (Pick::Existing(n), false, _) => *of_clip[n % of_clip.len()],
            (Pick::Existing(n), true, false) => ids.notes[n % ids.notes.len()],
            (pick, _, _) => (clip, resolve(pick, &[])),
        }
    };
    // Parameter names: the device's own when it has any, else made-up ones.
    let param_names: Vec<String> = p
        .device(device)
        .and_then(|d| studio_engine::device_info(&d.kind))
        .map(|i| i.params.iter().map(|p| p.id.to_string()).collect())
        .unwrap_or_default();
    let param_name = |n: usize| match param_names.len() {
        0 => ["", "cutoff", "gain"][n % 3].to_string(),
        len if !n.is_multiple_of(8) => param_names[n % len].clone(),
        _ => format!("no_such_{n}"),
    };

    match s.variant % VARIANTS {
        0 => SetProjectName {
            name: s.text.clone(),
        },
        1 => SetTempo {
            bpm: if s.flag { 20.0 + b0 * 10.0 } else { b0 },
        },
        2 => SetTimeSignature {
            numerator: s.u8s[0] % 17,
            // Mostly a power of two, so the change is exercised and not only its rejection.
            denominator: if s.flag {
                [1, 2, 4, 8, 16, 32][s.u8s[1] as usize % 6]
            } else {
                s.u8s[1] % 33
            },
        },
        3 => SetLoopRegion {
            region: opt(s.some[0], (b0, if s.flag { b0 + b1 } else { b1 })),
        },
        4 => AddMarker {
            beat: b0,
            name,
            color: opt(s.some[1], s.text.clone()),
        },
        5 => MoveMarker { marker, beat: b0 },
        6 => RenameMarker {
            marker,
            name: s.text.clone(),
        },
        7 => SetMarkerColor {
            marker,
            color: s.text.clone(),
        },
        8 => RemoveMarker { marker },
        9 => AddTrack {
            name: s.text.clone(),
            kind: [TrackKind::Instrument, TrackKind::Audio, TrackKind::Return]
                [s.u8s[0] as usize % 3],
            color: opt(s.some[1], s.text.clone()),
            index: opt(s.some[2], s.index),
        },
        10 => RemoveTrack { track },
        11 => RenameTrack {
            track,
            name: s.text.clone(),
        },
        12 => SetTrackColor {
            track,
            color: s.text.clone(),
        },
        13 => MoveTrack {
            track,
            index: s.index,
        },
        14 => SetTrackVolume {
            track,
            volume_db: s.level,
        },
        15 => SetTrackPan {
            track,
            pan: s.level,
        },
        16 => SetTrackMute {
            track,
            mute: s.flag,
        },
        17 => SetTrackSolo {
            track,
            solo: s.flag,
        },
        18 => SetTrackArmed {
            track,
            armed: s.flag,
        },
        19 => SetMasterVolume { volume_db: s.level },
        20 => SetInstrument { track, kind, name },
        21 => AddEffect {
            track: opt(s.some[1], track),
            kind,
            name,
            index: opt(s.some[2], s.index),
        },
        22 => RemoveDevice { device },
        23 => MoveEffect {
            device: if s.flag { effect } else { device },
            index: s.index,
        },
        24 => SetParam {
            device,
            param: param_name(s.index),
            value: s.level,
        },
        25 => SetParams {
            device,
            params: s
                .params
                .iter()
                .map(|(n, v)| (param_name(*n), *v))
                .collect::<BTreeMap<_, _>>(),
        },
        26 => SetBypass {
            device,
            bypass: s.flag,
        },
        27 => SetDeviceData {
            device,
            key: ["sample", "state", ""][s.index % 3].to_string(),
            value: if s.flag {
                s.text.clone()
            } else {
                String::new()
            },
        },
        28 => AddMidiClip {
            track,
            start: b0,
            length: if s.flag { 4.0 } else { b1 },
            name,
        },
        29 => AddAudioClip {
            track,
            start: b0,
            length: if s.flag { 4.0 } else { b1 },
            source: s.text.clone(),
            name,
        },
        30 => MoveClip {
            clip,
            start: b0,
            track: opt(s.some[1], resolve(&s.picks[1], &ids.tracks)),
        },
        31 => ResizeClip { clip, length: b0 },
        32 => RenameClip {
            clip,
            name: s.text.clone(),
        },
        33 => DuplicateClip {
            clip,
            start: opt(s.some[1], b0),
            track: None,
        },
        34 => RemoveClip { clip },
        35 => AddNotes { clip, notes },
        36 => UpdateNote {
            clip: note_clip,
            note,
            pitch: opt(s.some[0], s.notes.first().map_or(s.u8s[0], |n| n.pitch)),
            start: opt(s.some[1], b0),
            length: opt(s.some[2], b1),
            velocity: opt(s.some[3], s.notes.first().map_or(0.5, |n| n.velocity)),
        },
        37 => RemoveNotes {
            clip: note_clip,
            notes: if s.flag {
                vec![note]
            } else {
                vec![note, u64::MAX, 0]
            },
        },
        38 => SetNotes { clip, notes },
        39 => SetSend {
            track,
            // Mostly a return track; sometimes any track (a group takes it, the rest must fail).
            target: resolve(
                &s.picks[1],
                if s.some[3] { &ids.tracks } else { &ids.returns },
            ),
            level_db: s.level,
            pre_fader: s.flag,
        },
        40 => {
            let (track, target) = match (&s.picks[0], ids.sends.is_empty()) {
                (Pick::Existing(n), false) => ids.sends[n % ids.sends.len()],
                _ => (track, resolve(&s.picks[1], &ids.returns)),
            };
            RemoveSend { track, target }
        }
        41 => SetSidechain {
            device: if s.flag { effect } else { device },
            source: opt(s.some[1], resolve(&s.picks[1], &ids.tracks)),
        },
        42 => SetAudioClip {
            // An audio clip: on a MIDI clip it only ever fails.
            clip: resolve(
                &match s.picks[0] {
                    Pick::Bogus(id) if !s.flag => Pick::Existing(id as usize),
                    ref other => other.clone(),
                },
                &p.clips
                    .iter()
                    .filter(|c| matches!(c.content, ClipContent::Audio { .. }))
                    .map(|c| c.id)
                    .collect::<Vec<_>>(),
            ),
            // Hostile values a quarter of the time, plain ones otherwise so it also succeeds.
            offset_seconds: opt(s.some[0], if s.index % 4 == 0 { b0 } else { 0.25 }),
            gain_db: opt(s.some[1], if s.index % 4 == 0 { s.level } else { -3.0 }),
            fade_in_beats: opt(s.some[2], if s.index % 4 == 0 { b1 } else { 0.5 }),
            fade_out_beats: opt(s.some[3], if s.index % 4 == 0 { b0 } else { 0.5 }),
        },
        43 => AddTempoChange {
            beat: b0,
            bpm: if s.flag { 20.0 + b1 * 10.0 } else { b1 },
        },
        44 => RemoveTempoChange {
            // An existing change most of the time, so removal is exercised too.
            beat: match p.tempo_changes.len() {
                0 => b0,
                n if s.flag => p.tempo_changes[s.index % n].beat,
                _ => b0,
            },
        },
        45 => SetTrackGroup {
            track,
            // Mostly a group track; sometimes any track or none.
            group: opt(
                s.some[1],
                resolve(
                    &s.picks[1],
                    if s.some[3] { &ids.tracks } else { &ids.groups },
                ),
            ),
        },
        46 => GroupTracks {
            tracks: if s.flag {
                vec![track]
            } else {
                vec![track, resolve(&s.picks[1], &ids.tracks)]
            },
            name,
        },
        47 => DuplicateTrack {
            track,
            name: opt(s.some[0], s.text.clone()),
        },
        48 => InsertTime { at: b0, length: b1 },
        49 => RemoveTime { start: b0, end: b1 },
        50 => DuplicateTime { start: b0, end: b1 },
        51 => SplitClip {
            clip,
            // Inside the clip most of the time.
            at: match p.clip(clip) {
                Some(c) if s.flag => c.start + c.length * (s.u8s[0] as f64 / 256.0),
                _ => b0,
            },
        },
        52 => JoinClips {
            clips: {
                // Mostly a clip and its neighbours on the same track.
                let same: Vec<Id> = p
                    .clip(clip)
                    .map(|c| {
                        p.clips
                            .iter()
                            .filter(|x| x.track == c.track)
                            .map(|x| x.id)
                            .collect()
                    })
                    .unwrap_or_default();
                if s.flag && same.len() > 1 {
                    same
                } else {
                    vec![clip, resolve(&s.picks[1], &ids.clips)]
                }
            },
        },
        53 => FreezeTrack {
            track,
            source: s.text.clone(),
        },
        54 => UnfreezeTrack { track },
        55 => RecordMidi {
            track,
            start: b0,
            length: b1,
            mode: match (s.flag, s.some[2]) {
                (true, _) => RecordMode::Replace,
                (false, true) => RecordMode::Takes,
                (false, false) => RecordMode::Overdub,
            },
            takes: if s.some[0] {
                vec![notes.clone(), notes]
            } else {
                vec![notes]
            },
        },
        56 => RecordAudio {
            // An audio track most of the time (on another kind it only ever fails).
            track: resolve(
                &s.picks[0],
                &p.tracks
                    .iter()
                    .filter(|t| t.kind == TrackKind::Audio)
                    .map(|t| t.id)
                    .collect::<Vec<_>>(),
            ),
            start: b0,
            length: b1,
            source: s.text.clone(),
            mode: match (s.flag, s.some[2]) {
                (true, _) => RecordMode::Replace,
                (false, true) => RecordMode::Takes,
                (false, false) => RecordMode::Overdub,
            },
            takes: if s.some[0] {
                vec![
                    AudioTake {
                        offset_seconds: 0.0,
                    },
                    AudioTake { offset_seconds: b0 },
                ]
            } else {
                Vec::new()
            },
        },
        57 | 58 => {
            let (clip, take) = match (&s.picks[1], ids.takes.is_empty()) {
                (Pick::Existing(n), false) => ids.takes[n % ids.takes.len()],
                (pick, _) => (clip, resolve(pick, &[])),
            };
            if s.variant % VARIANTS == 57 {
                SelectTake { clip, take }
            } else {
                RemoveTake { clip, take }
            }
        }
        59 => AddMidiMapping {
            channel: opt(s.some[0], s.u8s[0] % 20),
            cc: s.u8s[1],
            target: match s.index % 4 {
                0 => MappingTarget::Param {
                    device,
                    param: param_name(s.index),
                },
                1 => MappingTarget::TrackVolume { track },
                2 => MappingTarget::Bypass { device },
                _ => MappingTarget::Tempo,
            },
            min: opt(s.some[1], s.level),
            max: opt(s.some[2], 1.0 - s.level),
        },
        60 => RemoveMidiMapping {
            mapping: resolve(&s.picks[1], &ids.mappings),
        },
        61 => SetMetronome {
            metronome: Metronome {
                enabled: s.flag,
                volume_db: s.level,
                count_in_bars: s.u8s[0] % 12,
                ..Metronome::default()
            },
        },
        62 => MoveEffectToTrack {
            device: if s.flag { effect } else { device },
            track: opt(s.some[1], track),
            index: s.index,
        },
        63 => TransformNotes {
            clip: note_clip,
            notes: if s.flag { vec![note] } else { vec![] },
            transform: match s.kind % 6 {
                0 => NoteTransform::Transpose {
                    semitones: s.u8s[0] as i32 - 128,
                },
                1 => NoteTransform::Quantize {
                    grid: b0,
                    strength: b1 / 64.0,
                    ends: s.some[0],
                },
                2 => NoteTransform::Legato,
                3 => NoteTransform::ScaleVelocity {
                    factor: s.level,
                    offset: s.level / 10.0,
                },
                4 => NoteTransform::Reverse,
                _ => NoteTransform::Stretch { factor: b0 / 8.0 },
            },
        },
        79 => SetControllerLane {
            clip,
            controller: match s.kind % 3 {
                0 => Controller::PitchBend,
                1 => Controller::Aftertouch,
                _ => Controller::Cc { number: s.u8s[0] },
            },
            points: if s.flag {
                Vec::new()
            } else {
                vec![
                    ControlPoint {
                        beat: b0,
                        value: s.level - 1.0,
                    },
                    ControlPoint {
                        beat: b1,
                        value: s.level / 2.0,
                    },
                ]
            },
        },
        64 => MoveTime {
            start: b0,
            end: b1,
            to: if s.flag { 0.0 } else { b1 + b0 },
        },
        65 => TrimClipStart {
            clip,
            // Inside the clip most of the time (else past its end or hostile, which must fail).
            start: match p.clip(clip) {
                Some(c) if s.flag => c.start + c.length * (b0.abs() % 1.0),
                _ => b0,
            },
        },
        66 => AddAutomationLane {
            target: auto_target(s, &ids, track, device),
            points: auto_points(s),
        },
        67 => RemoveAutomationLane { lane },
        68 => SetAutomationPoints {
            lane,
            points: auto_points(s),
        },
        69 => AddAutomationPoint {
            lane,
            point: AutomationPoint {
                beat: b0,
                value: s.level,
                curve: if s.flag { 0.0 } else { s.level / 100.0 },
                shape: Default::default(),
            },
        },
        70 => RemoveAutomationPoints {
            lane,
            from: b0.min(b1),
            to: b0.max(b1),
        },
        71 => SetAutomationEnabled {
            lane,
            enabled: s.flag,
        },
        72 => LinkClips {
            // Mostly two clips that exist (of either kind, so some must fail).
            clips: if s.flag && s.some[0] {
                vec![clip]
            } else {
                // Another clip of the same kind most of the time, so linking can succeed
                // whatever the seed; a bogus pick still fails.
                let midi = |id: &Id| {
                    p.clip(*id)
                        .is_some_and(|c| matches!(c.content, ClipContent::Midi { .. }))
                };
                let others: Vec<Id> = ids
                    .clips
                    .iter()
                    .copied()
                    .filter(|c| *c != clip && midi(c) == midi(&clip))
                    .collect();
                let other = match &s.picks[1] {
                    Pick::Existing(n) if !others.is_empty() => others[n % others.len()],
                    pick => resolve(pick, &ids.clips),
                };
                vec![clip, other]
            },
        },
        73 => MakeClipUnique { clip },
        74 | 75 => {
            // An audio clip most of the time; on a MIDI clip it only ever fails.
            let audio: Vec<_> = p
                .clips
                .iter()
                .filter(|c| matches!(c.content, ClipContent::Audio { .. }))
                .map(|c| c.id)
                .collect();
            let clip = resolve(&s.picks[0], &audio);
            if s.variant == 74 {
                let curves = studio_core::FadeCurve::ALL;
                SetAudioClipProps {
                    clip,
                    change: studio_core::AudioClipPropsChange {
                        fade_in_curve: s.some[0].then(|| curves[s.index % curves.len()]),
                        fade_out_curve: s.some[1].then(|| curves[s.kind % curves.len()]),
                        reversed: s.some[2].then_some(s.flag),
                        reverse_anchor: None,
                        normalize: s.some[3].then_some(!s.flag),
                        normalize_peak_db: s.some[0].then_some(s.level),
                        normalize_mode: s.some[1].then(|| {
                            [
                                studio_core::NormalizeMode::Peak,
                                studio_core::NormalizeMode::Rms,
                                studio_core::NormalizeMode::Lufs,
                            ][s.index % 3]
                        }),
                        normalize_loudness_db: s.some[2].then_some(s.level),
                        remove_dc: s.some[1].then_some(s.flag),
                    },
                }
            } else {
                SetClipGainEnvelope {
                    clip,
                    points: if s.flag {
                        vec![
                            studio_core::GainPoint {
                                seconds: b0,
                                db: s.level,
                            },
                            studio_core::GainPoint {
                                seconds: b1,
                                db: -6.0,
                            },
                        ]
                    } else {
                        Vec::new()
                    },
                }
            }
        }
        // Mostly a valid span on one existing track (sometimes two, a bogus one, one listed
        // twice, or a hostile span).
        86..=88 => {
            let (start, end) = if s.some[1] {
                (b0.min(b1), b0.max(b1).max(b0.min(b1) + 1.0))
            } else {
                (b0, b1)
            };
            let tracks = if s.some[2] {
                vec![track, resolve(&s.picks[1], &ids.tracks)]
            } else {
                vec![track]
            };
            match s.variant {
                86 => ClearRange { start, end, tracks },
                87 => RemoveRange { start, end, tracks },
                _ => CopyRange {
                    start,
                    end,
                    tracks: vec![track],
                    to: if s.some[0] { end } else { b0 + b1 },
                    to_tracks: if s.flag {
                        vec![]
                    } else {
                        vec![resolve(&s.picks[1], &ids.tracks)]
                    },
                },
            }
        }
        76 => {
            let (clip, take) = match (&s.picks[1], ids.takes.is_empty()) {
                (Pick::Existing(n), false) => ids.takes[n % ids.takes.len()],
                (pick, _) => (clip, resolve(pick, &[])),
            };
            // One part from the clip's start most of the time; sometimes hostile spans.
            let end = if s.flag { b0.abs() % 8.0 + 0.25 } else { b1 };
            CompTakes {
                clip,
                segments: vec![CompSegment {
                    take,
                    start: if s.some[0] { 0.0 } else { b0 },
                    end,
                }],
            }
        }
        77 => AddMeterChange {
            beat: b0,
            numerator: s.u8s[0] % 17,
            denominator: if s.flag {
                [1, 2, 4, 8, 16, 32][s.u8s[1] as usize % 6]
            } else {
                s.u8s[1] % 33
            },
        },
        78 => RemoveMeterChange {
            beat: match p.meter_changes.len() {
                0 => b0,
                n if s.flag => p.meter_changes[s.index % n].beat,
                _ => b0,
            },
        },
        80 => SetTrackTrim {
            track,
            trim_db: s.level,
        },
        81 => SetTrackPhase {
            track,
            invert: s.flag,
        },
        82 => SetTrackWidth {
            track,
            width: s.level,
        },
        83 => SetPanLaw {
            law: match s.kind % 5 {
                0 => PanLaw::Compensated,
                1 => PanLaw::Minus3,
                2 => PanLaw::Minus4_5,
                3 => PanLaw::Minus6,
                _ => PanLaw::Balance,
            },
        },
        84 => SetProjectInfo {
            artist: s.flag.then(|| s.text.clone()),
            genre: None,
            key: Some("F minor".into()),
            notes: Some(s.text.clone()),
            tags: s.flag.then(|| vec![s.text.clone(), "demo".into()]),
        },
        97 => SetTrackSoloSafe {
            track,
            safe: s.flag,
        },
        98 => SetTrackLink {
            track,
            link: opt(s.some[0], s.u8s[0] % 32),
        },
        99 => AddVca {
            name,
            tracks: if s.flag { vec![track] } else { vec![] },
        },
        100 => RemoveVca { vca },
        101 => RenameVca {
            vca,
            name: s.text.clone(),
        },
        102 => SetVcaVolume {
            vca,
            volume_db: s.level,
        },
        103 => SetVcaMute { vca, mute: s.flag },
        104 => SetTrackVca {
            track,
            vca: opt(s.some[0], vca),
        },
        105 => SaveMixerScene {
            name,
            scene: opt(s.some[1], scene),
        },
        106 => RecallMixerScene { scene },
        107 => RenameMixerScene {
            scene,
            name: s.text.clone(),
        },
        108 => RemoveMixerScene { scene },
        109 => SetTrackIcon {
            track,
            icon: opt(s.some[0], s.text.clone()),
        },
        // `track: None` is the master.
        96 => SetChannelMono {
            track: opt(s.some[0], track),
            mono: s.flag,
        },
        85 => RelinkAudio {
            from: if s.flag {
                "vox.wav".into()
            } else {
                s.text.clone()
            },
            to: s.text.clone(),
        },
        89 => SetAudioWarp {
            clip: audio_clip,
            enabled: opt(s.some[0], s.flag || s.index % 3 != 0),
            original_bpm: opt(s.some[1], if s.index % 4 == 0 { b0 } else { 96.0 }),
            mode: opt(s.some[2], WarpMode::ALL[s.kind % 3]),
        },
        90 => SetAudioPitch {
            clip: audio_clip,
            transpose: opt(s.some[0], if s.index % 4 == 0 { s.level } else { 3.0 }),
            cents: opt(s.some[1], if s.index % 4 == 0 { s.level } else { -25.0 }),
            preserve_formants: opt(s.some[2], s.flag),
        },
        91 => AddWarpMarker {
            clip: audio_clip,
            sample_seconds: if s.index % 4 == 0 { b0 } else { b0.abs() % 8.0 },
            beat: opt(s.some[1], b1),
            snap: opt(s.some[2], if s.index % 4 == 0 { b1 } else { 0.25 }),
        },
        92 => MoveWarpMarker {
            clip: audio_clip,
            marker: warp_marker,
            beat: b1,
            sample_seconds: opt(
                s.some[1],
                if s.index % 4 == 0 { b0 } else { b0.abs() % 8.0 },
            ),
            snap: opt(s.some[2], 0.5),
        },
        93 => RemoveWarpMarker {
            clip: audio_clip,
            marker: warp_marker,
        },
        94 | 95 => {
            let (clip, take) = match (&s.picks[1], ids.takes.is_empty()) {
                (Pick::Existing(n), false) => ids.takes[n % ids.takes.len()],
                (pick, _) => (clip, resolve(pick, &[])),
            };
            if s.variant % VARIANTS == 94 {
                RenameTake {
                    clip,
                    take,
                    name: s.text.clone(),
                }
            } else {
                FlattenTakes { clip }
            }
        }
        110 => BounceToTrack {
            tracks: if s.flag {
                vec![track]
            } else {
                vec![track, resolve(&s.picks[1], &ids.tracks)]
            },
            start: b0,
            length: b1,
            source: s.text.clone(),
            name,
            mute_sources: s.some[1],
        },
        111 => SetNotesMuted {
            clip: note_clip,
            notes: if s.some[0] {
                vec![note]
            } else {
                vec![note, u64::MAX]
            },
            muted: s.flag,
        },
        112 => SetTrackDelay {
            track,
            delay_ms: s.level,
        },
        113 => SetAutomationMode {
            track: opt(!s.flag, track),
            mode: [
                AutomationMode::Off,
                AutomationMode::Read,
                AutomationMode::Touch,
                AutomationMode::Latch,
                AutomationMode::Write,
                AutomationMode::Trim,
            ][s.index % 6],
        },
        114 | 115 => {
            // Mostly the clip's own track or one of its devices (else another's, which fails).
            let own = p.clip(clip).and_then(|c| p.track(c.track));
            let own_track = own.map_or(track, |t| t.id);
            let own_device = own
                .and_then(|t| t.instrument.as_ref().or(t.bus.effects.first()))
                .map_or(device, |d| d.id);
            let target = match s.index % 5 {
                0 => AutomationTarget::TrackVolume { track: own_track },
                1 => AutomationTarget::TrackPan { track: own_track },
                2 => AutomationTarget::MasterVolume,
                3 => AutomationTarget::DeviceParam {
                    device: own_device,
                    param: s.text.clone(),
                },
                _ => AutomationTarget::DeviceParam {
                    device,
                    param: "gain".into(),
                },
            };
            if s.variant % VARIANTS == 114 {
                SetClipEnvelope {
                    clip,
                    target,
                    points: auto_points(s),
                    mode: if s.flag {
                        ClipEnvelopeMode::Modulate
                    } else {
                        ClipEnvelopeMode::Absolute
                    },
                }
            } else {
                // An envelope some clip has, most of the time.
                let has = p.clips.iter().find(|c| !c.envelopes.is_empty());
                match has {
                    Some(c) if s.some[0] => RemoveClipEnvelope {
                        clip: c.id,
                        target: c.envelopes[0].target.clone(),
                    },
                    _ => RemoveClipEnvelope { clip, target },
                }
            }
        }
        116 => {
            let (from, to) = (b0.min(b1), b0.max(b1));
            let mut points = auto_points(s);
            // Mostly within the pass (else outside it, which must fail).
            if s.flag {
                for q in &mut points {
                    if q.beat.is_finite() && from.is_finite() && to.is_finite() {
                        q.beat = q.beat.clamp(from, to);
                    }
                }
            }
            WriteAutomation {
                target: auto_target(s, &ids, track, device),
                from,
                to,
                points,
                thin: opt(s.some[1], s.level / 100.0),
            }
        }
        117 => ThinAutomation {
            lane,
            from: opt(s.some[0], b0.min(b1)),
            to: opt(s.some[1], b0.max(b1)),
            tolerance: if s.flag { 0.01 } else { s.level },
        },
        // Banks `bank0`..`bank2`: some of them linked in the furnished project, so unlinking
        // sometimes succeeds. A bad link (a file that escapes, no licence) is made from the flag.
        118 => LinkSoundbank {
            link: SoundbankLink {
                id: format!("bank{}", s.index % 3),
                name: s.text.clone(),
                format: "sf2".into(),
                file: if s.flag {
                    "a/b.sf2".into()
                } else {
                    "../b.sf2".into()
                },
                source_url: String::new(),
                sha256: String::new(),
                size_bytes: s.u8s[0] as u64,
                licence_id: if s.some[0] {
                    "CC0-1.0".into()
                } else {
                    " ".into()
                },
                licence_name: String::new(),
                licence_url: String::new(),
                attribution: s.text.clone(),
            },
        },
        119 => UnlinkSoundbank {
            id: format!("bank{}", s.index % 3),
        },
        _ => unreachable!(),
    }
}

// ---------------------------------------------------------------------------------------------
// Invariants of a project, whatever was done to it.

fn finite_f32(v: f32) -> bool {
    v.is_finite()
}

fn check_project(p: &Project) -> Result<(), String> {
    let mut problems = Vec::new();
    let mut bad = |s: String| problems.push(s);

    if !(p.tempo_bpm.is_finite() && (20.0..=999.0).contains(&p.tempo_bpm)) {
        bad(format!("tempo {}", p.tempo_bpm));
    }
    let (num, den) = p.time_signature;
    if num == 0 || !den.is_power_of_two() {
        bad(format!("time signature {num}/{den}"));
    }
    if let Some((a, b)) = p.loop_region {
        if !(a.is_finite() && b.is_finite() && a >= 0.0 && b > a) {
            bad(format!("loop region {a}..{b}"));
        }
    }
    let bus_ok = |b: &Bus| {
        finite_f32(b.volume_db)
            && (-144.0..=24.0).contains(&b.volume_db)
            && finite_f32(b.pan)
            && (-1.0..=1.0).contains(&b.pan)
            && (-24.0..=24.0).contains(&b.trim_db)
            && (0.0..=2.0).contains(&b.width)
            && (-studio_core::MAX_TRACK_DELAY_MS..=studio_core::MAX_TRACK_DELAY_MS)
                .contains(&b.delay_ms)
    };
    if !bus_ok(&p.master) {
        bad(format!(
            "master volume {} pan {}",
            p.master.volume_db, p.master.pan
        ));
    }

    let mut seen = BTreeSet::new();
    let mut id = |what: &str, id: Id, bad: &mut dyn FnMut(String)| {
        if !seen.insert(id) {
            bad(format!("{what} id {id} is not unique"));
        }
        if id >= p.next_id {
            bad(format!("{what} id {id} >= next_id {}", p.next_id));
        }
    };
    for sc in &p.scenes {
        id("scene", sc.id, &mut bad);
    }
    for v in &p.vcas {
        id("vca", v.id, &mut bad);
        if !(v.volume_db.is_finite() && (-144.0..=24.0).contains(&v.volume_db)) {
            bad(format!("vca {} volume {}", v.id, v.volume_db));
        }
    }
    // Soundbank links: unique ids a folder name can take, files inside their bank, a licence.
    let mut bank_ids = BTreeSet::new();
    for l in &p.soundbanks {
        if !bank_ids.insert(l.id.clone()) {
            bad(format!("soundbank {} linked twice", l.id));
        }
        if l.id.is_empty() || l.id.contains(['/', '\\']) || l.id.starts_with('.') {
            bad(format!("soundbank id {:?}", l.id));
        }
        if l.file.starts_with('/') || l.file.split('/').any(|c| c == "..") {
            bad(format!(
                "soundbank {} file {:?} leaves its folder",
                l.id, l.file
            ));
        }
        if l.licence_id.trim().is_empty() {
            bad(format!("soundbank {} has no licence", l.id));
        }
    }
    let mut devices: Vec<&Device> = p.master.effects.iter().collect();
    for t in &p.tracks {
        id("track", t.id, &mut bad);
        if !bus_ok(&t.bus) {
            bad(format!(
                "track {} volume {} pan {}",
                t.id, t.bus.volume_db, t.bus.pan
            ));
        }
        if t.vca.is_some_and(|v| p.vca(v).is_none()) {
            bad(format!("track {} on a missing VCA {:?}", t.id, t.vca));
        }
        if t.link.is_some_and(|l| l > 25) {
            bad(format!("track {} link group {:?}", t.id, t.link));
        }
        if t.kind != TrackKind::Instrument && t.instrument.is_some() {
            bad(format!("{:?} track {} has an instrument", t.kind, t.id));
        }
        let mut targets = BTreeSet::new();
        for send in &t.sends {
            if t.kind == TrackKind::Return {
                bad(format!("return track {} sends", t.id));
            }
            let kind = p.track(send.target).map(|r| r.kind);
            if !matches!(kind, Some(TrackKind::Return | TrackKind::Group)) || send.target == t.id {
                bad(format!(
                    "track {} sends to {} (not a return or another group)",
                    t.id, send.target
                ));
            }
            if !targets.insert(send.target) {
                bad(format!("track {} sends twice to {}", t.id, send.target));
            }
            if !(send.level_db.is_finite() && (-144.0..=24.0).contains(&send.level_db)) {
                bad(format!("track {} send level {}", t.id, send.level_db));
            }
        }
        for d in &t.bus.effects {
            if d.sidechain == Some(t.id) {
                bad(format!("effect {} keyed from its own track", d.id));
            }
        }
        devices.extend(t.instrument.iter());
        devices.extend(t.bus.effects.iter());
    }
    for d in devices {
        id("device", d.id, &mut bad);
        if let Some(src) = d.sidechain {
            if p.track(src).is_none() {
                bad(format!("device {} keyed from missing track {src}", d.id));
            }
        }
        for (k, v) in &d.params {
            if !v.is_finite() {
                bad(format!("device {} param {k:?} = {v}", d.id));
            }
        }
    }
    for m in &p.markers {
        id("marker", m.id, &mut bad);
        if !(m.beat.is_finite() && m.beat >= 0.0) {
            bad(format!("marker {} at {}", m.id, m.beat));
        }
    }
    if p.markers.windows(2).any(|w| w[0].beat > w[1].beat) {
        bad("markers out of order".into());
    }
    for c in &p.clips {
        id("clip", c.id, &mut bad);
        let end = c.start + c.length;
        if !(c.start.is_finite() && c.start >= 0.0 && c.length > 0.0 && end.is_finite()) {
            bad(format!("clip {} spans {} + {}", c.id, c.start, c.length));
        }
        match p.track(c.track) {
            None => bad(format!("clip {} on missing track {}", c.id, c.track)),
            Some(t) => {
                let fits = matches!(
                    (&c.content, t.kind),
                    (ClipContent::Midi { .. }, TrackKind::Instrument)
                        | (ClipContent::Audio { .. }, TrackKind::Audio)
                );
                if !fits {
                    bad(format!("clip {} does not fit track {}", c.id, t.id));
                }
            }
        }
        // Clip envelopes: one per target, on the clip's own track, finite sorted points.
        for (i, e) in c.envelopes.iter().enumerate() {
            let on_track = match &e.target {
                AutomationTarget::TrackVolume { track } | AutomationTarget::TrackPan { track } => {
                    *track == c.track
                }
                AutomationTarget::MasterVolume | AutomationTarget::SendLevel { .. } => false,
                AutomationTarget::DeviceParam { device, .. } => p.track(c.track).is_some_and(|t| {
                    t.instrument.as_ref().is_some_and(|d| d.id == *device)
                        || t.bus.effects.iter().any(|d| d.id == *device)
                }),
            };
            if !on_track {
                bad(format!(
                    "clip {} envelope off its track: {:?}",
                    c.id, e.target
                ));
            }
            if c.envelopes[..i].iter().any(|o| o.target == e.target) {
                bad(format!(
                    "clip {} has two envelopes for {:?}",
                    c.id, e.target
                ));
            }
            let ok = !e.points.is_empty()
                && e.points.iter().all(|q| {
                    q.beat.is_finite()
                        && q.beat >= 0.0
                        && q.value.is_finite()
                        && q.curve.is_finite()
                })
                && e.points.windows(2).all(|w| w[0].beat <= w[1].beat);
            if !ok {
                bad(format!("clip {} envelope points {:?}", c.id, e.points));
            }
        }
        match &c.content {
            ClipContent::Midi { notes } => {
                for n in notes {
                    id("note", n.id, &mut bad);
                    let ok = n.pitch <= 127
                        && (0.0..=1.0).contains(&n.velocity)
                        && n.start.is_finite()
                        && n.start >= 0.0
                        && n.length > 0.0
                        && (n.start + n.length).is_finite();
                    if !ok {
                        bad(format!("note {} in clip {}: {n:?}", n.id, c.id));
                    }
                }
            }
            ClipContent::Audio {
                offset_seconds,
                gain_db,
                warp,
                ..
            } => {
                if !(offset_seconds.is_finite() && gain_db.is_finite()) {
                    bad(format!("audio clip {} offset/gain not finite", c.id));
                }
                let bpm_ok = warp
                    .original_bpm
                    .is_none_or(|b| (20.0..=999.0).contains(&b));
                let pitch_ok = (-48.0..=48.0).contains(&warp.transpose)
                    && (-100.0..=100.0).contains(&warp.cents);
                let markers_ok =
                    warp.markers.iter().all(|m| {
                        m.sample_seconds.is_finite() && m.beat.is_finite() && m.id < p.next_id
                    }) && warp.markers.windows(2).all(|w| {
                        w[0].sample_seconds < w[1].sample_seconds && w[0].beat < w[1].beat
                    }) && warp
                        .markers
                        .iter()
                        .map(|m| m.id)
                        .collect::<BTreeSet<_>>()
                        .len()
                        == warp.markers.len();
                if !(bpm_ok && pitch_ok && markers_ok) {
                    bad(format!("audio clip {} warp: {warp:?}", c.id));
                }
            }
        }
    }

    for l in &p.automation {
        id("automation lane", l.id, &mut bad);
        if l.points.windows(2).any(|w| w[0].beat > w[1].beat) {
            bad(format!("automation lane {} out of order", l.id));
        }
        if l.points
            .iter()
            .any(|q| !(q.beat.is_finite() && q.beat >= 0.0 && q.value.is_finite()))
        {
            bad(format!("automation lane {} has a bad point", l.id));
        }
    }

    // Linked clips hold one content (their notes' ids aside), and a link is never of one clip.
    let bare = |c: &Clip| match &c.content {
        ClipContent::Midi { notes } => ClipContent::Midi {
            notes: notes.iter().map(|n| Note { id: 0, ..n.clone() }).collect(),
        },
        audio => audio.clone(),
    };
    for c in p.clips.iter().filter(|c| c.link.is_some()) {
        let group: Vec<&Clip> = p.clips.iter().filter(|x| x.link == c.link).collect();
        if group.len() < 2 {
            bad(format!("clip {} is linked alone", c.id));
        }
        if group.iter().any(|x| bare(x) != bare(c)) {
            bad(format!("linked clip {} differs from its group", c.id));
        }
    }

    // A send lane goes when its send does.
    for l in &p.automation {
        if let AutomationTarget::SendLevel { track, target } = l.target {
            let sends = p
                .track(track)
                .is_some_and(|t| t.sends.iter().any(|s| s.target == target));
            if !sends {
                bad(format!("lane {} automates a send that is gone", l.id));
            }
        }
    }

    match serde_json::to_string(p) {
        Err(e) => bad(format!("does not serialise: {e}")),
        Ok(json) => match serde_json::from_str::<Project>(&json) {
            Err(e) => bad(format!("does not deserialise: {e}\n{json}")),
            Ok(back) if &back != p => bad(format!("JSON round trip changes it:\n{json}")),
            Ok(_) => {}
        },
    }

    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

// ---------------------------------------------------------------------------------------------
// The state machine.

/// Counts what the session logs, to check every action reaches the sink once, keeps the log to
/// replay it, and writes it to a real action log file (JSON lines) too.
#[derive(Clone, Default)]
struct Counts(
    Arc<Mutex<(usize, usize, usize)>>,
    Arc<Mutex<Vec<Action>>>,
    Arc<Mutex<Option<studio_log::ActionLog>>>,
);

impl ActionSink for Counts {
    fn record(&mut self, actor: &Actor, source: Source, action: &Action, project: &Project) {
        let mut c = self.0.lock().unwrap();
        match action {
            Action::Command { .. } => c.0 += 1,
            Action::Rejected { .. } => c.1 += 1,
            Action::Undo | Action::Redo | Action::Event { .. } => c.2 += 1,
        }
        self.1.lock().unwrap().push(action.clone());
        if let Some(log) = self.2.lock().unwrap().as_mut() {
            log.record(actor, source, action, project);
        }
    }
}

/// A fresh action log file for one sequence.
fn log_file() -> std::path::PathBuf {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nervess-prop-log-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{n}.jsonl"));
    let _ = std::fs::remove_file(&path);
    path
}

/// A project with something of every sort in it, so sequences start with ids to aim at.
fn furnished() -> Project {
    use Command::*;
    let me = Actor::agent("setup");
    let mut s = Session::new(Project::default());
    let run = |s: &mut Session, c: Command| s.execute(&me, Source::Script, c).unwrap().created;
    for i in 0..3 {
        run(
            &mut s,
            LinkSoundbank {
                link: SoundbankLink {
                    id: format!("bank{i}"),
                    name: format!("Bank {i}"),
                    format: "sf2".into(),
                    file: "bank.sf2".into(),
                    source_url: String::new(),
                    sha256: String::new(),
                    size_bytes: 0,
                    licence_id: "CC0-1.0".into(),
                    licence_name: String::new(),
                    licence_url: String::new(),
                    attribution: String::new(),
                },
            },
        );
    }
    run(
        &mut s,
        AddTempoChange {
            beat: 16.0,
            bpm: 96.0,
        },
    );
    run(
        &mut s,
        AddMeterChange {
            beat: 24.0,
            numerator: 7,
            denominator: 8,
        },
    );
    let lead = run(
        &mut s,
        AddTrack {
            name: "Lead".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        },
    )[0];
    let vox = run(
        &mut s,
        AddTrack {
            name: "Vox".into(),
            kind: TrackKind::Audio,
            color: None,
            index: None,
        },
    )[0];
    run(
        &mut s,
        SetInstrument {
            track: lead,
            kind: "synth.fm4".into(),
            name: None,
        },
    );
    run(
        &mut s,
        AddEffect {
            track: Some(lead),
            kind: "fx.delay".into(),
            name: None,
            index: None,
        },
    );
    run(
        &mut s,
        AddEffect {
            track: None,
            kind: "fx.limiter".into(),
            name: None,
            index: None,
        },
    );
    let clip = run(
        &mut s,
        AddMidiClip {
            track: lead,
            start: 0.0,
            length: 4.0,
            name: None,
        },
    )[0];
    run(
        &mut s,
        AddNotes {
            clip,
            notes: (0..4)
                .map(|i| NoteSpec {
                    pitch: 60 + i * 4,
                    start: i as f64,
                    length: 1.0,
                    velocity: 0.8,
                })
                .collect(),
        },
    );
    // A clip envelope, so clip edits meet one.
    run(
        &mut s,
        SetClipEnvelope {
            clip,
            target: AutomationTarget::TrackVolume { track: lead },
            points: vec![
                AutomationPoint {
                    beat: 0.0,
                    value: 0.0,
                    curve: 0.0,
                    shape: Default::default(),
                },
                AutomationPoint {
                    beat: 4.0,
                    value: -6.0,
                    curve: 0.3,
                    shape: Default::default(),
                },
            ],
            mode: ClipEnvelopeMode::Modulate,
        },
    );
    // A second pattern on the lead, so clips have a neighbour to join.
    run(
        &mut s,
        DuplicateClip {
            clip,
            start: Some(8.0),
            track: None,
        },
    );
    let vox_clip = run(
        &mut s,
        AddAudioClip {
            track: vox,
            start: 0.0,
            length: 8.0,
            source: "vox.wav".into(),
            name: None,
        },
    )[0];
    // Warped, with markers to move and remove.
    run(
        &mut s,
        SetAudioWarp {
            clip: vox_clip,
            enabled: Some(true),
            original_bpm: Some(100.0),
            mode: None,
        },
    );
    for (sample_seconds, beat) in [(0.5, 1.0), (2.0, 4.0)] {
        run(
            &mut s,
            AddWarpMarker {
                clip: vox_clip,
                sample_seconds,
                beat: Some(beat),
                snap: None,
            },
        );
    }
    run(
        &mut s,
        AddMarker {
            beat: 0.0,
            name: Some("Intro".into()),
            color: None,
        },
    );
    let verb = run(
        &mut s,
        AddTrack {
            name: "Verb".into(),
            kind: TrackKind::Return,
            color: None,
            index: None,
        },
    )[0];
    run(
        &mut s,
        SetSend {
            track: lead,
            target: verb,
            level_db: -12.0,
            pre_fader: false,
        },
    );
    let limiter = s.project().master.effects[0].id;
    run(
        &mut s,
        SetSidechain {
            device: limiter,
            source: Some(lead),
        },
    );
    run(
        &mut s,
        AddAutomationLane {
            target: AutomationTarget::TrackVolume { track: lead },
            points: vec![
                AutomationPoint {
                    beat: 0.0,
                    value: -12.0,
                    curve: 0.0,
                    shape: Default::default(),
                },
                AutomationPoint {
                    beat: 4.0,
                    value: 0.0,
                    curve: 0.0,
                    shape: Default::default(),
                },
            ],
        },
    );
    let take = |pitch| {
        vec![NoteSpec {
            pitch,
            start: 0.0,
            length: 1.0,
            velocity: 0.8,
        }]
    };
    run(
        &mut s,
        RecordMidi {
            track: lead,
            start: 32.0,
            length: 4.0,
            mode: RecordMode::Overdub,
            takes: vec![take(60), take(62), take(64)],
        },
    );
    run(
        &mut s,
        AddMidiMapping {
            channel: None,
            cc: 74,
            target: MappingTarget::TrackVolume { track: lead },
            min: None,
            max: None,
        },
    );
    run(
        &mut s,
        AddVca {
            name: None,
            tracks: vec![lead],
        },
    );
    run(
        &mut s,
        SaveMixerScene {
            name: None,
            scene: None,
        },
    );
    s.project().clone()
}

fn snapshot(s: &Session) -> (Project, u64) {
    (s.project().clone(), s.revision())
}

/// Runs one sequence and checks every property after every step.
/// How often each variant was tried and succeeded, to check the generator reaches them all.
type Tally = std::cell::RefCell<[(u32, u32); VARIANTS]>;

fn run_sequence(
    start: Project,
    ops: &[Op],
    kinds: &[String],
    tally: &Tally,
) -> Result<(), TestCaseError> {
    let me = Actor::agent("prop");
    let counts = Counts::default();
    let log_path = log_file();
    *counts.2.lock().unwrap() = Some(studio_log::ActionLog::open(&log_path).unwrap());
    let mut s = Session::new(start.clone()).with_sink(Box::new(counts.clone()));
    // What undo and redo must give back, newest last.
    let mut undo: Vec<Project> = Vec::new();
    let mut redo: Vec<Project> = Vec::new();
    let mut logged = (0, 0, 0);

    for (step, op) in ops.iter().enumerate() {
        let (before, rev) = snapshot(&s);
        let ctx = |what: &str| format!("step {step}: {what}\nop: {op:?}");
        match op {
            Op::Undo => {
                let did = s.undo(&me, Source::Ui);
                prop_assert_eq!(did, !undo.is_empty(), "{}", ctx("undo availability"));
                if let Some(expected) = undo.pop() {
                    prop_assert!(s.project() == &expected, "{}", ctx("undo restores"));
                    redo.push(before);
                    logged.2 += 1;
                }
            }
            Op::Redo => {
                let did = s.redo(&me, Source::Ui);
                prop_assert_eq!(did, !redo.is_empty(), "{}", ctx("redo availability"));
                if let Some(expected) = redo.pop() {
                    prop_assert!(s.project() == &expected, "{}", ctx("redo restores"));
                    undo.push(before);
                    logged.2 += 1;
                }
            }
            Op::One(seed) => {
                let cmd = build(seed, &before, kinds);
                let ctx = |what: &str| format!("{}\ncommand: {cmd:?}", ctx(what));
                let result = s.execute(&me, Source::Mcp, cmd.clone());
                {
                    let t = &mut tally.borrow_mut()[variant_index(&cmd)];
                    t.0 += 1;
                    t.1 += result.is_ok() as u32;
                }
                match result {
                    Ok(out) => {
                        logged.0 += 1;
                        check_created(&before, s.project(), &out.created)
                            .map_err(|e| TestCaseError::fail(ctx(&format!("created ids: {e}"))))?;
                        check_step(&mut s, &me, &before, rev)
                            .map_err(|e| TestCaseError::fail(ctx(&e)))?;
                        undo.push(before);
                        redo.clear();
                        logged.2 += 2; // check_step's undo and redo
                    }
                    Err(e) => {
                        logged.1 += 1;
                        prop_assert!(s.project() == &before, "{}", ctx("failure changed it"));
                        prop_assert_eq!(
                            s.revision(),
                            rev,
                            "{}",
                            ctx(&format!("failure ({e}) bumped the revision"))
                        );
                        // Serialising the error must work too (the API sends it).
                        let json = serde_json::to_string(&e).unwrap();
                        prop_assert_eq!(serde_json::from_str::<CommandError>(&json).unwrap(), e);
                    }
                }
            }
            Op::Gesture(levels) => {
                let Some(track) = before.tracks.first().map(|t| t.id) else {
                    continue;
                };
                let mut ok = 0;
                for &volume_db in levels {
                    let cmd = Command::SetTrackVolume { track, volume_db };
                    match s.execute_gesture(&me, Source::Ui, cmd, "fader") {
                        Ok(_) => ok += 1,
                        Err(_) => logged.1 += 1,
                    }
                }
                logged.0 += ok;
                if ok > 0 {
                    let rev = s.revision() - 1;
                    check_step(&mut s, &me, &before, rev)
                        .map_err(|e| TestCaseError::fail(ctx(&format!("gesture: {e}"))))?;
                    undo.push(before);
                    redo.clear();
                    logged.2 += 2;
                }
            }
            Op::Batch(seeds) => {
                // Each command is built against the project as the batch has left it so far,
                // so batches can refer to what earlier commands in them created.
                let mut scratch = before.clone();
                let mut cmds = Vec::new();
                let mut fails = false;
                for seed in seeds {
                    let c = build(seed, &scratch, kinds);
                    fails |= apply(&mut scratch, &c).is_err();
                    cmds.push(c);
                    if fails {
                        break;
                    }
                }
                let ctx = |what: &str| format!("{}\ncommands: {cmds:#?}", ctx(what));
                match s.execute_batch(&me, Source::Mcp, cmds.clone()) {
                    Ok(outs) if cmds.is_empty() => {
                        prop_assert!(outs.is_empty());
                        prop_assert!(s.project() == &before, "{}", ctx("empty batch changed it"));
                        prop_assert_eq!(s.revision(), rev, "{}", ctx("empty batch is a step"));
                    }
                    Ok(outs) => {
                        prop_assert!(!fails, "{}", ctx("batch passed though a command fails"));
                        prop_assert_eq!(outs.len(), cmds.len());
                        prop_assert!(
                            s.project() == &scratch,
                            "{}",
                            ctx("batch is not its commands in order")
                        );
                        logged.0 += cmds.len();
                        let created: Vec<Id> =
                            outs.iter().flat_map(|o| o.created.clone()).collect();
                        check_created(&before, s.project(), &created)
                            .map_err(|e| TestCaseError::fail(ctx(&format!("created ids: {e}"))))?;
                        check_step(&mut s, &me, &before, rev)
                            .map_err(|e| TestCaseError::fail(ctx(&e)))?;
                        undo.push(before);
                        redo.clear();
                        logged.2 += 2; // check_step's undo and redo
                    }
                    Err(_) => {
                        prop_assert!(
                            fails,
                            "{}",
                            ctx("batch failed though every command applies")
                        );
                        logged.1 += 1;
                        prop_assert!(s.project() == &before, "{}", ctx("failed batch changed it"));
                        prop_assert_eq!(
                            s.revision(),
                            rev,
                            "{}",
                            ctx("failed batch bumped the revision")
                        );
                    }
                }
            }
        }
        prop_assert_eq!(s.can_undo(), !undo.is_empty(), "step {}: can_undo", step);
        prop_assert_eq!(s.can_redo(), !redo.is_empty(), "step {}: can_redo", step);
        if let Err(e) = check_project(s.project()) {
            return Err(TestCaseError::fail(format!(
                "step {step}: invalid project after {op:?}\n{e}"
            )));
        }
        let got = *counts.0.lock().unwrap();
        prop_assert_eq!(
            got,
            logged,
            "step {}: actions logged (commands, rejected, undo/redo)",
            step
        );
    }

    // The log replays: what it recorded, done again from the start, ends where the session is.
    // Both as recorded and as read back from the log file, whose JSON must carry everything.
    *counts.2.lock().unwrap() = None; // flushes and closes the file
    let from_file = studio_log::read_all(&log_path).unwrap();
    let recorded = counts.1.lock().unwrap().clone();
    // JSON has no NaN or infinity: a rejected command holding one is written with `null` there,
    // which reads back as `None` in an optional field and not at all elsewhere (readers skip the
    // line). Nothing else may be lost or changed. (A command that applies never holds one:
    // `check_project` would have failed.)
    let readable: Vec<Action> = recorded
        .iter()
        .filter_map(|a| {
            let back = serde_json::from_str::<Action>(&serde_json::to_string(a).unwrap());
            if back.is_err() {
                assert!(matches!(a, Action::Rejected { .. }), "unreadable: {a:?}");
            }
            back.ok()
        })
        .collect();
    if from_file.len() != readable.len() {
        let text = std::fs::read_to_string(&log_path).unwrap_or_default();
        return Err(TestCaseError::fail(format!(
            "{} entries in the log file, {} readable recorded\nfile:\n{text}\nrecorded: {recorded:?}",
            from_file.len(),
            readable.len()
        )));
    }
    for (e, a) in from_file.iter().zip(&readable) {
        prop_assert!(
            serde_json::to_value(&e.action).unwrap() == serde_json::to_value(a).unwrap(),
            "the file reads back another action: {:?}",
            e.action
        );
    }
    let _ = std::fs::remove_file(&log_path);
    let mut again = Session::new(start.clone());
    for (i, action) in recorded.iter().enumerate() {
        again
            .replay(&me, Source::Ui, action)
            .map_err(|e| TestCaseError::fail(format!("log entry {i} ({action:?}) fails: {e}")))?;
    }
    let mut from_disk = Session::new(start);
    for e in &from_file {
        from_disk
            .replay(&e.actor, e.source, &e.action)
            .map_err(|err| TestCaseError::fail(format!("log file entry {} fails: {err}", e.seq)))?;
    }
    prop_assert!(
        from_disk.project() == s.project(),
        "the log file replays to another project"
    );
    prop_assert!(
        again.project() == s.project(),
        "the log replays to another project"
    );
    prop_assert_eq!(again.can_undo(), s.can_undo(), "replayed undo history");

    // And all the way back: every step undoes to exactly what it was.
    while let Some(expected) = undo.pop() {
        prop_assert!(s.undo(&me, Source::Ui));
        prop_assert!(s.project() == &expected, "undoing the whole history");
    }
    prop_assert!(!s.can_undo());
    Ok(())
}

/// After a successful step: undo gives back `before` exactly, redo the result exactly, and the
/// revision moved by one per change.
fn check_step(s: &mut Session, me: &Actor, before: &Project, rev: u64) -> Result<(), String> {
    let after = s.project().clone();
    if s.revision() != rev + 1 {
        return Err(format!("revision {} after {rev}", s.revision()));
    }
    if !s.undo(me, Source::Ui) {
        return Err("nothing to undo after a successful command".into());
    }
    if s.project() != before {
        return Err("undo does not restore the project before".into());
    }
    if s.can_redo() && !s.redo(me, Source::Ui) {
        return Err("redo failed".into());
    }
    if s.project() != &after {
        return Err("redo does not restore the project after".into());
    }
    if s.can_redo() {
        return Err("redo stack not empty after undo + redo".into());
    }
    Ok(())
}

/// Ids a command reports as created are new and distinct.
fn check_created(before: &Project, after: &Project, created: &[Id]) -> Result<(), String> {
    let distinct: BTreeSet<_> = created.iter().collect();
    if distinct.len() != created.len() {
        return Err(format!("duplicates in {created:?}"));
    }
    for &id in created {
        if id < before.next_id || id >= after.next_id {
            return Err(format!("{id} not freshly allocated"));
        }
    }
    Ok(())
}

fn config(cases: u32) -> Config {
    // `PROPTEST_CASES=5000` for a longer local run.
    let cases = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(cases);
    Config {
        cases,
        failure_persistence: None,
        // A fixed seed (see `runner`): CI and local runs see the same cases.
        rng_algorithm: proptest::test_runner::RngAlgorithm::ChaCha,
        max_shrink_iters: 2048,
        ..Config::default()
    }
}

fn runner(cases: u32) -> TestRunner {
    TestRunner::new_with_rng(
        config(cases),
        proptest::test_runner::TestRng::from_seed(
            proptest::test_runner::RngAlgorithm::ChaCha,
            &[7; 32],
        ),
    )
}

fn run(runner: &mut TestRunner, strategy: impl Strategy<Value = (bool, Vec<Op>)>) {
    let kinds = kinds();
    let full = furnished();
    let tally: Tally = std::cell::RefCell::new([(0, 0); VARIANTS]);
    let result = runner.run(&strategy, |(furnish, ops)| {
        let start = if furnish {
            full.clone()
        } else {
            Project::default()
        };
        run_sequence(start, &ops, &kinds, &tally)
    });
    if let Err(e) = result {
        panic!("{e}");
    }
    // Every variant succeeded at least once: the generator is not stuck on ids that never exist
    // or values that never pass.
    let tally = tally.into_inner();
    let stuck: Vec<String> = (0..VARIANTS)
        .filter(|&v| tally[v].1 == 0)
        .map(|v| format!("{v}: {:?}", tally[v]))
        .collect();
    assert!(
        stuck.is_empty(),
        "variants that never succeeded (index: (tried, ok)): {stuck:?}"
    );
}

#[test]
fn random_command_sequences_keep_every_property() {
    let mut r = runner(384);
    run(
        &mut r,
        (
            prop::bool::weighted(0.7),
            prop::collection::vec(op(), 1..40),
        ),
    );
}

#[test]
fn single_commands_on_a_furnished_project() {
    // One command at a time from the same start, so every variant meets real ids often (about
    // thirty tries each).
    let mut r = runner(2048);
    run(
        &mut r,
        (
            Just(true),
            prop::collection::vec(seed().prop_map(Op::One), 1..2),
        ),
    );
}

// ---------------------------------------------------------------------------------------------
// Serde: commands, outcomes and errors are the action log's records and the API's payloads.

/// Whether a command holds a number JSON cannot carry (JSON has no NaN or infinity): such floats
/// print as `NaN` / `inf` in `Debug`, outside the quoted strings.
fn has_non_finite(c: &Command) -> bool {
    let dbg = format!("{c:?}");
    let mut outside = String::new();
    let mut in_str = false;
    let mut escaped = false;
    for ch in dbg.chars() {
        match (in_str, escaped, ch) {
            (true, true, _) => escaped = false,
            (true, false, '\\') => escaped = true,
            (_, false, '"') => in_str = !in_str,
            (false, _, ch) => outside.push(ch),
            _ => {}
        }
    }
    outside
        .split(|ch: char| !ch.is_ascii_alphabetic())
        .any(|w| w == "NaN" || w == "inf")
}

#[test]
fn every_command_round_trips_through_json() {
    let kinds = kinds();
    let full = furnished();
    let mut r = runner(1024);
    let mut seen = [false; VARIANTS];
    let seen_cell = std::cell::RefCell::new(&mut seen);
    r.run(&seed(), |s| {
        let cmd = build(&s, &full, &kinds);
        seen_cell.borrow_mut()[variant_index(&cmd)] = true;
        let json = serde_json::to_string(&cmd).expect("serialises");
        if has_non_finite(&cmd) {
            // JSON writes NaN and infinities as null, which does not read back as a number:
            // such a command can only ever be rejected, and is logged as such.
            return Ok(());
        }
        let back: Command =
            serde_json::from_str(&json).map_err(|e| TestCaseError::fail(format!("{e}: {json}")))?;
        prop_assert_eq!(back, cmd, "{}", json);
        Ok(())
    })
    .unwrap();
    let missing: Vec<usize> = (0..VARIANTS).filter(|i| !seen[*i]).collect();
    assert!(missing.is_empty(), "variants never generated: {missing:?}");
}

#[test]
fn the_generator_builds_every_variant() {
    let kinds = kinds();
    let p = furnished();
    for v in 0..VARIANTS {
        let s = Seed {
            variant: v,
            picks: [Pick::Existing(0), Pick::Existing(0)],
            beats: [1.0, 2.0],
            level: 0.5,
            u8s: [4, 4],
            text: "x".into(),
            flag: true,
            some: [true; 4],
            index: 1,
            kind: 0,
            notes: vec![],
            params: vec![(1, 0.5)],
        };
        let c = build(&s, &p, &kinds);
        assert_eq!(variant_index(&c), v, "build({v}) made {c:?}");
    }
}

#[test]
fn outcomes_and_errors_round_trip_through_json() {
    let mut r = runner(256);
    let strategy = (
        prop::collection::vec(any::<u64>(), 0..8),
        any::<u64>(),
        "\\PC{0,30}",
    );
    r.run(&strategy, |(created, id, msg)| {
        let o = Outcome {
            created,
            removed: Some(msg.clone()),
        };
        let back: Outcome = serde_json::from_str(&serde_json::to_string(&o).unwrap()).unwrap();
        prop_assert_eq!(back, o);
        for e in [
            CommandError::NoTrack(id),
            CommandError::NoClip(id),
            CommandError::NoNote(id),
            CommandError::NoDevice(id),
            CommandError::NoMarker(id),
            CommandError::NoAutomationLane(id),
            CommandError::Invalid(msg.clone()),
        ] {
            let json = serde_json::to_string(&e).unwrap();
            let back: CommandError = serde_json::from_str(&json).unwrap();
            prop_assert_eq!(&back, &e);
            // Exhaustive, so a new error variant is added to this list.
            match e {
                CommandError::NoTrack(_)
                | CommandError::NoClip(_)
                | CommandError::NoNote(_)
                | CommandError::NoDevice(_)
                | CommandError::NoMarker(_)
                | CommandError::NoAutomationLane(_)
                | CommandError::Invalid(_) => {}
            }
        }
        Ok(())
    })
    .unwrap();
}
