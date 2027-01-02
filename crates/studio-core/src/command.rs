//! Commands: the only way the project changes. The UI, the MCP server and scripts all send these,
//! so every edit is undoable and lands in the action log the same way, whoever made it.
//!
//! Adding a command: add a variant here, handle it in [`apply`], add a test. Keep variants
//! serialisable and self-describing: they are the action log's records and the MCP tools' inputs.

use crate::live;
use crate::model::*;
use crate::warp::{Warp, WarpMode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    // Project and transport settings
    SetProjectName {
        name: String,
    },
    /// Changes the song's credits and notes: each field given replaces that field (trimmed;
    /// `tags` replaces the list, blanks and repeats dropped); fields left out stay.
    SetProjectInfo {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        artist: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        genre: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notes: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tags: Option<Vec<String>>,
    },
    /// Links a soundbank of the library to the project (replacing the link with the same id),
    /// so the project keeps its source, hash, licence and attribution.
    LinkSoundbank {
        link: SoundbankLink,
    },
    /// Removes a soundbank link. Devices still pointing at it stay silent until re-pointed.
    UnlinkSoundbank {
        id: String,
    },
    SetTempo {
        bpm: f64,
    },
    /// Sets the tempo from `beat` on (until the next change); replaces a change at that beat.
    /// The tempo at the start is [`Command::SetTempo`].
    AddTempoChange {
        beat: Beats,
        bpm: f64,
    },
    /// Removes the tempo change at `beat`.
    RemoveTempoChange {
        beat: Beats,
    },
    SetTimeSignature {
        numerator: u8,
        denominator: u8,
    },
    /// Sets the meter from `beat` on (until the next change); replaces a change at that beat.
    /// The meter at the start is [`Command::SetTimeSignature`].
    AddMeterChange {
        beat: Beats,
        numerator: u8,
        denominator: u8,
    },
    /// Removes the meter change at `beat`.
    RemoveMeterChange {
        beat: Beats,
    },
    SetLoopRegion {
        region: Option<(Beats, Beats)>,
    },

    // Arrangement markers (locators; each starts a section that runs to the next)
    /// Adds a marker; without a name it is called "Marker <n>".
    AddMarker {
        beat: Beats,
        name: Option<String>,
        color: Option<String>,
    },
    MoveMarker {
        marker: Id,
        beat: Beats,
    },
    RenameMarker {
        marker: Id,
        name: String,
    },
    /// An empty colour goes back to the theme's.
    SetMarkerColor {
        marker: Id,
        color: String,
    },
    RemoveMarker {
        marker: Id,
    },

    // Tracks
    AddTrack {
        name: String,
        kind: TrackKind,
        color: Option<String>,
        index: Option<usize>,
    },
    RemoveTrack {
        track: Id,
    },
    /// Copies a track right below itself: its instrument and effects (settings and all), its
    /// clips and notes, its mixer settings and sends, under "<name> 2" (or the name given).
    /// A group copies with the tracks inside it (nested groups too), after its last track.
    /// Creates the new track's id first, then its devices' and clips' ids (then the next
    /// copied track's, and so on).
    DuplicateTrack {
        track: Id,
        name: Option<String>,
    },
    RenameTrack {
        track: Id,
        name: String,
    },
    SetTrackColor {
        track: Id,
        color: String,
    },
    MoveTrack {
        track: Id,
        index: usize,
    },
    /// Puts a track into a group track (`None`: out of any group). A group cannot go inside
    /// itself or one of its own tracks.
    SetTrackGroup {
        track: Id,
        group: Option<Id>,
    },
    /// Makes a new group track where the first of `tracks` is and puts them all into it (they
    /// keep their order). Without a name it is called "Group <n>". Creates the group's id.
    GroupTracks {
        tracks: Vec<Id>,
        name: Option<String>,
    },
    SetTrackVolume {
        track: Id,
        volume_db: f32,
    },
    SetTrackPan {
        track: Id,
        pan: f32,
    },
    /// Nudges a track in time: `delay_ms` later (positive) or earlier (negative), within
    /// ±[`MAX_TRACK_DELAY_MS`]. Earlier works through delay compensation.
    SetTrackDelay {
        track: Id,
        delay_ms: f32,
    },
    SetTrackMute {
        track: Id,
        mute: bool,
    },
    SetTrackSolo {
        track: Id,
        solo: bool,
    },
    SetTrackArmed {
        track: Id,
        armed: bool,
    },
    /// Solo safe: other tracks' solos never silence this one.
    SetTrackSoloSafe {
        track: Id,
        safe: bool,
    },
    /// Makes a VCA fader at 0 dB and assigns `tracks` to it. Without a name it is "VCA <n>".
    /// Creates the VCA's id.
    AddVca {
        name: Option<String>,
        tracks: Vec<Id>,
    },
    /// Removes a VCA; its tracks keep their own faders.
    RemoveVca {
        vca: Id,
    },
    RenameVca {
        vca: Id,
        name: String,
    },
    SetVcaVolume {
        vca: Id,
        volume_db: f32,
    },
    SetVcaMute {
        vca: Id,
        mute: bool,
    },
    /// Assigns a track to a VCA, or takes it off with none.
    SetTrackVca {
        track: Id,
        vca: Option<Id>,
    },
    /// Keeps the mixer as a scene: a new one (named "Scene <n>" without a name, creating its
    /// id), or over `scene`, which keeps its name unless one is given.
    SaveMixerScene {
        name: Option<String>,
        scene: Option<Id>,
    },
    /// Sets the mixer back to a scene: levels, pans, mutes, solos, trims, widths, polarity,
    /// sends, VCAs and the master level. Tracks made since keep what they have.
    RecallMixerScene {
        scene: Id,
    },
    RenameMixerScene {
        scene: Id,
        name: String,
    },
    RemoveMixerScene {
        scene: Id,
    },
    /// A track's icon by name (at most 32 characters), or none for the automatic one.
    SetTrackIcon {
        track: Id,
        icon: Option<String>,
    },
    /// Puts a track into fader link group `link` (0-25, A-Z), or out of any with none.
    SetTrackLink {
        track: Id,
        link: Option<u8>,
    },
    SetMasterVolume {
        volume_db: f32,
    },
    /// A track's input trim in dB, before its effects (clamped to -24..+24).
    SetTrackTrim {
        track: Id,
        trim_db: f32,
    },
    /// Flips (or restores) a track's input polarity, before its effects.
    SetTrackPhase {
        track: Id,
        invert: bool,
    },
    /// A track's stereo width after its effects: 0 mono, 1 as is, up to 2 (clamped).
    SetTrackWidth {
        track: Id,
        width: f32,
    },
    /// Sums a channel to mono, after its width and before its pan (`track: None` is the
    /// master: the whole mix in mono, a mono compatibility check).
    SetChannelMono {
        track: Option<Id>,
        mono: bool,
    },
    /// The mixer's pan law, for every pan knob.
    SetPanLaw {
        law: PanLaw,
    },
    /// Adds a send from a track to a return track or a group (bus) track, or updates the one
    /// there. A send that would feed a signal back into itself is rejected.
    SetSend {
        track: Id,
        target: Id,
        level_db: f32,
        pre_fader: bool,
    },
    RemoveSend {
        track: Id,
        target: Id,
    },
    /// Freezes a track: from now on it plays `source`, audio rendered from its instrument,
    /// clips and effects (before the fader, from beat 0), instead of running its devices.
    FreezeTrack {
        track: Id,
        source: String,
    },
    /// Goes back to running the track's devices (a track that is not frozen stays as it is).
    UnfreezeTrack {
        track: Id,
    },
    /// Bounce in place: `source` (audio the caller rendered from `tracks` soloed, through their
    /// effects, faders and groups but not the master chain) becomes a new audio track holding
    /// one clip at `start` of `length` beats. The track goes right after the last of `tracks`
    /// (after the whole group, when one sits in a group), outside any group; without a name it is
    /// "<first track> bounce" (or "Bounce" for several). With `mute_sources` the tracks are
    /// muted so the song sounds the same. Creates the track's id, then the clip's.
    BounceToTrack {
        tracks: Vec<Id>,
        start: Beats,
        length: Beats,
        source: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        mute_sources: bool,
    },

    // Devices (instruments and effects)
    /// Puts an instrument on an instrument track, replacing the one there.
    SetInstrument {
        track: Id,
        kind: String,
        name: Option<String>,
    },
    /// Inserts an effect into a chain. `track: None` means the master bus.
    AddEffect {
        track: Option<Id>,
        kind: String,
        name: Option<String>,
        index: Option<usize>,
    },
    /// Removes an effect, or clears an instrument.
    RemoveDevice {
        device: Id,
    },
    /// Moves an effect within its chain.
    MoveEffect {
        device: Id,
        index: usize,
    },
    SetParam {
        device: Id,
        param: String,
        value: f32,
    },
    /// Sets several parameters at once (a preset, a tweak of many knobs).
    SetParams {
        device: Id,
        params: BTreeMap<String, f32>,
    },
    SetBypass {
        device: Id,
        bypass: bool,
    },
    /// Sets a device's string value (e.g. a sampler's `sample` path). An empty value removes it.
    SetDeviceData {
        device: Id,
        key: String,
        value: String,
    },

    /// Keys an effect from another track's signal (after that track's effects, before its
    /// fader), e.g. a bass compressor ducking under the kick. `source: None` goes back to the
    /// effect's own input. Effects that do not listen to a key ignore it.
    SetSidechain {
        device: Id,
        source: Option<Id>,
    },

    // Clips
    AddMidiClip {
        track: Id,
        start: Beats,
        length: Beats,
        name: Option<String>,
    },
    AddAudioClip {
        track: Id,
        start: Beats,
        length: Beats,
        source: String,
        name: Option<String>,
    },
    MoveClip {
        clip: Id,
        start: Beats,
        track: Option<Id>,
    },
    ResizeClip {
        clip: Id,
        length: Beats,
    },
    /// Moves a clip's start, keeping its end where it is: MIDI notes keep their place in the
    /// song (those now before the start go), audio keeps playing the same sound at the same
    /// time (its offset in the sample moves with the start; never before the sample begins).
    TrimClipStart {
        clip: Id,
        start: Beats,
    },
    RenameClip {
        clip: Id,
        name: String,
    },
    DuplicateClip {
        clip: Id,
        start: Option<Beats>,
        /// The track the copy goes on (one of the clip's kind); `None`: the clip's own track.
        /// A copy-drag onto another track is then one command, so one undo step.
        track: Option<Id>,
    },
    RemoveClip {
        clip: Id,
    },
    /// Links clips (two or more, all MIDI or all audio) into one pattern: they all take the
    /// first clip's content, and from then on an edit to the notes or audio settings of any of
    /// them is an edit to all. A clip already linked brings its whole group along.
    LinkClips {
        clips: Vec<Id>,
    },
    /// Takes a linked clip out of its link group; it keeps the content it has. A clip that is
    /// not linked stays as it is.
    MakeClipUnique {
        clip: Id,
    },
    /// Cuts a clip in two at song beat `at`: the clip keeps the left part, the right part is a
    /// new clip (MIDI notes that start after the cut move to it; audio carries on in its sample).
    SplitClip {
        clip: Id,
        at: Beats,
    },
    /// Joins clips on one track into the earliest of them, spanning from the first start to the
    /// last end; the others are removed. MIDI notes keep their song positions; audio clips join
    /// when they are pieces of one take (as a split leaves them).
    JoinClips {
        clips: Vec<Id>,
    },
    /// Moves an effect to another chain (`track: None` is the master bus) at `index`, keeping
    /// its id, params, bypass and sidechain; a sidechain from the new track itself is let go.
    MoveEffectToTrack {
        device: Id,
        track: Option<Id>,
        index: usize,
    },

    // Arrangement time: whole stretches of the song, across every track
    /// Opens a gap of `length` beats at `at`: clips, markers and the loop region from there on
    /// move later; a clip across `at` is cut in two around the gap.
    InsertTime {
        at: Beats,
        length: Beats,
    },
    /// Takes out `start..end`: what lies inside goes (clips are cut at the edges), and
    /// everything after moves earlier to close the gap.
    RemoveTime {
        start: Beats,
        end: Beats,
    },
    /// Repeats `start..end` right after itself: a gap is opened at `end` and the clips and
    /// markers inside the stretch are copied into it.
    DuplicateTime {
        start: Beats,
        end: Beats,
    },
    /// Range (razor) edits: `start..end` on the tracks listed only. A range holds the parts of
    /// the tracks' clips inside it (clips are cut at its edges) and their automation (volume,
    /// pan and the params of their devices); markers, tempo and other tracks stay as they are.
    /// Clears the range: what it holds goes, nothing moves; automation keeps its values at the
    /// edges.
    ClearRange {
        start: Beats,
        end: Beats,
        tracks: Vec<Id>,
    },
    /// Ripple delete: clears the range, then what follows on those tracks moves earlier to
    /// close the gap.
    RemoveRange {
        start: Beats,
        end: Beats,
        tracks: Vec<Id>,
    },
    /// Copies the range so it starts at `to`, replacing what was there for as long: onto the
    /// same tracks, or one for one onto `to_tracks` (each of its source's kind). Device
    /// automation follows to the device in the same place when it is the same kind of device.
    /// Copy-and-clear is a cut and paste; a copy right after the range duplicates it.
    CopyRange {
        start: Beats,
        end: Beats,
        tracks: Vec<Id>,
        to: Beats,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        to_tracks: Vec<Id>,
    },
    /// Moves `start..end` (a section: "swap the verse and the chorus") so it begins where `to`
    /// is in the song as it stands; `to` lies outside the stretch. The gap it leaves closes, the
    /// song opens up where it lands, and its clips and markers go with it. Tempo changes stay
    /// where they are in the song.
    MoveTime {
        start: Beats,
        end: Beats,
        to: Beats,
    },

    // Notes
    AddNotes {
        clip: Id,
        notes: Vec<NoteSpec>,
    },
    UpdateNote {
        clip: Id,
        note: Id,
        pitch: Option<u8>,
        start: Option<Beats>,
        length: Option<Beats>,
        velocity: Option<f32>,
    },
    RemoveNotes {
        clip: Id,
        notes: Vec<Id>,
    },
    /// Mutes or unmutes notes of a MIDI clip: muted notes stay in the clip but do not play.
    SetNotesMuted {
        clip: Id,
        notes: Vec<Id>,
        muted: bool,
    },
    /// Replaces every note of a clip.
    SetNotes {
        clip: Id,
        notes: Vec<NoteSpec>,
    },
    /// Transforms notes of a MIDI clip: the ones listed, or every note if `notes` is empty.
    TransformNotes {
        clip: Id,
        #[serde(default)]
        notes: Vec<Id>,
        transform: NoteTransform,
    },

    /// Sets a MIDI clip's curve for one controller (pitch bend, aftertouch, a CC), replacing the
    /// lane it had; no points removes the lane. Points are in beats from the clip's start.
    SetControllerLane {
        clip: Id,
        controller: Controller,
        #[serde(default)]
        points: Vec<ControlPoint>,
    },

    // Audio clips
    /// Changes how an audio clip plays its sample; fields left out stay as they are.
    SetAudioClip {
        clip: Id,
        offset_seconds: Option<f64>,
        gain_db: Option<f32>,
        fade_in_beats: Option<Beats>,
        fade_out_beats: Option<Beats>,
    },
    /// Fade curves, reverse, normalize and DC removal of an audio clip; fields left out stay.
    /// Reversing keeps the same audio under the clip, played backwards.
    SetAudioClipProps {
        clip: Id,
        #[serde(flatten)]
        change: crate::audio_clip::AudioClipPropsChange,
    },
    /// Replaces an audio clip's gain envelope (empty clears it). Points are in content seconds:
    /// the clip's `offset_seconds` plus the time into the clip.
    SetClipGainEnvelope {
        clip: Id,
        points: Vec<crate::audio_clip::GainPoint>,
    },
    /// Points every audio clip that plays `from` at `to` instead (a moved or collected file,
    /// or a missing one found again), as one undo step.
    RelinkAudio {
        from: String,
        to: String,
    },
    /// Warping of an audio clip (see [`crate::warp`]): whether it follows the project's tempo,
    /// the tempo its sample was played at, and how it is stretched. Fields left out stay as they
    /// are. Turning warp on without an original tempo takes the project's tempo at the clip, so
    /// nothing moves until the tempo changes.
    SetAudioWarp {
        clip: Id,
        enabled: Option<bool>,
        original_bpm: Option<f64>,
        mode: Option<WarpMode>,
    },
    /// An audio clip's pitch, independent of its speed: semitones (-48..48), cents (-100..100),
    /// and whether formants are kept. Fields left out stay as they are.
    SetAudioPitch {
        clip: Id,
        transpose: Option<f32>,
        cents: Option<f32>,
        preserve_formants: Option<bool>,
    },
    /// Pins the moment `sample_seconds` into an audio clip's sample to `beat` (beats from the
    /// clip's start; by default the beat it plays on now). `snap` rounds it so it lands on that
    /// grid of the arrangement. It is kept between its neighbours. Creates the marker's id.
    AddWarpMarker {
        clip: Id,
        sample_seconds: f64,
        beat: Option<Beats>,
        snap: Option<Beats>,
    },
    /// Moves a warp marker to `beat` (stretching the audio around it), and its sample point to
    /// `sample_seconds` if given; `snap` as for [`Command::AddWarpMarker`].
    MoveWarpMarker {
        clip: Id,
        marker: Id,
        beat: Beats,
        sample_seconds: Option<f64>,
        snap: Option<Beats>,
    },
    RemoveWarpMarker {
        clip: Id,
        marker: Id,
    },
    // Live input and recording (see `live.rs`)
    /// A MIDI recording on `track`, as one undo step. It lands in the MIDI clip under `start`
    /// (extended to fit) or in a new clip spanning `start..start + length`. Notes start relative
    /// to `start`. Each entry of `takes` is one pass of a loop recording: the last becomes the
    /// clip's content, and with more than one they are all kept as the clip's takes.
    /// `Replace` first clears the clip's notes that start inside the recorded span.
    RecordMidi {
        track: Id,
        start: Beats,
        length: Beats,
        #[serde(default)]
        mode: RecordMode,
        takes: Vec<Vec<NoteSpec>>,
    },
    /// An audio recording: `source` (a WAV the recorder wrote) becomes a clip on an audio track.
    /// A loop recording writes one file and passes one take per pass with its offset into it.
    /// `Replace` first removes the track's audio clips that lie inside the span.
    RecordAudio {
        track: Id,
        start: Beats,
        length: Beats,
        source: String,
        #[serde(default)]
        mode: RecordMode,
        #[serde(default)]
        takes: Vec<AudioTake>,
    },
    /// Makes one of a clip's takes the one that plays (the current content goes back into the
    /// active take first, so edits are kept).
    SelectTake {
        clip: Id,
        take: Id,
    },
    RemoveTake {
        clip: Id,
        take: Id,
    },
    /// Comps a clip's takes: each segment (beats from the clip's start) plays the take it names.
    /// A MIDI clip gets (or rewrites) a "Comp" take and plays it; an audio clip is cut into one
    /// clip per segment, each keeping all the takes. See `comp.rs`.
    CompTakes {
        clip: Id,
        segments: Vec<CompSegment>,
    },
    /// Renames one of a clip's takes.
    RenameTake {
        clip: Id,
        take: Id,
        name: String,
    },
    /// Commits what plays: the clip keeps its content and drops all its takes.
    FlattenTakes {
        clip: Id,
    },
    /// Maps a controller CC to a target (MIDI learn). A mapping for the same CC and channel is
    /// replaced. `min`/`max`: the part of the target's range swept, 0..1 (default 0 and 1).
    AddMidiMapping {
        #[serde(default)]
        channel: Option<u8>,
        cc: u8,
        target: MappingTarget,
        #[serde(default)]
        min: Option<f32>,
        #[serde(default)]
        max: Option<f32>,
    },
    RemoveMidiMapping {
        mapping: Id,
    },
    SetMetronome {
        metronome: Metronome,
    },

    // Automation (one lane per target; values in the target's own units)
    /// Adds a lane for a target that has none, optionally with its points.
    AddAutomationLane {
        target: AutomationTarget,
        #[serde(default)]
        points: Vec<AutomationPoint>,
    },
    RemoveAutomationLane {
        lane: Id,
    },
    /// Replaces every point of a lane (sorted by beat here).
    SetAutomationPoints {
        lane: Id,
        points: Vec<AutomationPoint>,
    },
    /// Adds one point; a point already at that beat stays, before it (a step).
    AddAutomationPoint {
        lane: Id,
        point: AutomationPoint,
    },
    /// Removes the points with `from <= beat <= to`.
    RemoveAutomationPoints {
        lane: Id,
        from: Beats,
        to: Beats,
    },
    SetAutomationEnabled {
        lane: Id,
        enabled: bool,
    },
    /// One recorded pass (touch, latch or write) over `from <= beat <= to`: the target's lane
    /// (made if it has none) gets `points` in place of the points it had there. Where the lane
    /// had points, it stays continuous at both edges: hold points carry the old value at `from`
    /// and `to` unless the pass already starts / ends there on it. `points` must lie within
    /// `from..=to`. With `thin`, the written points are first thinned with that tolerance (see
    /// [`Command::ThinAutomation`]).
    WriteAutomation {
        target: AutomationTarget,
        from: Beats,
        to: Beats,
        points: Vec<AutomationPoint>,
        #[serde(default)]
        thin: Option<f32>,
    },
    /// Simplifies a lane's points with `from <= beat <= to` (unbounded where `None`), keeping
    /// every point more than `tolerance` off the line through the points kept. `tolerance` is a
    /// fraction of the target's range (volumes over -60..24 dB, pan -1..1, device params the
    /// span of the lane's own values: see [`crate::automation`]). The first and last point of
    /// the span, both points of a step and the ends of shaped segments always stay.
    ThinAutomation {
        lane: Id,
        #[serde(default)]
        from: Option<Beats>,
        #[serde(default)]
        to: Option<Beats>,
        tolerance: f32,
    },
    /// Sets a channel's automation mode: a track's, or with `track: None` the master's.
    SetAutomationMode {
        #[serde(default)]
        track: Option<Id>,
        mode: AutomationMode,
    },

    // Clip envelopes (automation that belongs to a clip; beats relative to the clip's start)
    /// Adds or replaces the clip's envelope for `target` (its own track's volume or pan, or a
    /// param of one of that track's devices); no points removes it. `Absolute` replaces the
    /// lane or manual value while the clip plays, `Modulate` adds to it.
    SetClipEnvelope {
        clip: Id,
        target: AutomationTarget,
        points: Vec<AutomationPoint>,
        #[serde(default)]
        mode: ClipEnvelopeMode,
    },
    RemoveClipEnvelope {
        clip: Id,
        target: AutomationTarget,
    },
}

