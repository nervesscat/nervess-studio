//! MIDI clock out: the studio as the clock master of external gear (drum machines,
//! sequencers, arpeggiators). Runs in the live audio hook, on the audio thread, so each tick
//! is placed on the sample it falls on: 24 ticks a beat while the transport plays,
//! Song Position Pointer then Start (from the top) or Continue on play, Stop on stop, and
//! Stop, Song Position, Continue when playback jumps (a loop, a seek while playing).
//!
//! MIDI Time Code can go out beside it (`set_mtc`): a full frame where playback starts or
//! jumps, then the quarter frames while it plays, so a receiver that follows timecode locks to
//! the same time. The timecode is the position in seconds at the tempo of the block where it
//! starts, then counted in real time, so it is exact for a song that starts at the top and
//! tracks a tempo change from there on.

use crate::sync::{
    clock_ticks_in_block, mtc_quarter_frames, song_position, MtcRate, Timecode, CLOCK, CONTINUE,
    START, STOP,
};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};
use studio_device::midi_out::{FrameClock, MidiOut, PortHandle};
use studio_engine::BlockInfo;

/// Most ticks one block can hold (a 4096-frame block at 999 BPM and 8 kHz is far fewer).
const MAX_TICKS: usize = 256;

/// What the control side keeps: the port to send to (empty: off), and the MTC rate (0: off,
/// else the rate's code + 1).
#[derive(Clone)]
pub struct ClockOutControl {
    port: PortHandle,
    enabled: Arc<AtomicBool>,
    mtc: Arc<AtomicU8>,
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

    /// Sends MIDI Time Code at `rate` while playing, or stops it (`None`). Needs a clock port
    /// too: the quarter frames go to the same output.
    pub fn set_mtc(&self, rate: Option<MtcRate>) {
        self.mtc.store(rate.map_or(0, |r| r.code() + 1), Relaxed);
    }

