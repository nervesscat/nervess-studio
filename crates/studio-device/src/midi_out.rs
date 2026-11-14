//! MIDI to hardware: devices that play external gear (an external instrument track) write
//! timed messages into a [`MidiOut`] lane from the audio thread; the studio's output pump
//! ([`pump`]) sends each one to its port when it is due.
//!
//! Only the realtime engine's audio thread sends: the studio marks it with
//! [`set_live_thread`]. Offline renders (bounce, freeze, analysis) run the same devices on
//! other threads, where [`MidiOut::send`] drops everything, so exporting a song never plays
//! the hardware.
//!
//! Each lane is a single-producer ring ([`rtrb`]): pushing from the audio thread never
//! allocates, locks or blocks. The lanes' registry is locked only when a lane is made, when its
//! port changes (both off the audio thread) and by the pump.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Messages a lane holds before the pump has drained it; more are dropped.
const LANE_CAPACITY: usize = 4096;

/// Longest message a lane carries: a channel message, or a full-frame sysex (a locate of MIDI
/// Time Code, ten bytes).
pub const MAX_MESSAGE: usize = 10;

/// One message, at most `MAX_MESSAGE` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutMessage {
    /// When it should leave the port.
    pub at: Instant,
    pub len: u8,
    pub bytes: [u8; MAX_MESSAGE],
}

impl OutMessage {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }
}

/// The pump's side of a lane.
struct Lane {
    port: Mutex<String>,
    consumer: Mutex<rtrb::Consumer<OutMessage>>,
    /// Cleared when the [`MidiOut`] is dropped: the pump sends what is left, then forgets it.
    alive: AtomicBool,
}

static LANES: Mutex<Vec<Arc<Lane>>> = Mutex::new(Vec::new());

/// Bumped whenever a lane gets a port (or the pump is told to stop): a pump with nothing to
/// send waits for it instead of polling.
static WAKES: AtomicU64 = AtomicU64::new(0);
static WAKE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

/// Pops the messages of a lane that are already due, without sending them.
fn drop_due(lane: &Lane) {
    let now = Instant::now();
    let mut c = lane.consumer.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        match c.peek() {
            Ok(m) if m.at <= now => {}
            _ => break,
        }
        let _ = c.pop();
    }
}

impl Lane {
    /// Gives the lane its port. The running pump drops what falls due with no port open, so a
    /// message already due when a port is first claimed must not leave on it now. That covers
    /// this lane's own queue (it had no port), and a lane still owing messages on this port when
    /// no live lane holds it (the pump may be parked, so nothing has popped them). Messages still
    /// to come are kept, and a switch from one port to another keeps the queue as it is.
    fn set_port(self: &Arc<Self>, port: &str) {
        if port.is_empty() {
            *self.port.lock().unwrap_or_else(|e| e.into_inner()) = String::new();
            return;
        }
        let lanes = LANES.lock().unwrap_or_else(|e| e.into_inner());
        let was_empty = self
            .port
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty();
        let held = lanes.iter().any(|l| {
            !Arc::ptr_eq(l, self)
                && l.alive.load(Ordering::Acquire)
                && *l.port.lock().unwrap_or_else(|e| e.into_inner()) == port
        });
        for l in lanes.iter() {
            let own = Arc::ptr_eq(l, self);
            let on_port = *l.port.lock().unwrap_or_else(|e| e.into_inner()) == port;
            if (own && was_empty) || (!own && !held && on_port) {
                drop_due(l);
            }
        }
        *self.port.lock().unwrap_or_else(|e| e.into_inner()) = port.to_string();
        drop(lanes);
        wake_pump();
    }
}

/// Wakes a pump waiting in [`wait_for_port`]: a lane got a port, or the pump is stopping.
pub fn wake_pump() {
    WAKES.fetch_add(1, Ordering::AcqRel);
    let _g = WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
    WAKE.1.notify_all();
}

/// How many times the pump was woken so far. Read it before checking [`ports_in_use`], then
/// pass it to [`wait_for_port`], so a wake-up in between is not missed.
pub fn wake_generation() -> u64 {
    WAKES.load(Ordering::Acquire)
}

