//! The studio's side of a sandboxed plugin: a device that ships each block to its plugin host
//! process through shared memory, and the process it talks to.
//!
//! Audio side ([`Remote::run`]): copy the inputs into the shared buffers, bump `req`, wake the
//! host, wait (bounded) for `done`, copy the outputs back. No allocation and no locks; the one
//! wait is for the plugin itself, as in any out-of-process host. When the host is gone or late,
//! the block is bypassed (an effect passes its input through, an instrument is silent) and the
//! instance reports itself crashed until it is [reloaded](super::reload).

use super::shm::{ev, Event, Shared, FLAG_SIDECHAIN, MAX_FRAMES};
use super::{wake, HostEvent, Reply, Request, Slot, EVENT_MARK, REPLY_MARK};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studio_device::{DeviceInfo, Effect, Instrument};

/// A running plugin host process with its shared memory.
pub(crate) struct Conn {
    pub shm: Arc<Shared>,
    /// Set by the reader thread when the host's stdout closes: it exited or crashed.
    pub dead: Arc<AtomicBool>,
    /// Set when the studio itself is ending the host (not a crash): the reader thread then
    /// reports nothing.
    quitting: Arc<AtomicBool>,
    child: Mutex<Child>,
    stdin: Mutex<ChildStdin>,
    replies: Mutex<Receiver<Reply>>,
    pub pid: u32,
    pub latency: usize,
    pub sidechain: bool,
    pub has_editor: bool,
    /// Editor edits the host reported, not yet taken by the control side.
    edits: Arc<Mutex<Vec<(String, f32)>>>,
}

const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

