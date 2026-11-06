//! A tempo-synced arpeggiator in the Juno-60's manner, for any polyphonic instrument: the held
//! keys in pitch order played Up, Down, Up & Down (ends not repeated) or at random, over one
//! to four octaves, at a note division of the song's tempo, with a gate length and a Hold
//! latch. The instrument calls [`Arp::step`] once per control period and plays the notes it
//! returns on its own voices. Fixed-size state; never allocates.

use studio_device::{ParamInfo, Unit};

/// Most keys the arpeggiator remembers at once.
const MAX_KEYS: usize = 16;

pub const MODES: &[&str] = &["Off", "Up", "Down", "Up & Down", "Random"];
pub const RATES: &[&str] = &["1/4", "1/8", "1/8T", "1/16", "1/16T", "1/32"];
/// Beats per step for each of [`RATES`].
const RATE_BEATS: [f64; 6] = [1.0, 0.5, 1.0 / 3.0, 0.25, 1.0 / 6.0, 0.125];

pub const MODE: ParamInfo = ParamInfo::choice("arp", "Arp", MODES, 0).group("Arp");
pub const RANGE: ParamInfo =
    ParamInfo::choice("arp_range", "Range", &["1", "2", "3", "4"], 0).group("Arp");
pub const RATE: ParamInfo = ParamInfo::choice("arp_rate", "Rate", RATES, 3).group("Arp");
pub const GATE: ParamInfo =
    ParamInfo::new("arp_gate", "Gate", 0.05, 1.0, 0.5, Unit::Normal).group("Arp");
pub const HOLD: ParamInfo =
    ParamInfo::new("arp_hold", "Hold", 0.0, 1.0, 0.0, Unit::Toggle).group("Arp");

/// What to do with the voices this control period: release `off`, then play `on`.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ArpStep {
    pub off: Option<u8>,
    pub on: Option<(u8, f32)>,
}

pub struct Arp {
    mode: u8,
    octaves: usize,
    rate: usize,
    gate: f32,
    hold: bool,
    bpm: f64,
    /// The arpeggio's keys in pitch order, with their velocities.
    keys: [(u8, f32); MAX_KEYS],
    len: usize,
    /// Keys physically down (bit = pitch): with Hold on, released keys stay in `keys`.
    down: u128,
    /// The note sounding now and whether its gate has closed.
    sounding: Option<u8>,
    gated: bool,
    running: bool,
    pos: usize,
    /// Samples into the current step.
    phase: f64,
    rng: u32,
}

impl Default for Arp {
    fn default() -> Self {
        Self::new()
    }
}

impl Arp {
    pub fn new() -> Self {
        Self {
            mode: 0,
            octaves: 1,
            rate: 3,
            gate: 0.5,
            hold: false,
            bpm: 120.0,
            keys: [(0, 0.0); MAX_KEYS],
            len: 0,
            down: 0,
            sounding: None,
            gated: false,
            running: false,
            pos: 0,
            phase: 0.0,
            rng: 0x6C07_8965,
        }
    }

    pub fn enabled(&self) -> bool {
        self.mode != 0
    }

    /// Handles the `arp*` params; returns false for any other id.
    pub fn set_param(&mut self, id: &str, value: f32) -> bool {
        let pick = |n: usize| value.round().clamp(0.0, (n - 1) as f32) as usize;
        match id {
            "arp" => self.mode = pick(MODES.len()) as u8,
            "arp_range" => self.octaves = pick(4) + 1,
            "arp_rate" => self.rate = pick(RATES.len()),
            "arp_gate" => self.gate = value.clamp(0.05, 1.0),
            "arp_hold" => {
                self.hold = value >= 0.5;
                if !self.hold {
                    self.retain_down();
                }
            }
            _ => return false,
        }
        true
    }

    pub fn set_tempo(&mut self, bpm: f32) {
        if bpm.is_finite() && bpm > 0.0 {
            self.bpm = bpm as f64;
        }
    }

    pub fn key_on(&mut self, pitch: u8, velocity: f32) {
        let pitch = pitch.min(127);
        // With Hold, a fresh chord (no key down) replaces the latched one.
        if self.hold && self.down == 0 {
            self.len = 0;
        }
        self.down |= 1u128 << pitch;
        if let Some(k) = self.keys[..self.len].iter_mut().find(|k| k.0 == pitch) {
            k.1 = velocity;
            return;
        }
        if self.len == MAX_KEYS {
            return;
        }
        let at = self.keys[..self.len]
            .iter()
            .position(|k| k.0 > pitch)
            .unwrap_or(self.len);
        self.keys.copy_within(at..self.len, at + 1);
        self.keys[at] = (pitch, velocity);
        self.len += 1;
    }

    pub fn key_off(&mut self, pitch: u8) {
        self.down &= !(1u128 << pitch.min(127));
        if !self.hold {
            self.retain_down();
        }
    }

    /// Forgets every key (all notes off); the next [`Arp::step`] releases the sounding note.
    pub fn clear(&mut self) {
        self.len = 0;
        self.down = 0;
    }

