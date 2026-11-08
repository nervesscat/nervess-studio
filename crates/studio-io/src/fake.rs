//! Fake ports for tests and for trying the studio without hardware: MIDI inputs you can play
//! into, and an audio input you can feed.

use crate::audio::{AudioCallback, AudioInputInfo, AudioInputs, AudioStream};
use crate::midi::{MidiCallback, MidiConnection, MidiInputs, MidiPortInfo};
use crate::IoError;
use std::sync::{Arc, Mutex};

type Callbacks<T> = Arc<Mutex<Vec<(String, u64, T)>>>;

/// MIDI inputs that exist only in memory. Clone the handle to play into them.
#[derive(Clone, Default)]
pub struct FakeMidi {
    ports: Arc<Mutex<Vec<MidiPortInfo>>>,
    open: Callbacks<MidiCallback>,
    next: Arc<Mutex<u64>>,
}

struct FakeMidiConnection {
    open: Callbacks<MidiCallback>,
    serial: u64,
}

impl MidiConnection for FakeMidiConnection {}

impl Drop for FakeMidiConnection {
    fn drop(&mut self) {
        let mut open = self.open.lock().unwrap();
        open.retain(|(_, s, _)| *s != self.serial);
    }
}

impl FakeMidi {
    pub fn with_ports(names: &[&str]) -> Self {
        let f = Self::default();
        for n in names {
            f.plug(n);
        }
        f
    }

    /// Plugs in a port named `name` (its id is the name).
    pub fn plug(&self, name: &str) {
        self.ports.lock().unwrap().push(MidiPortInfo {
            id: name.into(),
            name: name.into(),
        });
    }

    /// Unplugs port `id`: it is no longer listed, and its open connections stop delivering.
    pub fn unplug(&self, id: &str) {
        self.ports.lock().unwrap().retain(|p| p.id != id);
        self.open.lock().unwrap().retain(|(port, _, _)| port != id);
    }

    /// Sends raw bytes from port `id`, as a controller would. Returns whether it was open.
    pub fn send(&self, id: &str, bytes: &[u8]) -> bool {
        self.send_at(id, 0, bytes)
    }

    /// As [`FakeMidi::send`], stamped `micros` as a backend stamps arrival times.
    pub fn send_at(&self, id: &str, micros: u64, bytes: &[u8]) -> bool {
        let mut open = self.open.lock().unwrap();
        let mut sent = false;
        for (port, _, cb) in open.iter_mut() {
            if port == id {
                cb(micros, bytes);
                sent = true;
            }
        }
        sent
    }

    pub fn open_count(&self) -> usize {
        self.open.lock().unwrap().len()
    }
}

impl MidiInputs for FakeMidi {
    fn ports(&mut self) -> Result<Vec<MidiPortInfo>, IoError> {
        Ok(self.ports.lock().unwrap().clone())
    }

    fn connect(
        &mut self,
        port: &str,
        on_message: MidiCallback,
    ) -> Result<Box<dyn MidiConnection>, IoError> {
        if !self.ports.lock().unwrap().iter().any(|p| p.id == port) {
            return Err(IoError::NoSuchPort(port.into()));
        }
        let serial = {
            let mut n = self.next.lock().unwrap();
            *n += 1;
            *n
        };
        self.open
            .lock()
            .unwrap()
            .push((port.into(), serial, on_message));
        Ok(Box::new(FakeMidiConnection {
            open: self.open.clone(),
            serial,
        }))
    }
}

/// An audio input that exists only in memory. Clone the handle to feed it.
#[derive(Clone)]
pub struct FakeAudio {
    pub info: AudioInputInfo,
    open: Callbacks<AudioCallback>,
    latency: Arc<std::sync::atomic::AtomicU32>,
}

impl FakeAudio {
    pub fn new(name: &str, channels: u16, sample_rate: u32) -> Self {
        Self {
            info: AudioInputInfo {
                id: name.into(),
                name: name.into(),
                channels,
                sample_rate,
            },
            open: Arc::default(),
            latency: Arc::default(),
        }
    }

