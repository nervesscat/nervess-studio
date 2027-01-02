//! The transport and the audio output: play/stop/seek drive studio-engine's realtime
//! [`Controller`]; the playhead and meters the UI follows are read back from its [`Monitor`].
//!
//! The engine plays on the default audio device (`AudioEngine`, feature `audio`). When there
//! is none (a headless machine, CI, `--no-audio`), a clock thread drives the same
//! [`Processor`] at real-time pace and throws the samples away, so the transport, loop wraps
//! and meters behave exactly as with a device.
//!
//! [`run`] pushes `{type:"transport"}` (~30/s) while playing and `{type:"meters"}` (~20/s)
//! while anything sounds (stopped: while the UI's meters would show something) to every socket.

use crate::state::AppState;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use studio_core::{Beats, Id, Project};
use studio_engine::profile::Profile;
use studio_engine::realtime::{channel, Controller, Monitor, Processor};
use studio_engine::MeterFrame;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TransportStatus {
    pub playing: bool,
    /// Counting in before a recording: the position is below where it will play from.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub counting_in: bool,
    pub position_beats: Beats,
}

/// Which output to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioMode {
    /// The default device, or the silent clock when there is none.
    #[default]
    Auto,
    /// The silent clock only (tests, headless servers, `--no-audio`).
    Silent,
}

/// The output device and buffer size the next device open asks for (`--audio-device`,
/// `--buffer-size`, `[audio]` in the config file).
static OUTPUT: std::sync::RwLock<(Option<String>, Option<u32>)> =
    std::sync::RwLock::new((None, None));

/// The performance profile the live path starts with and every reopened output keeps: set from
/// `[performance] profile` in the config file, or by the UI and the MCP tools.
static PROFILE: std::sync::RwLock<Profile> = std::sync::RwLock::new(Profile::Balanced);

/// Sets the profile a (re)opened output starts with (see [`Audio::set_profile`]).
pub fn set_startup_profile(profile: Profile) {
    *PROFILE.write().unwrap_or_else(|e| e.into_inner()) = profile;
}

/// The profile now, as the audio side reads it.
fn startup_profile() -> Profile {
    *PROFILE.read().unwrap_or_else(|e| e.into_inner())
}

/// The buffer a device output asks for: the one set on the command line or in the config file,
/// else the profile's (see [`Knobs::buffer_frames`]).
fn wanted_buffer(profile: Profile) -> Option<u32> {
    OUTPUT
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .1
        .or(Some(profile.knobs().buffer_frames))
}

/// Viewers of a spectrum on screen, summed over the open sockets (see [`spectrum_view`]).
static SPECTRUM_VIEWS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Records that a socket started (`shown`) or stopped showing a spectrum, and tells the engine
/// whether one is on screen at all. Takes the audio lock only.
pub fn spectrum_view(st: &AppState, shown: bool) {
    // Counted under the audio lock, so the count and the engine's flag change together.
    let mut audio = st.audio.lock().unwrap();
    let n = if shown {
        SPECTRUM_VIEWS.fetch_add(1, Ordering::Relaxed) + 1
    } else {
        SPECTRUM_VIEWS
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                Some(n.saturating_sub(1))
            })
            .unwrap_or(0)
            .saturating_sub(1)
    };
    audio.set_spectrum_wanted(n > 0);
}

/// Sets the device (by name; `None` is the default) and the buffer size in frames (`None` is
/// the live profile's `buffer_frames` knob) that opening the output asks for from now on.
pub fn set_output(device: Option<String>, buffer_frames: Option<u32>) {
    *OUTPUT.write().unwrap_or_else(|e| e.into_inner()) = (device, buffer_frames);
}

