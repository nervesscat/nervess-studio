//! Real ports (feature `hardware`): MIDI inputs through midir, audio inputs through cpal.

use crate::audio::{AudioCallback, AudioInputInfo, AudioInputs, AudioStream};
use crate::midi::{MidiCallback, MidiConnection, MidiInputs, MidiPortInfo};
use crate::IoError;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;

fn dev(e: impl std::fmt::Display) -> IoError {
    IoError::Device(e.to_string())
}

/// Gives repeated names a " #2", " #3" so every port has its own id.
fn unique(names: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(names.len());
    for n in names {
        let mut id = n.clone();
        let mut k = 2;
        while out.contains(&id) {
            id = format!("{n} #{k}");
            k += 1;
        }
        out.push(id);
    }
    out
}

/// MIDI inputs through midir (ALSA, CoreMIDI, WinMM).
pub struct MidirInputs;

const CLIENT: &str = "nervess-studio";

fn midir_ports() -> Result<(midir::MidiInput, Vec<(String, midir::MidiInputPort)>), IoError> {
    let input = midir::MidiInput::new(CLIENT).map_err(dev)?;
    let ports = input.ports();
    let names = ports
        .iter()
        .map(|p| input.port_name(p).unwrap_or_else(|_| "MIDI input".into()))
        .collect();
    let ids = unique(names);
    Ok((input, ids.into_iter().zip(ports).collect()))
}

