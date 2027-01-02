//! The project document: everything that is saved, edited by commands and rendered by the engine.

pub use crate::audio_clip::AudioClipProps;
pub use crate::comp::CompSegment;
pub use crate::controllers::{ControlPoint, Controller, ControllerLane};
pub use crate::live::{
    AudioTake, ClickOutput, ClickSound, MappingTarget, Metronome, MidiMapping, RecordMode, Take,
};
use crate::warp::Warp;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Stable id of a track, clip, note or device. Allocated by [`Project::alloc_id`], never reused.
pub type Id = u64;

/// Musical time in beats (quarter notes).
pub type Beats = f64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub tempo_bpm: f64,
    pub time_signature: (u8, u8),
    pub tracks: Vec<Track>,
    pub clips: Vec<Clip>,
    pub master: Bus,
    /// Loop region of the transport, if enabled.
    pub loop_region: Option<(Beats, Beats)>,
    /// Arrangement markers, sorted by beat. Each one starts a section that runs to the next.
    #[serde(default)]
    pub markers: Vec<Marker>,
    /// Tempo changes after the start, sorted by beat, all after beat 0. `tempo_bpm` is the
    /// tempo at the start; each change holds until the next.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tempo_changes: Vec<TempoChange>,
    /// Automation lanes: values that change over the arrangement (at most one lane per target).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automation: Vec<AutomationLane>,
    /// The master's automation mode (its volume lane and the master chain's device lanes).
    #[serde(default, skip_serializing_if = "AutomationMode::is_read")]
    pub master_automation_mode: AutomationMode,
    pub next_id: Id,
    /// Controller mappings made by MIDI learn.
    #[serde(default)]
    pub midi_mappings: Vec<MidiMapping>,
    #[serde(default)]
    pub metronome: Metronome,
    /// The mixer's pan law, for every track's pan knob.
    #[serde(default, skip_serializing_if = "is_default_law")]
    pub pan_law: PanLaw,
    /// Time signature changes after the start, sorted by beat, all after beat 0.
    /// `time_signature` is the meter at the start; each change holds until the next.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meter_changes: Vec<MeterChange>,
    /// Credits and notes about the song (not used for sound).
    #[serde(default, skip_serializing_if = "ProjectInfo::is_empty")]
    pub info: ProjectInfo,
    /// VCA faders: each moves the level of the tracks assigned to it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vcas: Vec<Vca>,
    /// Mixer scenes: snapshots of the console to recall.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scenes: Vec<MixerScene>,
    /// Soundbanks of the soundbank library this project uses, by id. A device plays one through
    /// its data (`soundbank:<id>/<file>`); the link keeps what is needed to find the bank again
    /// (its source, hash, licence and attribution) when this machine's library lacks it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub soundbanks: Vec<SoundbankLink>,
}

/// A soundbank a project links to: see [`Project::soundbanks`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundbankLink {
    /// The library entry's id.
    pub id: String,
    pub name: String,
    /// `sf2`, `sfz` or `wav_folder`.
    pub format: String,
    /// The bank's main file (or folder) inside its library folder, `/`-separated.
    pub file: String,
    /// Where the bank can be fetched again; empty for a bank linked from the user's disk.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sha256: String,
    #[serde(default, skip_serializing_if = "no_bytes")]
    pub size_bytes: u64,
    /// Licence id (SPDX where there is one), name and page.
    pub licence_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub licence_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub licence_url: String,
    /// The credit the licence asks for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub attribution: String,
}

fn no_bytes(n: &u64) -> bool {
    *n == 0
}

/// A mixer scene: every strip's settings (not its effects) at one moment, recalled in one step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixerScene {
    pub id: Id,
    pub name: String,
    pub master_db: f32,
    pub strips: Vec<SceneStrip>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vcas: Vec<SceneVca>,
}

/// One track's strip in a [`MixerScene`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneStrip {
    pub track: Id,
    pub volume_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    #[serde(default)]
    pub trim_db: f32,
    #[serde(default)]
    pub phase_invert: bool,
    #[serde(default = "unity")]
    pub width: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<Send>,
}

/// One VCA fader in a [`MixerScene`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneVca {
    pub vca: Id,
    pub volume_db: f32,
    pub mute: bool,
}

