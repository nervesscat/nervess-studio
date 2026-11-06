//! Realtime playback: the control side ([`Controller`]) and the audio side ([`Processor`]) talk
//! over lock-free single-producer rings, so the audio thread never waits on a lock.
//!
//! - The controller prepares project updates off the audio thread ([`Syncer::prepare`]) and sends
//!   them with transport commands (play, stop, seek, live notes) down one ring.
//! - The processor applies them between blocks, renders, and sends what it let go of
//!   ([`Garbage`]) back up another ring, to be dropped on the control side.
//! - Transport position, CPU load and meters are atomics anyone can read through a [`Monitor`].
//!
//! [`Processor::process`] is what an audio callback calls; the cpal output in `output.rs`
//! (feature `realtime`) is one such callback. Tests drive the processor directly.

use crate::meters::Meters;
use crate::renderer::{Garbage, Prepared, Renderer, Syncer, BLOCK};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Instant;
use studio_core::{Beats, Id, Project};

/// Messages queued between the control side and the audio thread.
const RING: usize = 256;

enum Msg {
    Update(Prepared),
    Play,
    Stop,
    Seek(Beats),
    Panic,
    NoteOn { track: Id, pitch: u8, velocity: f32 },
    NoteOff { track: Id, pitch: u8 },
}

/// State the audio thread publishes for everyone else.
struct Shared {
    playing: AtomicBool,
    position: AtomicU64,
    cpu_load: AtomicU32,
    xruns: AtomicU64,
    meters: Meters,
}

/// The transport as the audio thread last reported it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TransportState {
    pub playing: bool,
    pub position_beats: Beats,
    /// Time spent rendering over the time the audio covers (1.0 = the deadline), smoothed.
    pub cpu_load: f32,
    /// Buffer under/overruns the output reported.
    pub xruns: u64,
}

/// A read-only view of the engine's transport and meters, cheap to clone into other threads.
#[derive(Clone)]
pub struct Monitor(Arc<Shared>);

impl Monitor {
    pub fn transport(&self) -> TransportState {
        TransportState {
            playing: self.0.playing.load(Relaxed),
            position_beats: f64::from_bits(self.0.position.load(Relaxed)),
            cpu_load: f32::from_bits(self.0.cpu_load.load(Relaxed)),
            xruns: self.0.xruns.load(Relaxed),
        }
    }

    pub fn meters(&self) -> &Meters {
        &self.0.meters
    }

    /// For the output's error callback.
    #[cfg_attr(not(feature = "realtime"), allow(dead_code))]
    pub(crate) fn count_xrun(&self) {
        self.0.xruns.fetch_add(1, Relaxed);
    }
}

/// Creates a connected controller and processor for a stream at `sample_rate`.
pub fn channel(sample_rate: f32) -> (Controller, Processor) {
    let (tx, rx) = rtrb::RingBuffer::new(RING);
    // Room for one piece of garbage per queued update, so applying never has to wait on it.
    let (gtx, grx) = rtrb::RingBuffer::new(RING);
    let shared = Arc::new(Shared {
        playing: AtomicBool::new(false),
        position: AtomicU64::new(0f64.to_bits()),
        cpu_load: AtomicU32::new(0),
        xruns: AtomicU64::new(0),
        meters: Meters::default(),
    });
    let controller = Controller {
        sample_rate,
        syncer: Syncer::new(sample_rate),
        tx,
        garbage: grx,
        pending: VecDeque::new(),
        shared: shared.clone(),
    };
    let processor = Processor {
        renderer: Renderer::new(sample_rate),
        rx,
        garbage: gtx,
        playing: false,
        position: 0.0,
        cpu_load: 0.0,
        fall: Meters::fall(BLOCK, sample_rate),
        left: vec![0.0; BLOCK],
        right: vec![0.0; BLOCK],
        shared,
    };
    (controller, processor)
}

/// The control side of a realtime engine. Not for the audio thread: it allocates. Every call
/// also drops garbage the audio thread returned; call [`Controller::poll`] now and then (for
/// example with each meter frame) if nothing else is called.
pub struct Controller {
    sample_rate: f32,
    syncer: Syncer,
    tx: rtrb::Producer<Msg>,
    garbage: rtrb::Consumer<Garbage>,
    /// Messages that did not fit the ring yet, in order.
    pending: VecDeque<Msg>,
    shared: Arc<Shared>,
}

impl Controller {
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Brings the audio thread in step with `project` (devices created here, not there). Call
    /// after every change; only what changed is sent.
    pub fn set_project(&mut self, project: &Project) {
        let p = self.syncer.prepare(project);
        self.send(Msg::Update(p));
    }

    /// Starts playback from the current position.
    pub fn play(&mut self) {
        self.send(Msg::Play);
    }

    /// Stops playback where it is; notes release, effect tails ring out.
    pub fn stop(&mut self) {
        self.send(Msg::Stop);
    }

