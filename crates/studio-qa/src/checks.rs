//! The per-device measurements the tests hold to thresholds and the report tabulates.

use crate::measure::*;
use crate::render::*;
use crate::spectrum::to_db;
use studio_device::{DeviceInfo, Unit};

/// One instrument on the bench, at its defaults.
#[derive(Clone, Debug)]
pub struct InstrumentBench {
    pub kind: &'static str,
    pub category: &'static str,
    /// Off-grid (alias + noise) power of a held C7 (MIDI 96, 2093 Hz), dB re harmonics.
    pub alias_c7_db: f32,
    /// The same for C4 (MIDI 60): the noise baseline; aliasing is what C7 adds on top.
    pub alias_c4_db: f32,
    /// The same for C7 rendered at 192 kHz, where the same oscillators alias far less.
    pub alias_c7_192k_db: f32,
    /// The aliasing itself: off-grid power at 48 kHz minus that at 192 kHz (detune, chorus and
    /// noise are the same at both rates and cancel), dB re harmonics; -120 when none.
    pub aliasing_db: f32,
    /// Click on note-off with the shortest release, dB over the held note's own top end.
    pub release_click_db: f32,
    /// Click on note-on with the shortest attack.
    pub attack_click_db: f32,
    /// Click when a held voice is stolen by a new note (more notes than voices).
    pub steal_click_db: f32,
    /// Mean of a held chord, dBFS (-120 = none).
    pub dc_db: f32,
    pub correlation: f32,
    pub mono_loss_db: f32,
    /// RMS / peak of a velocity-0.8 C major chord held 1 s, dBFS.
    pub rms_db: f32,
    pub peak_db: f32,
    /// Amp attack and release: (param id, nominal s, measured s).
    pub attack: Option<(&'static str, f32, f32)>,
    pub release: Option<(&'static str, f32, f32)>,
}

pub const ATTACK_IDS: &[&str] = &[
    "amp_attack",
    "attack",
    "env_attack",
    "a",
    "vca_attack",
    "amp_a",
    "attack2",
];
pub const SUSTAIN_IDS: &[&str] = &[
    "amp_sustain",
    "sustain",
    "env_sustain",
    "s",
    "vca_sustain",
    "amp_s",
];
pub const RELEASE_IDS: &[&str] = &[
    "amp_release",
    "release",
    "env_release",
    "r",
    "vca_release",
    "amp_r",
    "release2",
];

fn segment(s: &Stereo, start: f32, n: usize, sr: f32) -> Vec<f32> {
    let a = (start * sr) as usize;
    s.mono()[a..a + n].to_vec()
}

fn alias_at(kind: &str, pitch: u8, sr: f32) -> f32 {
    let mut d = instrument(kind, sr);
    let n = (16_384.0 * sr / 48_000.0) as usize;
    let out = render_note(d.as_mut(), sr, pitch, 0.8, 0.3 + n as f32 / sr + 0.05, 0.0);
    let f0 = studio_device::midi_to_hz(pitch as f32);
    let seg = segment(&out, 0.3, n, sr);
    if rms(&seg) < 1e-5 {
        // Silent (a drum voice, a sample that does not reach that key): not measured.
        return f32::NAN;
    }
    off_grid_db(&seg, sr, f0)
}

/// Power difference of two dB figures (re the same reference), in dB; -120 when the first is
/// not above the second.
pub fn aliasing(at_48k: f32, at_192k: f32) -> f32 {
    if at_48k.is_nan() || at_192k.is_nan() {
        return f32::NAN;
    }
    let d = 10f64.powf(at_48k as f64 / 10.0) - 10f64.powf(at_192k as f64 / 10.0);
    if d <= 1e-12 {
        -120.0
    } else {
        (10.0 * d.log10()) as f32
    }
}

/// Sets a time parameter to its shortest, or to `target` seconds when given and in range.
fn set_time(
    d: &mut dyn studio_device::Instrument,
    p: &studio_device::ParamInfo,
    target: Option<f32>,
) -> Option<f32> {
    let v = match target {
        None => p.min,
        Some(t) => {
            let v = match p.unit {
                Unit::Ms => t * 1000.0,
                Unit::Seconds => t,
                _ => return None,
            };
            if v < p.min || v > p.max {
                return None;
            }
            v
        }
    };
    d.set_param(p.id, v);
    param_seconds(p.unit, v)
}

fn time_param(info: &DeviceInfo, ids: &[&str]) -> Option<&'static studio_device::ParamInfo> {
    find_param(info, ids).filter(|p| matches!(p.unit, Unit::Ms | Unit::Seconds))
}

/// Puts an instrument on the bench.
pub fn bench_instrument(kind: &'static str) -> InstrumentBench {
    let sr = crate::SR;
    let info = studio_synths::infos().find(|i| i.kind == kind).unwrap();
    let att = time_param(info, ATTACK_IDS);
    let rel = time_param(info, RELEASE_IDS);

    // Clicks: a low note (C2) whose own content above 8 kHz is small.
    let hp = 8000.0;
    let floor = 3e-4;
    let setup = crate::limits::CLICK_SETUP
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, s)| *s)
        .unwrap_or(&[]);
    let mut d = instrument(kind, sr);
    for (id, v) in setup {
        d.set_param(id, *v);
    }
    if let Some(p) = rel {
        set_time(d.as_mut(), p, None);
    }
    if let Some(p) = att {
        set_time(d.as_mut(), p, None);
    }
    let off_at = (0.6 * sr) as usize;
    let out = render_instrument(
        d.as_mut(),
        (0.9 * sr) as usize,
        &[(0, Event::On(36, 0.8)), (off_at, Event::Off(36))],
    );
    let m = out.mono();
    let steady = (0.3 * sr) as usize..off_at;
    let release_click_db = click_db(&m, sr, off_at, steady.clone(), hp, floor);
    let attack_click_db = click_db(&m, sr, 0, steady, hp, floor);

    // Voice steal: 17 overlapping held notes, a semitone apart in a low register.
    let mut d = instrument(kind, sr);
    for (id, v) in setup {
        d.set_param(id, *v);
    }
    let gap = (0.05 * sr) as usize;
    let mut ev: Vec<(usize, Event)> = (0..17)
        .map(|i| (i * gap, Event::On(36 + i as u8, 0.8)))
        .collect();
    ev.sort_by_key(|e| e.0);
    let total = 17 * gap + (0.2 * sr) as usize;
    let out = render_instrument(d.as_mut(), total, &ev);
    let m = out.mono();
    let mut steal_click_db = f32::MIN;
    for i in 1..17 {
        // Compare each new note's onset to the stretch just before it.
        let at = i * gap;
        let st = (at - gap / 2)..at;
        steal_click_db = steal_click_db.max(click_db(&m, sr, at, st, hp, floor));
    }

    // Level, DC and stereo: a C major chord.
    let mut d = instrument(kind, sr);
    let ev = [
        (0, Event::On(60, 0.8)),
        (0, Event::On(64, 0.8)),
        (0, Event::On(67, 0.8)),
    ];
    let out = render_instrument(d.as_mut(), sr as usize, &ev);
    let a = (0.2 * sr) as usize;
    let (l, r) = (&out.l[a..], &out.r[a..]);
    let dc = mean(l).abs().max(mean(r).abs());
    let mono = out.mono();

    // Envelope timing: attack set to 100 ms (time to 90 % of the peak), release to 300 ms
    // (time from note-off to -40 dB, which a true exponential "time constant" release reaches
    // at 4.6 τ and a linear one at 0.99 T).
    let env_setup = crate::limits::ENVELOPE_SETUP
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, s)| *s)
        .unwrap_or(&[]);
    let attack = att.and_then(|p| {
        let mut d = instrument(kind, sr);
        for (id, v) in env_setup {
            d.set_param(id, *v);
        }
        let nominal = set_time(d.as_mut(), p, Some(0.1))?;
        if let Some(s) = find_param(info, SUSTAIN_IDS) {
            d.set_param(s.id, s.max);
        }
        let out = render_note(d.as_mut(), sr, 60, 0.8, 0.8, 0.0);
        let env = envelope(&out.mono(), (0.004 * sr) as usize);
        // The held level: the median over 0.4-0.7 s, after the attack and any decay.
        let mut held: Vec<f32> = env[(0.4 * sr) as usize..(0.7 * sr) as usize].to_vec();
        held.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let top = held[held.len() / 2];
        let t = time_to(&env, 0, top, 0.9, sr)?;
        Some((p.id, nominal, t))
    });
    let release = rel.and_then(|p| {
        let mut d = instrument(kind, sr);
        for (id, v) in env_setup {
            d.set_param(id, *v);
        }
        let nominal = set_time(d.as_mut(), p, Some(0.3))?;
        let out = render_note(d.as_mut(), sr, 60, 0.8, 0.6, 2.4);
        let env = envelope(&out.mono(), (0.004 * sr) as usize);
        let off = (0.6 * sr) as usize;
        let lvl = env[off - (0.01 * sr) as usize];
        let t = time_below(&env, off, lvl, 0.01, sr)?;
        Some((p.id, nominal, t))
    });

    let alias_c7_db = alias_at(kind, 96, sr);
    let alias_c7_192k_db = alias_at(kind, 96, 192_000.0);
    InstrumentBench {
        kind,
        category: info.category,
        alias_c7_db,
        alias_c4_db: alias_at(kind, 60, sr),
        alias_c7_192k_db,
        aliasing_db: aliasing(alias_c7_db, alias_c7_192k_db),
        release_click_db,
        attack_click_db,
        steal_click_db,
        dc_db: to_db(dc).max(-120.0),
        correlation: correlation(l, r),
        mono_loss_db: mono_loss_db(l, r),
        rms_db: to_db(rms(&mono[a..])),
        peak_db: to_db(peak(&out.l).max(peak(&out.r))),
        attack,
        release,
    }
}

