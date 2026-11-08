//! The LV2 host against a real bundle: the in-tree test plugins (`studio-lv2-test`), built here
//! into their own target dir and assembled into a `.lv2` folder with their Turtle files.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use studio_device::{DeviceRole, Effect, Instrument, Unit};
use studio_host::{leak_info, live, lv2, PluginDesc};

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// Builds the plugin library once and lays out the bundle. `NERVESS_TEST_LV2_PLUGIN` names a
/// library built already (a cross-compiled run, as under wine, cannot start cargo itself).
fn bundle() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| manifest.join("../../target"))
            .join("lv2-test-plugin");
        let lib = match std::env::var_os("NERVESS_TEST_LV2_PLUGIN") {
            Some(prebuilt) => PathBuf::from(prebuilt),
            None => build_library(manifest, &target),
        };
        let dir = target
            .join(format!("bundle-{}", std::process::id()))
            .join("nervess-test.lv2");
        std::fs::create_dir_all(&dir).unwrap();
        let name = lib.file_name().unwrap().to_string_lossy().into_owned();
        std::fs::copy(&lib, dir.join(&name)).unwrap();
        let ttl = manifest.join("../studio-lv2-test/bundle");
        let m = std::fs::read_to_string(ttl.join("manifest.ttl")).unwrap();
        std::fs::write(dir.join("manifest.ttl"), m.replace("BINARY", &name)).unwrap();
        std::fs::copy(ttl.join("plugins.ttl"), dir.join("plugins.ttl")).unwrap();
        dir
    })
}

/// Builds `studio-lv2-test` into `target` and returns its library.
fn build_library(manifest: &Path, target: &Path) -> PathBuf {
    let out = Command::new(env!("CARGO"))
        .current_dir(manifest)
        .args(["build", "-p", "studio-lv2-test", "--message-format=json"])
        .env("CARGO_TARGET_DIR", target)
        .output()
        .expect("cargo runs");
    assert!(
        out.status.success(),
        "building the test plugin failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|m| m["reason"] == "compiler-artifact" && m["target"]["name"] == "nervess_test_lv2")
        .flat_map(|m| {
            m["filenames"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|f| f.as_str().map(PathBuf::from))
        })
        .find(|f| {
            matches!(
                f.extension().and_then(|e| e.to_str()),
                Some("so" | "dylib" | "dll")
            )
        })
        .expect("the build names the plugin library")
}

fn find(uri: &str) -> PluginDesc {
    lv2::describe(bundle())
        .unwrap()
        .into_iter()
        .find(|d| d.id == uri)
        .unwrap()
}

fn sine() -> Box<dyn Instrument> {
    let d = find("urn:nervess:test:lv2:sine");
    lv2::instrument(&d, leak_info(&d), 48_000.0, 0).unwrap()
}

fn gain() -> Box<dyn Effect> {
    let d = find("urn:nervess:test:lv2:gain");
    lv2::effect(&d, leak_info(&d), 48_000.0, 0).unwrap()
}

fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0.0f32, |m, x| m.max(x.abs()))
}

fn frequency(s: &[f32]) -> f32 {
    let ups = s.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    ups as f32 * 48_000.0 / s.len() as f32
}

/// Renders a block, then lets the control side run worker jobs.
fn block(synth: &mut dyn Instrument, frames: usize) -> Vec<f32> {
    let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
    synth.render(&mut l, &mut r);
    live::idle();
    l
}

#[test]
fn describes_the_bundle() {
    let plugins = lv2::describe(bundle()).unwrap();
    assert_eq!(plugins.len(), 2);
    let gain = find("urn:nervess:test:lv2:gain");
    assert_eq!(gain.kind(), "lv2:urn:nervess:test:lv2:gain");
    assert_eq!(gain.name, "Test LV2 Gain");
    assert_eq!(gain.vendor, "nervess");
    assert_eq!(gain.version, "0.1.0");
    assert_eq!(gain.role, DeviceRole::Effect);
    assert_eq!(gain.category, "Utility");
    let ids: Vec<&str> = gain.params.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        ["gain", "polarity", "duck"],
        "sidechain inputs are not params"
    );
    assert_eq!(gain.params[1].unit, Unit::Choice);
    assert_eq!(gain.params[1].choices, ["Normal", "Inverted"]);
    assert_eq!(gain.presets.len(), 1);
    assert_eq!(gain.presets[0].name, "Loud, inverted");
    assert_eq!(
        gain.presets[0].params,
        [("gain".to_string(), 1.5), ("polarity".to_string(), 1.0)],
        "the scale point 10 is choice 1"
    );
    let sine = find("urn:nervess:test:lv2:sine");
    assert_eq!(sine.role, DeviceRole::Instrument);
    assert_eq!(sine.category, "Synth");
}