    pub fn seek(&mut self, beats: Beats) {
        self.send(Msg::Seek(beats));
    }

    /// Silences everything at once: notes and effect tails.
    pub fn panic(&mut self) {
        self.send(Msg::Panic);
    }

    /// Plays a note on a track's instrument now (live input, auditioning), until
    /// [`Controller::note_off`].
    pub fn note_on(&mut self, track: Id, pitch: u8, velocity: f32) {
        self.send(Msg::NoteOn {
            track,
            pitch,
            velocity,
        });
    }

    pub fn note_off(&mut self, track: Id, pitch: u8) {
        self.send(Msg::NoteOff { track, pitch });
    }

    pub fn transport(&self) -> TransportState {
        self.monitor().transport()
    }

    pub fn monitor(&self) -> Monitor {
        Monitor(self.shared.clone())
    }

    /// Drops returned garbage and sends what is still queued.
    pub fn poll(&mut self) {
        while let Ok(g) = self.garbage.pop() {
            drop(g);
        }
        while let Some(m) = self.pending.pop_front() {
            if let Err(rtrb::PushError::Full(m)) = self.tx.push(m) {
                self.pending.push_front(m);
                break;
            }
        }
    }

    fn send(&mut self, msg: Msg) {
        self.pending.push_back(msg);
        self.poll();
    }
}

/// The audio side: owns the renderer and the transport. [`Processor::process`] never allocates,
/// locks or blocks.
pub struct Processor {
    renderer: Renderer,
    rx: rtrb::Consumer<Msg>,
    garbage: rtrb::Producer<Garbage>,
    playing: bool,
    position: Beats,
    cpu_load: f32,
    fall: f32,
    left: Vec<f32>,
    right: Vec<f32>,
    shared: Arc<Shared>,
}

impl Processor {
    pub fn sample_rate(&self) -> f32 {
        self.renderer.sample_rate()
    }

    /// Fills an interleaved output buffer of `channels` channels (left, right, then silence; a
    /// mono output gets the sum).
    pub fn process(&mut self, out: &mut [f32], channels: usize) {
        let t0 = Instant::now();
        self.receive();
        let channels = channels.max(1);
        let frames = out.len() / channels;
        let sr = self.renderer.sample_rate() as f64;
        let mut done = 0;
        while done < frames {
            let mut n = (frames - done).min(BLOCK);
            let bpf = self.renderer.project().tempo_bpm / 60.0 / sr;
            let lp = self
                .renderer
                .project()
                .loop_region
                .filter(|(a, b)| b > a && self.playing && self.position < *b);
            if let Some((_, end)) = lp {
                let to_end = ((end - self.position) / bpf).ceil().max(1.0) as usize;
                n = n.min(to_end);
            }
            let (l, r) = (&mut self.left[..n], &mut self.right[..n]);
            l.fill(0.0);
            r.fill(0.0);
            if self.playing {
                self.renderer.render_block(self.position, l, r);
                self.position += n as f64 * bpf;
                if let Some((start, end)) = lp {
                    if self.position >= end - 1e-9 {
                        self.position = start;
                        self.renderer.release_notes();
                    }
                }
            } else {
                self.renderer.render_idle(l, r);
            }
            self.shared.meters.publish(
                self.renderer.track_levels(),
                self.renderer.master_level(),
                if n == BLOCK {
                    self.fall
                } else {
                    Meters::fall(n, sr as f32)
                },
            );
            let dst = &mut out[done * channels..(done + n) * channels];
            for (i, frame) in dst.chunks_exact_mut(channels).enumerate() {
                let (a, b) = (
                    self.left[i].clamp(-1.0, 1.0),
                    self.right[i].clamp(-1.0, 1.0),
                );
                if channels == 1 {
                    frame[0] = 0.5 * (a + b);
                } else {
                    frame[0] = a;
                    frame[1] = b;
                    frame[2..].fill(0.0);
                }
            }
            done += n;
        }
        out[frames * channels..].fill(0.0);

        let budget = frames as f32 / sr as f32;
        if budget > 0.0 {
            let load = t0.elapsed().as_secs_f32() / budget;
            self.cpu_load += 0.1 * (load - self.cpu_load);
        }
        self.shared.playing.store(self.playing, Relaxed);
        self.shared.position.store(self.position.to_bits(), Relaxed);
        self.shared.cpu_load.store(self.cpu_load.to_bits(), Relaxed);
    }

