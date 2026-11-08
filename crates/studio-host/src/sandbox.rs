//! Out-of-process plugin hosting: each hosted plugin can run in a `nervess-plugin-host` process
//! of its own, so a plugin that crashes or hangs takes down that process and not the studio.
//!
//! The studio side is an ordinary [`Instrument`] / [`Effect`] ([`remote`]) that ships every block
//! to the host through shared memory ([`shm`]): the audio buffers, a lock-free ring of events
//! (notes, parameter values, tempo) and a futex handshake ([`wake`]), so the audio thread never
//! allocates or locks. Control requests (load, state) go over the host's stdin/stdout as JSON
//! lines. The host side is [`child`].
//!
//! When the host dies, or stops finishing blocks, the instance is marked crashed: an effect
//! passes its input through, an instrument is silent, and [`status`] says so, until [`reload`]
//! starts a new host, loads the plugin again and gives it back its parameters and last state.
//!
//! A sandboxed plugin's editor opens in a window of its host ([`live::open_editor`] asks the host),
//! and the parameters the user moves there are relayed back as [`HostEvent`]s, so they reach
//! [`live::take_param_edits`] like an in-process plugin's. Sandboxing is switched on with
//! [`SANDBOX_ENV`] (`1`).

pub mod child;
mod remote;
pub mod shm;
pub mod testdev;
pub mod wake;

use crate::{live, PluginDesc};
use remote::{Conn, Remote, RemoteEffect, RemoteInstrument};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use studio_device::{DeviceInfo, Effect, Instrument};

/// The argument that makes an executable a plugin host.
pub const HOST_ARG: &str = "--host-plugin";
/// The host binary's name (without `.exe`); looked for next to the running executable.
pub const HOST_BIN: &str = "nervess-plugin-host";
/// Path of the host binary to use instead of looking for one.
pub const HOST_ENV: &str = "NERVESS_STUDIO_PLUGIN_HOST";
/// `1` runs every hosted plugin in a host process of its own; `0` or unset keeps them in the
/// studio's process.
pub const SANDBOX_ENV: &str = "NERVESS_STUDIO_PLUGIN_SANDBOX";
/// Milliseconds the audio thread waits for one block before bypassing it (default 250).
pub const BLOCK_TIMEOUT_ENV: &str = "NERVESS_STUDIO_PLUGIN_BLOCK_TIMEOUT_MS";
/// Seconds a host may stay behind before the instance counts as crashed (hung; default 5).
pub const HANG_ENV: &str = "NERVESS_STUDIO_PLUGIN_HANG_SECS";
/// Prefix of the host's reply lines on stdout.
pub const REPLY_MARK: &str = "nervess-host-reply:";
/// Prefix of the host's event lines on stdout.
pub const EVENT_MARK: &str = "nervess-host-event:";

/// A control request to a plugin host, one JSON line on its stdin.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Map the shared memory at `shm` and load the plugin.
    Load {
        shm: PathBuf,
        kind: String,
        /// What the studio's scan found, so the host does not scan.
        desc: Option<PluginDesc>,
        instrument: bool,
        sample_rate: f32,
        tag: u64,
    },
    SetData {
        key: String,
        value: String,
    },
    /// The data the plugin changed since it was last asked.
    TakeData,
    /// The plugin's whole state, as device data.
    Save,
    /// Open the plugin's editor in a window of the host's own (or leave an open one).
    OpenEditor,
    CloseEditor,
    /// Whether the plugin has an editor and whether it is open.
    EditorState,
    Quit,
}

/// A plugin host's answer to one [`Request`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Reply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub data: Vec<(String, String)>,
    #[serde(default)]
    pub latency: usize,
    #[serde(default)]
    pub sidechain: bool,
    #[serde(default)]
    pub pid: u32,
    #[serde(default)]
    pub has_editor: bool,
    #[serde(default)]
    pub editor_open: bool,
}

/// Something the host tells the studio unasked, one [`EVENT_MARK`] line on its stdout.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HostEvent {
    /// Parameters the user moved in the plugin's own editor: `(param id, studio value)`.
    #[serde(default)]
    pub edits: Vec<(String, f32)>,
}

