//! Realtime playback: the control side ([`Controller`]) and the audio side ([`Processor`]) talk
//! over lock-free single-producer rings, so the audio thread never waits on a lock.
//!
//! - The controller prepares project updates off the audio thread ([`Syncer::prepare`]) and sends
//!   them with transport commands (play, stop, seek, live notes) down one ring.
//! - The processor applies them between blocks, renders, and sends what it let go of
//!   ([`Garbage`]) back up another ring, to be dropped on the control side.
//! - Transport position, CPU load and meters are atomics anyone can read through a [`Monitor`].
//!
//! - A [`LiveHook`] (set with [`Controller::set_hook`]) adds live audio after the mix each block:
//!   the metronome, input monitoring, a cue pair of outputs (`studio-io`).
//!
//! [`Processor::process`] is what an audio callback calls; the cpal output in `output.rs`
//! (feature `realtime`) is one such callback. Tests drive the processor directly.

use crate::master_analysis::Analyzer;
use crate::meters::Meters;
use crate::renderer::{tempo_span, Garbage, LiveSound, Prepared, Renderer, Syncer, BLOCK};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{
    AtomicBool, AtomicU32, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::Arc;
use std::time::Instant;
use studio_core::{Beats, Id, Project};

/// Messages queued between the control side and the audio thread.
const RING: usize = 256;

enum Msg {
    Update(Prepared),
    Hook(Option<Box<dyn LiveHook>>),
    Play,
    /// Plays after `beats` of count-in (the position stays put meanwhile).
    PlayAfter(Beats),
    Stop,
    /// Stops and moves back to where playback last started (or was last sought to).
    StopAndReturn,
    Seek(Beats),
    Panic,
    Monitoring(MonitorControls),
    NoteOn {
        track: Id,
        pitch: u8,
        velocity: f32,
    },
    NoteOff {
        track: Id,
        pitch: u8,
    },
    PitchBend {
        track: Id,
        bend: f32,
    },
    ModWheel {
        track: Id,
        amount: f32,
    },
}

/// State the audio thread publishes for everyone else.
struct Shared {
    /// The performance profile the audio thread reads at each callback.
    profile: crate::profile::LiveProfile,
    /// Whether a spectrum view is shown (see [`Controller::set_spectrum_wanted`]).
    spectrum_wanted: AtomicBool,
    playing: AtomicBool,
    counting_in: AtomicBool,
    /// Whether the transport runs on past the end of the song instead of stopping there (set
    /// while a take is being recorded, which may outlast the last clip).
    run_past_end: AtomicBool,
    /// How many times the transport stopped by itself at the end of the song.
    song_ends: AtomicU64,
    position: AtomicU64,
    cpu_load: AtomicU32,
    /// How far what is heard trails the transport (delay compensation), in frames.
    latency: AtomicU32,
    /// The highest unsmoothed load of a callback since the last reset.
    peak_load: AtomicU32,
    /// Callbacks that took longer than the audio they made lasts.
    overloads: AtomicU64,
    xruns: AtomicU64,
    /// The output said its device went away (unplugged, taken, the sound server restarted).
    device_lost: AtomicBool,
    /// Frames from a callback to its first frame reaching the speakers, as the output last
    /// reported it; 0 until it has.
    output_latency: AtomicU32,
    non_finite: AtomicU64,
    /// Frames the output asked for in its last callback (its buffer size; 0 before the first).
    block_frames: AtomicU32,
    /// The [`MonitorControls`] in effect, as bits (mono, dim, cut).
    monitoring: AtomicU32,
    meters: Meters,
    loudness: crate::live_loudness::LiveLoudness,
}

/// Dim lowers the speakers by this much.
pub const DIM_DB: f32 = -20.0;

/// How the speakers are fed, as on a monitor controller: checks for the person listening, not
/// part of the mix. They act on the main outs after the meters (which keep showing the mix) and
/// leave the cue pair alone. Changes glide over a few milliseconds, so toggling does not click.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct MonitorControls {
    /// Both speakers play the mono sum (a mono compatibility check).
    pub mono: bool,
    /// The speakers are [`DIM_DB`] down.
    pub dim: bool,
    /// The speakers are silent.
    pub cut: bool,
}

impl MonitorControls {
    fn bits(self) -> u32 {
        self.mono as u32 | (self.dim as u32) << 1 | (self.cut as u32) << 2
    }

    fn from_bits(b: u32) -> Self {
        Self {
            mono: b & 1 != 0,
            dim: b & 2 != 0,
            cut: b & 4 != 0,
        }
    }

    /// (gain, mono blend) the speakers glide to.
    fn targets(self) -> (f32, f32) {
        let gain = if self.cut {
            0.0
        } else if self.dim {
            10f32.powf(DIM_DB / 20.0)
        } else {
            1.0
        };
        (gain, if self.mono { 1.0 } else { 0.0 })
    }
}

/// The transport as the audio thread last reported it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TransportState {
    pub playing: bool,
    /// Counting in before playing: `position_beats` is then below the start, by what is left.
    pub counting_in: bool,
    pub position_beats: Beats,
    /// Time spent rendering over the time the audio covers (1.0 = the deadline), smoothed.
    pub cpu_load: f32,
    /// Buffer under/overruns the output reported.
    pub xruns: u64,
    /// How far what is heard trails the transport, in frames: the delay compensation the
    /// devices' latency needs (see [`Renderer::output_latency`]).
    pub latency_frames: u32,
}

/// A read-only view of the engine's transport and meters, cheap to clone into other threads.
#[derive(Clone)]
pub struct Monitor(Arc<Shared>);

impl Monitor {
    pub fn transport(&self) -> TransportState {
        TransportState {
            playing: self.0.playing.load(Relaxed),
            counting_in: self.0.counting_in.load(Relaxed),
            position_beats: f64::from_bits(self.0.position.load(Relaxed)),
            cpu_load: f32::from_bits(self.0.cpu_load.load(Relaxed)),
            xruns: self.0.xruns.load(Relaxed),
            latency_frames: self.0.latency.load(Relaxed),
        }
    }

    /// How many times the transport stopped by itself at the end of the song (see
    /// [`Controller::set_run_past_end`]): a change means a playing transport is no longer.
    pub fn song_ends(&self) -> u64 {
        self.0.song_ends.load(Acquire)
    }

    pub fn meters(&self) -> &Meters {
        &self.0.meters
    }

    /// The master's live loudness (LUFS, true peak, range) and its reset.
    pub fn loudness(&self) -> &crate::live_loudness::LiveLoudness {
        &self.0.loudness
    }

    /// Frames per callback the output last asked for: its buffer size, 0 before it ran.
    pub fn block_frames(&self) -> u32 {
        self.0.block_frames.load(Relaxed)
    }

    /// The highest load of a single callback since [`Monitor::reset_dsp_peak`] (1.0 = it took
    /// as long as the audio it made lasts), for the peak mark on a DSP meter.
    pub fn dsp_peak_load(&self) -> f32 {
        f32::from_bits(self.0.peak_load.load(Relaxed))
    }