/// One effect on the bench, at its defaults.
#[derive(Clone, Debug)]
pub struct EffectBench {
    pub kind: &'static str,
    pub category: &'static str,
    /// Worst zipper/jump of any continuous parameter swept min → max in 64-sample automation
    /// steps over 300 ms, on a 110 Hz sine: the sweep's high-frequency peak over the larger of
    /// the two held ends', dB (see [`zipper_db`]). With the parameter it came from.
    pub zipper: Vec<(&'static str, f32)>,
    /// Output level of -18 dBFS RMS pink noise relative to the input, dB.
    pub gain_db: f32,
    /// Mean of the output for a 110 Hz sine in, dBFS.
    pub dc_db: f32,
    /// L/R correlation for mono noise in.
    pub correlation: f32,
    pub mono_loss_db: f32,
    /// For reverbs and delays: tail peakiness ([`ringing_db`]) of an impulse's tail 0.3-1.0 s.
    pub ringing_db: Option<f32>,
    /// Subnormal output samples in 6 s after an impulse without the flush-to-zero guard.
    pub subnormals: usize,
    /// For effects with nonlinear stages: aliasing of a 3.5 kHz sine at defaults and driven
    /// (drive parameters at half their range), dB re harmonics ([`crate::fx_alias`]).
    pub aliasing: Option<(f32, f32)>,
}

const ZIP_LEN: usize = 28_800;
const ZIP_SWEEP: std::ops::Range<usize> = 9_600..24_000;
const ZIP_FLOOR: f32 = 0.01;

fn second_difference_peak(x: &[f32]) -> f32 {
    x.windows(3)
        .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
        .fold(0.0, f32::max)
}

fn zip_render(kind: &str, p: &studio_device::ParamInfo, from: f32, to: f32) -> f32 {
    let sr = crate::SR;
    let mut fx = effect(kind, sr);
    fx.set_param(p.id, from);
    let input = sine(110.0, 0.25, ZIP_LEN, sr);
    let out = process_effect(fx.as_mut(), &input, BLOCK, |fx, pos| {
        if ZIP_SWEEP.contains(&pos) {
            let t = (pos - ZIP_SWEEP.start) as f32 / (ZIP_SWEEP.end - ZIP_SWEEP.start) as f32;
            fx.set_param(p.id, from + (to - from) * t);
        } else if pos >= ZIP_SWEEP.end {
            fx.set_param(p.id, to);
        }
    });
    let a = ZIP_SWEEP.start;
    let b = (ZIP_SWEEP.end + 480).min(ZIP_LEN);
    second_difference_peak(&out.l[a..b]).max(second_difference_peak(&out.r[a..b]))
}

fn zip_rest(kind: &str, p: &studio_device::ParamInfo, v: f32) -> f32 {
    let sr = crate::SR;
    let mut fx = effect(kind, sr);
    fx.set_param(p.id, v);
    let input = sine(110.0, 0.25, ZIP_LEN, sr);
    let out = process_effect(fx.as_mut(), &input, BLOCK, |_, _| {});
    let a = ZIP_SWEEP.start;
    second_difference_peak(&out.l[a..]).max(second_difference_peak(&out.r[a..]))
}

/// Zipper noise of one parameter: how much more high-frequency content (the output's second
/// difference) a sweep min → max makes than the effect held still at either end, in dB, with
/// an absolute floor of 0.01 so near-silent ends do not count tiny numbers as huge ratios.
pub fn zipper_db(kind: &str, p: &studio_device::ParamInfo) -> f32 {
    let sweep = zip_render(kind, p, p.min, p.max);
    let rest = zip_rest(kind, p, p.min).max(zip_rest(kind, p, p.max));
    20.0 * ((sweep + ZIP_FLOOR) / (rest + ZIP_FLOOR)).log10()
}

pub fn is_continuous(p: &studio_device::ParamInfo) -> bool {
    !matches!(p.unit, Unit::Choice | Unit::Toggle) && p.max > p.min
}

pub fn bench_effect(kind: &'static str) -> EffectBench {
    let sr = crate::SR;
    let info = studio_fx::REGISTRY
        .iter()
        .find(|(i, _)| i.kind == kind)
        .unwrap()
        .0;

    let zipper = info
        .params
        .iter()
        .filter(|p| is_continuous(p))
        .map(|p| (p.id, zipper_db(kind, p)))
        .collect();

    // Gain and stereo: mono noise at -18 dBFS RMS (uniform noise RMS = amp / sqrt 3).
    let n = 48_000;
    let amp = 10f32.powf(-18.0 / 20.0) * 3f32.sqrt();
    let mut input = pink(amp, n, 7);
    input.r = input.l.clone();
    let mut fx = effect(kind, sr);
    let out = process_effect(fx.as_mut(), &input, 256, |_, _| {});
    let a = n / 4;
    let gain_db = to_db(rms(&out.mono()[a..])) - to_db(rms(&input.l[a..]));
    let correlation = correlation(&out.l[a..], &out.r[a..]);
    let mono_loss_db = mono_loss_db(&out.l[a..], &out.r[a..]);

    let mut fx = effect(kind, sr);
    let out = process_effect(fx.as_mut(), &sine(120.0, 0.25, n, sr), 256, |_, _| {});
    let dc = mean(&out.l[a..]).abs().max(mean(&out.r[a..]).abs());

    let tails = info.category == "Reverb";
    let ringing_db = tails.then(|| {
        let mut fx = effect(kind, sr);
        let out = process_effect(fx.as_mut(), &impulse(48_000 + 16_384), 256, |_, _| {});
        let start = (0.3 * sr) as usize;
        ringing_db(
            &out.mono()[start..start + 32_768.min(out.len() - start).next_power_of_two() / 2],
            sr,
        )
    });

    // Denormals: the same impulse with flushing off, a long tail.
    let mut fx = effect(kind, sr);
    let mut imp = impulse(6 * 48_000);
    let mut sub = 0;
    for (l, r) in imp.l.chunks_mut(256).zip(imp.r.chunks_mut(256)) {
        fx.process(l, r);
        sub += subnormals(l) + subnormals(r);
    }

    let aliasing = crate::fx_alias::NONLINEAR
        .contains(&info.category)
        .then(|| crate::fx_alias::effect_aliasing(kind));
    EffectBench {
        kind,
        category: info.category,
        aliasing,
        zipper,
        gain_db,
        dc_db: to_db(dc).max(-120.0),
        correlation,
        mono_loss_db,
        ringing_db,
        subnormals: sub,
    }
}

impl EffectBench {
    /// The worst parameter's zipper figure, ignoring excused ones.
    pub fn worst_zipper(&self) -> Option<(&'static str, f32)> {
        self.zipper
            .iter()
            .filter(|(p, _)| crate::limits::zipper_exempt(self.kind, p).is_none())
            .copied()
            .fold(None, |m: Option<(&str, f32)>, z| match m {
                Some(m) if m.1 >= z.1 => Some(m),
                _ => Some(z),
            })
    }
}

/// A limit a device does not meet: which check, and the figures.
#[derive(Clone, Debug)]
pub struct Failure {
    pub kind: &'static str,
    pub check: &'static str,
    pub detail: String,
}

/// Every limit an instrument misses (excused checks are left out).
pub fn instrument_failures(b: &InstrumentBench) -> Vec<Failure> {
    use crate::limits::*;
    let mut f = Vec::new();
    let mut fail = |check: &'static str, detail: String| {
        f.push(Failure {
            kind: b.kind,
            check,
            detail,
        })
    };
    if exempt(ALIASING_EXEMPT, b.kind).is_none() && b.aliasing_db > MAX_ALIASING_DB {
        fail(
            "aliasing",
            format!("C7 aliasing {:.1} dB > {MAX_ALIASING_DB} dB", b.aliasing_db),
        );
    }
    if !click_exempt(b.kind, b.category) {
        for (check, v) in [
            ("release click", b.release_click_db),
            ("attack click", b.attack_click_db),
            ("steal click", b.steal_click_db),
        ] {
            if click_exempt_why(b.kind, check).is_none() && v > MAX_CLICK_DB {
                fail(check, format!("{v:.1} dB > {MAX_CLICK_DB} dB"));
            }
        }
    }
    if b.dc_db > MAX_DC_DB {
        fail("dc", format!("{:.1} dBFS > {MAX_DC_DB} dBFS", b.dc_db));
    }
    if b.correlation < MIN_CORRELATION || b.mono_loss_db < MIN_MONO_LOSS_DB {
        fail(
            "stereo",
            format!(
                "correlation {:.2}, mono sum {:.1} dB",
                b.correlation, b.mono_loss_db
            ),
        );
    }
    if exempt(ENVELOPE_EXEMPT, b.kind).is_none() {
        if let Some((id, nominal, t)) = b.attack {
            let r = t / nominal;
            if r < ATTACK_RATIO.0 || r > ATTACK_RATIO.1 {
                fail(
                    "attack time",
                    format!(
                        "`{id}` {:.0} ms reaches 90 % in {:.0} ms",
                        nominal * 1e3,
                        t * 1e3
                    ),
                );
            }
        }
        if let Some((id, nominal, t)) = b.release {
            let r = t / nominal;
            if r < RELEASE_RATIO.0 || r > RELEASE_RATIO.1 {
                fail(
                    "release time",
                    format!(
                        "`{id}` {:.0} ms reaches -40 dB in {:.0} ms",
                        nominal * 1e3,
                        t * 1e3
                    ),
                );
            }
        }
    }
    f
}