/// The output device and buffer size asked for (`None`: the defaults).
pub fn output_choice() -> (Option<String>, Option<u32>) {
    OUTPUT.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The audio API (`alsa`, `jack`, ...) and sample rate the next device open asks for
/// (`--audio-host`, `--sample-rate`, `[audio]` in the config file); `None`: the defaults.
static BACKEND: std::sync::RwLock<(Option<String>, Option<u32>)> =
    std::sync::RwLock::new((None, None));

/// Sets the audio API (by name; `None` is the platform's default) and the sample rate (`None`
/// is the device's default) that opening the output asks for from now on.
pub fn set_backend(host: Option<String>, sample_rate: Option<u32>) {
    *BACKEND.write().unwrap_or_else(|e| e.into_inner()) = (host, sample_rate);
}

/// The audio API and sample rate asked for (`None`: the defaults).
pub fn backend_choice() -> (Option<String>, Option<u32>) {
    BACKEND.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The audio APIs this build has, `{id, available, default}` (none without audio output).
pub fn output_hosts() -> Vec<Value> {
    #[cfg(feature = "audio")]
    return studio_engine::output::hosts()
        .into_iter()
        .map(|h| serde_json::to_value(h).unwrap_or(Value::Null))
        .collect();
    #[cfg(not(feature = "audio"))]
    Vec::new()
}

/// The output devices on `host` (`None`: the one asked for) with the rates and buffer range
/// each offers, `{name, default, sample_rates, default_sample_rate, buffer_range}`.
pub fn output_devices_detail(host: Option<&str>) -> Vec<Value> {
    #[cfg(feature = "audio")]
    {
        let asked = backend_choice().0;
        return studio_engine::output::output_devices_detail(host.or(asked.as_deref()))
            .into_iter()
            .map(|d| serde_json::to_value(d).unwrap_or(Value::Null))
            .collect();
    }
    #[cfg(not(feature = "audio"))]
    {
        let _ = host;
        Vec::new()
    }
}

/// The names of the output devices there are now (none when built without audio output).
pub fn output_devices() -> Vec<String> {
    #[cfg(feature = "audio")]
    return studio_engine::output::output_device_names_on(backend_choice().0.as_deref());
    #[cfg(not(feature = "audio"))]
    Vec::new()
}

/// What the studio plays on: `GET /api/audio`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AudioInfo {
    /// The audio API it plays through (`alsa`, `jack`, ...), or `None` on the silent clock.
    pub host: Option<String>,
    /// The device name, or `None` on the silent clock.
    pub device: Option<String>,
    pub sample_rate: u32,
    pub channels: u16,
    /// Why there is no device, when there is none.
    pub fallback: Option<String>,
    /// How the audio thread is scheduled (realtime or not, and how); `None` on the silent clock.
    pub realtime: Option<studio_engine::rt::RealtimeStatus>,
}

/// Sample rate of the silent clock.
const CLOCK_RATE: u32 = 48_000;
/// Frames the clock renders per callback.
const CLOCK_FRAMES: usize = 256;
/// How long the transport shows a seek the engine has not reached yet. The monitor lags the
/// engine by a block or two, and a seek issued right after a play can read the old position.
const SEEK_SHOWN: std::time::Duration = std::time::Duration::from_millis(500);

/// The silent output: a thread calling [`Processor::process`] at real-time pace.
struct Clock {
    controller: Controller,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Clock {
    fn start(sample_rate: u32) -> Self {
        let (controller, processor) = channel(sample_rate as f32);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("studio-clock".into())
            .spawn(move || clock_loop(processor, sample_rate, &flag))
            .ok();
        Self {
            controller,
            stop,
            thread,
        }
    }
}

fn clock_loop(mut p: Processor, sample_rate: u32, stop: &AtomicBool) {
    let mut buf = vec![0f32; CLOCK_FRAMES * 2];
    let t0 = Instant::now();
    let mut rendered: u64 = 0;
    while !stop.load(Ordering::Relaxed) {
        let due = (t0.elapsed().as_secs_f64() * f64::from(sample_rate)) as u64;
        // Far behind (the machine was suspended, a debugger stopped us): skip ahead rather
        // than render seconds of catch-up at once.
        if due > rendered + u64::from(sample_rate) / 4 {
            rendered = due - CLOCK_FRAMES as u64;
        }
        while rendered + CLOCK_FRAMES as u64 <= due {
            p.process(&mut buf, 2);
            rendered += CLOCK_FRAMES as u64;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

enum Output {
    #[cfg(feature = "audio")]
    Device(studio_engine::output::AudioEngine),
    Clock(Clock),
}

/// The transport the routes and the ticker drive.
pub struct Audio {
    out: Output,
    info: AudioInfo,
    monitor: Monitor,
    /// What was last asked for; the engine catches up within a block.
    playing: bool,
    /// How many stops at the end of the song the engine had made when this last looked (see
    /// [`Audio::take_song_end`]).
    song_ends_seen: u64,
    /// The engine stopped itself at the end of the song and the ticker has not announced it.
    song_end_pending: bool,
    /// Whether the engine was last told to run past the end of the song (during a recording).
    run_past_end: bool,
    /// A seek the engine has not shown yet: its target, and when it was asked for. Shown until
    /// the engine reaches it, has played past it, or [`SEEK_SHOWN`] has passed.
    seek: Option<(Beats, Instant)>,
    mode: AudioMode,
    /// The engine's position when it last moved, and when: a playing engine that stops moving
    /// has lost its device.
    moved: (Beats, Instant),
    /// Where audio clips' relative sample paths resolve (see [`Audio::set_sample_dir`]).
    sample_dir: Option<std::path::PathBuf>,
    /// A count-in the engine has not started yet: where it counts from.
    count_from: Option<Beats>,
    /// The buffer the device was asked for when it opened (see [`Audio::buffer_changed`]).
    asked_buffer: Option<u32>,
}

/// A playing engine whose position has not moved for this long has stalled.
const STALL: Duration = Duration::from_millis(1500);

impl Audio {
    pub fn open(mode: AudioMode) -> Self {
        let mut a = Self::open_output(mode);
        a.mode = mode;
        let profile = *PROFILE.read().unwrap_or_else(|e| e.into_inner());
        a.ctl().set_profile(profile);
        // A reopened engine starts with no spectrum flag: a view still on screen keeps it.
        let viewed = SPECTRUM_VIEWS.load(Ordering::Relaxed) > 0;
        a.ctl().set_spectrum_wanted(viewed);
        a
    }

    /// The live path's performance profile.
    pub fn profile(&mut self) -> Profile {
        self.ctl().profile()
    }

    /// Sets the live path's performance profile, and the one the next opened output starts with.
    /// Takes effect within a block; offline renders never read it.
    pub fn set_profile(&mut self, profile: Profile) {
        set_startup_profile(profile);
        self.ctl().set_profile(profile);
    }

    /// Whether a spectrum view is on screen (see [`spectrum_view`]).
    pub fn set_spectrum_wanted(&mut self, wanted: bool) {
        self.ctl().set_spectrum_wanted(wanted);
    }

    /// Whether the device should be reopened because the profile now asks for another buffer
    /// than the one it was opened with. Only a device output counts: the silent clock has none.
    /// Never true twice for the same request, so a device that refuses a size is not reopened
    /// over and over.
    pub fn buffer_changed(&self) -> bool {
        matches!(self.out, Output::Device(_))
            && wanted_buffer(startup_profile()) != self.asked_buffer
    }

    fn open_output(mode: AudioMode) -> Self {
        let fallback = match mode {
            AudioMode::Silent => "silent output asked for".to_string(),
            AudioMode::Auto => match Self::device() {
                Ok(a) => return a,
                Err(e) => {
                    tracing::warn!("no audio output ({e}); playing on a silent clock");
                    e
                }
            },
        };
        Self::silent(fallback)
    }

    #[cfg(feature = "audio")]
    fn device() -> Result<Self, String> {
        let device = OUTPUT.read().unwrap_or_else(|e| e.into_inner()).0.clone();
        let asked_buffer = wanted_buffer(startup_profile());
        let (host, sample_rate) = backend_choice();
        let config = studio_engine::output::OutputConfig {
            host,
            device,
            buffer_frames: asked_buffer,
            sample_rate,
        };
        let engine = studio_engine::output::AudioEngine::start_with(&config).map_err(|e| e.0)?;
        let i = engine.info().clone();
        if i.realtime.via == "none" {
            eprintln!(
                "audio output: the audio thread runs at {} (see nervess doctor)",
                i.realtime.describe()
            );
        }
        let monitor = engine.monitor();
        let mut a = Self::with(
            Output::Device(engine),
            monitor,
            AudioInfo {
                host: Some(i.host),
                device: Some(i.device),
                sample_rate: i.sample_rate,
                channels: i.channels,
                fallback: None,
                realtime: Some(i.realtime),
            },
        );
        a.asked_buffer = asked_buffer;
        Ok(a)
    }

    #[cfg(not(feature = "audio"))]
    fn device() -> Result<Self, String> {
        Err("built without audio output".into())
    }

    fn silent(fallback: String) -> Self {
        let clock = Clock::start(CLOCK_RATE);
        let monitor = clock.controller.monitor();
        Self::with(
            Output::Clock(clock),
            monitor,
            AudioInfo {
                host: None,
                device: None,
                sample_rate: CLOCK_RATE,
                channels: 2,
                fallback: Some(fallback),
                realtime: None,
            },
        )
    }

    fn with(out: Output, monitor: Monitor, info: AudioInfo) -> Self {
        let song_ends_seen = monitor.song_ends();
        Self {
            out,
            info,
            monitor,
            playing: false,
            song_ends_seen,
            song_end_pending: false,
            run_past_end: false,
            seek: None,
            mode: AudioMode::Auto,
            moved: (0.0, Instant::now()),
            sample_dir: None,
            count_from: None,
            asked_buffer: None,
        }
    }

    /// Closes the output and opens one again (`mode`, or the same mode as before), keeping the
    /// project, the position and whether it plays: for a new default device, or after the
    /// device went away.
    pub fn reopen(&mut self, mode: Option<AudioMode>, project: &Project) {
        let mode = mode.unwrap_or(self.mode);
        let was = self.status();
        // A stop at the song's end the ticker has not announced yet is still owed to the UI.
        let song_end_pending = self.song_end_pending;
        let sample_dir = self.sample_dir.take();
        // Let go of the device before asking for it again.
        *self = Self::silent("reopening".into());
        *self = Self::open(mode);
        self.song_end_pending = song_end_pending;
        self.set_sample_dir(sample_dir);
        self.set_project(project);
        self.seek(was.position_beats);
        if was.playing {
            self.play();
        }
    }

    /// The output said its device went away: it will not call back again.
    pub fn device_lost(&self) -> bool {
        self.monitor.device_lost()
    }

    /// On the silent clock because the device did not open (not because silence was asked
    /// for): worth trying the device again now and then.
    pub fn waiting_for_device(&self) -> bool {
        self.mode == AudioMode::Auto && self.info.device.is_none()
    }

    /// Whether the engine should be playing but has not moved for a while: its device stopped
    /// calling back (unplugged, taken by another program).
    pub fn stalled(&mut self) -> bool {
        let t = self.monitor.transport();
        let now = Instant::now();
        if !self.playing || t.position_beats != self.moved.0 {
            self.moved = (t.position_beats, now);
            return false;
        }
        now.duration_since(self.moved.1) > STALL
    }

    fn ctl(&mut self) -> &mut Controller {
        match &mut self.out {
            #[cfg(feature = "audio")]
            Output::Device(e) => e,
            Output::Clock(c) => &mut c.controller,
        }
    }

    /// What the studio plays on now: the render workers' results are read as they are.
    pub fn info(&self) -> AudioInfo {
        let mut info = self.info.clone();
        if let Some(r) = info.realtime.as_mut() {
            r.workers = studio_engine::rt::worker_statuses();
        }
        info
    }

    /// Lock-free reads of the engine's transport, load and meters.
    pub fn monitor(&self) -> Monitor {
        self.monitor.clone()
    }

    /// Brings the engine in step with the project; call after every change.
    pub fn set_project(&mut self, project: &Project) {
        self.ctl().set_project(project);
    }

    /// The folder audio clips' relative sample paths resolve against, from the next
    /// [`Audio::set_project`] on. A sample whose resolved path changes is read again.
    pub fn set_sample_dir(&mut self, dir: Option<std::path::PathBuf>) {
        if self.sample_dir != dir {
            self.sample_dir = dir.clone();
            self.ctl().set_sample_dir(dir);
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playing && self.monitor.song_ends() == self.song_ends_seen
    }

    /// Takes in a stop the engine made by itself at the end of the song: what was last asked
    /// for is then "stopped" (the playhead stays at the end).
    fn sync_song_end(&mut self) {
        let ends = self.monitor.song_ends();
        if ends != self.song_ends_seen {
            self.song_ends_seen = ends;
            self.song_end_pending = true;
            self.playing = false;
            self.count_from = None;
        }
    }

    /// Whether the engine stopped itself at the end of the song since this last returned
    /// true: the ticker then pushes the stopped transport to the sockets once.
    pub fn take_song_end(&mut self) -> bool {
        self.sync_song_end();
        std::mem::take(&mut self.song_end_pending)
    }

    /// Lets the transport run past the end of the song (while recording) or stop there (see
    /// [`Controller::set_run_past_end`]).
    pub fn set_run_past_end(&mut self, run: bool) {
        if self.run_past_end != run {
            self.run_past_end = run;
            self.ctl().set_run_past_end(run);
        }
    }

    /// Where the transport is, counting what was just asked for and not yet rendered.
    pub fn status(&mut self) -> TransportStatus {
        self.sync_song_end();
        let engine = self.monitor.transport();
        if engine.playing || !self.playing {
            self.count_from = None;
        }
        if let Some(from) = self.count_from {
            return TransportStatus {
                playing: true,
                counting_in: true,
                position_beats: from,
            };
        }
        let reported = engine.position_beats;
        let position_beats = match self.seek {
            Some((target, asked))
                if reported != target
                    && asked.elapsed() < SEEK_SHOWN
                    && !(self.playing && reported > target) =>
            {
                target
            }
            _ => {
                self.seek = None;
                reported
            }
        };
        TransportStatus {
            playing: self.playing,
            counting_in: self.playing && engine.counting_in,
            position_beats,
        }
    }

    pub fn play(&mut self) -> TransportStatus {
        self.sync_song_end();
        if !self.playing {
            self.playing = true;
            self.ctl().play();
            self.moved = (self.monitor.transport().position_beats, Instant::now());
        }
        self.status()
    }

    /// Plays after `beats` of count-in: the transport runs from `beats` before the current
    /// position (the metronome clicks) and the status says `counting_in` until it gets there.
    pub fn play_after(&mut self, beats: Beats) -> TransportStatus {
        self.sync_song_end();
        if self.playing || !(beats.is_finite() && beats > 0.0) {
            return self.play();
        }
        let at = self.status().position_beats;
        self.playing = true;
        self.count_from = Some(at - beats);
        self.ctl().play_after(beats);
        self.status()
    }

    /// Installs the live hook (metronome, input monitoring) on the audio thread.
    pub fn set_hook(&mut self, hook: Option<Box<dyn studio_engine::realtime::LiveHook>>) {
        self.ctl().set_hook(hook);
    }

    pub fn sample_rate(&self) -> u32 {
        self.info.sample_rate
    }

    pub fn stop(&mut self) -> TransportStatus {
        self.sync_song_end();
        if self.playing {
            self.playing = false;
            self.ctl().stop();
        }
        self.status()
    }

    pub fn toggle(&mut self) -> TransportStatus {
        self.sync_song_end();
        if self.playing {
            self.stop()
        } else {
            self.play()
        }
    }

    pub fn seek(&mut self, beats: Beats) -> TransportStatus {
        let beats = beats.max(0.0);
        let before = self.monitor.transport().position_beats;
        self.seek = Some((beats, Instant::now()));
        self.ctl().seek(beats);
        self.moved = (before, Instant::now());
        self.status()
    }

    /// Silences every note and effect tail at once.
    pub fn panic(&mut self) {
        self.ctl().panic();
    }

    pub fn note_on(&mut self, track: Id, pitch: u8, velocity: f32) {
        self.ctl().note_on(track, pitch, velocity);
    }

    pub fn note_off(&mut self, track: Id, pitch: u8) {
        self.ctl().note_off(track, pitch);
    }

    pub fn pitch_bend(&mut self, track: Id, bend: f32) {
        self.ctl().pitch_bend(track, bend);
    }

    pub fn mod_wheel(&mut self, track: Id, amount: f32) {
        self.ctl().mod_wheel(track, amount);
    }

    /// Drops what the audio thread let go of and sends what is still queued.
    pub fn poll(&mut self) {
        self.ctl().poll();
    }
}

/// The pre-engine name: `Transport::new()` is the silent clock, for embedders and tests built
/// against it. New code calls [`Audio::open`].
pub struct Transport;

impl Transport {
    #[allow(clippy::new_ret_no_self)]
    pub fn new() -> Audio {
        Audio::open(AudioMode::Silent)
    }
}

/// Reopens the output with the current project (blocking: opening a device takes a moment).
pub fn reopen(st: &AppState, mode: Option<AudioMode>) {
    let project = st.studio.lock().unwrap().session.project().clone();
    st.audio.lock().unwrap().reopen(mode, &project);
    st.io.install_hook(&st.audio);
}

pub fn transport_msg(s: TransportStatus) -> Value {
    json!({
        "type": "transport",
        "playing": s.playing,
        "counting_in": s.counting_in,
        "position_beats": s.position_beats,
    })
}

/// Below this (-80 dBFS) a meter shows nothing.
const SILENT: f32 = 1e-4;
/// A few pixels above the bottom of the UI's meter scale (-60 dBFS): -54 dBFS. While stopped,
/// meter frames are streamed only when something reaches it: a tape machine's hiss on the
/// master (-62 dBFS, peaks to -59) would otherwise keep every client drawing frames for ever
/// for a meter that hardly moves. A tail that falls under it falls on in the UI's meters.
const SHOWN: f32 = 2e-3;
/// Gain reduction (dB) a dynamics view shows (it reads to 0.1 dB).
const SHOWN_REDUCTION_DB: f32 = 0.05;

/// `{type:"meters", tracks:{id:[l,r]}, master:[l,r]}` (linear peaks, plus `reduction:{id:dB}`
/// while effects reduce gain), and whether any is lit.
/// The engine's meters as the MCP's `get_meters` reads them (dBFS, the louder channel; `None`
/// below the silence floor). Clears the master's clip flag.
pub fn live_meters(monitor: &Monitor) -> studio_mcp::LiveMeters {
    let levels = monitor.meters().levels();
    monitor.meters().reset_clip();
    let db = |x: [f32; 2]| {
        let x = x[0].max(x[1]);
        (x >= SILENT).then(|| f64::from(studio_engine::analysis::to_db(x)))
    };
    let level = |l: &studio_engine::renderer::Level| studio_mcp::MeterLevel {
        peak_db: db(l.peak),
        rms_db: db(l.rms),
    };
    studio_mcp::LiveMeters {
        playing: monitor.transport().playing,
        tracks: levels
            .tracks
            .iter()
            .map(|(id, l)| (*id, level(l)))
            .collect(),
        master: level(&levels.master),
        clipped: levels.clipped,
    }
}

/// The engine's CPU meters as the MCP's `get_cpu` reads them.
pub fn live_cpu(monitor: &Monitor) -> studio_mcp::LiveCpu {
    let cpu = monitor.meters().cpu();
    let t = monitor.transport();
    let list = |m: &std::collections::BTreeMap<studio_core::Id, f32>| {
        m.iter().map(|(id, x)| (*id, f64::from(*x))).collect()
    };
    studio_mcp::LiveCpu {
        playing: t.playing,
        engine: f64::from(t.cpu_load),
        devices: list(&cpu.devices),
        tracks: list(&cpu.tracks),
        master: f64::from(cpu.master),
    }
}

/// Whether a meter frame is worth streaming: anything above silence while playing; while
/// `stopped`, only what the UI's meters can show (a peak on their scale, gain reduction a
/// dynamics view reads), so a hissing master does not stream for ever.
pub fn lit_frame(frame: &MeterFrame, stopped: bool) -> bool {
    let (floor, reduction) = if stopped {
        (SHOWN, SHOWN_REDUCTION_DB)
    } else {
        (SILENT, f32::MIN_POSITIVE)
    };
    let lit = |p: &[f32; 2]| p[0].max(p[1]) >= floor;
    lit(&frame.master)
        || frame.tracks.values().any(lit)
        || frame.reduction.values().any(|db| *db >= reduction)
}

/// `{type:"meters", tracks:{id:[l,r]}, track_rms:{id:[l,r]}, master:[l,r], master_rms:[l,r], master_analysis:{..}}`
/// (linear peaks and RMS; correlation, balance, width and band levels of the master), plus
/// `cpu:{devices,tracks,master}` (see [`cpu_json`]), and whether any is lit (see [`lit_frame`]).
pub fn meters_msg(monitor: &Monitor, stopped: bool) -> (Value, bool) {
    let frame = monitor.meters().frame();
    let lit = |p: &[f32; 2]| p[0].max(p[1]) >= SILENT;
    let quiet = |p: &[f32; 2]| if lit(p) { *p } else { [0.0; 2] };
    let tracks: serde_json::Map<String, Value> = frame
        .tracks
        .iter()
        .map(|(id, p)| (id.to_string(), json!(quiet(p))))
        .collect();
    let any = lit_frame(&frame, stopped);
    let mut msg = json!({ "type": "meters", "tracks": tracks, "master": quiet(&frame.master) });
    if !frame.track_rms.is_empty() {
        // RMS per track, silenced with its peak, for the mixer's RMS and K-scale meters.
        let rms: serde_json::Map<String, Value> = frame
            .track_rms
            .iter()
            .map(|(id, r)| {
                let lit = frame.tracks.get(id).is_some_and(lit);
                (id.to_string(), json!(if lit { *r } else { [0.0; 2] }))
            })
            .collect();
        msg["track_rms"] = Value::Object(rms);
    }
    let master_lit = lit(&frame.master);
    msg["master_rms"] = json!(if master_lit {
        frame.master_rms
    } else {
        [0.0; 2]
    });
    msg["master_analysis"] = json!(if master_lit {
        frame.master_analysis
    } else {
        Default::default()
    });
    // The master's live loudness (LUFS, dBTP, LU): sent while there is any to show.
    let loudness = monitor.loudness().read();
    if loudness != Default::default() {
        msg["loudness"] = json!(loudness);
    }
    if !frame.reduction.is_empty() {
        // Gain reduction (dB) by device id, for the dynamics views' meters.
        let reduction: serde_json::Map<String, Value> = frame
            .reduction
            .iter()
            .map(|(id, db)| (id.to_string(), json!((db * 10.0).round() / 10.0)))
            .collect();
        msg["reduction"] = Value::Object(reduction);
    }
    if let Some(cpu) = cpu_json(&frame.cpu) {
        msg["cpu"] = cpu;
    }
    (msg, any)
}

/// Below this share of the block budget (0.05%) a device or track is left out of `cpu`.
const CPU_FLOOR: f32 = 5e-4;

/// `{devices:{id:share}, tracks:{id:share}, master:share}`: what each device and track costs
/// the audio thread (share of the block's deadline, 4 decimals), the lightest left out; `None`
/// when nothing costs anything.
fn cpu_json(cpu: &studio_engine::meters::CpuFrame) -> Option<Value> {
    let share = |x: f32| json!((f64::from(x) * 1e4).round() / 1e4);
    let map =
        |m: &std::collections::BTreeMap<studio_core::Id, f32>| -> serde_json::Map<String, Value> {
            m.iter()
                .filter(|(_, x)| **x >= CPU_FLOOR)
                .map(|(id, x)| (id.to_string(), share(*x)))
                .collect()
        };
    let (devices, tracks) = (map(&cpu.devices), map(&cpu.tracks));
    if devices.is_empty() && tracks.is_empty() && (cpu.master.is_nan() || cpu.master < CPU_FLOOR) {
        return None;
    }
    Some(json!({ "devices": devices, "tracks": tracks, "master": share(cpu.master.max(0.0)) }))
}

/// Pushes transport and meter messages to the sockets: the position while playing, the meters
/// while anything sounds (playback, auditioned notes, tails) and one silent frame after.
/// How often the transport and the meters are pushed, for the live profile: `(transport, meters)`
/// periods.
fn push_periods(profile: Profile) -> (Duration, Duration) {
    let k = profile.knobs();
    (
        Duration::from_secs_f64(1.0 / f64::from(k.transport_hz)),
        Duration::from_secs_f64(1.0 / f64::from(k.meter_hz)),
    )
}

fn interval(period: Duration) -> tokio::time::Interval {
    let mut t = tokio::time::interval(period);
    t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    t
}

/// How often the loop checks the profile for a new push rate or buffer size.
const PROFILE_CHECK: Duration = Duration::from_millis(250);

pub async fn run(st: AppState) {
    let mut periods = push_periods(st.audio.lock().unwrap().profile());
    let mut transport_tick = interval(periods.0);
    let mut meter_tick = interval(periods.1);
    let mut profile_tick = interval(PROFILE_CHECK);
    let mut was_lit = false;
    let mut plugins = studio_host::version();
    let mut reconnect = crate::reconnect::Reconnect::new();
    loop {
        tokio::select! {
            _ = profile_tick.tick() => {
                // A profile switch changes the push rates at once; a buffer it asks for reopens
                // the device here (the studio lock is not held), which drops the audio briefly.
                let (wanted, retune) = {
                    let mut a = st.audio.lock().unwrap();
                    (push_periods(a.profile()), a.buffer_changed())
                };
                if wanted != periods {
                    periods = wanted;
                    transport_tick = interval(periods.0);
                    meter_tick = interval(periods.1);
                }
                if retune {
                    let st2 = st.clone();
                    let _ = tokio::task::spawn_blocking(move || reopen(&st2, None)).await;
                }
            }
            _ = transport_tick.tick() => {
                let (status, why) = {
                    let mut a = st.audio.lock().unwrap();
                    a.poll();
                    // The engine stopped at the end of the song: say so once.
                    let ended = a.take_song_end();
                    let playing = a.is_playing();
                    let stalled = playing && a.stalled();
                    let why = reconnect.check(
                        Instant::now(),
                        a.device_lost(),
                        stalled,
                        a.waiting_for_device(),
                    );
                    ((playing || ended).then(|| a.status()), why)
                };
                if let Some(s) = status {
                    st.broadcast(&transport_msg(s));
                }
                // Plugins were scanned again (here or by an agent): the window reads its device
                // list again, and the engine loads what the song was missing.
                if plugins != studio_host::version() {
                    plugins = studio_host::version();
                    let st2 = st.clone();
                    let _ = tokio::task::spawn_blocking(move || st2.changed()).await;
                    st.broadcast(&serde_json::json!({ "type": "devices" }));
                }
                if let Some(why) = why {
                    if why != crate::reconnect::Why::Retry {
                        tracing::warn!("{}", why.describe());
                    }
                    let st2 = st.clone();
                    let _ = tokio::task::spawn_blocking(move || reopen(&st2, None)).await;
                    let a = st.audio.lock().unwrap();
                    let on_device = a.info().device.is_some();
                    if why == crate::reconnect::Why::Retry && on_device {
                        tracing::info!("audio output: {} is back", a.info().device.as_deref().unwrap_or("?"));
                    }
                    reconnect.opened(on_device);
                }
            }
            _ = meter_tick.tick() => {
                let (monitor, playing) = {
                    let a = st.audio.lock().unwrap();
                    (a.monitor(), a.is_playing())
                };
                // Playing: every frame down to silence (the mixer's peak readouts go below the
                // meters' scale). Stopped: only what the meters can show (tails, auditions).
                let (msg, lit) = meters_msg(&monitor, !playing);
                if lit || was_lit {
                    st.broadcast(&msg);
                }
                was_lit = lit;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hissing_master_streams_while_playing_but_not_while_stopped() {
        // Tape hiss on the master, about -62 dBFS, every track silent.
        let hiss = MeterFrame {
            master: [8e-4, 7e-4],
            tracks: [(1, [0.0, 0.0])].into(),
            ..Default::default()
        };
        assert!(lit_frame(&hiss, false));
        assert!(!lit_frame(&hiss, true));
        // A reverb tail on a track that the meters show still streams after stop.
        let tail = MeterFrame {
            tracks: [(1, [0.0, 0.02])].into(),
            ..hiss.clone()
        };
        assert!(lit_frame(&tail, true));
        // A compressor still letting go streams; one at rest (a few thousandths of a dB) does not.
        let letting_go = MeterFrame {
            reduction: [(4, 1.5)].into(),
            ..Default::default()
        };
        assert!(lit_frame(&letting_go, true));
        let at_rest = MeterFrame {
            reduction: [(4, 0.004)].into(),
            ..Default::default()
        };
        assert!(!lit_frame(&at_rest, true));
        assert!(lit_frame(&at_rest, false));
        assert!(!lit_frame(&MeterFrame::default(), false));
    }

    fn wait_until(mut f: impl FnMut() -> bool) -> bool {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(5) {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn a_stopped_seek_shows_its_target_before_the_engine_reaches_it() {
        let mut a = Audio::open(AudioMode::Silent);
        a.set_project(&Project::default());
        a.seek(4.0);
        assert!(wait_until(|| a.status().position_beats == 4.0));
        a.play();
        assert!(wait_until(|| a.status().position_beats > 4.1));
        a.stop();
        // A new project starts at the top: the status says so at once, not after the engine
        // has caught up with the stop and the seek.
        a.seek(0.0);
        assert_eq!(a.status().position_beats, 0.0);
        assert!(wait_until(|| a.status().position_beats == 0.0));
    }

    #[test]
    fn counts_in_from_before_the_position_then_plays_on() {
        let mut a = Audio::open(AudioMode::Silent);
        a.set_project(&Project::default());
        a.seek(8.0);
        assert!(wait_until(|| a.status().position_beats == 8.0));
        // One bar of 4/4 at 120 bpm: two seconds of count-in from beat 4.
        let s = a.play_after(4.0);
        assert!(
            s.playing && s.counting_in && s.position_beats < 8.0,
            "{s:?}"
        );
        assert!(
            wait_until(|| {
                let s = a.status();
                !s.counting_in && s.position_beats > 8.0
            }),
            "{:?}",
            a.status()
        );
        assert!(!a.stop().counting_in);
    }

    #[test]
    fn the_silent_clock_plays_seeks_and_stops() {
        let mut a = Audio::open(AudioMode::Silent);
        assert_eq!(a.info().device, None);
        a.set_project(&Project::default());
        let s = a.seek(8.0);
        assert_eq!(
            s,
            TransportStatus {
                playing: false,
                counting_in: false,
                position_beats: 8.0
            }
        );
        assert!(a.play().playing);
        // 120 bpm: two beats a second, so the playhead leaves 8 within a moment.
        assert!(
            wait_until(|| a.status().position_beats > 8.1),
            "{:?}",
            a.status()
        );
        assert!(!a.stop().playing);
        let m = a.monitor();
        assert!(wait_until(|| !m.transport().playing));
        let at = a.status().position_beats;
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(a.status().position_beats, at, "stopped in place");
        assert!(a.toggle().playing);
        assert!(!a.toggle().playing);
    }

    #[test]
    fn reopening_keeps_the_position_and_playing() {
        let mut a = Audio::open(AudioMode::Silent);
        let p = Project::default();
        a.set_project(&p);
        a.seek(4.0);
        a.play();
        assert!(wait_until(|| a.status().position_beats > 4.05));
        a.reopen(None, &p);
        assert_eq!(a.info().device, None, "still silent");
        let s = a.status();
        assert!(s.playing && s.position_beats >= 4.05, "{s:?}");
        assert!(wait_until(|| a.status().position_beats > s.position_beats));
        assert!(!a.stalled());
        // A transport stopped for longer than the stall time does not look stalled on play.
        a.stop();
        std::thread::sleep(STALL + Duration::from_millis(100));
        a.play();
        assert!(!a.stalled());
    }

    #[test]
    fn silence_asked_for_is_not_retried_and_the_clock_never_loses_its_device() {
        let a = Audio::open(AudioMode::Silent);
        assert!(!a.waiting_for_device());
        assert!(!a.device_lost());
    }

    /// A project that ends at beat 4 (one bar), fast so the tests do not wait.
    fn one_bar_fast() -> Project {
        let mut p = Project {
            tempo_bpm: 960.0,
            ..Project::default()
        };
        p.clips.push(studio_core::Clip {
            id: 1,
            track: 1,
            name: String::new(),
            start: 0.0,
            length: 4.0,
            content: studio_core::ClipContent::Midi { notes: Vec::new() },
            takes: Vec::new(),
            active_take: None,
            link: None,
            controllers: Vec::new(),
            envelopes: Vec::new(),
        });
        p
    }

    #[test]
    fn the_silent_clock_stops_at_the_end_of_the_song_and_says_so_once() {
        let mut a = Audio::open(AudioMode::Silent);
        a.set_project(&one_bar_fast());
        assert!(a.play().playing);
        // 16 beats a second: the bar is over in a quarter of a second.
        assert!(wait_until(|| !a.is_playing()), "{:?}", a.status());
        assert!(a.take_song_end());
        assert!(!a.take_song_end(), "announced once");
        let s = a.status();
        assert!(!s.playing && s.position_beats == 4.0, "{s:?}");
        // Play toggles on again (from the end it runs on) and off.
        assert!(a.toggle().playing);
        assert!(!a.toggle().playing);
    }

    #[test]
    fn a_reopen_keeps_an_unannounced_stop_at_the_end_of_the_song() {
        let mut a = Audio::open(AudioMode::Silent);
        let p = one_bar_fast();
        a.set_project(&p);
        a.play();
        // Wait on the engine's own count, so nothing here takes the stop in first.
        let m = a.monitor();
        assert!(wait_until(|| m.song_ends() == 1));
        a.reopen(Some(AudioMode::Silent), &p);
        assert!(!a.status().playing);
        assert!(a.take_song_end(), "the UI still has to be told");
        assert!(!a.take_song_end());
    }

    #[test]
    fn the_silent_clock_runs_past_the_end_while_recording() {
        let mut a = Audio::open(AudioMode::Silent);
        a.set_project(&one_bar_fast());
        a.set_run_past_end(true);
        a.play();
        assert!(wait_until(|| a.status().position_beats > 6.0));
        assert!(a.is_playing() && !a.take_song_end());
    }

    #[test]
    fn the_silent_clock_wraps_in_the_loop() {
        let mut a = Audio::open(AudioMode::Silent);
        let p = Project {
            tempo_bpm: 960.0,
            loop_region: Some((0.0, 2.0)),
            ..Project::default()
        };
        a.set_project(&p);
        a.play();
        // 16 beats a second over a two-beat loop: it wraps several times.
        let mut max = 0f64;
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(400) {
            max = max.max(a.status().position_beats);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(max > 1.0 && max <= 2.0, "{max}");
    }

    #[test]
    fn cpu_goes_out_rounded_with_the_lightest_left_out() {
        use studio_engine::meters::CpuFrame;
        assert_eq!(cpu_json(&CpuFrame::default()), None);
        let cpu = CpuFrame {
            devices: [(11, 0.031_234), (12, 0.000_1)].into(),
            tracks: [(1, 0.040_06)].into(),
            master: 0.002,
        };
        let v = cpu_json(&cpu).unwrap();
        assert_eq!(v["devices"], serde_json::json!({ "11": 0.0312 }));
        assert_eq!(v["tracks"]["1"], serde_json::json!(0.0401));
        assert_eq!(v["master"], serde_json::json!(0.002));
    }
}
