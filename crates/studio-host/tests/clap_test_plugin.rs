//! The CLAP host against a real shared library: the in-tree test plugin (`studio-clap-test`),
//! built here into its own target dir (the outer `cargo test` holds the lock on the shared one)
//! and loaded the way an installed `.clap` file is.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use studio_device::{DeviceRole, Effect, Instrument};
use studio_host::{clap, leak_info, live, PluginDesc};

/// Tests here share the control side's run loop (`live::idle`): one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// Builds the test plugin once and returns its library; `NERVESS_TEST_CLAP_PLUGIN` names one
/// built already (a cross-compiled run, as under wine, cannot start cargo itself).
pub fn plugin_path() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        if let Some(prebuilt) = std::env::var_os("NERVESS_TEST_CLAP_PLUGIN") {
            return PathBuf::from(prebuilt);
        }
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| manifest.join("../../target"))
            .join("clap-test-plugin");
        let out = Command::new(env!("CARGO"))
            .current_dir(manifest)
            .args(["build", "-p", "studio-clap-test", "--message-format=json"])
            .env("CARGO_TARGET_DIR", &target)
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
            .filter(|m| {
                m["reason"] == "compiler-artifact" && m["target"]["name"] == "nervess_test_clap"
            })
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
    })
}

fn described() -> Vec<PluginDesc> {
    clap::describe(plugin_path()).expect("the test plugin loads")
}

fn find(id: &str) -> PluginDesc {
    described().into_iter().find(|d| d.id == id).unwrap()
}

fn sine() -> Box<dyn Instrument> {
    let d = find("nervess.test.sine");
    clap::instrument(&d, leak_info(&d), 48_000.0, 0).unwrap()
}

fn gain() -> Box<dyn Effect> {
    let d = find("nervess.test.gain");
    clap::effect(&d, leak_info(&d), 48_000.0, 0).unwrap()
}

fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0.0f32, |m, x| m.max(x.abs()))
}

/// Upward zero crossings per second.
fn frequency(s: &[f32], sample_rate: f32) -> f32 {
    let ups = s.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    ups as f32 * sample_rate / s.len() as f32
}

#[test]
fn describes_both_plugins_with_browser_details() {
    let plugins = described();
    assert_eq!(plugins.len(), 2);
    let gain = plugins
        .iter()
        .find(|d| d.id == "nervess.test.gain")
        .unwrap();
    assert_eq!(gain.name, "Test Gain");
    assert_eq!(gain.vendor, "nervess");
    assert_eq!(gain.version, "1.0.0");
    assert_eq!(gain.role, DeviceRole::Effect);
    assert_eq!(gain.category, "Utility");
    assert_eq!(gain.kind(), "clap:nervess.test.gain");
    let ids: Vec<&str> = gain.params.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["1", "2"]);
    assert_eq!(gain.params[0].group, "Main");
    assert_eq!((gain.params[1].min, gain.params[1].max), (0.0, 1024.0));

    let sine = plugins
        .iter()
        .find(|d| d.id == "nervess.test.sine")
        .unwrap();
    assert_eq!(sine.role, DeviceRole::Instrument);
    assert_eq!(sine.category, "Synth");
    assert_eq!(sine.params[0].name, "Level");
    assert_eq!(sine.params[1].name, "Detune");
    assert_eq!(sine.params[1].default, 0.0);
}

#[test]
fn sine_plays_the_note_it_is_given() {
    let _s = serial();
    let mut synth = sine();
    let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
    synth.render(&mut l, &mut r);
    assert_eq!(peak(&l), 0.0, "silent without notes");

    synth.note_on(69, 1.0);
    let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
    synth.render(&mut l, &mut r);
    let f = frequency(&l, 48_000.0);
    assert!((f - 440.0).abs() <= 2.0, "A4 is 440 Hz, got {f}");
    assert!((peak(&l) - 0.5).abs() < 0.01, "level 0.5: {}", peak(&l));
    assert_eq!(l, r);

    // An octave up through the Detune parameter.
    synth.set_param("11", 12.0);
    let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
    synth.render(&mut l, &mut r);
    let f = frequency(&l, 48_000.0);
    assert!((f - 880.0).abs() <= 2.0, "{f}");

    synth.note_off(69);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    synth.render(&mut l, &mut r);
    assert_eq!(peak(&l), 0.0, "the note ends at once");

    // Chords add up; all-notes-off silences them.
    synth.note_on(60, 1.0);
    synth.note_on(64, 1.0);
    synth.note_on(67, 1.0);
    let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
    synth.render(&mut l, &mut r);
    assert!(peak(&l) > 0.6, "{}", peak(&l));
    synth.all_notes_off();
    let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
    synth.render(&mut l, &mut r);
    assert_eq!(peak(&l), 0.0);
}