#[test]
fn gain_scales_flips_and_reports_latency() {
    let _s = serial();
    let mut fx = gain();
    let (mut l, mut r) = (vec![0.5; 2000], vec![-0.25; 2000]);
    fx.set_param("gain", 2.0);
    fx.process(&mut l, &mut r);
    assert!(l.iter().all(|s| (*s - 1.0).abs() < 1e-6), "{}", l[0]);
    assert!(r.iter().all(|s| (*s + 0.5).abs() < 1e-6));
    assert_eq!(fx.latency(), 32, "read from the latency port");
    // Choice 1 is the scale point 10, "Inverted".
    fx.set_param("polarity", 1.0);
    let (mut l, mut r) = (vec![0.5; 64], vec![0.5; 64]);
    fx.process(&mut l, &mut r);
    assert!((l[0] + 1.0).abs() < 1e-6, "{}", l[0]);
}

#[test]
fn the_sidechain_key_reaches_its_inputs() {
    let _s = serial();
    let mut fx = gain();
    assert!(fx.accepts_sidechain());
    fx.set_param("duck", 1.0);
    let (mut l, mut r) = (vec![1.0; 1500], vec![1.0; 1500]);
    let key = vec![0.75; 1500];
    fx.process_sidechain(&mut l, &mut r, &key, &key);
    assert!(
        l.iter().chain(&r).all(|s| (*s - 0.25).abs() < 1e-6),
        "{}",
        l[1400]
    );
    // Without a key the sidechain is silent again, not the last block's.
    let (mut l, mut r) = (vec![1.0; 64], vec![1.0; 64]);
    fx.process(&mut l, &mut r);
    assert!((l[0] - 1.0).abs() < 1e-6, "{}", l[0]);
}

#[test]
fn the_transport_reaches_a_time_port() {
    let _s = serial();
    let mut fx = gain();
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
    fx.process(&mut l, &mut r);
    assert_eq!(fx.latency(), 32, "stopped");
    fx.set_tempo(93.0);
    fx.set_position(8.0);
    fx.process(&mut l, &mut r);
    assert_eq!(fx.latency(), 93, "playing at the tempo the engine gave");
    // A block without a position: the transport stopped.
    fx.process(&mut l, &mut r);
    assert_eq!(fx.latency(), 32);
}

#[test]
fn notes_sound_once_the_worker_has_run() {
    let _s = serial();
    let mut synth = sine();
    synth.note_on(69, 1.0);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    synth.render(&mut l, &mut r);
    assert_eq!(peak(&l), 0.0, "the pitch is still on the worker");
    live::idle();
    // The response reaches the plugin after its next run; the run after that sounds.
    block(&mut *synth, 256);
    let l = block(&mut *synth, 48_000);
    let f = frequency(&l);
    assert!((f - 440.0).abs() <= 2.0, "{f}");
    assert!((peak(&l) - 0.5).abs() < 0.01, "level 0.5: {}", peak(&l));
    synth.note_off(69);
    let l = block(&mut *synth, 256);
    assert_eq!(peak(&l), 0.0);
}

#[test]
fn state_carries_the_transposition_to_a_new_instance() {
    let _s = serial();
    let mut a = sine();
    a.mod_wheel(1.0);
    block(&mut *a, 64);
    let data = a.take_data();
    assert_eq!(data.len(), 1, "the transposition is new state");
    assert!(
        a.take_data().is_empty(),
        "unchanged state is not reported again"
    );

    let mut b = sine();
    b.set_data(&data[0].0, &data[0].1);
    b.note_on(69, 1.0);
    for _ in 0..3 {
        block(&mut *b, 256);
    }
    let l = block(&mut *b, 48_000);
    let f = frequency(&l);
    assert!((f - 880.0).abs() <= 3.0, "an octave up: {f}");
}

#[test]
fn user_presets_save_and_come_back_as_device_presets() {
    let _s = serial();
    let dir = std::env::temp_dir().join(format!("nervess-lv2-user-{}", std::process::id()));
    std::env::set_var(lv2::user_presets::USER_DIR_ENV, &dir);
    let d = find("urn:nervess:test:lv2:gain");
    let path = lv2::user_presets::save_preset(
        &d,
        "My \"quiet\" one",
        &[
            ("gain".into(), 0.25),
            ("polarity".into(), 1.0),
            ("nope".into(), 3.0),
        ],
    )
    .unwrap();
    assert!(
        path.ends_with("Test_LV2_Gain_My__quiet__one.preset.lv2"),
        "{}",
        path.display()
    );
    let user = lv2::user_presets::presets_for(&d);
    assert_eq!(user.len(), 1);
    assert_eq!(user[0].name, "My \"quiet\" one");
    assert_eq!(
        user[0].params,
        [("gain".to_string(), 0.25), ("polarity".to_string(), 1.0)],
        "saved as the scale point, read back as the choice"
    );

    // The registry merges them with the bundle's own.
    studio_host::set_plugins(vec![d.clone()]);
    let names: Vec<&str> = studio_host::presets(&d.kind())
        .iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(names, ["Loud, inverted", "My \"quiet\" one"]);
    lv2::user_presets::save_preset(&d, "Another", &[("gain".into(), 2.0)]).unwrap();
    studio_host::refresh_presets();
    assert_eq!(studio_host::presets(&d.kind()).len(), 3);
    studio_host::set_plugins(vec![]);
    std::env::remove_var(lv2::user_presets::USER_DIR_ENV);
    let _ = std::fs::remove_dir_all(&dir);
}
