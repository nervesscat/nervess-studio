//! CLAP hosting: describing the plugins in a `.clap` file, and running one as a studio device.
//!
//! [`library`] loads files and keeps them loaded, [`plugin`] wraps one instance and its
//! extensions, [`host`] is what the plugin sees of the studio, and [`processor`] turns an
//! activated instance into an [`Instrument`] or [`Effect`]. Everything past loading works on an
//! entry point, so the tests drive an in-process plugin instead of a file.

#[cfg(feature = "editor")]
mod gui;
mod host;
mod library;
mod plugin;
pub mod pool;
mod processor;

#[cfg(test)]
mod fake;

use crate::{Format, PluginDesc};
pub(crate) use library::open_library;
use library::Entry;
use plugin::{text, Plugin};
use processor::{ClapEffect, ClapInstrument, Processor};
use std::ffi::CStr;
use std::path::Path;
use studio_device::{DeviceInfo, DeviceRole, Effect, Instrument};

/// The plugins in a `.clap` file, each with its parameters (read from an instance).
pub fn describe(path: &Path) -> Result<Vec<PluginDesc>, String> {
    describe_entry(library::load(path)?, path)
}

/// Feature → browser category, first match wins (more specific features first).
const CATEGORIES: &[(&str, &str)] = &[
    ("drum-machine", "Drums"),
    ("drum", "Drums"),
    ("sampler", "Sampler"),
    ("synthesizer", "Synth"),
    ("reverb", "Reverb"),
    ("delay", "Delay"),
    ("chorus", "Modulation"),
    ("flanger", "Modulation"),
    ("phaser", "Modulation"),
    ("tremolo", "Modulation"),
    ("equalizer", "EQ"),
    ("filter", "Filter"),
    ("compressor", "Dynamics"),
    ("limiter", "Dynamics"),
    ("expander", "Dynamics"),
    ("gate", "Dynamics"),
    ("transient-shaper", "Dynamics"),
    ("distortion", "Distortion"),
    ("pitch-shifter", "Pitch"),
    ("pitch-correction", "Pitch"),
    ("analyzer", "Analyzer"),
    ("utility", "Utility"),
    ("mastering", "Mastering"),
];

fn features(desc: &clap_sys::plugin::clap_plugin_descriptor) -> Vec<String> {
    let mut out = Vec::new();
    let mut f = desc.features;
    if f.is_null() {
        return out;
    }
    // SAFETY: a null-terminated array of C strings, per the CLAP spec.
    unsafe {
        while !(*f).is_null() {
            out.push(CStr::from_ptr(*f).to_string_lossy().into_owned());
            f = f.add(1);
        }
    }
    out
}

pub(crate) fn describe_entry(entry: Entry, path: &Path) -> Result<Vec<PluginDesc>, String> {
    let factory = library::factory(entry)?;
    let (Some(count), Some(get)) = (factory.get_plugin_count, factory.get_plugin_descriptor) else {
        return Err("plugin factory is incomplete".into());
    };
    let mut out = Vec::new();
    for i in 0..unsafe { count(factory) } {
        // SAFETY: descriptors are static data of the plugin library.
        let Some(d) = (unsafe { get(factory, i).as_ref() }) else {
            continue;
        };
        let id = text(d.id);
        if id.is_empty() {
            continue;
        }
        let feats = features(d);
        let has = |f: &str| feats.iter().any(|x| x == f);
        let role = if has("instrument") {
            DeviceRole::Instrument
        } else if has("audio-effect") || has("analyzer") {
            DeviceRole::Effect
        } else {
            // Note effects (MIDI processors) have no place in a device chain yet.
            continue;
        };
        let category = CATEGORIES
            .iter()
            .find(|(f, _)| has(f))
            .map(|(_, c)| c.to_string())
            .unwrap_or_default();
        let params = match Plugin::create(entry, &id) {
            Ok(p) => p.params(),
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                continue;
            }
        };
        out.push(PluginDesc {
            format: Format::Clap,
            id,
            name: text(d.name),
            vendor: text(d.vendor),
            version: text(d.version),
            role,
            category,
            description: text(d.description),
            path: path.to_path_buf(),
            params,
            presets: Vec::new(),
        });
    }
    Ok(out)
}

