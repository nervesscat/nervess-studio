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
        .find(|d| d.is_dir())
}

/// The starter sets' folder for the plugin that is running (the file this code is in).
pub fn bundled_dir() -> Option<PathBuf> {
    bundled_dir_for(&real_path(module_path()?))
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
    // SAFETY: `dladdr` reads a static address of this library and fills a `Dl_info` we own; the
    // name it returns lives as long as the library is loaded, and is copied out at once.
    unsafe {
        let mut info: libc::Dl_info = std::mem::zeroed();
        let here = module_path as *const libc::c_void;
        if libc::dladdr(here, &mut info) == 0 || info.dli_fname.is_null() {
            return None;
        }
        let name = std::ffi::CStr::from_ptr(info.dli_fname);
        Some(PathBuf::from(name.to_string_lossy().into_owned()))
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

    fn tree(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sb-locate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("usr/lib/nervess-studio/soundbanks")).unwrap();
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
    fn a_relative_module_path_finds_nothing_even_with_sets_in_the_current_folder() {
        let usr = tree("relative");
        let cwd_sets = usr.join("lib/nervess-studio/soundbanks");
        assert!(cwd_sets.is_dir());
        assert_eq!(bundled_dir_for(Path::new("Nervess Soundbank.clap")), None);
        assert_eq!(
            bundled_dir_for(Path::new("lib/clap/Nervess Soundbank.clap")),
            None
        );
    }

    #[test]
    fn no_sets_nearby_means_none() {
        let d = std::env::temp_dir().join(format!("sb-locate-none-{}", std::process::id()));
        assert_eq!(bundled_dir_for(&d.join("a/b/c/Plugin.clap")), None);
    }

    #[test]
    fn a_relative_name_is_not_resolved_against_the_current_folder() {
        let rel = Path::new("lib/clap/Nervess Soundbank.clap");
        assert_eq!(real_path(rel.to_path_buf()), rel);
        assert_eq!(bundled_dir_for(&real_path(rel.to_path_buf())), None);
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
}
