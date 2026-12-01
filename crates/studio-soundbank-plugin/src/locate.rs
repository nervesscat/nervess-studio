//! Where an installed plugin finds the starter sets the studio ships.
//!
//! The studio's own rule (`studio_soundbank::bundle::dir`) looks next to the executable, which
//! for a plugin is the host: useless. A plugin looks from its own file instead. The Linux
//! packages put the plugin in `/usr/lib/vst3/<Name>.vst3/Contents/<arch>/<Name>.so` or
//! `/usr/lib/clap/<Name>.clap`, and the starter sets in `/usr/lib/nervess-studio/soundbanks`:
//! the first `nervess-studio/soundbanks` folder found among the plugin file's ancestors (a few
//! levels up) is the one.

use std::path::{Path, PathBuf};

/// How many folders above the plugin file to look: the VST3 bundle's `Contents/<arch>` and
/// `<Name>.vst3` and the `vst3` folder, then the `lib` folder.
const LEVELS: usize = 5;

/// The starter sets' folder for a plugin file at `module`, when one is there.
pub fn bundled_dir_for(module: &Path) -> Option<PathBuf> {
    // A relative name would make the walk end at the current folder: the sets there are not the
    // plugin's. A host loads plugins by their full path.
    if !module.is_absolute() {
        return None;
    }
    module
        .ancestors()
        .skip(1)
        .take(LEVELS)
        .map(|a| a.join("nervess-studio").join("soundbanks"))
        .find(|d| holds_a_set(d))
}

/// A folder of starter sets: one that holds a set the library would list (a catalog set whose
/// folder has a marker the library reads, and its main file: `bundle::entry_in`). A package built
/// without its sets still has the folder, with only the attributions, and a set with a damaged
/// marker is not there either: such a folder is not the sets' folder, so the studio's own rule (the
/// variable, the folder beside the executable) still applies to it.
fn holds_a_set(dir: &Path) -> bool {
    studio_soundbank::catalog::entries()
        .iter()
        .any(|e| studio_soundbank::bundle::entry_in(dir, e).is_some())
}

/// The starter sets' folder for the plugin that is running (the file this code is in).
pub fn bundled_dir() -> Option<PathBuf> {
    bundled_dir_for(&real_path(module_path()?)).and_then(as_text)
}

/// The sampler reads sample paths as text, so a folder whose path is not UTF-8 cannot hold sets
/// the plugin can play. It is not used: the library's own rule (the sets variable, the folder
/// beside the executable) applies, which the user can point at a folder with a text name.
fn as_text(dir: PathBuf) -> Option<PathBuf> {
    dir.to_str().is_some().then_some(dir)
}

/// The file itself, not a link to it: a host may load the plugin through a symlink (say one in
/// `~/.clap`), and the folders above the link are then not the package's. A relative name is kept
/// as it is (resolving it would start the walk in the current folder, which `bundled_dir_for`
/// refuses), and so is a path that cannot be resolved.
fn real_path(module: PathBuf) -> PathBuf {
    if !module.is_absolute() {
        return module;
    }
    std::fs::canonicalize(&module).unwrap_or(module)
}

/// The file this code was loaded from, as the dynamic loader names it.
#[cfg(unix)]
fn module_path() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: `dladdr` reads a static address of this library and fills a `Dl_info` we own; the
    // name it returns lives as long as the library is loaded, and is copied out at once.
    unsafe {
        let mut info: libc::Dl_info = std::mem::zeroed();
        let here = module_path as *const libc::c_void;
        if libc::dladdr(here, &mut info) == 0 || info.dli_fname.is_null() {
            return None;
        }
        let name = std::ffi::CStr::from_ptr(info.dli_fname);
        // The bytes as the loader has them: a folder name need not be UTF-8.
        Some(PathBuf::from(std::ffi::OsStr::from_bytes(name.to_bytes())))
    }
}