/// What [`Command::TransformNotes`] does to the notes it is given.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum NoteTransform {
    /// Moves pitches by `semitones`; notes pushed outside 0..127 are an error.
    Transpose { semitones: i32 },
    /// Pulls starts toward the nearest multiple of `grid` beats by `strength` (0..1, 1 = fully);
    /// with `ends`, note ends too (a note never shrinks below a tenth of the grid).
    Quantize {
        grid: Beats,
        #[serde(default = "full")]
        strength: f64,
        #[serde(default)]
        ends: bool,
    },
    /// Each note runs to the start of the next later note (the last keeps its length).
    Legato,
    /// velocity * factor + offset, kept within 0.01..1.
    ScaleVelocity {
        factor: f32,
        #[serde(default)]
        offset: f32,
    },
    /// Mirrors the notes in time within the span they cover (first start to last end).
    Reverse,
    /// Scales starts (from the first note's start) and lengths by `factor`.
    Stretch { factor: f64 },
}

fn full() -> f64 {
    1.0
}

/// A note without an id, as given in commands; ids are allocated when it is added.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoteSpec {
    pub pitch: u8,
    pub start: Beats,
    pub length: Beats,
    #[serde(default = "default_velocity")]
    pub velocity: f32,
}

fn default_velocity() -> f32 {
    0.8
}

/// What a command did, beyond changing the project: the ids it created, and for a removed track,
/// clip or device its name (the project no longer has it, and the log should still say it).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub created: Vec<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
pub enum CommandError {
    #[error("no track {0}")]
    NoTrack(Id),
    #[error("no clip {0}")]
    NoClip(Id),
    #[error("no note {0}")]
    NoNote(Id),
    #[error("no device {0}")]
    NoDevice(Id),
    #[error("no marker {0}")]
    NoMarker(Id),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("no automation lane {0}")]
    NoAutomationLane(Id),
}

const TRACK_COLORS: &[&str] = &[
    "#e0a030", "#d0563b", "#4ea1d3", "#7bc47f", "#b07cd8", "#e57aa3", "#56c2b5", "#c9c36a",
];

/// The colour for something new in a row of coloured things: never that of a neighbour at `at`, and
/// the one used least, so that after a removal two in a row do not look the same.
fn next_color<'a>(row: impl ExactSizeIterator<Item = &'a str>, at: usize) -> String {
    let row: Vec<&str> = row.collect();
    let n = TRACK_COLORS.len();
    let beside = |c: &str| {
        let near = [at.checked_sub(1), Some(at)];
        near.into_iter().flatten().any(|i| row.get(i) == Some(&c))
    };
    // From where a list nothing was ever removed from would go on, so that one keeps its order.
    (0..n)
        .map(|i| TRACK_COLORS[(row.len() + i) % n])
        .min_by_key(|c| (beside(c), row.iter().filter(|r| r == &c).count()))
        .unwrap_or(TRACK_COLORS[0])
        .into()
}

/// Applies a command to the project. On error the project is left unchanged.
pub fn apply(p: &mut Project, cmd: &Command) -> Result<Outcome, CommandError> {
    check_json(cmd)?;
    let out = apply_edit(p, cmd)?;
    crate::links::follow(p, cmd, &out);
    crate::envelopes::prune(p);
    Ok(out)
}

