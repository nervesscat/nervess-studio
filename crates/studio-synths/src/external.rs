//! External instrument: the track plays a hardware synth over MIDI instead of making sound
//! itself. Notes, the wheels, aftertouch and the clip's CC lanes go out on the chosen port and channel,
//! timed to the sample they fall on and delayed by `delay` (to line the hardware up with the
//! rest of the mix); `program` and `bank` select the patch when playback starts and whenever
//! they change. Output is silence: monitor the synth through an audio input.
//!
//! The port is `Device::data["port"]` (a name from the studio's MIDI output list). Messages are
//! only sent from the realtime engine (see [`studio_device::midi_out`]): rendering, freezing or
//! analysing a song never plays the hardware.

use std::time::{Duration, Instant};
use studio_device::midi_out::{FrameClock, MidiOut};
use studio_device::{DeviceInfo, DeviceRole, Instrument, ParamInfo, Unit};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.external",
    name: "External Instrument",
    role: DeviceRole::Instrument,
    category: "External",
    description: "Plays a hardware synth over MIDI: notes, wheels, program and bank on a port and channel, with a delay to line it up. Makes no sound itself; record or monitor the synth through an audio input.",
    params: &[
        ParamInfo::new("channel", "Channel", 1.0, 16.0, 1.0, Unit::Generic).group("MIDI"),
        ParamInfo::new("delay", "Delay", 0.0, 500.0, 0.0, Unit::Ms).group("MIDI"),
        // 0 = leave the synth's patch alone; 1..128 = program 1..128.
        ParamInfo::new("program", "Program", 0.0, 128.0, 0.0, Unit::Generic).group("Patch"),
        // 0 = no bank select; n = bank n-1 (MSB, LSB = (n-1) / 128, (n-1) % 128).
        ParamInfo::new("bank", "Bank", 0.0, 16384.0, 0.0, Unit::Generic).group("Patch"),
        ParamInfo::new("velocity", "Velocity", 0.0, 2.0, 1.0, Unit::Ratio).group("MIDI"),
    ],
};

pub struct External {
    out: MidiOut,
    clock: FrameClock,
    channel: u8,
    delay: Duration,
    program: u16,
    bank: u16,
    velocity: f32,
    /// The patch must go out at the next live block.
    patch_due: bool,
    /// Keys sounding on the hardware, to release on all-notes-off and when the device goes.
    held: [bool; 128],
    /// The channel the held notes went out on (a channel change mid-note still releases them).
    held_channel: u8,
    /// The frame time of the block being rendered (refreshed at each render).
    now: Option<Instant>,
}

impl External {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            out: MidiOut::new(),
            clock: FrameClock::new(sample_rate),
            channel: 0,
            delay: Duration::ZERO,
            program: 0,
            bank: 0,
            velocity: 1.0,
            patch_due: false,
            held: [false; 128],
            held_channel: 0,
            now: None,
        }
    }

    /// When a message made now should leave: the frame time of the next sample, plus the delay.
    fn at(&mut self) -> Instant {
        let t = match self.now {
            Some(t) => t,
            None => self.clock.now(Instant::now()),
        };
        t + self.delay
    }

    fn send(&mut self, bytes: &[u8]) {
        let at = self.at();
        self.out.send(at, bytes);
    }

    fn send_patch(&mut self) {
        let ch = self.channel;
        if self.bank > 0 {
            let b = self.bank - 1;
            self.send(&[0xb0 | ch, 0, (b >> 7) as u8 & 0x7f]);
            self.send(&[0xb0 | ch, 32, (b & 0x7f) as u8]);
        }
        if self.program > 0 {
            self.send(&[0xc0 | ch, (self.program - 1) as u8 & 0x7f]);
        }
    }

    fn release_held(&mut self, anywhere: bool) {
        let ch = self.held_channel;
        let at = self.at();
        for key in 0..128u8 {
            if std::mem::take(&mut self.held[key as usize]) {
                let msg = [0x80 | ch, key, 0];
                if anywhere {
                    self.out.send_anywhere(at, &msg);
                } else {
                    self.out.send(at, &msg);
                }
            }
        }
    }
}