/// What the human says about the song: credits, its key and genre, free notes and tags. The
/// studio never reads these for sound; bounces and lists show them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectInfo {
    pub artist: String,
    pub genre: String,
    /// As the human writes it, e.g. "F minor".
    pub key: String,
    /// Free text: ideas, lyrics, to-dos.
    pub notes: String,
    pub tags: Vec<String>,
}

impl ProjectInfo {
    /// Longest notes kept, in bytes.
    pub const MAX_NOTES: usize = 64 * 1024;
    /// Longest artist, genre or key, in characters.
    pub const MAX_FIELD: usize = 200;
    /// Most tags kept.
    pub const MAX_TAGS: usize = 32;

    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

/// A VCA fader: it adds its level to every track assigned to it (and its mute mutes them)
/// without moving their own faders, so their balance stays as it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vca {
    pub id: Id,
    pub name: String,
    pub color: String,
    pub volume_db: f32,
    #[serde(default)]
    pub mute: bool,
}

fn is_default_law(law: &PanLaw) -> bool {
    *law == PanLaw::default()
}

impl Default for Project {
    fn default() -> Self {
        Self {
            name: "Untitled".into(),
            tempo_bpm: 120.0,
            time_signature: (4, 4),
            tracks: Vec::new(),
            clips: Vec::new(),
            master: Bus::default(),
            loop_region: None,
            markers: Vec::new(),
            tempo_changes: Vec::new(),
            automation: Vec::new(),
            master_automation_mode: AutomationMode::Read,
            next_id: 1,
            midi_mappings: Vec::new(),
            metronome: Metronome::default(),
            pan_law: PanLaw::default(),
            meter_changes: Vec::new(),
            info: ProjectInfo::default(),
            vcas: Vec::new(),
            scenes: Vec::new(),
            soundbanks: Vec::new(),
        }
    }
}

impl Project {
    pub fn alloc_id(&mut self) -> Id {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn track(&self, id: Id) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: Id) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    pub fn vca(&self, id: Id) -> Option<&Vca> {
        self.vcas.iter().find(|v| v.id == id)
    }

    /// The level a track's VCA adds to its fader (0 dB without one), and whether it mutes it.
    pub fn vca_gain(&self, track: &Track) -> (f32, bool) {
        match track.vca.and_then(|v| self.vca(v)) {
            Some(v) => (v.volume_db, v.mute),
            None => (0.0, false),
        }
    }

    pub fn clip(&self, id: Id) -> Option<&Clip> {
        self.clips.iter().find(|c| c.id == id)
    }

    pub fn clip_mut(&mut self, id: Id) -> Option<&mut Clip> {
        self.clips.iter_mut().find(|c| c.id == id)
    }

    /// Finds a device anywhere: a track's instrument, a track's effect chain or the master chain.
    pub fn device_mut(&mut self, id: Id) -> Option<&mut Device> {
        for t in &mut self.tracks {
            if let Some(d) = t.instrument.as_mut().filter(|d| d.id == id) {
                return Some(d);
            }
            if let Some(d) = t.bus.effects.iter_mut().find(|d| d.id == id) {
                return Some(d);
            }
        }
        self.master.effects.iter_mut().find(|d| d.id == id)
    }

    pub fn device(&self, id: Id) -> Option<&Device> {
        for t in &self.tracks {
            if let Some(d) = t.instrument.as_ref().filter(|d| d.id == id) {
                return Some(d);
            }
            if let Some(d) = t.bus.effects.iter().find(|d| d.id == id) {
                return Some(d);
            }
        }
        self.master.effects.iter().find(|d| d.id == id)
    }

    /// Length of the arrangement in beats: the end of the last clip.
    pub fn length_beats(&self) -> Beats {
        self.clips
            .iter()
            .map(|c| c.start + c.length)
            .fold(0.0, f64::max)
    }

    /// Where the song ends: the end of the last clip rounded up to the end of its bar, through
    /// the meter changes. 0 for an empty arrangement. Does not allocate (the audio thread asks).
    pub fn song_end_beats(&self) -> Beats {
        let end = self.length_beats();
        if !(end > 0.0) {
            return 0.0;
        }
        let mut runs = self.meter_runs().peekable();
        while let Some((at, len)) = runs.next() {
            let next = runs.peek().map(|&(next, _)| next);
            if next.is_some_and(|next| end >= next) {
                continue;
            }
            let bars = ((end - at) / len - 1e-9).ceil().max(0.0);
            // A meter change inside the last bar starts a new bar where it is.
            return next.map_or(at + bars * len, |next| (at + bars * len).min(next));
        }
        end
    }