impl Conn {
    /// Starts `exe --host-plugin`, maps the shared memory and loads the plugin in it.
    pub fn start(exe: &Path, load: Request) -> Result<Conn, String> {
        let shm = Arc::new(Shared::create().map_err(|e| format!("shared memory: {e}"))?);
        let mut child = Command::new(exe)
            .arg(super::HOST_ARG)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("could not start the plugin host {}: {e}", exe.display()))?;
        let stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        let dead = Arc::new(AtomicBool::new(false));
        let quitting = Arc::new(AtomicBool::new(false));
        let pid = child.id();
        let edits: Arc<Mutex<Vec<(String, f32)>>> = Arc::default();
        let (tx, rx) = mpsc::channel();
        {
            let dead = dead.clone();
            let quitting = quitting.clone();
            let edits = edits.clone();
            let shm = shm.clone();
            std::thread::Builder::new()
                .name("plugin-host-reader".into())
                .spawn(move || {
                    for line in BufReader::new(stdout).lines() {
                        let Ok(line) = line else { break };
                        if let Some(json) = line.strip_prefix(EVENT_MARK) {
                            if let Ok(e) = serde_json::from_str::<HostEvent>(json) {
                                let mut q = edits.lock().unwrap_or_else(|e| e.into_inner());
                                for (id, v) in e.edits {
                                    // The latest value per parameter is what matters.
                                    q.retain(|(i, _)| *i != id);
                                    q.push((id, v));
                                }
                            }
                            continue;
                        }
                        let Some(json) = line.strip_prefix(REPLY_MARK) else {
                            continue;
                        };
                        let reply = serde_json::from_str(json)
                            .unwrap_or_else(|e| Reply::err(format!("bad reply: {e}")));
                        if tx.send(reply).is_err() {
                            break;
                        }
                    }
                    dead.store(true, Ordering::Release);
                    if !quitting.load(Ordering::Acquire) {
                        studio_errors::report(
                            studio_errors::Record::new(
                                studio_errors::Level::Error,
                                studio_errors::Source::Host,
                                "plugin host exited unexpectedly",
                            )
                            .with("pid", pid),
                        );
                    }
                    // Ends an audio-side wait for a block that will never be done.
                    wake::wake(&shm.header().done);
                })
                .map_err(|e| e.to_string())?;
        }
        let mut conn = Conn {
            shm,
            dead,
            quitting,
            pid: child.id(),
            child: Mutex::new(child),
            stdin: Mutex::new(stdin),
            replies: Mutex::new(rx),
            latency: 0,
            sidechain: false,
            has_editor: false,
            edits,
        };
        let Request::Load {
            kind,
            desc,
            instrument,
            sample_rate,
            tag,
            ..
        } = load
        else {
            return Err("not a load request".into());
        };
        let r = conn.request(
            &Request::Load {
                shm: conn.shm.path().to_owned(),
                kind,
                desc,
                instrument,
                sample_rate,
                tag,
            },
            LOAD_TIMEOUT,
        )?;
        // Both sides have it mapped: the name is no longer needed (unix keeps the mapping).
        #[cfg(unix)]
        conn.shm.unlink();
        conn.latency = r.latency;
        conn.sidechain = r.sidechain;
        conn.has_editor = r.has_editor;
        Ok(conn)
    }

    /// Sends a control request and waits for its reply (control side only).
    pub fn request(&self, r: &Request, timeout: Duration) -> Result<Reply, String> {
        if self.dead.load(Ordering::Acquire) {
            return Err("the plugin host has crashed".into());
        }
        let replies = self.replies.lock().unwrap_or_else(|e| e.into_inner());
        // A reply that came after an earlier request timed out is not this one's.
        while replies.try_recv().is_ok() {}
        let line = serde_json::to_string(r).map_err(|e| e.to_string())?;
        {
            let mut stdin = self.stdin.lock().unwrap_or_else(|e| e.into_inner());
            writeln!(stdin, "{line}")
                .and_then(|_| stdin.flush())
                .map_err(|_| "the plugin host has crashed".to_string())?;
        }
        match replies.recv_timeout(timeout) {
            Ok(r) if r.ok => Ok(r),
            Ok(r) => Err(r.error.unwrap_or_else(|| "the plugin host failed".into())),
            Err(mpsc::RecvTimeoutError::Timeout) => Err("the plugin host did not answer".into()),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err("the plugin host has crashed".into()),
        }
    }

    /// Editor edits reported since the last call, latest value per parameter (control side).
    pub fn take_edits(&self) -> Vec<(String, f32)> {
        std::mem::take(&mut *self.edits.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Kills the host (a hung one, or before reloading).
    pub fn kill(&self) {
        self.quitting.store(true, Ordering::Release);
        let mut c = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = c.kill();
        let _ = c.wait();
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.quitting.store(true, Ordering::Release);
        let h = self.shm.header();
        h.shutdown.store(1, Ordering::Release);
        wake::wake(&h.req);
        if !self.dead.load(Ordering::Acquire) {
            if let Ok(mut stdin) = self.stdin.lock() {
                let _ = writeln!(stdin, "{}", r#"{"op":"quit"}"#);
                let _ = stdin.flush();
            }
        }
        let mut c = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            if !matches!(c.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = c.kill();
        let _ = c.wait();
    }
}

/// What both remote device kinds do on the audio side.
pub(crate) struct Remote {
    pub slot: Arc<Slot>,
    pub conn: Arc<Conn>,
    /// The last block asked for (the host is done when `done` reaches it).
    req: u32,
    /// When the host fell behind (a block not done by the deadline), if it still is.
    late_since: Option<Instant>,
    timeout: Duration,
    hang: Duration,
    /// Audio-side events (a hang) for the dev error log, and the host's name for them.
    errors: studio_errors::AudioSender,
    label: u32,
}

impl Remote {
    pub fn new(slot: Arc<Slot>, conn: Arc<Conn>) -> Remote {
        let req = conn.shm.header().done.load(Ordering::Acquire);
        let label = studio_errors::audio::label(&format!("plugin host (pid {})", conn.pid));
        Remote {
            slot,
            conn,
            req,
            late_since: None,
            timeout: super::block_timeout(),
            hang: super::hang_timeout(),
            errors: studio_errors::audio::channel(16),
            label,
        }
    }

    /// Takes a reloaded host if the control side has one ready (audio side, no allocation: the
    /// old connection goes back to the control side to be dropped).
    fn adopt(&mut self) {
        let new = self
            .slot
            .pending
            .swap(std::ptr::null_mut(), Ordering::AcqRel);
        if new.is_null() {
            return;
        }
        let new = unsafe { Arc::from_raw(new) };
        let old = std::mem::replace(&mut self.conn, new);
        let prev = self
            .slot
            .retired
            .swap(Arc::into_raw(old).cast_mut(), Ordering::AcqRel);
        if !prev.is_null() {
            // The control side always clears `retired` before handing over a new host, so
            // this does not happen; leaking beats freeing on the audio thread.
            debug_assert!(false, "retired host was not collected");
        }
        self.req = self.conn.shm.header().done.load(Ordering::Acquire);
        self.late_since = None;
        self.slot.crashed.store(false, Ordering::Release);
        self.slot.hung.store(false, Ordering::Release);
    }

    pub fn push(&self, kind: u32, a: u32, value: f64) {
        self.conn.shm.header().ring.push(Event { kind, a, value });
    }

    pub fn set_param(&self, info: &'static DeviceInfo, id: &str, value: f32) {
        if let Some(i) = info.params.iter().position(|p| p.id == id) {
            self.slot.remember(i, value);
            self.push(ev::PARAM, i as u32, value as f64);
        }
    }

    /// Runs one block through the host. `io(shm, false)` writes the inputs into the shared
    /// buffers, `io(shm, true)` reads the results. Returns false when the block was bypassed.
    fn run(&mut self, frames: usize, flags: u32, mut io: impl FnMut(&Shared, bool)) -> bool {
        self.adopt();
        let conn = &self.conn;
        let h = conn.shm.header();
        if conn.dead.load(Ordering::Acquire) {
            self.slot.crashed.store(true, Ordering::Release);
            return false;
        }
        if h.done.load(Ordering::Acquire) != self.req {
            // Still on an earlier block: do not wait again, and give up on it after a while.
            let since = *self.late_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= self.hang {
                if !self.slot.crashed.load(Ordering::Acquire) {
                    self.errors
                        .send(studio_errors::AudioKind::PluginHang, self.label, 1);
                }
                self.slot.hung.store(true, Ordering::Release);
                self.slot.crashed.store(true, Ordering::Release);
            }
            return false;
        }
        self.late_since = None;
        io(&conn.shm, false);
        h.frames.store(frames as u32, Ordering::Relaxed);
        h.flags.store(flags, Ordering::Relaxed);
        let prev = self.req;
        self.req = self.req.wrapping_add(1);
        h.req.store(self.req, Ordering::Release);
        wake::wake(&h.req);
        let done = wake::wait_while(&h.done, prev, Instant::now() + self.timeout, &conn.dead);
        if done != self.req {
            self.late_since = Some(Instant::now());
            return false;
        }
        io(&conn.shm, true);
        self.slot.latency.store(
            h.latency.load(Ordering::Relaxed) as usize,
            Ordering::Relaxed,
        );
        true
    }

    pub fn latency(&self) -> usize {
        self.conn.shm.header().latency.load(Ordering::Relaxed) as usize
    }

    /// Asks the host for its data and keeps it for a reload.
    pub fn take_data(&mut self) -> Vec<(String, String)> {
        self.slot.take_data()
    }

    pub fn set_data(&mut self, key: &str, value: &str) {
        self.slot.set_data(key, value);
    }
}

pub(crate) struct RemoteInstrument {
    pub info: &'static DeviceInfo,
    pub remote: Remote,
}

impl Instrument for RemoteInstrument {
    fn info(&self) -> &'static DeviceInfo {
        self.info
    }
    fn set_param(&mut self, id: &str, value: f32) {
        self.remote.set_param(self.info, id, value);
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.remote.push(ev::NOTE_ON, pitch as u32, velocity as f64);
    }
    fn note_off(&mut self, pitch: u8) {
        self.remote.push(ev::NOTE_OFF, pitch as u32, 0.0);
    }
    fn all_notes_off(&mut self) {
        self.remote.push(ev::ALL_NOTES_OFF, 0, 0.0);
    }
    fn pitch_bend(&mut self, bend: f32) {
        self.remote.push(ev::PITCH_BEND, 0, bend as f64);
    }
    fn mod_wheel(&mut self, amount: f32) {
        self.remote.push(ev::MOD_WHEEL, 0, amount as f64);
    }
    fn set_tempo(&mut self, bpm: f32) {
        self.remote.push(ev::TEMPO, 0, bpm as f64);
    }
    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let mut at = 0;
        while at < n {
            let len = (n - at).min(MAX_FRAMES);
            let (l, r) = (&mut left[at..at + len], &mut right[at..at + len]);
            self.remote.run(len, 0, |shm, done| {
                if done {
                    let (ol, or) = unsafe { (shm.slice(0, len), shm.slice(1, len)) };
                    l.iter_mut().zip(ol.iter()).for_each(|(d, s)| *d += s);
                    r.iter_mut().zip(or.iter()).for_each(|(d, s)| *d += s);
                }
            });
            at += len;
        }
    }
    fn latency(&self) -> usize {
        self.remote.latency()
    }
    fn set_data(&mut self, key: &str, value: &str) {
        self.remote.set_data(key, value);
    }
    fn take_data(&mut self) -> Vec<(String, String)> {
        self.remote.take_data()
    }
}

pub(crate) struct RemoteEffect {
    pub info: &'static DeviceInfo,
    pub remote: Remote,
}

impl RemoteEffect {
    fn run(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let n = left.len().min(right.len());
        let mut at = 0;
        while at < n {
            let len = (n - at).min(MAX_FRAMES);
            let (l, r) = (&mut left[at..at + len], &mut right[at..at + len]);
            let flags = if key.is_some() { FLAG_SIDECHAIN } else { 0 };
            self.remote.run(len, flags, |shm, done| unsafe {
                if done {
                    l.copy_from_slice(shm.slice(0, len));
                    r.copy_from_slice(shm.slice(1, len));
                } else {
                    shm.slice(0, len).copy_from_slice(l);
                    shm.slice(1, len).copy_from_slice(r);
                    if let Some((kl, kr)) = key {
                        let (kl, kr) = (&kl[at.min(kl.len())..], &kr[at.min(kr.len())..]);
                        let kn = len.min(kl.len()).min(kr.len());
                        let (sl, sr) = (shm.slice(2, len), shm.slice(3, len));
                        sl[..kn].copy_from_slice(&kl[..kn]);
                        sr[..kn].copy_from_slice(&kr[..kn]);
                        sl[kn..].fill(0.0);
                        sr[kn..].fill(0.0);
                    }
                }
            });
            at += len;
        }
    }
}

impl Effect for RemoteEffect {
    fn info(&self) -> &'static DeviceInfo {
        self.info
    }
    fn set_param(&mut self, id: &str, value: f32) {
        self.remote.set_param(self.info, id, value);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.run(left, right, None);
    }
    fn accepts_sidechain(&self) -> bool {
        self.remote.conn.sidechain
    }
    fn process_sidechain(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key_left: &[f32],
        key_right: &[f32],
    ) {
        self.run(left, right, Some((key_left, key_right)));
    }
    fn reset(&mut self) {
        self.remote.push(ev::RESET, 0, 0.0);
    }
    fn latency(&self) -> usize {
        self.remote.latency()
    }
    fn set_tempo(&mut self, bpm: f32) {
        self.remote.push(ev::TEMPO, 0, bpm as f64);
    }
    fn set_position(&mut self, beats: f64) {
        self.remote.push(ev::POSITION, 0, beats);
    }
    fn gain_reduction_db(&self) -> f32 {
        f32::from_bits(
            self.remote
                .conn
                .shm
                .header()
                .gain_reduction
                .load(Ordering::Relaxed),
        )
    }
    fn set_data(&mut self, key: &str, value: &str) {
        self.remote.set_data(key, value);
    }
    fn take_data(&mut self) -> Vec<(String, String)> {
        self.remote.take_data()
    }
}
