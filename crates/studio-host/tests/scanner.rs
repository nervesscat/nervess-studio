//! The real scanner binary in a subprocess: files that are not plugins are refused cleanly
//! (not blocked), and a missing file is too.

use std::path::Path;
use std::time::Duration;
use studio_host::scanner::describe_with;
use studio_host::Format;

#[test]
fn the_scanner_binary_refuses_files_that_are_not_plugins() {
    let exe = Path::new(env!("CARGO_BIN_EXE_nervess-plugin-scan"));
    let dir = std::env::temp_dir().join(format!("studio-host-scanbin-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("Junk.vst3")).unwrap();
    let junk = dir.join("junk.clap");
    std::fs::write(&junk, b"not a shared library").unwrap();
    let t = Duration::from_secs(30);

    for (format, path) in [
        (Format::Clap, junk.as_path()),
        (Format::Vst3, dir.join("Junk.vst3").as_path()),
        (Format::Clap, dir.join("missing.clap").as_path()),
    ] {
        let e = describe_with(exe, format, path, t).unwrap_err();
        assert!(!e.crashed, "{}: {e:?}", path.display());
        assert!(!e.message.is_empty());
    }
    let _ = std::fs::remove_dir_all(&dir);
}
