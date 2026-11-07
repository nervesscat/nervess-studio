//! Realtime output on the default audio device (cpal). Feature `realtime`.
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
    pub device: String,
    pub sample_rate: u32,
    pub channels: u16,
    /// How the audio thread is scheduled (see [`crate::rt`]).
    pub realtime: RealtimeStatus,
}

/// Which output to open: a device by name (`None`: the default one) and a fixed buffer size in
/// frames (`None`: the device's default). A named device that is not there falls back to the
/// default device; a buffer size outside what the device supports is clamped to its range.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OutputConfig {
    pub device: Option<String>,
    pub buffer_frames: Option<u32>,
}

/// The names of the output devices on the default host.
pub fn output_device_names() -> Vec<String> {
    let host = cpal::default_host();
    host.output_devices()
        .map(|ds| ds.filter_map(|d| device_name(&d)).collect())
        .unwrap_or_default()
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
    let host = cpal::default_host();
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
    let supported = device.default_output_config().map_err(err)?;
    let format = supported.sample_format();
    let mut config = supported.config();
    if let Some(frames) = asked.buffer_frames {
        config.buffer_size = cpal::BufferSize::Fixed(fit_buffer(frames, supported.buffer_size()));
    }
    let info = OutputInfo {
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

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    mut processor: Processor,
    monitor: Monitor,
    slot: Arc<ThreadSlot>,
) -> Result<cpal::Stream, EngineError> {
    let channels = config.channels as usize;
    // Rendered as f32 into a buffer sized here, then converted: no allocation in the callback.
    let mut scratch = vec![0f32; 4096 * channels.max(1)];
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], _| {
                slot.publish();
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

    #[test]
    fn buffer_sizes_fit_the_device() {
        let range = cpal::SupportedBufferSize::Range { min: 64, max: 2048 };
        assert_eq!(fit_buffer(16, &range), 64);
        assert_eq!(fit_buffer(256, &range), 256);
        assert_eq!(fit_buffer(8192, &range), 2048);
        assert_eq!(fit_buffer(512, &cpal::SupportedBufferSize::Unknown), 512);
    }
}