impl Reply {
    pub fn ok() -> Reply {
        Reply {
            ok: true,
            ..Reply::default()
        }
    }
    pub fn err(e: String) -> Reply {
        Reply {
            error: Some(e),
            ..Reply::default()
        }
    }
}

fn env_flag(name: &str) -> bool {
    std::env::var(name)
        .map(|v| matches!(v.trim(), "1" | "true" | "on" | "yes"))
        .unwrap_or(false)
}

fn env_secs(name: &str, scale: f64, default: Duration) -> Duration {
    std::env::var(name)
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|s| *s > 0.0 && s.is_finite())
        .map_or(default, |s| Duration::from_secs_f64(s * scale))
}

fn block_timeout() -> Duration {
    env_secs(BLOCK_TIMEOUT_ENV, 1e-3, Duration::from_millis(250))
}

fn hang_timeout() -> Duration {
    env_secs(HANG_ENV, 1.0, Duration::from_secs(5))
}

/// Whether hosted plugins run in host processes ([`SANDBOX_ENV`]) and a host binary is there.
pub fn enabled() -> bool {
    env_flag(SANDBOX_ENV) && find_host().is_some()
}

/// Whether [`SANDBOX_ENV`] runs every plugin in a host process (not only the chosen kinds).
pub fn all_sandboxed() -> bool {
    env_flag(SANDBOX_ENV)
}

/// Whether a plugin of this kind runs in a host process: all of them with [`SANDBOX_ENV`], else
/// the kinds the user chose ([`set_sandboxed`]); always only when a host binary is there.
pub fn enabled_for(kind: &str) -> bool {
    (env_flag(SANDBOX_ENV) || sandboxed_kinds().iter().any(|k| k == kind)) && find_host().is_some()
}

/// Where the kinds chosen to run sandboxed are kept: next to the plugin cache.
fn list_path() -> Option<PathBuf> {
    Some(crate::scan::cache_path()?.with_file_name("sandboxed.json"))
}