/// Every limit an effect misses (excused checks are left out).
pub fn effect_failures(b: &EffectBench) -> Vec<Failure> {
    use crate::limits::*;
    let mut f = Vec::new();
    let mut fail = |check: &'static str, detail: String| {
        f.push(Failure {
            kind: b.kind,
            check,
            detail,
        })
    };
    for (p, z) in &b.zipper {
        if zipper_exempt(b.kind, p).is_none() && *z > MAX_ZIPPER_DB {
            fail(
                "zipper",
                format!("`{p}` sweep {z:.1} dB > {MAX_ZIPPER_DB} dB"),
            );
        }
    }
    if exempt(GAIN_EXEMPT, b.kind).is_none()
        && !GAIN_EXEMPT_CATEGORIES.contains(&b.category)
        && b.gain_db.abs() > MAX_EFFECT_GAIN_DB
    {
        fail("gain", format!("{:+.1} dB at defaults", b.gain_db));
    }
    if b.dc_db > MAX_DC_DB {
        fail("dc", format!("{:.1} dBFS > {MAX_DC_DB} dBFS", b.dc_db));
    }
    if b.correlation < MIN_CORRELATION || b.mono_loss_db < MIN_MONO_LOSS_DB {
        fail(
            "stereo",
            format!(
                "correlation {:.2}, mono sum {:.1} dB",
                b.correlation, b.mono_loss_db
            ),
        );
    }
    if let (Some((a, d)), None) = (b.aliasing, exempt(FX_ALIASING_EXEMPT, b.kind)) {
        if a > MAX_FX_ALIASING_DB {
            fail(
                "aliasing",
                format!("3.5 kHz sine at defaults: {a:.1} dB > {MAX_FX_ALIASING_DB} dB"),
            );
        }
        if d > MAX_FX_ALIASING_DRIVEN_DB {
            fail(
                "driven aliasing",
                format!("3.5 kHz sine driven: {d:.1} dB > {MAX_FX_ALIASING_DRIVEN_DB} dB"),
            );
        }
    }
    if let Some(r) = b.ringing_db {
        if r > MAX_RINGING_DB {
            fail(
                "ringing",
                format!("tail peak {r:.1} dB over its neighbourhood"),
            );
        }
    }
    f
}

