//! VST3 hosting: describing the plugins in a `.vst3` bundle, and running one as a studio device.
//!
//! [`library`] loads bundles and keeps them loaded, [`plugin`] creates and tears down one
//! component/controller pair, [`host`] holds the host's COM objects, and [`processor`] turns an
//! activated instance into an [`Instrument`] or [`Effect`]. Everything past loading works on a
//! factory, so the tests drive an in-process plugin instead of a bundle.

mod host;
mod library;
mod plugin;
mod processor;
#[cfg(feature = "editor")]
mod view;

#[cfg(test)]
mod fake;

use crate::{Format, PluginDesc};
use host::c_text;
use library::Factory;
use plugin::{cid_hex, parse_cid, Plugin};
use processor::{Processor, Vst3Effect, Vst3Instrument};
use std::mem::MaybeUninit;
use std::path::Path;
use studio_device::{DeviceInfo, DeviceRole, Effect, Instrument};
use vst3::Steinberg::{
    kResultOk, IPluginFactory2, IPluginFactory2Trait, IPluginFactoryTrait, PClassInfo, PClassInfo2,
    PFactoryInfo,
};

/// The category of processor classes (others are controllers, or other kinds of classes).
const AUDIO_MODULE_CLASS: &str = "Audio Module Class";

/// The plugins in a `.vst3` bundle, each with its parameters (read from an instance).
pub fn describe(path: &Path) -> Result<Vec<PluginDesc>, String> {
    describe_factory(library::load(path)?, path)
}

/// Sub-category → browser category, first match wins.
const CATEGORIES: &[(&str, &str)] = &[
    ("Drum", "Drums"),
    ("Sampler", "Sampler"),
    ("Synth", "Synth"),
    ("Piano", "Piano"),
    ("Reverb", "Reverb"),
    ("Delay", "Delay"),
    ("Modulation", "Modulation"),
    ("EQ", "EQ"),
    ("Filter", "Filter"),
    ("Dynamics", "Dynamics"),
    ("Distortion", "Distortion"),
    ("Pitch Shift", "Pitch"),
    ("Analyzer", "Analyzer"),
    ("Mastering", "Mastering"),
    ("Spatial", "Spatial"),
    ("Tools", "Utility"),
];

pub(crate) fn describe_factory(factory: Factory, path: &Path) -> Result<Vec<PluginDesc>, String> {
    let f = factory.0;
    let f2 = f.cast::<IPluginFactory2>();
    let mut factory_info = MaybeUninit::<PFactoryInfo>::zeroed();
    let factory_vendor = if unsafe { f.getFactoryInfo(factory_info.as_mut_ptr()) } == kResultOk {
        c_text(&unsafe { factory_info.assume_init() }.vendor)
    } else {
        String::new()
    };
    let mut out = Vec::new();
    for i in 0..unsafe { f.countClasses() } {
        let mut info = MaybeUninit::<PClassInfo>::zeroed();
        if unsafe { f.getClassInfo(i, info.as_mut_ptr()) } != kResultOk {
            continue;
        }
        let info = unsafe { info.assume_init() };
        if c_text(&info.category) != AUDIO_MODULE_CLASS {
            continue;
        }
        let (mut sub, mut vendor, mut version) =
            (String::new(), factory_vendor.clone(), String::new());
        if let Some(f2) = &f2 {
            let mut i2 = MaybeUninit::<PClassInfo2>::zeroed();
            if unsafe { f2.getClassInfo2(i, i2.as_mut_ptr()) } == kResultOk {
                let i2 = unsafe { i2.assume_init() };
                sub = c_text(&i2.subCategories);
                let v = c_text(&i2.vendor);
                if !v.is_empty() {
                    vendor = v;
                }
                version = c_text(&i2.version);
            }
        }
        let parts: Vec<&str> = sub.split('|').map(str::trim).collect();
        let role = if parts.contains(&"Instrument") {
            DeviceRole::Instrument
        } else {
            DeviceRole::Effect
        };
        let category = CATEGORIES
            .iter()
            .find(|(s, _)| parts.contains(s))
            .map(|(_, c)| c.to_string())
            .unwrap_or_default();
        let params = match Plugin::create(factory, &info.cid) {
            Ok(p) => p.params().into_iter().map(|(d, _)| d).collect(),
            Err(e) => {
                eprintln!("{}: {}: {e}", path.display(), c_text(&info.name));
                continue;
            }
        };
        out.push(PluginDesc {
            format: Format::Vst3,
            id: cid_hex(&info.cid),
            name: c_text(&info.name),
            vendor,
            version,
            role,
            category,
            description: String::new(),
            path: path.to_path_buf(),
            params,
            presets: Vec::new(),
        });
    }
    Ok(out)
}

