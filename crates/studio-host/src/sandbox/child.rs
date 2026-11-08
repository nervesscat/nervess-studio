//! The plugin host process: loads one plugin and runs it for the studio.
//!
//! Started as `<exe> --host-plugin`, it reads [`Request`]s, one JSON line each, on stdin and
//! answers each with one [`REPLY_MARK`] line on stdout (anything else on stdout is the plugin's
//! own logging, ignored by the studio). A processing thread waits on the shared memory for
//! blocks; the main thread answers requests and does the plugin's main-thread work
//! ([`crate::live::idle`]). When stdin closes (the studio quit or crashed) the process exits.

use super::shm::{ev, Event, Shared, FLAG_SIDECHAIN};
use super::{testdev, wake, HostEvent, Reply, Request, EVENT_MARK, REPLY_MARK};
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studio_device::{DeviceInfo, Effect, Instrument};

enum Device {
    Instrument(Box<dyn Instrument>),
    Effect(Box<dyn Effect>),
}

impl Device {
    fn info(&self) -> &'static DeviceInfo {
        match self {
            Device::Instrument(d) => d.info(),
            Device::Effect(d) => d.info(),
        }
    }

    fn apply(&mut self, e: Event) {
        let info = self.info();
        match (self, e.kind) {
            (d, ev::PARAM) => {
                if let Some(p) = info.params.get(e.a as usize) {
                    match d {
                        Device::Instrument(i) => i.set_param(p.id, e.value as f32),
                        Device::Effect(f) => f.set_param(p.id, e.value as f32),
                    }
                }
            }
            (Device::Instrument(i), ev::NOTE_ON) => i.note_on(e.a as u8, e.value as f32),
            (Device::Instrument(i), ev::NOTE_OFF) => i.note_off(e.a as u8),
            (Device::Instrument(i), ev::ALL_NOTES_OFF) => i.all_notes_off(),
            (Device::Instrument(i), ev::PITCH_BEND) => i.pitch_bend(e.value as f32),
            (Device::Instrument(i), ev::MOD_WHEEL) => i.mod_wheel(e.value as f32),
            (Device::Instrument(i), ev::TEMPO) => i.set_tempo(e.value as f32),
            (Device::Effect(f), ev::TEMPO) => f.set_tempo(e.value as f32),
            (Device::Effect(f), ev::POSITION) => f.set_position(e.value),
            (Device::Effect(f), ev::RESET) => f.reset(),
            _ => {}
        }
    }

    fn process(&mut self, shm: &Shared, frames: usize, flags: u32) {
        let (left, right) = unsafe { (shm.slice(0, frames), shm.slice(1, frames)) };
        match self {
            Device::Instrument(i) => {
                left.fill(0.0);
                right.fill(0.0);
                i.render(left, right);
            }
            Device::Effect(f) if flags & FLAG_SIDECHAIN != 0 => {
                let (kl, kr) = unsafe { (shm.slice(2, frames), shm.slice(3, frames)) };
                f.process_sidechain(left, right, kl, kr);
            }
            Device::Effect(f) => f.process(left, right),
        }
    }

    fn latency(&self) -> usize {
        match self {
            Device::Instrument(i) => i.latency(),
            Device::Effect(f) => f.latency(),
        }
    }
}

fn load(
    kind: &str,
    desc: Option<crate::PluginDesc>,
    instrument: bool,
    sample_rate: f32,
    tag: u64,
) -> Result<Device, String> {
    if kind.starts_with(testdev::PREFIX) {
        if std::env::var_os(testdev::TEST_DEVICES_ENV).is_none() {
            return Err(format!("{kind} is a test device"));
        }
        return match (kind, instrument) {
            ("nervess-test:tone", true) => Ok(Device::Instrument(Box::new(testdev::tone()))),
            ("nervess-test:gain", false) => Ok(Device::Effect(Box::new(testdev::gain()))),
            _ => Err(format!("no test {kind}")),
        };
    }
    // The studio sends what its scan found, so this process never scans.
    if let Some(desc) = desc {
        crate::set_plugins(vec![desc]);
    }
    if instrument {
        crate::create_instrument_local(kind, sample_rate, tag).map(Device::Instrument)
    } else {
        crate::create_effect_local(kind, sample_rate, tag).map(Device::Effect)
    }
}

