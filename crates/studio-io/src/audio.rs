//! Audio input: devices behind a trait, the input tap (runs on the input device's callback, never
//! allocates), monitoring through the engine's live hook, and recording to WAV.
//!
//! Timing: the tap counts every frame the input delivers. When a recording starts, the
//! recorder pairs that count with the transport position, so frame `n` is at beat
//! `start_beat + (n - start_frame) / sample_rate * tempo / 60` (the tempo is held for the length
//! of a recording). Frames before the recording's start (a count-in) or outside the punch region
//! are not written.

use crate::recorder::RecordSettings;
use crate::IoError;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use studio_core::{AudioTake, Beats, Command, Id};

/// An audio input device as the backend lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AudioInputInfo {
    pub id: String,
    pub name: String,
    pub channels: u16,
    pub sample_rate: u32,
}

/// Called on the input device's thread with interleaved samples and the channel count. This is
/// audio-thread code: it must not allocate, lock or block.
pub type AudioCallback = Box<dyn FnMut(&[f32], usize) + Send>;

/// A running input stream; dropping it stops the stream.
pub trait AudioStream: Send {
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> u16;
    /// Frames from the sound reaching the input to the callback that delivers it (the
    /// converter's, driver's and buffer's delay), as the device last reported; `None` when it
    /// does not say.
    fn latency_frames(&self) -> Option<u32> {
        None
    }
}

/// Where audio inputs come from: cpal with the `hardware` feature, a fake in tests.
pub trait AudioInputs: Send {
    fn devices(&mut self) -> Result<Vec<AudioInputInfo>, IoError>;
    fn open(
        &mut self,
        device: &str,
        on_samples: AudioCallback,
    ) -> Result<Box<dyn AudioStream>, IoError>;
}

/// No audio inputs at all.
pub struct NoAudio;

impl AudioInputs for NoAudio {
    fn devices(&mut self) -> Result<Vec<AudioInputInfo>, IoError> {
        Ok(Vec::new())
    }

    fn open(&mut self, device: &str, _: AudioCallback) -> Result<Box<dyn AudioStream>, IoError> {
        Err(IoError::NoSuchPort(device.into()))
    }
}

/// Which channels of the device are recorded: `first`, and `first + 1` when stereo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct InputChannels {
    pub first: u16,
    pub stereo: bool,
}

/// Room in the capture ring: 2 s of stereo at 96 kHz, drained every few ms.
const CAPTURE: usize = 2 * 96_000 * 2;
/// Room in the monitor ring; the hook keeps at most a few ms of it.
const MONITOR: usize = 8192;

/// How long a punch fades in and out at its edges, so the take does not click where it starts and stops.
const PUNCH_FADE_SECONDS: f64 = 0.005;

/// State shared by the tap, the recorder and the status.
#[derive(Debug, Default)]
struct TapShared {
    frames: AtomicU64,
    capturing: AtomicBool,
    peak_l: AtomicU32,
    peak_r: AtomicU32,
    dropped: AtomicU64,
}

/// What the input callback does with what it gets: picks the channels, measures the peak,
/// feeds the monitor ring and (while capturing) the capture ring, as stereo frames.
pub struct InputTap {
    channels: InputChannels,
    shared: Arc<TapShared>,
    capture: rtrb::Producer<f32>,
    monitor: rtrb::Producer<f32>,
}

impl InputTap {
    /// Processes one callback's interleaved samples.
    pub fn process(&mut self, data: &[f32], channels: usize) {
        let channels = channels.max(1);
        let first = (self.channels.first as usize).min(channels - 1);
        let second = if self.channels.stereo && first + 1 < channels {
            first + 1
        } else {
            first
        };
        let capturing = self.shared.capturing.load(Relaxed);
        let (mut pl, mut pr) = (0f32, 0f32);
        let mut frames = 0u64;
        for frame in data.chunks_exact(channels) {
            let (l, r) = (frame[first], frame[second]);
            pl = pl.max(l.abs());
            pr = pr.max(r.abs());
            frames += 1;
            if self.monitor.slots() >= 2 {
                let _ = self.monitor.push(l);
                let _ = self.monitor.push(r);
            }
            if capturing {
                if self.capture.slots() >= 2 {
                    let _ = self.capture.push(l);
                    let _ = self.capture.push(r);
                } else {
                    self.shared.dropped.fetch_add(1, Relaxed);
                }
            }
        }
        let keep = |a: &AtomicU32, v: f32| {
            let old = f32::from_bits(a.load(Relaxed));
            if v > old {
                a.store(v.to_bits(), Relaxed);
            }
        };
        keep(&self.shared.peak_l, pl);
        keep(&self.shared.peak_r, pr);
        self.shared.frames.fetch_add(frames, Relaxed);
    }
}