    fn retain_down(&mut self) {
        let mut n = 0;
        for i in 0..self.len {
            if self.down & (1u128 << self.keys[i].0) != 0 {
                self.keys[n] = self.keys[i];
                n += 1;
            }
        }
        self.len = n;
    }

    fn step_samples(&self, sample_rate: f32) -> f64 {
        (60.0 / self.bpm * RATE_BEATS[self.rate] * sample_rate as f64).max(1.0)
    }

    /// The note at arpeggio position `pos`.
    fn note_at(&mut self, pos: usize) -> (u8, f32) {
        let total = self.len * self.octaves;
        let i = match self.mode {
            2 => total - 1 - pos % total,
            3 if total > 1 => {
                let p = pos % (2 * total - 2);
                if p < total {
                    p
                } else {
                    2 * total - 2 - p
                }
            }
            4 => {
                let mut x = self.rng;
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                self.rng = x;
                x as usize % total
            }
            _ => pos % total,
        };
        let (pitch, velocity) = self.keys[i % self.len];
        let pitch = (pitch as usize + 12 * (i / self.len)).min(127) as u8;
        (pitch, velocity)
    }

    /// Advances `frames` samples (one control period, called before rendering it).
    pub fn step(&mut self, frames: usize, sample_rate: f32) -> ArpStep {
        let mut out = ArpStep::default();
        if !self.enabled() || self.len == 0 {
            out.off = self.sounding.take();
            self.running = false;
            return out;
        }
        let step = self.step_samples(sample_rate);
        let trigger = if self.running {
            self.phase += frames as f64;
            if self.phase >= step {
                self.phase -= step;
                self.pos = self.pos.wrapping_add(1);
                true
            } else {
                false
            }
        } else {
            // The first key starts the arpeggio at once, from its first note.
            self.running = true;
            self.phase = 0.0;
            self.pos = 0;
            true
        };
        if trigger {
            out.off = self.sounding.take();
            let (pitch, velocity) = self.note_at(self.pos);
            out.on = Some((pitch, velocity));
            self.sounding = Some(pitch);
            self.gated = false;
        } else if !self.gated && self.phase >= step * self.gate as f64 && self.gate < 1.0 {
            out.off = self.sounding.take();
            self.gated = true;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// The notes the arp plays over `steps` steps at 120 bpm 1/16 (6000 samples a step).
    fn play(arp: &mut Arp, steps: usize) -> Vec<u8> {
        let mut notes = Vec::new();
        for _ in 0..steps * 6000 / 16 {
            if let Some((p, _)) = arp.step(16, SR).on {
                notes.push(p);
            }
        }
        notes
    }

    fn arp(mode: f32, range: f32) -> Arp {
        let mut a = Arp::new();
        a.set_param("arp", mode);
        a.set_param("arp_range", range);
        for p in [64, 60, 67] {
            a.key_on(p, 0.8);
        }
        a
    }

    #[test]
    fn modes_walk_the_held_keys_in_pitch_order() {
        assert_eq!(play(&mut arp(1.0, 0.0), 6), [60, 64, 67, 60, 64, 67]);
        assert_eq!(play(&mut arp(2.0, 0.0), 4), [67, 64, 60, 67]);
        assert_eq!(play(&mut arp(3.0, 0.0), 6), [60, 64, 67, 64, 60, 64]);
        assert_eq!(play(&mut arp(1.0, 1.0), 7), [60, 64, 67, 72, 76, 79, 60]);
        let random = play(&mut arp(4.0, 1.0), 32);
        assert_eq!(random.len(), 32);
        assert!(random.iter().all(|p| [60, 64, 67, 72, 76, 79].contains(p)));
    }

    #[test]
    fn steps_follow_the_tempo_and_the_gate_closes_each_note() {
        let mut a = arp(1.0, 0.0);
        a.set_tempo(60.0); // 1/16 at 60 bpm = 12000 samples
        let (mut ons, mut offs) = (Vec::new(), Vec::new());
        for i in 0..(24_000 / 16) {
            let s = a.step(16, SR);
            if s.on.is_some() {
                ons.push(i * 16);
            }
            if s.off.is_some() {
                offs.push(i * 16);
            }
        }
        assert_eq!(ons, [0, 12_000]);
        // Gate 0.5: each note ends half way through its step.
        assert_eq!(offs, [6_000, 18_000]);
    }

    #[test]
    fn releasing_the_keys_stops_it_unless_held() {
        let mut a = arp(1.0, 0.0);
        a.step(16, SR);
        for p in [60, 64, 67] {
            a.key_off(p);
        }
        assert_eq!(a.step(16, SR).off, Some(60));
        assert!(play(&mut a, 4).is_empty());

        let mut a = arp(1.0, 0.0);
        a.set_param("arp_hold", 1.0);
        for p in [60, 64, 67] {
            a.key_off(p);
        }
        assert_eq!(play(&mut a, 3), [60, 64, 67]);
        // A new chord replaces the latched one.
        a.key_on(50, 1.0);
        assert!(play(&mut a, 3).iter().all(|&p| p == 50));
        a.set_param("arp_hold", 0.0);
        a.key_off(50);
        a.step(16, SR);
        assert!(play(&mut a, 2).is_empty());
    }
}