    pub fn mtc(&self) -> Option<MtcRate> {
        match self.mtc.load(Relaxed) {
            0 => None,
            c => Some(MtcRate::from_code(c - 1)),
        }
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
    mtc: Arc<AtomicU8>,
    /// The MTC rate in use (0: none), and whether timecode is running.
    mtc_code: u8,
    mtc_on: bool,
    /// The timecode at the start of the run, in seconds, and the seconds played since then.
    mtc_origin: f64,
    mtc_elapsed: f64,
    /// The next quarter frame (they come four to a frame), counted from the run's start.
    mtc_next: u64,
    /// The timecode the current two-frame cycle carries.
    mtc_tc: Timecode,
}

pub fn clock_out(sample_rate: f32) -> (ClockOut, ClockOutControl) {
    let out = MidiOut::new();
    let enabled = Arc::new(AtomicBool::new(false));
    let mtc = Arc::new(AtomicU8::new(0));
    let control = ClockOutControl {
        port: out.port_handle(),
        enabled: enabled.clone(),
        mtc: mtc.clone(),
    };
    (
        ClockOut {
            out,
            clock: FrameClock::new(sample_rate),
            enabled,
            running: false,
            expect: 0.0,
            ticks: [0; MAX_TICKS],
            mtc,
            mtc_code: 0,
            mtc_on: false,
            mtc_origin: 0.0,
            mtc_elapsed: 0.0,
            mtc_next: 0,
            mtc_tc: Timecode::from_seconds(0.0, MtcRate::Fps24),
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
        // Started, or jumped: timecode starts again from here.
        let begun = playing && !self.running;
        if begun {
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
        self.mtc_block(info, playing, begun, pos, &at);
        self.clock.advance(info.frames);
    }

    /// The MIDI Time Code of one block: a full frame where it locates, then the quarter frames
    /// that fall inside it. Never allocates.
    fn mtc_block(
        &mut self,
        info: &BlockInfo,
        playing: bool,
        begun: bool,
        pos: f64,
        at: &dyn Fn(usize) -> Instant,
    ) {
        let code = self.mtc.load(Relaxed);
        if !playing || code == 0 {
            self.mtc_on = false;
            self.mtc_code = 0;
            return;
        }
        let rate = MtcRate::from_code(code - 1);
        let fps = rate.fps();
        let sr = info.sample_rate.max(1.0) as f64;
        if begun || !self.mtc_on || code != self.mtc_code {
            // Where the song is in seconds, at this block's tempo (exact from the top).
            let secs = pos * 60.0 / info.tempo_bpm.max(1.0);
            let tc = Timecode::from_seconds(secs, rate);
            self.out.send(at(0), &tc.full_frame());
            self.mtc_on = true;
            self.mtc_code = code;
            self.mtc_origin = secs;
            self.mtc_elapsed = 0.0;
            self.mtc_next = 0;
        }
        let end = self.mtc_elapsed + info.frames as f64 / sr;
        loop {
            // Quarter frame n is due n / (4 fps) seconds into the run.
            let due = self.mtc_next as f64 / (4.0 * fps);
            if due >= end {
                break;
            }
            let frame = ((due - self.mtc_elapsed).max(0.0) * sr).round() as usize;
            let piece = (self.mtc_next % 8) as usize;
            if piece == 0 {
                // Two frames per cycle of eight pieces; a receiver reads a cycle's time two
                // frames on, which is when the next cycle begins.
                let cycle = (self.mtc_next / 8) as f64;
                self.mtc_tc = Timecode::from_seconds(self.mtc_origin + 2.0 * cycle / fps, rate);
            }
            let q = mtc_quarter_frames(&self.mtc_tc)[piece];
            self.out
                .send(at(frame.min(info.frames.saturating_sub(1))), &q);
            self.mtc_next += 1;
        }
        self.mtc_elapsed = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::MtcRate;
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

    /// Feeds what was sent through the decoder, and returns the timecode it reads last and the
    /// quarter frames and full frames it saw.
    fn decode(
        msgs: &[Vec<u8>],
    ) -> (
        Option<crate::sync::Timecode>,
        usize,
        Vec<crate::sync::Timecode>,
    ) {
        let mut d = crate::sync::MtcDecoder::new();
        let (mut quarters, mut fulls) = (0, Vec::new());
        for m in msgs {
            if m[0] == 0xf1 {
                quarters += 1;
            }
            if m.len() == 10 && m[..5] == [0xf0, 0x7f, 0x7f, 0x01, 0x01] {
                fulls.push(d.feed(m).unwrap());
            }
            d.feed(m);
        }
        (d.time(), quarters, fulls)
    }

    #[test]
    fn mtc_runs_from_the_top_at_real_time() {
        let port = "clock-test-mtc-1";
        let (mut c, ctl) = clock_out(48_000.0);
        ctl.set_port(Some(port));
        ctl.set_mtc(Some(MtcRate::Fps25));
        assert_eq!(ctl.mtc(), Some(MtcRate::Fps25));
        set_live_thread(true);
        // Two seconds at 120 BPM (four beats) in 256-frame blocks.
        let mut pos = 0.0;
        for _ in 0..(2 * 48_000 / 256) {
            c.process(&block(true, pos, 256));
            pos += 256.0 * 2.0 / 48_000.0;
        }
        c.process(&block(false, pos, 256));
        set_live_thread(false);
        let got: Vec<Vec<u8>> = sent(port).into_iter().map(|(_, b)| b).collect();
        let (last, quarters, fulls) = decode(&got);
        // A full frame at the top, then four quarter frames a frame at 25 fps: 200 in two seconds.
        assert_eq!(fulls.first().map(|t| t.seconds()), Some(0.0));
        assert!((190..=210).contains(&quarters), "{quarters} quarter frames");
        // The decoder reads a cycle two frames on: about two seconds, within a few frames.
        let at = last.expect("timecode decoded").seconds();
        assert!((at - 2.0).abs() < 0.12, "decoded {at} s");
    }

    #[test]
    fn mtc_locates_when_playback_jumps() {
        let port = "clock-test-mtc-2";
        let (mut c, ctl) = clock_out(48_000.0);
        ctl.set_port(Some(port));
        ctl.set_mtc(Some(MtcRate::Fps30));
        set_live_thread(true);
        let step = 256.0 * 2.0 / 48_000.0;
        for i in 0..20 {
            c.process(&block(true, i as f64 * step, 256));
        }
        // A loop back to beat 16 (8 s at 120 BPM): a full frame there, then on.
        c.process(&block(true, 16.0, 256));
        c.process(&block(true, 16.0 + step, 256));
        c.process(&block(false, 16.0 + 2.0 * step, 256));
        set_live_thread(false);
        let got: Vec<Vec<u8>> = sent(port).into_iter().map(|(_, b)| b).collect();
        let (_, _, fulls) = decode(&got);
        assert_eq!(fulls.len(), 2, "one full frame at the top, one at the jump");
        assert!(
            (fulls[1].seconds() - 8.0).abs() < 1e-6,
            "{}",
            fulls[1].seconds()
        );
    }

    #[test]
    fn no_mtc_when_it_is_off() {
        let port = "clock-test-mtc-3";
        let (mut c, ctl) = clock_out(48_000.0);
        ctl.set_port(Some(port));
        ctl.set_mtc(Some(MtcRate::Fps24));
        ctl.set_mtc(None);
        assert_eq!(ctl.mtc(), None);
        set_live_thread(true);
        for i in 0..10 {
            c.process(&block(true, i as f64 * 256.0 * 2.0 / 48_000.0, 256));
        }
        c.process(&block(false, 1.0, 256));
        set_live_thread(false);
        let got: Vec<Vec<u8>> = sent(port).into_iter().map(|(_, b)| b).collect();
        assert!(got.iter().all(|m| m[0] != 0xf1 && m[0] != 0xf0), "{got:?}");
    }
}