/// The plugin kinds the user chose to run in host processes of their own.
pub fn sandboxed_kinds() -> Vec<String> {
    list_path()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Runs plugins of `kind` in a host process of their own from their next load on (`on`), or in
/// the studio's process again. Kept across sessions. Returns the kinds now on the list.
pub fn set_sandboxed(kind: &str, on: bool) -> Result<Vec<String>, String> {
    let path = list_path().ok_or("there is no place to keep the list (no data folder)")?;
    let mut kinds = sandboxed_kinds();
    kinds.retain(|k| k != kind);
    if on {
        kinds.push(kind.to_string());
        kinds.sort();
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let json = serde_json::to_vec_pretty(&kinds).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(kinds)
}

/// The host binary: [`HOST_ENV`], else [`HOST_BIN`] next to the running executable (or one
/// folder up, where cargo puts binaries next to test executables), else the running executable
/// when it called [`crate::scanner::serve_scans`] (which also serves [`HOST_ARG`]).
pub fn find_host() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(HOST_ENV).filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let exe = std::env::current_exe().ok()?;
    let name = format!("{HOST_BIN}{}", std::env::consts::EXE_SUFFIX);
    let mut dir = exe.parent();
    for _ in 0..2 {
        let Some(d) = dir else { break };
        let candidate = d.join(&name);
        if candidate.is_file() {
            return Some(candidate);
        }
        dir = d.parent();
    }
    crate::scanner::serves_itself().then_some(exe)
}

/// One sandboxed instance, shared by its device (audio side) and the control side.
pub(crate) struct Slot {
    tag: u64,
    kind: &'static str,
    instrument: bool,
    params_info: &'static [studio_device::ParamInfo],
    desc: Option<PluginDesc>,
    sample_rate: f32,
    exe: PathBuf,
    /// The last value set per parameter (`f32` bits), and whether one was: given again on reload.
    params: Box<[AtomicU32]>,
    params_set: Box<[AtomicBool]>,
    /// The data the plugin was last given or reported, given again on reload.
    data: Mutex<Vec<(String, String)>>,
    /// The control side's handle on the current host.
    conn: Mutex<Arc<Conn>>,
    /// A reloaded host for the device to take (`Arc::into_raw`).
    pending: AtomicPtr<Conn>,
    /// The host the device let go of, for the control side to drop (`Arc::into_raw`).
    retired: AtomicPtr<Conn>,
    crashed: AtomicBool,
    hung: AtomicBool,
    latency: AtomicUsize,
}

impl Slot {
    fn remember(&self, i: usize, value: f32) {
        if let (Some(p), Some(s)) = (self.params.get(i), self.params_set.get(i)) {
            p.store(value.to_bits(), Ordering::Relaxed);
            s.store(true, Ordering::Relaxed);
        }
    }

    fn remember_data(&self, key: &str, value: &str) {
        let mut d = self.data.lock().unwrap_or_else(|e| e.into_inner());
        match d.iter_mut().find(|(k, _)| k == key) {
            Some(e) => e.1 = value.to_string(),
            None => d.push((key.to_string(), value.to_string())),
        }
    }

    fn current(&self) -> Arc<Conn> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_data(&self, key: &str, value: &str) {
        self.remember_data(key, value);
        let _ = self.current().request(
            &Request::SetData {
                key: key.into(),
                value: value.into(),
            },
            remote::REQUEST_TIMEOUT,
        );
    }

    fn take_data(&self) -> Vec<(String, String)> {
        let data = self
            .current()
            .request(&Request::TakeData, remote::REQUEST_TIMEOUT)
            .map(|r| r.data)
            .unwrap_or_default();
        for (k, v) in &data {
            self.remember_data(k, v);
        }
        data
    }

    /// The plugin's whole state; what was last known when the host is gone.
    fn save(&self) -> Vec<(String, String)> {
        let conn = self.current();
        if !self.crashed.load(Ordering::Acquire) {
            if let Ok(r) = conn.request(&Request::Save, Duration::from_secs(2)) {
                for (k, v) in &r.data {
                    self.remember_data(k, v);
                }
            }
        }
        self.data.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Drops the host the device let go of, if any (control side).
    fn collect(&self) {
        let old = self.retired.swap(std::ptr::null_mut(), Ordering::AcqRel);
        if !old.is_null() {
            drop(unsafe { Arc::from_raw(old) });
        }
    }

    fn load_request(&self) -> Request {
        Request::Load {
            shm: PathBuf::new(),
            kind: self.kind.to_string(),
            desc: self.desc.clone(),
            instrument: self.instrument,
            sample_rate: self.sample_rate,
            tag: self.tag,
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.collect();
        let p = self.pending.swap(std::ptr::null_mut(), Ordering::AcqRel);
        if !p.is_null() {
            drop(unsafe { Arc::from_raw(p) });
        }
    }
}

static SLOTS: Mutex<Vec<Weak<Slot>>> = Mutex::new(Vec::new());

fn slots() -> Vec<Arc<Slot>> {
    let mut s = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
    s.retain(|w| w.strong_count() > 0);
    s.iter().filter_map(Weak::upgrade).collect()
}

/// The control side's view of a sandboxed instance, registered with [`live`] so its state is
/// saved with the project and it is listed among the running plugins.
struct RemoteControl {
    slot: Arc<Slot>,
}

impl live::Control for RemoteControl {
    fn idle(&mut self, shared: &live::Shared) {
        self.slot.collect();
        // Edits made in the plugin's editor, in the host: reported as the studio's own are.
        for (id, value) in self.slot.current().take_edits() {
            if let Ok(id) = id.parse::<u32>() {
                shared.edits.record(id, value as f64, false);
            }
        }
        shared
            .latency
            .store(self.slot.latency.load(Ordering::Relaxed), Ordering::Relaxed);
    }
    fn studio_value(&self, _id: u32, raw: f64) -> f32 {
        raw as f32
    }
    fn save(&mut self) -> Vec<(String, String)> {
        self.slot.save()
    }
    #[cfg(feature = "editor")]
    fn has_editor(&self) -> bool {
        self.slot.current().has_editor
    }
    #[cfg(feature = "editor")]
    fn open_editor(&mut self) -> Result<(), String> {
        self.slot
            .current()
            .request(&Request::OpenEditor, remote::REQUEST_TIMEOUT)
            .map(|_| ())
    }
    #[cfg(feature = "editor")]
    fn close_editor(&mut self) {
        let _ = self
            .slot
            .current()
            .request(&Request::CloseEditor, Duration::from_secs(2));
    }
    #[cfg(feature = "editor")]
    fn editor_open(&self) -> bool {
        self.slot
            .current()
            .request(&Request::EditorState, Duration::from_secs(2))
            .is_ok_and(|r| r.editor_open)
    }
}

fn new_slot(
    info: &'static DeviceInfo,
    desc: Option<PluginDesc>,
    instrument: bool,
    sample_rate: f32,
    tag: u64,
) -> Result<(Arc<Slot>, Arc<Conn>), String> {
    let exe = find_host().ok_or("there is no plugin host binary")?;
    let load = Request::Load {
        shm: PathBuf::new(),
        kind: info.kind.to_string(),
        desc: desc.clone(),
        instrument,
        sample_rate,
        tag,
    };
    let conn = Arc::new(Conn::start(&exe, load)?);
    let n = info.params.len();
    let slot = Arc::new(Slot {
        tag,
        kind: info.kind,
        instrument,
        params_info: info.params,
        desc,
        sample_rate,
        exe,
        params: (0..n).map(|_| AtomicU32::new(0)).collect(),
        params_set: (0..n).map(|_| AtomicBool::new(false)).collect(),
        data: Mutex::new(Vec::new()),
        conn: Mutex::new(conn.clone()),
        pending: AtomicPtr::new(std::ptr::null_mut()),
        retired: AtomicPtr::new(std::ptr::null_mut()),
        crashed: AtomicBool::new(false),
        hung: AtomicBool::new(false),
        latency: AtomicUsize::new(conn.latency),
    });
    SLOTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(Arc::downgrade(&slot));
    Ok((slot, conn))
}

fn register(slot: &Arc<Slot>) -> live::Registration {
    // Plugin parameter ids are numbers; edits relayed from the host are recorded by them.
    let ids = slot
        .params_info
        .iter()
        .filter_map(|p| p.id.parse::<u32>().ok())
        .collect();
    let shared = live::Shared::new(
        slot.tag,
        slot.kind,
        slot.latency.load(Ordering::Relaxed),
        ids,
    );
    live::register(shared, Box::new(RemoteControl { slot: slot.clone() }))
}

/// A sandboxed instrument: `info` and `desc` as the in-process loader would use them (`desc`
/// is `None` for the host's test devices).
pub fn instrument(
    info: &'static DeviceInfo,
    desc: Option<PluginDesc>,
    sample_rate: f32,
    tag: u64,
) -> Result<Box<dyn Instrument>, String> {
    let (slot, conn) = new_slot(info, desc, true, sample_rate, tag)?;
    let registration = register(&slot);
    Ok(Box::new(Registered {
        device: RemoteInstrument {
            info,
            remote: Remote::new(slot, conn),
        },
        _registration: registration,
    }))
}

/// A sandboxed effect (see [`instrument`]).
pub fn effect(
    info: &'static DeviceInfo,
    desc: Option<PluginDesc>,
    sample_rate: f32,
    tag: u64,
) -> Result<Box<dyn Effect>, String> {
    let (slot, conn) = new_slot(info, desc, false, sample_rate, tag)?;
    let registration = register(&slot);
    Ok(Box::new(Registered {
        device: RemoteEffect {
            info,
            remote: Remote::new(slot, conn),
        },
        _registration: registration,
    }))
}

/// A device and its registration with [`live`], dropped device first.
struct Registered<D> {
    device: D,
    _registration: live::Registration,
}

impl<D: Instrument> Instrument for Registered<D> {
    fn info(&self) -> &'static DeviceInfo {
        self.device.info()
    }
    fn set_param(&mut self, id: &str, value: f32) {
        self.device.set_param(id, value)
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.device.note_on(pitch, velocity)
    }
    fn note_off(&mut self, pitch: u8) {
        self.device.note_off(pitch)
    }
    fn all_notes_off(&mut self) {
        self.device.all_notes_off()
    }
    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.device.render(left, right)
    }
    fn set_data(&mut self, key: &str, value: &str) {
        self.device.set_data(key, value)
    }
    fn take_data(&mut self) -> Vec<(String, String)> {
        self.device.take_data()
    }
    fn latency(&self) -> usize {
        self.device.latency()
    }
    fn pitch_bend(&mut self, bend: f32) {
        self.device.pitch_bend(bend)
    }
    fn mod_wheel(&mut self, amount: f32) {
        self.device.mod_wheel(amount)
    }
    fn set_tempo(&mut self, bpm: f32) {
        self.device.set_tempo(bpm)
    }
}

impl<D: Effect> Effect for Registered<D> {
    fn info(&self) -> &'static DeviceInfo {
        self.device.info()
    }
    fn set_param(&mut self, id: &str, value: f32) {
        self.device.set_param(id, value)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.device.process(left, right)
    }
    fn accepts_sidechain(&self) -> bool {
        self.device.accepts_sidechain()
    }
    fn process_sidechain(&mut self, l: &mut [f32], r: &mut [f32], kl: &[f32], kr: &[f32]) {
        self.device.process_sidechain(l, r, kl, kr)
    }
    fn reset(&mut self) {
        self.device.reset()
    }
    fn latency(&self) -> usize {
        self.device.latency()
    }
    fn set_tempo(&mut self, bpm: f32) {
        self.device.set_tempo(bpm)
    }
    fn set_position(&mut self, beats: f64) {
        self.device.set_position(beats)
    }
    fn gain_reduction_db(&self) -> f32 {
        self.device.gain_reduction_db()
    }
    fn set_data(&mut self, key: &str, value: &str) {
        self.device.set_data(key, value)
    }
    fn take_data(&mut self) -> Vec<(String, String)> {
        self.device.take_data()
    }
}

