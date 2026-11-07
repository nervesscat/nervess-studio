//! Offline rendering of devices for measurement.

use studio_device::{DeviceInfo, Effect, Instrument, Unit};
use studio_dsp::FlushDenormals;

/// Automation granularity: the engine applies parameter changes once per block of this size.
pub const BLOCK: usize = 64;

/// A stereo buffer.
#[derive(Clone, Default)]
pub struct Stereo {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

impl Stereo {
    pub fn silence(n: usize) -> Self {
        Self {
            l: vec![0.0; n],
            r: vec![0.0; n],
        }
    }
    pub fn len(&self) -> usize {
        self.l.len()
    }
    pub fn is_empty(&self) -> bool {
        self.l.is_empty()
    }
    /// (L + R) / 2.
    pub fn mono(&self) -> Vec<f32> {
        self.l
            .iter()
            .zip(&self.r)
            .map(|(a, b)| 0.5 * (a + b))
            .collect()
    }
}

/// Something that happens at a sample position while rendering an instrument.
#[derive(Clone, Copy, Debug)]
pub enum Event {
    On(u8, f32),
    Off(u8),
    Param(&'static str, f32),
}

/// Every built-in instrument kind that makes sound: an external instrument (category
/// "External") plays hardware over MIDI and has nothing to measure here.
pub fn instrument_kinds() -> Vec<&'static str> {
    studio_synths::infos()
        .filter(|i| i.category != "External")
        .map(|i| i.kind)
        .collect()
}

/// Every built-in effect kind.
pub fn effect_kinds() -> Vec<&'static str> {
    studio_fx::REGISTRY.iter().map(|(i, _)| i.kind).collect()
}

pub fn instrument(kind: &str, sr: f32) -> Box<dyn Instrument> {
    studio_synths::create(kind, sr).unwrap_or_else(|| panic!("no instrument {kind}"))
}

pub fn effect(kind: &str, sr: f32) -> Box<dyn Effect> {
    studio_fx::REGISTRY
        .iter()
        .find(|(i, _)| i.kind == kind)
        .map(|(_, make)| make(sr))
        .unwrap_or_else(|| panic!("no effect {kind}"))
}

/// Renders `frames` of an instrument, applying `events` (sorted by position) at their sample.
/// Parameter events land on the next [`BLOCK`] boundary at or after their position, as
/// automation does in the engine; notes land on their exact sample.
pub fn render_instrument(
    d: &mut dyn Instrument,
    frames: usize,
    events: &[(usize, Event)],
) -> Stereo {
    let _ftz = FlushDenormals::new();
    let mut out = Stereo::silence(frames);
    let mut ev = 0;
    let mut pos = 0;
    while pos < frames {
        while ev < events.len() && events[ev].0 <= pos {
            apply(d, events[ev].1);
            ev += 1;
        }
        let mut end = (pos + BLOCK).min(frames);
        if ev < events.len() && events[ev].0 < end && !matches!(events[ev].1, Event::Param(..)) {
            end = events[ev].0;
        }
        d.render(&mut out.l[pos..end], &mut out.r[pos..end]);
        pos = end;
    }
    out
}

fn apply(d: &mut dyn Instrument, e: Event) {
    match e {
        Event::On(p, v) => d.note_on(p, v),
        Event::Off(p) => d.note_off(p),
        Event::Param(id, v) => d.set_param(id, v),
    }
}

/// One note: on at 0, off after `hold` seconds, then `tail` seconds more.
pub fn render_note(
    d: &mut dyn Instrument,
    sr: f32,
    pitch: u8,
    vel: f32,
    hold: f32,
    tail: f32,
) -> Stereo {
    let on = (hold * sr) as usize;
    let n = on + (tail * sr) as usize;
    render_instrument(d, n, &[(0, Event::On(pitch, vel)), (on, Event::Off(pitch))])
}

/// Runs `input` through an effect in blocks of `block`, calling `before` with the block's start
/// sample before each block (to move parameters).
pub fn process_effect(
    fx: &mut dyn Effect,
    input: &Stereo,
    block: usize,
    mut before: impl FnMut(&mut dyn Effect, usize),
) -> Stereo {
    let _ftz = FlushDenormals::new();
    let mut out = input.clone();
    let mut pos = 0;
    while pos < out.len() {
        let end = (pos + block).min(out.len());
        before(fx, pos);
        fx.process(&mut out.l[pos..end], &mut out.r[pos..end]);
        pos = end;
    }
    out
}

/// A sine of `hz` at `amp`, the same in both channels.
pub fn sine(hz: f32, amp: f32, frames: usize, sr: f32) -> Stereo {
    let l: Vec<f32> = (0..frames)
        .map(|i| {
            // In f64: an f32 phase loses precision over a second and reads as noise.
            let ph = (hz as f64 * i as f64 / sr as f64).fract();
            amp * (std::f64::consts::TAU * ph).sin() as f32
        })
        .collect();
    Stereo { r: l.clone(), l }
}

/// A unit impulse at sample 0 in both channels.
pub fn impulse(frames: usize) -> Stereo {
    let mut s = Stereo::silence(frames);
    s.l[0] = 1.0;
    s.r[0] = 1.0;
    s
}

/// Deterministic white noise (xorshift), uniform in ±`amp`, independent per channel.
pub fn noise(amp: f32, frames: usize, seed: u32) -> Stereo {
    let mut s = seed.max(1);
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s as f32 / u32::MAX as f32) * 2.0 - 1.0
    };
    let l = (0..frames).map(|_| amp * next()).collect();
    let r = (0..frames).map(|_| amp * next()).collect();
    Stereo { l, r }
}

/// The first parameter whose id is one of `ids` (in order of preference).
pub fn find_param(info: &DeviceInfo, ids: &[&str]) -> Option<&'static studio_device::ParamInfo> {
    ids.iter()
        .find_map(|id| info.params.iter().find(|p| p.id == *id))
}

/// A parameter's value converted to seconds, if it is a time.
pub fn param_seconds(unit: Unit, v: f32) -> Option<f32> {
    match unit {
        Unit::Ms => Some(v / 1000.0),
        Unit::Seconds => Some(v),
        _ => None,
    }
}

/// Deterministic pink noise (Paul Kellet's filter on [`noise`]), scaled to the RMS of uniform
/// noise of `amp`, independent per channel.
pub fn pink(amp: f32, frames: usize, seed: u32) -> Stereo {
    let w = noise(1.0, frames, seed);
    let shape = |x: &[f32]| -> Vec<f32> {
        let (mut b0, mut b1, mut b2, mut b3, mut b4, mut b5, mut b6) =
            (0f32, 0f32, 0f32, 0f32, 0f32, 0f32, 0f32);
        let y: Vec<f32> = x
            .iter()
            .map(|&v| {
                b0 = 0.99886 * b0 + v * 0.0555179;
                b1 = 0.99332 * b1 + v * 0.0750759;
                b2 = 0.96900 * b2 + v * 0.1538520;
                b3 = 0.86650 * b3 + v * 0.3104856;
                b4 = 0.55000 * b4 + v * 0.5329522;
                b5 = -0.7616 * b5 - v * 0.0168980;
                let o = b0 + b1 + b2 + b3 + b4 + b5 + b6 + v * 0.5362;
                b6 = v * 0.115926;
                o
            })
            .collect();
        let r = crate::measure::rms(&y).max(1e-9);
        let target = amp / 3f32.sqrt();
        y.into_iter().map(|v| v * target / r).collect()
    };
    Stereo {
        l: shape(&w.l),
        r: shape(&w.r),
    }
}