/// Whether a failure is a known, open defect (listed in [`crate::limits::OPEN`]).
pub fn is_open(f: &Failure) -> bool {
    crate::limits::OPEN
        .iter()
        .any(|(k, c)| *k == f.kind && *c == f.check)
}

/// Benches every built-in instrument, a few at a time on separate threads.
pub fn bench_instruments() -> Vec<InstrumentBench> {
    par_map(crate::render::instrument_kinds(), bench_instrument)
}

/// Benches every built-in effect, a few at a time on separate threads.
pub fn bench_effects() -> Vec<EffectBench> {
    par_map(crate::render::effect_kinds(), bench_effect)
}

fn par_map<T: Send>(kinds: Vec<&'static str>, f: fn(&'static str) -> T) -> Vec<T> {
    let threads = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .min(8);
    let chunk = kinds.len().div_ceil(threads).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = kinds
            .chunks(chunk)
            .map(|c| s.spawn(move || c.iter().map(|k| f(k)).collect::<Vec<_>>()))
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("bench thread panicked"))
            .collect()
    })
}

/// Splits failures into (new, open) and lists open entries that no longer fail.
/// The checks the instrument and effect benches make (other suites own the rest of OPEN).
pub const BENCH_CHECKS: &[&str] = &[
    "aliasing",
    "driven aliasing",
    "release click",
    "attack click",
    "steal click",
    "dc",
    "stereo",
    "attack time",
    "release time",
    "zipper",
    "gain",
    "ringing",
];

pub fn triage(
    failures: &[Failure],
    kinds: &[&str],
) -> (
    Vec<Failure>,
    Vec<Failure>,
    Vec<(&'static str, &'static str)>,
) {
    let (open, new): (Vec<_>, Vec<_>) = failures.iter().cloned().partition(is_open);
    let stale = crate::limits::OPEN
        .iter()
        .filter(|(k, c)| {
            kinds.contains(k)
                && BENCH_CHECKS.contains(c)
                && !failures.iter().any(|f| f.kind == *k && f.check == *c)
        })
        .copied()
        .collect();
    (new, open, stale)
}
