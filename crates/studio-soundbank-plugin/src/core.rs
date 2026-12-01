//! The plugin's core, shared by the CLAP and VST3 entry points.
//!
//! - [`Core`] (main thread): the parameter table, the library, the selected bank, the state, and
//!   a worker thread that does everything slow: reading the library, decoding a bank into a
//!   [`Multisampler`], downloading when `Fetch` is pressed.
//! - [`Engine`] (audio thread): holds the playing instrument, applies parameter changes and
//!   notes, renders. It never allocates, locks or blocks: a finished instrument arrives through
//!   a lock-free queue, and the one it replaces goes back through another to be dropped on the
//!   worker. Parameter values live in atomics.
//!
//! The plugin plays through the studio's own `synth.multisampler`, so SF2, SFZ and WAV folders
//! behave exactly as they do in the studio (presets, velocity layers, round robins, loops).

use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{JoinHandle, Thread};
use std::time::Duration;
use studio_core::SoundbankLink;
use studio_device::{Instrument, Unit};
use studio_soundbank::{
    default_data_dir, entry_for_link, link_for, Downloads, HttpFetch, Library, Progress, State,
};
use studio_synths::multisampler::{self, Multisampler};

/// Which soundbank: 0 keeps the saved one, `n` picks the n-th of the library's list (sorted by
/// id). A host that sends every parameter's default when it loads the plugin changes nothing.
pub const PARAM_BANK: u32 = 0;
/// Which preset of a SoundFont: 0 keeps the saved one, `n` picks the n-th.
pub const PARAM_PROGRAM: u32 = 1;
/// A trigger: downloads the selected bank when it is not on disk.
pub const PARAM_FETCH: u32 = 2;
/// The multisampler's own parameters follow, in the order its `DeviceInfo` lists them.
pub const FIRST_DEVICE_PARAM: u32 = 3;

/// The Bank parameter's steps.
pub const BANK_SLOTS: u32 = 128;
/// The Program parameter's steps.
pub const PROGRAM_SLOTS: u32 = 128;

/// A parameter as a host sees it.
#[derive(Debug, Clone)]
pub struct ParamSpec {
    pub id: u32,
    /// The multisampler's parameter id; empty for the plugin's own three.
    pub key: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub stepped: bool,
    pub choices: &'static [&'static str],
    pub unit: &'static str,
}

fn unit_label(u: Unit) -> &'static str {
    match u {
        Unit::Hz => "Hz",
        Unit::Db => "dB",
        Unit::Ms => "ms",
        Unit::Seconds => "s",
        Unit::Semitones => "st",
        Unit::Cents => "ct",
        Unit::Bpm => "bpm",
        Unit::Normal => "%",
        _ => "",
    }
}

/// The parameter table: Bank, Program, Fetch, then the multisampler's, from its own description
/// (so a knob added there appears here).
pub fn specs() -> &'static [ParamSpec] {
    static SPECS: OnceLock<Vec<ParamSpec>> = OnceLock::new();
    SPECS.get_or_init(|| {
        let mut v = vec![
            ParamSpec {
                id: PARAM_BANK,
                key: "",
                name: "Bank",
                group: "Soundbank",
                min: 0.0,
                max: BANK_SLOTS as f64,
                default: 0.0,
                stepped: true,
                choices: &[],
                unit: "",
            },
            ParamSpec {
                id: PARAM_PROGRAM,
                key: "",
                name: "Program",
                group: "Soundbank",
                min: 0.0,
                max: PROGRAM_SLOTS as f64,
                default: 0.0,
                stepped: true,
                choices: &[],
                unit: "",
            },
            ParamSpec {
                id: PARAM_FETCH,
                key: "",
                name: "Fetch",
                group: "Soundbank",
                min: 0.0,
                max: 1.0,
                default: 0.0,
                stepped: true,
                choices: &["Idle", "Fetch"],
                unit: "",
            },
        ];
        for (i, p) in multisampler::INFO.params.iter().enumerate() {
            v.push(ParamSpec {
                id: FIRST_DEVICE_PARAM + i as u32,
                key: p.id,
                name: p.name,
                group: if p.group.is_empty() { "Sound" } else { p.group },
                min: p.min as f64,
                max: p.max as f64,
                default: p.default as f64,
                stepped: p.unit == Unit::Choice || p.unit == Unit::Toggle,
                choices: p.choices,
                unit: unit_label(p.unit),
            });
        }
        v
    })
}

