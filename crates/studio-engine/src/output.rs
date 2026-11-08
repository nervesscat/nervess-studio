//! Realtime output on an audio device (cpal). Feature `realtime`.
//!
//! The audio API ("host") is chosen too: on Linux `alsa` (the default; PipeWire and PulseAudio
//! answer it through their ALSA plugins) or `jack` (JACK, or PipeWire's JACK: the lowest
//! latency on a PipeWire desktop). JACK is loaded at run time, so a build without libjack still
//! runs and simply does not list it.
//!
//! The cpal stream lives on its own thread (streams cannot move between threads on every
//! platform), so [`AudioEngine`] is `Send` and can sit behind the server's state lock.

use crate::realtime::{channel, Controller, Monitor, Processor};
use crate::rt::{self, RealtimeStatus, ThreadSlot};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use std::fmt;
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub struct EngineError(pub String);

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "audio output: {}", self.0)
    }
}

impl std::error::Error for EngineError {}

fn err(e: impl fmt::Display) -> EngineError {
    EngineError(e.to_string())
}

/// The output device a running engine plays on.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct OutputInfo {
    /// The audio API it plays through (`alsa`, `jack`, `coreaudio`, `wasapi`, ...).
    pub host: String,
    pub device: String,
    pub sample_rate: u32,
    pub channels: u16,
    /// How the audio thread is scheduled (see [`crate::rt`]).
    pub realtime: RealtimeStatus,
}

/// Which output to open: an audio API by name (`None`: the platform's default), a device by
/// name (`None`: the default one), a fixed buffer size in frames (`None`: the device's default)
/// and a sample rate (`None`: the device's default). A host or device that is not there falls
/// back to the default; a buffer size outside what the device supports is clamped to its range;
/// a sample rate it does not support falls back to its default rate.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OutputConfig {
    pub host: Option<String>,
    pub device: Option<String>,
    pub buffer_frames: Option<u32>,
    pub sample_rate: Option<u32>,
}

/// An audio API this build knows.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HostInfo {
    /// The name to ask for it by (`alsa`, `jack`, ...).
    pub id: String,
    /// It can be used now (JACK: a JACK server, or PipeWire's JACK, is running).
    pub available: bool,
    /// The one used when none is asked for.
    pub default: bool,
}

/// The name a host is asked for by: cpal's name in lower case (`ALSA` → `alsa`).
fn host_key(id: cpal::HostId) -> String {
    id.name().to_ascii_lowercase()
}

/// The audio APIs compiled in, available or not. A server API (JACK) counts as available only
/// when a client can connect and has an output (cpal says JACK always is: it cannot tell).
pub fn hosts() -> Vec<HostInfo> {
    let available = cpal::available_hosts();
    let default = crate::audio_host::host().id();
    cpal::ALL_HOSTS
        .iter()
        .map(|&id| HostInfo {
            id: host_key(id),
            available: available.contains(&id) && (id == default || has_output(id)),
            default: id == default,
        })
        .collect()
}

/// Whether host `id` opens and offers an output device.
fn has_output(id: cpal::HostId) -> bool {
    cpal::host_from_id(id).is_ok_and(|h| h.default_output_device().is_some())
}