/// Waits until the pump is woken after generation `seen`, or `timeout`. A pump calls it when
/// no lane plays a port: nothing it could send would leave before a lane gets one.
pub fn wait_for_port(seen: u64, timeout: Duration) {
    let g = WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
    let _ = WAKE
        .1
        .wait_timeout_while(g, timeout, |_| WAKES.load(Ordering::Acquire) == seen);
}

thread_local! {
    static LIVE: Cell<bool> = const { Cell::new(false) };
}

/// Marks (or unmarks) the calling thread as the realtime engine's audio thread: only there do
/// [`MidiOut`] lanes send. Call it from the audio callback; it does not allocate or lock.
pub fn set_live_thread(live: bool) {
    LIVE.with(|l| l.set(live));
}

/// Whether the calling thread was marked with [`set_live_thread`].
pub fn is_live_thread() -> bool {
    LIVE.with(|l| l.get())
}

/// A device's way out to a hardware port.
pub struct MidiOut {
    producer: rtrb::Producer<OutMessage>,
    lane: Arc<Lane>,
}

impl Default for MidiOut {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiOut {
    /// A new lane, not yet on any port. Allocates: make it off the audio thread.
    pub fn new() -> Self {
        let (producer, consumer) = rtrb::RingBuffer::new(LANE_CAPACITY);
        let lane = Arc::new(Lane {
            port: Mutex::new(String::new()),
            consumer: Mutex::new(consumer),
            alive: AtomicBool::new(true),
        });
        LANES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(lane.clone());
        Self { producer, lane }
    }

    /// Which output port (by name, as the port list gives it) this lane plays; empty for none.
    /// Locks: call it off the audio thread (from `set_data`).
    pub fn set_port(&self, port: &str) {
        self.lane.set_port(port);
    }

    /// A handle that sets this lane's port from elsewhere, once the lane itself has moved to
    /// the audio thread.
    pub fn port_handle(&self) -> PortHandle {
        PortHandle(self.lane.clone())
    }

    /// Queues `bytes` (1..=3 of them) to leave at `at`. Does nothing off the live audio thread
    /// or when the lane is full; returns whether it was queued. Never allocates, locks or
    /// blocks.
    pub fn send(&mut self, at: Instant, bytes: &[u8]) -> bool {
        if !is_live_thread() || bytes.is_empty() || bytes.len() > MAX_MESSAGE {
            return false;
        }
        self.push(at, bytes)
    }

    /// As [`MidiOut::send`] from any thread: for the note-offs a device owes the hardware when
    /// it goes away (it may be dropped off the audio thread).
    pub fn send_anywhere(&mut self, at: Instant, bytes: &[u8]) -> bool {
        if bytes.is_empty() || bytes.len() > MAX_MESSAGE {
            return false;
        }
        self.push(at, bytes)
    }

    fn push(&mut self, at: Instant, bytes: &[u8]) -> bool {
        let mut b = [0u8; MAX_MESSAGE];
        b[..bytes.len()].copy_from_slice(bytes);
        self.producer
            .push(OutMessage {
                at,
                len: bytes.len() as u8,
                bytes: b,
            })
            .is_ok()
    }
}

/// Sets a [`MidiOut`] lane's port from off the audio thread.
#[derive(Clone)]
pub struct PortHandle(Arc<Lane>);

impl PortHandle {
    /// As [`MidiOut::set_port`]; empty for none.
    pub fn set_port(&self, port: &str) {
        self.0.set_port(port);
    }