    /// Callbacks that missed their deadline (took longer than the audio they made lasts):
    /// each is a likely dropout, even when the output reports no xrun.
    pub fn dsp_overloads(&self) -> u64 {
        self.0.overloads.load(Relaxed)
    }

    /// Forgets the peak load and the overload count (clicking the DSP meter).
    pub fn reset_dsp_peak(&self) {
        self.0.peak_load.store(0, Relaxed);
        self.0.overloads.store(0, Relaxed);
    }

    /// The speakers' mono, dim and cut as the audio thread last applied them.
    pub fn monitoring(&self) -> MonitorControls {
        MonitorControls::from_bits(self.0.monitoring.load(Relaxed))
    }

    /// Blocks muted because the mix held a NaN or an infinity (a device that blew up). Each
    /// such block goes out silent and resets every device, so playback recovers by itself;
    /// a count that keeps rising points at a device that keeps blowing up.
    pub fn non_finite_blocks(&self) -> u64 {
        self.0.non_finite.load(Relaxed)
    }

    /// The output's device went away: it will not call back again, so it must be reopened.
    pub fn device_lost(&self) -> bool {
        self.0.device_lost.load(Relaxed)
    }

    /// For the output's error callback: the device is gone.
    pub fn mark_device_lost(&self) {
        self.0.device_lost.store(true, Relaxed);
    }

    /// How many frames after the engine renders them its samples reach the speakers (the
    /// output's buffering plus the driver's and the converter's), as the device last reported
    /// it; `None` before the first callback or when the device does not say. Recording
    /// compensates by this plus the input's latency.
    pub fn output_latency_frames(&self) -> Option<u32> {
        match self.0.output_latency.load(Relaxed) {
            0 => None,
            f => Some(f),
        }
    }

    /// The output latency in milliseconds at the engine's sample rate.
    pub fn output_latency_ms(&self, sample_rate: u32) -> Option<f64> {
        self.output_latency_frames()
            .map(|f| f as f64 * 1000.0 / sample_rate.max(1) as f64)
    }

    /// For the output's callback: the latency it just measured. Atomic store only.
    #[cfg_attr(not(feature = "realtime"), allow(dead_code))]
    pub(crate) fn set_output_latency(&self, frames: u32) {
        self.0.output_latency.store(frames, Relaxed);
    }

    /// For the output's error callback.
    #[cfg_attr(not(feature = "realtime"), allow(dead_code))]
    pub(crate) fn count_xrun(&self) {
        self.0.xruns.fetch_add(1, Relaxed);
    }
}

/// What the audio thread tells a [`LiveHook`] about the block it is rendering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockInfo {
    pub sample_rate: f32,
    pub frames: usize,
    /// The transport is running (playing or counting in).
    pub playing: bool,
    pub counting_in: bool,
    /// Where the block starts; during a count-in this is below the start position.
    pub position_beats: Beats,
    pub beats_per_frame: f64,
    pub tempo_bpm: f64,
    /// Quarter-note beats per bar, from the time signature (6/8 = 3.0).
    pub beats_per_bar: f64,
}

/// Live audio added on the audio thread after the mix: the metronome, input monitoring
/// (`studio-io`). Runs inside [`Processor::process`], so it must not allocate, lock or block.
pub trait LiveHook: Send {
    /// Adds to the main mix (`left`, `right`) and to the cue pair (`cue_left`, `cue_right`,
    /// silent on entry), all `info.frames` long.
    fn process(
        &mut self,
        info: &BlockInfo,
        left: &mut [f32],
        right: &mut [f32],
        cue_left: &mut [f32],
        cue_right: &mut [f32],
    );

    /// The first of the two output channels the cue pair goes to (0-based), if any. Channels the
    /// device does not have are dropped; a cue on channels 0 and 1 mixes into the main outs.
    fn cue_channel(&self) -> Option<usize> {
        None
    }
}

/// A transport position or count-in that cannot wedge the clock: below 0, NaN or infinite is 0,
/// and nothing goes past a day of beats at 999 bpm.
fn finite_beats(beats: Beats) -> Beats {
    if beats.is_finite() {
        beats.clamp(0.0, 999.0 * 60.0 * 24.0)
    } else {
        0.0
    }
}

