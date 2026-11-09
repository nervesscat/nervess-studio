//! Playing the studio's own instruments and effects offline: a tiny sequencer that feeds an
//! [`Instrument`] note events at exact frames, optional per-block automation, an effect chain,
//! and the finishing steps a library sample gets (tail trim, fades, peak level, loop folding).

use studio_device::{Effect, Instrument};

/// The rate the library is rendered at.
pub const RATE: u32 = 48_000;
/// The largest block handed to a device.
const BLOCK: usize = 128;

/// One note: start and length in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub at: f64,
    pub pitch: u8,
    pub vel: f32,
    pub len: f64,
}

impl Hit {
    pub fn new(at: f64, pitch: u8, vel: f32, len: f64) -> Self {
        Self {
            at,
            pitch,
            vel,
            len,
        }
    }
}

/// Stereo audio at [`RATE`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Audio {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Audio {
    pub fn silent(frames: usize) -> Self {
        Self {
            left: vec![0.0; frames],
            right: vec![0.0; frames],
        }
    }
    pub fn len(&self) -> usize {
        self.left.len()
    }
    pub fn is_empty(&self) -> bool {
        self.left.is_empty()
    }
    pub fn seconds(&self) -> f64 {
        self.len() as f64 / RATE as f64
    }
    pub fn peak(&self) -> f32 {
        self.left
            .iter()
            .chain(&self.right)
            .fold(0.0f32, |m, s| m.max(s.abs()))
    }
    /// Adds `other` in at `gain`, growing to fit.
    pub fn mix(&mut self, other: &Audio, gain: f32) {
        if other.len() > self.len() {
            self.left.resize(other.len(), 0.0);
            self.right.resize(other.len(), 0.0);
        }
        for i in 0..other.len() {
            self.left[i] += other.left[i] * gain;
            self.right[i] += other.right[i] * gain;
        }
    }
    pub fn reversed(mut self) -> Self {
        self.left.reverse();
        self.right.reverse();
        self
    }
    pub fn into_stereo(self) -> studio_engine::Stereo {
        studio_engine::Stereo {
            sample_rate: RATE,
            left: self.left,
            right: self.right,
        }
    }
}

/// An instrument of `kind` with the named factory preset applied (its defaults if the preset
/// is not there), at `bpm`.
pub fn instrument(kind: &str, preset: Option<&str>, bpm: f64) -> Option<Box<dyn Instrument>> {
    let mut inst = studio_synths::create(kind, RATE as f32)?;
    if let Some(p) = preset.and_then(|n| inst.presets().iter().find(|p| p.name == n)) {
        for (id, v) in p.params {
            inst.set_param(id, *v);
        }
    }
    inst.set_tempo(bpm as f32);
    Some(inst)
}

/// An effect of `kind` with `params` set, at `bpm`.
pub fn effect(kind: &str, params: &[(&str, f32)], bpm: f64) -> Option<Box<dyn Effect>> {
    let mut fx = studio_fx::create(kind, RATE as f32)?;
    for (id, v) in params {
        fx.set_param(id, *v);
    }
    fx.set_tempo(bpm as f32);
    Some(fx)
}

/// Plays `hits` on `inst` for `seconds`. `auto` runs before every block with the time in
/// seconds, to sweep parameters.
pub fn play(
    inst: &mut dyn Instrument,
    hits: &[Hit],
    seconds: f64,
    mut auto: impl FnMut(&mut dyn Instrument, f64),
) -> Audio {
    let frames = (seconds * RATE as f64).round().max(1.0) as usize;
    // (frame, on?, pitch, velocity), offs before ons at the same frame.
    let mut events: Vec<(usize, bool, u8, f32)> = Vec::with_capacity(hits.len() * 2);
    let at = |s: f64| (s.max(0.0) * RATE as f64).round() as usize;
    for h in hits {
        events.push((at(h.at), true, h.pitch, h.vel.clamp(0.0, 1.0)));
        events.push((at(h.at + h.len.max(0.001)), false, h.pitch, 0.0));
    }
    events.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut out = Audio::silent(frames);
    let mut next = 0;
    let mut pos = 0;
    while pos < frames {
        while next < events.len() && events[next].0 <= pos {
            let (_, on, pitch, vel) = events[next];
            if on {
                inst.note_on(pitch, vel);
            } else {
                inst.note_off(pitch);
            }
            next += 1;
        }
        auto(inst, pos as f64 / RATE as f64);
        let until = events.get(next).map_or(frames, |e| e.0.min(frames));
        let end = (pos + BLOCK).min(until.max(pos + 1)).min(frames);
        inst.render(&mut out.left[pos..end], &mut out.right[pos..end]);
        pos = end;
    }
    out
}

