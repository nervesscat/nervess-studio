//! Loading `.vst3` bundles: the module's entry function is called once per bundle, and the
//! library and its factory stay loaded for the rest of the process.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use vst3::ComPtr;
use vst3::Steinberg::IPluginFactory;

/// A loaded bundle's class factory. `'static`: modules are never unloaded.
#[derive(Clone, Copy)]
pub(crate) struct Factory(pub &'static ComPtr<IPluginFactory>);

// SAFETY: factories are documented as callable from the main thread; the registry serialises
// access through `LOADED`'s lock while loading, and instances are made off the audio thread.
unsafe impl Send for Factory {}
unsafe impl Sync for Factory {}

static LOADED: OnceLock<Mutex<HashMap<PathBuf, Factory>>> = OnceLock::new();

/// The architecture folder inside `Contents/` of a bundle.
#[cfg(target_os = "linux")]
fn arch_dir() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x86_64-linux",
        "aarch64" => "aarch64-linux",
        "x86" => "i386-linux",
        "arm" => "armv7l-linux",
        other => other,
    }
}

/// The shared library inside a bundle, or the path itself for a single-file plugin.
fn binary(path: &Path) -> PathBuf {
    if !path.is_dir() {
        return path.to_path_buf();
    }
    // Windows bundles name the binary after the bundle itself (`x.vst3/Contents/x86_64-win/x.vst3`).
    #[cfg(not(windows))]
    let stem = path.file_stem().unwrap_or_default();
    let contents = path.join("Contents");
    #[cfg(target_os = "linux")]
    {
        let mut so = stem.to_os_string();
        so.push(".so");
        contents.join(arch_dir()).join(so)
    }
    #[cfg(target_os = "macos")]
    {
        contents.join("MacOS").join(stem)
    }
    #[cfg(windows)]
    {
        // Windows bundles keep the binary under the bundle's own file name.
        let _ = stem;
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64-win"
        } else {
            "x86_64-win"
        };
        contents
            .join(arch)
            .join(path.file_name().unwrap_or_default())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (stem, contents);
        path.to_path_buf()
    }
}

type GetFactory = unsafe extern "system" fn() -> *mut IPluginFactory;

/// Loads a bundle, runs its module entry and returns its factory (or the one loaded before).
pub(crate) fn load(path: &Path) -> Result<Factory, String> {
    let loaded = LOADED.get_or_init(Default::default);
    let mut loaded = loaded.lock().unwrap();
    if let Some(f) = loaded.get(path) {
        return Ok(*f);
    }
    let bin = binary(path);
    // SAFETY: loading a plugin runs its initialisers; that is what hosting a plugin means.
    let lib = unsafe { crate::clap::open_library(&bin) }
        .map_err(|e| format!("{}: {e}", bin.display()))?;
    let get_factory: GetFactory = unsafe {
        *lib.get::<GetFactory>(b"GetPluginFactory\0")
            .map_err(|e| format!("not a VST3 module: {e}"))?
    };
    module_entry(lib)?;
    let raw = unsafe { get_factory() };
    // SAFETY: GetPluginFactory returns an owned reference to the module's factory.
    let factory = unsafe { ComPtr::from_raw(raw) }.ok_or("GetPluginFactory returned null")?;
    let f = Factory(Box::leak(Box::new(factory)));
    loaded.insert(path.to_path_buf(), f);
    Ok(f)
}

/// Runs the module's entry function (`ModuleEntry` on Linux, `InitDll` on Windows,
/// `bundleEntry` on macOS) and keeps the library loaded.
fn module_entry(lib: libloading::Library) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        type Entry = unsafe extern "system" fn(*mut std::ffi::c_void) -> bool;
        let entry: Option<Entry> = unsafe { lib.get::<Entry>(b"ModuleEntry\0").ok().map(|s| *s) };
        let lib: libloading::os::unix::Library = lib.into();
        let handle = lib.into_raw();
        if let Some(entry) = entry {
            if !unsafe { entry(handle) } {
                return Err("ModuleEntry failed".into());
            }
        }
    }
    #[cfg(windows)]
    {
        type Entry = unsafe extern "system" fn() -> bool;
        if let Ok(entry) = unsafe { lib.get::<Entry>(b"InitDll\0") } {
            if !unsafe { entry() } {
                return Err("InitDll failed".into());
            }
        }
        std::mem::forget(lib);
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        // macOS wants a CFBundleRef here; plugins built with the SDK accept a null one.
        type Entry = unsafe extern "system" fn(*mut std::ffi::c_void) -> bool;
        if let Ok(entry) = unsafe { lib.get::<Entry>(b"bundleEntry\0") } {
            if !unsafe { entry(std::ptr::null_mut()) } {
                return Err("bundleEntry failed".into());
            }
        }
        std::mem::forget(lib);
    }
    Ok(())
}
