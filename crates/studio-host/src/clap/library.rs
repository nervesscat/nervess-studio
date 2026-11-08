//! Loading `.clap` files: the entry point is initialised once per file and the library stays
//! loaded for the rest of the process, so threads and statics a plugin leaves behind never
//! outlive their code.

use clap_sys::entry::clap_plugin_entry;
use clap_sys::factory::plugin_factory::{clap_plugin_factory, CLAP_PLUGIN_FACTORY_ID};
use clap_sys::version::clap_version_is_compatible;
use std::collections::HashMap;
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// An initialised entry point. `'static`: libraries are never unloaded.
pub(crate) type Entry = &'static clap_plugin_entry;

static LOADED: OnceLock<Mutex<HashMap<PathBuf, Entry>>> = OnceLock::new();

/// The shared library inside a `.clap`: the file itself, or `Contents/MacOS/<name>` of a macOS
/// bundle.
fn binary(path: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    if path.is_dir() {
        if let Some(stem) = path.file_stem() {
            return path.join("Contents").join("MacOS").join(stem);
        }
    }
    path.to_path_buf()
}

/// Opens a plugin's shared library. On Windows its own folder is searched for the DLLs it
/// depends on (plugins ship them next to the binary), as `LOAD_WITH_ALTERED_SEARCH_PATH` does.
///
/// # Safety
/// Loading a library runs its initialisers.
pub(crate) unsafe fn open_library(path: &Path) -> Result<libloading::Library, String> {
    #[cfg(windows)]
    let lib = libloading::os::windows::Library::load_with_flags(
        path,
        libloading::os::windows::LOAD_WITH_ALTERED_SEARCH_PATH,
    )
    .map(libloading::Library::from);
    #[cfg(not(windows))]
    let lib = libloading::Library::new(path);
    lib.map_err(|e| e.to_string())
}

/// Loads a `.clap` file and initialises its entry, or returns the entry loaded before.
pub(crate) fn load(path: &Path) -> Result<Entry, String> {
    let loaded = LOADED.get_or_init(Default::default);
    let mut loaded = loaded.lock().unwrap();
    if let Some(e) = loaded.get(path) {
        return Ok(*e);
    }
    // SAFETY: loading a plugin runs its initialisers; that is what hosting a plugin means.
    let lib = unsafe { open_library(&binary(path)) }?;
    let entry: *const clap_plugin_entry = unsafe {
        *lib.get::<*const clap_plugin_entry>(b"clap_entry\0")
            .map_err(|e| format!("not a CLAP plugin: {e}"))?
    };
    // SAFETY: the symbol is the plugin's static entry struct, valid while the library is loaded.
    let Some(entry) = (unsafe { entry.as_ref() }) else {
        return Err("clap_entry is null".into());
    };
    if !clap_version_is_compatible(entry.clap_version) {
        let v = entry.clap_version;
        return Err(format!(
            "unsupported CLAP version {}.{}.{}",
            v.major, v.minor, v.revision
        ));
    }
    let c_path = CString::new(path.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    let init = entry.init.ok_or("clap_entry has no init")?;
    if !unsafe { init(c_path.as_ptr()) } {
        return Err("the plugin's entry init failed".into());
    }
    std::mem::forget(lib);
    loaded.insert(path.to_path_buf(), entry);
    Ok(entry)
}

/// The plugin factory of an initialised entry.
pub(crate) fn factory(entry: Entry) -> Result<&'static clap_plugin_factory, String> {
    let get = entry.get_factory.ok_or("clap_entry has no get_factory")?;
    let f = unsafe { get(CLAP_PLUGIN_FACTORY_ID.as_ptr()) } as *const clap_plugin_factory;
    // SAFETY: the factory is static data of the loaded library.
    unsafe { f.as_ref() }.ok_or_else(|| "no plugin factory".into())
}