/// A sandboxed instance as the control side sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    /// The tag it was created with (the project's device id).
    pub tag: u64,
    pub kind: String,
    /// The host process's id.
    pub pid: u32,
    /// The host exited or stopped answering: the device is bypassed until [`reload`].
    pub crashed: bool,
    /// It stopped answering (rather than exiting).
    pub hung: bool,
    pub latency: usize,
}

/// Every sandboxed instance, oldest first.
pub fn status() -> Vec<Status> {
    slots()
        .iter()
        .map(|s| {
            let conn = s.current();
            Status {
                tag: s.tag,
                kind: s.kind.to_string(),
                pid: conn.pid,
                crashed: s.crashed.load(Ordering::Acquire) || conn.dead.load(Ordering::Acquire),
                hung: s.hung.load(Ordering::Acquire),
                latency: s.latency.load(Ordering::Relaxed),
            }
        })
        .collect()
}

/// The instances of `tag` whose host crashed.
pub fn crashed(tag: u64) -> bool {
    status().iter().any(|s| s.tag == tag && s.crashed)
}

/// Starts a new host for every sandboxed instance under `tag` (crashed or not), loads the plugin
/// in it and gives it back its parameter values and last known state; the device switches over
/// at its next block. Returns how many instances were reloaded. Control side only: it blocks
/// while the plugin loads.
pub fn reload(tag: u64) -> Result<usize, String> {
    let mut n = 0;
    for slot in slots().into_iter().filter(|s| s.tag == tag) {
        slot.collect();
        let conn = Arc::new(Conn::start(&slot.exe, slot.load_request())?);
        let data = slot.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for (k, v) in &data {
            conn.request(
                &Request::SetData {
                    key: k.clone(),
                    value: v.clone(),
                },
                remote::REQUEST_TIMEOUT,
            )?;
        }
        // The device has not got this host yet, so the control side is the ring's one producer.
        let ring = &conn.shm.header().ring;
        for (i, (p, set)) in slot.params.iter().zip(slot.params_set.iter()).enumerate() {
            if set.load(Ordering::Relaxed) {
                ring.push(shm::Event {
                    kind: shm::ev::PARAM,
                    a: i as u32,
                    value: f32::from_bits(p.load(Ordering::Relaxed)) as f64,
                });
            }
        }
        slot.latency.store(conn.latency, Ordering::Relaxed);
        let old_conn = std::mem::replace(
            &mut *slot.conn.lock().unwrap_or_else(|e| e.into_inner()),
            conn.clone(),
        );
        let old = slot
            .pending
            .swap(Arc::into_raw(conn).cast_mut(), Ordering::AcqRel);
        if !old.is_null() {
            // An earlier reload the device never took (it has not run since).
            drop(unsafe { Arc::from_raw(old) });
        }
        // Old hosts are told to quit when the device lets go of them; a hung one is killed now.
        if slot.hung.load(Ordering::Acquire) {
            old_conn.kill();
        }
        n += 1;
    }
    Ok(n)
}
