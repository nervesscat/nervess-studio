//! The sample sets that ship with the app (`studio_soundbank::bundle`): where the library finds
//! them. The desktop app passes its resource folder (`Options::banks`); the packages put the
//! same folder where the headless server looks (`studio_soundbank::bundle::dir`); the single
//! binary built with `--features embed-banks` carries the folder inside and unpacks it once
//! into `<data>/soundbanks/bundled`.

use crate::Options;
#[cfg(feature = "embed-banks")]
use std::path::{Path, PathBuf};

/// Tells the soundbank library where the bundled sets are. Called with the other process-wide
/// settings, before the first render.
pub fn install(opts: &Options) {
    if let Some(dir) = opts.banks.clone().filter(|d| d.is_dir()) {
        studio_soundbank::bundle::set_dir(dir);
    } else if studio_soundbank::bundle::dir().is_none() {
        if let Some(dir) = embedded::unpack(&opts.data) {
            studio_soundbank::bundle::set_dir(dir);
        }
    }
}

/// Where the single binary unpacks its sets.
#[cfg(feature = "embed-banks")]
fn unpack_dir(data: &Path) -> PathBuf {
    data.join("soundbanks").join("bundled")
}

#[cfg(feature = "embed-banks")]
mod embedded {
    use super::*;
    use std::fs;
    use std::hash::{Hash, Hasher};

    static BANKS: include_dir::Dir<'static> =
        include_dir::include_dir!("$CARGO_MANIFEST_DIR/../../build/soundbanks");

    /// Identifies what is embedded: unpacking is skipped when the folder on disk has the same.
    fn stamp() -> String {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        feed(&BANKS, &mut h);
        format!("{:016x}", h.finish())
    }

    fn feed(d: &include_dir::Dir<'_>, h: &mut impl Hasher) {
        for f in d.files() {
            f.path().hash(h);
            f.contents().len().hash(h);
            // The markers carry each set's pinned hash.
            if f.path()
                .file_name()
                .is_some_and(|n| n == studio_soundbank::bundle::MARKER)
            {
                f.contents().hash(h);
            }
        }
        for sub in d.dirs() {
            feed(sub, h);
        }
    }

    /// Unpacks the embedded sets (once per build of the binary); the folder they are in.
    pub fn unpack(data: &Path) -> Option<PathBuf> {
        let dest = unpack_dir(data);
        let stamp = stamp();
        if fs::read_to_string(dest.join(".stamp")).is_ok_and(|s| s == stamp) {
            return Some(dest);
        }
        let tmp = dest.with_extension(format!("tmp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let done = fs::create_dir_all(&tmp)
            .and_then(|_| BANKS.extract(&tmp))
            .and_then(|_| fs::write(tmp.join(".stamp"), &stamp))
            .and_then(|_| {
                let _ = fs::remove_dir_all(&dest);
                fs::rename(&tmp, &dest)
            });
        match done {
            Ok(()) => Some(dest),
            Err(e) => {
                tracing::warn!(
                    "could not unpack the bundled sample sets into {}: {e}",
                    dest.display()
                );
                let _ = fs::remove_dir_all(&tmp);
                None
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_embedded_sets_unpack_once_and_are_listed_as_installed() {
            let data = std::env::temp_dir().join(format!("banks-embed-{}", std::process::id()));
            let _ = fs::remove_dir_all(&data);
            let dir = unpack(&data).expect("unpacks");
            assert_eq!(dir, unpack_dir(&data));
            assert!(dir.join("ATTRIBUTIONS.txt").is_file());
            // A second start finds the folder as it was and does not touch it.
            let before = fs::metadata(dir.join(".stamp"))
                .unwrap()
                .modified()
                .unwrap();
            assert_eq!(unpack(&data), Some(dir.clone()));
            assert_eq!(
                fs::metadata(dir.join(".stamp"))
                    .unwrap()
                    .modified()
                    .unwrap(),
                before
            );
            let lib = studio_soundbank::Library::open(&data).with_bundled(&dir);
            let here = lib
                .list()
                .into_iter()
                .filter(|v| v.entry.origin == studio_soundbank::Origin::Bundled)
                .count();
            // Every set the build bundled (all of them, with a network) is installed.
            let in_dir = fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .filter(|e| e.path().join(studio_soundbank::bundle::MARKER).is_file())
                .count();
            assert_eq!(here, in_dir);
            let _ = fs::remove_dir_all(&data);
        }
    }
}

#[cfg(not(feature = "embed-banks"))]
mod embedded {
    use std::path::{Path, PathBuf};

    pub fn unpack(_data: &Path) -> Option<PathBuf> {
        None
    }
}