/// Creates a connected controller and processor for a stream at `sample_rate`.
pub fn channel(sample_rate: f32) -> (Controller, Processor) {
    let (tx, rx) = rtrb::RingBuffer::new(RING);
    // Room for one piece of garbage per queued update, so applying never has to wait on it.
    let (gtx, grx) = rtrb::RingBuffer::new(RING);
    let (htx, hrx) = rtrb::RingBuffer::new(RING);
    let shared = Arc::new(Shared {
        profile: Default::default(),
        spectrum_wanted: AtomicBool::new(false),
        playing: AtomicBool::new(false),
        counting_in: AtomicBool::new(false),
        run_past_end: AtomicBool::new(false),
        song_ends: AtomicU64::new(0),
        position: AtomicU64::new(0f64.to_bits()),
        cpu_load: AtomicU32::new(0),
        latency: AtomicU32::new(0),
        peak_load: AtomicU32::new(0),
        overloads: AtomicU64::new(0),
        xruns: AtomicU64::new(0),
        device_lost: AtomicBool::new(false),
        output_latency: AtomicU32::new(0),
        non_finite: AtomicU64::new(0),
        block_frames: AtomicU32::new(0),
        monitoring: AtomicU32::new(0),
        meters: Meters::default(),
        loudness: Default::default(),
    });
    let mut controller = Controller {
        sample_rate,
        syncer: Syncer::new(sample_rate),
        tx,
        garbage: grx,
        old_hooks: hrx,
        pending: VecDeque::new(),
        shared: shared.clone(),
        last: None,
    };
    // Edits never wait on a sample file: it is decoded on the cache's own thread.
    *controller.syncer.samples() = crate::SampleCache::background();
    let mut renderer = Renderer::new(sample_rate);
    renderer.set_realtime_threads(crate::renderer::default_threads());
    let processor = Processor {
        renderer,
        errors: studio_errors::audio::channel(64),
        rx,
        garbage: gtx,
        old_hooks: htx,
        hook: None,
        playing: false,
        pre_roll: 0.0,
        position: 0.0,
        play_start: 0.0,
        monitoring: MonitorControls::default(),
        speaker_gain: 1.0,
        speaker_mono: 0.0,
        // A one-pole glide with a 5 ms time constant.
        glide: 1.0 - (-1.0 / (0.005 * sample_rate.max(1.0))).exp(),
        cpu_load: 0.0,
        fall: Meters::fall(BLOCK, sample_rate),
        analyzer: Analyzer::new(sample_rate),
        loudness: crate::loudness::LoudnessMeter::new(sample_rate as u32),
        left: vec![0.0; BLOCK],
        right: vec![0.0; BLOCK],
        cue_left: vec![0.0; BLOCK],
        cue_right: vec![0.0; BLOCK],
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
    old_hooks: rtrb::Consumer<Box<dyn LiveHook>>,
    /// Messages that did not fit the ring yet, in order.
    pending: VecDeque<Msg>,
    shared: Arc<Shared>,
    /// The project last sent, prepared again when a sample it uses finishes loading.
    last: Option<Arc<Project>>,
}

impl Controller {
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// The folder audio clips' relative sample paths resolve against (the project's folder).
    /// Takes effect on the next [`Controller::set_project`].
    pub fn set_sample_dir(&mut self, dir: Option<std::path::PathBuf>) {
        self.syncer.samples().set_base_dir(dir);
    }

    /// The sample cache: why a clip's sample failed to load, or [`SampleCache::forget`] to
    /// reload a file that changed on disk.
    ///
    /// [`SampleCache::forget`]: crate::SampleCache::forget
    pub fn samples(&mut self) -> &mut crate::SampleCache {
        self.syncer.samples()
    }

    /// Brings the audio thread in step with `project` (devices created here, not there). Call
    /// after every change; only what changed is sent.
    pub fn set_project(&mut self, project: &Project) {
        let p = self.syncer.prepare(project);
        self.last = Some(Arc::clone(p.project()));
        self.send(Msg::Update(p));
    }

    /// Starts playback from the current position.
    pub fn play(&mut self) {
        self.send(Msg::Play);
    }

    /// Starts playback after `beats` of count-in: the transport runs (a hook's metronome
    /// clicks) from `beats` before the current position, and the project plays from it.
    pub fn play_after(&mut self, beats: Beats) {
        self.send(Msg::PlayAfter(finite_beats(beats)));
    }

    /// Installs (or with `None` removes) the live hook; the one it replaces is dropped here.
    pub fn set_hook(&mut self, hook: Option<Box<dyn LiveHook>>) {
        self.send(Msg::Hook(hook));
    }

    /// Stops playback where it is; notes release, effect tails ring out.
    pub fn stop(&mut self) {
        self.send(Msg::Stop);
    }

    /// Stops and moves back to where playback last started, or was last sought to while
    /// playing: the usual stop of a DAW's transport. Stopped already, it just moves back there.
    pub fn stop_and_return(&mut self) {
        self.send(Msg::StopAndReturn);
    }

    /// Whether the transport runs on past the end of the song. By default it does not: with no
    /// loop region playing, it stops by itself at the end of the last bar that holds a clip
    /// ([`studio_core::Project::song_end_beats`]), the playhead staying there and effect tails
    /// ringing out as after [`Controller::stop`]. Set it while recording, since a take may
    /// outlast the last clip. Playback that starts at or past the end runs on either way.
    pub fn set_run_past_end(&self, run: bool) {
        self.shared.run_past_end.store(run, Relaxed);
    }

    /// Moves the transport (cancelling a count-in). Where it moves to is also where
    /// [`Controller::stop_and_return`] goes back to.
    pub fn seek(&mut self, beats: Beats) {
        self.send(Msg::Seek(beats));
    }

    /// Sets the performance profile of the live path. Offline renders do not read it.
    pub fn set_profile(&mut self, profile: crate::profile::Profile) {
        self.shared.profile.set(profile);
    }

    /// The performance profile of the live path.
    pub fn profile(&self) -> crate::profile::Profile {
        self.shared.profile.get()
    }

    /// Whether a spectrum view is on screen. The master's spectrum is analysed while it is, and
    /// otherwise only in the profiles that always analyse it.
    pub fn set_spectrum_wanted(&self, wanted: bool) {
        self.shared.spectrum_wanted.store(wanted, Relaxed);
    }

    /// Sets what the monitor passes through to the output (the input heard while not recording).
    pub fn set_monitoring(&mut self, controls: MonitorControls) {
        self.send(Msg::Monitoring(controls));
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

    /// Moves a track's pitch wheel, -1..1 (live input); it stays until moved again.
    pub fn pitch_bend(&mut self, track: Id, bend: f32) {
        self.send(Msg::PitchBend { track, bend });
    }

    /// Moves a track's mod wheel, 0..1 (live input).
    pub fn mod_wheel(&mut self, track: Id, amount: f32) {
        self.send(Msg::ModWheel { track, amount });
    }

    pub fn transport(&self) -> TransportState {
        self.monitor().transport()
    }

    pub fn monitor(&self) -> Monitor {
        Monitor(self.shared.clone())
    }

    /// Drops returned garbage, sends what is still queued, and sends clips whose samples have
    /// finished loading. Call it regularly (a few times a second) from the control side.
    pub fn poll(&mut self) {
        while let Ok(g) = self.garbage.pop() {
            drop(g);
        }
        while let Ok(h) = self.old_hooks.pop() {
            drop(h);
        }
        // Samples that finished loading: send the clips that use them.
        if self.syncer.samples().poll_loaded() {
            if let Some(project) = self.last.take() {
                self.set_project(&project);
            }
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
    old_hooks: rtrb::Producer<Box<dyn LiveHook>>,
    hook: Option<Box<dyn LiveHook>>,
    playing: bool,
    /// Beats of count-in left before the position starts moving.
    pre_roll: Beats,
    position: Beats,
    /// Where playback last started or was sought to: where [`Msg::StopAndReturn`] goes back to.
    play_start: Beats,
    monitoring: MonitorControls,
    /// Where the speakers' gain and mono blend are on their glide to `monitoring`'s targets.
    speaker_gain: f32,
    speaker_mono: f32,
    glide: f32,
    cpu_load: f32,
    fall: f32,
    analyzer: Analyzer,
    /// The master's BS.1770 meter; read through `Shared::loudness`.
    loudness: crate::loudness::LoudnessMeter,
    left: Vec<f32>,
    right: Vec<f32>,
    cue_left: Vec<f32>,
    cue_right: Vec<f32>,
    shared: Arc<Shared>,
    /// Audio-side events for the dev error log (see `studio_errors::audio`).
    errors: studio_errors::AudioSender,
}

impl Processor {
    pub fn sample_rate(&self) -> f32 {
        self.renderer.sample_rate()
    }

    /// Applies the live profile's knobs that the audio thread owns: returns sleep, the sound
    /// knobs of the devices (their noise runs only while the transport plays, unless the
    /// profile models it) and the spectrum analysis. Each is a no-op while nothing changed.
    fn apply_profile(&mut self) {
        let k = self.shared.profile.get().knobs();
        self.renderer.set_returns_sleep(k.returns_sleep);
        self.renderer.set_live(LiveSound {
            voice_cap: k.voice_cap,
            oversampling_cap: k.oversampling_cap,
            noise_on: k.noise_while_stopped || self.playing,
        });
        self.analyzer
            .set_spectrum(k.spectrum_when_hidden || self.shared.spectrum_wanted.load(Relaxed));
    }

    /// Fills an interleaved output buffer of `channels` channels (left, right, then silence; a
    /// mono output gets the sum).
    pub fn process(&mut self, out: &mut [f32], channels: usize) {
        // Devices that play hardware (an external instrument) send from here and only here.
        studio_device::midi_out::set_live_thread(true);
        // The whole callback flushes subnormals, not only `Renderer::render`: the master
        // analysis, the loudness meter and the live hook run after it, and their filters fall
        // into subnormal limit cycles on silence (each a microcode assist on Intel cores).
        let _ftz = studio_dsp::FlushDenormals::new();
        let t0 = Instant::now();
        self.receive();
        // After the updates: a device added in this callback takes the live caps from its first block.
        self.apply_profile();
        let channels = channels.max(1);
        let frames = out.len() / channels;
        let sr = self.renderer.sample_rate() as f64;
        let mut done = 0;
        let mut song_ended = false;
        while done < frames {
            let (mut n, bpf) = tempo_span(
                self.renderer.project(),
                self.position,
                (frames - done).min(BLOCK),
                sr,
            );
            let counting_in = self.playing && self.pre_roll > 0.0;
            let lp = self
                .renderer
                .project()
                .loop_region
                .filter(|(a, b)| b > a && self.playing && !counting_in && self.position < *b);
            if let Some((_, end)) = lp {
                let to_end = ((end - self.position) / bpf).ceil().max(1.0) as usize;
                n = n.min(to_end);
            }
            // With no loop to wrap, a transport that started inside the song stops at its end.
            let song_end = (self.playing
                && !counting_in
                && lp.is_none()
                && !self.shared.run_past_end.load(Relaxed))
            .then(|| self.renderer.project().song_end_beats())
            .filter(|end| self.position < *end - 1e-9);
            if let Some(end) = song_end {
                let to_end = ((end - self.position) / bpf).ceil().max(1.0) as usize;
                n = n.min(to_end);
            }
            let block_playing = self.playing;
            if counting_in {
                // End the count-in on a block boundary so the project starts exactly on time.
                let to_start = (self.pre_roll / bpf).ceil().max(1.0) as usize;
                n = n.min(to_start);
            }
            let (l, r) = (&mut self.left[..n], &mut self.right[..n]);
            l.fill(0.0);
            r.fill(0.0);
            let block_start = self.position - self.pre_roll;
            if counting_in {
                self.renderer.render_idle(l, r);
                self.pre_roll -= n as f64 * bpf;
                if self.pre_roll < 1e-9 {
                    self.pre_roll = 0.0;
                }
            } else if self.playing {
                self.renderer.render_block(self.position, l, r);
                self.position += n as f64 * bpf;
                if let Some((start, end)) = lp {
                    if self.position >= end - 1e-9 {
                        self.position = start;
                        self.renderer.release_notes();
                    }
                }
                if let Some(end) = song_end {
                    if self.position >= end - 1e-9 {
                        self.position = end;
                        self.playing = false;
                        self.renderer.release_notes();
                        song_ended = true;
                    }
                }
            } else {
                self.renderer.render_idle(l, r);
            }
            let (cl, cr) = (&mut self.cue_left[..n], &mut self.cue_right[..n]);
            cl.fill(0.0);
            cr.fill(0.0);
            let mut cue = None;
            if let Some(hook) = self.hook.as_mut() {
                let (num, den) = self.renderer.project().time_signature;
                let info = BlockInfo {
                    sample_rate: sr as f32,
                    frames: n,
                    playing: block_playing,
                    counting_in,
                    position_beats: block_start,
                    beats_per_frame: bpf,
                    tempo_bpm: self.renderer.project().tempo_at(block_start.max(0.0)),
                    beats_per_bar: num.max(1) as f64 * 4.0 / den.max(1) as f64,
                };
                hook.process(&info, l, r, cl, cr);
                cue = hook.cue_channel();
            }
            // `clamp` lets a NaN through, and a NaN or infinity at the output is a full-scale
            // burst on some drivers: mute the block and clear the state that produced it.
            let finite = |x: &[f32]| x.iter().all(|v| v.is_finite());
            if !(finite(l) && finite(r) && finite(cl) && finite(cr)) {
                l.fill(0.0);
                r.fill(0.0);
                cl.fill(0.0);
                cr.fill(0.0);
                self.renderer.panic();
                self.shared.non_finite.fetch_add(1, Relaxed);
                self.errors.send(studio_errors::AudioKind::NonFinite, 0, 1);
            }
            self.shared
                .meters
                .publish_reductions(self.renderer.reductions());
            self.shared.meters.publish(
                self.renderer.track_levels(),
                self.renderer.master_level(),
                if n == BLOCK {
                    self.fall
                } else {
                    Meters::fall(n, sr as f32)
                },
            );
            let analysis = self.analyzer.process(&self.left[..n], &self.right[..n]);
            self.shared.meters.publish_analysis(&analysis);
            let (l, r) = (&self.left[..n], &self.right[..n]);
            self.shared.loudness.process(&mut self.loudness, l, r);
            let dst = &mut out[done * channels..(done + n) * channels];
            let (to_gain, to_mono) = self.monitoring.targets();
            for (i, frame) in dst.chunks_exact_mut(channels).enumerate() {
                self.speaker_gain += self.glide * (to_gain - self.speaker_gain);
                self.speaker_mono += self.glide * (to_mono - self.speaker_mono);
                let (l, r) = (self.left[i], self.right[i]);
                let m = 0.5 * (l + r);
                let (g, k) = (self.speaker_gain, self.speaker_mono);
                let (a, b) = (
                    ((l + k * (m - l)) * g).clamp(-1.0, 1.0),
                    ((r + k * (m - r)) * g).clamp(-1.0, 1.0),
                );
                if channels == 1 {
                    frame[0] = 0.5 * (a + b);
                } else {
                    frame[0] = a;
                    frame[1] = b;
                    frame[2..].fill(0.0);
                }
                if let Some(c) = cue {
                    for (ch, x) in [(c, self.cue_left[i]), (c + 1, self.cue_right[i])] {
                        if let Some(s) = frame.get_mut(ch) {
                            *s = (*s + x).clamp(-1.0, 1.0);
                        }
                    }
                }
            }
            done += n;
        }
        out[frames * channels..].fill(0.0);
        // Once per callback: the renderer smooths these over its blocks.
        self.shared.meters.publish_cpu(
            self.renderer.device_cpu(),
            self.renderer.track_cpu(),
            self.renderer.master_cpu(),
        );

        let budget = frames as f32 / sr as f32;
        if budget > 0.0 {
            let load = t0.elapsed().as_secs_f32() / budget;
            self.cpu_load += 0.1 * (load - self.cpu_load);
            let peak = &self.shared.peak_load;
            if load > f32::from_bits(peak.load(Relaxed)) {
                peak.store(load.to_bits(), Relaxed);
            }
            if load > 1.0 {
                self.shared.overloads.fetch_add(1, Relaxed);
            }
        }
        self.shared.playing.store(self.playing, Relaxed);
        self.shared
            .counting_in
            .store(self.playing && self.pre_roll > 0.0, Relaxed);
        self.shared
            .position
            .store((self.position - self.pre_roll).to_bits(), Relaxed);
        self.shared.cpu_load.store(self.cpu_load.to_bits(), Relaxed);
        self.shared
            .block_frames
            .store(u32::try_from(frames).unwrap_or(u32::MAX), Relaxed);
        let latency = self.renderer.output_latency().min(u32::MAX as usize) as u32;
        self.shared.latency.store(latency, Relaxed);
        // Last, after the position and the playing flag it announces: a reader that sees the new
        // count (Acquire) also sees the stopped transport at the bar line.
        if song_ended {
            self.shared.song_ends.fetch_add(1, Release);
        }
    }

    fn receive(&mut self) {
        loop {
            // An update is only taken when its garbage has somewhere to go.
            match self.rx.peek() {
                Ok(Msg::Update(_)) if self.garbage.slots() == 0 => return,
                Ok(Msg::Hook(_)) if self.old_hooks.slots() == 0 => return,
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
                Msg::Hook(h) => {
                    if let Some(old) = std::mem::replace(&mut self.hook, h) {
                        // Cannot fail: a slot was checked above.
                        let _ = self.old_hooks.push(old);
                    }
                }
                Msg::Play => {
                    if !self.playing {
                        self.playing = true;
                        self.play_start = self.position;
                    }
                }
                Msg::PlayAfter(beats) => {
                    if !self.playing {
                        self.playing = true;
                        self.pre_roll = beats;
                        self.play_start = self.position;
                    }
                }
                Msg::Stop => {
                    self.pre_roll = 0.0;
                    if self.playing {
                        self.playing = false;
                        self.renderer.release_notes();
                    }
                }
                Msg::StopAndReturn => {
                    self.pre_roll = 0.0;
                    if self.playing {
                        self.playing = false;
                        self.renderer.release_notes();
                    }
                    self.position = self.play_start;
                }
                Msg::Seek(beats) => {
                    self.position = finite_beats(beats);
                    self.play_start = self.position;
                    self.pre_roll = 0.0;
                    if self.playing {
                        self.renderer.release_notes();
                    }
                }
                Msg::Monitoring(c) => {
                    self.monitoring = c;
                    self.shared.monitoring.store(c.bits(), Relaxed);
                }
                Msg::Panic => {
                    self.renderer.panic();
                    self.analyzer.reset();
                    self.shared.meters.clear();
                    self.shared.loudness.silence();
                }
                Msg::NoteOn {
                    track,
                    pitch,
                    velocity,
                } => self.renderer.note_on(track, pitch, velocity),
                Msg::NoteOff { track, pitch } => self.renderer.note_off(track, pitch),
                Msg::PitchBend { track, bend } => self.renderer.pitch_bend(track, bend),
                Msg::ModWheel { track, amount } => self.renderer.mod_wheel(track, amount),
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
    fn output_latency_is_unknown_until_reported() {
        let (c, _p) = channel(48_000.0);
        let m = c.monitor();
        assert_eq!(m.output_latency_frames(), None);
        assert_eq!(m.output_latency_ms(48_000), None);
        m.set_output_latency(480);
        assert_eq!(m.output_latency_frames(), Some(480));
        assert_eq!(m.output_latency_ms(48_000), Some(10.0));
    }

    #[test]
    fn the_spectrum_is_analysed_while_a_view_shows_it_in_balanced() {
        let (s, _t) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.play();
        // Balanced (the default) analyses the spectrum only while a view shows it.
        pump(&mut p, 0.25);
        let hidden = c.monitor().meters().frame().master_analysis;
        assert!(hidden.bands.iter().all(|&b| b == 0.0), "{hidden:?}");
        assert!(hidden.correlation > 0.5, "the stereo figures are kept");
        c.set_spectrum_wanted(true);
        pump(&mut p, 0.25);
        assert!(c
            .monitor()
            .meters()
            .frame()
            .master_analysis
            .bands
            .iter()
            .any(|&b| b > 0.01));
        c.set_profile(crate::profile::Profile::Quality);
        pump(&mut p, 0.25);
        // Quality always analyses it.
        assert!(c
            .monitor()
            .meters()
            .frame()
            .master_analysis
            .bands
            .iter()
            .any(|&b| b > 0.01));
    }

    #[test]
    fn plays_stops_and_reports_position() {
        let (s, t) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.set_spectrum_wanted(true);
        assert_eq!(pump(&mut p, 0.1), 0.0, "stopped: silent");
        c.play();
        assert!(pump(&mut p, 0.25) > 0.01);
        let tr = c.transport();
        assert!(tr.playing);
        // 120 bpm, 23 callbacks of 512 frames played: 0.245 s.
        assert!((tr.position_beats - 0.49).abs() < 0.01, "{tr:?}");
        let frame = c.monitor().meters().frame();
        assert!(frame.tracks[&t][0] > 0.01 && frame.master[0] > 0.01);
        assert!(frame.master_rms[0] > 0.0 && frame.master_analysis.correlation > 0.5);
        assert!(frame.master_analysis.bands.iter().any(|&b| b > 0.01));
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

    /// The test project (a clip over beats 0..4) with a second clip ending at beat 6: the song
    /// ends at the end of bar 2, beat 8.
    fn two_bar_song() -> Session {
        let (mut s, t) = project();
        run(
            &mut s,
            Command::AddMidiClip {
                track: t,
                start: 4.0,
                length: 2.0,
                name: None,
            },
        );
        s
    }

    #[test]
    fn playback_stops_at_the_end_of_the_last_bar() {
        let s = two_bar_song();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.play();
        // 120 bpm: beat 8 is at 4 s. Three seconds in, still playing.
        pump(&mut p, 3.0);
        assert!(c.transport().playing);
        assert_eq!(c.monitor().song_ends(), 0);
        // Five seconds in: stopped at the bar line, and it stays there.
        pump(&mut p, 2.0);
        let t = c.transport();
        assert!(!t.playing && t.position_beats == 8.0, "{t:?}");
        assert_eq!(c.monitor().song_ends(), 1);
        pump(&mut p, 1.0);
        let t = c.transport();
        assert!(!t.playing && t.position_beats == 8.0, "{t:?}");
        assert_eq!(c.monitor().song_ends(), 1, "stopped once");
        // Playing again from the end does not stop at once: it runs on.
        c.play();
        pump(&mut p, 0.5);
        let t = c.transport();
        assert!(t.playing && t.position_beats > 8.5, "{t:?}");
        assert_eq!(c.monitor().song_ends(), 1);
    }

    #[test]
    fn the_stop_is_exact_whatever_the_callback_size() {
        let s = two_bar_song();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.seek(7.99);
        c.play();
        let mut buf = vec![0f32; 2 * 333];
        for _ in 0..10 {
            p.process(&mut buf, 2);
        }
        let t = c.transport();
        assert!(!t.playing && t.position_beats == 8.0, "{t:?}");
        // Nothing sounds past the end: the last callbacks are silent (the clip held no notes
        // there, and what rang was released).
        pump(&mut p, 0.2);
        assert_eq!(c.transport().position_beats, 8.0);
    }

    #[test]
    fn the_end_is_announced_with_the_stopped_transport_at_the_bar_line() {
        let s = two_bar_song();
        let monitor_and_ctl = {
            let (mut c, p) = channel(48_000.0);
            c.set_project(s.project());
            c.seek(7.9);
            c.play();
            (c, p)
        };
        let (c, mut p) = monitor_and_ctl;
        let monitor = c.monitor();
        // A watcher reads the transport the moment the end is announced, while the callback
        // that made it may still be running (big callbacks make the window wide).
        let watcher = std::thread::spawn(move || {
            while monitor.song_ends() == 0 {
                std::hint::spin_loop();
            }
            monitor.transport()
        });
        let mut buf = vec![0f32; 2 * 20_000];
        for _ in 0..4 {
            p.process(&mut buf, 2);
        }
        let t = watcher.join().unwrap();
        assert!(!t.playing && t.position_beats == 8.0, "{t:?}");
    }

    #[test]
    fn a_loop_region_keeps_looping_instead_of_stopping() {
        let mut s = two_bar_song();
        run(
            &mut s,
            Command::SetLoopRegion {
                region: Some((4.0, 8.0)),
            },
        );
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.seek(4.0);
        c.play();
        // Ten seconds is five bars at 120 bpm: three trips round a two-bar... a one-bar loop.
        pump(&mut p, 10.0);
        let t = c.transport();
        assert!(
            t.playing && t.position_beats >= 4.0 && t.position_beats < 8.0,
            "{t:?}"
        );
        assert_eq!(c.monitor().song_ends(), 0);
    }

    #[test]
    fn a_recording_runs_on_past_the_end() {
        let s = two_bar_song();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.set_run_past_end(true);
        c.play();
        pump(&mut p, 5.0);
        let t = c.transport();
        assert!(t.playing && t.position_beats > 9.5, "{t:?}");
        assert_eq!(c.monitor().song_ends(), 0);
        // The take over, the default is back: the next play from inside the song stops at its end.
        c.stop();
        c.set_run_past_end(false);
        c.seek(6.0);
        c.play();
        pump(&mut p, 2.0);
        assert!(!c.transport().playing);
        assert_eq!(c.monitor().song_ends(), 1);
    }

    #[test]
    fn an_empty_project_or_a_start_past_the_end_plays_on() {
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(&Project::default());
        c.play();
        pump(&mut p, 1.0);
        assert!(c.transport().playing, "nothing to end");
        c.stop();
        let s = two_bar_song();
        c.set_project(s.project());
        c.seek(12.0);
        c.play();
        pump(&mut p, 1.0);
        let t = c.transport();
        assert!(t.playing && t.position_beats > 13.5, "{t:?}");
        assert_eq!(c.monitor().song_ends(), 0);
    }

    #[test]
    fn a_count_in_before_the_song_does_not_end_it() {
        let s = two_bar_song();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.seek(6.0);
        c.play_after(4.0);
        pump(&mut p, 1.0);
        assert!(c.transport().counting_in);
        pump(&mut p, 2.0);
        // Counted in (2 s), then 1 s of playing: beat 8 not yet reached.
        let t = c.transport();
        assert!(t.playing && !t.counting_in, "{t:?}");
        pump(&mut p, 1.5);
        assert!(!c.transport().playing);
    }

    #[test]
    fn stop_and_return_goes_back_to_where_playback_started() {
        let (s, _) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.seek(2.0);
        c.play();
        pump(&mut p, 0.5);
        c.stop_and_return();
        pump(&mut p, 0.05);
        let t = c.transport();
        assert!(!t.playing && t.position_beats == 2.0, "{t:?}");
        // A plain stop stays put; playing again from there makes that the return point.
        c.play();
        pump(&mut p, 0.5);
        c.stop();
        pump(&mut p, 0.05);
        let stopped_at = c.transport().position_beats;
        assert!(stopped_at > 2.9, "{stopped_at}");
        c.play();
        pump(&mut p, 0.5);
        // A seek while playing moves the return point too.
        c.seek(8.0);
        pump(&mut p, 0.5);
        c.stop_and_return();
        pump(&mut p, 0.05);
        assert_eq!(c.transport().position_beats, 8.0);
        // A count-in returns to the start, not to where the count-in began.
        c.play_after(4.0);
        pump(&mut p, 1.0);
        c.stop_and_return();
        pump(&mut p, 0.05);
        assert_eq!(c.transport().position_beats, 8.0);
    }

    /// Adds a constant left-only signal to the mix, and to the cue.
    struct LeftOnly;

    impl LiveHook for LeftOnly {
        fn process(
            &mut self,
            _: &BlockInfo,
            l: &mut [f32],
            _r: &mut [f32],
            cl: &mut [f32],
            _cr: &mut [f32],
        ) {
            l.fill(0.5);
            cl.fill(0.5);
        }

        fn cue_channel(&self) -> Option<usize> {
            Some(2)
        }
    }

    #[test]
    fn a_playing_track_reports_its_share_of_the_deadline() {
        let (s, t) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.play();
        pump(&mut p, 0.25);
        let cpu = c.monitor().meters().cpu();
        let share = cpu.tracks.get(&t).copied().unwrap_or(0.0);
        assert!(share > 0.0 && share < 1.0, "{cpu:?}");
        assert!(c.monitor().meters().frame().cpu.tracks.contains_key(&t));
    }

    #[test]
    fn monitor_controls_change_the_speakers_but_not_the_meters_or_cue() {
        let (s, _) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.set_hook(Some(Box::new(LeftOnly)));
        let mut buf = vec![0f32; 4 * BLOCK];
        let mut settle = |p: &mut Processor| {
            for _ in 0..20 {
                p.process(&mut buf, 4);
            }
            let f = &buf[buf.len() - 4..];
            [f[0], f[1], f[2]]
        };
        assert_eq!(settle(&mut p), [0.5, 0.0, 0.5]);
        let mono = MonitorControls {
            mono: true,
            ..Default::default()
        };
        c.set_monitoring(mono);
        let [l, r, cue] = settle(&mut p);
        assert!(
            (l - 0.25).abs() < 1e-4 && (r - 0.25).abs() < 1e-4,
            "{l} {r}"
        );
        assert_eq!(cue, 0.5, "the cue pair is not monitored");
        assert_eq!(c.monitor().monitoring(), mono);
        c.set_monitoring(MonitorControls {
            dim: true,
            ..Default::default()
        });
        let [l, r, _] = settle(&mut p);
        assert!((l - 0.05).abs() < 1e-4 && r.abs() < 1e-4, "{l} {r}");
        // Toggling glides: the first frame after a cut is still near where it was.
        c.set_monitoring(MonitorControls::default());
        settle(&mut p);
        c.set_monitoring(MonitorControls {
            cut: true,
            ..Default::default()
        });
        let mut one = vec![0f32; 4 * BLOCK];
        p.process(&mut one, 4);
        assert!(one[0] > 0.45, "{}", one[0]);
        let [l, _, cue] = settle(&mut p);
        assert!(l.abs() < 1e-4 && cue == 0.5, "{l}");
    }

    /// Takes far longer than a block lasts.
    struct Slow;

    impl LiveHook for Slow {
        fn process(
            &mut self,
            _: &BlockInfo,
            _: &mut [f32],
            _: &mut [f32],
            _: &mut [f32],
            _: &mut [f32],
        ) {
            // A test hook; blocking here is the point.
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }

    #[test]
    fn the_monitor_reports_the_outputs_block_size() {
        let (s, _) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        assert_eq!(c.monitor().block_frames(), 0);
        let mut buf = vec![0f32; 2 * 128];
        p.process(&mut buf, 2);
        assert_eq!(c.monitor().block_frames(), 128);
        let mut buf = vec![0f32; 2 * 512];
        p.process(&mut buf, 2);
        assert_eq!(c.monitor().block_frames(), 512);
    }

    #[test]
    fn a_callback_past_its_deadline_counts_as_an_overload() {
        let (s, _) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        let mut buf = vec![0f32; 2 * BLOCK];
        p.process(&mut buf, 2);
        let m = c.monitor();
        // (A slow debug build may already miss a deadline here; the slow hook surely does.)
        let before = m.dsp_overloads();
        // 15 ms for a block of about 5 ms.
        c.set_hook(Some(Box::new(Slow)));
        p.process(&mut buf, 2);
        assert_eq!(m.dsp_overloads(), before + 1);
        assert!(m.dsp_peak_load() > 2.0, "{}", m.dsp_peak_load());
        m.reset_dsp_peak();
        assert_eq!((m.dsp_overloads(), m.dsp_peak_load()), (0, 0.0));
    }

    #[test]
    fn a_seek_or_count_in_that_is_not_finite_does_not_wedge_the_transport() {
        let (s, _) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.seek(f64::INFINITY);
        pump(&mut p, 0.05);
        assert_eq!(c.transport().position_beats, 0.0);
        c.play_after(f64::INFINITY);
        pump(&mut p, 0.5);
        let t = c.transport();
        assert!(
            t.playing && !t.counting_in && t.position_beats > 0.9,
            "{t:?}"
        );
        c.seek(1e300);
        pump(&mut p, 0.05);
        assert!(c.transport().position_beats.is_finite());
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
        // The mute fades out over a few milliseconds (no click), then it is silent.
        pump(&mut p, 0.02);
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

    /// Counts blocks and samples what it was told; adds a constant to the main mix and the cue.
    struct Probe {
        log: Arc<std::sync::Mutex<Vec<BlockInfo>>>,
        cue: Option<usize>,
    }

    impl LiveHook for Probe {
        fn process(
            &mut self,
            info: &BlockInfo,
            l: &mut [f32],
            _r: &mut [f32],
            cl: &mut [f32],
            cr: &mut [f32],
        ) {
            // A test hook; locking here is fine.
            self.log.lock().unwrap().push(*info);
            l.iter_mut().for_each(|x| *x += 0.25);
            cl.fill(0.5);
            cr.fill(-0.5);
        }

        fn cue_channel(&self) -> Option<usize> {
            self.cue
        }
    }

    #[test]
    fn a_hook_adds_to_the_mix_and_the_cue_pair() {
        let (s, _) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        c.set_hook(Some(Box::new(Probe {
            log: log.clone(),
            cue: Some(2),
        })));
        let mut buf = vec![0f32; 4 * 256];
        p.process(&mut buf, 4);
        assert!(buf
            .chunks(4)
            .all(|f| f[0] == 0.25 && f[2] == 0.5 && f[3] == -0.5));
        let first = log.lock().unwrap()[0];
        assert!(!first.playing && first.beats_per_bar == 4.0 && first.tempo_bpm == 120.0);
        // Replacing the hook hands the old one back to be dropped here.
        c.set_hook(None);
        p.process(&mut buf, 4);
        assert!(buf.iter().all(|x| *x == 0.0));
        c.poll();
        assert_eq!(Arc::strong_count(&log), 1);
    }

    /// Records whether denormals are flushed while the hook runs (it runs after the mix, like
    /// the master analysis), and that the caller's mode is back afterwards.
    struct FlushProbe(Arc<AtomicBool>);

    impl LiveHook for FlushProbe {
        fn process(
            &mut self,
            _: &BlockInfo,
            _: &mut [f32],
            _: &mut [f32],
            _: &mut [f32],
            _: &mut [f32],
        ) {
            let tiny = std::hint::black_box(f32::MIN_POSITIVE) * std::hint::black_box(0.25f32);
            self.0.store(tiny == 0.0, Relaxed);
        }
    }

    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn the_whole_callback_flushes_denormals_and_restores_the_mode() {
        let (s, _) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        let flushed = Arc::new(AtomicBool::new(false));
        c.set_hook(Some(Box::new(FlushProbe(flushed.clone()))));
        let mut buf = vec![0f32; 2 * 256];
        p.process(&mut buf, 2);
        assert!(
            flushed.load(Relaxed),
            "a hook after the mix sees flushed denormals"
        );
        let tiny = std::hint::black_box(f32::MIN_POSITIVE) * std::hint::black_box(0.25f32);
        assert!(
            tiny > 0.0,
            "the caller's float mode is restored after the callback"
        );
    }

    /// Blows up once: writes a NaN and an infinity into its first block.
    struct BlowUp(bool);

    impl LiveHook for BlowUp {
        fn process(
            &mut self,
            _: &BlockInfo,
            l: &mut [f32],
            r: &mut [f32],
            cl: &mut [f32],
            _cr: &mut [f32],
        ) {
            l.fill(0.25);
            r.fill(0.25);
            if !self.0 {
                self.0 = true;
                l[3] = f32::NAN;
                cl[7] = f32::INFINITY;
            }
        }
    }

    #[test]
    fn a_nan_in_the_mix_mutes_the_block_and_is_counted() {
        let (s, _) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        c.set_hook(Some(Box::new(BlowUp(false))));
        let mut buf = vec![1f32; 2 * BLOCK];
        p.process(&mut buf, 2);
        assert!(
            buf.iter().all(|x| *x == 0.0),
            "the bad block goes out silent"
        );
        assert_eq!(c.monitor().non_finite_blocks(), 1);
        p.process(&mut buf, 2);
        assert!(buf.iter().all(|x| *x == 0.25), "the next block plays again");
        assert_eq!(c.monitor().non_finite_blocks(), 1);
    }

    #[test]
    fn count_in_runs_the_clock_then_plays_from_the_start() {
        let (s, _) = project();
        let (mut c, mut p) = channel(48_000.0);
        c.set_project(s.project());
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        c.set_hook(Some(Box::new(Probe {
            log: log.clone(),
            cue: None,
        })));
        c.seek(4.0);
        // One bar at 120 bpm: 2 s of count-in.
        c.play_after(4.0);
        pump(&mut p, 1.0);
        let t = c.transport();
        assert!(t.playing && t.counting_in, "{t:?}");
        assert!((t.position_beats - 2.0).abs() < 0.05, "{t:?}");
        pump(&mut p, 1.5);
        let t = c.transport();
        assert!(
            !t.counting_in && (t.position_beats - 5.0).abs() < 0.05,
            "{t:?}"
        );
        // The block that ends the count-in ends exactly on the start beat.
        let log = log.lock().unwrap();
        let first_played = log
            .iter()
            .position(|b| !b.counting_in && b.playing)
            .unwrap();
        assert!((log[first_played].position_beats - 4.0).abs() < 1e-9);
        assert!(log[0].position_beats.abs() < 1e-9 && log[0].counting_in);
        drop(log);
        c.stop();
        pump(&mut p, 0.05);
        assert!(!c.transport().counting_in);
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

    #[test]
    fn an_audio_clip_joins_once_its_sample_has_loaded() {
        let dir = std::env::temp_dir().join(format!("studio-rt-clip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tone = crate::Stereo {
            sample_rate: 48_000,
            left: vec![0.5; 48_000],
            right: vec![0.5; 48_000],
        };
        crate::wav::write(&dir.join("pad.wav"), &tone).unwrap();
        let mut s = Session::new(Project::default());
        let t = run(
            &mut s,
            Command::AddTrack {
                name: "Audio".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )[0];
        run(
            &mut s,
            Command::AddAudioClip {
                track: t,
                start: 0.0,
                length: 8.0,
                source: "pad.wav".into(),
                name: None,
            },
        );
        let (mut c, mut p) = channel(48_000.0);
        c.set_sample_dir(Some(dir.clone()));
        c.set_project(s.project());
        c.play();
        // The edit did not wait for the file: nothing plays until the loader is done.
        let t0 = std::time::Instant::now();
        while c.samples().is_loading() || c.samples().get("pad.wav").is_none() {
            assert!(t0.elapsed().as_secs() < 10, "loader stuck");
            std::thread::yield_now();
            c.samples().poll_loaded();
        }
        // poll_loaded above took the result in, so a poll would not re-send: do it by hand.
        c.set_project(s.project());
        assert!(pump(&mut p, 0.1) > 0.4);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn poll_sends_the_project_again_when_a_sample_arrives() {
        let dir = std::env::temp_dir().join(format!("studio-rt-poll-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tone = crate::Stereo {
            sample_rate: 48_000,
            left: vec![0.5; 4 * 48_000],
            right: vec![0.5; 4 * 48_000],
        };
        crate::wav::write(&dir.join("pad.wav"), &tone).unwrap();
        let mut s = Session::new(Project::default());
        let t = run(
            &mut s,
            Command::AddTrack {
                name: "Audio".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )[0];
        run(
            &mut s,
            Command::AddAudioClip {
                track: t,
                start: 0.0,
                length: 8.0,
                source: "pad.wav".into(),
                name: None,
            },
        );
        // Loop the clip, so the playhead waits for the (slow, unoptimised) test build's decode.
        run(
            &mut s,
            Command::SetLoopRegion {
                region: Some((0.0, 4.0)),
            },
        );
        let (mut c, mut p) = channel(48_000.0);
        c.set_sample_dir(Some(dir.clone()));
        c.set_project(s.project());
        c.play();
        let t0 = std::time::Instant::now();
        let mut peak = 0.0;
        while peak < 0.4 {
            assert!(t0.elapsed().as_secs() < 10, "the clip never started");
            c.poll();
            peak = pump(&mut p, 0.02);
        }
        std::fs::remove_dir_all(dir).ok();
    }
    #[test]
    fn a_transposed_clip_plays_its_background_render_at_its_pitch() {
        let dir = std::env::temp_dir().join(format!("studio-rt-stretch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tone: Vec<f32> = (0..4 * 48_000)
            .map(|i| (i as f32 * 220.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5)
            .collect();
        let sample = crate::Stereo {
            sample_rate: 48_000,
            left: tone.clone(),
            right: tone,
        };
        crate::wav::write(&dir.join("tone.wav"), &sample).unwrap();
        let mut s = Session::new(Project::default());
        let t = run(
            &mut s,
            Command::AddTrack {
                name: "Audio".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )[0];
        let clip = run(
            &mut s,
            Command::AddAudioClip {
                track: t,
                start: 0.0,
                length: 8.0,
                source: "tone.wav".into(),
                name: None,
            },
        )[0];
        run(
            &mut s,
            Command::SetAudioPitch {
                clip,
                transpose: Some(12.0),
                cents: None,
                preserve_formants: None,
            },
        );
        // Loop the clip's first half, so the playhead waits for the decode and the render.
        run(
            &mut s,
            Command::SetLoopRegion {
                region: Some((0.0, 4.0)),
            },
        );
        let (mut c, mut p) = channel(48_000.0);
        c.set_sample_dir(Some(dir.clone()));
        c.set_project(s.project());
        c.play();
        let t0 = std::time::Instant::now();
        while pump(&mut p, 0.02) < 0.2 {
            assert!(t0.elapsed().as_secs() < 30, "the render never arrived");
            c.poll();
        }
        // The left channel's pitch over half a second, from the mean period between rising zero
        // crossings: 440 Hz, an octave up. Periods far off one (the loop wrap's join) are left out,
        // so it does not matter where the window falls.
        let mut buf = vec![0f32; 1024];
        let mut left: Vec<f32> = Vec::new();
        for _ in 0..(0.5 * 48_000.0 / 512.0) as usize {
            p.process(&mut buf, 2);
            left.extend(buf.iter().step_by(2).copied());
        }
        let rising: Vec<usize> = (1..left.len())
            .filter(|&i| left[i - 1] < 0.0 && left[i] >= 0.0)
            .collect();
        let periods: Vec<f64> = rising
            .windows(2)
            .map(|w| (w[1] - w[0]) as f64)
            .filter(|&d| (80.0..140.0).contains(&d))
            .collect();
        assert!(periods.len() > 150, "{} periods", periods.len());
        let hz = 48_000.0 * periods.len() as f64 / periods.iter().sum::<f64>();
        assert!((hz - 440.0).abs() < 2.0, "{hz:.1} Hz");
        std::fs::remove_dir_all(dir).ok();
    }
}