    pub fn marker(&self, id: Id) -> Option<&Marker> {
        self.markers.iter().find(|m| m.id == id)
    }

    /// The section a marker starts: from its beat to the next marker's (`None`: to the end).
    pub fn section(&self, marker: Id) -> Option<(Beats, Option<Beats>)> {
        let i = self.markers.iter().position(|m| m.id == marker)?;
        Some((
            self.markers[i].beat,
            self.markers.get(i + 1).map(|m| m.beat),
        ))
    }

    pub fn automation_lane(&self, id: Id) -> Option<&AutomationLane> {
        self.automation.iter().find(|l| l.id == id)
    }

    /// The lane that automates `target`, if there is one.
    pub fn lane_for(&self, target: &AutomationTarget) -> Option<&AutomationLane> {
        self.automation.iter().find(|l| &l.target == target)
    }

    /// The automation mode of the channel `target` belongs to: its track's, or the master's for
    /// the master volume and the master chain's devices (a device found nowhere: `Read`).
    pub fn automation_mode_for(&self, target: &AutomationTarget) -> AutomationMode {
        match target {
            AutomationTarget::TrackVolume { track }
            | AutomationTarget::TrackPan { track }
            | AutomationTarget::SendLevel { track, .. } => self
                .track(*track)
                .map_or(AutomationMode::Read, |t| t.automation_mode),
            AutomationTarget::MasterVolume => self.master_automation_mode,
            AutomationTarget::DeviceParam { device, .. } => {
                let on_track = |t: &&Track| {
                    t.instrument.as_ref().is_some_and(|d| d.id == *device)
                        || t.bus.effects.iter().any(|d| d.id == *device)
                };
                match self.tracks.iter().find(on_track) {
                    Some(t) => t.automation_mode,
                    None if self.master.effects.iter().any(|d| d.id == *device) => {
                        self.master_automation_mode
                    }
                    None => AutomationMode::Read,
                }
            }
        }
    }

    /// The groups a track sits in, innermost first (stops at a missing or repeated group).
    pub fn ancestors(&self, track: Id) -> Vec<Id> {
        let mut out = Vec::new();
        let mut cur = self.track(track).and_then(|t| t.group);
        while let Some(g) = cur {
            if g == track || out.contains(&g) {
                break;
            }
            out.push(g);
            cur = self.track(g).and_then(|t| t.group);
        }
        out
    }

    /// The tempo at `beat`, following the tempo changes.
    /// The time signature in force at `beat`.
    pub fn meter_at(&self, beat: Beats) -> (u8, u8) {
        self.meter_changes
            .iter()
            .take_while(|c| c.beat <= beat)
            .last()
            .map_or(self.time_signature, |c| (c.numerator, c.denominator))
    }