/// The audio API the output last opened on (`None` before it has): audio inputs open on the
/// same one, so that on JACK (or PipeWire's JACK) input and output run on one clock.
static ACTIVE_HOST: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// The audio API the output last opened on.
pub fn active_host() -> Option<String> {
    ACTIVE_HOST
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// The host inputs should use: the one the output plays through, else the default.
pub fn input_host() -> cpal::Host {
    pick_host(active_host().as_deref())
}

/// The host named `want` (any case), or the default host when `want` is `None` or is not
/// available (with a warning).
pub fn pick_host(want: Option<&str>) -> cpal::Host {
    let Some(want) = want.filter(|w| !w.is_empty()) else {
        return crate::audio_host::host();
    };
    let found = cpal::available_hosts()
        .into_iter()
        .find(|&id| host_key(id) == want.to_ascii_lowercase());
    match found.map(cpal::host_from_id) {
        Some(Ok(h))
            if h.default_output_device().is_some() || h.id() == crate::audio_host::host().id() =>
        {
            h
        }
        Some(Ok(_)) => {
            eprintln!("audio output: the {want} host has no output (is its server running?); using the default");
            crate::audio_host::host()
        }
        Some(Err(e)) => {
            eprintln!("audio output: the {want} host did not open ({e}); using the default");
            crate::audio_host::host()
        }
        None => {
            eprintln!("audio output: no {want:?} host is available; using the default");
            crate::audio_host::host()
        }
    }
}

/// The names of the output devices on the studio's audio host ([`crate::audio_host`]).
pub fn output_device_names() -> Vec<String> {
    output_device_names_on(None)
}

/// The names of the output devices on host `host` (`None`: the default host).
pub fn output_device_names_on(host: Option<&str>) -> Vec<String> {
    let host = pick_host(host);
    host.output_devices()
        .map(|ds| ds.filter_map(|d| device_name(&d)).collect())
        .unwrap_or_default()
}

/// The sample rates a device offers among the usual ones, at its default channel count.
fn rates_of(device: &cpal::Device) -> Vec<u32> {
    let channels = device
        .default_output_config()
        .map(|c| c.channels())
        .unwrap_or(2);
    let ranges: Vec<(u32, u32)> = device
        .supported_output_configs()
        .map(|cs| {
            cs.filter(|c| c.channels() == channels)
                .map(|c| (c.min_sample_rate(), c.max_sample_rate()))
                .collect()
        })
        .unwrap_or_default();
    common_rates(&ranges)
}

/// The sample rates a studio offers, inside any of `ranges` (inclusive).
pub const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

fn common_rates(ranges: &[(u32, u32)]) -> Vec<u32> {
    RATES
        .into_iter()
        .filter(|r| ranges.iter().any(|&(lo, hi)| (lo..=hi).contains(r)))
        .collect()
}

/// An output device and what it offers, for a settings dialog.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DeviceDetail {
    pub name: String,
    pub default: bool,
    /// The usual rates it supports (empty when it does not say).
    pub sample_rates: Vec<u32>,
    pub default_sample_rate: Option<u32>,
    /// Its buffer size range in frames, when it has one.
    pub buffer_range: Option<(u32, u32)>,
}

/// The output devices on host `host` (`None`: the default host) with their rates and buffers.
pub fn output_devices_detail(host: Option<&str>) -> Vec<DeviceDetail> {
    let host = pick_host(host);
    let default = host.default_output_device().and_then(|d| device_name(&d));
    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };
    devices
        .filter_map(|d| {
            let name = device_name(&d)?;
            let cfg = d.default_output_config().ok();
            Some(DeviceDetail {
                default: default.as_deref() == Some(name.as_str()),
                sample_rates: rates_of(&d),
                default_sample_rate: cfg.as_ref().map(|c| c.sample_rate()),
                buffer_range: cfg.and_then(|c| match *c.buffer_size() {
                    cpal::SupportedBufferSize::Range { min, max } => Some((min, max)),
                    cpal::SupportedBufferSize::Unknown => None,
                }),
                name,
            })
        })
        .collect()
}

/// The device's configuration at `rate`, keeping its default channels and sample format when
/// it can; `None` when it does not support that rate.
fn config_at(device: &cpal::Device, rate: u32) -> Option<cpal::SupportedStreamConfig> {
    let default = device.default_output_config().ok()?;
    if default.sample_rate() == rate {
        return Some(default);
    }
    let configs: Vec<_> = device.supported_output_configs().ok()?.collect();
    let fits = |c: &&cpal::SupportedStreamConfigRange| {
        c.channels() == default.channels()
            && (c.min_sample_rate()..=c.max_sample_rate()).contains(&rate)
    };
    configs
        .iter()
        .filter(fits)
        .find(|c| c.sample_format() == default.sample_format())
        .or_else(|| configs.iter().find(fits))
        .and_then(|c| c.try_with_sample_rate(rate))
}

fn device_name(d: &cpal::Device) -> Option<String> {
    d.description().ok().map(|d| d.name().to_string())
}

/// A buffer size the device accepts: `asked` clamped to its supported range.
fn fit_buffer(asked: u32, supported: &cpal::SupportedBufferSize) -> u32 {
    match supported {
        cpal::SupportedBufferSize::Range { min, max } if min <= max => asked.clamp(*min, *max),
        _ => asked,
    }
}

