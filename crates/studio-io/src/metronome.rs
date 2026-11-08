//! The metronome click, rendered on the audio thread inside the engine's live hook.
//!
//! Settings arrive through atomics ([`ClickControl`]), so changing them never touches the audio
//! thread's memory: the click clicks on every beat while the transport runs (or only while
//! recording), always during a count-in, accents the first beat of each bar, and goes to the
//! master or to a cue pair of outputs.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU8, Ordering::Relaxed};
use std::sync::Arc;
use studio_core::{ClickOutput, ClickSound, Metronome};
use studio_engine::BlockInfo;

#[derive(Debug)]
struct Shared {
    enabled: AtomicBool,
    gain: AtomicU32,
    accent: AtomicBool,
    sound: AtomicU8,
    /// First cue channel, or -1 for the master.
    cue: AtomicI32,
    only_while_recording: AtomicBool,
    recording: AtomicBool,
}

/// The control side of a click: cheap to clone, safe from any thread.
#[derive(Debug, Clone)]
pub struct ClickControl(Arc<Shared>);

impl Default for ClickControl {
    fn default() -> Self {
        let c = Self(Arc::new(Shared {
            enabled: AtomicBool::new(false),
            gain: AtomicU32::new(0),
            accent: AtomicBool::new(true),
            sound: AtomicU8::new(0),
            cue: AtomicI32::new(-1),
            only_while_recording: AtomicBool::new(false),
            recording: AtomicBool::new(false),
        }));
        c.set(&Metronome::default());
        c
    }
}

impl ClickControl {
    /// Follows the project's metronome settings.
    pub fn set(&self, m: &Metronome) {
        let s = &self.0;
        s.enabled.store(m.enabled, Relaxed);
        let db = if m.volume_db.is_finite() {
            m.volume_db.clamp(-60.0, 6.0)
        } else {
            -6.0
        };
        s.gain.store(10f32.powf(db / 20.0).to_bits(), Relaxed);
        s.accent.store(m.accent, Relaxed);
        s.sound.store(
            match m.sound {
                ClickSound::Click => 0,
                ClickSound::Beep => 1,
                ClickSound::Wood => 2,
            },
            Relaxed,
        );
        s.cue.store(
            match m.output {
                ClickOutput::Master => -1,
                ClickOutput::Cue { first } => first as i32,
            },
            Relaxed,
        );
        s.only_while_recording
            .store(m.only_while_recording, Relaxed);
    }

    /// Whether a recording is running (for "only while recording").
    pub fn set_recording(&self, on: bool) {
        self.0.recording.store(on, Relaxed);
    }

    pub fn cue_channel(&self) -> Option<usize> {
        usize::try_from(self.0.cue.load(Relaxed)).ok()
    }

    /// Makes the audio-thread side.
    pub fn click(&self, sample_rate: f32) -> Click {
        Click {
            control: self.clone(),
            sample_rate,
            phase: 0.0,
            freq: 1000.0,
            env: 0.0,
            decay: 0.0,
            amp: 0.0,
            sound: 0,
            noise: 0x1234_5678,
            hp: 0.0,
            bp: [0.0; 2],
        }
    }
}

/// The audio-thread click voice. Never allocates.
pub struct Click {
    control: ClickControl,
    sample_rate: f32,
    phase: f32,
    freq: f32,
    env: f32,
    decay: f32,
    amp: f32,
    sound: u8,
    noise: u32,
    hp: f32,
    bp: [f32; 2],
}

impl Click {
    fn trigger(&mut self, accent: bool) {
        let s = &self.control.0;
        self.sound = s.sound.load(Relaxed);
        let gain = f32::from_bits(s.gain.load(Relaxed));
        let (freq, ms) = match (self.sound, accent) {
            (1, false) => (1000.0, 45.0),
            (1, true) => (1500.0, 45.0),
            (2, false) => (800.0, 30.0),
            (2, true) => (1250.0, 30.0),
            (_, false) => (2500.0, 12.0),
            (_, true) => (4000.0, 14.0),
        };
        self.freq = freq;
        self.phase = 0.0;
        self.env = 1.0;
        self.amp = gain * if accent { 1.0 } else { 0.6 };
        // Down to -60 dB over `ms`.
        self.decay = (-6.9 / (ms * 0.001 * self.sample_rate)).exp();
        self.bp = [0.0; 2];
    }

    fn sample(&mut self) -> f32 {
        if self.env < 1e-4 {
            return 0.0;
        }
        let tau = std::f32::consts::TAU;
        let out = match self.sound {
            // Sine blip.
            1 => (self.phase * tau).sin(),
            // Woodblock: a sine with a fast pitch drop and a second partial.
            2 => (self.phase * tau).sin() * 0.7 + (self.phase * tau * 2.76).sin() * 0.3 * self.env,
            // Filtered noise tick.
            _ => {
                self.noise ^= self.noise << 13;
                self.noise ^= self.noise >> 17;
                self.noise ^= self.noise << 5;
                let n = self.noise as f32 / u32::MAX as f32 * 2.0 - 1.0;
                // Two-pole resonator at `freq` for a tick with some body.
                let w = tau * self.freq / self.sample_rate;
                let r = 0.97f32;
                let y = n * (1.0 - r) * 4.0 + 2.0 * r * w.cos() * self.bp[0] - r * r * self.bp[1];
                self.bp[1] = self.bp[0];
                self.bp[0] = y;
                let hp = y - self.hp;
                self.hp = y;
                hp * 2.0
            }
        };
        let drop = if self.sound == 2 {
            0.6 + 0.4 * self.env
        } else {
            1.0
        };
        self.phase = (self.phase + self.freq * drop / self.sample_rate).fract();
        let s = out * self.env * self.amp;
        self.env *= self.decay;
        s
    }

