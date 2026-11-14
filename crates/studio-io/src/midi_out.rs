//! MIDI output to hardware: the ports behind a trait (midir with the `hardware` feature, a fake
//! in tests) and the [`OutputPump`], the thread that sends what devices queued on their
//! [`studio_device::midi_out`] lanes to the ports they name, when each message is due.

use crate::midi::MidiPortInfo;
use crate::IoError;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// An open output port; dropping it closes the port.
pub trait MidiSender: Send {
    fn send(&mut self, bytes: &[u8]) -> Result<(), IoError>;
}

/// Where MIDI output ports come from.
pub trait MidiOutputs: Send {
    fn ports(&mut self) -> Result<Vec<MidiPortInfo>, IoError>;
    fn open(&mut self, port: &str) -> Result<Box<dyn MidiSender>, IoError>;
}

/// No MIDI outputs: a studio built without hardware support.
pub struct NoMidiOut;

impl MidiOutputs for NoMidiOut {
    fn ports(&mut self) -> Result<Vec<MidiPortInfo>, IoError> {
        Ok(Vec::new())
    }

    fn open(&mut self, port: &str) -> Result<Box<dyn MidiSender>, IoError> {
        Err(IoError::NoSuchPort(port.into()))
    }
}

/// How often the pump looks for ports that came or went.
const RESCAN: Duration = Duration::from_secs(1);
/// The longest the pump sleeps between sends (its timing grain).
const TICK: Duration = Duration::from_micros(500);

/// The output thread. Stops (closing the ports) when dropped.
pub struct OutputPump {
    stop: Arc<AtomicBool>,
    ports: Arc<Mutex<Vec<MidiPortInfo>>>,
    open: Arc<Mutex<Vec<String>>>,
    thread: Option<JoinHandle<()>>,
}

impl OutputPump {
    pub fn start(mut outputs: Box<dyn MidiOutputs>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let ports = Arc::new(Mutex::new(outputs.ports().unwrap_or_default()));
        let open = Arc::new(Mutex::new(Vec::new()));
        let (s, p, o) = (stop.clone(), ports.clone(), open.clone());
        let thread = std::thread::Builder::new()
            .name("midi-out".into())
            .spawn(move || run(outputs, s, p, o))
            .ok();
        Self {
            stop,
            ports,
            open,
            thread,
        }
    }

    /// The output ports as last seen (refreshed every second).
    pub fn ports(&self) -> Vec<MidiPortInfo> {
        self.ports.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The ports a device is playing right now.
    pub fn open_ports(&self) -> Vec<String> {
        self.open.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for OutputPump {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        studio_device::midi_out::wake_pump();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(
    mut outputs: Box<dyn MidiOutputs>,
    stop: Arc<AtomicBool>,
    ports: Arc<Mutex<Vec<MidiPortInfo>>>,
    open_names: Arc<Mutex<Vec<String>>>,
) {
    let mut open: BTreeMap<String, Box<dyn MidiSender>> = BTreeMap::new();
    // Ports that would not open, and when to try again.
    let mut retry: BTreeMap<String, Instant> = BTreeMap::new();
    let mut last_scan: Option<Instant> = None;
    while !stop.load(Ordering::Acquire) {
        let generation = studio_device::midi_out::wake_generation();
        let now = Instant::now();
        if last_scan.is_none_or(|t| now.duration_since(t) >= RESCAN) {
            last_scan = Some(now);
            if let Ok(list) = outputs.ports() {
                // A port that went away is closed; it reopens when it comes back.
                open.retain(|name, _| list.iter().any(|p| &p.id == name));
                *ports.lock().unwrap_or_else(|e| e.into_inner()) = list;
            }
            retry.clear();
        }
        // Open what the devices name before their messages fall due (a device may have
        // chosen its port a moment ago); close what no device plays any more.
        let wanted = studio_device::midi_out::ports_in_use();
        let before = open.len();
        open.retain(|name, _| wanted.contains(name));
        let mut changed = open.len() != before;
        for name in wanted {
            if open.contains_key(&name) || retry.get(&name).is_some_and(|t| *t > now) {
                continue;
            }
            match outputs.open(&name) {
                Ok(s) => {
                    open.insert(name, s);
                    changed = true;
                }
                Err(_) => {
                    retry.insert(name, now + RESCAN);
                }
            }
        }
        if changed {
            *open_names.lock().unwrap_or_else(|e| e.into_inner()) = open.keys().cloned().collect();
        }
        let mut failed: Vec<String> = Vec::new();
        let next = studio_device::midi_out::pump(Instant::now(), |port, bytes| {
            if let Some(s) = open.get_mut(port) {
                if s.send(bytes).is_err() && !failed.iter().any(|f| f == port) {
                    failed.push(port.to_string());
                }
            }
        });
        // A port that failed to send is closed and reopened (unplugged and back).
        for f in failed {
            open.remove(&f);
        }
        // No lane plays a port: nothing can leave before a lane gets one, which wakes this
        // thread. Sleep until then, or until the next port scan, instead of every tick. The
        // messages on port-less lanes are only ever dropped, so skipping their due times changes
        // nothing (a port set later drops the due ones, see `Lane::set_port`).
        if open.is_empty() && studio_device::midi_out::ports_in_use().is_empty() {
            let until_scan =
                last_scan.map_or(Duration::ZERO, |t| RESCAN.saturating_sub(t.elapsed()));
            studio_device::midi_out::wait_for_port(generation, until_scan);
            continue;
        }
        let wait = next
            .map(|t| t.saturating_duration_since(Instant::now()))
            .unwrap_or(TICK)
            .min(TICK);
        std::thread::sleep(wait);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeMidiOut;
    use studio_device::midi_out::{set_live_thread, MidiOut};

    #[test]
    fn the_pump_sends_a_lane_to_its_port_on_time() {
        let fake = FakeMidiOut::new(&["Synth A", "Synth B"]);
        let pump = OutputPump::start(Box::new(fake.clone()));
        assert_eq!(pump.ports().len(), 2);
        let mut lane = MidiOut::new();
        lane.set_port("Synth B");
        set_live_thread(true);
        let t0 = Instant::now();
        lane.send(t0, &[0x90, 60, 100]);
        lane.send(t0 + Duration::from_millis(50), &[0x80, 60, 0]);
        set_live_thread(false);
        let deadline = t0 + Duration::from_secs(5);
        while fake.sent().len() < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        let sent = fake.sent();
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert_eq!(sent[0].0, "Synth B");
        assert_eq!(sent[0].1, vec![0x90, 60, 100]);
        // The off is due 50 ms after the start. It must not leave early; how late it leaves
        // depends on the machine's load, so only a message left behind for good fails.
        let off_at = sent[1].2.duration_since(t0);
        assert!(
            off_at >= Duration::from_millis(49) && off_at < Duration::from_millis(500),
            "the off left {off_at:?} after the start"
        );
        assert_eq!(pump.open_ports(), vec!["Synth B".to_string()]);
    }
}