    /// The bars of the song as (start beat, beats per bar) runs: the start meter from 0, then
    /// each meter change. A change that falls inside a bar starts a new bar where it is.
    fn meter_runs(&self) -> impl Iterator<Item = (Beats, f64)> + '_ {
        let len = |(n, d): (u8, u8)| (n.max(1) as f64 * 4.0 / d.max(1) as f64).max(1e-6);
        std::iter::once((0.0, len(self.time_signature))).chain(
            self.meter_changes
                .iter()
                .map(move |c| (c.beat, len((c.numerator, c.denominator)))),
        )
    }

    /// The beat where 1-based `bar` starts, through the meter changes.
    pub fn bar_start(&self, bar: u32) -> Beats {
        let mut first_bar = 1u32;
        let mut start = 0.0;
        let runs: Vec<(Beats, f64)> = self.meter_runs().collect();
        for (i, &(at, len)) in runs.iter().enumerate() {
            let bars = match runs.get(i + 1) {
                Some(&(next, _)) => ((next - at) / len - 1e-9).ceil().max(0.0) as u32,
                None => u32::MAX,
            };
            if bar < first_bar.saturating_add(bars) {
                return at + (bar.saturating_sub(first_bar)) as f64 * len;
            }
            first_bar = first_bar.saturating_add(bars);
            start = at;
        }
        start
    }

    /// The 1-based bar `beat` falls in, and the beat it is into that bar.
    pub fn bar_at(&self, beat: Beats) -> (u32, Beats) {
        let mut first_bar = 1u32;
        let runs: Vec<(Beats, f64)> = self.meter_runs().collect();
        for (i, &(at, len)) in runs.iter().enumerate() {
            match runs.get(i + 1) {
                Some(&(next, _)) if beat >= next => {
                    first_bar += ((next - at) / len - 1e-9).ceil().max(0.0) as u32;
                }
                _ => {
                    let into = (beat - at).max(0.0);
                    let n = (into / len + 1e-9).floor();
                    return (first_bar + n as u32, (into - n * len).max(0.0));
                }
            }
        }
        (first_bar, 0.0)
    }

    pub fn tempo_at(&self, beat: Beats) -> f64 {
        let i = self.tempo_changes.partition_point(|c| c.beat <= beat);
        match i {
            0 => self.tempo_bpm,
            i => self.tempo_changes[i - 1].bpm,
        }
    }

    /// The first tempo change strictly after `beat`.
    pub fn next_tempo_change(&self, beat: Beats) -> Option<Beats> {
        let i = self.tempo_changes.partition_point(|c| c.beat <= beat);
        self.tempo_changes.get(i).map(|c| c.beat)
    }

    /// Seconds from the start of the arrangement to `beats`, following the tempo changes.
    /// Negative beats run at the starting tempo.
    pub fn beats_to_seconds(&self, beats: Beats) -> f64 {
        let mut seconds = 0.0;
        let (mut at, mut bpm) = (0.0, self.tempo_bpm);
        for c in &self.tempo_changes {
            if c.beat >= beats {
                break;
            }
            seconds += (c.beat - at) * 60.0 / bpm;
            (at, bpm) = (c.beat, c.bpm);
        }
        seconds + (beats - at) * 60.0 / bpm
    }

    /// How many beats `seconds` of sound take up from `start`, in the tempo there.
    pub fn beats_for(&self, start: Beats, seconds: f64) -> Beats {
        self.seconds_to_beats(self.beats_to_seconds(start) + seconds) - start
    }

    /// The beat reached `seconds` after the start: the inverse of [`Project::beats_to_seconds`].
    pub fn seconds_to_beats(&self, seconds: f64) -> Beats {
        let (mut at, mut bpm, mut elapsed) = (0.0, self.tempo_bpm, 0.0);
        for c in &self.tempo_changes {
            let span = (c.beat - at) * 60.0 / bpm;
            if elapsed + span > seconds {
                break;
            }
            elapsed += span;
            (at, bpm) = (c.beat, c.bpm);
        }
        at + (seconds - elapsed) * bpm / 60.0
    }
}

/// From `beat` on, the tempo is `bpm` (until the next change).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TempoChange {
    pub beat: Beats,
    pub bpm: f64,
}

/// From `beat` on, the meter is `numerator`/`denominator` (until the next change).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MeterChange {
    pub beat: Beats,
    pub numerator: u8,
    pub denominator: u8,
}

/// A named point in the arrangement ("Intro", "Drop"): a locator and the start of a section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub id: Id,
    pub beat: Beats,
    pub name: String,
    /// Hex colour for the UI; empty means the theme's marker colour.
    #[serde(default)]
    pub color: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    /// Plays MIDI clips through its instrument.
    Instrument,
    /// Plays audio clips.
    Audio,
    /// A return bus: no clips or instrument; it plays what other tracks send it, through its own
    /// effect chain and fader, into the master.
    Return,
    /// A folder: holds no clips or instrument; the tracks in it are mixed through its bus
    /// (effects, fader, pan, mute, solo) before the master.
    Group,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: Id,
    pub name: String,
    pub kind: TrackKind,
    /// Hex colour for the UI, e.g. "#e0a030".
    pub color: String,
    pub instrument: Option<Device>,
    pub bus: Bus,
    pub mute: bool,
    pub solo: bool,
    pub armed: bool,
    /// The group track this one sits in: its sound goes through that group's bus. Groups nest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Id>,
    /// Set while the track is frozen: it plays this pre-rendered audio (its instrument, clips
    /// and effects, before the fader) from the start of the arrangement instead of running its
    /// devices. Path like an audio clip's source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<String>,
    /// Sends to return or group tracks, at most one per target. Return tracks do not send.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<Send>,
    /// Solo safe: another track's solo never silences this one (a reverb return, a click).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub solo_safe: bool,
    /// The fader link group it is in (0-25, shown as A-Z): moving one fader of the group moves
    /// the others by as much, and mute and solo follow each other. The mixer does this as one
    /// batch of commands; the engine knows nothing of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<u8>,
    /// The VCA fader it is assigned to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vca: Option<Id>,
    /// The icon the mixer and playlist show for it, by name ("kick", "bass", "vocal", ...);
    /// none means the UI picks one from the track's kind and instrument.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// How the track's lanes (its volume, pan and its devices' params) play and record.
    #[serde(default, skip_serializing_if = "AutomationMode::is_read")]
    pub automation_mode: AutomationMode,
}