/// Runs `audio` through `chain` in order. `auto` runs before every block with the time in
/// seconds and the chain, to sweep effect parameters.
pub fn process(
    audio: &mut Audio,
    chain: &mut [Box<dyn Effect>],
    mut auto: impl FnMut(&mut [Box<dyn Effect>], f64),
) {
    let mut pos = 0;
    while pos < audio.len() {
        let end = (pos + BLOCK).min(audio.len());
        auto(chain, pos as f64 / RATE as f64);
        for fx in chain.iter_mut() {
            fx.process(&mut audio.left[pos..end], &mut audio.right[pos..end]);
        }
        pos = end;
    }
}

/// Cuts the tail once it stays below `-db` under the peak, then fades the last 5 ms.
pub fn trim_tail(audio: &mut Audio, db: f32) {
    let floor = audio.peak() * 10f32.powf(-db / 20.0);
    let last = (0..audio.len())
        .rev()
        .find(|&i| audio.left[i].abs() > floor || audio.right[i].abs() > floor)
        .map_or(0, |i| i + 1);
    let keep = (last + RATE as usize / 100).min(audio.len()).max(1);
    audio.left.truncate(keep);
    audio.right.truncate(keep);
    fade_out(audio, 0.005);
}

/// Fades the last `seconds` to silence.
pub fn fade_out(audio: &mut Audio, seconds: f64) {
    let n = ((seconds * RATE as f64) as usize).min(audio.len());
    let len = audio.len();
    for k in 0..n {
        let g = k as f32 / n as f32;
        audio.left[len - 1 - k] *= g;
        audio.right[len - 1 - k] *= g;
    }
}

/// Scales to a peak of `db` dBFS (silence stays silent).
pub fn normalize(audio: &mut Audio, db: f32) {
    let peak = audio.peak();
    if peak > 1e-6 {
        let g = 10f32.powf(db / 20.0) / peak;
        audio
            .left
            .iter_mut()
            .chain(audio.right.iter_mut())
            .for_each(|s| *s *= g);
    }
}

/// Makes a seamless loop of `frames`: whatever rang on past the end is added back at the start.
pub fn fold_loop(audio: &mut Audio, frames: usize) {
    if audio.len() < frames {
        audio.left.resize(frames, 0.0);
        audio.right.resize(frames, 0.0);
    }
    for i in frames..audio.len() {
        let j = i % frames;
        audio.left[j] += audio.left[i];
        audio.right[j] += audio.right[i];
    }
    audio.left.truncate(frames);
    audio.right.truncate(frames);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_notes_where_they_start() {
        let mut inst = instrument("synth.basic", None, 120.0).unwrap();
        let a = play(
            inst.as_mut(),
            &[Hit::new(0.25, 60, 0.9, 0.1)],
            0.5,
            |_, _| {},
        );
        assert_eq!(a.len(), 24_000);
        let first = a.left.iter().position(|s| s.abs() > 1e-4).unwrap();
        assert!((12_000..12_100).contains(&first), "{first}");
        assert!(a.peak() > 0.01);
    }

    #[test]
    fn folds_and_trims() {
        let mut a = Audio::silent(10);
        a.left[8] = 1.0;
        a.left[2] = 0.5;
        fold_loop(&mut a, 6);
        assert_eq!(a.len(), 6);
        assert_eq!(a.left[2], 1.5);
        let mut b = Audio::silent(RATE as usize);
        b.left[100] = 1.0;
        trim_tail(&mut b, 60.0);
        assert!(b.len() < 1000, "{}", b.len());
        normalize(&mut b, -6.0);
        assert!((b.peak() - 0.501).abs() < 0.01);
    }
}
