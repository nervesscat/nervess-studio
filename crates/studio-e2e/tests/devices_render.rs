//! Every registered instrument and effect renders cleanly: with its defaults, with every parameter
//! at its minimum and at its maximum, and with every preset. One second at 48 kHz each.
//!
//! What must hold:
//! - no NaN or infinity, and no denormals in the output. Devices run as the renderer runs them,
//!   under [`studio_dsp::FlushDenormals`], so this checks that guard holds too;
//! - no runaway level: peaks stay under [`SAFE_PEAK`] with defaults and presets, and under
//!   [`EXTREME_PEAK`] with any one parameter at an extreme (peaks over 1.0 are listed, not failed);
//! - instruments make sound with their defaults;
//! - effects fed silence stay (nearly) silent.
//!
//! The engine path is exercised too: each instrument on a track of a project rendered offline,
//! and each effect on that track's chain.
//!
//! Every problem is collected, and the test fails once at the end listing them all.

use std::sync::Mutex;
use studio_core::{Actor, Command, NoteSpec, Project, Session, Source, TrackKind};
use studio_device::{DeviceInfo, Effect, Instrument, ParamInfo, Preset};

const SR: f32 = 48_000.0;
const FRAMES: usize = 48_000;
/// Peak allowed with defaults and presets.
const SAFE_PEAK: f32 = 4.0;
/// Peak allowed with one parameter at an extreme.
const EXTREME_PEAK: f32 = 16.0;
/// Peak above which an effect fed only silence counts as making noise.
const SILENCE: f32 = 1e-4;

/// Effects that make sound of their own by design (tape hiss, vinyl crackle, BBD noise): they are
/// not required to stay silent on silence, only to stay finite and in range.
const NOISY: &[(&str, &str)] = &[
    ("fx.chorus", "BBD noise floor (the `noise` parameter)"),
    ("fx.console", "desk noise floor (the `noise` parameter)"),
    ("fx.lofi", "hiss, hum and crackle"),
    ("fx.tape", "tape hiss"),
    ("fx.tape_echo", "tape hiss (the `hiss` parameter)"),
];

/// Instruments that make no sound of their own: an external instrument plays hardware over
/// MIDI.
fn silent_by_design(kind: &str) -> bool {
    kind == "synth.external"
}

fn noisy(kind: &str) -> bool {
    NOISY.iter().any(|(k, _)| *k == kind)
}

/// Devices whose problems are known and not yet fixed, with why. Their failures are still printed
/// but do not fail the test.
const KNOWN_ISSUES: &[(&str, &str)] = &[];

