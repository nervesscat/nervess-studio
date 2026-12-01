//! The installed plugin, as a host finds it: the files of a package (the .deb, or the Arch
//! package) extracted into a folder, loaded from there as CLAP and as VST3, asked for one of the
//! starter sets the package ships, and played. Not run by default: it needs a package.
//!
//!   dpkg-deb -x nervess-studio_*.deb <root>
//!   NERVESS_INSTALLED_ROOT=<root> cargo test -p studio-soundbank-plugin --test installed \
//!       -- --ignored --nocapture

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use studio_device::{DeviceRole, Instrument};
use studio_host::{clap, leak_info, vst3, PluginDesc};
use studio_soundbank::Library;

/// A starter set the packages ship (`bundle::STARTER_IDS`), played by the test.
const SET: &str = "freepats-upright-piano-kw-small-sfz";

/// The plugins read the studio's data dir from `NERVESS_DATA_DIR`, a process-wide setting.
static SERIAL: Mutex<()> = Mutex::new(());

fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0.0f32, |m, x| m.max(x.abs()))
}

/// Holds a note for a second and a half at 48 kHz in 512-frame blocks, notes off after a second:
/// the interleaved left and right samples.
fn play(synth: &mut Box<dyn Instrument>) -> Vec<f32> {
    let mut out = Vec::new();
    for b in 0..140 {
        if b == 0 {
            synth.note_on(60, 0.8);
            synth.note_on(67, 0.6);
        }
        if b == 94 {
            synth.note_off(60);
            synth.note_off(67);
        }
        let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
        synth.render(&mut l, &mut r);
        out.extend(l);
        out.extend(r);
    }
    out
}

/// The Bank parameter's value that selects `id`: the library's list is sorted by id and
/// Bank is 1-based (0 is the saved bank), as the plugin builds it from the same folders.
fn bank_value(sets: &Path, data: &Path, id: &str) -> f32 {
    let mut ids: Vec<String> = Library::open(data)
        .with_bundled(sets)
        .list()
        .into_iter()
        .map(|v| v.entry.id)
        .collect();
    ids.sort();
    let at = ids
        .iter()
        .position(|x| x == id)
        .unwrap_or_else(|| panic!("{id} is not in the library: {ids:?}"));
    (at + 1) as f32
}

fn check(d: &PluginDesc, kind: &str) {
    assert_eq!(d.name, "Nervess Soundbank");
    assert_eq!(d.role, DeviceRole::Instrument);
    assert_eq!(d.kind(), kind);
    assert_eq!(d.params[0].name, "Bank");
}

/// Loads the installed plugin, selects the starter set and waits (the bank is built on the
/// plugin's worker thread, so the first renders can be silent) until a note sounds.
fn play_set(d: &PluginDesc, mut make: impl FnMut() -> Box<dyn Instrument>, bank: f32) -> Vec<f32> {
    let mut inst = make();
    inst.set_param(&d.params[0].id, bank);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let out = play(&mut inst);
        if peak(&out) > 0.02 {
            return out;
        }
        assert!(
            Instant::now() < deadline,
            "still silent after a minute: the set did not load"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
#[ignore = "needs a package extracted with dpkg-deb -x: NERVESS_INSTALLED_ROOT=<its root>"]
fn the_installed_plugin_plays_a_starter_set_as_clap_and_as_vst3() {
    let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // The sets must come from the installed folder the plugin finds from its own file: an
    // environment override of the library's fallback would hide a regression in that lookup.
    std::env::remove_var("NERVESS_SOUNDBANKS_DIR");
    let root = PathBuf::from(
        std::env::var_os("NERVESS_INSTALLED_ROOT")
            .expect("NERVESS_INSTALLED_ROOT: the root of the extracted package"),
    );
    let sets = root.join("usr/lib/nervess-studio/soundbanks");
    assert!(
        sets.join(SET).join("bundled.json").is_file(),
        "no starter set {SET} in {sets:?}"
    );
    // An empty data dir: every bank the plugin can play comes from the installed sets.
    let data = std::env::temp_dir().join(format!("sb-installed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    std::env::set_var("NERVESS_DATA_DIR", &data);
    let bank = bank_value(&sets, &data, SET);

    let clap_file = root.join("usr/lib/clap/Nervess Soundbank.clap");
    let clap_d = clap::describe(&clap_file)
        .expect("the installed CLAP file loads")
        .into_iter()
        .next()
        .expect("one plugin in it");
    check(&clap_d, "clap:nervess.soundbank");
    let out = play_set(
        &clap_d,
        || clap::instrument(&clap_d, leak_info(&clap_d), 48_000.0, 0).unwrap(),
        bank,
    );
    let p = peak(&out);
    eprintln!("CLAP {SET}: peak {p:.3}");
    assert!(p > 0.02 && p < 1.0, "CLAP: peak {p}");

    let vst3_dir = root.join("usr/lib/vst3/Nervess Soundbank.vst3");
    let vst3_d = vst3::describe(&vst3_dir)
        .expect("the installed VST3 bundle loads")
        .into_iter()
        .next()
        .expect("one plugin in it");
    check(&vst3_d, &format!("vst3:{}", vst3_d.id));
    let out = play_set(
        &vst3_d,
        || vst3::instrument(&vst3_d, leak_info(&vst3_d), 48_000.0, 0).unwrap(),
        bank,
    );
    let p = peak(&out);
    eprintln!("VST3 {SET}: peak {p:.3}");
    assert!(p > 0.02 && p < 1.0, "VST3: peak {p}");
    assert!(out.iter().all(|x| x.is_finite()));
}