fn processor(
    entry: Entry,
    desc: &PluginDesc,
    info: &'static DeviceInfo,
    sample_rate: f32,
    effect: bool,
    tag: u64,
) -> Result<Processor, String> {
    let plugin = Plugin::create(entry, &desc.id)?;
    Processor::new(plugin, info, sample_rate, effect, tag)
        .map_err(|e| format!("{}: {e}", desc.name))
}

pub(crate) fn instrument_from(
    entry: Entry,
    desc: &PluginDesc,
    info: &'static DeviceInfo,
    sample_rate: f32,
    tag: u64,
) -> Result<Box<dyn Instrument>, String> {
    let p = processor(entry, desc, info, sample_rate, false, tag)?;
    Ok(Box::new(ClapInstrument(p)))
}

pub(crate) fn effect_from(
    entry: Entry,
    desc: &PluginDesc,
    info: &'static DeviceInfo,
    sample_rate: f32,
    tag: u64,
) -> Result<Box<dyn Effect>, String> {
    let p = processor(entry, desc, info, sample_rate, true, tag)?;
    Ok(Box::new(ClapEffect(p)))
}

/// Loads, initialises and activates an instrument plugin. `info` is its registry info.
pub fn instrument(
    desc: &PluginDesc,
    info: &'static DeviceInfo,
    sample_rate: f32,
    tag: u64,
) -> Result<Box<dyn Instrument>, String> {
    instrument_from(library::load(&desc.path)?, desc, info, sample_rate, tag)
}