fn apply_edit(p: &mut Project, cmd: &Command) -> Result<Outcome, CommandError> {
    use Command::*;
    let mut out = Outcome::default();
    // A routing change may not close a loop (one already in an opened project is let be).
    let reroutes = matches!(
        cmd,
        SetTrackGroup { .. }
            | GroupTracks { .. }
            | SetSend { .. }
            | SetSidechain { .. }
            | MoveEffectToTrack { .. }
    );
    let looped_before = reroutes && crate::routing::feedback(p).is_some();
    match cmd {
        SetProjectName { name } => p.name = name.clone(),
        LinkSoundbank { link } => {
            check_soundbank_link(link)?;
            match p.soundbanks.iter_mut().find(|l| l.id == link.id) {
                Some(l) => *l = link.clone(),
                None => p.soundbanks.push(link.clone()),
            }
        }
        UnlinkSoundbank { id } => {
            let n = p.soundbanks.len();
            p.soundbanks.retain(|l| &l.id != id);
            if p.soundbanks.len() == n {
                return Err(CommandError::Invalid(format!(
                    "the project links no soundbank `{id}`"
                )));
            }
        }
        SetProjectInfo {
            artist,
            genre,
            key,
            notes,
            tags,
        } => {
            let field = |v: &str, what: &str| -> Result<String, CommandError> {
                let v = v.trim();
                if v.chars().count() > ProjectInfo::MAX_FIELD {
                    return Err(CommandError::Invalid(format!(
                        "{what} is longer than {} characters",
                        ProjectInfo::MAX_FIELD
                    )));
                }
                Ok(v.to_string())
            };
            let mut info = p.info.clone();
            if let Some(v) = artist {
                info.artist = field(v, "artist")?;
            }
            if let Some(v) = genre {
                info.genre = field(v, "genre")?;
            }
            if let Some(v) = key {
                info.key = field(v, "key")?;
            }
            if let Some(v) = notes {
                if v.len() > ProjectInfo::MAX_NOTES {
                    return Err(CommandError::Invalid(format!(
                        "notes are longer than {} KB",
                        ProjectInfo::MAX_NOTES / 1024
                    )));
                }
                info.notes = v.trim_end().to_string();
            }
            if let Some(list) = tags {
                let mut kept: Vec<String> = Vec::new();
                for t in list {
                    let t = field(t, "a tag")?;
                    if !t.is_empty() && !kept.iter().any(|k| k.eq_ignore_ascii_case(&t)) {
                        kept.push(t);
                    }
                }
                if kept.len() > ProjectInfo::MAX_TAGS {
                    return Err(CommandError::Invalid(format!(
                        "more than {} tags",
                        ProjectInfo::MAX_TAGS
                    )));
                }
                info.tags = kept;
            }
            p.info = info;
        }
        SetTempo { bpm } => {
            if !(20.0..=999.0).contains(bpm) {
                return Err(CommandError::Invalid(format!(
                    "tempo {bpm} outside 20..999"
                )));
            }
            p.tempo_bpm = *bpm;
        }
        AddTempoChange { beat, bpm } => {
            if !(20.0..=999.0).contains(bpm) {
                return Err(CommandError::Invalid(format!(
                    "tempo {bpm} outside 20..999"
                )));
            }
            if !(beat.is_finite() && *beat > 0.0) {
                return Err(CommandError::Invalid(format!(
                    "tempo change at beat {beat}: must be after 0 (use set_tempo for the start)"
                )));
            }
            p.tempo_changes.retain(|c| c.beat != *beat);
            let i = p.tempo_changes.partition_point(|c| c.beat < *beat);
            p.tempo_changes.insert(
                i,
                TempoChange {
                    beat: *beat,
                    bpm: *bpm,
                },
            );
        }
        RemoveTempoChange { beat } => {
            // A NaN beat would match no change in `retain` below and so remove all of them.
            check_beat(*beat)?;
            let before = p.tempo_changes.len();
            p.tempo_changes.retain(|c| (c.beat - beat).abs() > 1e-9);
            if p.tempo_changes.len() == before {
                return Err(CommandError::Invalid(format!(
                    "no tempo change at beat {beat}"
                )));
            }
        }
        SetTimeSignature {
            numerator,
            denominator,
        } => {
            if *numerator == 0 || !denominator.is_power_of_two() {
                return Err(CommandError::Invalid("bad time signature".into()));
            }
            p.time_signature = (*numerator, *denominator);
        }
        AddMeterChange {
            beat,
            numerator,
            denominator,
        } => {
            if *numerator == 0 || !denominator.is_power_of_two() {
                return Err(CommandError::Invalid("bad time signature".into()));
            }
            if !(beat.is_finite() && *beat > 0.0) {
                return Err(CommandError::Invalid(format!(
                    "meter change at beat {beat}: must be after 0 (use set_time_signature for the start)"
                )));
            }
            p.meter_changes.retain(|c| (c.beat - beat).abs() > 1e-9);
            let i = p.meter_changes.partition_point(|c| c.beat < *beat);
            p.meter_changes.insert(
                i,
                MeterChange {
                    beat: *beat,
                    numerator: *numerator,
                    denominator: *denominator,
                },
            );
        }
        RemoveMeterChange { beat } => {
            let before = p.meter_changes.len();
            p.meter_changes.retain(|c| (c.beat - beat).abs() > 1e-9);
            if p.meter_changes.len() == before {
                return Err(CommandError::Invalid(format!(
                    "no meter change at beat {beat}"
                )));
            }
        }
        SetLoopRegion { region } => {
            if let Some((a, b)) = region {
                if !(a.is_finite() && b.is_finite() && *a >= 0.0 && b > a) {
                    return Err(CommandError::Invalid("loop end must be after start".into()));
                }
            }
            p.loop_region = *region;
        }

        AddMarker { beat, name, color } => {
            check_beat(*beat)?;
            let id = p.alloc_id();
            let name = name
                .clone()
                .unwrap_or_else(|| format!("Marker {}", p.markers.len() + 1));
            p.markers.push(Marker {
                id,
                beat: *beat,
                name,
                color: color.clone().unwrap_or_default(),
            });
            sort_markers(p);
            out.created.push(id);
        }
        MoveMarker { marker, beat } => {
            check_beat(*beat)?;
            marker_mut(p, *marker)?.beat = *beat;
            sort_markers(p);
        }
        RenameMarker { marker, name } => marker_mut(p, *marker)?.name = name.clone(),
        SetMarkerColor { marker, color } => marker_mut(p, *marker)?.color = color.clone(),
        RemoveMarker { marker } => {
            let before = p.markers.len();
            p.markers.retain(|m| m.id != *marker);
            if p.markers.len() == before {
                return Err(CommandError::NoMarker(*marker));
            }
        }

        AddTrack {
            name,
            kind,
            color,
            index,
        } => {
            let id = p.alloc_id();
            let at = index.unwrap_or(p.tracks.len()).min(p.tracks.len());
            let color = color
                .clone()
                .unwrap_or_else(|| next_color(p.tracks.iter().map(|t| t.color.as_str()), at));
            let track = Track {
                id,
                name: name.clone(),
                kind: *kind,
                color,
                instrument: None,
                bus: Bus::default(),
                mute: false,
                solo: false,
                armed: false,
                sends: Vec::new(),
                group: None,
                frozen: None,
                solo_safe: false,
                link: None,
                vca: None,
                icon: None,
                automation_mode: AutomationMode::Read,
            };
            p.tracks.insert(at, track);
            out.created.push(id);
        }
        RemoveTrack { track } => {
            let i = track_index(p, *track)?;
            let removed = p.tracks.remove(i);
            p.clips.retain(|c| c.track != *track);
            // Effects keyed from the removed track go back to their own input.
            let chains = p.tracks.iter_mut().map(|t| &mut t.bus.effects);
            for d in chains.chain([&mut p.master.effects]).flatten() {
                if d.sidechain == Some(*track) {
                    d.sidechain = None;
                }
            }
            for t in &mut p.tracks {
                t.sends.retain(|s| s.target != *track);
                // The tracks of a removed group move up into its own group.
                if t.group == Some(*track) {
                    t.group = removed.group;
                }
            }
            prune_automation(p);
            out.removed = Some(removed.name);
        }
        DuplicateTrack { track, name } => {
            let i = track_index(p, *track)?;
            let copy = duplicate_one(p, *track, name.clone(), &mut out)?;
            // A group copies with every track inside it (nested groups too), each into the copy
            // of its own group, all after the group's last track.
            let mut copies = vec![copy];
            let mut groups: Vec<(Id, Id)> = vec![(*track, copies[0].id)];
            let mut last = i;
            if p.tracks[i].kind == TrackKind::Group {
                let inside: Vec<(usize, Id)> = p
                    .tracks
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| within_group(p, t.id, *track))
                    .map(|(j, t)| (j, t.id))
                    .collect();
                for (j, member) in inside {
                    let parent = p.tracks[j].group;
                    let mut c = duplicate_one(p, member, None, &mut out)?;
                    c.group = groups
                        .iter()
                        .find(|(old, _)| Some(*old) == parent)
                        .map(|(_, new)| *new);
                    groups.push((member, c.id));
                    copies.push(c);
                    last = last.max(j);
                }
            }
            for (k, c) in copies.into_iter().enumerate() {
                p.tracks.insert(last + 1 + k, c);
            }
        }
        RenameTrack { track, name } => track_mut(p, *track)?.name = name.clone(),
        SetTrackColor { track, color } => track_mut(p, *track)?.color = color.clone(),
        MoveTrack { track, index } => {
            let i = track_index(p, *track)?;
            let t = p.tracks.remove(i);
            let at = (*index).min(p.tracks.len());
            p.tracks.insert(at, t);
        }
        SetTrackGroup { track, group } => {
            track_index(p, *track)?;
            if let Some(g) = group {
                check_group(p, *track, *g)?;
            }
            track_mut(p, *track)?.group = *group;
        }
        GroupTracks { tracks, name } => {
            if tracks.is_empty() {
                return Err(CommandError::Invalid("no tracks to group".into()));
            }
            for t in tracks {
                track_index(p, *t)?;
            }
            // The listed tracks not inside another listed one go into the group (a listed group
            // takes its own tracks along). The group sits where the first of them sat, in that
            // track's own group.
            let tops: Vec<Id> = tracks
                .iter()
                .copied()
                .filter(|t| p.track(*t).is_some_and(|x| x.kind != TrackKind::Return))
                .filter(|t| !p.ancestors(*t).iter().any(|a| tracks.contains(a)))
                .collect();
            if tops.is_empty() {
                return Err(CommandError::Invalid(
                    "return tracks cannot be grouped".into(),
                ));
            }
            let at = tops
                .iter()
                .filter_map(|t| p.tracks.iter().position(|x| x.id == *t))
                .min()
                .unwrap_or(0);
            let outer = p.tracks[at].group;
            let id = p.alloc_id();
            let n = p
                .tracks
                .iter()
                .filter(|t| t.kind == TrackKind::Group)
                .count()
                + 1;
            let group = Track {
                id,
                name: name.clone().unwrap_or_else(|| format!("Group {n}")),
                kind: TrackKind::Group,
                color: next_color(p.tracks.iter().map(|t| t.color.as_str()), at),
                instrument: None,
                bus: Bus::default(),
                mute: false,
                solo: false,
                armed: false,
                group: outer,
                frozen: None,
                automation_mode: AutomationMode::Read,
                sends: Vec::new(),
                solo_safe: false,
                link: None,
                vca: None,
                icon: None,
            };
            for t in &tops {
                track_mut(p, *t)?.group = Some(id);
            }
            // Members follow the group, in their order, so the arrangement reads as a folder.
            let mut members: Vec<Track> = Vec::new();
            let mut rest: Vec<Track> = Vec::new();
            for (i, t) in std::mem::take(&mut p.tracks).into_iter().enumerate() {
                if i >= at && tops.contains(&t.id) {
                    members.push(t);
                } else {
                    rest.push(t);
                }
            }
            let at = at.min(rest.len());
            rest.splice(at..at, std::iter::once(group).chain(members));
            p.tracks = rest;
            out.created.push(id);
        }
        SetTrackVolume { track, volume_db } => {
            check_finite(*volume_db)?;
            track_mut(p, *track)?.bus.volume_db = volume_db.clamp(-144.0, 24.0)
        }
        SetTrackPan { track, pan } => {
            check_finite(*pan)?;
            track_mut(p, *track)?.bus.pan = pan.clamp(-1.0, 1.0)
        }
        SetTrackDelay { track, delay_ms } => {
            check_finite(*delay_ms)?;
            track_mut(p, *track)?.bus.delay_ms =
                delay_ms.clamp(-MAX_TRACK_DELAY_MS, MAX_TRACK_DELAY_MS);
        }
        SetTrackMute { track, mute } => track_mut(p, *track)?.mute = *mute,
        SetTrackSolo { track, solo } => track_mut(p, *track)?.solo = *solo,
        SetTrackArmed { track, armed } => track_mut(p, *track)?.armed = *armed,
        SetTrackSoloSafe { track, safe } => track_mut(p, *track)?.solo_safe = *safe,
        SetTrackIcon { track, icon } => {
            let icon = icon.as_deref().map(str::trim).filter(|s| !s.is_empty());
            if icon.is_some_and(|s| s.chars().count() > 32) {
                return Err(CommandError::Invalid(
                    "an icon name is at most 32 characters".into(),
                ));
            }
            track_mut(p, *track)?.icon = icon.map(str::to_string);
        }
        AddVca { name, tracks } => {
            for t in tracks {
                track_index(p, *t)?;
            }
            let id = p.alloc_id();
            let n = p.vcas.len() + 1;
            p.vcas.push(Vca {
                id,
                name: name.clone().unwrap_or_else(|| format!("VCA {n}")),
                color: next_color(p.vcas.iter().map(|v| v.color.as_str()), n - 1),
                volume_db: 0.0,
                mute: false,
            });
            for t in tracks {
                track_mut(p, *t)?.vca = Some(id);
            }
            out.created.push(id);
        }
        RemoveVca { vca } => {
            let i = vca_index(p, *vca)?;
            p.vcas.remove(i);
            for t in &mut p.tracks {
                if t.vca == Some(*vca) {
                    t.vca = None;
                }
            }
        }
        RenameVca { vca, name } => {
            let i = vca_index(p, *vca)?;
            p.vcas[i].name = name.clone();
        }
        SetVcaVolume { vca, volume_db } => {
            check_finite(*volume_db)?;
            let i = vca_index(p, *vca)?;
            p.vcas[i].volume_db = volume_db.clamp(-144.0, 24.0);
        }
        SetVcaMute { vca, mute } => {
            let i = vca_index(p, *vca)?;
            p.vcas[i].mute = *mute;
        }
        SaveMixerScene { name, scene } => {
            let snap = |p: &Project, id: Id, name: String| MixerScene {
                id,
                name,
                master_db: p.master.volume_db,
                strips: p
                    .tracks
                    .iter()
                    .map(|t| SceneStrip {
                        track: t.id,
                        volume_db: t.bus.volume_db,
                        pan: t.bus.pan,
                        mute: t.mute,
                        solo: t.solo,
                        trim_db: t.bus.trim_db,
                        phase_invert: t.bus.phase_invert,
                        width: t.bus.width,
                        sends: t.sends.clone(),
                    })
                    .collect(),
                vcas: p
                    .vcas
                    .iter()
                    .map(|v| SceneVca {
                        vca: v.id,
                        volume_db: v.volume_db,
                        mute: v.mute,
                    })
                    .collect(),
            };
            match scene {
                Some(id) => {
                    let i = scene_index(p, *id)?;
                    let name = name.clone().unwrap_or_else(|| p.scenes[i].name.clone());
                    p.scenes[i] = snap(p, *id, name);
                }
                None => {
                    let id = p.alloc_id();
                    let name = name
                        .clone()
                        .unwrap_or_else(|| format!("Scene {}", p.scenes.len() + 1));
                    let s = snap(p, id, name);
                    p.scenes.push(s);
                    out.created.push(id);
                }
            }
        }
        RecallMixerScene { scene } => {
            let s = p.scenes[scene_index(p, *scene)?].clone();
            p.master.volume_db = s.master_db;
            let returns: Vec<Id> = p
                .tracks
                .iter()
                .filter(|t| t.kind == TrackKind::Return)
                .map(|t| t.id)
                .collect();
            for st in &s.strips {
                let Some(t) = p.track_mut(st.track) else {
                    continue;
                };
                t.bus.volume_db = st.volume_db;
                t.bus.pan = st.pan;
                t.mute = st.mute;
                t.solo = st.solo;
                t.bus.trim_db = st.trim_db;
                t.bus.phase_invert = st.phase_invert;
                t.bus.width = st.width;
                if t.kind != TrackKind::Return {
                    t.sends = st
                        .sends
                        .iter()
                        .filter(|x| returns.contains(&x.target))
                        .cloned()
                        .collect();
                }
            }
            for sv in &s.vcas {
                if let Some(v) = p.vcas.iter_mut().find(|v| v.id == sv.vca) {
                    v.volume_db = sv.volume_db;
                    v.mute = sv.mute;
                }
            }
        }
        RenameMixerScene { scene, name } => {
            let i = scene_index(p, *scene)?;
            p.scenes[i].name = name.clone();
        }
        RemoveMixerScene { scene } => {
            let i = scene_index(p, *scene)?;
            p.scenes.remove(i);
        }
        SetTrackVca { track, vca } => {
            if let Some(v) = vca {
                vca_index(p, *v)?;
            }
            track_mut(p, *track)?.vca = *vca;
        }
        SetTrackLink { track, link } => {
            if link.is_some_and(|l| l > 25) {
                return Err(CommandError::Invalid("link groups are 0-25 (A-Z)".into()));
            }
            track_mut(p, *track)?.link = *link
        }
        FreezeTrack { track, source } => {
            if source.trim().is_empty() {
                return Err(CommandError::Invalid("freeze needs an audio file".into()));
            }
            track_mut(p, *track)?.frozen = Some(source.clone());
        }
        UnfreezeTrack { track } => track_mut(p, *track)?.frozen = None,
        BounceToTrack {
            tracks,
            start,
            length,
            source,
            name,
            mute_sources,
        } => {
            if tracks.is_empty() {
                return Err(CommandError::Invalid("no tracks to bounce".into()));
            }
            for t in tracks {
                track_index(p, *t)?;
            }
            if source.trim().is_empty() {
                return Err(CommandError::Invalid("a bounce needs an audio file".into()));
            }
            check_span(*start, *length)?;
            // After the last source and everything in the outermost group around it, so the new
            // track never lands inside a folder (the bounce already went through its bus).
            let roots: Vec<Id> = tracks
                .iter()
                .map(|t| p.ancestors(*t).last().copied().unwrap_or(*t))
                .collect();
            let at = p
                .tracks
                .iter()
                .rposition(|t| {
                    roots.contains(&t.id) || p.ancestors(t.id).iter().any(|a| roots.contains(a))
                })
                .map_or(p.tracks.len(), |i| i + 1);
            let name = match name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                Some(n) => n.to_string(),
                None if tracks.len() == 1 => {
                    format!("{} bounce", p.track(tracks[0]).map_or("", |t| &t.name))
                }
                None => "Bounce".to_string(),
            };
            let id = p.alloc_id();
            let color = p
                .track(tracks[0])
                .map(|t| t.color.clone())
                .unwrap_or_else(|| next_color(p.tracks.iter().map(|t| t.color.as_str()), at));
            p.tracks.insert(
                at,
                Track {
                    id,
                    name: name.clone(),
                    kind: TrackKind::Audio,
                    color,
                    instrument: None,
                    bus: Bus::default(),
                    mute: false,
                    solo: false,
                    armed: false,
                    sends: Vec::new(),
                    group: None,
                    frozen: None,
                    solo_safe: false,
                    link: None,
                    vca: None,
                    icon: None,
                    automation_mode: AutomationMode::Read,
                },
            );
            let clip = p.alloc_id();
            p.clips.push(Clip {
                id: clip,
                track: id,
                name,
                start: *start,
                length: *length,
                content: ClipContent::Audio {
                    source: source.clone(),
                    offset_seconds: 0.0,
                    gain_db: 0.0,
                    fade_in_beats: 0.0,
                    fade_out_beats: 0.0,
                    props: Default::default(),
                    warp: Default::default(),
                },
                takes: Vec::new(),
                active_take: None,
                link: None,
                controllers: Vec::new(),
                envelopes: Vec::new(),
            });
            if *mute_sources {
                for t in tracks {
                    track_mut(p, *t)?.mute = true;
                }
            }
            out.created.extend([id, clip]);
        }
        SetMasterVolume { volume_db } => {
            check_finite(*volume_db)?;
            p.master.volume_db = volume_db.clamp(-144.0, 24.0)
        }
        SetTrackTrim { track, trim_db } => {
            check_finite(*trim_db)?;
            track_mut(p, *track)?.bus.trim_db = trim_db.clamp(-24.0, 24.0)
        }
        SetTrackPhase { track, invert } => track_mut(p, *track)?.bus.phase_invert = *invert,
        SetTrackWidth { track, width } => {
            check_finite(*width)?;
            track_mut(p, *track)?.bus.width = width.clamp(0.0, 2.0)
        }
        SetChannelMono { track, mono } => match track {
            Some(t) => track_mut(p, *t)?.bus.mono = *mono,
            None => p.master.mono = *mono,
        },
        SetPanLaw { law } => p.pan_law = *law,
        SetSend {
            track,
            target,
            level_db,
            pre_fader,
        } => {
            check_finite(*level_db)?;
            if !matches!(
                track_mut(p, *target)?.kind,
                TrackKind::Return | TrackKind::Group
            ) {
                return Err(CommandError::Invalid(
                    "sends go to return or group tracks".into(),
                ));
            }
            if target == track {
                return Err(CommandError::Invalid(
                    "a track cannot send to itself".into(),
                ));
            }
            let t = track_mut(p, *track)?;
            // Returns do not send; other loops are caught by the routing check above.
            if t.kind == TrackKind::Return {
                return Err(CommandError::Invalid("return tracks do not send".into()));
            }
            let send = Send {
                target: *target,
                level_db: level_db.clamp(-144.0, 24.0),
                pre_fader: *pre_fader,
            };
            match t.sends.iter_mut().find(|s| s.target == *target) {
                Some(s) => *s = send,
                None => t.sends.push(send),
            }
        }
        RemoveSend { track, target } => {
            let t = track_mut(p, *track)?;
            let before = t.sends.len();
            t.sends.retain(|s| s.target != *target);
            if t.sends.len() == before {
                return Err(CommandError::Invalid(format!(
                    "track {track} has no send to {target}"
                )));
            }
            prune_automation(p);
        }

        SetInstrument { track, kind, name } => {
            let t = track_mut(p, *track)?;
            if t.kind != TrackKind::Instrument {
                return Err(CommandError::Invalid(
                    "only instrument tracks have an instrument".into(),
                ));
            }
            let id = p.alloc_id();
            let device = new_device(id, kind, name);
            track_mut(p, *track)?.instrument = Some(device);
            prune_automation(p);
            out.created.push(id);
        }
        AddEffect {
            track,
            kind,
            name,
            index,
        } => {
            if let Some(t) = track {
                track_index(p, *t)?;
            }
            let id = p.alloc_id();
            let device = new_device(id, kind, name);
            let chain = match track {
                Some(t) => &mut track_mut(p, *t)?.bus.effects,
                None => &mut p.master.effects,
            };
            let at = index.unwrap_or(chain.len()).min(chain.len());
            chain.insert(at, device);
            out.created.push(id);
        }
        RemoveDevice { device } => {
            let mut removed = None;
            for t in &mut p.tracks {
                if let Some(d) = t.instrument.take_if(|d| d.id == *device) {
                    removed = Some(d.name);
                }
            }
            let chains = p.tracks.iter_mut().map(|t| &mut t.bus.effects);
            for chain in chains.chain([&mut p.master.effects]) {
                if let Some(at) = chain.iter().position(|d| d.id == *device) {
                    removed = Some(chain.remove(at).name);
                }
            }
            if removed.is_none() {
                return Err(CommandError::NoDevice(*device));
            }
            out.removed = removed;
            prune_automation(p);
        }
        MoveEffect { device, index } => {
            let chain = p
                .tracks
                .iter_mut()
                .map(|t| &mut t.bus.effects)
                .chain(std::iter::once(&mut p.master.effects))
                .find(|c| c.iter().any(|d| d.id == *device))
                .ok_or(CommandError::NoDevice(*device))?;
            let i = chain.iter().position(|d| d.id == *device).unwrap();
            let d = chain.remove(i);
            let at = (*index).min(chain.len());
            chain.insert(at, d);
        }
        SetParam {
            device,
            param,
            value,
        } => {
            check_finite(*value)?;
            device_mut(p, *device)?.params.insert(param.clone(), *value);
        }
        SetParams { device, params } => {
            for v in params.values() {
                check_finite(*v)?;
            }
            let d = device_mut(p, *device)?;
            for (k, v) in params {
                d.params.insert(k.clone(), *v);
            }
        }
        SetBypass { device, bypass } => device_mut(p, *device)?.bypass = *bypass,
        SetDeviceData { device, key, value } => {
            let d = device_mut(p, *device)?;
            if value.is_empty() {
                d.data.remove(key);
            } else {
                d.data.insert(key.clone(), value.clone());
            }
        }

        SetSidechain { device, source } => {
            // Which chain the effect sits in: `Some(track)`, or `None` for the master.
            let owner = p
                .tracks
                .iter()
                .find(|t| t.bus.effects.iter().any(|d| d.id == *device))
                .map(|t| Some(t.id))
                .or_else(|| {
                    p.master
                        .effects
                        .iter()
                        .any(|d| d.id == *device)
                        .then_some(None)
                });
            let Some(owner) = owner else {
                return Err(match p.device(*device) {
                    Some(_) => CommandError::Invalid("only effects take a sidechain".into()),
                    None => CommandError::NoDevice(*device),
                });
            };
            if let Some(src) = source {
                track_index(p, *src)?;
                if owner == Some(*src) {
                    return Err(CommandError::Invalid(
                        "a sidechain comes from another track".into(),
                    ));
                }
            }
            device_mut(p, *device)?.sidechain = *source;
        }

        AddMidiClip {
            track,
            start,
            length,
            name,
        } => {
            let t = track_mut(p, *track)?;
            if t.kind != TrackKind::Instrument {
                return Err(CommandError::Invalid(
                    "MIDI clips go on instrument tracks".into(),
                ));
            }
            check_span(*start, *length)?;
            let id = p.alloc_id();
            p.clips.push(Clip {
                id,
                track: *track,
                name: name.clone().unwrap_or_else(|| "Pattern".into()),
                start: *start,
                length: *length,
                content: ClipContent::Midi { notes: Vec::new() },
                takes: Vec::new(),
                active_take: None,
                link: None,
                controllers: Vec::new(),
                envelopes: Vec::new(),
            });
            out.created.push(id);
        }
        AddAudioClip {
            track,
            start,
            length,
            source,
            name,
        } => {
            let t = track_mut(p, *track)?;
            if t.kind != TrackKind::Audio {
                return Err(CommandError::Invalid(
                    "audio clips go on audio tracks".into(),
                ));
            }
            check_span(*start, *length)?;
            let id = p.alloc_id();
            p.clips.push(Clip {
                id,
                track: *track,
                name: name.clone().unwrap_or_else(|| file_stem(source)),
                start: *start,
                length: *length,
                content: ClipContent::Audio {
                    source: source.clone(),
                    offset_seconds: 0.0,
                    gain_db: 0.0,
                    fade_in_beats: 0.0,
                    fade_out_beats: 0.0,
                    props: Default::default(),
                    warp: Default::default(),
                },
                takes: Vec::new(),
                active_take: None,
                link: None,
                controllers: Vec::new(),
                envelopes: Vec::new(),
            });
            out.created.push(id);
        }
        MoveClip { clip, start, track } => {
            check_span(*start, clip_mut(p, *clip)?.length)?;
            if let Some(t) = track {
                let c = clip_mut(p, *clip)?.clone();
                check_fits(p, &c, *t)?;
                let envelopes = crate::envelopes::moved(p, &c.envelopes, c.track, *t);
                let c = clip_mut(p, *clip)?;
                c.track = *t;
                c.envelopes = envelopes;
            }
            clip_mut(p, *clip)?.start = *start;
        }
        ResizeClip { clip, length } => {
            let c = clip_mut(p, *clip)?;
            check_span(c.start, *length)?;
            c.length = *length;
        }
        TrimClipStart { clip, start } => {
            let c = p.clip(*clip).ok_or(CommandError::NoClip(*clip))?.clone();
            let end = c.start + c.length;
            let mut start = *start;
            if let ClipContent::Audio {
                offset_seconds,
                warp,
                ..
            } = &c.content
            {
                // Not before the first sample of the file (through the tempo map or the warp).
                let first = if warp.enabled {
                    c.start + warp.map(*offset_seconds, p.tempo_bpm).beat_at(0.0)
                } else {
                    p.seconds_to_beats(p.beats_to_seconds(c.start) - offset_seconds)
                };
                start = start.max(first);
            }
            check_span(start, end - start)?;
            let d = start - c.start;
            // The sound at the new start, in seconds into the sample.
            let at = match &c.content {
                ClipContent::Audio {
                    offset_seconds,
                    warp,
                    ..
                } => crate::warp::seconds_into_sample(p, c.start, *offset_seconds, warp, d),
                ClipContent::Midi { .. } => 0.0,
            };
            let c = clip_mut(p, *clip)?;
            match &mut c.content {
                ClipContent::Midi { notes } => {
                    notes.retain(|n| n.start >= d - 1e-9);
                    for n in notes.iter_mut() {
                        n.start = (n.start - d).max(0.0);
                    }
                }
                ClipContent::Audio {
                    offset_seconds,
                    warp,
                    ..
                } => {
                    *offset_seconds = at.max(0.0);
                    crate::warp::shift_markers(warp, d);
                }
            }
            c.controllers = if d > 0.0 {
                crate::controllers::slice_lanes(&c.controllers, d, end - start)
            } else {
                let mut lanes = std::mem::take(&mut c.controllers);
                for p in lanes.iter_mut().flat_map(|l| l.points.iter_mut()) {
                    p.beat -= d;
                }
                lanes
            };
            c.envelopes = crate::envelopes::slice(&c.envelopes, d, end - c.start);
            c.start = start;
            c.length = end - start;
        }
        RenameClip { clip, name } => clip_mut(p, *clip)?.name = name.clone(),
        DuplicateClip { clip, start, track } => {
            let src = clip_mut(p, *clip)?.clone();
            let at = start.unwrap_or(src.start + src.length);
            check_span(at, src.length)?;
            if let Some(t) = track {
                check_fits(p, &src, *t)?;
            }
            let id = p.alloc_id();
            let mut copy = src.clone();
            copy.id = id;
            copy.start = at;
            copy.track = track.unwrap_or(src.track);
            copy.envelopes = crate::envelopes::moved(p, &src.envelopes, src.track, copy.track);
            if let ClipContent::Midi { notes } = &mut copy.content {
                for n in notes.iter_mut() {
                    n.id = p.alloc_id();
                }
            }
            live::fresh_take_ids(p, &mut copy);
            p.clips.push(copy);
            out.created.push(id);
        }
        SplitClip { clip, at } => {
            let c = clip_mut(p, *clip)?.clone();
            let end = c.start + c.length;
            if !(at.is_finite() && *at > c.start + CUT_EPS && *at < end - CUT_EPS) {
                return Err(CommandError::Invalid(
                    "the split point must lie inside the clip".into(),
                ));
            }
            let left = slice(p, &c, c.start, *at, Some(c.id));
            let right = slice(p, &c, *at, end, None);
            out.created.push(right.id);
            let i = p.clips.iter().position(|x| x.id == c.id).unwrap();
            p.clips[i] = left;
            p.clips.insert(i + 1, right);
        }
        JoinClips { clips } => {
            let mut parts = Vec::new();
            for id in clips {
                if !parts.iter().any(|c: &Clip| c.id == *id) {
                    parts.push(clip_mut(p, *id)?.clone());
                }
            }
            if parts.len() < 2 {
                return Err(CommandError::Invalid("join takes two clips or more".into()));
            }
            if parts.iter().any(|c| c.track != parts[0].track) {
                return Err(CommandError::Invalid(
                    "joined clips must be on one track".into(),
                ));
            }
            parts.sort_by(|a, b| a.start.total_cmp(&b.start));
            let start = parts[0].start;
            let end = parts
                .iter()
                .map(|c| c.start + c.length)
                .fold(f64::MIN, f64::max);
            if let ClipContent::Audio { .. } = parts[0].content {
                let content = join_audio(p, &parts)?;
                let keep = parts[0].id;
                p.clips
                    .retain(|c| c.id == keep || !parts.iter().any(|x| x.id == c.id));
                let envelopes = crate::envelopes::join(&parts, start);
                let c = clip_mut(p, keep)?;
                c.length = end - start;
                c.content = content;
                c.envelopes = envelopes;
                return Ok(out);
            }
            if parts
                .iter()
                .any(|c| !matches!(c.content, ClipContent::Midi { .. }))
            {
                return Err(CommandError::Invalid(
                    "MIDI and audio clips do not join".into(),
                ));
            }
            let mut notes = Vec::new();
            for c in &parts {
                let ClipContent::Midi { notes: ns } = &c.content else {
                    unreachable!()
                };
                // Notes past their clip's end were silent there; they stay silent.
                for n in ns.iter().filter(|n| n.start < c.length) {
                    notes.push(Note {
                        start: n.start + c.start - start,
                        length: n.length.min(c.length - n.start),
                        ..n.clone()
                    });
                }
            }
            notes.sort_by(|a, b| a.start.total_cmp(&b.start));
            let lane_parts: Vec<_> = parts
                .iter()
                .map(|c| (c.start - start, c.length, &c.controllers[..]))
                .collect();
            let controllers = if parts.iter().all(|c| c.controllers.is_empty()) {
                Vec::new()
            } else {
                crate::controllers::join_lanes(&lane_parts)
            };
            let keep = parts[0].id;
            p.clips
                .retain(|c| c.id == keep || !parts.iter().any(|x| x.id == c.id));
            let envelopes = crate::envelopes::join(&parts, start);
            let c = clip_mut(p, keep)?;
            c.length = end - start;
            c.content = ClipContent::Midi { notes };
            c.controllers = controllers;
            c.envelopes = envelopes;
            // The joined clip is a new whole: the first part's takes no longer fit it.
            c.takes.clear();
            c.active_take = None;
        }
        MoveEffectToTrack {
            device,
            track,
            index,
        } => {
            if let Some(t) = track {
                track_index(p, *t)?;
            }
            let chain = p
                .tracks
                .iter_mut()
                .map(|t| &mut t.bus.effects)
                .chain(std::iter::once(&mut p.master.effects))
                .find(|c| c.iter().any(|d| d.id == *device));
            let Some(chain) = chain else {
                return Err(match p.device(*device) {
                    Some(_) => CommandError::Invalid("only effects move between chains".into()),
                    None => CommandError::NoDevice(*device),
                });
            };
            let i = chain.iter().position(|d| d.id == *device).unwrap();
            let mut d = chain.remove(i);
            if d.sidechain.is_some() && d.sidechain == *track {
                d.sidechain = None;
            }
            let chain = match track {
                Some(t) => &mut track_mut(p, *t)?.bus.effects,
                None => &mut p.master.effects,
            };
            let at = (*index).min(chain.len());
            chain.insert(at, d);
        }
        InsertTime { at, length } => {
            check_time(*at, *length)?;
            insert_time(p, *at, *length);
            insert_time_automation(p, *at, *length);
        }
        RemoveTime { start, end } => {
            check_time(*start, end - start)?;
            remove_time(p, *start, *end);
            remove_time_automation(p, *start, *end);
        }
        DuplicateTime { start, end } => {
            check_time(*start, end - start)?;
            check_time(*end, end - start)?;
            let (a, b) = (*start, *end);
            let d = b - a;
            let copies: Vec<Clip> = p
                .clips
                .iter()
                .filter(|c| c.start < b && c.start + c.length > a)
                .cloned()
                .collect();
            let marks: Vec<Marker> = p
                .markers
                .iter()
                .filter(|m| m.beat >= a && m.beat < b)
                .cloned()
                .collect();
            let tempos: Vec<TempoChange> = p
                .tempo_changes
                .iter()
                .filter(|c| c.beat > a && c.beat < b)
                .cloned()
                .collect();
            let (at_start, at_end) = (p.tempo_at(a), p.tempo_at(b));
            let lanes: Vec<Vec<AutomationPoint>> = p
                .automation
                .iter()
                .map(|l| automation_span(&l.points, a, b))
                .collect();
            insert_time(p, b, d);
            insert_time_automation(p, b, d);
            duplicate_time_automation(p, a, b, &lanes);
            // The copy plays at the tempos the original did, then the song carries on as before.
            tempo_from(p, b + d, at_end);
            tempo_from(p, b, at_start);
            for c in tempos {
                tempo_from(p, c.beat + d, c.bpm);
            }
            tempo_from(p, b + d, at_end);
            for c in &copies {
                let mut part = slice(p, c, c.start.max(a), (c.start + c.length).min(b), None);
                part.start += d;
                out.created.push(part.id);
                p.clips.push(part);
            }
            for m in marks {
                let id = p.alloc_id();
                p.markers.push(Marker {
                    id,
                    beat: m.beat + d,
                    ..m
                });
            }
            sort_markers(p);
        }
        ClearRange { start, end, tracks } => {
            crate::range::clear(p, *start, *end, tracks, &mut out.created)?
        }
        RemoveRange { start, end, tracks } => {
            crate::range::remove(p, *start, *end, tracks, &mut out.created)?
        }
        CopyRange {
            start,
            end,
            tracks,
            to,
            to_tracks,
        } => crate::range::copy(p, *start, *end, tracks, *to, to_tracks, &mut out.created)?,
        MoveTime { start, end, to } => {
            check_time(*start, end - start)?;
            check_time(*to, end - start)?;
            let (a, b) = (*start, *end);
            if *to > a + CUT_EPS && *to < b - CUT_EPS {
                return Err(CommandError::Invalid(
                    "a stretch cannot move inside itself".into(),
                ));
            }
            let d = b - a;
            // Clips wholly inside keep their ids; the parts of clips across an edge are new.
            let kept: Vec<Id> = p.clips.iter().map(|c| c.id).collect();
            let parts: Vec<Clip> = p
                .clips
                .iter()
                .filter(|c| c.start < b - CUT_EPS && c.start + c.length > a + CUT_EPS)
                .cloned()
                .collect::<Vec<_>>()
                .into_iter()
                .map(|c| {
                    let inside = c.start >= a - CUT_EPS && c.start + c.length <= b + CUT_EPS;
                    let (from, until) = (c.start.max(a), (c.start + c.length).min(b));
                    slice(p, &c, from, until, inside.then_some(c.id))
                })
                .collect();
            let marks: Vec<Marker> = p
                .markers
                .iter()
                .filter(|m| m.beat >= a && m.beat < b)
                .cloned()
                .collect();
            remove_time(p, a, b);
            let t = if *to >= b { to - d } else { *to };
            insert_time(p, t, d);
            for mut c in parts {
                c.start = c.start - a + t;
                if !kept.contains(&c.id) {
                    out.created.push(c.id);
                }
                p.clips.push(c);
            }
            for m in marks {
                p.markers.push(Marker {
                    beat: m.beat - a + t,
                    ..m
                });
            }
            sort_markers(p);
        }
        LinkClips { clips } => crate::links::link(p, clips)?,
        MakeClipUnique { clip } => crate::links::make_unique(p, *clip)?,
        RemoveClip { clip } => {
            let at = p.clips.iter().position(|c| c.id == *clip);
            let at = at.ok_or(CommandError::NoClip(*clip))?;
            out.removed = Some(p.clips.remove(at).name);
        }

        AddNotes { clip, notes } => {
            validate_notes(notes)?;
            midi_notes(p, *clip)?;
            let new: Vec<Note> = notes
                .iter()
                .map(|n| spec_to_note(p.alloc_id(), n))
                .collect();
            out.created.extend(new.iter().map(|n| n.id));
            midi_notes(p, *clip)?.extend(new);
        }
        UpdateNote {
            clip,
            note,
            pitch,
            start,
            length,
            velocity,
        } => {
            let n = midi_notes(p, *clip)?
                .iter_mut()
                .find(|n| n.id == *note)
                .ok_or(CommandError::NoNote(*note))?;
            let mut updated = n.clone();
            if let Some(v) = pitch {
                updated.pitch = *v;
            }
            if let Some(v) = start {
                updated.start = *v;
            }
            if let Some(v) = length {
                updated.length = *v;
            }
            if let Some(v) = velocity {
                updated.velocity = *v;
            }
            validate_notes(&[NoteSpec {
                pitch: updated.pitch,
                start: updated.start,
                length: updated.length,
                velocity: updated.velocity,
            }])?;
            *n = updated;
        }
        RemoveNotes { clip, notes } => {
            midi_notes(p, *clip)?.retain(|n| !notes.contains(&n.id));
        }
        SetNotesMuted { clip, notes, muted } => {
            let all = midi_notes(p, *clip)?;
            if let Some(missing) = notes.iter().find(|id| !all.iter().any(|n| n.id == **id)) {
                return Err(CommandError::NoNote(*missing));
            }
            for n in all.iter_mut().filter(|n| notes.contains(&n.id)) {
                n.muted = *muted;
            }
        }
        SetNotes { clip, notes } => {
            validate_notes(notes)?;
            midi_notes(p, *clip)?;
            let new: Vec<Note> = notes
                .iter()
                .map(|n| spec_to_note(p.alloc_id(), n))
                .collect();
            out.created.extend(new.iter().map(|n| n.id));
            *midi_notes(p, *clip)? = new;
        }

        SetControllerLane {
            clip,
            controller,
            points,
        } => {
            let points = crate::controllers::validate_points(*controller, points)
                .map_err(CommandError::Invalid)?;
            midi_notes(p, *clip)?;
            let lanes = &mut clip_mut(p, *clip)?.controllers;
            let at = lanes.iter().position(|l| l.controller == *controller);
            match (at, points.is_empty()) {
                (Some(i), true) => {
                    lanes.remove(i);
                }
                (Some(i), false) => lanes[i].points = points,
                (None, true) => {}
                (None, false) => {
                    lanes.push(ControllerLane {
                        controller: *controller,
                        points,
                    });
                    lanes.sort_by_key(|l| l.controller);
                }
            }
        }

        TransformNotes {
            clip,
            notes,
            transform,
        } => {
            let all = midi_notes(p, *clip)?;
            for id in notes {
                if !all.iter().any(|n| n.id == *id) {
                    return Err(CommandError::NoNote(*id));
                }
            }
            let mut changed = all.clone();
            let chosen: Vec<usize> = (0..changed.len())
                .filter(|&i| notes.is_empty() || notes.contains(&changed[i].id))
                .collect();
            transform_notes(&mut changed, &chosen, transform)?;
            *midi_notes(p, *clip)? = changed;
        }
        RelinkAudio { from, to } => {
            if to.trim().is_empty() {
                return Err(CommandError::Invalid("relink to an empty path".into()));
            }
            let mut found = false;
            for c in &mut p.clips {
                if let ClipContent::Audio { source, .. } = &mut c.content {
                    if source == from {
                        source.clone_from(to);
                        found = true;
                    }
                }
            }
            if !found {
                return Err(CommandError::Invalid(format!(
                    "no audio clip plays {from:?}"
                )));
            }
        }
        SetAudioClip {
            clip,
            offset_seconds,
            gain_db,
            fade_in_beats,
            fade_out_beats,
        } => {
            let non_negative = |v: &Option<f64>, what: &str| match v {
                Some(v) if !(v.is_finite() && *v >= 0.0) => {
                    Err(CommandError::Invalid(format!("{what} must be >= 0")))
                }
                _ => Ok(()),
            };
            non_negative(offset_seconds, "offset_seconds")?;
            non_negative(fade_in_beats, "fade_in_beats")?;
            non_negative(fade_out_beats, "fade_out_beats")?;
            if let Some(g) = gain_db {
                check_finite(*g)?;
            }
            let ClipContent::Audio {
                offset_seconds: o,
                gain_db: g,
                fade_in_beats: fi,
                fade_out_beats: fo,
                ..
            } = &mut clip_mut(p, *clip)?.content
            else {
                return Err(CommandError::Invalid("not an audio clip".into()));
            };
            if let Some(v) = offset_seconds {
                *o = *v;
            }
            if let Some(v) = gain_db {
                *g = v.clamp(-144.0, 24.0);
            }
            if let Some(v) = fade_in_beats {
                *fi = *v;
            }
            if let Some(v) = fade_out_beats {
                *fo = *v;
            }
        }
        SetAudioClipProps { clip, change } => crate::audio_clip::set_props(p, *clip, change)?,
        SetClipGainEnvelope { clip, points } => {
            crate::audio_clip::set_gain_envelope(p, *clip, points)?
        }
        SetAudioWarp {
            clip,
            enabled,
            original_bpm,
            mode,
        } => crate::warp::set_warp(p, *clip, *enabled, *original_bpm, *mode)?,
        SetAudioPitch {
            clip,
            transpose,
            cents,
            preserve_formants,
        } => crate::warp::set_pitch(p, *clip, *transpose, *cents, *preserve_formants)?,
        AddWarpMarker {
            clip,
            sample_seconds,
            beat,
            snap,
        } => {
            let id = crate::warp::add_marker(p, *clip, *sample_seconds, *beat, *snap)?;
            out.created.push(id);
        }
        MoveWarpMarker {
            clip,
            marker,
            beat,
            sample_seconds,
            snap,
        } => crate::warp::move_marker(p, *clip, *marker, *beat, *sample_seconds, *snap)?,
        RemoveWarpMarker { clip, marker } => crate::warp::remove_marker(p, *clip, *marker)?,
        RecordMidi {
            track,
            start,
            length,
            mode,
            takes,
        } => {
            check_span(*start, *length)?;
            for t in takes {
                validate_notes(t)?;
            }
            live::record_midi(p, *track, *start, *length, *mode, takes, &mut out.created)?;
        }
        RecordAudio {
            track,
            start,
            length,
            source,
            mode,
            takes,
        } => {
            check_span(*start, *length)?;
            live::record_audio(
                p,
                *track,
                *start,
                *length,
                source,
                *mode,
                takes,
                &mut out.created,
            )?;
        }
        SelectTake { clip, take } => live::select_take(p, *clip, *take)?,
        RemoveTake { clip, take } => live::remove_take(p, *clip, *take)?,
        CompTakes { clip, segments } => {
            crate::comp::comp_takes(p, *clip, segments, &mut out.created)?
        }
        RenameTake { clip, take, name } => crate::comp::rename_take(p, *clip, *take, name)?,
        FlattenTakes { clip } => crate::comp::flatten_takes(p, *clip)?,
        AddMidiMapping {
            channel,
            cc,
            target,
            min,
            max,
        } => live::add_mapping(
            p,
            *channel,
            *cc,
            target,
            min.unwrap_or(0.0),
            max.unwrap_or(1.0),
            &mut out.created,
        )?,
        RemoveMidiMapping { mapping } => live::remove_mapping(p, *mapping)?,
        SetMetronome { metronome } => live::set_metronome(p, metronome)?,
        AddAutomationLane { target, points } => {
            check_target(p, target)?;
            if p.lane_for(target).is_some() {
                return Err(CommandError::Invalid(
                    "that target already has an automation lane".into(),
                ));
            }
            let points = automation_points(target, points)?;
            let id = p.alloc_id();
            p.automation.push(AutomationLane {
                id,
                target: target.clone(),
                points,
                enabled: true,
            });
            out.created.push(id);
        }
        RemoveAutomationLane { lane } => {
            lane_mut(p, *lane)?;
            p.automation.retain(|l| l.id != *lane);
        }
        SetAutomationPoints { lane, points } => {
            let l = lane_mut(p, *lane)?;
            l.points = automation_points(&l.target, points)?;
        }
        AddAutomationPoint { lane, point } => {
            let l = lane_mut(p, *lane)?;
            let mut new = automation_points(&l.target, std::slice::from_ref(point))?;
            let at = l.points.partition_point(|q| q.beat <= point.beat);
            l.points.insert(at, new.remove(0));
        }
        RemoveAutomationPoints { lane, from, to } => {
            // Finite, so the command can be logged and sent as JSON (which has no infinity).
            if !from.is_finite() || !to.is_finite() {
                return Err(CommandError::Invalid("beats must be finite numbers".into()));
            }
            lane_mut(p, *lane)?
                .points
                .retain(|q| q.beat < *from || q.beat > *to);
        }
        SetAutomationEnabled { lane, enabled } => lane_mut(p, *lane)?.enabled = *enabled,
        WriteAutomation {
            target,
            from,
            to,
            points,
            thin,
        } => {
            check_beat(*from)?;
            check_beat(*to)?;
            if to < from {
                return Err(CommandError::Invalid("a pass ends after it starts".into()));
            }
            let mut written = automation_points(target, points)?;
            if written.iter().any(|q| q.beat < *from || q.beat > *to) {
                return Err(CommandError::Invalid(
                    "written points must lie within from..to".into(),
                ));
            }
            if let Some(t) = thin {
                check_tolerance(*t)?;
                written = crate::automation::thin(target, &written, *t, &written);
            }
            match p.automation.iter_mut().find(|l| &l.target == target) {
                Some(l) => l.points = crate::automation::write_pass(&l.points, *from, *to, written),
                None => {
                    check_target(p, target)?;
                    if written.is_empty() {
                        return Err(CommandError::Invalid("a new lane needs points".into()));
                    }
                    let id = p.alloc_id();
                    p.automation.push(AutomationLane {
                        id,
                        target: target.clone(),
                        points: written,
                        enabled: true,
                    });
                    out.created.push(id);
                }
            }
        }
        ThinAutomation {
            lane,
            from,
            to,
            tolerance,
        } => {
            check_tolerance(*tolerance)?;
            if from.is_some_and(f64::is_nan) || to.is_some_and(f64::is_nan) {
                return Err(CommandError::Invalid("beats must be numbers".into()));
            }
            let l = lane_mut(p, *lane)?;
            let a = from.map_or(0, |b| l.points.partition_point(|q| q.beat < b));
            let b = to.map_or(l.points.len(), |b| {
                l.points.partition_point(|q| q.beat <= b)
            });
            if a < b {
                let thinned =
                    crate::automation::thin(&l.target, &l.points[a..b], *tolerance, &l.points);
                l.points.splice(a..b, thinned);
            }
        }
        SetAutomationMode { track, mode } => match track {
            Some(t) => track_mut(p, *t)?.automation_mode = *mode,
            None => p.master_automation_mode = *mode,
        },
        SetClipEnvelope {
            clip,
            target,
            points,
            mode,
        } => crate::envelopes::set(p, *clip, target, points, *mode)?,
        RemoveClipEnvelope { clip, target } => crate::envelopes::remove(p, *clip, target)?,
    }
    if matches!(
        cmd,
        RemoveTrack { .. } | RemoveDevice { .. } | SetInstrument { .. }
    ) {
        live::prune_mappings(p);
    }
    if reroutes && !looped_before {
        if let Some(cycle) = crate::routing::feedback(p) {
            return Err(CommandError::Invalid(format!(
                "that would feed a signal back into itself: {}",
                crate::routing::describe_loop(p, &cycle)
            )));
        }
    }
    Ok(out)
}

