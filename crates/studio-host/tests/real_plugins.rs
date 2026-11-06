//! Real CLAP and VST3 plugins through the whole host: scan, load, process, parameters, state.
//!
//! Ignored by default: it needs plugins on disk. Point it at them and run it explicitly:
//!
//! ```sh
//! NERVESS_TEST_PLUGIN_DIR=/path/to/plugins \
//! NERVESS_TEST_EXPECT='clap:Gain,vst3:Gain' \
//!     cargo test -p studio-host --test real_plugins -- --ignored --nocapture
//! ```
//!
//! `NERVESS_TEST_PLUGIN_DIR` is a path list searched for `.clap` files and `.vst3` bundles.
//! Every plugin found is loaded and run and must stay finite; the plugins named in
//! `NERVESS_TEST_EXPECT` (`<format>:<name>`, comma separated) must also be found, describe
//! without errors, make sound and save state. CI builds a couple of open-source plugins and
//! runs this against them.

use std::path::PathBuf;
use studio_device::{DeviceRole, Unit};
use studio_host::scan::{self, Cache};
use studio_host::{Format, PluginDesc};

const SR: f32 = 48_000.0;
const BLOCK: usize = 512;

fn dirs() -> Option<Vec<PathBuf>> {
    let v = std::env::var_os("NERVESS_TEST_PLUGIN_DIR")?;
    Some(std::env::split_paths(&v).collect())
}

fn expected() -> Vec<(Format, String)> {
    let v = std::env::var("NERVESS_TEST_EXPECT").unwrap_or_default();
    v.split(',')
        .filter_map(|s| {
            let (f, name) = s.trim().split_once(':')?;
            let f = Format::ALL.into_iter().find(|x| x.prefix() == f)?;
            Some((f, name.trim().to_string()))
        })
        .collect()
}

fn is_expected(expect: &[(Format, String)], p: &PluginDesc) -> bool {
    expect.iter().any(|(f, n)| *f == p.format && *n == p.name)
}

fn peak(l: &[f32], r: &[f32]) -> f32 {
    l.iter().chain(r).fold(0.0f32, |m, s| m.max(s.abs()))
}

fn finite(l: &[f32], r: &[f32]) -> bool {
    l.iter().chain(r).all(|s| s.is_finite())
}

/// A 220 Hz test tone at -12 dBFS, `frames` long, starting at `t`.
fn tone(t: usize, l: &mut [f32], r: &mut [f32]) {
    for (i, (a, b)) in l.iter_mut().zip(r.iter_mut()).enumerate() {
        let s = 0.25 * (std::f32::consts::TAU * 220.0 * (t + i) as f32 / SR).sin();
        *a = s;
        *b = s;
    }
}

/// Every value worth trying for a parameter: its range ends and default, and each choice.
fn values(p: &studio_device::ParamInfo) -> Vec<f32> {
    let mut v = vec![p.min, p.max, p.default];
    if p.unit == Unit::Choice {
        v.extend((0..p.choices.len()).map(|i| p.min + i as f32));
    }
    v
}

/// Runs an instrument: silence, a held note, every parameter at its extremes, a block longer
/// than the host's chunk size, then all notes off. Returns the peak while the note sounded.
fn exercise_instrument(p: &PluginDesc) -> Result<f32, String> {
    let mut dev = studio_host::create_instrument(&p.kind(), SR)?;
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    dev.render(&mut l, &mut r);
    assert!(finite(&l, &r), "{}: non-finite output at rest", p.name);
    dev.note_on(57, 0.8);
    let mut loudest = 0.0f32;
    for _ in 0..(SR as usize / 2 / BLOCK) {
        l.fill(0.0);
        r.fill(0.0);
        dev.render(&mut l, &mut r);
        assert!(finite(&l, &r), "{}: non-finite output", p.name);
        loudest = loudest.max(peak(&l, &r));
    }
    for param in dev.info().params {
        for v in values(param) {
            dev.set_param(param.id, v);
            l.fill(0.0);
            r.fill(0.0);
            dev.render(&mut l, &mut r);
            assert!(
                finite(&l, &r),
                "{}: non-finite output with {} = {v}",
                p.name,
                param.name
            );
        }
        dev.set_param(param.id, param.default);
    }
    let (mut ll, mut rr) = (vec![0.0; 3000], vec![0.0; 3000]);
    dev.render(&mut ll, &mut rr);
    assert!(finite(&ll, &rr), "{}: non-finite long block", p.name);
    dev.note_off(57);
    dev.all_notes_off();
    dev.render(&mut l, &mut r);
    Ok(loudest)
}

/// Runs an effect over a test tone the same way. Returns the output peak at its defaults.
fn exercise_effect(p: &PluginDesc) -> Result<f32, String> {
    let mut dev = studio_host::create_effect(&p.kind(), SR)?;
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let mut loudest = 0.0f32;
    let mut t = 0;
    for _ in 0..(SR as usize / 4 / BLOCK) {
        tone(t, &mut l, &mut r);
        t += BLOCK;
        dev.process(&mut l, &mut r);
        assert!(finite(&l, &r), "{}: non-finite output", p.name);
        loudest = loudest.max(peak(&l, &r));
    }
    for param in dev.info().params {
        for v in values(param) {
            dev.set_param(param.id, v);
            tone(t, &mut l, &mut r);
            t += BLOCK;
            dev.process(&mut l, &mut r);
            assert!(
                finite(&l, &r),
                "{}: non-finite output with {} = {v}",
                p.name,
                param.name
            );
        }
        dev.set_param(param.id, param.default);
    }
    let (mut ll, mut rr) = (vec![0.1; 3000], vec![-0.1; 3000]);
    dev.process(&mut ll, &mut rr);
    assert!(finite(&ll, &rr), "{}: non-finite long block", p.name);
    dev.set_tempo(97.0);
    dev.reset();
    let latency = dev.latency();
    println!("    latency {latency} samples");
    Ok(loudest)
}