/// A send from a track to a return track or a group (bus) track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Send {
    /// The return or group track it feeds.
    pub target: Id,
    pub level_db: f32,
    /// Taps the signal after the effects but before the track's fader and pan; otherwise after.
    pub pre_fader: bool,
}

/// A mixer channel strip: input trim and polarity, an effect chain, then stereo width, pan
/// and the fader.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bus {
    pub volume_db: f32,
    /// -1 (left) to 1 (right).
    pub pan: f32,
    pub effects: Vec<Device>,
    /// Input gain before the effect chain, in dB (-24..+24).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub trim_db: f32,
    /// Polarity of the input flipped (both channels), before the effect chain.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub phase_invert: bool,
    /// Stereo width after the effect chain, before pan: 0 is mono, 1 as is, 2 twice as wide.
    #[serde(default = "unity", skip_serializing_if = "is_unity")]
    pub width: f32,
    /// Sums the channel to mono after its width, before its pan (on the master: after its
    /// effects, the whole mix in mono).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mono: bool,
    /// Nudges the channel in time, in milliseconds (-100..100): later when positive, earlier
    /// when negative (everything else is held back by delay compensation to make room).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub delay_ms: f32,
}

fn unity() -> f32 {
    1.0
}

fn is_unity(v: &f32) -> bool {
    *v == 1.0
}

/// The furthest a track delay nudges a channel, either way, in milliseconds.
pub const MAX_TRACK_DELAY_MS: f32 = 100.0;

impl Default for Bus {
    fn default() -> Self {
        Self {
            volume_db: 0.0,
            pan: 0.0,
            effects: Vec::new(),
            trim_db: 0.0,
            phase_invert: false,
            width: 1.0,
            mono: false,
            delay_ms: 0.0,
        }
    }
}

/// How a pan knob shares a channel between left and right, as consoles offer it. The name is
/// the level of a centred signal on each side, relative to a hard-panned one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanLaw {
    /// Constant power with the centre at unity (hard left or right is +3 dB).
    #[default]
    Compensated,
    /// Constant power: the centre is -3 dB, hard left or right is unity.
    Minus3,
    /// Between constant power and linear: the centre is -4.5 dB.
    Minus4_5,
    /// Linear: the centre is -6 dB, so a centred mono signal sums to unity in mono.
    Minus6,
    /// A balance control: the centre is unity on both sides, turning one way only turns the
    /// other side down (for stereo sources).
    Balance,
}

/// An instrument or effect instance. `kind` names the device type in the device registry
/// (e.g. `synth.fm4`, `fx.chorus`, later `clap:<id>` / `vst3:<id>`); `params` holds only the
/// values that differ from the device's defaults. `data` holds string values a device needs
/// that are not numbers (a sampler's sample path, a plugin's state blob).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: Id,
    pub kind: String,
    pub name: String,
    pub params: BTreeMap<String, f32>,
    #[serde(default)]
    pub data: BTreeMap<String, String>,
    pub bypass: bool,
    /// For an effect: the track whose signal keys it (its sidechain), taken after that track's
    /// effects and before its fader. `None` means the effect listens to its own input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidechain: Option<Id>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: Id,
    pub track: Id,
    pub name: String,
    pub start: Beats,
    pub length: Beats,
    pub content: ClipContent,
    /// The passes of a loop recording; `content` is the working copy of `active_take`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<Take>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_take: Option<Id>,
    /// The link group of a linked clip: clips with the same link share their content, so an
    /// edit to one is an edit to all (see [`crate::links`]). `None`: the clip is unique.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Id>,
    /// A MIDI clip's controller curves (pitch bend, aftertouch, CCs), one lane per controller.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controllers: Vec<ControllerLane>,
    /// Clip envelopes: automation that belongs to the clip and plays while it does, at most
    /// one per target. Targets are the clip's own track (volume, pan) or that track's devices.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub envelopes: Vec<ClipEnvelope>,
}