/// "Bass" → "Bass 2", "Bass 2" → "Bass 3", skipping names already taken.
/// One track's copy for [`Command::DuplicateTrack`]: its devices, clips and notes, mixer, sends
/// and automation get fresh ids (pushed to `out.created`); the copy itself is returned, not yet
/// in the track list.
fn duplicate_one(
    p: &mut Project,
    track: Id,
    name: Option<String>,
    out: &mut Outcome,
) -> Result<Track, CommandError> {
    let i = track_index(p, track)?;
    let mut copy = p.tracks[i].clone();
    copy.id = p.alloc_id();
    out.created.push(copy.id);
    copy.name = name.unwrap_or_else(|| copy_name(p, &copy.name));
    // A return's sends are none, and a track never sends to itself, so sends copy as is.
    copy.solo = false;
    copy.armed = false;
    // Old device id -> its copy's, so the track's automation follows its devices.
    let mut devices: Vec<(Id, Id)> = Vec::new();
    if let Some(d) = &mut copy.instrument {
        let old = d.id;
        d.id = p.alloc_id();
        devices.push((old, d.id));
        out.created.push(d.id);
    }
    for d in &mut copy.bus.effects {
        let old = d.id;
        d.id = p.alloc_id();
        devices.push((old, d.id));
        out.created.push(d.id);
    }
    let clips: Vec<Clip> = p
        .clips
        .iter()
        .filter(|c| c.track == track)
        .cloned()
        .collect();
    for mut c in clips {
        c.id = p.alloc_id();
        c.track = copy.id;
        // Its envelopes follow the copy's track and devices.
        c.envelopes.retain_mut(|e| {
            e.target = match &e.target {
                AutomationTarget::TrackVolume { .. } => {
                    AutomationTarget::TrackVolume { track: copy.id }
                }
                AutomationTarget::TrackPan { .. } => AutomationTarget::TrackPan { track: copy.id },
                AutomationTarget::DeviceParam { device, param } => {
                    match devices.iter().find(|(old, _)| old == device) {
                        Some((_, new)) => AutomationTarget::DeviceParam {
                            device: *new,
                            param: param.clone(),
                        },
                        None => return false,
                    }
                }
                AutomationTarget::MasterVolume | AutomationTarget::SendLevel { .. } => {
                    return false
                }
            };
            true
        });
        if let ClipContent::Midi { notes } = &mut c.content {
            for n in notes.iter_mut() {
                n.id = p.alloc_id();
            }
        }
        live::fresh_take_ids(p, &mut c);
        out.created.push(c.id);
        p.clips.push(c);
    }
    // The track's lanes (volume, pan, sends, its devices' params) are copied onto the copy.
    let new_track = copy.id;
    let lanes: Vec<AutomationLane> = p
        .automation
        .iter()
        .filter_map(|l| {
            let target = match &l.target {
                AutomationTarget::TrackVolume { track: t } if *t == track => {
                    AutomationTarget::TrackVolume { track: new_track }
                }
                AutomationTarget::TrackPan { track: t } if *t == track => {
                    AutomationTarget::TrackPan { track: new_track }
                }
                AutomationTarget::SendLevel { track: t, target } if *t == track => {
                    AutomationTarget::SendLevel {
                        track: new_track,
                        target: *target,
                    }
                }
                AutomationTarget::DeviceParam { device, param } => {
                    let (_, new) = devices.iter().find(|(old, _)| old == device)?;
                    AutomationTarget::DeviceParam {
                        device: *new,
                        param: param.clone(),
                    }
                }
                _ => return None,
            };
            Some(AutomationLane {
                target,
                ..l.clone()
            })
        })
        .collect();
    for mut l in lanes {
        l.id = p.alloc_id();
        out.created.push(l.id);
        p.automation.push(l);
    }
    Ok(copy)
}