#[test]
fn gain_scales_and_its_latency_change_restarts_it() {
    let _s = serial();
    let mut fx = gain();
    assert_eq!(fx.latency(), 0);
    let (mut l, mut r) = (vec![0.5; 512], vec![-0.5; 512]);
    fx.set_param("1", 0.5);
    fx.process(&mut l, &mut r);
    assert!(l.iter().all(|s| (*s - 0.25).abs() < 1e-6), "{}", l[0]);
    assert!(r.iter().all(|s| (*s + 0.25).abs() < 1e-6));

    // The plugin asks for a restart; the control side reactivates it with the new latency.
    fx.set_param("2", 100.0);
    fx.process(&mut l, &mut r);
    for _ in 0..4 {
        live::idle();
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        fx.process(&mut l, &mut r);
    }
    assert_eq!(fx.latency(), 100);
    let tails: Vec<Option<usize>> = live::running()
        .into_iter()
        .filter(|r| r.kind == "clap:nervess.test.gain")
        .map(|r| r.tail)
        .collect();
    assert_eq!(tails, [Some(100)], "the delay rings on for its length");
    let mut l: Vec<f32> = (0..512).map(|i| if i == 0 { 1.0 } else { 0.0 }).collect();
    let mut r = l.clone();
    fx.process(&mut l, &mut r);
    let at = l.iter().position(|s| *s != 0.0);
    assert_eq!(at, Some(100), "an impulse comes out 100 samples late");
    assert!((l[100] - 0.5).abs() < 1e-6);
}

#[test]
fn state_restores_into_a_new_instance() {
    let _s = serial();
    let mut a = sine();
    a.set_param("10", 0.25);
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
    a.render(&mut l, &mut r);
    let data = a.take_data();
    assert_eq!(data.len(), 1, "the changed level is new state");

    let mut b = sine();
    b.set_data(&data[0].0, &data[0].1);
    b.note_on(69, 1.0);
    let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
    b.render(&mut l, &mut r);
    assert!((peak(&l) - 0.25).abs() < 0.01, "{}", peak(&l));
}

#[test]
fn voices_render_on_the_host_thread_pool_and_sum_like_serial_ones() {
    let _s = serial();
    let keys = [48u8, 55, 60, 64, 67, 72];
    // Each note alone (one voice: rendered without the pool), summed.
    let mut want = vec![0.0f32; 2048];
    for k in keys {
        let mut synth = sine();
        synth.note_on(k, 0.5);
        let (mut l, mut r) = (vec![0.0; 2048], vec![0.0; 2048]);
        synth.render(&mut l, &mut r);
        for (w, s) in want.iter_mut().zip(&l) {
            *w += s;
        }
    }
    let before = clap::pool::tasks_run().0;
    let mut synth = sine();
    for k in keys {
        synth.note_on(k, 0.5);
    }
    let (mut l, mut r) = (vec![0.0; 2048], vec![0.0; 2048]);
    synth.render(&mut l, &mut r);
    let ran = clap::pool::tasks_run().0 - before;
    // 2048 frames = two process calls of 1024, six voices each.
    assert!(ran >= 12, "{ran} pool tasks");
    for (i, (a, b)) in l.iter().zip(&want).enumerate() {
        assert!((a - b).abs() < 1e-5, "frame {i}: {a} vs {b}");
    }
}

#[test]
fn pitch_wheel_and_mod_wheel_reach_the_plugin_as_midi() {
    let _s = serial();
    let mut synth = sine();
    synth.note_on(69, 1.0);
    synth.pitch_bend(1.0);
    let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
    synth.render(&mut l, &mut r);
    let f = frequency(&l, 48_000.0);
    let want = 440.0 * 2f32.powf(2.0 / 12.0);
    assert!((f - want).abs() <= 2.0, "a full bend is +2 semitones: {f}");

    synth.pitch_bend(0.0);
    let (mut plain, mut r) = (vec![0.0; 9600], vec![0.0; 9600]);
    synth.render(&mut plain, &mut r);
    synth.mod_wheel(1.0);
    let (mut vib, mut r) = (vec![0.0; 9600], vec![0.0; 9600]);
    synth.render(&mut vib, &mut r);
    // Vibrato moves the zero crossings around; the average pitch stays.
    let f = frequency(&vib, 48_000.0);
    assert!((f - 440.0).abs() <= 6.0, "{f}");
    let differs = plain
        .iter()
        .zip(&vib)
        .filter(|(a, b)| (*a - *b).abs() > 0.05)
        .count();
    assert!(differs > 1000, "the mod wheel adds vibrato ({differs})");
}

#[test]
fn values_a_plugin_changes_itself_come_back_as_edits() {
    let _s = serial();
    let mut a = sine();
    a.set_param("10", 0.25);
    a.set_param("11", -3.0);
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
    a.render(&mut l, &mut r);
    let state = a.take_data().remove(0);

    // Loading the state makes the plugin rescan its values; the control side reports the
    // ones that changed, in studio units, under the device's tag.
    let d = find("nervess.test.sine");
    let tag = 0x5E7;
    let mut b = clap::instrument(&d, leak_info(&d), 48_000.0, tag).unwrap();
    live::take_param_edits();
    b.set_data(&state.0, &state.1);
    live::idle();
    let mut edits: Vec<(String, f32)> = live::take_param_edits()
        .into_iter()
        .filter(|e| e.tag == tag)
        .map(|e| (e.param, e.value))
        .collect();
    edits.sort_by(|x, y| x.0.cmp(&y.0));
    assert_eq!(edits, [("10".to_string(), 0.25), ("11".to_string(), -3.0)]);
    live::idle();
    assert!(
        live::take_param_edits().iter().all(|e| e.tag != tag),
        "reported once"
    );
}