impl Clip {
    /// The clip's envelope for `target`, if it has one.
    pub fn envelope(&self, target: &AutomationTarget) -> Option<&ClipEnvelope> {
        self.envelopes.iter().find(|e| &e.target == target)
    }
}

/// Automation carried by a clip (like a lane, but it moves, copies and cuts with the clip and
/// plays only while the transport is inside the clip).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipEnvelope {
    /// The clip's own track's volume or pan, or a param of one of that track's devices.
    pub target: AutomationTarget,
    /// Sorted by beat, relative to the clip's start (0 is the clip's first beat). The value
    /// holds before the first point and after the last, like a lane's.
    pub points: Vec<AutomationPoint>,
    pub mode: ClipEnvelopeMode,
}

/// How a clip envelope combines with what the target would play without it (its arrangement
/// lane, else its own manual value).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipEnvelopeMode {
    /// The envelope's value replaces the lane or manual value while the clip plays.
    #[default]
    Absolute,
    /// The envelope's value (in the target's units: dB, pan, the param's own units) is added
    /// to the lane or manual value; the sum is kept in the target's range.
    #[serde(alias = "relative")]
    Modulate,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClipContent {
    Midi {
        notes: Vec<Note>,
    },
    Audio {
        /// Path of the sample, relative to the project's folder or absolute.
        source: String,
        /// Where in the sample playback starts, in seconds.
        offset_seconds: f64,
        gain_db: f32,
        /// Linear fade-in from the clip's start, in beats (0 = none).
        #[serde(default)]
        fade_in_beats: Beats,
        /// Linear fade-out to the clip's end, in beats (0 = none).
        #[serde(default)]
        fade_out_beats: Beats,
        /// Fade curves, reverse, normalize, DC removal and the gain envelope.
        #[serde(default, skip_serializing_if = "AudioClipProps::is_default")]
        props: AudioClipProps,
        /// Tempo-following, warp markers and pitch (see [`crate::warp`]).
        #[serde(default, skip_serializing_if = "Warp::is_plain")]
        warp: Warp,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: Id,
    /// MIDI note number, 60 = C4.
    pub pitch: u8,
    /// Start relative to the clip's start.
    pub start: Beats,
    pub length: Beats,
    /// 0 to 1.
    pub velocity: f32,
    /// A muted note stays in the clip (drawn hollow in the piano roll) but does not play.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
}

/// A value that changes over the arrangement: breakpoints for one target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutomationLane {
    pub id: Id,
    pub target: AutomationTarget,
    /// Sorted by beat. Before the first point the lane holds its value, likewise after the last.
    pub points: Vec<AutomationPoint>,
    /// A disabled lane keeps its points but the target plays its own (manual) value.
    pub enabled: bool,
}

/// How a channel's automation plays and records, like the modes of a console. Every mode but
/// `Off` and `Trim` plays the lanes as written; the recording modes differ only in what the
/// control side records while the transport runs (each recorded pass is one
/// [`crate::Command::WriteAutomation`] made there; the engine only plays):
/// - `Touch`: writes while a control is held, then returns to the lane's values;
/// - `Latch`: writes from the first touch and keeps the last value until the transport stops;
/// - `Write`: writes the controls' values over the whole pass, touched or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationMode {
    /// The lanes do not play: the channel's volume, pan and device params are its manual ones.
    Off,
    /// The lanes play.
    #[default]
    Read,
    Touch,
    Latch,
    Write,
    /// The volume lane plays relative to the fader: gain in dB is the fader's `volume_db` plus
    /// the lane's value (0 = no change), so moving the fader rides the whole automated move.
    /// Pan and device lanes play as in `Read`.
    Trim,
}