/// Not worked out for Windows yet (the plugin's own file is found with `GetModuleFileNameW`);
/// there the library falls back to the studio's rule, and `NERVESS_SOUNDBANKS_DIR` still works.
#[cfg(not(unix))]
fn module_path() -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The tests that change the current folder run one at a time.
    static CWD: Mutex<()> = Mutex::new(());

    /// A catalog set the test trees hold, and its marker (its main file is the set's folder).
    const SET: &str = "freepats-upright-piano-kw-small-sfz";
    const MARKER_JSON: &str = r#"{"id":"freepats-upright-piano-kw-small-sfz","file":"","archive_sha256":"","sha256":"","size_bytes":0}"#;

    /// A tree with `usr/lib/nervess-studio/soundbanks` holding one starter set (its marker).
    fn tree(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sb-locate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let set = d.join("usr/lib/nervess-studio/soundbanks").join(SET);
        std::fs::create_dir_all(&set).unwrap();
        std::fs::write(set.join(studio_soundbank::bundle::MARKER), MARKER_JSON).unwrap();
        d.join("usr")
    }

    #[test]
    fn a_vst3_bundle_finds_the_sets_three_levels_up_from_its_module() {
        let usr = tree("vst3");
        let module =
            usr.join("lib/vst3/Nervess Soundbank.vst3/Contents/x86_64-linux/Nervess Soundbank.so");
        assert_eq!(
            bundled_dir_for(&module),
            Some(usr.join("lib/nervess-studio/soundbanks"))
        );
    }

    #[test]
    fn a_clap_file_finds_the_sets_from_the_clap_folder() {
        let usr = tree("clap");
        let module = usr.join("lib/clap/Nervess Soundbank.clap");
        assert_eq!(
            bundled_dir_for(&module),
            Some(usr.join("lib/nervess-studio/soundbanks"))
        );
    }

    #[test]
    fn a_folder_with_only_the_attributions_is_not_the_sets_folder() {
        let usr = tree("attributions");
        let attributions = usr.join("lib/nervess-studio/soundbanks");
        std::fs::remove_dir_all(attributions.join(SET)).unwrap();
        std::fs::write(attributions.join("ATTRIBUTIONS.txt"), b"credits").unwrap();
        let module = usr.join("lib/clap/Nervess Soundbank.clap");
        assert_eq!(bundled_dir_for(&module), None);
    }

    #[test]
    fn a_relative_module_path_finds_nothing_even_with_sets_in_the_current_folder() {
        let _lock = CWD.lock().unwrap_or_else(|e| e.into_inner());
        let usr = tree("relative");
        let before = std::env::current_dir().unwrap();
        // The current folder holds `nervess-studio/soundbanks`, with a set, and the plugin file.
        std::env::set_current_dir(&usr.join("lib")).unwrap();
        let found = (
            bundled_dir_for(Path::new("Nervess Soundbank.clap")),
            bundled_dir_for(Path::new("clap/Nervess Soundbank.clap")),
        );
        std::env::set_current_dir(before).unwrap();
        assert_eq!(found, (None, None));
    }

    #[test]
    fn a_relative_name_is_not_resolved_against_the_current_folder() {
        let _lock = CWD.lock().unwrap_or_else(|e| e.into_inner());
        let usr = tree("relname");
        let file = usr.join("lib/clap/Nervess Soundbank.clap");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"").unwrap();
        let rel = Path::new("lib/clap/Nervess Soundbank.clap");
        let before = std::env::current_dir().unwrap();
        std::env::set_current_dir(&usr).unwrap();
        let kept = real_path(rel.to_path_buf());
        let found = bundled_dir_for(&real_path(rel.to_path_buf()));
        std::env::set_current_dir(before).unwrap();
        assert_eq!(kept, rel);
        assert_eq!(found, None);
    }

    #[cfg(unix)]
    #[test]
    fn a_plugin_loaded_through_a_link_finds_the_sets_of_the_real_file() {
        // The temp folder may itself be a link (macOS): compare with the real path.
        let usr = std::fs::canonicalize(tree("link")).unwrap();
        let real = usr.join("lib/clap/Nervess Soundbank.clap");
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        std::fs::write(&real, b"").unwrap();
        let home = usr.join("home/.clap");
        std::fs::create_dir_all(&home).unwrap();
        let link = home.join("Nervess Soundbank.clap");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(bundled_dir_for(&link), None);
        assert_eq!(
            bundled_dir_for(&real_path(link)),
            Some(usr.join("lib/nervess-studio/soundbanks"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_whose_path_is_not_text_is_not_used() {
        use std::os::unix::ffi::OsStringExt;
        let raw = PathBuf::from(std::ffi::OsString::from_vec(
            b"/opt/\xff/nervess-studio/soundbanks".to_vec(),
        ));
        assert_eq!(as_text(raw), None);
        assert_eq!(
            as_text(PathBuf::from("/usr/lib/nervess-studio/soundbanks")),
            Some(PathBuf::from("/usr/lib/nervess-studio/soundbanks"))
        );
    }

    #[test]
    fn no_sets_nearby_means_none() {
        let d = std::env::temp_dir().join(format!("sb-locate-none-{}", std::process::id()));
        assert_eq!(bundled_dir_for(&d.join("a/b/c/Plugin.clap")), None);
    }
}