/// The index of a parameter id in [`specs`].
pub fn spec_index(id: u32) -> Option<usize> {
    specs().iter().position(|s| s.id == id)
}

/// A bank as the plugin's lists show it.
#[derive(Debug, Clone, PartialEq)]
pub struct BankRow {
    pub id: String,
    pub name: String,
    pub licence: String,
    pub state: State,
    pub downloadable: bool,
}

impl BankRow {
    /// "Salamander Grand Piano · CC-BY-3.0", with a marker when it is not on disk.
    pub fn label(&self) -> String {
        let here = match self.state {
            State::Downloaded | State::Linked => "",
            State::Available => " (not downloaded)",
            State::Missing => " (file missing)",
        };
        format!("{} · {}{}", self.name, self.licence, here)
    }
}

#[derive(Debug, Clone, Default)]
struct Selected {
    id: String,
    link: Option<SoundbankLink>,
    /// The preset (an index into the bank's presets).
    program: usize,
    /// A preset to find by name once the bank's presets are known (state restored).
    program_name: Option<String>,
}

enum Msg {
    Load(Box<Multisampler>),
    Clear,
}

/// What the worker, the controller and the audio thread share.
pub struct Shared {
    values: Vec<AtomicU64>,
    generation: AtomicU64,
    /// The generation the worker last finished.
    seen: AtomicU64,
    fetches: AtomicU64,
    /// The Bank and Program values the worker last acted on: a value that is the same again is
    /// not a request.
    synced_bank: AtomicU64,
    synced_program: AtomicU64,
    run: AtomicBool,
    /// Held while the selected bank is being built, by the worker or by `Core::engine`.
    loading: Mutex<()>,
    sample_rate: AtomicU64,
    worker: OnceLock<Thread>,
    lib: Library,
    banks: Mutex<Vec<BankRow>>,
    programs: Mutex<Vec<String>>,
    selected: Mutex<Selected>,
    pending_select: Mutex<Option<Selected>>,
    status: Mutex<String>,
    to_audio: Mutex<Option<rtrb::Producer<Msg>>>,
    from_audio: Mutex<Option<rtrb::Consumer<Box<Multisampler>>>>,
}

impl Shared {
    fn wake(&self) {
        if let Some(t) = self.worker.get() {
            t.unpark();
        }
    }

    /// A parameter's current plain value.
    pub fn value(&self, id: u32) -> Option<f64> {
        spec_index(id).map(|i| f64::from_bits(self.values[i].load(Ordering::Relaxed)))
    }

    fn store(&self, id: u32, v: f64) {
        if let Some(i) = spec_index(id) {
            self.values[i].store(v.to_bits(), Ordering::Relaxed);
        }
    }

    /// Sets a parameter from any thread (a host's main-thread call or the audio thread's event).
    pub fn set_value(&self, id: u32, v: f64) {
        let Some(i) = spec_index(id) else { return };
        let s = &specs()[i];
        let v = if v.is_finite() {
            v.clamp(s.min, s.max)
        } else {
            s.default
        };
        let v = if s.stepped { v.round() } else { v };
        let old = f64::from_bits(self.values[i].swap(v.to_bits(), Ordering::Relaxed));
        match id {
            PARAM_BANK | PARAM_PROGRAM if old != v => {
                self.generation.fetch_add(1, Ordering::Release);
                self.wake();
            }
            PARAM_FETCH if old < 0.5 && v >= 0.5 => {
                self.fetches.fetch_add(1, Ordering::Release);
                self.wake();
            }
            _ => {}
        }
    }

