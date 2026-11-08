//! The in-tree CLAP and LV2 test plugins run out of process, through the real
//! `nervess-plugin-host`: sound, parameters, latency, the LV2 worker (serviced on the host's
//! own idle) and state all cross the process boundary.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use studio_device::Instrument;
use studio_host::{clap, leak_info, lv2, sandbox, PluginDesc};

/// Builds one of the test plugin crates into its own target dir; returns its library. A
/// cross-compiled run (as under wine) cannot start cargo: `NERVESS_TEST_CLAP_PLUGIN` /
/// `NERVESS_TEST_LV2_PLUGIN` name libraries built already.
fn build(package: &str, lib_name: &str, dir: &str) -> PathBuf {
    let prebuilt = match package {
        "studio-clap-test" => "NERVESS_TEST_CLAP_PLUGIN",
        "studio-lv2-test" => "NERVESS_TEST_LV2_PLUGIN",
        _ => "",
    };
    if let Some(p) = std::env::var_os(prebuilt).filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest.join("../../target"))
        .join(dir);
    let out = Command::new(env!("CARGO"))
        .current_dir(manifest)
        .args(["build", "-p", package, "--message-format=json"])
        .env("CARGO_TARGET_DIR", &target)
        .output()
        .expect("cargo runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|m| m["reason"] == "compiler-artifact" && m["target"]["name"] == lib_name)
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
        .expect("the build names the library")
}

fn clap_plugin(id: &str) -> PluginDesc {
    static LIB: OnceLock<PathBuf> = OnceLock::new();
    let lib =
        LIB.get_or_init(|| build("studio-clap-test", "nervess_test_clap", "clap-test-plugin"));
    clap::describe(lib)
        .unwrap()
        .into_iter()
        .find(|d| d.id == id)
        .unwrap()
}

fn lv2_plugin(uri: &str) -> PluginDesc {
    static BUNDLE: OnceLock<PathBuf> = OnceLock::new();
    let bundle = BUNDLE.get_or_init(|| {
        let lib = build("studio-lv2-test", "nervess_test_lv2", "lv2-test-plugin");
        let dir = lib
            .parent()
            .unwrap()
            .join(format!("sandbox-bundle-{}", std::process::id()))
            .join("nervess-test.lv2");
        std::fs::create_dir_all(&dir).unwrap();
        let name = lib.file_name().unwrap().to_string_lossy().into_owned();
        std::fs::copy(&lib, dir.join(&name)).unwrap();
        let ttl = Path::new(env!("CARGO_MANIFEST_DIR")).join("../studio-lv2-test/bundle");
        let m = std::fs::read_to_string(ttl.join("manifest.ttl")).unwrap();
        std::fs::write(dir.join("manifest.ttl"), m.replace("BINARY", &name)).unwrap();
        std::fs::copy(ttl.join("plugins.ttl"), dir.join("plugins.ttl")).unwrap();
        dir
    });
    lv2::describe(bundle)
        .unwrap()
        .into_iter()
        .find(|d| d.id == uri)
        .unwrap()
}

fn setup() {
    std::env::set_var(sandbox::HOST_ENV, env!("CARGO_BIN_EXE_nervess-plugin-host"));
    std::env::set_var(sandbox::BLOCK_TIMEOUT_ENV, "2000");
}

fn frequency(s: &[f32]) -> f32 {
    let ups = s.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    ups as f32 * 48_000.0 / s.len() as f32
}

fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0.0f32, |m, x| m.max(x.abs()))
}

#[test]
fn clap_sine_and_gain_run_in_another_process() {
    setup();
    let d = clap_plugin("nervess.test.sine");
    let mut synth = sandbox::instrument(leak_info(&d), Some(d.clone()), 48_000.0, 201).unwrap();
    synth.note_on(69, 1.0);
    let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
    synth.render(&mut l, &mut r);
    let f = frequency(&l);
    assert!((f - 440.0).abs() <= 2.0, "{f}");
    assert!((peak(&l) - 0.5).abs() < 0.01, "{}", peak(&l));
    let st = sandbox::status()
        .into_iter()
        .find(|s| s.tag == 201)
        .unwrap();
    assert_ne!(st.pid, std::process::id());
    assert!(!st.crashed);

    let g = clap_plugin("nervess.test.gain");
    let mut fx = sandbox::effect(leak_info(&g), Some(g.clone()), 48_000.0, 202).unwrap();
    fx.set_param("1", 0.5);
    let (mut l, mut r) = (vec![0.5; 512], vec![-0.5; 512]);
    fx.process(&mut l, &mut r);
    assert!(l.iter().all(|s| (*s - 0.25).abs() < 1e-6), "{}", l[0]);
    // A latency change restarts the plugin inside the host; the new latency comes back.
    fx.set_param("2", 100.0);
    let start = Instant::now();
    while fx.latency() != 100 {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "latency {}",
            fx.latency()
        );
        let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
        fx.process(&mut l, &mut r);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn lv2_sine_gets_its_pitch_from_the_worker_in_the_host() {
    setup();
    let d = lv2_plugin("urn:nervess:test:lv2:sine");
    let mut synth: Box<dyn Instrument> =
        sandbox::instrument(leak_info(&d), Some(d.clone()), 48_000.0, 203).unwrap();
    synth.note_on(69, 1.0);
    // The host's idle runs the worker; the note sounds once its response is in.
    let start = Instant::now();
    loop {
        let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
        synth.render(&mut l, &mut r);
        if peak(&l) > 0.4 {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "no sound from the worker"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
    synth.render(&mut l, &mut r);
    let f = frequency(&l);
    assert!((f - 440.0).abs() <= 2.0, "{f}");

    // The mod wheel's transposition is state, and comes back through the host.
    synth.mod_wheel(1.0);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    synth.render(&mut l, &mut r);
    let data = synth.take_data();
    assert_eq!(data.len(), 1, "{data:?}");
    assert_eq!(data[0].0, studio_host::state::STATE_KEY);
}