    /// Whether the click sounds in this block.
    fn active(&self, info: &BlockInfo) -> bool {
        let s = &self.control.0;
        if info.counting_in {
            return true;
        }
        info.playing
            && s.enabled.load(Relaxed)
            && (!s.only_while_recording.load(Relaxed) || s.recording.load(Relaxed))
    }

    /// Adds the click for this block to `left`/`right`.
    pub fn process(&mut self, info: &BlockInfo, left: &mut [f32], right: &mut [f32]) {
        let active = self.active(info);
        let accent = self.control.0.accent.load(Relaxed);
        let bpb = if info.beats_per_bar > 0.0 {
            info.beats_per_bar
        } else {
            4.0
        };
        for i in 0..info.frames.min(left.len()).min(right.len()) {
            if active && info.beats_per_frame > 0.0 {
                // A beat boundary in (at, next] (nudged so one exactly on a sample counts there,
                // once).
                let at = info.position_beats + i as f64 * info.beats_per_frame - 1e-9;
                let next = info.position_beats + (i + 1) as f64 * info.beats_per_frame - 1e-9;
                let (k, k2) = (at.floor(), next.floor());
                if k2 > k {
                    let in_bar = k2.rem_euclid(bpb);
                    let first = in_bar < 1e-6 || (bpb - in_bar) < 1e-6;
                    self.trigger(accent && first);
                }
            }
            let s = self.sample();
            left[i] += s;
            right[i] += s;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(position: f64, playing: bool, counting_in: bool) -> BlockInfo {
        BlockInfo {
            sample_rate: 48_000.0,
            frames: 256,
            playing,
            counting_in,
            position_beats: position,
            beats_per_frame: 2.0 / 48_000.0,
            tempo_bpm: 120.0,
            beats_per_bar: 4.0,
        }
    }

    /// Runs `seconds` from `start`; returns the peak of each beat's first 20 ms.
    fn run(c: &mut Click, start: f64, seconds: f64, playing: bool, count: bool) -> Vec<f32> {
        let mut peaks: Vec<f32> = Vec::new();
        let mut pos = start;
        let blocks = (seconds * 48_000.0 / 256.0) as usize;
        let (mut l, mut r) = (vec![0f32; 256], vec![0f32; 256]);
        for _ in 0..blocks {
            l.fill(0.0);
            r.fill(0.0);
            let i = info(pos, playing, count);
            c.process(&i, &mut l, &mut r);
            for (k, x) in l.iter().enumerate() {
                let beat_pos = pos + k as f64 * i.beats_per_frame;
                let frac = beat_pos - beat_pos.floor();
                if frac < 0.04 {
                    let b = beat_pos.floor() - start.floor();
                    let idx = b as usize;
                    if peaks.len() <= idx {
                        peaks.resize(idx + 1, 0.0);
                    }
                    peaks[idx] = peaks[idx].max(x.abs());
                }
                assert!(x.is_finite() && x.abs() <= 2.0);
            }
            pos += 256.0 * i.beats_per_frame;
        }
        peaks
    }

    #[test]
    fn clicks_on_every_beat_louder_on_the_bar_and_only_when_asked() {
        for sound in [ClickSound::Click, ClickSound::Beep, ClickSound::Wood] {
            let ctl = ClickControl::default();
            ctl.set(&Metronome {
                enabled: true,
                volume_db: 0.0,
                sound,
                ..Metronome::default()
            });
            let mut c = ctl.click(48_000.0);
            let peaks = run(&mut c, 0.0, 2.4, true, false);
            assert!(peaks.len() >= 4, "{sound:?} {peaks:?}");
            assert!(peaks[..4].iter().all(|p| *p > 0.05), "{sound:?} {peaks:?}");
            assert!(peaks[0] > peaks[1] * 1.2, "accent {sound:?} {peaks:?}");
        }
        let ctl = ClickControl::default();
        let mut c = ctl.click(48_000.0);
        assert!(
            run(&mut c, 0.0, 1.0, true, false).iter().all(|p| *p == 0.0),
            "disabled"
        );
        assert!(
            run(&mut c, -4.0, 1.0, true, true).iter().any(|p| *p > 0.05),
            "count-in clicks anyway"
        );
        ctl.set(&Metronome {
            enabled: true,
            only_while_recording: true,
            ..Metronome::default()
        });
        assert!(run(&mut c, 0.0, 1.0, true, false).iter().all(|p| *p == 0.0));
        ctl.set_recording(true);
        assert!(run(&mut c, 0.0, 1.0, true, false).iter().any(|p| *p > 0.01));
        assert!(
            run(&mut c, 0.0, 1.0, false, false)
                .iter()
                .all(|p| *p == 0.0),
            "stopped"
        );
        ctl.set(&Metronome {
            output: ClickOutput::Cue { first: 2 },
            ..Metronome::default()
        });
        assert_eq!(ctl.cue_channel(), Some(2));
    }
}