/// A running realtime engine: the output stream plus its [`Controller`] (via `Deref`).
/// Dropping it stops the stream.
pub struct AudioEngine {
    controller: Controller,
    info: OutputInfo,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl AudioEngine {
    /// Opens the default output device at its default configuration and starts the stream
    /// (silent until a project is set and played).
    pub fn start() -> Result<Self, EngineError> {
        Self::start_with(&OutputConfig::default())
    }

    /// Opens the output `config` names (see [`OutputConfig`]) and starts the stream.
    pub fn start_with(config: &OutputConfig) -> Result<Self, EngineError> {
        let config = config.clone();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("studio-audio".into())
            .spawn(move || match open(&config) {
                Ok((stream, controller, mut info, slot)) => {
                    // Off the audio thread: it may wait on rtkit.
                    info.realtime =
                        rt::promote_when_ready(&slot, info.sample_rate, Duration::from_secs(1));
                    let _ = ready_tx.send(Ok((controller, info)));
                    // Keep the stream alive until the engine is dropped.
                    let _ = stop_rx.recv();
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(err)?;
        let (controller, info) = ready_rx
            .recv()
            .map_err(|_| EngineError("audio thread exited".into()))??;
        Ok(Self {
            controller,
            info,
            stop: Some(stop_tx),
            thread: Some(thread),
        })
    }

    pub fn info(&self) -> &OutputInfo {
        &self.info
    }

    pub fn monitor(&self) -> Monitor {
        self.controller.monitor()
    }
}

impl std::ops::Deref for AudioEngine {
    type Target = Controller;
    fn deref(&self) -> &Controller {
        &self.controller
    }
}

impl std::ops::DerefMut for AudioEngine {
    fn deref_mut(&mut self) -> &mut Controller {
        &mut self.controller
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[allow(clippy::type_complexity)]
fn open(
    asked: &OutputConfig,
) -> Result<(cpal::Stream, Controller, OutputInfo, Arc<ThreadSlot>), EngineError> {
    let host = pick_host(asked.host.as_deref());
    let host_name = host_key(host.id());
    *ACTIVE_HOST.write().unwrap_or_else(|e| e.into_inner()) = Some(host_name.clone());
    let named = asked.device.as_deref().and_then(|want| {
        let found = host
            .output_devices()
            .ok()
            .and_then(|mut ds| ds.find(|d| device_name(d).as_deref() == Some(want)));
        if found.is_none() {
            eprintln!("audio output: no device named {want:?}; using the default device");
        }
        found
    });
    let device = named
        .or_else(|| host.default_output_device())
        .ok_or_else(|| EngineError("no output device".into()))?;
    let name = device_name(&device).unwrap_or_else(|| "default".into());
    let supported = match asked.sample_rate {
        Some(rate) => match config_at(&device, rate) {
            Some(c) => c,
            None => {
                eprintln!(
                    "audio output: {name} does not play at {rate} Hz; using its default rate"
                );
                device.default_output_config().map_err(err)?
            }
        },
        None => device.default_output_config().map_err(err)?,
    };
    let format = supported.sample_format();
    let mut config = supported.config();
    if let Some(frames) = asked.buffer_frames {
        config.buffer_size = cpal::BufferSize::Fixed(fit_buffer(frames, supported.buffer_size()));
    }
    let info = OutputInfo {
        host: host_name,
        device: name,
        sample_rate: config.sample_rate,
        channels: config.channels,
        realtime: RealtimeStatus::unknown(),
    };
    let slot = Arc::new(ThreadSlot::new());
    let (controller, processor) = channel(config.sample_rate as f32);
    let monitor = controller.monitor();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, config, processor, monitor, slot.clone()),
        SampleFormat::F64 => build::<f64>(&device, config, processor, monitor, slot.clone()),
        SampleFormat::I16 => build::<i16>(&device, config, processor, monitor, slot.clone()),
        SampleFormat::I32 => build::<i32>(&device, config, processor, monitor, slot.clone()),
        SampleFormat::U16 => build::<u16>(&device, config, processor, monitor, slot.clone()),
        other => return Err(EngineError(format!("unsupported sample format {other}"))),
    }?;
    stream.play().map_err(err)?;
    Ok((stream, controller, info, slot))
}

/// A latency the device reported, in frames at `sample_rate` (at least 1, so 0 stays "unknown").
fn latency_frames(d: std::time::Duration, sample_rate: u32) -> u32 {
    ((d.as_secs_f64() * sample_rate as f64).round() as u32).max(1)
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    mut processor: Processor,
    monitor: Monitor,
    slot: Arc<ThreadSlot>,
) -> Result<cpal::Stream, EngineError> {
    let channels = config.channels as usize;
    let sample_rate = config.sample_rate;
    let latency = monitor.clone();
    // Rendered as f32 into a buffer sized here, then converted: no allocation in the callback.
    let mut scratch = vec![0f32; 4096 * channels.max(1)];
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                slot.publish();
                let t = info.timestamp();
                if let Some(d) = t.playback.checked_duration_since(t.callback) {
                    latency.set_output_latency(latency_frames(d, sample_rate));
                }
                for chunk in data.chunks_mut(scratch.len()) {
                    let buf = &mut scratch[..chunk.len()];
                    processor.process(buf, channels);
                    for (o, s) in chunk.iter_mut().zip(buf.iter()) {
                        *o = T::from_sample(*s);
                    }
                }
            },
            move |e: cpal::Error| {
                if e.kind() == cpal::ErrorKind::Xrun {
                    monitor.count_xrun();
                } else if matches!(
                    e.kind(),
                    cpal::ErrorKind::DeviceNotAvailable
                        | cpal::ErrorKind::HostUnavailable
                        | cpal::ErrorKind::StreamInvalidated
                ) {
                    eprintln!("audio output: the device went away ({e})");
                    monitor.mark_device_lost();
                } else {
                    eprintln!("audio output: {e}");
                }
            },
            None,
        )
        .map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn buffer_sizes_fit_the_device() {
        let range = cpal::SupportedBufferSize::Range { min: 64, max: 2048 };
        assert_eq!(fit_buffer(16, &range), 64);
        assert_eq!(fit_buffer(256, &range), 256);
        assert_eq!(fit_buffer(8192, &range), 2048);
        assert_eq!(fit_buffer(512, &cpal::SupportedBufferSize::Unknown), 512);
    }

    #[test]
    fn rates_come_from_the_ranges() {
        assert_eq!(common_rates(&[(44_100, 48_000)]), vec![44_100, 48_000]);
        assert_eq!(common_rates(&[(8_000, 384_000)]), RATES.to_vec());
        assert_eq!(
            common_rates(&[(96_000, 96_000), (44_100, 44_100)]),
            vec![44_100, 96_000]
        );
        assert!(common_rates(&[]).is_empty());
    }

    #[test]
    fn hosts_name_themselves_in_lower_case_and_one_is_default() {
        let hs = hosts();
        assert!(!hs.is_empty());
        assert!(hs.iter().all(|h| h.id == h.id.to_ascii_lowercase()));
        assert_eq!(hs.iter().filter(|h| h.default).count(), 1, "{hs:?}");
        if cfg!(target_os = "linux") {
            assert!(hs.iter().any(|h| h.id == "alsa"));
            assert!(hs.iter().any(|h| h.id == "jack"), "{hs:?}");
        }
    }

    #[test]
    fn inputs_use_the_default_host_until_the_output_opens() {
        if active_host().is_none() {
            assert_eq!(input_host().id(), crate::audio_host::host().id());
        }
    }

    #[test]
    fn an_unknown_host_falls_back_to_the_default() {
        assert_eq!(pick_host(Some("nope")).id(), crate::audio_host::host().id());
        assert_eq!(pick_host(Some("")).id(), crate::audio_host::host().id());
        assert_eq!(pick_host(None).id(), crate::audio_host::host().id());
    }

    #[test]
    fn latencies_convert_to_frames() {
        assert_eq!(latency_frames(Duration::from_millis(10), 48_000), 480);
        assert_eq!(latency_frames(Duration::from_micros(5333), 48_000), 256);
        assert_eq!(latency_frames(Duration::ZERO, 48_000), 1);
    }
}