/// Waits for blocks and processes them until the studio asks it to stop.
fn process_loop(shm: Arc<Shared>, device: Arc<Mutex<Device>>, stop: Arc<AtomicBool>) {
    let h = shm.header();
    let mut last = h.done.load(Ordering::Acquire);
    while !stop.load(Ordering::Acquire) && h.shutdown.load(Ordering::Acquire) == 0 {
        let req = wake::wait_while(
            &h.req,
            last,
            Instant::now() + Duration::from_millis(100),
            &stop,
        );
        if req == last {
            continue;
        }
        let frames = h.frames.load(Ordering::Acquire) as usize;
        let flags = h.flags.load(Ordering::Acquire);
        {
            let mut d = device.lock().unwrap_or_else(|e| e.into_inner());
            while let Some(e) = h.ring.pop() {
                d.apply(e);
            }
            d.process(&shm, frames, flags);
            h.latency.store(d.latency() as u32, Ordering::Relaxed);
            if let Device::Effect(f) = &*d {
                h.gain_reduction
                    .store(f.gain_reduction_db().to_bits(), Ordering::Relaxed);
            }
        }
        last = req;
        h.done.store(req, Ordering::Release);
        wake::wake(&h.done);
    }
}

fn merge(into: &mut Vec<(String, String)>, data: &[(String, String)]) {
    for (k, v) in data {
        match into.iter_mut().find(|(ik, _)| ik == k) {
            Some(e) => e.1 = v.clone(),
            None => into.push((k.clone(), v.clone())),
        }
    }
}

#[cfg(feature = "editor")]
fn has_editor(tag: u64) -> bool {
    crate::live::has_editor(tag)
}
#[cfg(not(feature = "editor"))]
fn has_editor(_: u64) -> bool {
    false
}
#[cfg(feature = "editor")]
fn open_editor(tag: u64) -> Result<(), String> {
    crate::live::open_editor(tag)
}
#[cfg(not(feature = "editor"))]
fn open_editor(_: u64) -> Result<(), String> {
    Err("this plugin host was built without editor support".into())
}
#[cfg(feature = "editor")]
fn close_editor(tag: u64) {
    crate::live::close_editor(tag)
}
#[cfg(not(feature = "editor"))]
fn close_editor(_: u64) {}
#[cfg(feature = "editor")]
fn editor_open(tag: u64) -> bool {
    crate::live::editor_open(tag)
}
#[cfg(not(feature = "editor"))]
fn editor_open(_: u64) -> bool {
    false
}

/// Sends the studio the parameters the user moved in the plugin's own editor (and those the
/// test devices pretend were moved there), as an event line.
fn relay_edits() {
    let mut edits: Vec<(String, f32)> = crate::live::take_param_edits()
        .into_iter()
        .map(|e| (e.param, e.value))
        .collect();
    edits.extend(testdev::take_edits());
    if edits.is_empty() {
        return;
    }
    let json = serde_json::to_string(&HostEvent { edits }).unwrap_or_else(|_| "{}".into());
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "\n{EVENT_MARK}{json}").and_then(|_| out.flush());
}

fn reply(r: &Reply) {
    let json = serde_json::to_string(r).unwrap_or_else(|_| "{}".into());
    let mut out = std::io::stdout().lock();
    // Starts on a line of its own, whatever the plugin printed last.
    let _ = writeln!(out, "\n{REPLY_MARK}{json}").and_then(|_| out.flush());
}