fn processor(
    factory: Factory,
    desc: &PluginDesc,
    info: &'static DeviceInfo,
    sample_rate: f32,
    tag: u64,
) -> Result<Processor, String> {
    let cid = parse_cid(&desc.id).ok_or_else(|| format!("{} is not a VST3 class id", desc.id))?;
    let plugin = Plugin::create(factory, &cid).map_err(|e| format!("{}: {e}", desc.name))?;
    Processor::new(plugin, info, sample_rate, tag).map_err(|e| format!("{}: {e}", desc.name))
}

pub(crate) fn instrument_from(
    factory: Factory,
    desc: &PluginDesc,
    info: &'static DeviceInfo,
    sample_rate: f32,
    tag: u64,
) -> Result<Box<dyn Instrument>, String> {
    let p = processor(factory, desc, info, sample_rate, tag)?;
    Ok(Box::new(Vst3Instrument(p)))
}

pub(crate) fn effect_from(
    factory: Factory,
    desc: &PluginDesc,
    info: &'static DeviceInfo,
    sample_rate: f32,
    tag: u64,
) -> Result<Box<dyn Effect>, String> {
    let p = processor(factory, desc, info, sample_rate, tag)?;
    Ok(Box::new(Vst3Effect(p)))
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
        describe_factory(fake::factory(), Path::new("/fake.vst3")).unwrap()
    }

    #[test]
    fn class_ids_round_trip() {
        let cid = fake::SYNTH_CID;
        let hex = cid_hex(&cid);
        assert_eq!(hex.len(), 32);
        assert_eq!(parse_cid(&hex), Some(cid));
        assert_eq!(parse_cid("xyz"), None);
    }

    #[test]
    fn describes_processor_classes_and_params() {
        let plugins = described();
        assert_eq!(plugins.len(), 2, "controller classes are not plugins");
        let synth = &plugins[0];
        assert_eq!(synth.name, "Fake Synth");
        assert_eq!(synth.vendor, "Acme");
        assert_eq!(synth.version, "1.2.0");
        assert_eq!(synth.role, DeviceRole::Instrument);
        assert_eq!(synth.category, "Synth");
        assert_eq!(synth.kind(), format!("vst3:{}", cid_hex(&fake::SYNTH_CID)));
        let ids: Vec<&str> = synth.params.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["3", "4"], "hidden params are left out");
        assert_eq!(synth.params[0].unit, Unit::Normal);
        assert_eq!(synth.params[0].default, 0.5);
        let wave = &synth.params[1];
        assert_eq!(wave.unit, Unit::Choice);
        assert_eq!((wave.min, wave.max, wave.default), (0.0, 2.0, 1.0));
        assert_eq!(wave.choices, ["Sine", "Saw", "Square"]);

        let gain = &plugins[1];
        assert_eq!(gain.role, DeviceRole::Effect);
        assert_eq!(gain.category, "Utility");
        assert_eq!(gain.vendor, "Acme", "falls back to the factory's vendor");
    }

    #[test]
    fn instrument_plays_notes_and_takes_params() {
        let desc = described().remove(0);
        let mut synth =
            instrument_from(fake::factory(), &desc, leak_info(&desc), 48_000.0, 0).unwrap();
        let (mut l, mut r) = (vec![0.0; 300], vec![0.0; 300]);
        synth.render(&mut l, &mut r);
        assert!(l.iter().all(|s| *s == 0.0), "silent without notes");
        assert_eq!(synth.latency(), 16, "instruments report their latency too");

        synth.note_on(60, 0.8);
        synth.render(&mut l, &mut r);
        assert!(
            l.iter().chain(&r).all(|s| (*s - 0.55).abs() < 1e-6),
            "{}",
            l[0]
        );

        // Long blocks are split; the latest value reaches the plugin; list values are indices.
        let (mut l, mut r) = (vec![0.0; 3000], vec![0.0; 3000]);
        synth.set_param("3", 0.25);
        synth.set_param("3", 0.125);
        synth.set_param("4", 2.0);
        synth.render(&mut l, &mut r);
        // The fake outputs level × held notes + wave (normalised) / 10.
        assert!(l.iter().all(|s| (*s - 0.225).abs() < 1e-6), "{}", l[0]);

        synth.all_notes_off();
        synth.set_param("4", 0.0);
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        synth.render(&mut l, &mut r);
        assert!(l.iter().all(|s| *s == 0.0), "{}", l[0]);
    }

    #[test]
    fn state_goes_to_project_data_and_back() {
        use crate::state::STATE_KEY;
        let desc = described().remove(0);
        let info = leak_info(&desc);
        let mut a = instrument_from(fake::factory(), &desc, info, 48_000.0, 0).unwrap();
        a.set_param("3", 0.25);
        let (mut l, mut r) = (vec![0.0; 32], vec![0.0; 32]);
        a.render(&mut l, &mut r);
        let data = a.take_data();
        assert_eq!(data.len(), 1, "no controller state from the fake: {data:?}");
        assert_eq!(data[0].0, STATE_KEY);
        assert!(
            a.take_data().is_empty(),
            "unchanged state is not reported again"
        );
        // The project echoing the state back (sync after `SetDeviceData`) changes nothing.
        a.set_data(STATE_KEY, &data[0].1);
        assert!(a.take_data().is_empty());

        let mut b = instrument_from(fake::factory(), &desc, info, 48_000.0, 0).unwrap();
        b.set_data(STATE_KEY, &data[0].1);
        assert!(
            b.take_data().is_empty(),
            "the loaded state is the project's"
        );
        b.note_on(60, 1.0);
        b.render(&mut l, &mut r);
        // level 0.25 + default wave 0.5 / 10.
        assert!((l[0] - 0.3).abs() < 1e-6, "{}", l[0]);
    }

    #[test]
    fn a_sidechain_reaches_the_aux_input() {
        let desc = described().remove(1);
        let mut gain = effect_from(fake::factory(), &desc, leak_info(&desc), 44_100.0, 0).unwrap();
        assert!(gain.accepts_sidechain());
        gain.set_param("10", 1.0);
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
    fn pitch_and_mod_wheels_reach_the_parameters_the_plugin_maps_them_to() {
        let desc = described().remove(0);
        let mut synth =
            instrument_from(fake::factory(), &desc, leak_info(&desc), 44_100.0, 0).unwrap();
        let mut level = |synth: &mut Box<dyn Instrument>| {
            let (mut l, mut r) = (vec![0.0; 32], vec![0.0; 32]);
            synth.render(&mut l, &mut r);
            l[0]
        };
        let base = level(&mut synth);
        synth.pitch_bend(1.0);
        assert!((level(&mut synth) - base - 0.5).abs() < 1e-6, "bent up");
        synth.pitch_bend(-1.0);
        synth.mod_wheel(0.25);
        assert!(
            (level(&mut synth) - base + 0.25).abs() < 1e-6,
            "bent down, wheel up"
        );
    }

    #[test]
    fn effects_hear_the_playing_transport() {
        let desc = described().remove(1);
        let mut gain = effect_from(fake::factory(), &desc, leak_info(&desc), 48_000.0, 0).unwrap();
        gain.set_tempo(120.0);
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        gain.process(&mut l, &mut r);
        let last = || fake::LAST_CONTEXT.with(|c| c.get()).unwrap();
        assert!(!last().0, "stopped without a position");
        gain.set_position(9.5);
        gain.process(&mut l, &mut r);
        assert_eq!(last(), (true, 9.5, 8.0));
        // A long block goes in pieces: the second starts one plugin block (1024 frames) later.
        gain.set_position(3.0);
        let (mut l, mut r) = (vec![0.0; 2000], vec![0.0; 2000]);
        gain.process(&mut l, &mut r);
        let (playing, beats, bar) = last();
        assert!(playing);
        assert!(
            (beats - (3.0 + 1024.0 / 48_000.0 * 2.0)).abs() < 1e-9,
            "{beats}"
        );
        assert_eq!(bar, 0.0);
        // The next block without a position: the transport stopped.
        gain.process(&mut l, &mut r);
        assert!(!last().0);
    }

    #[test]
    fn effect_processes_in_place() {
        let desc = described().remove(1);
        let mut gain = effect_from(fake::factory(), &desc, leak_info(&desc), 44_100.0, 0).unwrap();
        let (mut l, mut r) = (vec![0.5; 128], vec![-0.25; 128]);
        gain.set_param("10", 1.0);
        gain.process(&mut l, &mut r);
        // Normalised 1.0 is a gain of 2.
        assert!(l.iter().all(|s| (*s - 1.0).abs() < 1e-6), "{}", l[0]);
        assert!(r.iter().all(|s| (*s + 0.5).abs() < 1e-6));
        assert_eq!(gain.latency(), 32);
        gain.set_tempo(90.0);
        gain.reset();
        let (mut l, mut r) = (vec![0.5; 16], vec![0.5; 16]);
        gain.process(&mut l, &mut r);
        assert!(
            (l[0] - 1.0).abs() < 1e-6,
            "processing resumes after a reset"
        );
    }

    #[test]
    fn editor_edits_reach_the_processor_and_the_control_side() {
        use crate::live::{self, TEST_LOCK};
        use vst3::Steinberg::Vst::IComponentHandlerTrait;
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tag = 0x5713;
        let desc = described().remove(1);
        let p = processor(fake::factory(), &desc, leak_info(&desc), 48_000.0, tag).unwrap();
        // The user turns the gain to the top in the plugin's editor: the controller tells the
        // host, which hands it to the processor in the next block.
        unsafe { p.handler().performEdit(10, 1.0) };
        let mut gain: Box<dyn Effect> = Box::new(Vst3Effect(p));
        let (mut l, mut r) = (vec![0.5; 64], vec![0.5; 64]);
        gain.process(&mut l, &mut r);
        assert!(l.iter().all(|s| (*s - 1.0).abs() < 1e-6), "{}", l[0]);
        let edits: Vec<_> = live::take_param_edits()
            .into_iter()
            .filter(|e| e.tag == tag)
            .collect();
        assert_eq!(edits.len(), 1);
        assert_eq!((edits[0].param.as_str(), edits[0].value), ("10", 1.0));

        // A change the processor makes itself is reported too.
        gain.set_param("10", 0.75);
        gain.process(&mut l, &mut r);
        let edits: Vec<_> = live::take_param_edits()
            .into_iter()
            .filter(|e| e.tag == tag)
            .collect();
        assert_eq!(edits.len(), 1);
        assert_eq!((edits[0].param.as_str(), edits[0].value), ("10", 0.25));

        let states: Vec<_> = live::take_states()
            .into_iter()
            .filter(|s| s.0 == tag)
            .collect();
        assert_eq!(states.len(), 1);
        #[cfg(feature = "editor")]
        {
            // The fake makes no view: no editor, and opening one fails cleanly.
            assert!(!live::has_editor(tag));
            assert!(live::open_editor(tag).is_err());
            assert!(!live::editor_open(tag));
        }
        drop(gain);
        assert!(live::running().iter().all(|r| r.tag != tag));
    }

    #[test]
    fn a_restart_request_reactivates_the_component() {
        use crate::live;
        use vst3::Steinberg::Vst::{IComponentHandlerTrait, RestartFlags_};
        let desc = described().remove(1);
        let p = processor(fake::factory(), &desc, leak_info(&desc), 48_000.0, 0x5714).unwrap();
        unsafe {
            // Parameter value changes need no restart; a latency change does.
            p.handler()
                .restartComponent(RestartFlags_::kParamValuesChanged);
            assert!(!p
                .handler()
                .restart
                .load(std::sync::atomic::Ordering::Relaxed));
            p.handler().restartComponent(RestartFlags_::kLatencyChanged);
        }
        let mut gain: Box<dyn Effect> = Box::new(Vst3Effect(p));
        live::idle();
        let (mut l, mut r) = (vec![0.5; 64], vec![0.5; 64]);
        gain.process(&mut l, &mut r);
        assert!(l.iter().all(|s| *s == 0.5), "parked: untouched");
        live::idle();
        gain.set_param("10", 1.0);
        gain.process(&mut l, &mut r);
        assert!(
            l.iter().all(|s| (*s - 1.0).abs() < 1e-6),
            "processing again after the restart: {}",
            l[0]
        );
        assert_eq!(gain.latency(), 32);
    }

    #[test]
    fn bad_class_ids_fail_cleanly() {
        let mut desc = described().remove(0);
        desc.id = "00".repeat(16);
        let info = leak_info(&desc);
        let e = instrument_from(fake::factory(), &desc, info, 48_000.0, 0)
            .err()
            .unwrap();
        assert!(e.contains("could not create"), "{e}");
        desc.id = "nope".into();
        assert!(instrument_from(fake::factory(), &desc, info, 48_000.0, 0).is_err());
    }
}