impl AutomationMode {
    pub fn is_read(&self) -> bool {
        *self == AutomationMode::Read
    }

    /// Whether the channel's lanes play at all.
    pub fn plays(self) -> bool {
        self != AutomationMode::Off
    }
}

/// What a lane automates.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AutomationTarget {
    /// In dB, like `Bus::volume_db`.
    TrackVolume { track: Id },
    /// -1 (left) to 1 (right).
    TrackPan { track: Id },
    /// In dB.
    MasterVolume,
    /// In the parameter's own range (its `ParamInfo` min..max).
    DeviceParam { device: Id, param: String },
    /// The level in dB of the send from `track` to the return track `target`, like
    /// `Send::level_db`. Follows `track`'s automation mode.
    SendLevel { track: Id, target: Id },
}

/// A breakpoint: the target's value at a beat, in the target's own units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutomationPoint {
    pub beat: Beats,
    pub value: f32,
    /// Shape of the segment to the next point: 0 is a straight line, towards 1 it starts slow
    /// and ends fast, towards -1 the other way round.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub curve: f32,
    /// How the segment to the next point moves; `curve` is its tension.
    #[serde(default, skip_serializing_if = "CurveShape::is_linear")]
    pub shape: CurveShape,
}

/// The shape of an automation segment, from its point to the next. Every shape takes the
/// point's `curve` (-1..1) as its tension; 0 is each shape's plain form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveShape {
    /// A straight line; tension bends it (towards 1 slow then fast, towards -1 the reverse).
    #[default]
    Linear,
    /// Moves like a gain change or a filter sweep by ear: fast at first, then settling (a
    /// rise slows towards its end, a fall slows towards its end). Tension steepens it.
    Exponential,
    /// Eases out of the point and into the next. Tension sharpens the middle.
    SCurve,
    /// Holds the point's value until the next point, then jumps.
    Step,
    /// A cubic Bezier ease: at 0 a straight line, towards 1 an ease in and out, towards -1 fast
    /// at both ends and slow through the middle.
    Bezier,
}

impl CurveShape {
    pub fn is_linear(&self) -> bool {
        *self == CurveShape::Linear
    }

    /// Where `t` (0..1 through a segment) sits between its two values (0..1), for a segment of
    /// this shape with tension `curve` (-1..1). The engine plays exactly this.
    pub fn ease(self, curve: f32, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => {
                if curve == 0.0 {
                    t
                } else {
                    // 4^curve: 1 is a straight line, above 1 starts slow, below 1 starts fast.
                    t.powf(4f32.powf(curve))
                }
            }
            Self::Exponential => {
                // 1 - e^(-k t), normalised: k from 2 (gentle) to 10 (steep), 5 at no tension.
                let k = 5.0 * 2f32.powf(curve);
                (1.0 - (-k * t).exp()) / (1.0 - (-k).exp())
            }
            Self::SCurve => {
                // t^p / (t^p + (1-t)^p): p = 2 is a smooth ease, higher is sharper.
                let p = 2.0 * 2f32.powf(curve);
                let (a, b) = (t.powf(p), (1.0 - t).powf(p));
                if a + b == 0.0 {
                    t
                } else {
                    a / (a + b)
                }
            }
            Self::Step => 0.0,
            Self::Bezier => {
                // A 1-D cubic Bezier from 0 to 1 with handles c1, c2 (1/3, 2/3 is a line).
                let c1 = (1.0 - curve) / 3.0;
                let c2 = (2.0 + curve) / 3.0;
                let u = 1.0 - t;
                3.0 * u * u * t * c1 + 3.0 * u * t * t * c2 + t * t * t
            }
        }
    }
}

/// A lane's value at `beat` (points sorted by beat, at least one): held before the first point
/// and after the last, shaped between.
pub fn automation_value(points: &[AutomationPoint], beat: Beats) -> f32 {
    let i = points.partition_point(|q| q.beat <= beat);
    match i {
        0 => points[0].value,
        i if i == points.len() => points[i - 1].value,
        i => {
            let (a, b) = (&points[i - 1], &points[i]);
            let t = ((beat - a.beat) / (b.beat - a.beat)).clamp(0.0, 1.0) as f32;
            a.value + (b.value - a.value) * a.shape.ease(a.curve, t)
        }
    }
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}
