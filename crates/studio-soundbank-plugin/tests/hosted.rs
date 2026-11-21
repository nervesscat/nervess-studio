//! The soundbank plugin as a real shared library, loaded the way the studio loads any plugin:
//! as CLAP and as a VST3 bundle, scanned, instantiated, played and rendered. The library is
//! built here into its own target dir (the outer `cargo test` holds the lock on the shared one).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use studio_device::{DeviceRole, Instrument};
use studio_host::{clap, leak_info, vst3, PluginDesc};
use studio_soundbank::{Library, Licence, LinkRequest};
use studio_synths::sf2::tests_support::tiny_sf2;

/// The plugins read the library from `NERVESS_DATA_DIR`, a process-wide setting: one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// A data dir whose library links a generated SoundFont as `tiny`; the plugins read it.
fn data_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("sb-hosted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("tiny.sf2");
        std::fs::write(&f, tiny_sf2()).unwrap();
        Library::open(&d)
            .add_link(
                &f,
                LinkRequest {
                    name: Some("Tiny".into()),
                    licence: Some(Licence {
                        id: "CC0-1.0".into(),
                        name: "CC0".into(),
                        url: String::new(),
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        std::env::set_var("NERVESS_DATA_DIR", &d);
        d
    })
}

/// Builds the plugin once and returns its library; `NERVESS_TEST_SOUNDBANK_PLUGIN` names one
/// built already.
fn library_path() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        if let Some(prebuilt) = std::env::var_os("NERVESS_TEST_SOUNDBANK_PLUGIN") {
            return PathBuf::from(prebuilt);
        }
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| manifest.join("../../target"))
            .join("soundbank-plugin");
        let out = Command::new(env!("CARGO"))
            .current_dir(manifest)
            .args([
                "build",
                "-p",
                "studio-soundbank-plugin",
                "--message-format=json",
            ])
            .env("CARGO_TARGET_DIR", &target)
            .output()
            .expect("cargo runs");
        assert!(
            out.status.success(),
            "building the plugin failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|m| {
                m["reason"] == "compiler-artifact" && m["target"]["name"] == "nervess_soundbank"
            })
            .flat_map(|m| m["filenames"].as_array().cloned().unwrap_or_default())
            .filter_map(|f| f.as_str().map(PathBuf::from))
            .find(|f| {
                matches!(
                    f.extension().and_then(|e| e.to_str()),
                    Some("so" | "dylib" | "dll")
                )
            })
            .expect("the build names the plugin library")
    })
}

/// The same library laid out as a VST3 bundle (`Name.vst3/Contents/<arch>/Name.<ext>`).
fn vst3_bundle() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let lib = library_path();
        let bundle = std::env::temp_dir()
            .join(format!("sb-bundle-{}", std::process::id()))
            .join("Nervess Soundbank.vst3");
        let arch = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            "x86_64-linux"
        } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
            "aarch64-linux"
        } else if cfg!(windows) {
            "x86_64-win"
        } else {
            "MacOS"
        };
        let ext = lib.extension().unwrap().to_string_lossy().into_owned();
        let dest = bundle.join("Contents").join(arch);
        std::fs::create_dir_all(&dest).unwrap();
        let name = if cfg!(windows) {
            "Nervess Soundbank.vst3".to_string()
        } else {
            format!("Nervess Soundbank.{ext}")
        };
        std::fs::copy(lib, dest.join(name)).unwrap();
        bundle
    })
}

fn clap_desc() -> PluginDesc {
    data_dir();
    clap::describe(library_path())
        .expect("the plugin loads as CLAP")
        .into_iter()
        .next()
        .unwrap()
}

fn vst3_desc() -> PluginDesc {
    data_dir();
    vst3::describe(vst3_bundle())
        .expect("the plugin loads as VST3")
        .into_iter()
        .next()
        .unwrap()
}

fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0.0f32, |m, x| m.max(x.abs()))
}

/// Plays a chord for a second and a half at 48 kHz in 512-frame blocks, notes off after a second.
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

fn check_described(d: &PluginDesc, kind: &str) {
    assert_eq!(d.name, "Nervess Soundbank");
    assert_eq!(d.role, DeviceRole::Instrument);
    assert_eq!(d.category, "Sampler");
    assert_eq!(d.kind(), kind);
    let names: Vec<&str> = d.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(&names[..3], ["Bank", "Program", "Fetch"]);
    assert!(
        names.contains(&"Gain") && names.contains(&"Release"),
        "{names:?}"
    );
    // The whole multisampler's description is there, from its own.
    assert_eq!(
        d.params.len(),
        3 + studio_synths::multisampler::INFO.params.len()
    );
}