/// The host process's `main`: returns the exit code.
pub fn main() -> i32 {
    let (tx, rx) = mpsc::channel::<Option<String>>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if tx.send(Some(line)).is_err() {
                return;
            }
        }
        let _ = tx.send(None);
    });

    let mut running: Option<(Arc<Shared>, Arc<Mutex<Device>>, Arc<AtomicBool>)> = None;
    let mut worker = None;
    let mut loaded_tag = 0;
    // Data the device reported through `take_data`, for devices not registered with `live`.
    let mut saved: Vec<(String, String)> = Vec::new();
    loop {
        let line = match rx.recv_timeout(Duration::from_millis(16)) {
            Ok(Some(l)) => l,
            Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                crate::live::idle();
                relay_edits();
                continue;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let request: Request = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                reply(&Reply::err(format!("bad request: {e}")));
                continue;
            }
        };
        match request {
            Request::Load {
                shm,
                kind,
                desc,
                instrument,
                sample_rate,
                tag,
            } => {
                if running.is_some() {
                    reply(&Reply::err("a plugin is already loaded".into()));
                    continue;
                }
                let shared = match Shared::open(&shm) {
                    Ok(s) => Arc::new(s),
                    Err(e) => {
                        reply(&Reply::err(format!("shared memory: {e}")));
                        continue;
                    }
                };
                match load(&kind, desc, instrument, sample_rate, tag) {
                    Ok(device) => {
                        let latency = device.latency();
                        let sidechain =
                            matches!(&device, Device::Effect(f) if f.accepts_sidechain());
                        shared
                            .header()
                            .latency
                            .store(latency as u32, Ordering::Relaxed);
                        let device = Arc::new(Mutex::new(device));
                        let stop = Arc::new(AtomicBool::new(false));
                        let (s, d, st) = (shared.clone(), device.clone(), stop.clone());
                        worker = Some(std::thread::spawn(move || process_loop(s, d, st)));
                        running = Some((shared, device, stop));
                        loaded_tag = tag;
                        reply(&Reply {
                            latency,
                            sidechain,
                            has_editor: has_editor(tag),
                            pid: std::process::id(),
                            ..Reply::ok()
                        });
                    }
                    Err(e) => reply(&Reply::err(e)),
                }
            }
            Request::SetData { key, value } => match &running {
                Some((_, d, _)) => {
                    match &mut *d.lock().unwrap_or_else(|e| e.into_inner()) {
                        Device::Instrument(i) => i.set_data(&key, &value),
                        Device::Effect(f) => f.set_data(&key, &value),
                    }
                    reply(&Reply::ok());
                }
                None => reply(&Reply::err("no plugin loaded".into())),
            },
            Request::TakeData => match &running {
                Some((_, d, _)) => {
                    let data = match &mut *d.lock().unwrap_or_else(|e| e.into_inner()) {
                        Device::Instrument(i) => i.take_data(),
                        Device::Effect(f) => f.take_data(),
                    };
                    merge(&mut saved, &data);
                    reply(&Reply {
                        data,
                        ..Reply::ok()
                    });
                }
                None => reply(&Reply::err("no plugin loaded".into())),
            },
            Request::Save => match &running {
                Some((_, d, _)) => {
                    let mut data = crate::live::save_all();
                    let taken = match &mut *d.lock().unwrap_or_else(|e| e.into_inner()) {
                        Device::Instrument(i) => i.take_data(),
                        Device::Effect(f) => f.take_data(),
                    };
                    merge(&mut saved, &taken);
                    for (k, v) in &saved {
                        if !data.iter().any(|(dk, _)| dk == k) {
                            data.push((k.clone(), v.clone()));
                        }
                    }
                    reply(&Reply {
                        data,
                        ..Reply::ok()
                    });
                }
                None => reply(&Reply::err("no plugin loaded".into())),
            },
            Request::OpenEditor => match open_editor(loaded_tag) {
                Ok(()) => reply(&Reply {
                    editor_open: true,
                    ..Reply::ok()
                }),
                Err(e) => reply(&Reply::err(e)),
            },
            Request::CloseEditor => {
                close_editor(loaded_tag);
                reply(&Reply::ok());
            }
            Request::EditorState => reply(&Reply {
                has_editor: has_editor(loaded_tag),
                editor_open: editor_open(loaded_tag),
                ..Reply::ok()
            }),
            Request::Quit => break,
        }
    }
    if let Some((shm, _, stop)) = &running {
        stop.store(true, Ordering::Release);
        wake::wake(&shm.header().req);
    }
    if let Some(w) = worker {
        let _ = w.join();
    }
    // Plugins' static destructors are a common place to crash; the studio is done with us.
    0
}