struct MidirConnection(#[allow(dead_code)] midir::MidiInputConnection<()>);

impl MidiConnection for MidirConnection {}

impl MidiInputs for MidirInputs {
    fn ports(&mut self) -> Result<Vec<MidiPortInfo>, IoError> {
        let (_, ports) = midir_ports()?;
        Ok(ports
            .into_iter()
            .filter(|(id, _)| !id.starts_with(CLIENT))
            .map(|(id, _)| MidiPortInfo {
                name: id.clone(),
                id,
            })
            .collect())
    }

    fn connect(
        &mut self,
        port: &str,
        mut on_message: MidiCallback,
    ) -> Result<Box<dyn MidiConnection>, IoError> {
        let (mut input, ports) = midir_ports()?;
        // Active sensing would wake us hundreds of times a minute for nothing; clock is kept
        // for following a master (live input drops it otherwise, before anything else).
        input.ignore(midir::Ignore::ActiveSense);
        let (_, p) = ports
            .into_iter()
            .find(|(id, _)| id == port)
            .ok_or_else(|| IoError::NoSuchPort(port.into()))?;
        let conn = input
            .connect(
                &p,
                "nervess-studio-in",
                move |micros, bytes, _| on_message(micros, bytes),
                (),
            )
            .map_err(dev)?;
        Ok(Box::new(MidirConnection(conn)))
    }
}

/// Audio inputs through the audio API the output plays through (cpal's default host until the
/// output has opened), so input and output share a clock where the API has one (JACK). Each
/// stream lives on its own thread (cpal streams cannot move between threads everywhere), so the
/// handle is `Send`.
pub struct CpalInputs;

fn input_devices() -> Result<Vec<(String, cpal::Device)>, IoError> {
    let host = studio_engine::output::input_host();
    let devices: Vec<cpal::Device> = host.input_devices().map_err(dev)?.collect();
    let names = devices
        .iter()
        .map(|d| {
            d.description()
                .map(|d| d.name().to_string())
                .unwrap_or_else(|_| "Audio input".into())
        })
        .collect();
    Ok(unique(names).into_iter().zip(devices).collect())
}

impl AudioInputs for CpalInputs {
    fn devices(&mut self) -> Result<Vec<AudioInputInfo>, IoError> {
        Ok(input_devices()?
            .into_iter()
            .filter_map(|(id, d)| {
                let c = d.default_input_config().ok()?;
                Some(AudioInputInfo {
                    name: id.clone(),
                    id,
                    channels: c.channels(),
                    sample_rate: c.sample_rate(),
                })
            })
            .collect())
    }

    fn open(
        &mut self,
        device: &str,
        on_samples: AudioCallback,
    ) -> Result<Box<dyn AudioStream>, IoError> {
        let device = device.to_string();
        let latency = Arc::new(AtomicU32::new(0));
        let lat = latency.clone();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("studio-audio-in".into())
            .spawn(move || match open_input(&device, on_samples, lat) {
                Ok((stream, rate, channels)) => {
                    let _ = ready_tx.send(Ok((rate, channels)));
                    let _ = stop_rx.recv();
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(dev)?;
        let (rate, channels) = ready_rx
            .recv()
            .map_err(|_| IoError::Device("audio input thread exited".into()))??;
        Ok(Box::new(CpalStream {
            rate,
            channels,
            latency,
            stop: Some(stop_tx),
            thread: Some(thread),
        }))
    }
}

struct CpalStream {
    rate: u32,
    channels: u16,
    /// The input latency in frames the callback last measured (0: not yet).
    latency: Arc<AtomicU32>,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl AudioStream for CpalStream {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn latency_frames(&self) -> Option<u32> {
        match self.latency.load(Relaxed) {
            0 => None,
            f => Some(f),
        }
    }
}

impl Drop for CpalStream {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn open_input(
    device: &str,
    cb: AudioCallback,
    latency: Arc<AtomicU32>,
) -> Result<(cpal::Stream, u32, u16), IoError> {
    let (_, d) = input_devices()?
        .into_iter()
        .find(|(id, _)| id == device)
        .ok_or_else(|| IoError::NoSuchPort(device.into()))?;
    let supported = d.default_input_config().map_err(dev)?;
    let format = supported.sample_format();
    let config = supported.config();
    let (rate, channels) = (config.sample_rate, config.channels);
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&d, config, cb, latency),
        SampleFormat::F64 => build::<f64>(&d, config, cb, latency),
        SampleFormat::I16 => build::<i16>(&d, config, cb, latency),
        SampleFormat::I32 => build::<i32>(&d, config, cb, latency),
        SampleFormat::U16 => build::<u16>(&d, config, cb, latency),
        other => {
            return Err(IoError::Device(format!(
                "unsupported sample format {other}"
            )))
        }
    }?;
    stream.play().map_err(dev)?;
    Ok((stream, rate, channels))
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut cb: AudioCallback,
    latency: Arc<AtomicU32>,
) -> Result<cpal::Stream, IoError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let rate = config.sample_rate;
    // Converted into a buffer sized here: no allocation in the callback.
    let mut scratch = vec![0f32; 8192 * channels.max(1)];
    device
        .build_input_stream::<T, _, _>(
            config,
            move |data: &[T], info: &cpal::InputCallbackInfo| {
                let t = info.timestamp();
                if let Some(d) = t.callback.checked_duration_since(t.capture) {
                    let f = (d.as_secs_f64() * rate as f64).round() as u32;
                    latency.store(f.max(1), Relaxed);
                }
                for chunk in data.chunks(scratch.len()) {
                    let buf = &mut scratch[..chunk.len()];
                    for (o, s) in buf.iter_mut().zip(chunk) {
                        *o = s.to_sample::<f32>();
                    }
                    cb(buf, channels);
                }
            },
            |e: cpal::Error| eprintln!("audio input: {e}"),
            None,
        )
        .map_err(dev)
}

#[cfg(test)]
mod tests {
    #[test]
    fn repeated_names_get_their_own_ids() {
        let ids = super::unique(vec!["Keys".into(), "Pads".into(), "Keys".into()]);
        assert_eq!(ids, vec!["Keys", "Pads", "Keys #2"]);
    }
}

/// MIDI outputs through midir.
pub struct MidirOutputs;

fn midir_out_ports() -> Result<(midir::MidiOutput, Vec<(String, midir::MidiOutputPort)>), IoError> {
    let output = midir::MidiOutput::new(CLIENT).map_err(dev)?;
    let ports = output.ports();
    let names = ports
        .iter()
        .map(|p| output.port_name(p).unwrap_or_else(|_| "MIDI output".into()))
        .collect();
    let ids = unique(names);
    Ok((output, ids.into_iter().zip(ports).collect()))
}

struct MidirSender(midir::MidiOutputConnection);

impl crate::midi_out::MidiSender for MidirSender {
    fn send(&mut self, bytes: &[u8]) -> Result<(), IoError> {
        self.0.send(bytes).map_err(dev)
    }
}

impl crate::midi_out::MidiOutputs for MidirOutputs {
    fn ports(&mut self) -> Result<Vec<MidiPortInfo>, IoError> {
        let (_, ports) = midir_out_ports()?;
        Ok(ports
            .into_iter()
            .filter(|(id, _)| !id.starts_with(CLIENT))
            .map(|(id, _)| MidiPortInfo {
                name: id.clone(),
                id,
            })
            .collect())
    }

    fn open(&mut self, port: &str) -> Result<Box<dyn crate::midi_out::MidiSender>, IoError> {
        let (output, ports) = midir_out_ports()?;
        let (_, p) = ports
            .into_iter()
            .find(|(id, _)| id == port)
            .ok_or_else(|| IoError::NoSuchPort(port.into()))?;
        let conn = output.connect(&p, "nervess-studio-out").map_err(dev)?;
        Ok(Box::new(MidirSender(conn)))
    }
}