/// Whether `track` sits inside `group`, directly or through groups within it.
fn within_group(p: &Project, track: Id, group: Id) -> bool {
    let mut at = p
        .tracks
        .iter()
        .find(|t| t.id == track)
        .and_then(|t| t.group);
    let mut hops = 0;
    while let Some(g) = at {
        if g == group {
            return true;
        }
        hops += 1;
        if hops > p.tracks.len() {
            return false;
        }
        at = p.tracks.iter().find(|t| t.id == g).and_then(|t| t.group);
    }
    false
}

fn copy_name(p: &Project, name: &str) -> String {
    let base = match name.rsplit_once(' ') {
        Some((b, n)) if !b.is_empty() && n.parse::<u32>().is_ok() => b,
        _ => name,
    };
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|c| p.tracks.iter().all(|t| &t.name != c))
        .unwrap_or_else(|| format!("{base} copy"))
}

/// Notes closer together than this (in beats, under a 64th) are one chord: played by hand or
/// humanised, they never start at the same instant. The UI's `TOGETHER` is the same.
pub const CHORD_SPREAD: Beats = 0.06;

/// Applies a note transform to `notes[i]` for each `i` in `chosen`; on error nothing is kept.
fn transform_notes(
    notes: &mut [Note],
    chosen: &[usize],
    t: &NoteTransform,
) -> Result<(), CommandError> {
    let invalid = |m: &str| Err(CommandError::Invalid(m.into()));
    match t {
        NoteTransform::Transpose { semitones } => {
            for &i in chosen {
                let pitch = notes[i].pitch as i32 + semitones;
                if !(0..=127).contains(&pitch) {
                    return invalid("transposing takes a note outside 0..127");
                }
                notes[i].pitch = pitch as u8;
            }
        }
        NoteTransform::Quantize {
            grid,
            strength,
            ends,
        } => {
            if !(grid.is_finite() && *grid >= 1.0 / 64.0) {
                return invalid("quantize grid must be at least 1/64 beat");
            }
            if !(0.0..=1.0).contains(strength) {
                return invalid("quantize strength must be 0..1");
            }
            let snap = |x: Beats| x + ((x / grid).round() * grid - x) * strength;
            for &i in chosen {
                let n = &mut notes[i];
                let end = n.start + n.length;
                n.start = snap(n.start).max(0.0);
                let end = if *ends { snap(end) } else { end };
                n.length = (end - n.start).max(grid / 10.0);
            }
        }
        NoteTransform::Legato => {
            for &i in chosen {
                let start = notes[i].start;
                let next = chosen
                    .iter()
                    .map(|&j| notes[j].start)
                    .filter(|&s| s >= start + CHORD_SPREAD)
                    .fold(f64::INFINITY, f64::min);
                if next.is_finite() {
                    notes[i].length = next - start;
                }
            }
        }
        NoteTransform::ScaleVelocity { factor, offset } => {
            if !(factor.is_finite() && offset.is_finite() && *factor >= 0.0) {
                return invalid("velocity factor must be >= 0 and finite");
            }
            for &i in chosen {
                notes[i].velocity = (notes[i].velocity * factor + offset).clamp(0.01, 1.0);
            }
        }
        NoteTransform::Reverse => {
            let from = chosen
                .iter()
                .map(|&i| notes[i].start)
                .fold(f64::INFINITY, f64::min);
            let to = chosen
                .iter()
                .map(|&i| notes[i].start + notes[i].length)
                .fold(f64::NEG_INFINITY, f64::max);
            for &i in chosen {
                let n = &mut notes[i];
                n.start = (from + to - (n.start + n.length)).max(0.0);
            }
        }
        NoteTransform::Stretch { factor } => {
            if !(factor.is_finite() && (1.0 / 64.0..=64.0).contains(factor)) {
                return invalid("stretch factor must be 1/64..64");
            }
            let from = chosen
                .iter()
                .map(|&i| notes[i].start)
                .fold(f64::INFINITY, f64::min);
            for &i in chosen {
                let n = &mut notes[i];
                n.start = from + (n.start - from) * factor;
                n.length *= factor;
            }
        }
    }
    // Starts and lengths stay valid whatever the transform did.
    for &i in chosen {
        check_span(notes[i].start, notes[i].length)?;
    }
    notes.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok(())
}