/// Loads, initialises and activates an effect plugin.
pub fn effect(
    desc: &PluginDesc,
    info: &'static DeviceInfo,
    sample_rate: f32,
    tag: u64,
) -> Result<Box<dyn Effect>, String> {
    effect_from(library::load(&desc.path)?, desc, info, sample_rate, tag)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::leak_info;
    use studio_device::Unit;

    fn described() -> Vec<PluginDesc> {
        describe_entry(fake::entry(), Path::new("/fake.clap")).unwrap()
    }

    #[test]
    fn describes_plugins_and_params() {
        let plugins = described();
        assert_eq!(plugins.len(), 2, "the note effect is left out");
        let synth = &plugins[0];
        assert_eq!(synth.id, "test.synth");
        assert_eq!(synth.name, "Fake Synth");
        assert_eq!(synth.vendor, "Acme");
        assert_eq!(synth.role, DeviceRole::Instrument);
        assert_eq!(synth.category, "Synth");
        assert_eq!(synth.kind(), "clap:test.synth");
        let ids: Vec<&str> = synth.params.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["3", "4"], "hidden params are left out");
        assert_eq!(synth.params[0].name, "Level");
        assert_eq!(synth.params[0].group, "Main");
        assert_eq!(synth.params[1].unit, Unit::Choice);
        assert_eq!(synth.params[1].choices, ["Sine", "Saw", "Square"]);

        let gain = &plugins[1];
        assert_eq!(gain.role, DeviceRole::Effect);
        assert_eq!(gain.category, "Utility");
        assert_eq!(gain.params[0].default, 1.0);
    }

    #[test]
    fn instrument_plays_notes_and_takes_params() {
        let desc = described().remove(0);
        let mut synth =
            instrument_from(fake::entry(), &desc, leak_info(&desc), 48_000.0, 0).unwrap();
        let (mut l, mut r) = (vec![0.0; 300], vec![0.0; 300]);
        synth.render(&mut l, &mut r);
        assert!(l.iter().all(|s| *s == 0.0), "silent without notes");

        synth.note_on(60, 0.8);
        synth.render(&mut l, &mut r);
        assert!(
            l.iter().chain(&r).all(|s| (*s - 0.5).abs() < 1e-6),
            "{}",
            l[0]
        );

        // Blocks longer than the plugin's maximum are split; the latest value reaches it.
        let (mut l, mut r) = (vec![0.0; 3000], vec![0.0; 3000]);
        synth.set_param("3", 0.25);
        synth.set_param("3", 0.125);
        synth.set_param("nope", 1.0);
        synth.render(&mut l, &mut r);
        assert!(l.iter().all(|s| (*s - 0.125).abs() < 1e-6), "{}", l[0]);

        assert_eq!(synth.latency(), 0, "the fake synth reports none");
        synth.all_notes_off();
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        synth.render(&mut l, &mut r);
        assert!(l.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn state_goes_to_project_data_and_back() {
        use crate::state::STATE_KEY;
        let desc = described().remove(0);
        let info = leak_info(&desc);
        let mut a = instrument_from(fake::entry(), &desc, info, 48_000.0, 0).unwrap();
        a.set_param("3", 0.25);
        let (mut l, mut r) = (vec![0.0; 32], vec![0.0; 32]);
        a.render(&mut l, &mut r);
        let data = a.take_data();
        assert_eq!(data.len(), 1);
        assert_eq!(data[0].0, STATE_KEY);
        assert!(
            a.take_data().is_empty(),
            "unchanged state is not reported again"
        );
        // The project echoing the state back (sync after `SetDeviceData`) changes nothing.
        a.set_data(STATE_KEY, &data[0].1);
        assert!(a.take_data().is_empty());

        let mut b = instrument_from(fake::entry(), &desc, info, 48_000.0, 0).unwrap();
        b.set_data(STATE_KEY, &data[0].1);
        assert!(
            b.take_data().is_empty(),
            "the loaded state is the project's"
        );
        b.set_data(STATE_KEY, "not base64!");
        b.note_on(60, 1.0);
        b.render(&mut l, &mut r);
        assert!((l[0] - 0.25).abs() < 1e-6, "{}", l[0]);
    }

    #[test]
    fn a_sidechain_reaches_the_aux_input() {
        let desc = described().remove(1);
        let mut gain = effect_from(fake::entry(), &desc, leak_info(&desc), 44_100.0, 0).unwrap();
        assert!(gain.accepts_sidechain());
        gain.set_param("10", 2.0);
        // Longer than one plugin block, with a key shorter than the block: the rest is silent.
        let n = 3000;
        let (mut l, mut r) = (vec![0.5; n], vec![-0.25; n]);
        let (kl, kr) = (vec![0.25; n - 10], vec![0.125; n - 10]);
        gain.process_sidechain(&mut l, &mut r, &kl, &kr);
        assert!((l[0] - 1.25).abs() < 1e-6, "{}", l[0]);
        assert!((r[0] + 0.375).abs() < 1e-6, "{}", r[0]);
        assert!((l[n - 11] - 1.25).abs() < 1e-6, "{}", l[n - 11]);
        assert!((l[n - 1] - 1.0).abs() < 1e-6, "{}", l[n - 1]);
        // Without a key the aux input is silent again.
        let (mut l, mut r) = (vec![0.5; 64], vec![0.5; 64]);
        gain.process(&mut l, &mut r);
        assert!((l[0] - 1.0).abs() < 1e-6, "{}", l[0]);
    }

    #[test]
    fn effect_processes_in_place() {
        let desc = described().remove(1);
        let mut gain = effect_from(fake::entry(), &desc, leak_info(&desc), 44_100.0, 0).unwrap();
        let (mut l, mut r) = (vec![0.5; 128], vec![-0.25; 128]);
        gain.set_param("10", 2.0);
        gain.process(&mut l, &mut r);
        assert!(l.iter().all(|s| (*s - 1.0).abs() < 1e-6));
        assert!(r.iter().all(|s| (*s + 0.5).abs() < 1e-6));
        assert_eq!(gain.latency(), 32);
        gain.set_tempo(90.0);
        gain.reset();
    }

    #[test]
    fn editor_edits_callbacks_and_restarts_go_through_the_control_side() {
        use crate::live::{self, ParamEdit, TEST_LOCK};
        use std::sync::atomic::Ordering;
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tag = 0xC1A9;
        let desc = described().remove(1);
        let mut gain = effect_from(fake::entry(), &desc, leak_info(&desc), 48_000.0, tag).unwrap();
        let mine = || live::running().into_iter().find(|r| r.tag == tag);
        assert_eq!(mine().unwrap().kind, "clap:test.gain");
        let (mut l, mut r) = (vec![0.5; 64], vec![0.5; 64]);

        // An edit in the plugin's editor is reported once, in studio units; its callback runs
        // on the next idle.
        gain.set_param("10", fake::EDIT_IN_EDITOR as f32);
        gain.process(&mut l, &mut r);
        let edits: Vec<ParamEdit> = live::take_param_edits()
            .into_iter()
            .filter(|e| e.tag == tag)
            .collect();
        assert_eq!(
            edits,
            [ParamEdit {
                tag,
                kind: "clap:test.gain".into(),
                param: "10".into(),
                value: 2.0
            }]
        );
        assert!(live::take_param_edits().iter().all(|e| e.tag != tag));
        let calls = fake::MAIN_THREAD_CALLS.load(Ordering::Relaxed);
        live::idle();
        assert!(fake::MAIN_THREAD_CALLS.load(Ordering::Relaxed) > calls);

        // A latency change: the device parks (passing audio through untouched), the control
        // side reactivates the plugin, and the new latency is reported.
        gain.set_param("10", fake::CHANGE_LATENCY as f32);
        gain.process(&mut l, &mut r);
        assert_eq!(gain.latency(), 32);
        live::idle();
        let (mut l, mut r) = (vec![0.25; 64], vec![0.25; 64]);
        gain.process(&mut l, &mut r);
        assert!(l.iter().all(|s| *s == 0.25), "parked: untouched");
        live::idle();
        assert_eq!(gain.latency(), 64);
        assert_eq!(mine().unwrap().latency, 64);
        gain.process(&mut l, &mut r);
        assert!(l.iter().all(|s| (*s - 0.5).abs() < 1e-6), "{}", l[0]);

        // States: reported when new, then only when they change.
        let states: Vec<_> = live::take_states()
            .into_iter()
            .filter(|s| s.0 == tag)
            .collect();
        assert_eq!(states.len(), 1);
        assert_eq!(states[0].1, crate::state::STATE_KEY);
        assert!(live::take_states().iter().all(|s| s.0 != tag));

        drop(gain);
        assert!(mine().is_none(), "dropping the device unregisters it");
    }

    #[cfg(feature = "editor")]
    #[test]
    fn editor_opens_in_a_window_and_follows_resize_requests() {
        use crate::live::{self, TEST_LOCK};
        use std::sync::atomic::Ordering;
        use std::time::{Duration, Instant};
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tag = 0xED17;
        let desc = described().remove(1);
        let gain = effect_from(fake::entry(), &desc, leak_info(&desc), 48_000.0, tag).unwrap();
        assert!(live::has_editor(tag));
        assert!(live::open_editor(0xDEAD).is_err());
        if !crate::editor::available() {
            let e = live::open_editor(tag).unwrap_err();
            eprintln!("no window system here ({e}); run under xvfb-run for the rest");
            assert!(!fake::gui::CREATED.load(Ordering::Relaxed), "{e}");
            return;
        }
        // Editor requests from here run on the plugins' own main thread.
        live::start_main_thread();
        live::open_editor(tag).unwrap();
        live::open_editor(tag).unwrap();
        assert!(live::editor_open(tag));
        assert!(fake::gui::CREATED.load(Ordering::Relaxed));
        assert_ne!(fake::gui::PARENT.load(Ordering::Relaxed), 0);
        // The editor's timer runs from idle; its resize request reaches window and plugin.
        let start = Instant::now();
        while fake::gui::SIZE.load(Ordering::Relaxed) != (320 << 32 | 240) {
            assert!(start.elapsed() < Duration::from_secs(5), "no resize");
            std::thread::sleep(Duration::from_millis(2));
            live::idle();
        }
        assert!(fake::gui::TICKS.load(Ordering::Relaxed) >= 1);
        live::close_editor(tag);
        assert!(!live::editor_open(tag));
        assert!(
            !fake::gui::CREATED.load(Ordering::Relaxed),
            "destroyed, timer gone"
        );
        let ticks = fake::gui::TICKS.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(5));
        live::idle();
        assert_eq!(fake::gui::TICKS.load(Ordering::Relaxed), ticks);
        drop(gain);
    }

    #[test]
    fn unknown_plugin_ids_fail_cleanly() {
        let mut desc = described().remove(0);
        desc.id = "test.missing".into();
        let info = leak_info(&desc);
        let e = instrument_from(fake::entry(), &desc, info, 48_000.0, 0)
            .err()
            .unwrap();
        assert!(e.contains("could not create"), "{e}");
    }
}
