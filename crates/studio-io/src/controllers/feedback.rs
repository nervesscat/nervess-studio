//! Controller feedback for script controllers: what the lights and motorised faders should
//! show now. The studio sends only what changed (see [`Feedback`]).

use super::profile::{Button, ControllerProfile, StripButton};
use super::surface::Focus;
use crate::learn;
use crate::midi::MidiPortInfo;
use std::collections::HashMap;
use studio_core::Project;

/// The transport, as the lights show it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TransportLights {
    pub playing: bool,
    pub recording: bool,
}

/// Every message that sets a light or a fader to what it should show now.
pub fn state(
    profile: &ControllerProfile,
    focus: &Focus,
    project: &Project,
    lights: TransportLights,
) -> Vec<[u8; 3]> {
    let mut out = Vec::new();
    if profile.leds {
        let on = |b: Button| match b {
            Button::Play => lights.playing,
            Button::Stop => !lights.playing,
            Button::Record => lights.recording,
            Button::Loop => project.loop_region.is_some(),
            Button::Metronome => project.metronome.enabled,
            _ => false,
        };
        for &b in profile.buttons.keys() {
            out.extend(profile.led(b, on(b)));
        }
        for row in [
            StripButton::Solo,
            StripButton::Mute,
            StripButton::Arm,
            StripButton::Select,
        ] {
            let count = match row {
                StripButton::Solo => &profile.solo,
                StripButton::Mute => &profile.mute,
                StripButton::Arm => &profile.arm,
                StripButton::Select => &profile.select,
            }
            .as_ref()
            .map_or(0, |b| b.cc.len());
            for i in 0..count {
                let lit = project
                    .tracks
                    .get(focus.bank + i)
                    .is_some_and(|t| match row {
                        StripButton::Solo => t.solo,
                        StripButton::Mute => t.mute,
                        StripButton::Arm => t.armed,
                        StripButton::Select => focus.track == Some(t.id),
                    });
                out.extend(profile.strip_led(row, i, lit));
            }
        }
    }
    if profile.motorized {
        if let Some(f) = &profile.faders {
            let ch = f.channel.map_or(0, |c| c.saturating_sub(1)) & 0x0f;
            let master = f.cc.len() == 9;
            for (i, &cc) in f.cc.iter().enumerate() {
                let db = if master && i == 8 {
                    Some(project.master.volume_db)
                } else {
                    project.tracks.get(focus.bank + i).map(|t| t.bus.volume_db)
                };
                let pos = db.map_or(0.0, learn::db_to_fader);
                out.push([0xb0 | ch, cc & 0x7f, (pos * 127.0).round() as u8]);
            }
        }
    }
    out
}

/// What was last sent to one controller, so only changes go out.
#[derive(Debug, Clone, Default)]
pub struct Feedback {
    last: HashMap<(u8, u8), u8>,
}

impl Feedback {
    /// The messages in `now` that differ from what the controller shows.
    pub fn changes(&mut self, now: Vec<[u8; 3]>) -> Vec<[u8; 3]> {
        now.into_iter()
            .filter(|m| self.last.insert((m[0], m[1]), m[2]) != Some(m[2]))
            .collect()
    }

    /// Forget what was sent (a controller reconnected): everything goes out again.
    pub fn clear(&mut self) {
        self.last.clear();
    }
}

/// The output that goes back to the controller on input port `input`: the output with the same
/// name, else one whose name is the input's with "In"/"Out" swapped. Returns the output's id.
pub fn matching_output(input: &str, outputs: &[MidiPortInfo]) -> Option<String> {
    if let Some(o) = outputs.iter().find(|o| o.name == input) {
        return Some(o.id.clone());
    }
    let stem = |s: &str| -> String {
        let lower = s.trim().to_lowercase();
        for suffix in [" in", " input", " out", " output"] {
            if let Some(cut) = lower.strip_suffix(suffix) {
                return cut.to_string();
            }
        }
        lower
    };
    let want = stem(input);
    outputs
        .iter()
        .find(|o| stem(&o.name) == want)
        .map(|o| o.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_find_their_outputs_by_name() {
        let outs: Vec<MidiPortInfo> = ["nanoKONTROL2 MIDI 1", "X-Touch MIDI Out", "Other"]
            .map(|n| MidiPortInfo {
                id: format!("id:{n}"),
                name: n.into(),
            })
            .to_vec();
        assert_eq!(
            matching_output("nanoKONTROL2 MIDI 1", &outs).as_deref(),
            Some("id:nanoKONTROL2 MIDI 1")
        );
        assert_eq!(
            matching_output("X-Touch MIDI In", &outs).as_deref(),
            Some("id:X-Touch MIDI Out")
        );
        assert_eq!(matching_output("Keys", &outs), None);
    }
}