/// The control side of an open input: makes the tap, reads levels, records.
pub struct Input {
    shared: Arc<TapShared>,
    capture: rtrb::Consumer<f32>,
    pub sample_rate: u32,
    pub channels: InputChannels,
}

/// Creates the tap for an input stream and the control side that goes with it, and the monitor
/// ring's consumer for the live hook.
pub fn input(sample_rate: u32, channels: InputChannels) -> (InputTap, Input, rtrb::Consumer<f32>) {
    let shared = Arc::new(TapShared::default());
    let (ctx, crx) = rtrb::RingBuffer::new(CAPTURE);
    let (mtx, mrx) = rtrb::RingBuffer::new(MONITOR);
    (
        InputTap {
            channels,
            shared: shared.clone(),
            capture: ctx,
            monitor: mtx,
        },
        Input {
            shared,
            capture: crx,
            sample_rate,
            channels,
        },
        mrx,
    )
}

impl Input {
    /// The peaks since the last call (linear), for a level meter.
    pub fn take_peaks(&self) -> [f32; 2] {
        [
            f32::from_bits(self.shared.peak_l.swap(0, Relaxed)),
            f32::from_bits(self.shared.peak_r.swap(0, Relaxed)),
        ]
    }

    /// Frames the input has delivered so far.
    pub fn frames(&self) -> u64 {
        self.shared.frames.load(Relaxed)
    }
}

/// An audio recording in progress: drains the capture ring into a WAV file.
pub struct AudioRecording {
    track: Id,
    path: PathBuf,
    settings: RecordSettings,
    loop_region: Option<(Beats, Beats)>,
    /// Transport position the recording was asked to start at.
    start: Beats,
    /// The tap's frame count and the transport position at the same moment.
    anchor: (u64, Beats),
    beats_per_second: f64,
    sample_rate: u32,
    /// Frames drained so far (absolute, in the tap's count).
    drained: u64,
    /// Frames written to the file.
    written: u64,
    /// Beat of the first frame in the file.
    file_start: Option<Beats>,
    stereo: bool,
    /// Round-trip latency compensated, in input frames: a captured frame is placed this much
    /// earlier than it arrived, where the performer heard the beat it was played to.
    latency: u64,
    writer: Option<hound::WavWriter<std::io::BufWriter<std::fs::File>>>,
}

fn wav_err(e: hound::Error) -> IoError {
    IoError::Device(format!("recording file: {e}"))
}