/// Audio clips join when they are pieces of one take: the same sample and gain, each playing
/// the sample from where the first would have reached at its start (as a split leaves them).
/// The joined clip plays the take straight through, gaps included, with the first clip's fade-in
/// and the last one's fade-out. `parts` is sorted by start.
fn join_audio(p: &Project, parts: &[Clip]) -> Result<ClipContent, CommandError> {
    let ClipContent::Audio {
        source,
        offset_seconds,
        gain_db,
        fade_in_beats,
        props,
        warp,
        ..
    } = &parts[0].content
    else {
        unreachable!()
    };
    if warp.enabled {
        return join_warped(parts);
    }
    let t0 = p.beats_to_seconds(parts[0].start) - offset_seconds;
    for c in parts {
        let ClipContent::Audio {
            source: s,
            offset_seconds: o,
            gain_db: g,
            props: pr,
            warp: w,
            ..
        } = &c.content
        else {
            return Err(CommandError::Invalid(
                "MIDI and audio clips do not join".into(),
            ));
        };
        let same_props = AudioClipProps {
            fade_in_curve: props.fade_in_curve,
            fade_out_curve: props.fade_out_curve,
            ..pr.clone()
        } == *props;
        let lined_up = (p.beats_to_seconds(c.start) - o - t0).abs() < 1e-6;
        if s != source || g != gain_db || !lined_up || !same_props || w != warp {
            return Err(CommandError::Invalid(
                "audio clips join only when they are pieces of one take".into(),
            ));
        }
    }
    let ClipContent::Audio {
        fade_out_beats,
        props: last,
        ..
    } = &parts[parts.len() - 1].content
    else {
        unreachable!()
    };
    Ok(ClipContent::Audio {
        source: source.clone(),
        offset_seconds: *offset_seconds,
        gain_db: *gain_db,
        fade_in_beats: *fade_in_beats,
        fade_out_beats: *fade_out_beats,
        props: AudioClipProps {
            fade_out_curve: last.fade_out_curve,
            ..props.clone()
        },
        warp: warp.clone(),
    })
}

