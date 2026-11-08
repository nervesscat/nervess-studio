//! MIDI clock out: the studio as the clock master of external gear (drum machines,
//! sequencers, arpeggiators). Runs in the live audio hook, on the audio thread, so each tick
//! is placed on the sample it falls on: 24 ticks a beat while the transport plays,
//! Song Position Pointer then Start (from the top) or Continue on play, Stop on stop, and
//! Stop, Song Position, Continue when playback jumps (a loop, a seek while playing).

use crate::sync::{clock_ticks_in_block, song_position, CLOCK, CONTINUE, START, STOP};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};
use studio_device::midi_out::{FrameClock, MidiOut, PortHandle};
use studio_engine::BlockInfo;

/// Most ticks one block can hold (a 4096-frame block at 999 BPM and 8 kHz is far fewer).
const MAX_TICKS: usize = 256;

/// What the control side keeps: the port to send to (empty: off).
#[derive(Clone)]
pub struct ClockOutControl {
    port: PortHandle,
    enabled: Arc<AtomicBool>,
}

impl ClockOutControl {
    /// Sends clock to `port`, or stops sending (`None`).
    pub fn set_port(&self, port: Option<&str>) {
        self.port.set_port(port.unwrap_or(""));
        self.enabled.store(port.is_some(), Relaxed);
    }

    pub fn port(&self) -> Option<String> {
        let p = self.port.port();
        (self.enabled.load(Relaxed) && !p.is_empty()).then_some(p)
    }
}

/// The audio-thread side.
pub struct ClockOut {
    out: MidiOut,
    clock: FrameClock,
    enabled: Arc<AtomicBool>,
    running: bool,
    /// Where the next block should start if playback carried on.
    expect: f64,
    ticks: [usize; MAX_TICKS],
}

pub fn clock_out(sample_rate: f32) -> (ClockOut, ClockOutControl) {
    let out = MidiOut::new();
    let enabled = Arc::new(AtomicBool::new(false));
    let control = ClockOutControl {
        port: out.port_handle(),
        enabled: enabled.clone(),
    };
    (
        ClockOut {
            out,
            clock: FrameClock::new(sample_rate),
            enabled,
            running: false,
            expect: 0.0,
            ticks: [0; MAX_TICKS],
        },
        control,
    )
}

impl ClockOut {
    /// One block. Never allocates, locks or blocks.
    pub fn process(&mut self, info: &BlockInfo) {
        let t0 = self.clock.now(Instant::now());
        let rate = info.sample_rate.max(1.0) as f64;
        let at = |frame: usize| t0 + Duration::from_secs_f64(frame as f64 / rate);
        let playing = info.playing && !info.counting_in && self.enabled.load(Relaxed);
        let pos = info.position_beats.max(0.0);
        if self.running && (!playing || (pos - self.expect).abs() > 1e-6) {
            self.out.send(t0, &[STOP]);
            self.running = false;
        }
        if playing && !self.running {
            self.out.send(t0, &song_position(pos));
            self.out
                .send(t0, &[if pos < 1e-9 { START } else { CONTINUE }]);
            self.running = true;
        }
        if playing {
            let beats = info.frames as f64 * info.beats_per_frame;
            let n = clock_ticks_in_block(pos, beats, info.frames, &mut self.ticks);
            for &f in &self.ticks[..n] {
                self.out.send(at(f), &[CLOCK]);
            }
            self.expect = pos + beats;
        }
        self.clock.advance(info.frames);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_device::midi_out::{pump_port, set_live_thread};

    fn block(playing: bool, pos: f64, frames: usize) -> BlockInfo {
        BlockInfo {
            sample_rate: 48_000.0,
            frames,
            playing,
            counting_in: false,
            position_beats: pos,
            // 120 BPM.
            beats_per_frame: 2.0 / 48_000.0,
            tempo_bpm: 120.0,
            beats_per_bar: 4.0,
        }
    }

    fn sent(port: &str) -> Vec<(Instant, Vec<u8>)> {
        let mut got = Vec::new();
        let far = Instant::now() + Duration::from_secs(60);
        pump_port(port, far, |_, b| got.push((Instant::now(), b.to_vec())));
        got
    }

    #[test]
    fn start_ticks_and_stop_go_out_and_ticks_are_evenly_spaced() {
        let port = "clock-test-1";
        let (mut c, ctl) = clock_out(48_000.0);
        ctl.set_port(Some(port));
        assert_eq!(ctl.port().as_deref(), Some(port));
        set_live_thread(true);
        // Two beats in 256-frame blocks: 48 ticks.
        let mut pos = 0.0;
        for _ in 0..(48_000 / 256) {
            c.process(&block(true, pos, 256));
            pos += 256.0 * 2.0 / 48_000.0;
        }
        c.process(&block(false, pos, 256));
        set_live_thread(false);
        let got: Vec<Vec<u8>> = sent(port).into_iter().map(|(_, b)| b).collect();
        assert_eq!(got[0], vec![0xf2, 0, 0], "song position first");
        assert_eq!(got[1], vec![START]);
        let ticks = got.iter().filter(|b| b[0] == CLOCK).count();
        assert_eq!(ticks, 48);
        assert_eq!(got.last(), Some(&vec![STOP]));
    }

    #[test]
    fn tick_times_follow_the_frames_not_the_callbacks() {
        let (mut c, _ctl) = clock_out(48_000.0);
        c.enabled.store(true, Relaxed);
        let port = "clock-test-2";
        c.out.set_port(port);
        set_live_thread(true);
        let mut pos = 0.0;
        // 30 blocks, 187 ms of audio: rendered at once, well inside the frame clock's lead.
        for _ in 0..30 {
            c.process(&block(true, pos, 300));
            pos += 300.0 * 2.0 / 48_000.0;
        }
        set_live_thread(false);
        // Read the scheduled times straight from the lane: pump one at a time.
        let mut times = Vec::new();
        let start = Instant::now() - Duration::from_secs(1);
        let mut t = start;
        while t < Instant::now() + Duration::from_secs(2) {
            pump_port(port, t, |_, b| {
                if b[0] == CLOCK {
                    times.push(t)
                }
            });
            t += Duration::from_micros(250);
        }
        // 187 ms of clock at 120 BPM: nine ticks.
        assert!(times.len() >= 8, "{} ticks", times.len());
        // A tick every 1000 frames (20.833 ms); the pump grain here is 0.25 ms.
        for w in times.windows(2).skip(1) {
            let gap = w[1] - w[0];
            assert!(
                gap >= Duration::from_micros(20_500) && gap <= Duration::from_micros(21_200),
                "{gap:?}"
            );
        }
    }

    #[test]
    fn a_loop_jump_resends_the_position() {
        let port = "clock-test-3";
        let (mut c, ctl) = clock_out(48_000.0);
        ctl.set_port(Some(port));
        set_live_thread(true);
        c.process(&block(true, 8.0, 256));
        // Back to beat 4: a loop.
        c.process(&block(true, 4.0, 256));
        set_live_thread(false);
        let got: Vec<Vec<u8>> = sent(port)
            .into_iter()
            .map(|(_, b)| b)
            .filter(|b| b[0] != CLOCK)
            .collect();
        assert_eq!(
            got,
            vec![
                vec![0xf2, 32, 0],
                vec![CONTINUE],
                vec![STOP],
                vec![0xf2, 16, 0],
                vec![CONTINUE],
            ]
        );
    }
}
