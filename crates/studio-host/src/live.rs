//! Running plugin instances as the control side sees them.
//!
//! A hosted device runs on the audio thread, but a plugin also needs a *main thread*: it asks
//! for callbacks there (CLAP `request_callback`), it must be deactivated and activated again
//! there when its latency or ports change, its state is saved there, and its editor lives there.
//! So every instance registers a [`Control`] here when it is created, and the studio's control
//! side calls [`idle`] regularly (tens of times a second) to do that work. The handshake with the
//! audio thread goes through atomics in [`Shared`]: the audio side never locks or allocates.
//!
//! Main-thread calls into plugins are serialised by one lock ([`main_thread`]): the plugin
//! formats treat "the main thread" as one thread, and plugins share statics on that assumption.
//!
//! Instances carry a tag, the project's device id, so the control side can tell them apart:
//! [`take_param_edits`] reports parameters the user moved in a plugin's own editor, and
//! [`take_states`] the plugin states that changed, both for turning into project commands.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

static MAIN: Mutex<()> = Mutex::new(());

thread_local! {
    static HOLDS_MAIN: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` as the plugins' main thread: one thread at a time, re-entrant on that thread.
pub(crate) fn main_thread<R>(f: impl FnOnce() -> R) -> R {
    if HOLDS_MAIN.with(|h| h.get()) {
        return f();
    }
    struct Release<'a>(#[allow(dead_code)] MutexGuard<'a, ()>);
    impl Drop for Release<'_> {
        fn drop(&mut self) {
            HOLDS_MAIN.with(|h| h.set(false));
        }
    }
    let _guard = Release(MAIN.lock().unwrap_or_else(|e| e.into_inner()));
    HOLDS_MAIN.with(|h| h.set(true));
    f()
}

/// Parameter values the plugin changed itself (from its editor), one slot per parameter so
/// repeated edits coalesce and recording never allocates.
pub(crate) struct Edits {
    ids: Box<[u32]>,
    values: Box<[AtomicU64]>,
    /// Not yet reported to the control side.
    dirty: Box<[AtomicBool]>,
    /// Not yet handed to the plugin's processor (VST3 editors edit the controller only).
    forward: Box<[AtomicBool]>,
    any_dirty: AtomicBool,
    any_forward: AtomicBool,
}

impl Edits {
    /// Slots for these parameter ids (any order).
    pub fn new(mut ids: Vec<u32>) -> Edits {
        ids.sort_unstable();
        ids.dedup();
        let n = ids.len();
        Edits {
            ids: ids.into_boxed_slice(),
            values: (0..n).map(|_| AtomicU64::new(0)).collect(),
            dirty: (0..n).map(|_| AtomicBool::new(false)).collect(),
            forward: (0..n).map(|_| AtomicBool::new(false)).collect(),
            any_dirty: AtomicBool::new(false),
            any_forward: AtomicBool::new(false),
        }
    }

    /// Records an edit (any thread, no allocation). Unknown ids are ignored.
    pub fn record(&self, id: u32, value: f64, forward: bool) {
        let Ok(i) = self.ids.binary_search(&id) else {
            return;
        };
        self.values[i].store(value.to_bits(), Ordering::Relaxed);
        self.dirty[i].store(true, Ordering::Release);
        self.any_dirty.store(true, Ordering::Release);
        if forward {
            self.forward[i].store(true, Ordering::Release);
            self.any_forward.store(true, Ordering::Release);
        }
    }

    fn drain(&self, flags: &[AtomicBool], any: &AtomicBool, mut f: impl FnMut(u32, f64)) {
        if !any.swap(false, Ordering::Acquire) {
            return;
        }
        for (i, flag) in flags.iter().enumerate() {
            if flag.swap(false, Ordering::Acquire) {
                f(
                    self.ids[i],
                    f64::from_bits(self.values[i].load(Ordering::Relaxed)),
                );
            }
        }
    }

    /// Edits not yet reported, as `(id, raw value)`.
    pub fn take(&self, f: impl FnMut(u32, f64)) {
        self.drain(&self.dirty, &self.any_dirty, f);
    }

    /// Edits not yet handed to the processor (audio thread, no allocation).
    pub fn take_forward(&self, f: impl FnMut(u32, f64)) {
        self.drain(&self.forward, &self.any_forward, f);
    }
}

/// What a device and its control side share.
pub(crate) struct Shared {
    pub tag: u64,
    pub kind: &'static str,
    /// The plugin's latency in samples, as of its last activation.
    pub latency: AtomicUsize,
    /// How long the plugin rings on after its input goes silent, in samples (`usize::MAX`:
    /// for ever, 0: not at all or unknown).
    pub tail: AtomicUsize,
    /// The plugin must be deactivated and activated again: the audio side stops processing,
    /// sets `parked` and plays nothing until the control side has restarted it.
    pub restart: AtomicBool,
    pub parked: AtomicBool,
    /// Reactivation failed: the device stays silent.
    pub failed: AtomicBool,
    pub edits: Edits,
}

impl Shared {
    pub fn new(tag: u64, kind: &'static str, latency: usize, params: Vec<u32>) -> Arc<Shared> {
        Arc::new(Shared {
            tag,
            kind,
            latency: AtomicUsize::new(latency),
            tail: AtomicUsize::new(0),
            restart: AtomicBool::new(false),
            parked: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            edits: Edits::new(params),
        })
    }

    /// Audio side, at the start of a block: parks for a pending restart. Returns whether the
    /// plugin may process this block (`stop` stops its processing first when it parks).
    pub fn may_process(&self, stop: impl FnOnce()) -> bool {
        if self.restart.load(Ordering::Acquire) {
            if !self.parked.load(Ordering::Acquire) {
                stop();
                self.parked.store(true, Ordering::Release);
            }
            return false;
        }
        !self.failed.load(Ordering::Relaxed)
    }

    /// Control side: runs `restart` (deactivate, activate, read the latency) once the audio
    /// side has parked, then lets it go on.
    pub fn restart_if_parked(&self, restart: impl FnOnce() -> Option<usize>) {
        if !self.restart.load(Ordering::Acquire) || !self.parked.load(Ordering::Acquire) {
            return;
        }
        match restart() {
            Some(latency) => self.latency.store(latency, Ordering::Relaxed),
            None => self.failed.store(true, Ordering::Relaxed),
        }
        self.parked.store(false, Ordering::Release);
        self.restart.store(false, Ordering::Release);
    }
}

/// The main-thread side of one instance. Called with the main-thread lock held.
pub(crate) trait Control: Send {
    /// Services the plugin's requests (callbacks, restarts).
    fn idle(&mut self, shared: &Shared);
    /// A raw edited value in studio units.
    fn studio_value(&self, id: u32, raw: f64) -> f32;
    /// The plugin's state as device data entries.
    fn save(&mut self) -> Vec<(String, String)>;
    /// Whether the plugin has an editor this platform can show.
    #[cfg(feature = "editor")]
    fn has_editor(&self) -> bool {
        false
    }
    /// Opens the plugin's editor in a window (or leaves an open one as it is).
    #[cfg(feature = "editor")]
    fn open_editor(&mut self) -> Result<(), String> {
        Err("this plugin has no editor".into())
    }
    #[cfg(feature = "editor")]
    fn close_editor(&mut self) {}
    #[cfg(feature = "editor")]
    fn editor_open(&self) -> bool {
        false
    }
}

struct Live {
    serial: u64,
    shared: Arc<Shared>,
    control: Box<dyn Control>,
    /// The data last reported by [`take_states`].
    reported: Vec<(String, String)>,
}

static LIVE: Mutex<Vec<Live>> = Mutex::new(Vec::new());
/// Tests that drain the global edits and states take this, so they do not steal each other's.
#[cfg(test)]
pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());
static SERIAL: AtomicU64 = AtomicU64::new(1);

fn live() -> MutexGuard<'static, Vec<Live>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Keeps an instance registered; dropping it unregisters (on the control side, where devices
/// are dropped), before the device lets go of its plugin.
pub(crate) struct Registration(u64);

impl Drop for Registration {
    fn drop(&mut self) {
        let serial = self.0;
        // The control object is dropped after the lock is released: it may own the plugin.
        let gone = main_thread(|| {
            let mut l = live();
            l.iter()
                .position(|e| e.serial == serial)
                .map(|i| l.remove(i))
        });
        drop(gone);
    }
}

pub(crate) fn register(shared: Arc<Shared>, control: Box<dyn Control>) -> Registration {
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    main_thread(|| {
        live().push(Live {
            serial,
            shared,
            control,
            reported: Vec::new(),
        })
    });
    Registration(serial)
}

/// Does the plugins' main-thread work: their callbacks, and restarts they asked for (after a
/// latency or port change). Call it regularly from the control side, never the audio thread.
pub fn idle() {
    main_thread(|| {
        for e in live().iter_mut() {
            e.control.idle(&e.shared);
        }
    });
}

/// A parameter the user moved in a plugin's own editor, in studio units.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamEdit {
    /// The tag the instance was created with (the project's device id).
    pub tag: u64,
    pub kind: String,
    pub param: String,
    pub value: f32,
}

/// Parameter edits made inside plugins since the last call, latest value per parameter.
pub fn take_param_edits() -> Vec<ParamEdit> {
    main_thread(|| {
        let l = live();
        let mut out = Vec::new();
        for e in l.iter() {
            e.shared.edits.take(|id, raw| {
                out.push(ParamEdit {
                    tag: e.shared.tag,
                    kind: e.shared.kind.to_string(),
                    param: id.to_string(),
                    value: e.control.studio_value(id, raw),
                })
            });
        }
        out
    })
}

/// The whole state of every running instance, as device data (what a plugin host reports for
/// the one plugin it runs).
pub fn save_all() -> Vec<(String, String)> {
    main_thread(|| live().iter_mut().flat_map(|e| e.control.save()).collect())
}

/// Plugin state that changed since the last call, as `(tag, data key, value)`: what to store
/// in the device's data (e.g. before saving the project).
pub fn take_states() -> Vec<(u64, String, String)> {
    main_thread(|| {
        let mut out = Vec::new();
        for e in live().iter_mut() {
            let now = e.control.save();
            for (k, v) in &now {
                if !e.reported.iter().any(|(rk, rv)| rk == k && rv == v) {
                    out.push((e.shared.tag, k.clone(), v.clone()));
                }
            }
            e.reported = now;
        }
        out
    })
}

#[cfg(feature = "editor")]
type Job = Box<dyn FnOnce() + Send>;

#[cfg(feature = "editor")]
static MAIN_THREAD: std::sync::OnceLock<(
    std::thread::ThreadId,
    Mutex<std::sync::mpsc::Sender<Job>>,
)> = std::sync::OnceLock::new();

/// Starts the plugins' own main thread: it calls [`idle`] about 60 times a second, and editor
/// requests ([`open_editor`], [`close_editor`]) from other threads run on it, so editor windows
/// are always made and pumped by one thread (Windows requires it). Idempotent.
#[cfg(feature = "editor")]
pub fn start_main_thread() {
    MAIN_THREAD.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        let handle = std::thread::Builder::new()
            .name("plugin-main".into())
            .spawn(move || loop {
                match rx.recv_timeout(std::time::Duration::from_millis(16)) {
                    Ok(job) => job(),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
                idle();
            })
            .expect("could not start the plugin main thread");
        (handle.thread().id(), Mutex::new(tx))
    });
}

/// Runs `f` on the plugins' main thread if one was started, else here; under the lock.
#[cfg(feature = "editor")]
fn on_main<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> R {
    if let Some((id, tx)) = MAIN_THREAD.get() {
        if std::thread::current().id() != *id {
            let (rtx, rrx) = std::sync::mpsc::channel();
            let job: Job = Box::new(move || {
                let _ = rtx.send(main_thread(f));
            });
            if tx.lock().unwrap().send(job).is_ok() {
                if let Ok(r) = rrx.recv() {
                    return r;
                }
            }
            panic!("the plugin main thread is gone");
        }
    }
    main_thread(f)
}

/// Runs `f` on the newest instance registered under `tag`.
#[cfg(feature = "editor")]
fn with_tag<R: Send + 'static>(
    tag: u64,
    f: impl FnOnce(&mut dyn Control) -> R + Send + 'static,
) -> Option<R> {
    on_main(move || {
        let mut l = live();
        l.iter_mut()
            .rev()
            .find(|e| e.shared.tag == tag)
            .map(|e| f(e.control.as_mut()))
    })
}

/// Whether the running instance `tag` has an editor this platform can show.
#[cfg(feature = "editor")]
pub fn has_editor(tag: u64) -> bool {
    with_tag(tag, |c| c.has_editor()).unwrap_or(false)
}

/// Opens the editor of the running instance `tag` in a window of its own; an open editor stays
/// as it is. The user closing the window closes the editor (on the next [`idle`]).
#[cfg(feature = "editor")]
pub fn open_editor(tag: u64) -> Result<(), String> {
    with_tag(tag, |c| c.open_editor()).unwrap_or_else(|| Err(format!("no plugin runs as {tag}")))
}

#[cfg(feature = "editor")]
pub fn close_editor(tag: u64) {
    with_tag(tag, |c| c.close_editor());
}

#[cfg(feature = "editor")]
pub fn editor_open(tag: u64) -> bool {
    with_tag(tag, |c| c.editor_open()).unwrap_or(false)
}

/// A running instance: its tag, kind and current latency in samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub tag: u64,
    pub kind: String,
    pub latency: usize,
    /// Samples it rings on after silence (`None`: for ever).
    pub tail: Option<usize>,
}

/// Every running plugin instance, oldest first.
pub fn running() -> Vec<Running> {
    main_thread(|| {
        live()
            .iter()
            .map(|e| Running {
                tag: e.shared.tag,
                kind: e.shared.kind.to_string(),
                latency: e.shared.latency.load(Ordering::Relaxed),
                tail: Some(e.shared.tail.load(Ordering::Relaxed)).filter(|t| *t != usize::MAX),
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_coalesce_and_forward_separately() {
        let e = Edits::new(vec![9, 3, 3]);
        e.record(3, 0.1, false);
        e.record(3, 0.2, true);
        e.record(4, 1.0, true);
        let mut got = Vec::new();
        e.take(|id, v| got.push((id, v)));
        assert_eq!(got, [(3, 0.2)]);
        e.take(|_, _| panic!("drained"));
        let mut fwd = Vec::new();
        e.take_forward(|id, v| fwd.push((id, v)));
        assert_eq!(fwd, [(3, 0.2)]);
    }

    #[test]
    fn restart_handshake() {
        let s = Shared::new(1, "clap:x", 0, vec![]);
        assert!(s.may_process(|| panic!("not parking")));
        s.restart.store(true, Ordering::Relaxed);
        s.restart_if_parked(|| panic!("not parked yet"));
        let mut stopped = 0;
        assert!(!s.may_process(|| stopped += 1));
        assert!(!s.may_process(|| stopped += 1));
        assert_eq!(stopped, 1, "stops processing once");
        s.restart_if_parked(|| Some(64));
        assert_eq!(s.latency.load(Ordering::Relaxed), 64);
        assert!(s.may_process(|| panic!()));
        s.restart.store(true, Ordering::Relaxed);
        assert!(!s.may_process(|| {}));
        s.restart_if_parked(|| None);
        assert!(!s.may_process(|| {}), "a failed restart stays silent");
    }

    #[test]
    fn main_thread_is_reentrant() {
        assert_eq!(main_thread(|| main_thread(|| 5)), 5);
        std::thread::spawn(|| main_thread(|| ())).join().unwrap();
    }
}