impl AudioRecording {
    /// Starts recording `input` onto `track` into a new WAV file at `path`. `position` is the
    /// transport position now (below `start` during a count-in), `tempo_bpm` the project's.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        input: &Input,
        track: Id,
        path: &Path,
        start: Beats,
        position: Beats,
        tempo_bpm: f64,
        settings: RecordSettings,
        loop_region: Option<(Beats, Beats)>,
    ) -> Result<Self, IoError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| IoError::Device(e.to_string()))?;
        }
        let stereo = input.channels.stereo;
        let spec = hound::WavSpec {
            channels: if stereo { 2 } else { 1 },
            sample_rate: input.sample_rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let writer = hound::WavWriter::create(path, spec).map_err(wav_err)?;
        let now = input.frames();
        input.shared.capturing.store(true, Relaxed);
        Ok(Self {
            track,
            path: path.to_path_buf(),
            settings,
            loop_region: loop_region.filter(|(a, b)| b > a && start < *b && start >= *a),
            start,
            anchor: (now, position),
            beats_per_second: tempo_bpm.max(1.0) / 60.0,
            sample_rate: input.sample_rate.max(1),
            drained: now,
            written: 0,
            file_start: None,
            stereo,
            latency: 0,
            writer: Some(writer),
        })
    }

    /// Compensates `frames` of round-trip latency (input plus output, in input frames): what
    /// was played against what was heard lands on the beat it was played to.
    pub fn set_latency(&mut self, frames: u64) {
        self.latency = frames;
    }

    pub fn latency(&self) -> u64 {
        self.latency
    }

    pub fn track(&self) -> Id {
        self.track
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The span frames are kept in: from the start (or punch-in) to the punch-out.
    fn keep(&self) -> (Beats, Beats) {
        let mut from = self.start;
        let mut to = f64::INFINITY;
        if let Some((a, b)) = self.settings.punch() {
            from = from.max(a);
            to = b;
        }
        (from, to)
    }

    /// Writes what the input captured since the last call. Call every few milliseconds.
    pub fn drain(&mut self, input: &mut Input) -> Result<(), IoError> {
        let (from, to) = self.keep();
        let Some(writer) = self.writer.as_mut() else {
            return Ok(());
        };
        let bps = self.beats_per_second / self.sample_rate as f64;
        // Latency compensation: a frame was played that much before it arrived.
        let late = self.settings.audio_offset_seconds() * self.beats_per_second;
        let beat0 = self.anchor.1 - (self.anchor.0 + self.latency) as f64 * bps - late;
        while input.capture.slots() >= 2 {
            let (Ok(l), Ok(r)) = (input.capture.pop(), input.capture.pop()) else {
                break;
            };
            let beat = beat0 + self.drained as f64 * bps;
            self.drained += 1;
            if beat < from || beat >= to {
                continue;
            }
            let mut gain = 1.0f32;
            if let Some((_, po)) = self.settings.punch() {
                // The frames written so far, and the frames left before the punch-out, each
                // over the fade's length, scale the take in from silence and out to it.
                let fade = (PUNCH_FADE_SECONDS * self.sample_rate as f64).max(1.0);
                let into = self.written as f64 / fade;
                let out = (po - beat) / bps / fade;
                gain = into.min(out).clamp(0.0, 1.0) as f32;
            }
            if self.file_start.is_none() {
                // A loop recording's file starts at the loop start, so every pass is a whole
                // loop's length into it.
                let mut at = beat;
                if let (Some((a, _)), None) = (self.loop_region, self.settings.punch()) {
                    let pad = ((beat - a) / bps).round().max(0.0) as u64;
                    for _ in 0..pad {
                        writer.write_sample(0f32).map_err(wav_err)?;
                        if self.stereo {
                            writer.write_sample(0f32).map_err(wav_err)?;
                        }
                    }
                    self.written += pad;
                    at = a;
                }
                self.file_start = Some(at);
            }
            if self.stereo {
                writer.write_sample(l * gain).map_err(wav_err)?;
                writer.write_sample(r * gain).map_err(wav_err)?;
            } else {
                writer.write_sample(l * gain).map_err(wav_err)?;
            }
            self.written += 1;
        }
        Ok(())
    }

    /// Stops capturing, writes the rest, closes the file and returns the `RecordAudio` command
    /// that lands it, or `None` (and no file) if nothing inside the span was recorded.
    pub fn finish(mut self, input: &mut Input) -> Result<Option<Command>, IoError> {
        input.shared.capturing.store(false, Relaxed);
        self.drain(input)?;
        if let Some(w) = self.writer.take() {
            w.finalize().map_err(wav_err)?;
        }
        let Some(file_start) = self.file_start.filter(|_| self.written > 0) else {
            let _ = std::fs::remove_file(&self.path);
            return Ok(None);
        };
        let secs = self.written as f64 / self.sample_rate as f64;
        let file_beats = secs * self.beats_per_second;
        let spb = 1.0 / self.beats_per_second;
        let mut start = file_start;
        let mut length = file_beats;
        let mut takes = Vec::new();
        if let (Some((a, b)), None) = (self.loop_region, self.settings.punch()) {
            let loop_len = b - a;
            if file_beats > loop_len + 1e-6 {
                // One take per pass, each a loop's length into the file.
                let passes = (file_beats / loop_len - 1e-6).ceil() as usize;
                takes = (0..passes)
                    .map(|k| AudioTake {
                        offset_seconds: k as f64 * loop_len * spb,
                    })
                    .collect();
                start = a;
                length = loop_len;
            }
        }
        if let Some((_, po)) = self.settings.punch() {
            length = length.min(po - start);
        }
        Ok(Some(Command::RecordAudio {
            track: self.track,
            start,
            length,
            source: self.path.to_string_lossy().into_owned(),
            mode: self.settings.mode,
            takes,
        }))
    }
}

/// Mixes the monitor ring into the output on the audio thread, keeping its latency low: when
/// more than `max_frames` are waiting (the input runs ahead of the output) the oldest go.
pub struct InputMonitor {
    ring: rtrb::Consumer<f32>,
    pub max_frames: usize,
}

impl InputMonitor {
    pub fn new(ring: rtrb::Consumer<f32>) -> Self {
        Self {
            ring,
            max_frames: 1024,
        }
    }