    fn receive(&mut self) {
        loop {
            // An update is only taken when its garbage has somewhere to go.
            match self.rx.peek() {
                Ok(Msg::Update(_)) if self.garbage.slots() == 0 => return,
                Ok(_) => {}
                Err(_) => return,
            }
            let Ok(msg) = self.rx.pop() else { return };
            match msg {
                Msg::Update(p) => {
                    let g = self.renderer.apply(p);
                    // Cannot fail: a slot was checked above.
                    let _ = self.garbage.push(g);
                }
                Msg::Play => self.playing = true,
                Msg::Stop => {
                    if self.playing {
                        self.playing = false;
                        self.renderer.release_notes();
                    }
                }
                Msg::Seek(beats) => {
                    self.position = beats.max(0.0);
                    if self.playing {
                        self.renderer.release_notes();
                    }
                }
                Msg::Panic => {
                    self.renderer.panic();
                    self.shared.meters.clear();
                }
                Msg::NoteOn {
                    track,
                    pitch,
                    velocity,
                } => self.renderer.note_on(track, pitch, velocity),
                Msg::NoteOff { track, pitch } => self.renderer.note_off(track, pitch),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, Command, NoteSpec, Session, Source, TrackKind};

    fn run(s: &mut Session, cmd: Command) -> Vec<Id> {
        s.execute(&Actor::agent("test"), Source::Api, cmd)
            .unwrap()
            .created
    }

    /// One synth track with a one-beat note at beat 0.
    fn project() -> (Session, Id) {
        let mut s = Session::new(Project::default());
        let t = run(
            &mut s,
            Command::AddTrack {
                name: "A".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        run(
            &mut s,
            Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
                name: None,
            },
        );
        let c = run(
            &mut s,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 4.0,
                name: None,
            },
        )[0];
        run(
            &mut s,
            Command::AddNotes {
                clip: c,
                notes: vec![NoteSpec {
                    pitch: 60,
                    start: 0.0,
                    length: 1.0,
                    velocity: 1.0,
                }],
            },
        );
        (s, t)
    }

    /// Runs `seconds` of stereo output in 512-frame callbacks; returns the peak.
    fn pump(p: &mut Processor, seconds: f64) -> f32 {
        let mut buf = vec![0f32; 1024];
        let mut peak = 0f32;
        for _ in 0..(seconds * 48_000.0 / 512.0) as usize {
            p.process(&mut buf, 2);
            peak = buf.iter().fold(peak, |m, x| m.max(x.abs()));
        }
        peak
    }

    #[test]
    fn plays_stops_and_reports_position() {
        let (s, t) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        assert_eq!(pump(&mut p, 0.1), 0.0, "stopped: silent");
        c.play();
        assert!(pump(&mut p, 0.25) > 0.01);
        let tr = c.transport();
        assert!(tr.playing);
        // 120 bpm, 23 callbacks of 512 frames played: 0.245 s.
        assert!((tr.position_beats - 0.49).abs() < 0.01, "{tr:?}");
        let frame = c.monitor().meters().frame();
        assert!(frame.tracks[&t][0] > 0.01 && frame.master[0] > 0.01);
        c.stop();
        pump(&mut p, 1.0);
        let at = c.transport();
        assert!(!at.playing);
        assert_eq!(pump(&mut p, 0.1), 0.0, "release has rung out");
        assert_eq!(c.transport().position_beats, at.position_beats);
        c.poll();
    }

    #[test]
    fn loops_and_seeks() {
        let (mut s, _) = project();
        run(
            &mut s,
            Command::SetLoopRegion {
                region: Some((0.0, 2.0)),
            },
        );
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.seek(1.5);
        c.play();
        // Just under 2.5 beats from 1.5: wraps at 2.0 once and ends just under 2.0.
        pump(&mut p, 1.25);
        let pos = c.transport().position_beats;
        assert!(pos < 2.0 && pos > 1.8, "{pos}");
        c.seek(0.5);
        pump(&mut p, 0.05);
        assert!(c.transport().position_beats < 0.6);
    }

    #[test]
    fn updates_reach_the_audio_thread_and_garbage_comes_back() {
        let (mut s, t) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.play();
        pump(&mut p, 0.05);
        run(
            &mut s,
            Command::SetTrackMute {
                track: t,
                mute: true,
            },
        );
        c.set_project(s.project());
        assert_eq!(pump(&mut p, 0.05), 0.0, "muted");
        // Far more updates than the ring holds: they queue, and arrive in order.
        for i in 0..(RING * 2) {
            run(
                &mut s,
                Command::SetTrackVolume {
                    track: t,
                    volume_db: -(i as f32 % 10.0),
                },
            );
            c.set_project(s.project());
        }
        run(
            &mut s,
            Command::SetTrackMute {
                track: t,
                mute: false,
            },
        );
        c.set_project(s.project());
        for _ in 0..20 {
            pump(&mut p, 0.05);
            c.poll();
        }
        assert!(c.pending.is_empty());
        assert_eq!(p.renderer.project(), s.project());
    }

    #[test]
    fn live_notes_play_while_stopped() {
        let (s, t) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.note_on(t, 64, 0.8);
        assert!(pump(&mut p, 0.05) > 0.01);
        c.note_off(t, 64);
        pump(&mut p, 1.0);
        assert_eq!(pump(&mut p, 0.05), 0.0);
    }
}