/// One parameter setting to render with.
#[derive(Clone)]
enum Setup {
    Defaults,
    Param(&'static ParamInfo, bool),
    Preset(&'static Preset),
}

impl Setup {
    fn label(&self) -> String {
        match self {
            Setup::Defaults => "defaults".into(),
            Setup::Param(p, max) => {
                let (end, v) = if *max { ("max", p.max) } else { ("min", p.min) };
                format!("{}={v} ({end})", p.id)
            }
            Setup::Preset(p) => format!("preset {:?}", p.name),
        }
    }

    fn extreme(&self) -> bool {
        matches!(self, Setup::Param(..))
    }

    /// The (id, value) pairs to set.
    fn values(&self) -> Vec<(&'static str, f32)> {
        match self {
            Setup::Defaults => vec![],
            Setup::Param(p, max) => vec![(p.id, if *max { p.max } else { p.min })],
            Setup::Preset(p) => p.params.to_vec(),
        }
    }
}

fn setups(info: &'static DeviceInfo, presets: &'static [Preset]) -> Vec<Setup> {
    let mut s = vec![Setup::Defaults];
    for p in info.params {
        s.push(Setup::Param(p, false));
        s.push(Setup::Param(p, true));
    }
    s.extend(presets.iter().map(Setup::Preset));
    s
}

#[derive(Default)]
struct Report {
    failures: Mutex<Vec<String>>,
    hot: Mutex<Vec<String>>,
}

impl Report {
    fn fail(&self, s: String) {
        self.failures.lock().unwrap().push(s);
    }
}

/// What is wrong with a buffer, if anything; also its peak.
fn inspect(l: &[f32], r: &[f32]) -> (f32, Vec<String>) {
    let mut problems = Vec::new();
    let mut peak = 0f32;
    let (mut nonfinite, mut denormal) = (None, None);
    for (i, &x) in l.iter().chain(r).enumerate() {
        if !x.is_finite() {
            nonfinite.get_or_insert((i % l.len(), x));
        } else {
            peak = peak.max(x.abs());
            if x != 0.0 && x.abs() < f32::MIN_POSITIVE {
                denormal.get_or_insert((i % l.len(), x));
            }
        }
    }
    if let Some((i, x)) = nonfinite {
        problems.push(format!("non-finite sample {x} at frame {i}"));
    }
    if let Some((i, x)) = denormal {
        problems.push(format!("denormal {x:e} at frame {i}"));
    }
    (peak, problems)
}

fn check(report: &Report, device: &str, setup: &Setup, what: &str, l: &[f32], r: &[f32]) -> f32 {
    let (peak, problems) = inspect(l, r);
    let label = format!("{device} [{}] {what}", setup.label());
    for p in problems {
        report.fail(format!("{label}: {p}"));
    }
    let limit = if setup.extreme() {
        EXTREME_PEAK
    } else {
        SAFE_PEAK
    };
    if peak > limit {
        report.fail(format!("{label}: peak {peak:.2} > {limit}"));
    } else if peak > 1.0 {
        report
            .hot
            .lock()
            .unwrap()
            .push(format!("{label}: peak {peak:.2}"));
    }
    peak
}

// ---------------------------------------------------------------------------------------------
// Instruments

/// (frame, pitch, velocity): velocity 0 is a note-off.
const EVENTS: &[(usize, u8, f32)] = &[
    (0, 60, 0.8),
    (0, 64, 0.6),
    (0, 67, 1.0),
    (2_400, 36, 0.9), // kick, snare and hat on a drum map
    (2_400, 38, 0.7),
    (7_200, 42, 0.8),
    (4_800, 28, 0.5),  // a low note
    (9_600, 96, 0.9),  // a high note
    (14_400, 21, 1.0), // the lowest piano key, full velocity
    (19_200, 60, 0.0),
    (24_000, 64, 0.0),
    (24_000, 67, 0.0),
    (24_000, 28, 0.0),
    (24_000, 96, 0.0),
    (24_000, 21, 0.0),
    (24_000, 36, 0.0),
    (24_000, 38, 0.0),
    (24_000, 42, 0.0),
    (30_000, 108, 0.3), // a short, quiet top note
    (31_000, 108, 0.0),
];

/// Renders the note script in blocks of odd sizes, splitting at events like the engine does.
fn play(inst: &mut dyn Instrument) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; FRAMES];
    let mut r = vec![0.0; FRAMES];
    let mut pos = 0;
    let mut ev = EVENTS.iter().peekable();
    let blocks = [256usize, 128, 97, 256, 1];
    let mut b = 0;
    while pos < FRAMES {
        while let Some(&&(at, pitch, vel)) = ev.peek() {
            if at > pos {
                break;
            }
            if vel > 0.0 {
                inst.note_on(pitch, vel);
            } else {
                inst.note_off(pitch);
            }
            ev.next();
        }
        let next_event = ev.peek().map_or(FRAMES, |e| e.0);
        let n = blocks[b % blocks.len()]
            .min(FRAMES - pos)
            .min(next_event - pos);
        b += 1;
        inst.render(&mut l[pos..pos + n], &mut r[pos..pos + n]);
        pos += n;
    }
    (l, r)
}

