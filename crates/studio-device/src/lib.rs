//! The device interface: what every instrument and effect implements, built-in or hosted.
//!
//! Devices run on the audio thread: `render`/`process` must not allocate, lock or block.
//! Parameters are plain `f32`s in the units their [`ParamInfo`] gives (Hz, dB, ms, 0..1, or an
//! index for a choice), so the UI and the MCP server can show and set them without device code.

pub mod midi_out;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParamInfo {
    /// Stable id used in commands and saved projects, e.g. "cutoff".
    pub id: &'static str,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: Unit,
    /// For [`Unit::Choice`]: the labels of indices 0, 1, ...
    pub choices: &'static [&'static str],
    /// Group shown together in the UI, e.g. "Filter", "Env 1".
    pub group: &'static str,
}

impl ParamInfo {
    pub const fn new(
        id: &'static str,
        name: &'static str,
        min: f32,
        max: f32,
        default: f32,
        unit: Unit,
    ) -> Self {
        Self {
            id,
            name,
            min,
            max,
            default,
            unit,
            choices: &[],
            group: "",
        }
    }

    pub const fn choice(
        id: &'static str,
        name: &'static str,
        choices: &'static [&'static str],
        default: usize,
    ) -> Self {
        Self {
            id,
            name,
            min: 0.0,
            max: (choices.len() - 1) as f32,
            default: default as f32,
            unit: Unit::Choice,
            choices,
            group: "",
        }
    }

    pub const fn group(mut self, group: &'static str) -> Self {
        self.group = group;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    /// 0..1, shown as a percentage.
    Normal,
    Hz,
    Db,
    Ms,
    Seconds,
    Semitones,
    Cents,
    Ratio,
    Bpm,
    Choice,
    Toggle,
    Generic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceRole {
    Instrument,
    Effect,
}

/// Static description of a device type, for the browser, the UI and the MCP server.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceInfo {
    /// Registry key, e.g. "synth.fm4".
    pub kind: &'static str,
    pub name: &'static str,
    pub role: DeviceRole,
    /// Browser category, e.g. "FM", "Analog", "Chip", "Drums", "Reverb", "Modulation".
    pub category: &'static str,
    /// One line on what it is and what it sounds like, for humans and agents choosing a sound.
    pub description: &'static str,
    pub params: &'static [ParamInfo],
}

/// A named set of parameter values that ships with a device.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Preset {
    pub name: &'static str,
    /// Words agents and humans search by: "bass", "pad", "bright", "80s", ...
    pub tags: &'static [&'static str],
    pub params: &'static [(&'static str, f32)],
}

pub trait Instrument: Send {
    fn info(&self) -> &'static DeviceInfo;
    fn set_param(&mut self, id: &str, value: f32);
    /// `velocity` is 0..1.
    fn note_on(&mut self, pitch: u8, velocity: f32);
    fn note_off(&mut self, pitch: u8);
    fn all_notes_off(&mut self);
    /// Adds this block's output into `left`/`right` (both the same length).
    fn render(&mut self, left: &mut [f32], right: &mut [f32]);
    fn presets(&self) -> &'static [Preset] {
        &[]
    }
    /// Sets a string value from the project's `Device::data` (e.g. `"sample"` = a WAV path).
    /// Called off the audio thread, so it may allocate and do I/O; an empty value means unset.
    fn set_data(&mut self, _key: &str, _value: &str) {}
    /// Data the device itself produced and wants kept in `Device::data`, e.g. a hosted plugin's
    /// state after the user tweaked it in its own editor. Only keys whose value changed since
    /// the project last set or read them. Called off the audio thread (before saving); may
    /// allocate.
    fn take_data(&mut self) -> Vec<(String, String)> {
        Vec::new()
    }
    /// How many frames late the output is (a hosted plugin with lookahead), for delay
    /// compensation as with [`Effect::latency`]. May change between blocks.
    fn latency(&self) -> usize {
        0
    }
    /// The pitch wheel's position, -1..1 (0 = centre). The instrument scales it by its own bend
    /// range and applies it to sounding and new notes. Called on the audio thread: must not
    /// allocate, lock or block.
    fn pitch_bend(&mut self, _bend: f32) {}
    /// The mod wheel's position, 0..1 (typically vibrato depth). Called on the audio thread:
    /// must not allocate, lock or block.
    fn mod_wheel(&mut self, _amount: f32) {}
    /// Channel pressure (aftertouch), 0..1. Called on the audio thread: must not allocate, lock
    /// or block.
    fn aftertouch(&mut self, _amount: f32) {}
    /// A MIDI control change, `value` 0..1 (CC1 arrives as [`Instrument::mod_wheel`] instead).
    /// Called on the audio thread: must not allocate, lock or block.
    fn control_change(&mut self, _number: u8, _value: f32) {}
    /// The song's tempo at the block about to render, for tempo-synced arpeggiators and LFOs.
    /// Called on the audio thread whenever it changes: must not allocate, lock or block.
    fn set_tempo(&mut self, _bpm: f32) {}
    /// Where the transport is, in beats, at the start of the block about to render: `Some`
    /// before every block while the transport plays, `None` before every block while it is
    /// stopped. For built-in step sequencers and beat-locked arpeggiators. The engine may split
    /// a block into several `render` calls (at note events); the position is that of the first,
    /// so the instrument advances its own count by the frames it renders, at the tempo from
    /// [`Instrument::set_tempo`]. Called on the audio thread: must not allocate, lock or block.
    fn set_position(&mut self, _beats: Option<f64>) {}
    /// Whether it makes sound on its own while the transport plays, with no notes from clips (a
    /// built-in pattern sequencer): the engine then never puts its track to sleep while playing.
    /// Called on the audio thread: must not allocate, lock or block.
    fn sequences(&self) -> bool {
        false
    }
    /// A live performance cap on the voices sounding at once: `Some(n)` caps them at `n`, `None`
    /// is the device's own maximum. Returns `true` when the device steals its own voices (the
    /// oldest goes when a new note needs one); `false` leaves the cap to the engine, which
    /// releases the oldest held note instead. Called on the audio thread when the profile
    /// changes: must not allocate, lock or block.
    fn set_voice_limit(&mut self, _limit: Option<usize>) -> bool {
        false
    }
}