    pub fn port(&self) -> String {
        self.0
            .port
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl Drop for MidiOut {
    fn drop(&mut self) {
        self.lane.alive.store(false, Ordering::Release);
    }
}

/// Sends every message due by `now` through `send(port, bytes)`, in each lane's order, and
/// returns when the next one is due (`None` if nothing waits). Lanes without a port are
/// drained and dropped. The studio's output thread calls this every millisecond or so.
pub fn pump(now: Instant, send: impl FnMut(&str, &[u8])) -> Option<Instant> {
    pump_where(now, |_| true, send)
}

/// As [`pump`], for the lanes on one port only (the others are left as they are).
pub fn pump_port(port: &str, now: Instant, send: impl FnMut(&str, &[u8])) -> Option<Instant> {
    pump_where(now, |p| p == port, send)
}

fn pump_where(
    now: Instant,
    on: impl Fn(&str) -> bool,
    mut send: impl FnMut(&str, &[u8]),
) -> Option<Instant> {
    let mut lanes = LANES.lock().unwrap_or_else(|e| e.into_inner());
    let mut next: Option<Instant> = None;
    lanes.retain(|lane| {
        let port = lane.port.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if !on(&port) {
            return true;
        }
        let mut c = lane.consumer.lock().unwrap_or_else(|e| e.into_inner());
        while let Ok(m) = c.peek() {
            if m.at > now {
                next = Some(next.map_or(m.at, |n| n.min(m.at)));
                break;
            }
            let m = *m;
            let _ = c.pop();
            if !port.is_empty() {
                send(&port, m.bytes());
            }
        }
        lane.alive.load(Ordering::Acquire) || !c.is_empty()
    });
    next
}

/// The ports some lane plays, for the pump to open (sorted, without repeats).
pub fn ports_in_use() -> Vec<String> {
    let lanes = LANES.lock().unwrap_or_else(|e| e.into_inner());
    let mut v: Vec<String> = lanes
        .iter()
        .filter(|l| l.alive.load(Ordering::Acquire))
        .map(|l| l.port.lock().unwrap_or_else(|e| e.into_inner()).clone())
        .filter(|p| !p.is_empty())
        .collect();
    v.sort();
    v.dedup();
    v
}

/// A frame counter turned into wall-clock times for a lane's messages: frames rendered since
/// an anchor instant, at the sample rate. Keeps the spacing inside and between blocks exact
/// (no jitter from when the callback happened to run) and re-anchors when it drifts from the
/// wall clock (the engine stopped calling for a while, or ran far ahead).
pub struct FrameClock {
    rate: f64,
    anchor: Option<(Instant, u64)>,
    frames: u64,
}

impl FrameClock {
    /// Re-anchor when the frame clock is behind the wall clock by more than this...
    const BEHIND: Duration = Duration::from_millis(20);
    /// ...or ahead by more than this.
    const AHEAD: Duration = Duration::from_millis(250);

    pub fn new(sample_rate: f32) -> Self {
        Self {
            rate: sample_rate.max(1.0) as f64,
            anchor: None,
            frames: 0,
        }
    }

    /// The time of the frame about to render, given the wall clock `now`.
    pub fn now(&mut self, now: Instant) -> Instant {
        if let Some((t0, f0)) = self.anchor {
            let t = t0 + Duration::from_secs_f64((self.frames - f0) as f64 / self.rate);
            if t + Self::BEHIND >= now && t <= now + Self::AHEAD {
                return t;
            }
        }
        self.anchor = Some((now, self.frames));
        now
    }

    /// Advances by a rendered block.
    pub fn advance(&mut self, frames: usize) {
        self.frames += frames as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain_all(port: &str, until: Instant) -> Vec<Vec<u8>> {
        let mut got = Vec::new();
        pump_port(port, until, |p, b| {
            if p == port {
                got.push(b.to_vec())
            }
        });
        got
    }

    #[test]
    fn only_the_live_thread_sends_and_messages_wait_until_due() {
        let port = "test-port-live";
        let mut out = MidiOut::new();
        out.set_port(port);
        let t0 = Instant::now();
        // Not the live thread: an offline render plays nothing.
        assert!(!out.send(t0, &[0x90, 60, 100]));
        set_live_thread(true);
        assert!(out.send(t0, &[0x90, 60, 100]));
        assert!(out.send(t0 + Duration::from_millis(500), &[0x80, 60, 0]));
        set_live_thread(false);
        assert_eq!(drain_all(port, t0), vec![vec![0x90, 60, 100]]);
        assert_eq!(
            drain_all(port, t0 + Duration::from_millis(500)),
            vec![vec![0x80, 60, 0]]
        );
        assert!(ports_in_use().contains(&port.to_string()));
        drop(out);
        assert!(!ports_in_use().contains(&port.to_string()));
    }

    #[test]
    fn a_port_set_after_queuing_sends_nothing_stale() {
        let port = "test-port-stale";
        let mut out = MidiOut::new();
        let t0 = Instant::now();
        set_live_thread(true);
        assert!(out.send(t0, &[0x90, 60, 100]));
        assert!(out.send(t0 + Duration::from_millis(400), &[0x80, 60, 0]));
        set_live_thread(false);
        std::thread::sleep(Duration::from_millis(20));
        out.set_port(port);
        // The note-on fell due while the lane had no port, so it is gone; the note-off is kept.
        assert_eq!(
            drain_all(port, t0 + Duration::from_millis(100)),
            Vec::<Vec<u8>>::new()
        );
        assert_eq!(
            drain_all(port, t0 + Duration::from_millis(500)),
            vec![vec![0x80, 60, 0]]
        );
        drop(out);
    }

    #[test]
    fn an_owed_note_off_that_fell_due_on_a_dropped_lane_is_not_sent_later() {
        let port = "test-port-owed-due";
        let mut dropped = MidiOut::new();
        dropped.set_port(port);
        let t0 = Instant::now();
        assert!(dropped.send_anywhere(t0 + Duration::from_millis(20), &[0x80, 60, 0]));
        drop(dropped);
        std::thread::sleep(Duration::from_millis(40));
        // Another lane takes the port after the owed note-off fell due: it must not leave now.
        let mut other = MidiOut::new();
        other.set_port(port);
        assert_eq!(
            drain_all(port, t0 + Duration::from_millis(100)),
            Vec::<Vec<u8>>::new()
        );
        drop(other);
    }

    #[test]
    fn an_owed_note_off_still_to_come_on_a_dropped_lane_is_sent_when_due() {
        let port = "test-port-owed-later";
        let mut dropped = MidiOut::new();
        dropped.set_port(port);
        let t0 = Instant::now();
        assert!(dropped.send_anywhere(t0 + Duration::from_millis(300), &[0x80, 60, 0]));
        drop(dropped);
        std::thread::sleep(Duration::from_millis(20));
        let mut other = MidiOut::new();
        other.set_port(port);
        assert_eq!(
            drain_all(port, t0 + Duration::from_millis(400)),
            vec![vec![0x80, 60, 0]]
        );
        drop(other);
    }

    #[test]
    fn switching_between_two_ports_keeps_the_queue() {
        let (a, b) = ("test-port-switch-a", "test-port-switch-b");
        let mut out = MidiOut::new();
        out.set_port(a);
        let t0 = Instant::now();
        set_live_thread(true);
        assert!(out.send(t0, &[0x90, 60, 100]));
        set_live_thread(false);
        // Due but not yet pumped: the new port sends it, as it would have before the switch.
        out.set_port(b);
        assert_eq!(drain_all(b, t0), vec![vec![0x90, 60, 100]]);
        drop(out);
    }

    #[test]
    fn a_dropped_lane_still_delivers_what_it_owes() {
        let port = "test-port-drop";
        let mut out = MidiOut::new();
        out.set_port(port);
        let t0 = Instant::now();
        assert!(out.send_anywhere(t0, &[0xb0, 123, 0]));
        drop(out);
        assert_eq!(drain_all(port, t0), vec![vec![0xb0, 123, 0]]);
    }

    #[test]
    fn the_frame_clock_spaces_messages_by_frames_not_by_callback_time() {
        let mut c = FrameClock::new(48_000.0);
        let t0 = Instant::now();
        assert_eq!(c.now(t0), t0);
        c.advance(480);
        // The callback ran a little late: the frame time is still exactly 10 ms on.
        let late = t0 + Duration::from_millis(13);
        assert_eq!(c.now(late), t0 + Duration::from_millis(10));
        // A long gap (stopped engine): re-anchors to the wall clock.
        let much_later = t0 + Duration::from_secs(2);
        assert_eq!(c.now(much_later), much_later);
    }
}