fn render_instrument(
    report: &Report,
    info: &'static DeviceInfo,
    make: fn(f32) -> Box<dyn Instrument>,
) {
    // As the renderer does around every block.
    let _ftz = studio_dsp::FlushDenormals::new();
    let presets = make(SR).presets();
    for setup in setups(info, presets) {
        let mut inst = make(SR);
        for (id, v) in setup.values() {
            inst.set_param(id, v);
        }
        let (l, r) = play(inst.as_mut());
        let peak = check(report, info.kind, &setup, "notes", &l, &r);
        if matches!(setup, Setup::Defaults) && peak < 1e-3 && !silent_by_design(info.kind) {
            report.fail(format!("{} [defaults]: silent (peak {peak:e})", info.kind));
        }
        // All notes off, then a second of nothing: no stuck notes, and the output settles.
        inst.all_notes_off();
        let mut l = vec![0.0; FRAMES];
        let mut r = vec![0.0; FRAMES];
        for (cl, cr) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            inst.render(cl, cr);
        }
        // (Releases go up to 20 s, so the tail is not required to be silent yet.)
        check(report, info.kind, &setup, "after all notes off", &l, &r);
    }
}

// ---------------------------------------------------------------------------------------------
// Effects

/// A saw with a little detune for 0.3 s, a noise burst to 0.4 s, then silence.
fn test_signal() -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; FRAMES];
    let mut r = vec![0.0; FRAMES];
    let mut seed = 0x1234_5678u32;
    for i in 0..FRAMES {
        let t = i as f32 / SR;
        let (a, b) = if i < 14_400 {
            let saw = |f: f32| 2.0 * (t * f).fract() - 1.0;
            (0.5 * saw(110.0), 0.5 * saw(110.7))
        } else if i < 19_200 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let n = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
            (0.7 * n, -0.7 * n)
        } else {
            (0.0, 0.0)
        };
        l[i] = a;
        r[i] = b;
    }
    (l, r)
}

fn process(fx: &mut dyn Effect, l: &mut [f32], r: &mut [f32]) {
    let blocks = [256usize, 64, 255, 1, 256];
    let mut pos = 0;
    let mut b = 0;
    while pos < l.len() {
        let n = blocks[b % blocks.len()].min(l.len() - pos);
        b += 1;
        fx.process(&mut l[pos..pos + n], &mut r[pos..pos + n]);
        pos += n;
    }
}