fn check_sound(make: impl Fn() -> Box<dyn Instrument>) {
    let mut a = make();
    let out = play(&mut a);
    let p = peak(&out);
    assert!(p > 0.02 && p < 1.0, "no silence, no clipping: peak {p}");
    assert!(out.iter().all(|x| x.is_finite()));
    // Notes off: it dies away.
    assert!(peak(&out[out.len() - 2048..]) < 0.02);
    // A second instance renders the same samples.
    let mut b = make();
    let again = play(&mut b);
    let first = out.iter().zip(&again).position(|(x, y)| x != y);
    assert!(
        first.is_none(),
        "differs at {first:?}: {:?} vs {:?} (peaks {} {})",
        first.map(|i| out[i]),
        first.map(|i| again[i]),
        peak(&out),
        peak(&again)
    );
}

#[test]
fn it_loads_as_clap_and_plays_the_linked_bank() {
    let _s = serial();
    let d = clap_desc();
    assert_eq!(d.id, "nervess.soundbank");
    check_described(&d, "clap:nervess.soundbank");
    // CLAP parameters keep their own ranges (VST3 hosts see them normalised).
    assert_eq!((d.params[0].min, d.params[0].max), (0.0, 128.0));
    check_sound(|| clap::instrument(&d, leak_info(&d), 48_000.0, 0).unwrap());
}

#[test]
fn it_loads_as_vst3_and_plays_the_linked_bank() {
    let _s = serial();
    let d = vst3_desc();
    check_described(&d, &format!("vst3:{}", d.id));
    check_sound(|| vst3::instrument(&d, leak_info(&d), 48_000.0, 0).unwrap());
}

/// A four-bar project with the plugin on a track, rendered offline through the studio's engine.
fn render_project(kind: &str, desc: &PluginDesc) -> studio_engine::Stereo {
    use studio_core::{Actor, Command, NoteSpec, Project, Session, Source, TrackKind};
    studio_host::set_plugins(vec![desc.clone()]);
    let mut s = Session::new(Project::default());
    let h = Actor::human();
    let track = s
        .execute(
            &h,
            Source::Api,
            Command::AddTrack {
                name: "Bank".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
    s.execute(
        &h,
        Source::Api,
        Command::SetInstrument {
            track,
            kind: kind.into(),
            name: None,
        },
    )
    .unwrap();
    let clip = s
        .execute(
            &h,
            Source::Api,
            Command::AddMidiClip {
                track,
                start: 0.0,
                length: 8.0,
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let notes = [
        (60, 0.0),
        (64, 1.0),
        (67, 2.0),
        (72, 3.0),
        (67, 4.0),
        (64, 5.0),
        (60, 6.0),
    ]
    .iter()
    .map(|&(pitch, start)| NoteSpec {
        pitch,
        start,
        length: 0.9,
        velocity: 0.7,
    })
    .collect();
    s.execute(&h, Source::Api, Command::AddNotes { clip, notes })
        .unwrap();
    let audio = studio_engine::render(s.project(), 48_000, 0.0, Some(5.0));
    studio_host::set_plugins(vec![]);
    audio
}

fn fingerprint(a: &studio_engine::Stereo) -> u64 {
    // FNV-1a over the sample bits.
    a.left
        .iter()
        .chain(&a.right)
        .fold(0xcbf29ce484222325u64, |h, x| {
            (h ^ x.to_bits() as u64).wrapping_mul(0x100000001b3)
        })
}

/// The ticket's measurement: a short project that uses the plugin renders sound (not silence),
/// does not clip, and renders the same every time.
#[test]
fn a_project_using_the_plugin_renders_audibly_and_repeatably() {
    let _s = serial();
    for (kind, desc) in [("clap", clap_desc()), ("vst3", vst3_desc())] {
        let kind = format!("{kind}:{}", desc.id);
        let a = render_project(&kind, &desc);
        let an = studio_engine::analysis::analyze(&a);
        eprintln!(
            "{kind}: peak {:.1} dB, rms {:.1} dB, clipped {}, lufs {:?}, hash {:016x}",
            an.peak_db,
            an.rms_db,
            an.clipped_samples,
            an.loudness_lufs,
            fingerprint(&a)
        );
        assert!(
            an.rms_db > -50.0,
            "{kind}: not silent (rms {} dB)",
            an.rms_db
        );
        assert!(
            an.peak_db < -0.5,
            "{kind}: no clipping (peak {} dB)",
            an.peak_db
        );
        assert_eq!(an.clipped_samples, 0);
        assert!(a.left.iter().chain(&a.right).all(|x| x.is_finite()));
        for _ in 0..2 {
            assert_eq!(
                fingerprint(&render_project(&kind, &desc)),
                fingerprint(&a),
                "{kind}: a render is repeatable"
            );
        }
    }
}