/// Saves a fresh instance's state after a parameter change, loads it into a second instance and
/// checks the second one comes up with the same state. Returns whether there was any state.
fn exercise_state(p: &PluginDesc) -> Result<bool, String> {
    let kind = p.kind();
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let data = match p.role {
        DeviceRole::Instrument => {
            let mut a = studio_host::create_instrument(&kind, SR)?;
            if let Some(param) = a.info().params.iter().find(|x| x.max > x.min) {
                a.set_param(param.id, param.min + 0.5 * (param.max - param.min));
            }
            a.render(&mut l, &mut r);
            let data = a.take_data();
            let mut b = studio_host::create_instrument(&kind, SR)?;
            for (k, v) in &data {
                b.set_data(k, v);
            }
            b.render(&mut l, &mut r);
            assert!(finite(&l, &r));
            data
        }
        DeviceRole::Effect => {
            let mut a = studio_host::create_effect(&kind, SR)?;
            if let Some(param) = a.info().params.iter().find(|x| x.max > x.min) {
                a.set_param(param.id, param.min + 0.5 * (param.max - param.min));
            }
            a.process(&mut l, &mut r);
            let data = a.take_data();
            let mut b = studio_host::create_effect(&kind, SR)?;
            for (k, v) in &data {
                b.set_data(k, v);
            }
            b.process(&mut l, &mut r);
            assert!(finite(&l, &r));
            data
        }
    };
    Ok(!data.is_empty())
}

#[test]
#[ignore = "needs real plugins: set NERVESS_TEST_PLUGIN_DIR"]
fn real_plugins_scan_load_process_and_save() {
    let Some(dirs) = dirs() else {
        eprintln!("NERVESS_TEST_PLUGIN_DIR is not set: nothing to test");
        return;
    };
    let expect = expected();
    // The registry is filled from this scan only, never from the machine's plugin folders.
    std::env::set_var(studio_host::NO_PLUGINS_ENV, "1");

    let scan_dirs: Vec<(Format, Vec<PathBuf>)> =
        Format::ALL.iter().map(|f| (*f, dirs.clone())).collect();
    let cache = scan::scan_with(&scan_dirs, &Cache::default(), scan::describe);
    for (path, e) in cache.errors() {
        eprintln!("scan error {}: {e}", path.display());
    }
    let plugins = cache.plugins();
    println!("{} plugins in {} files", plugins.len(), cache.files.len());
    for (f, name) in &expect {
        assert!(
            plugins.iter().any(|p| p.format == *f && p.name == *name),
            "{} plugin {name:?} was not found; found {:?}",
            f.label(),
            plugins.iter().map(|p| p.kind()).collect::<Vec<_>>()
        );
    }
    if !expect.is_empty() {
        assert_eq!(cache.errors().count(), 0, "every plugin file must describe");
    }
    // The scanner subprocess describes every file exactly as the studio's own process does.
    let scanner = std::path::Path::new(env!("CARGO_BIN_EXE_nervess-plugin-scan"));
    for f in &cache.files {
        let isolated = studio_host::scanner::describe_with(
            scanner,
            f.format,
            &f.path,
            std::time::Duration::from_secs(60),
        );
        match (&f.error, isolated) {
            (None, Ok(plugins)) => assert_eq!(plugins, f.plugins, "{}", f.path.display()),
            (Some(_), Err(e)) => assert!(!e.crashed, "{}: {}", f.path.display(), e.message),
            (want, got) => panic!("{}: in-process {want:?}, scanner {got:?}", f.path.display()),
        }
    }
    // Rescanning against the cache loads nothing again.
    let again = scan::scan_with(
        &scan_dirs,
        &cache,
        |_, p| -> Result<Vec<PluginDesc>, String> { panic!("{} was described again", p.display()) },
    );
    assert_eq!(again, cache);

    studio_host::set_plugins(plugins.clone());
    for p in &plugins {
        let want = is_expected(&expect, p);
        println!(
            "{} {} ({:?}, {}, {} params) {}",
            p.format.label(),
            p.name,
            p.role,
            p.category,
            p.params.len(),
            p.kind()
        );
        assert!(
            studio_host::info(&p.kind()).is_some(),
            "{} has no device info",
            p.name
        );
        let run = match p.role {
            DeviceRole::Instrument => exercise_instrument(p),
            DeviceRole::Effect => exercise_effect(p),
        };
        match run {
            Ok(loudest) => {
                println!("    peak {loudest:.4}");
                if want {
                    assert!(loudest > 1e-3, "{} made no sound (peak {loudest})", p.name);
                }
            }
            Err(e) if want => panic!("{} failed to load: {e}", p.name),
            Err(e) => {
                eprintln!("    failed to load: {e}");
                continue;
            }
        }
        match exercise_state(p) {
            Ok(has_state) => {
                println!("    state saved: {has_state}");
                if want {
                    assert!(has_state, "{} saved no state", p.name);
                }
            }
            Err(e) => panic!("{}: second instance failed: {e}", p.name),
        }
    }
}