fn render_effect(report: &Report, info: &'static DeviceInfo, make: fn(f32) -> Box<dyn Effect>) {
    let _ftz = studio_dsp::FlushDenormals::new();
    let presets = make(SR).presets();
    let (sig_l, sig_r) = test_signal();
    for setup in setups(info, presets) {
        let mut fx = make(SR);
        fx.set_tempo(120.0);
        for (id, v) in setup.values() {
            fx.set_param(id, v);
        }
        // Silence first: an effect that is not a generator settles to silence (a DC blocker may
        // thump once as it starts, so only the last 100 ms of half a second count).
        let mut l = vec![0.0; FRAMES / 2];
        let mut r = vec![0.0; FRAMES / 2];
        process(fx.as_mut(), &mut l, &mut r);
        check(report, info.kind, &setup, "on silence", &l, &r);
        let (peak, _) = inspect(&l[FRAMES / 2 - 4_800..], &r[FRAMES / 2 - 4_800..]);
        if peak > SILENCE && !noisy(info.kind) {
            report.fail(format!(
                "{} [{}]: makes sound from silence (peak {peak:e} after 0.4 s)",
                info.kind,
                setup.label()
            ));
        }
        // Then the test signal, and a reset in the middle of the tail.
        let (mut l, mut r) = (sig_l.clone(), sig_r.clone());
        process(fx.as_mut(), &mut l[..36_000], &mut r[..36_000]);
        fx.reset();
        process(fx.as_mut(), &mut l[36_000..], &mut r[36_000..]);
        check(report, info.kind, &setup, "saw + noise", &l, &r);
        let (tail, _) = inspect(&l[FRAMES - 4_800..], &r[FRAMES - 4_800..]);
        if tail > SILENCE && !noisy(info.kind) {
            report.fail(format!(
                "{} [{}]: still sounding after reset and silence (peak {tail:e} in the last 100 ms)",
                info.kind,
                setup.label()
            ));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The engine path: a project rendered offline.

fn project(instrument: &str, effect: Option<&str>) -> Project {
    let me = Actor::agent("devices_render");
    let mut s = Session::new(Project::default());
    let mut run = |c: Command| s.execute(&me, Source::Script, c).unwrap().created;
    let t = run(Command::AddTrack {
        name: "T".into(),
        kind: TrackKind::Instrument,
        color: None,
        index: None,
    })[0];
    run(Command::SetInstrument {
        track: t,
        kind: instrument.into(),
        name: None,
    });
    if let Some(kind) = effect {
        run(Command::AddEffect {
            track: Some(t),
            kind: kind.into(),
            name: None,
            index: None,
        });
    }
    let clip = run(Command::AddMidiClip {
        track: t,
        start: 0.0,
        length: 2.0,
        name: None,
    })[0];
    let note = |pitch, start, length, velocity| NoteSpec {
        pitch,
        start,
        length,
        velocity,
    };
    run(Command::AddNotes {
        clip,
        notes: vec![
            note(48, 0.0, 1.0, 0.9),
            note(55, 0.0, 1.0, 0.7),
            note(64, 0.5, 0.5, 0.5),
            note(84, 1.0, 0.25, 1.0),
            note(36, 1.25, 0.5, 0.6),
        ],
    });
    s.project().clone()
}

fn render_project(report: &Report, instrument: &str, effect: Option<&str>) {
    let p = project(instrument, effect);
    let audio = studio_engine::render(&p, SR as u32, 0.0, Some(1.0));
    let label = match effect {
        Some(e) => format!("engine: {instrument} -> {e}"),
        None => format!("engine: {instrument}"),
    };
    let (peak, problems) = inspect(&audio.left, &audio.right);
    for pr in problems {
        report.fail(format!("{label}: {pr}"));
    }
    if peak > SAFE_PEAK {
        report.fail(format!("{label}: peak {peak:.2} > {SAFE_PEAK}"));
    }
    if effect.is_none() && peak < 1e-3 && !silent_by_design(instrument) {
        report.fail(format!("{label}: silent (peak {peak:e})"));
    }
}

// ---------------------------------------------------------------------------------------------

fn finish(report: Report) {
    let hot = report.hot.into_inner().unwrap();
    if !hot.is_empty() {
        println!("Peaks over 1.0 (allowed, listed for reference):");
        for h in &hot {
            println!("  {h}");
        }
    }
    let mut failures = report.failures.into_inner().unwrap();
    failures.sort();
    let (known, real): (Vec<String>, Vec<String>) = failures.into_iter().partition(|f| {
        KNOWN_ISSUES
            .iter()
            .any(|(kind, _)| f.starts_with(&format!("{kind} ")) || f.contains(&format!(": {kind}")))
    });
    if !known.is_empty() {
        println!("Known issues (not failing the test):");
        for k in &known {
            println!("  {k}");
        }
    }
    assert!(
        real.is_empty(),
        "{} device problem(s):\n  {}",
        real.len(),
        real.join("\n  ")
    );
}

#[test]
fn every_instrument_renders_cleanly() {
    let report = Report::default();
    std::thread::scope(|s| {
        for chunk in studio_synths::REGISTRY.chunks(3) {
            let report = &report;
            s.spawn(move || {
                for (info, make) in chunk {
                    render_instrument(report, info, *make);
                }
            });
        }
    });
    finish(report);
}

#[test]
fn every_effect_renders_cleanly() {
    let report = Report::default();
    std::thread::scope(|s| {
        for chunk in studio_fx::REGISTRY.chunks(4) {
            let report = &report;
            s.spawn(move || {
                for (info, make) in chunk {
                    render_effect(report, info, *make);
                }
            });
        }
    });
    finish(report);
}

#[test]
fn every_device_renders_through_the_engine() {
    let report = Report::default();
    std::thread::scope(|s| {
        let report = &report;
        s.spawn(move || {
            for info in studio_synths::infos() {
                render_project(report, info.kind, None);
            }
        });
        s.spawn(move || {
            for info in studio_fx::infos() {
                render_project(report, "synth.basic", Some(info.kind));
            }
        });
    });
    finish(report);
}