impl Instrument for External {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "channel" => self.channel = (value.round().clamp(1.0, 16.0) as u8) - 1,
            "delay" => {
                self.delay = Duration::from_secs_f32(value.clamp(0.0, 500.0) / 1000.0);
            }
            "program" => {
                let p = value.round().clamp(0.0, 128.0) as u16;
                self.patch_due |= p != self.program;
                self.program = p;
            }
            "bank" => {
                let b = value.round().clamp(0.0, 16384.0) as u16;
                self.patch_due |= b != self.bank;
                self.bank = b;
            }
            "velocity" => self.velocity = value.clamp(0.0, 2.0),
            _ => {}
        }
    }

    fn set_data(&mut self, key: &str, value: &str) {
        if key == "port" {
            self.out.set_port(value);
            // A new port: give that synth its patch too.
            self.patch_due = true;
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let key = pitch.min(127);
        let vel = (velocity * self.velocity * 127.0).round().clamp(1.0, 127.0) as u8;
        if self.held.iter().any(|h| *h) && self.held_channel != self.channel {
            self.release_held(false);
        }
        self.held_channel = self.channel;
        if std::mem::replace(&mut self.held[key as usize], true) {
            // Retriggered: the hardware hears a clean off then on.
            self.send(&[0x80 | self.channel, key, 0]);
        }
        self.send(&[0x90 | self.channel, key, vel]);
    }

    fn note_off(&mut self, pitch: u8) {
        let key = pitch.min(127);
        if std::mem::take(&mut self.held[key as usize]) {
            self.send(&[0x80 | self.held_channel, key, 0]);
        }
    }

    fn all_notes_off(&mut self) {
        self.release_held(false);
        // And whatever the synth still holds (its own sustain, a note we never saw end).
        self.send(&[0xb0 | self.channel, 64, 0]);
        self.send(&[0xb0 | self.channel, 123, 0]);
    }

    fn render(&mut self, _left: &mut [f32], _right: &mut [f32]) {
        let now = self.clock.now(Instant::now());
        self.now = Some(now);
        if self.patch_due && studio_device::midi_out::is_live_thread() {
            self.patch_due = false;
            self.send_patch();
        }
        self.clock.advance(_left.len());
        // Events between this block and the next fall at the next block's first frame.
        self.now = None;
    }

    fn pitch_bend(&mut self, bend: f32) {
        let v = ((bend.clamp(-1.0, 1.0) * 8192.0).round() as i32 + 8192).clamp(0, 16383);
        self.send(&[0xe0 | self.channel, (v & 0x7f) as u8, (v >> 7) as u8]);
    }

    fn mod_wheel(&mut self, amount: f32) {
        let v = (amount.clamp(0.0, 1.0) * 127.0).round() as u8;
        self.send(&[0xb0 | self.channel, 1, v]);
    }

    fn aftertouch(&mut self, amount: f32) {
        let v = (amount.clamp(0.0, 1.0) * 127.0).round() as u8;
        self.send(&[0xd0 | self.channel, v]);
    }

    fn control_change(&mut self, number: u8, value: f32) {
        // Mode messages (120-127) are the device's own business (all notes off on panic).
        if number < 120 {
            let v = (value.clamp(0.0, 1.0) * 127.0).round() as u8;
            self.send(&[0xb0 | self.channel, number, v]);
        }
    }
}

impl Drop for External {
    fn drop(&mut self) {
        // The track lost its instrument (or the project closed): nothing may hang on the synth.
        self.release_held(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_device::midi_out::{pump_port, set_live_thread};

    fn sent(port: &str) -> Vec<Vec<u8>> {
        let mut got = Vec::new();
        pump_port(port, Instant::now() + Duration::from_secs(5), |p, b| {
            if p == port {
                got.push(b.to_vec())
            }
        });
        got
    }

    fn render(e: &mut External, frames: usize) {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        e.render(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0), "makes no sound");
    }

    #[test]
    fn notes_wheels_and_patch_go_out_on_the_channel() {
        let port = "ext-test-1";
        let mut e = External::new(48_000.0);
        e.set_data("port", port);
        e.set_param("channel", 3.0);
        e.set_param("program", 82.0);
        e.set_param("bank", 130.0);
        set_live_thread(true);
        render(&mut e, 64);
        e.note_on(60, 1.0);
        e.pitch_bend(1.0);
        e.mod_wheel(0.5);
        e.control_change(74, 1.0);
        e.aftertouch(0.5);
        render(&mut e, 64);
        e.note_off(60);
        e.note_off(60); // a second off says nothing
        set_live_thread(false);
        assert_eq!(
            sent(port),
            vec![
                vec![0xb2, 0, 1],
                vec![0xb2, 32, 1],
                vec![0xc2, 81],
                vec![0x92, 60, 127],
                vec![0xe2, 0x7f, 0x7f],
                vec![0xb2, 1, 64],
                vec![0xb2, 74, 127],
                vec![0xd2, 64],
                vec![0x82, 60, 0],
            ]
        );
    }

    #[test]
    fn offline_renders_send_nothing() {
        let port = "ext-test-2";
        let mut e = External::new(48_000.0);
        e.set_data("port", port);
        e.set_param("program", 5.0);
        render(&mut e, 64);
        e.note_on(60, 0.5);
        e.note_off(60);
        assert!(sent(port).is_empty());
    }

    #[test]
    fn held_notes_are_released_by_panic_and_when_the_device_goes() {
        let port = "ext-test-3";
        let mut e = External::new(48_000.0);
        e.set_data("port", port);
        set_live_thread(true);
        e.note_on(60, 0.5);
        e.note_on(64, 0.5);
        e.all_notes_off();
        e.note_on(67, 0.5);
        set_live_thread(false);
        drop(e);
        let got = sent(port);
        assert!(got.contains(&vec![0x80, 60, 0]) && got.contains(&vec![0x80, 64, 0]));
        assert!(got.contains(&vec![0xb0, 123, 0]));
        assert_eq!(got.last(), Some(&vec![0x80, 67, 0]), "released on drop");
    }

    #[test]
    fn delay_and_frame_timing_space_the_messages() {
        let port = "ext-test-4";
        let mut e = External::new(48_000.0);
        e.set_data("port", port);
        e.set_param("delay", 100.0);
        set_live_thread(true);
        render(&mut e, 480);
        let t0 = Instant::now();
        e.note_on(60, 0.5);
        render(&mut e, 4800); // 100 ms
        e.note_off(60);
        set_live_thread(false);
        // Nothing is due before the delay has passed.
        let mut early = Vec::new();
        pump_port(port, t0, |p, b| {
            if p == port {
                early.push(b.to_vec())
            }
        });
        assert!(early.is_empty());
        let mut times = Vec::new();
        let mut t = t0;
        while times.len() < 2 && t < t0 + Duration::from_secs(2) {
            t += Duration::from_millis(1);
            pump_port(port, t, |p, _| {
                if p == port {
                    times.push(t)
                }
            });
        }
        assert_eq!(times.len(), 2);
        let gap = times[1] - times[0];
        assert!(
            gap >= Duration::from_millis(95) && gap <= Duration::from_millis(106),
            "{gap:?}"
        );
    }
}
