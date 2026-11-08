//! Tiny devices the plugin host can run in place of a real plugin, for tests of the sandbox
//! itself: a tone instrument and a gain effect that can be told to crash or hang. The host only
//! offers them when [`TEST_DEVICES_ENV`] is set, so they never show up for users.

use studio_device::{DeviceInfo, DeviceRole, Effect, Instrument, ParamInfo, Unit};

/// Kind prefix of the test devices.
pub const PREFIX: &str = "nervess-test:";
/// Set (to anything) in the plugin host's environment to let it run test devices.
pub const TEST_DEVICES_ENV: &str = "NERVESS_PLUGIN_HOST_TEST_DEVICES";

/// `fault` values of the gain effect.
pub const FAULT_NONE: f32 = 0.0;
/// Aborts the host process in the next block.
pub const FAULT_CRASH: f32 = 1.0;
/// Never finishes the next block.
pub const FAULT_HANG: f32 = 2.0;

const fn param(id: &'static str, min: f32, max: f32, default: f32) -> ParamInfo {
    ParamInfo {
        id,
        name: id,
        min,
        max,
        default,
        unit: Unit::Generic,
        choices: &[],
        group: "",
    }
}

/// A `gain` value that makes the test gain act as if the user turned its parameter "7" to 2 in
/// its editor.
pub const EDIT_IN_EDITOR: f32 = 3.5;

static EDITS: std::sync::Mutex<Vec<(String, f32)>> = std::sync::Mutex::new(Vec::new());

/// Edits the test devices pretend their editors made, as `(param id, value)`.
pub fn take_edits() -> Vec<(String, f32)> {
    std::mem::take(&mut *EDITS.lock().unwrap_or_else(|e| e.into_inner()))
}

pub static TONE: DeviceInfo = DeviceInfo {
    kind: "nervess-test:tone",
    name: "Test Tone",
    role: DeviceRole::Instrument,
    category: "Test",
    description: "Outputs `level` as DC on both channels for every held note.",
    params: &[param("level", 0.0, 1.0, 0.5)],
};

pub static GAIN: DeviceInfo = DeviceInfo {
    kind: "nervess-test:gain",
    name: "Test Gain",
    role: DeviceRole::Effect,
    category: "Test",
    description: "Multiplies by `gain`, adds a sidechain key, reports `latency` samples; \
                  `fault` 1 crashes, 2 hangs.",
    params: &[
        param("gain", 0.0, 4.0, 1.0),
        param("latency", 0.0, 4096.0, 0.0),
        param("fault", 0.0, 2.0, 0.0),
        // Numbered like a real plugin's parameter, for edits relayed from its "editor".
        param("7", 0.0, 4.0, 1.0),
    ],
};

pub fn info(kind: &str) -> Option<&'static DeviceInfo> {
    [&TONE, &GAIN].into_iter().find(|i| i.kind == kind)
}

pub struct Tone {
    level: f32,
    held: u32,
}

pub fn tone() -> Tone {
    Tone {
        level: 0.5,
        held: 0,
    }
}

impl Instrument for Tone {
    fn info(&self) -> &'static DeviceInfo {
        &TONE
    }
    fn set_param(&mut self, id: &str, value: f32) {
        if id == "level" {
            self.level = value;
        }
    }
    fn note_on(&mut self, _pitch: u8, _velocity: f32) {
        self.held += 1;
    }
    fn note_off(&mut self, _pitch: u8) {
        self.held = self.held.saturating_sub(1);
    }
    fn all_notes_off(&mut self) {
        self.held = 0;
    }
    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let v = self.level * self.held as f32;
        left.iter_mut().for_each(|s| *s += v);
        right.iter_mut().for_each(|s| *s += v);
    }
}

pub struct Gain {
    gain: f32,
    latency: usize,
    fault: f32,
    /// Opaque "plugin state", to test that state goes through the sandbox.
    state: String,
    state_dirty: bool,
}

pub fn gain() -> Gain {
    Gain {
        gain: 1.0,
        latency: 0,
        fault: FAULT_NONE,
        state: String::new(),
        state_dirty: false,
    }
}

impl Gain {
    fn fault(&self) {
        if self.fault == FAULT_CRASH {
            std::process::abort();
        }
        if self.fault == FAULT_HANG {
            loop {
                std::thread::sleep(std::time::Duration::from_secs(3600));
            }
        }
    }
}

impl Effect for Gain {
    fn info(&self) -> &'static DeviceInfo {
        &GAIN
    }
    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "gain" if value == EDIT_IN_EDITOR => {
                self.gain = 2.0;
                EDITS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(("7".into(), 2.0));
            }
            "gain" => self.gain = value,
            "latency" => self.latency = value.max(0.0) as usize,
            "fault" => self.fault = value.round(),
            _ => {}
        }
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.fault();
        left.iter_mut().for_each(|s| *s *= self.gain);
        right.iter_mut().for_each(|s| *s *= self.gain);
    }
    fn accepts_sidechain(&self) -> bool {
        true
    }
    fn process_sidechain(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key_left: &[f32],
        key_right: &[f32],
    ) {
        self.process(left, right);
        left.iter_mut().zip(key_left).for_each(|(s, k)| *s += k);
        right.iter_mut().zip(key_right).for_each(|(s, k)| *s += k);
    }
    fn reset(&mut self) {}
    fn latency(&self) -> usize {
        self.latency
    }
    fn gain_reduction_db(&self) -> f32 {
        if self.gain < 1.0 {
            20.0 * self.gain.max(1e-6).log10()
        } else {
            0.0
        }
    }
    fn set_data(&mut self, key: &str, value: &str) {
        if key == crate::state::STATE_KEY {
            // The "plugin" changes its state as it loads it, as real plugins do.
            // (Once: loading a state it reported itself gives it back unchanged.)
            self.state = if value.ends_with("+loaded") {
                value.to_string()
            } else {
                format!("{value}+loaded")
            };
            self.state_dirty = true;
        }
    }
    fn take_data(&mut self) -> Vec<(String, String)> {
        if std::mem::take(&mut self.state_dirty) {
            vec![(crate::state::STATE_KEY.to_string(), self.state.clone())]
        } else {
            Vec::new()
        }
    }
}