/// Whether `track` (which must exist) sends to `target`.
fn has_send(p: &Project, track: Id, target: Id) -> Result<bool, CommandError> {
    let t = p.track(track).ok_or(CommandError::NoTrack(track))?;
    Ok(t.sends.iter().any(|s| s.target == target))
}

/// Checks that an automation target's track, device or send exists.
fn check_target(p: &mut Project, target: &AutomationTarget) -> Result<(), CommandError> {
    match target {
        AutomationTarget::TrackVolume { track } | AutomationTarget::TrackPan { track } => {
            track_index(p, *track)?;
        }
        AutomationTarget::MasterVolume => {}
        AutomationTarget::DeviceParam { device, param } => {
            device_mut(p, *device)?;
            if param.is_empty() {
                return Err(CommandError::Invalid("no parameter given".into()));
            }
        }
        AutomationTarget::SendLevel { track, target } => {
            track_index(p, *target)?;
            if !has_send(p, *track, *target)? {
                return Err(CommandError::Invalid(format!(
                    "track {track} has no send to {target}"
                )));
            }
        }
    }
    Ok(())
}

fn check_tolerance(t: f32) -> Result<(), CommandError> {
    if t.is_finite() && t >= 0.0 {
        Ok(())
    } else {
        Err(CommandError::Invalid("tolerance must be >= 0".into()))
    }
}

fn lane_mut(p: &mut Project, id: Id) -> Result<&mut AutomationLane, CommandError> {
    p.automation
        .iter_mut()
        .find(|l| l.id == id)
        .ok_or(CommandError::NoAutomationLane(id))
}

/// Validates points for a target and sorts them by beat (stable, so equal beats make a step).
/// Volumes, send levels and pan are clamped like their faders and `SetSend`; device params are
/// clamped by the engine.
pub(crate) fn automation_points(
    target: &AutomationTarget,
    points: &[AutomationPoint],
) -> Result<Vec<AutomationPoint>, CommandError> {
    let mut out = Vec::with_capacity(points.len());
    for q in points {
        check_beat(q.beat)?;
        check_finite(q.value)?;
        check_finite(q.curve)?;
        let value = match target {
            AutomationTarget::TrackVolume { .. }
            | AutomationTarget::MasterVolume
            | AutomationTarget::SendLevel { .. } => q.value.clamp(-144.0, 24.0),
            AutomationTarget::TrackPan { .. } => q.value.clamp(-1.0, 1.0),
            AutomationTarget::DeviceParam { .. } => q.value,
        };
        out.push(AutomationPoint {
            beat: q.beat,
            value,
            curve: q.curve.clamp(-1.0, 1.0),
            shape: q.shape,
        });
    }
    out.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    Ok(out)
}

/// Drops the lanes whose track, device or send is gone.
fn prune_automation(p: &mut Project) {
    let lanes = std::mem::take(&mut p.automation);
    p.automation = lanes
        .into_iter()
        .filter(|l| match &l.target {
            AutomationTarget::TrackVolume { track } | AutomationTarget::TrackPan { track } => {
                p.track(*track).is_some()
            }
            AutomationTarget::MasterVolume => true,
            AutomationTarget::DeviceParam { device, .. } => p.device(*device).is_some(),
            AutomationTarget::SendLevel { track, target } => p
                .track(*track)
                .is_some_and(|t| t.sends.iter().any(|s| s.target == *target)),
        })
        .collect();
}

/// [`join_audio`] for warped clips: they line up when each one's markers are the first's
/// shifted by where it starts (as a cut leaves them), with the same settings otherwise.
fn join_warped(parts: &[Clip]) -> Result<ClipContent, CommandError> {
    let first = &parts[0];
    let ClipContent::Audio { warp: w0, .. } = &first.content else {
        unreachable!()
    };
    let mut joined = first.content.clone();
    for c in &parts[1..] {
        let ClipContent::Audio {
            source,
            gain_db,
            warp,
            ..
        } = &c.content
        else {
            return Err(CommandError::Invalid(
                "MIDI and audio clips do not join".into(),
            ));
        };
        let ClipContent::Audio {
            source: s0,
            gain_db: g0,
            props: pr0,
            ..
        } = &first.content
        else {
            unreachable!()
        };
        let ClipContent::Audio { props: pr, .. } = &c.content else {
            unreachable!()
        };
        // As for unwarped clips: the same props, the fade curves apart.
        let same_props = AudioClipProps {
            fade_in_curve: pr0.fade_in_curve,
            fade_out_curve: pr0.fade_out_curve,
            ..pr.clone()
        } == *pr0;
        let d = c.start - first.start;
        let same = Warp {
            markers: Vec::new(),
            ..warp.clone()
        } == Warp {
            markers: Vec::new(),
            ..w0.clone()
        };
        let markers_line_up = warp.markers.len() == w0.markers.len()
            && warp.markers.iter().zip(&w0.markers).all(|(a, b)| {
                (a.sample_seconds - b.sample_seconds).abs() < 1e-9
                    && (a.beat + d - b.beat).abs() < 1e-6
            });
        // Without markers, the offset must be where the first clip's map puts that start.
        let offsets_line_up = !w0.markers.is_empty() || {
            let ClipContent::Audio {
                offset_seconds: o0, ..
            } = &first.content
            else {
                unreachable!()
            };
            let ClipContent::Audio { offset_seconds, .. } = &c.content else {
                unreachable!()
            };
            (w0.map(*o0, 120.0).seconds_at(d) - offset_seconds).abs() < 1e-6
        };
        if source != s0
            || gain_db != g0
            || !same_props
            || !same
            || !markers_line_up
            || !offsets_line_up
        {
            return Err(CommandError::Invalid(
                "audio clips join only when they are pieces of one take".into(),
            ));
        }
    }
    let ClipContent::Audio {
        fade_out_beats,
        props: last,
        ..
    } = &parts[parts.len() - 1].content
    else {
        unreachable!()
    };
    if let ClipContent::Audio {
        fade_out_beats: f,
        props,
        ..
    } = &mut joined
    {
        *f = *fade_out_beats;
        props.fade_out_curve = last.fade_out_curve;
    }
    Ok(joined)
}

fn new_device(id: Id, kind: &str, name: &Option<String>) -> Device {
    Device {
        id,
        kind: kind.to_string(),
        name: name.clone().unwrap_or_else(|| kind.to_string()),
        params: BTreeMap::new(),
        data: BTreeMap::new(),
        bypass: false,
        sidechain: None,
    }
}

fn spec_to_note(id: Id, n: &NoteSpec) -> Note {
    Note {
        id,
        pitch: n.pitch,
        start: n.start,
        length: n.length,
        velocity: n.velocity,
        muted: false,
    }
}

fn track_index(p: &Project, id: Id) -> Result<usize, CommandError> {
    p.tracks
        .iter()
        .position(|t| t.id == id)
        .ok_or(CommandError::NoTrack(id))
}

fn scene_index(p: &Project, id: Id) -> Result<usize, CommandError> {
    p.scenes
        .iter()
        .position(|s| s.id == id)
        .ok_or_else(|| CommandError::Invalid(format!("no mixer scene {id}")))
}

fn vca_index(p: &Project, id: Id) -> Result<usize, CommandError> {
    p.vcas
        .iter()
        .position(|v| v.id == id)
        .ok_or_else(|| CommandError::Invalid(format!("no VCA {id}")))
}

/// Checks that `group` is a group track that `track` can go into (not itself or inside it).
fn check_group(p: &Project, track: Id, group: Id) -> Result<(), CommandError> {
    let g = p.track(group).ok_or(CommandError::NoTrack(group))?;
    if g.kind != TrackKind::Group {
        return Err(CommandError::Invalid(format!(
            "track {group} is not a group"
        )));
    }
    if p.track(track).is_some_and(|t| t.kind == TrackKind::Return) {
        return Err(CommandError::Invalid(
            "return tracks go straight to the master, not into a group".into(),
        ));
    }
    if group == track || p.ancestors(group).contains(&track) {
        return Err(CommandError::Invalid(
            "a group cannot go inside itself".into(),
        ));
    }
    Ok(())
}

fn track_mut(p: &mut Project, id: Id) -> Result<&mut Track, CommandError> {
    p.track_mut(id).ok_or(CommandError::NoTrack(id))
}

fn clip_mut(p: &mut Project, id: Id) -> Result<&mut Clip, CommandError> {
    p.clip_mut(id).ok_or(CommandError::NoClip(id))
}

fn device_mut(p: &mut Project, id: Id) -> Result<&mut Device, CommandError> {
    p.device_mut(id).ok_or(CommandError::NoDevice(id))
}

fn midi_notes(p: &mut Project, clip: Id) -> Result<&mut Vec<Note>, CommandError> {
    match &mut clip_mut(p, clip)?.content {
        ClipContent::Midi { notes } => Ok(notes),
        ClipContent::Audio { .. } => Err(CommandError::Invalid("not a MIDI clip".into())),
    }
}

fn marker_mut(p: &mut Project, id: Id) -> Result<&mut Marker, CommandError> {
    p.markers
        .iter_mut()
        .find(|m| m.id == id)
        .ok_or(CommandError::NoMarker(id))
}

/// Markers stay in time order; equal beats keep their order (stable sort).
fn sort_markers(p: &mut Project) {
    p.markers.sort_by(|a, b| a.beat.total_cmp(&b.beat));
}

/// Clips closer than this to a cut are not cut (no sliver clips from rounding).
pub(crate) const CUT_EPS: Beats = 1e-6;