    /// The banks the Bank parameter chooses among.
    pub fn banks(&self) -> Vec<BankRow> {
        self.banks.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The presets of the selected bank.
    pub fn programs(&self) -> Vec<String> {
        self.programs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// What the plugin is doing about its bank, for a host that can show a line of text.
    pub fn status(&self) -> String {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The id of the selected bank.
    pub fn selected_id(&self) -> String {
        self.selected
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .id
            .clone()
    }

    /// The selected bank as the Bank parameter lists it ("Name · LICENCE"), "" when none.
    pub fn selected_label(&self) -> String {
        let id = self.selected_id();
        self.banks()
            .iter()
            .find(|b| b.id == id)
            .map(BankRow::label)
            .unwrap_or_default()
    }

    /// The selected preset's name.
    pub fn selected_program(&self) -> String {
        let p = self
            .selected
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .program;
        self.programs().get(p).cloned().unwrap_or_default()
    }

    /// The Bank value whose text starts with `text` (a bank typed by name in a host): 0 is "As
    /// saved", so the n-th bank of the list is value n.
    pub fn bank_value_for_text(&self, text: &str) -> Option<f64> {
        let t = text.to_lowercase();
        self.banks()
            .iter()
            .position(|b| b.label().to_lowercase().starts_with(&t))
            .map(|i| (i + 1) as f64)
    }

    /// The text a host shows for a parameter value.
    pub fn text(&self, id: u32, v: f64) -> String {
        match id {
            PARAM_BANK | PARAM_PROGRAM if v.round() < 1.0 => "As saved".to_string(),
            PARAM_BANK => self
                .banks()
                .get(v.round() as usize - 1)
                .map_or_else(|| "—".to_string(), BankRow::label),
            PARAM_PROGRAM => self
                .programs()
                .get(v.round() as usize - 1)
                .cloned()
                .unwrap_or_else(|| "—".to_string()),
            _ => {
                let Some(s) = spec_index(id).map(|i| &specs()[i]) else {
                    return String::new();
                };
                if !s.choices.is_empty() {
                    return s
                        .choices
                        .get(v.round().max(0.0) as usize)
                        .copied()
                        .unwrap_or("")
                        .to_string();
                }
                match s.unit {
                    "%" => format!("{:.0} %", v * 100.0),
                    "" => format!("{v:.2}"),
                    u => format!("{v:.2} {u}"),
                }
            }
        }
    }
}

/// The plugin, as the main thread holds it.
pub struct Core {
    pub shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl Core {
    /// A plugin reading the library in `data_dir` (the studio's when `None`).
    pub fn new(data_dir: Option<&std::path::Path>) -> Core {
        let dir = data_dir
            .map(|d| d.to_path_buf())
            .unwrap_or_else(default_data_dir);
        // The starter sets next to the plugin file, when it is installed with them; else the
        // library's own rule (the studio's executable, `NERVESS_SOUNDBANKS_DIR`).
        let mut lib = Library::open(&dir);
        if let Some(bundled) = crate::locate::bundled_dir() {
            lib = lib.with_bundled(&bundled);
        }
        let values = specs()
            .iter()
            .map(|s| AtomicU64::new(s.default.to_bits()))
            .collect();
        let shared = Arc::new(Shared {
            values,
            generation: AtomicU64::new(1),
            seen: AtomicU64::new(0),
            fetches: AtomicU64::new(0),
            synced_bank: AtomicU64::new(0),
            synced_program: AtomicU64::new(0),
            run: AtomicBool::new(true),
            loading: Mutex::new(()),
            sample_rate: AtomicU64::new(48_000f64.to_bits()),
            worker: OnceLock::new(),
            lib,
            banks: Mutex::new(Vec::new()),
            programs: Mutex::new(Vec::new()),
            selected: Mutex::new(Selected::default()),
            pending_select: Mutex::new(None),
            status: Mutex::new(String::new()),
            to_audio: Mutex::new(None),
            from_audio: Mutex::new(None),
        });
        // The list is there before the host asks for a value's text.
        refresh_banks(&shared);
        let w = shared.clone();
        let worker = std::thread::Builder::new()
            .name("soundbank-plugin".into())
            .spawn(move || worker_loop(w))
            .ok();
        if let Some(h) = &worker {
            let _ = shared.worker.set(h.thread().clone());
        }
        Core { shared, worker }
    }

    /// The audio side for a sample rate: it takes over the instruments the worker builds.
    pub fn engine(&self, sample_rate: f64) -> Engine {
        let (to_audio, rx) = rtrb::RingBuffer::new(4);
        let (tx, from_audio) = rtrb::RingBuffer::new(8);
        *self
            .shared
            .to_audio
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(to_audio);
        *self
            .shared
            .from_audio
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(from_audio);
        self.shared
            .sample_rate
            .store(sample_rate.to_bits(), Ordering::Relaxed);
        // Build the selected bank at this rate now, here (activation may block; the audio thread
        // never does): the first block already plays it, which is also what makes an offline
        // render the same every time.
        {
            let _building = self
                .shared
                .loading
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            // Marked done inside the lock: the worker, which may already have seen the bump,
            // checks again once it holds the lock and finds nothing left to do.
            let gen = self.shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
            load(&self.shared);
            self.shared.seen.fetch_max(gen, Ordering::AcqRel);
        }
        Engine {
            shared: self.shared.clone(),
            ms: None,
            rx,
            tx,
        }
    }

    /// The plugin's saved state: the bank (with the link a project keeps, so a machine without
    /// it can fetch it again), the preset and every parameter.
    pub fn save_state(&self) -> Vec<u8> {
        let sel = self
            .shared
            .selected
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let program = sel.program;
        let name = self.shared.programs().get(program).cloned();
        let params: serde_json::Map<String, Value> = specs()
            .iter()
            .filter(|s| !s.key.is_empty())
            .map(|s| {
                (
                    s.key.to_string(),
                    json!(self.shared.value(s.id).unwrap_or(s.default)),
                )
            })
            .collect();
        let link = self
            .shared
            .lib
            .get(&sel.id)
            .map(|e| link_for(&e))
            .or(sel.link);
        serde_json::to_vec(&json!({
            "version": 1,
            "bank": sel.id,
            "link": link,
            "program": program,
            "program_name": name,
            "params": params,
        }))
        .unwrap_or_default()
    }

    /// Restores a saved state. A bank this library lacks is rebuilt from its link (so `Fetch`
    /// downloads it again).
    pub fn load_state(&self, bytes: &[u8]) -> Result<(), String> {
        let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("state: {e}"))?;
        if v["version"] != 1 {
            return Err("state: an unknown version".into());
        }
        if let Some(params) = v["params"].as_object() {
            for s in specs().iter().filter(|s| !s.key.is_empty()) {
                if let Some(x) = params.get(s.key).and_then(Value::as_f64) {
                    self.shared.set_value(s.id, x);
                }
            }
        }
        let id = v["bank"].as_str().unwrap_or("").to_string();
        let link = serde_json::from_value::<SoundbankLink>(v["link"].clone()).ok();
        let program = v["program"]
            .as_u64()
            .unwrap_or(0)
            .min((PROGRAM_SLOTS - 1) as u64) as usize;
        *self
            .shared
            .pending_select
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Selected {
            id,
            link,
            program,
            program_name: v["program_name"].as_str().map(str::to_string),
        });
        self.shared.generation.fetch_add(1, Ordering::Release);
        self.shared.wake();
        Ok(())
    }

    /// Waits (up to `ms`) until the worker has settled: no pending request and no download.
    /// For tests and for hosts that render offline right after loading.
    pub fn wait_idle(&self, ms: u64) -> bool {
        let end = std::time::Instant::now() + Duration::from_millis(ms);
        loop {
            let idle = self.shared.generation.load(Ordering::Acquire)
                == self.shared.seen.load(Ordering::Acquire)
                && !self.shared.status().starts_with("downloading");
            if idle {
                return true;
            }
            if std::time::Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.shared.run.store(false, Ordering::Release);
        self.shared.wake();
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

/// Re-reads the library into the bank list (sorted by id) and makes sure the selected bank is in
/// it: a bank a restored state names but this library lacks is rebuilt from its link.
fn refresh_banks(sh: &Shared) {
    let sel = sh
        .selected
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if !sel.id.is_empty() && sh.lib.get(&sel.id).is_none() {
        if let Some(e) = sel.link.as_ref().and_then(entry_for_link) {
            let _ = sh.lib.put(e);
        }
    }
    // A discovered candidate the plugin cannot get (a link to somebody's page) is no choice
    // here; the bank the state names, and every bank the user added, stay in the list.
    let mut rows: Vec<BankRow> = sh
        .lib
        .list()
        .into_iter()
        .filter(|v| {
            v.entry.discovery.is_none()
                || v.state != State::Available
                || v.downloadable
                || v.entry.id == sel.id
        })
        .map(|v| BankRow {
            id: v.entry.id.clone(),
            name: v.entry.name.clone(),
            licence: v.entry.licence.id.clone(),
            state: v.state,
            downloadable: v.downloadable,
        })
        .collect();
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    // Discovery can list hundreds of banks to download: when they do not all fit, the ones on
    // this machine come first (in id order), so a bank the user has is always selectable.
    if rows.len() > BANK_SLOTS as usize {
        let here = |r: &BankRow| matches!(r.state, State::Downloaded | State::Linked);
        rows.sort_by_key(|r| !here(r));
    }
    rows.truncate(BANK_SLOTS as usize);
    *sh.banks.lock().unwrap_or_else(|e| e.into_inner()) = rows;
}

fn set_status(sh: &Shared, s: impl Into<String>) {
    *sh.status.lock().unwrap_or_else(|e| e.into_inner()) = s.into();
}

/// Builds the selected bank's instrument (or says why it cannot) and hands it to the audio side.
fn load(sh: &Shared) {
    // A restored state names its bank; otherwise the Bank parameter does.
    let restored = sh
        .pending_select
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some(p) = restored.clone() {
        *sh.selected.lock().unwrap_or_else(|e| e.into_inner()) = p;
    }
    refresh_banks(sh);
    let banks = sh.banks();
    {
        let mut sel = sh.selected.lock().unwrap_or_else(|e| e.into_inner());
        let bank_v = sh.value(PARAM_BANK).unwrap_or(0.0) as u64;
        let prog_v = sh.value(PARAM_PROGRAM).unwrap_or(0.0) as u64;
        let bank_moved = bank_v != sh.synced_bank.swap(bank_v, Ordering::Relaxed);
        let prog_moved = prog_v != sh.synced_program.swap(prog_v, Ordering::Relaxed);
        // The host moved a parameter (a restored state is not a move).
        if restored.is_none() {
            if bank_moved && bank_v > 0 {
                if let Some(b) = banks.get(bank_v as usize - 1) {
                    sel.id = b.id.clone();
                    sel.program = 0;
                    sel.program_name = None;
                }
            }
            if prog_moved && prog_v > 0 {
                sel.program = prog_v as usize - 1;
                sel.program_name = None;
            }
        }
        if sel.id.is_empty() {
            // Nothing chosen yet: the first bank that is on disk, else the first.
            let first = banks
                .iter()
                .find(|b| matches!(b.state, State::Downloaded | State::Linked))
                .or(banks.first());
            if let Some(b) = first {
                sel.id = b.id.clone();
            }
        }
    }
    let sel = sh
        .selected
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let Some(entry) = sh.lib.get(&sel.id) else {
        set_status(sh, "no soundbank selected");
        send(sh, Msg::Clear);
        return;
    };
    let view = sh.lib.view(entry.clone());
    if !matches!(view.state, State::Downloaded | State::Linked) {
        let how = if view.downloadable {
            "set Fetch to download it"
        } else {
            "link its file in the studio"
        };
        set_status(sh, format!("{} is not on disk: {how}", entry.name));
        sh.programs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        send(sh, Msg::Clear);
        return;
    }
    let programs = sh.lib.programs(&entry.id).unwrap_or_default();
    // A preset named in a restored state wins over the index.
    let mut program = sel.program;
    if let Some(n) = &sel.program_name {
        if let Some(i) = programs.iter().position(|p| p == n) {
            program = i;
        }
    }
    program = program.min(programs.len().saturating_sub(1));
    {
        let mut s = sh.selected.lock().unwrap_or_else(|e| e.into_inner());
        s.program = program;
        s.program_name = None;
    }
    *sh.programs.lock().unwrap_or_else(|e| e.into_inner()) = programs.clone();
    let rate = f64::from_bits(sh.sample_rate.load(Ordering::Relaxed)) as f32;
    let mut ms = Box::new(Multisampler::new(rate));
    for s in specs().iter().filter(|s| !s.key.is_empty()) {
        ms.set_param(s.key, sh.value(s.id).unwrap_or(s.default) as f32);
    }
    // The file itself, not a `soundbank:` path: this instance reads its own library, whatever
    // other instances or tools in the process have installed as the resolver.
    let Some(path) = sh.lib.path_of(&entry.id, "") else {
        set_status(sh, format!("{} is not on disk", entry.name));
        send(sh, Msg::Clear);
        return;
    };
    // The sampler reads sample paths as text: a path that is not UTF-8 is an error shown here,
    // not a lossy name the sampler then fails to open (which would play its factory tone).
    let Ok(path) = path.into_os_string().into_string() else {
        set_status(
            sh,
            format!("{} cannot be read: its path is not text", entry.name),
        );
        send(sh, Msg::Clear);
        return;
    };
    if entry.format == studio_soundbank::Format::Sf2 {
        ms.set_data("sf2_preset", &program.to_string());
    }
    ms.set_data(entry.format.data_key(), &path);
    set_status(sh, format!("{} · {}", entry.name, entry.licence.id));
    send(sh, Msg::Load(ms));
}

fn send(sh: &Shared, m: Msg) {
    let mut q = sh.to_audio.lock().unwrap_or_else(|e| e.into_inner());
    match q.as_mut() {
        // A full queue means the audio side is far behind: the newest request replaces nothing
        // and is dropped, the next parameter change asks again.
        Some(tx) => {
            let _ = tx.push(m);
        }
        None => drop(m),
    }
}

/// Drops the instruments the audio thread is done with (freeing memory is the worker's job).
fn collect(sh: &Shared) {
    if let Some(rx) = sh
        .from_audio
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
    {
        while rx.pop().is_ok() {}
    }
}

fn worker_loop(sh: Arc<Shared>) {
    let mut fetched = 0u64;
    while sh.run.load(Ordering::Acquire) {
        collect(&sh);
        let gen = sh.generation.load(Ordering::Acquire);
        if gen != sh.seen.load(Ordering::Acquire) {
            {
                let _building = sh.loading.lock().unwrap_or_else(|e| e.into_inner());
                // Someone else (activation) may have built it while this waited for the lock.
                let gen = sh.generation.load(Ordering::Acquire);
                if gen != sh.seen.load(Ordering::Acquire) {
                    load(&sh);
                    sh.seen.fetch_max(gen, Ordering::AcqRel);
                }
            }
            continue;
        }
        let f = sh.fetches.load(Ordering::Acquire);
        if f != fetched {
            fetched = f;
            fetch(&sh);
            continue;
        }
        std::thread::park_timeout(Duration::from_millis(250));
    }
}

/// Downloads the selected bank (only because `Fetch` was pressed), then loads it.
fn fetch(sh: &Shared) {
    let id = sh
        .selected
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .id
        .clone();
    // Only a bank that is not on disk is fetched; one that is here stays as it is.
    if let Some(e) = sh.lib.get(&id) {
        if matches!(sh.lib.view(e).state, State::Downloaded | State::Linked) {
            set_status(sh, format!("{id} is already on disk"));
            return;
        }
    }
    let jobs = Downloads::global();
    if let Err(e) = jobs.start(&sh.lib, &id, Arc::new(HttpFetch)) {
        set_status(sh, e);
        return;
    }
    loop {
        match jobs.progress(&id) {
            Some(Progress::Running {
                bytes,
                total,
                stage,
            }) => {
                let pc = total
                    .filter(|t| *t > 0)
                    .map(|t| format!(" {}%", bytes * 100 / t))
                    .unwrap_or_default();
                set_status(sh, format!("downloading {id}: {stage}{pc}"));
            }
            Some(Progress::Failed(e)) => {
                set_status(sh, format!("download failed: {e}"));
                return;
            }
            _ => break,
        }
        if !sh.run.load(Ordering::Acquire) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Loaded as soon as it is there.
    sh.generation.fetch_add(1, Ordering::Release);
}

/// The audio thread's half. Everything here is real-time safe.
pub struct Engine {
    shared: Arc<Shared>,
    ms: Option<Box<Multisampler>>,
    rx: rtrb::Consumer<Msg>,
    tx: rtrb::Producer<Box<Multisampler>>,
}

impl Engine {
    /// Takes over a finished instrument, if the worker made one. Call at the top of a block.
    pub fn poll(&mut self) {
        while let Ok(m) = self.rx.pop() {
            let old = match m {
                Msg::Load(mut ms) => {
                    // The values the host set while it was being built.
                    for s in specs().iter().filter(|s| !s.key.is_empty()) {
                        ms.set_param(s.key, self.shared.value(s.id).unwrap_or(s.default) as f32);
                    }
                    self.ms.replace(ms)
                }
                Msg::Clear => self.ms.take(),
            };
            if let Some(old) = old {
                // Dropped on the worker; if that queue were ever full the instrument is leaked
                // rather than freed here.
                if let Err(rtrb::PushError::Full(o)) = self.tx.push(old) {
                    std::mem::forget(o);
                }
            }
        }
    }

    /// A parameter change from the host (plain value).
    pub fn set_param(&mut self, id: u32, v: f64) {
        self.shared.set_value(id, v);
        if let (Some(i), Some(ms)) = (spec_index(id), self.ms.as_mut()) {
            let s = &specs()[i];
            if !s.key.is_empty() {
                ms.set_param(s.key, self.shared.value(id).unwrap_or(v) as f32);
            }
        }
    }

    pub fn note_on(&mut self, pitch: u8, velocity: f32) {
        if let Some(ms) = self.ms.as_mut() {
            ms.note_on(pitch, velocity);
        }
    }

    pub fn note_off(&mut self, pitch: u8) {
        if let Some(ms) = self.ms.as_mut() {
            ms.note_off(pitch);
        }
    }

    pub fn all_notes_off(&mut self) {
        if let Some(ms) = self.ms.as_mut() {
            ms.all_notes_off();
        }
    }

    pub fn pitch_bend(&mut self, bend: f32) {
        if let Some(ms) = self.ms.as_mut() {
            ms.pitch_bend(bend);
        }
    }

    pub fn control_change(&mut self, number: u8, value: f32) {
        if let Some(ms) = self.ms.as_mut() {
            match number {
                1 => ms.mod_wheel(value),
                _ => ms.control_change(number, value),
            }
        }
    }

    /// Adds the next frames of sound to `left` and `right` (the caller clears them).
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        if let Some(ms) = self.ms.as_mut() {
            ms.render(left, right);
        }
    }

    /// Whether an instrument is loaded.
    pub fn loaded(&self) -> bool {
        self.ms.is_some()
    }
}