    /// The input latency the open stream reports, in frames (0: it does not say).
    pub fn set_latency(&self, frames: u32) {
        self.latency
            .store(frames, std::sync::atomic::Ordering::Relaxed);
    }

    /// Delivers interleaved samples to the open stream, as the device callback would.
    pub fn feed(&self, data: &[f32]) -> bool {
        let mut open = self.open.lock().unwrap();
        for (_, _, cb) in open.iter_mut() {
            cb(data, self.info.channels as usize);
        }
        !open.is_empty()
    }
}

struct FakeStream {
    open: Callbacks<AudioCallback>,
    latency: Arc<std::sync::atomic::AtomicU32>,
    rate: u32,
    channels: u16,
}

impl AudioStream for FakeStream {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn latency_frames(&self) -> Option<u32> {
        match self.latency.load(std::sync::atomic::Ordering::Relaxed) {
            0 => None,
            f => Some(f),
        }
    }
}

impl Drop for FakeStream {
    fn drop(&mut self) {
        self.open.lock().unwrap().clear();
    }
}

impl AudioInputs for FakeAudio {
    fn devices(&mut self) -> Result<Vec<AudioInputInfo>, IoError> {
        Ok(vec![self.info.clone()])
    }

    fn open(
        &mut self,
        device: &str,
        on_samples: AudioCallback,
    ) -> Result<Box<dyn AudioStream>, IoError> {
        if device != self.info.id {
            return Err(IoError::NoSuchPort(device.into()));
        }
        let mut open = self.open.lock().unwrap();
        open.clear();
        open.push((device.into(), 0, on_samples));
        Ok(Box::new(FakeStream {
            open: self.open.clone(),
            latency: self.latency.clone(),
            rate: self.info.sample_rate,
            channels: self.info.channels,
        }))
    }
}

/// MIDI outputs that exist only in memory: what was sent where, and when.
#[derive(Clone, Default)]
pub struct FakeMidiOut {
    ports: Arc<Mutex<Vec<MidiPortInfo>>>,
    #[allow(clippy::type_complexity)]
    sent: Arc<Mutex<Vec<(String, Vec<u8>, std::time::Instant)>>>,
}

impl FakeMidiOut {
    pub fn new(names: &[&str]) -> Self {
        let f = Self::default();
        for n in names {
            f.ports.lock().unwrap().push(MidiPortInfo {
                id: n.to_string(),
                name: n.to_string(),
            });
        }
        f
    }

    /// The messages sent to `port` since the last take, oldest first; forgets them.
    pub fn take(&self, port: &str) -> Vec<Vec<u8>> {
        let mut sent = self.sent.lock().unwrap();
        let mut mine = Vec::new();
        sent.retain(|(p, b, _)| {
            if p == port {
                mine.push(b.clone());
                false
            } else {
                true
            }
        });
        mine
    }

    /// Every message sent so far: (port, bytes, when it left).
    pub fn sent(&self) -> Vec<(String, Vec<u8>, std::time::Instant)> {
        self.sent.lock().unwrap().clone()
    }
}

struct FakeSender {
    port: String,
    sent: Arc<Mutex<Vec<(String, Vec<u8>, std::time::Instant)>>>,
}

impl crate::midi_out::MidiSender for FakeSender {
    fn send(&mut self, bytes: &[u8]) -> Result<(), IoError> {
        self.sent.lock().unwrap().push((
            self.port.clone(),
            bytes.to_vec(),
            std::time::Instant::now(),
        ));
        Ok(())
    }
}

impl crate::midi_out::MidiOutputs for FakeMidiOut {
    fn ports(&mut self) -> Result<Vec<MidiPortInfo>, IoError> {
        Ok(self.ports.lock().unwrap().clone())
    }

    fn open(&mut self, port: &str) -> Result<Box<dyn crate::midi_out::MidiSender>, IoError> {
        if !self.ports.lock().unwrap().iter().any(|p| p.id == port) {
            return Err(IoError::NoSuchPort(port.into()));
        }
        Ok(Box::new(FakeSender {
            port: port.into(),
            sent: self.sent.clone(),
        }))
    }
}