/// The part of `c` between song beats `from` and `to` as a clip of its own (the same id if
/// given, else a new one): MIDI keeps the notes starting inside, shortened to the end; audio
/// starts that much later in its sample.
pub(crate) fn slice(p: &mut Project, c: &Clip, from: Beats, to: Beats, id: Option<Id>) -> Clip {
    let id = id.unwrap_or_else(|| p.alloc_id());
    let cut = from - c.start;
    let length = to - from;
    let content = match &c.content {
        ClipContent::Midi { notes } => {
            let mut kept = Vec::new();
            for n in notes {
                if n.start < cut - CUT_EPS || n.start >= cut + length - CUT_EPS {
                    continue;
                }
                let start = (n.start - cut).max(0.0);
                kept.push(Note {
                    id: p.alloc_id(),
                    start,
                    length: n.length.min(length - start),
                    ..n.clone()
                });
            }
            ClipContent::Midi { notes: kept }
        }
        ClipContent::Audio {
            source,
            offset_seconds,
            gain_db,
            fade_in_beats,
            fade_out_beats,
            props,
            warp,
        } => ClipContent::Audio {
            props: props.clone(),
            source: source.clone(),
            offset_seconds: crate::warp::seconds_into_sample(
                p,
                c.start,
                *offset_seconds,
                warp,
                cut,
            )
            .max(0.0),
            warp: {
                // The markers stay on their sounds, with ids of their own in each part.
                let mut w = warp.clone();
                crate::warp::shift_markers(&mut w, cut);
                for m in &mut w.markers {
                    m.id = p.alloc_id();
                }
                w
            },
            gain_db: *gain_db,
            // A fade stays with the part that keeps the clip's edge it belongs to.
            fade_in_beats: if cut <= CUT_EPS {
                fade_in_beats.min(length)
            } else {
                0.0
            },
            fade_out_beats: if to >= c.start + c.length - CUT_EPS {
                fade_out_beats.min(length)
            } else {
                0.0
            },
        },
    };
    let whole = cut <= CUT_EPS && to >= c.start + c.length - CUT_EPS;
    let envelopes = if whole {
        c.envelopes.clone()
    } else {
        crate::envelopes::slice(&c.envelopes, cut, cut + length)
    };
    // Only the whole clip, unchanged, still holds its pattern; a part of it is unique.
    let link = c.link.filter(|_| {
        cut <= CUT_EPS
            && to >= c.start + c.length - CUT_EPS
            && crate::links::same_content(&content, &c.content)
    });
    let controllers = crate::controllers::slice_lanes(&c.controllers, cut, length);
    Clip {
        id,
        start: from,
        length,
        content,
        controllers,
        // A cut commits the take that plays: the other takes are of the whole recording and
        // would not fit the part (and must not share ids between parts).
        takes: Vec::new(),
        active_take: None,
        link,
        envelopes,
        ..c.clone()
    }
}

fn insert_time(p: &mut Project, at: Beats, d: Beats) {
    let clips = std::mem::take(&mut p.clips);
    for c in clips {
        let end = c.start + c.length;
        if c.start >= at - CUT_EPS {
            p.clips.push(Clip {
                start: c.start + d,
                ..c
            });
        } else if end <= at + CUT_EPS {
            p.clips.push(c);
        } else {
            let left = slice(p, &c, c.start, at, Some(c.id));
            let mut right = slice(p, &c, at, end, None);
            right.start += d;
            p.clips.push(left);
            p.clips.push(right);
        }
    }
    for m in &mut p.markers {
        if m.beat >= at {
            m.beat += d;
        }
    }
    for c in &mut p.tempo_changes {
        if c.beat >= at {
            c.beat += d;
        }
    }
    for c in &mut p.meter_changes {
        if c.beat >= at {
            c.beat += d;
        }
    }
    if let Some((a, b)) = &mut p.loop_region {
        if *a >= at {
            *a += d;
        }
        if *b > at {
            *b += d;
        }
    }
}

/// A lane's value at `beat`, as the engine plays it: held outside the points, curved between.
fn lane_value(points: &[AutomationPoint], beat: Beats) -> f32 {
    crate::model::automation_value(points, beat)
}

/// Whether `beat` falls strictly inside a lane's points (outside, the lane holds anyway).
fn inside(points: &[AutomationPoint], beat: Beats) -> bool {
    matches!((points.first(), points.last()), (Some(f), Some(l)) if f.beat < beat && beat < l.beat)
}

fn hold(beat: Beats, value: f32) -> AutomationPoint {
    AutomationPoint {
        beat,
        value,
        curve: 0.0,
        shape: CurveShape::Linear,
    }
}

/// Inserted time: points after `at` move later and the lane holds its value across the gap.
fn insert_time_automation(p: &mut Project, at: Beats, d: Beats) {
    for l in &mut p.automation {
        let split = inside(&l.points, at).then(|| lane_value(&l.points, at));
        for q in &mut l.points {
            if q.beat >= at {
                q.beat += d;
            }
        }
        if let Some(v) = split {
            l.points.push(hold(at, v));
            l.points.push(hold(at + d, v));
            l.points.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        }
    }
}

/// Removed time: points inside go, later ones close up, and the values at both edges stay
/// (a step at `start` when they differ).
fn remove_time_automation(p: &mut Project, a: Beats, b: Beats) {
    let d = b - a;
    for l in &mut p.automation {
        let edges = [
            inside(&l.points, a).then(|| lane_value(&l.points, a)),
            inside(&l.points, b).then(|| lane_value(&l.points, b)),
        ];
        l.points.retain(|q| q.beat < a || q.beat > b);
        for q in &mut l.points {
            if q.beat > b {
                q.beat -= d;
            }
        }
        let at = l.points.partition_point(|q| q.beat < a);
        let new: Vec<AutomationPoint> = edges.into_iter().flatten().map(|v| hold(a, v)).collect();
        l.points.splice(at..at, new);
        l.points.dedup();
    }
}

/// Duplicated time: after the gap is made, the lane's shape over `a..b` plays again at `b`.
fn duplicate_time_automation(p: &mut Project, a: Beats, b: Beats, copies: &[Vec<AutomationPoint>]) {
    let d = b - a;
    for (l, copy) in p.automation.iter_mut().zip(copies) {
        if copy.is_empty() {
            continue;
        }
        l.points.retain(|q| q.beat <= b || q.beat >= b + d);
        let at = l.points.partition_point(|q| q.beat <= b);
        let shifted = copy.iter().map(|q| AutomationPoint {
            beat: q.beat + d,
            ..q.clone()
        });
        l.points.splice(at..at, shifted.collect::<Vec<_>>());
        l.points.dedup();
    }
}

/// What a lane plays over `a..b` (with its values at both edges), to duplicate it.
fn automation_span(points: &[AutomationPoint], a: Beats, b: Beats) -> Vec<AutomationPoint> {
    if points.is_empty() {
        return Vec::new();
    }
    let mut out = vec![hold(a, lane_value(points, a))];
    out.extend(points.iter().filter(|q| q.beat > a && q.beat < b).cloned());
    // The segment into `b` keeps the curve of the point before it.
    out.push(hold(b, lane_value(points, b)));
    out
}

fn remove_time(p: &mut Project, a: Beats, b: Beats) {
    let d = b - a;
    let clips = std::mem::take(&mut p.clips);
    for c in clips {
        let end = c.start + c.length;
        if end <= a + CUT_EPS {
            p.clips.push(c);
        } else if c.start >= b - CUT_EPS {
            // A clip starting just inside the cut (within the epsilon) lands on its start, never
            // before it (nor before beat 0).
            p.clips.push(Clip {
                start: (c.start - d).max(a.max(0.0)),
                ..c
            });
        } else {
            // Cut at the edges: what was before `a` keeps the id, what was after `b` closes up.
            let mut id = Some(c.id);
            if c.start < a - CUT_EPS {
                let left = slice(p, &c, c.start, a, id.take());
                p.clips.push(left);
            }
            if end > b + CUT_EPS {
                let mut right = slice(p, &c, b, end, id.take());
                right.start = a;
                p.clips.push(right);
            }
        }
    }
    // What follows keeps its tempo: the tempo in force at `b` now starts at `a`.
    let after = p.tempo_at(b);
    p.tempo_changes.retain(|c| c.beat < a || c.beat > b);
    for c in &mut p.tempo_changes {
        if c.beat > b {
            c.beat -= d;
        }
    }
    tempo_from(p, a, after);
    // The meter in force at `b` (it may have been set inside the cut) carries on from `a`.
    let after_meter = p.meter_at(b);
    p.meter_changes.retain(|c| c.beat < a || c.beat >= b);
    for c in &mut p.meter_changes {
        if c.beat >= b {
            c.beat -= d;
        }
    }
    meter_from(p, a, after_meter);
    p.markers.retain(|m| m.beat < a || m.beat >= b);
    for m in &mut p.markers {
        if m.beat >= b {
            m.beat -= d;
        }
    }
    if let Some((s, e)) = p.loop_region {
        let map = |x: Beats| if x >= b { x - d } else { x.min(a) };
        let (s, e) = (map(s), map(e));
        p.loop_region = (e > s).then_some((s, e));
    }
}

/// Makes the meter from `beat` on (until the next change) `meter`, adding a change if needed.
fn meter_from(p: &mut Project, beat: Beats, meter: (u8, u8)) {
    if p.meter_at(beat) == meter {
        return;
    }
    if beat <= CUT_EPS {
        p.time_signature = meter;
    } else {
        p.meter_changes.retain(|c| c.beat != beat);
        let i = p.meter_changes.partition_point(|c| c.beat < beat);
        p.meter_changes.insert(
            i,
            MeterChange {
                beat,
                numerator: meter.0,
                denominator: meter.1,
            },
        );
    }
}

/// Makes the tempo from `beat` on (until the next change) `bpm`, adding a change if needed.
fn tempo_from(p: &mut Project, beat: Beats, bpm: f64) {
    if beat <= CUT_EPS {
        p.tempo_bpm = bpm;
    } else if p.tempo_at(beat) != bpm {
        p.tempo_changes.retain(|c| c.beat != beat);
        let i = p.tempo_changes.partition_point(|c| c.beat < beat);
        p.tempo_changes.insert(i, TempoChange { beat, bpm });
    }
    // A change to the tempo already in force says nothing.
    let mut last = p.tempo_bpm;
    p.tempo_changes.retain(|c| {
        let keep = c.bpm != last;
        last = c.bpm;
        keep
    });
}

/// Longest song a time edit works on, in beats: far past any real song, and small enough that
/// moving by it keeps every beat distinct in f64.
const MAX_SONG_BEATS: Beats = 1e7;

pub(crate) fn check_time(start: Beats, length: Beats) -> Result<(), CommandError> {
    check_span(start, length)?;
    if start + length > MAX_SONG_BEATS {
        return Err(CommandError::Invalid(format!(
            "time edits stay within {MAX_SONG_BEATS} beats"
        )));
    }
    Ok(())
}

/// A command must survive JSON exactly: the action log, the MCP and the HTTP API carry commands
/// as JSON, which has no NaN or infinity (they are written as `null`). One holding such a number
/// would apply here but could not be logged, replayed or sent, so it is refused whatever it is.
fn check_json(cmd: &Command) -> Result<(), CommandError> {
    let back = serde_json::to_value(cmd)
        .ok()
        .and_then(|v| serde_json::from_value::<Command>(v).ok());
    if back.as_ref() == Some(cmd) {
        Ok(())
    } else {
        Err(CommandError::Invalid(
            "numbers must be finite (not NaN or infinity)".into(),
        ))
    }
}

fn check_beat(beat: Beats) -> Result<(), CommandError> {
    if beat.is_finite() && beat >= 0.0 {
        Ok(())
    } else {
        Err(CommandError::Invalid("beat must be >= 0".into()))
    }
}

fn check_finite(v: f32) -> Result<(), CommandError> {
    if v.is_finite() {
        Ok(())
    } else {
        Err(CommandError::Invalid("value must be finite".into()))
    }
}

fn check_span(start: Beats, length: Beats) -> Result<(), CommandError> {
    if start.is_finite() && (start + length).is_finite() && start >= 0.0 && length > 0.0 {
        Ok(())
    } else {
        Err(CommandError::Invalid(
            "start must be >= 0 and length > 0".into(),
        ))
    }
}

/// A clip may only go on a track of its kind: MIDI on instrument tracks, audio on audio tracks.
fn check_fits(p: &mut Project, clip: &Clip, track: Id) -> Result<(), CommandError> {
    let kind = track_mut(p, track)?.kind;
    let (clip_kind, why) = match clip.content {
        ClipContent::Midi { .. } => (
            TrackKind::Instrument,
            "a clip with notes goes on an instrument track",
        ),
        ClipContent::Audio { .. } => (TrackKind::Audio, "an audio clip goes on an audio track"),
    };
    if kind != clip_kind {
        return Err(CommandError::Invalid(why.into()));
    }
    Ok(())
}

fn validate_notes(notes: &[NoteSpec]) -> Result<(), CommandError> {
    for n in notes {
        if n.pitch > 127 {
            return Err(CommandError::Invalid(format!("pitch {} > 127", n.pitch)));
        }
        if !(0.0..=1.0).contains(&n.velocity) {
            return Err(CommandError::Invalid("velocity must be 0..1".into()));
        }
        check_span(n.start, n.length)?;
    }
    Ok(())
}

fn file_stem(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(s, _)| s).to_string()
}

/// A soundbank link's text fields are short, and its ids and file stay inside the library.
fn check_soundbank_link(l: &SoundbankLink) -> Result<(), CommandError> {
    let bad = |what: &str| CommandError::Invalid(format!("soundbank link: {what}"));
    let id_ok = !l.id.is_empty()
        && l.id.len() <= 80
        && l.id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !l.id.starts_with('.');
    if !id_ok {
        return Err(bad("the id must be 1-80 letters, digits, `-`, `_` or `.`"));
    }
    if !matches!(l.format.as_str(), "sf2" | "sfz" | "wav_folder") {
        return Err(bad("the format must be sf2, sfz or wav_folder"));
    }
    if l.file.starts_with('/') || l.file.contains('\\') || l.file.split('/').any(|c| c == "..") {
        return Err(bad("the file must be a relative path inside the bank"));
    }
    if l.licence_id.trim().is_empty() {
        return Err(bad("a licence is required"));
    }
    if l.name.len() > 200 || l.attribution.len() > 2000 || l.source_url.len() > 2000 {
        return Err(bad("a text field is too long"));
    }
    Ok(())
}