    /// Adds up to `left.len()` frames times `gain`; `gain == 0` only drains.
    pub fn process(&mut self, gain: f32, left: &mut [f32], right: &mut [f32]) {
        let waiting = self.ring.slots() / 2;
        let need = left.len().min(right.len());
        if waiting > self.max_frames + need {
            for _ in 0..(waiting - self.max_frames - need) * 2 {
                let _ = self.ring.pop();
            }
        }
        for i in 0..need {
            let (Ok(l), Ok(r)) = (self.ring.pop(), self.ring.pop()) else {
                break;
            };
            left[i] += l * gain;
            right[i] += r * gain;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::RecordMode;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("studio-io-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    /// Feeds `seconds` of a ramp on channel 1 of a 2-channel device, draining as it goes.
    fn feed(tap: &mut InputTap, input: &mut Input, rec: &mut AudioRecording, seconds: f64) {
        let block = vec![0.5f32; 2 * 480];
        for _ in 0..(seconds * 100.0).round() as usize {
            tap.process(&block, 2);
            rec.drain(input).unwrap();
        }
    }

    #[test]
    fn latency_compensation_dates_the_input_earlier() {
        let (mut tap, mut input, _mon) = input(
            48_000,
            InputChannels {
                first: 0,
                stereo: false,
            },
        );
        let path = tmp("latency.wav");
        // 120 bpm, 500 ms late: what arrives in the first half second was played before 0.
        let settings = RecordSettings {
            audio_offset_ms: 500.0,
            ..RecordSettings::default()
        };
        let mut rec =
            AudioRecording::start(&input, 9, &path, 0.0, 0.0, 120.0, settings, None).unwrap();
        feed(&mut tap, &mut input, &mut rec, 3.0);
        let Some(Command::RecordAudio { start, length, .. }) = rec.finish(&mut input).unwrap()
        else {
            panic!()
        };
        assert!(start.abs() < 1e-3, "{start}");
        assert!((length - 5.0).abs() < 1e-3, "{length}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn latency_moves_what_was_captured_earlier() {
        let mono = InputChannels {
            first: 0,
            stereo: false,
        };
        let frames = |latency: u64| {
            let (mut tap, mut input, _mon) = input(48_000, mono);
            let path = tmp(&format!("latency-{latency}.wav"));
            let mut rec = AudioRecording::start(
                &input,
                1,
                &path,
                0.0,
                -4.0,
                120.0,
                RecordSettings::default(),
                None,
            )
            .unwrap();
            rec.set_latency(latency);
            assert_eq!(rec.latency(), latency);
            feed(&mut tap, &mut input, &mut rec, 3.0);
            rec.finish(&mut input).unwrap().unwrap();
            let n = hound::WavReader::open(&path).unwrap().len();
            let _ = std::fs::remove_file(&path);
            n
        };
        // 10 ms of round trip: the frame that arrived 10 ms after the downbeat was played on it,
        // so the file starts there and the same input fills 480 frames less from beat 0 on.
        assert_eq!(frames(480), frames(0) - 480);
    }

    #[test]
    fn records_from_the_start_after_a_count_in() {
        let (mut tap, mut input, _mon) = input(
            48_000,
            InputChannels {
                first: 0,
                stereo: false,
            },
        );
        let path = tmp("count-in.wav");
        // 120 bpm, one bar of count-in: the transport is at -4 when recording starts at 0.
        let mut rec = AudioRecording::start(
            &input,
            9,
            &path,
            0.0,
            -4.0,
            120.0,
            RecordSettings::default(),
            None,
        )
        .unwrap();
        feed(&mut tap, &mut input, &mut rec, 3.0); // 2 s count-in + 1 s recorded
        let cmd = rec.finish(&mut input).unwrap().unwrap();
        match cmd {
            Command::RecordAudio {
                track,
                start,
                length,
                takes,
                ..
            } => {
                assert_eq!(track, 9);
                assert!(start.abs() < 1e-9);
                assert!((length - 2.0).abs() < 1e-3, "{length}");
                assert!(takes.is_empty());
            }
            other => panic!("{other:?}"),
        }
        let r = hound::WavReader::open(&path).unwrap();
        assert_eq!(r.spec().channels, 1);
        assert_eq!(r.len(), 48_000);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn loop_recording_pads_to_the_loop_start_and_makes_a_take_per_pass() {
        let (mut tap, mut input, _mon) = input(
            48_000,
            InputChannels {
                first: 0,
                stereo: true,
            },
        );
        let path = tmp("loop.wav");
        // Loop 0..2 (1 s), recording from 1.0: half a pass, then two more passes and a bit.
        let mut rec = AudioRecording::start(
            &input,
            1,
            &path,
            1.0,
            1.0,
            120.0,
            RecordSettings {
                mode: RecordMode::Replace,
                ..Default::default()
            },
            Some((0.0, 2.0)),
        )
        .unwrap();
        feed(&mut tap, &mut input, &mut rec, 2.75);
        match rec.finish(&mut input).unwrap().unwrap() {
            Command::RecordAudio {
                start,
                length,
                takes,
                mode,
                ..
            } => {
                assert_eq!((start, length, mode), (0.0, 2.0, RecordMode::Replace));
                let offs: Vec<_> = takes.iter().map(|t| t.offset_seconds).collect();
                assert_eq!(offs, vec![0.0, 1.0, 2.0, 3.0]);
            }
            other => panic!("{other:?}"),
        }
        let r = hound::WavReader::open(&path).unwrap();
        assert_eq!(r.spec().channels, 2);
        // Half a second of silence, then 2.75 s.
        assert_eq!(r.len() / 2, 24_000 + 132_000);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn punch_keeps_only_the_region_and_nothing_recorded_leaves_no_file() {
        let (mut tap, mut input, _mon) = input(
            48_000,
            InputChannels {
                first: 1,
                stereo: false,
            },
        );
        let path = tmp("punch.wav");
        let settings = RecordSettings {
            punch: Some((1.0, 2.0)),
            ..Default::default()
        };
        let mut rec =
            AudioRecording::start(&input, 1, &path, 0.0, 0.0, 120.0, settings, None).unwrap();
        feed(&mut tap, &mut input, &mut rec, 2.0);
        match rec.finish(&mut input).unwrap().unwrap() {
            Command::RecordAudio { start, length, .. } => {
                assert_eq!(start, 1.0);
                assert!((length - 1.0).abs() < 1e-3);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(hound::WavReader::open(&path).unwrap().len(), 24_000);
        let _ = std::fs::remove_file(&path);

        let path = tmp("empty.wav");
        let rec = AudioRecording::start(&input, 1, &path, 0.0, 0.0, 120.0, settings, None).unwrap();
        assert!(rec.finish(&mut input).unwrap().is_none());
        assert!(!path.exists());
    }

    #[test]
    fn a_punch_fades_its_edges_so_the_take_does_not_click() {
        let (mut tap, mut input, _mon) = input(
            48_000,
            InputChannels {
                first: 1,
                stereo: false,
            },
        );
        let path = tmp("punch-fade.wav");
        let settings = RecordSettings {
            punch: Some((1.0, 2.0)),
            ..Default::default()
        };
        let mut rec =
            AudioRecording::start(&input, 1, &path, 0.0, 0.0, 120.0, settings, None).unwrap();
        feed(&mut tap, &mut input, &mut rec, 2.0);
        rec.finish(&mut input).unwrap().unwrap();
        let samples: Vec<f32> = hound::WavReader::open(&path)
            .unwrap()
            .samples::<f32>()
            .map(|s| s.unwrap())
            .collect();
        let _ = std::fs::remove_file(&path);
        // One beat at 120 bpm is 24 000 frames; the fade is 5 ms (240 frames) at each end.
        assert_eq!(samples.len(), 24_000);
        let mid = samples[12_000].abs();
        assert!(mid > 0.1, "{mid}");
        assert!(samples[0].abs() < 0.01 * mid, "{}", samples[0]);
        assert!(
            (samples[120].abs() - 0.5 * mid).abs() < 0.05 * mid,
            "{}",
            samples[120]
        );
        assert!(samples[23_999].abs() < 0.01 * mid, "{}", samples[23_999]);
    }

    #[test]
    fn the_tap_picks_channels_and_measures_peaks_and_the_monitor_stays_short() {
        let (mut tap, input, mon) = input(
            48_000,
            InputChannels {
                first: 1,
                stereo: false,
            },
        );
        // Three channels; channel 1 carries 0.25.
        let data: Vec<f32> = (0..300).map(|i| [0.9, 0.25, -0.5][i % 3]).collect();
        tap.process(&data, 3);
        assert_eq!(input.take_peaks(), [0.25, 0.25]);
        assert_eq!(input.take_peaks(), [0.0, 0.0]);
        assert_eq!(input.frames(), 100);
        let mut m = InputMonitor::new(mon);
        m.max_frames = 10;
        let (mut l, mut r) = (vec![0f32; 20], vec![0f32; 20]);
        m.process(1.0, &mut l, &mut r);
        assert!(l.iter().all(|x| *x == 0.25), "{l:?}");
        // Only max_frames + one block were kept: nothing more to play.
        let (mut l, mut r) = (vec![0f32; 20], vec![0f32; 20]);
        m.process(1.0, &mut l, &mut r);
        assert!(l[10..].iter().all(|x| *x == 0.0));
    }
}
