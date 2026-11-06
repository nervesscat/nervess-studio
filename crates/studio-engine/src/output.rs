//! Realtime output on the default audio device (cpal). Feature `realtime`.
//!
//! The cpal stream lives on its own thread (streams cannot move between threads on every
//! platform), so [`AudioEngine`] is `Send` and can sit behind the server's state lock.

use crate::realtime::{channel, Controller, Monitor, Processor};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use std::fmt;
use std::sync::mpsc;
use std::thread::JoinHandle;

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
        let (ready_tx, ready_rx) = mpsc::channel();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("studio-audio".into())
            .spawn(move || match open() {
                Ok((stream, controller, info)) => {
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

fn open() -> Result<(cpal::Stream, Controller, OutputInfo), EngineError> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| EngineError("no output device".into()))?;
    let name = device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| "default".into());
    let supported = device.default_output_config().map_err(err)?;
    let format = supported.sample_format();
    let config = supported.config();
    let info = OutputInfo {
        device: name,
        sample_rate: config.sample_rate,
        channels: config.channels,
    };
    let (controller, processor) = channel(config.sample_rate as f32);
    let monitor = controller.monitor();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, config, processor, monitor),
        SampleFormat::F64 => build::<f64>(&device, config, processor, monitor),
        SampleFormat::I16 => build::<i16>(&device, config, processor, monitor),
        SampleFormat::I32 => build::<i32>(&device, config, processor, monitor),
        SampleFormat::U16 => build::<u16>(&device, config, processor, monitor),
        other => return Err(EngineError(format!("unsupported sample format {other}"))),
    }?;
    stream.play().map_err(err)?;
    Ok((stream, controller, info))
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    mut processor: Processor,
    monitor: Monitor,
) -> Result<cpal::Stream, EngineError> {
    let channels = config.channels as usize;
    // Rendered as f32 into a buffer sized here, then converted: no allocation in the callback.
    let mut scratch = vec![0f32; 4096 * channels.max(1)];
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], _| {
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
                } else {
                    eprintln!("audio output: {e}");
                }
            },
            None,
        )
        .map_err(err)
}