pub trait Effect: Send {
    fn info(&self) -> &'static DeviceInfo;
    fn set_param(&mut self, id: &str, value: f32);
    /// Processes the block in place.
    fn process(&mut self, left: &mut [f32], right: &mut [f32]);
    /// Whether this effect listens to an external key (sidechain) signal through
    /// [`Effect::process_sidechain`]: compressors, gates, duckers.
    fn accepts_sidechain(&self) -> bool {
        false
    }
    /// Processes the block in place, detecting on `key_left`/`key_right` (another track's
    /// signal, the same length as the block) instead of the input. Called instead of
    /// [`Effect::process`] when the device has a sidechain source; effects that do not listen to
    /// a key ignore it. Same rules as `process`: no allocation, locks or blocking.
    fn process_sidechain(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        _key_left: &[f32],
        _key_right: &[f32],
    ) {
        self.process(left, right);
    }
    /// Clears delay lines and other state (on transport stop / seek).
    fn reset(&mut self);
    /// Samples of latency it adds, for delay compensation.
    fn latency(&self) -> usize {
        0
    }
    /// The project tempo, for tempo-synced effects (delays, LFOs). Called by the engine before
    /// processing whenever the tempo changes, and once after the effect is created. Must not
    /// allocate (it may be called on the audio thread).
    fn set_tempo(&mut self, _bpm: f32) {}
    /// Where the transport is, in beats, at the start of the block about to be processed.
    /// Called before every block while the transport plays (not while it is stopped), so
    /// tempo-synced LFOs can lock their phase to the beat and stay on it after a seek or a loop.
    /// Must not allocate, lock or block.
    fn set_position(&mut self, _beats: f64) {}
    fn presets(&self) -> &'static [Preset] {
        &[]
    }
    /// How far it is turning the signal down right now, in dB (0 = not at all): what a
    /// dynamics processor's gain-reduction meter shows. Read on the audio thread after each
    /// block, so it must not allocate or lock.
    fn gain_reduction_db(&self) -> f32 {
        0.0
    }
    /// As [`Instrument::set_data`].
    fn set_data(&mut self, _key: &str, _value: &str) {}
    /// As [`Instrument::take_data`].
    fn take_data(&mut self) -> Vec<(String, String)> {
        Vec::new()
    }
    /// A live performance cap on the oversampling (1, 2 or 4): the device runs at its own
    /// setting or at `cap`, whichever is lower. Changes the latency, which delay compensation
    /// follows. Called on the audio thread when the profile changes: must not allocate, lock or
    /// block.
    fn set_oversampling_cap(&mut self, _cap: Option<usize>) {}
    /// Whether the noise the device makes on its own (tape hiss, chorus noise, lofi crackle)
    /// runs. `false` fades it out, for the transport stopped. Called on the audio thread when
    /// it changes: must not allocate, lock or block.
    fn set_noise_gate(&mut self, _on: bool) {}
}

/// Default value of a parameter, by id.
pub fn default_of(info: &DeviceInfo, id: &str) -> Option<f32> {
    info.params.iter().find(|p| p.id == id).map(|p| p.default)
}

/// MIDI note number to frequency (A4 = 69 = 440 Hz).
pub fn midi_to_hz(pitch: f32) -> f32 {
    440.0 * 2f32.powf((pitch - 69.0) / 12.0)
}

pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}
