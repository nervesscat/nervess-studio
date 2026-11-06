//! Tape stop: the sound of pulling the plug on a tape machine or holding a turntable, and of
//! letting it spin back up. Automate Stop: switched on, the playback speed falls to nothing
//! over Stop Time (pitch and tempo dragging down together, darker as it slows) and the
//! output fades out at the very end; switched off, the machine starts again from the live
//! signal, speeding up over Start Time, then hands back to the untouched input with a short
//! crossfade. With Stop off and nothing happening, the input passes untouched.
//!
//! The input is always written to a ring buffer; while stopping or starting the output is
//! read from it at the current speed. The buffer is sized in `new` for the longest stop and
//! start, so nothing allocates on the audio thread.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::OnePole;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.tape_stop",
    name: "Tape Stop",
    role: DeviceRole::Effect,
    category: "Glitch",
    description: "Tape stop and vinyl brake: automate Stop to drag the pitch down to silence \
                  over the stop time, and back off to spin up again. Tape, vinyl or power-cut \
                  curves, darkening as it slows.",
    params: &[
        ParamInfo::new("stop", "Stop", 0.0, 1.0, 0.0, Unit::Toggle),
        ParamInfo::new("stop_time", "Stop Time", 50.0, 4_000.0, 800.0, Unit::Ms),
        ParamInfo::new("start_time", "Start Time", 0.0, 2_000.0, 300.0, Unit::Ms),
        ParamInfo::choice("curve", "Curve", &["Tape", "Vinyl", "Power Cut"], 0),
        ParamInfo::new("darken", "Darken", 0.0, 1.0, 0.6, Unit::Normal),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Tape Stop",
        tags: &["tape", "classic", "transition"],
        params: &[],
    },
    Preset {
        name: "Quick Brake",
        tags: &["fast", "brake", "drop"],
        params: &[("stop_time", 250.0), ("start_time", 120.0)],
    },
    Preset {
        name: "Long Wind-Down",
        tags: &["slow", "outro", "ending"],
        params: &[
            ("stop_time", 3_000.0),
            ("start_time", 800.0),
            ("darken", 0.8),
        ],
    },
    Preset {
        name: "Vinyl Brake",
        tags: &["vinyl", "dj", "turntable"],
        params: &[("curve", 1.0), ("stop_time", 600.0), ("start_time", 400.0)],
    },
    Preset {
        name: "Power Cut",
        tags: &["power", "dramatic", "drop"],
        params: &[("curve", 2.0), ("stop_time", 1_200.0), ("start_time", 0.0)],
    },
    Preset {
        name: "Spin-Up Rewind",
        tags: &["spin up", "dj", "transition"],
        params: &[
            ("stop_time", 400.0),
            ("start_time", 1_500.0),
            ("curve", 1.0),
        ],
    },
    Preset {
        name: "Bright Stop",
        tags: &["clean", "bright"],
        params: &[("darken", 0.0), ("stop_time", 900.0)],
    },
    Preset {
        name: "Instant Return",
        tags: &["stutter", "glitch", "fast"],
        params: &[("stop_time", 150.0), ("start_time", 0.0), ("curve", 2.0)],
    },
];

const MAX_STOP_S: f32 = 4.0;
const MAX_START_S: f32 = 2.0;
/// Fade at the bottom of a stop, the top of a start and the hand-back to the live input.
const FADE_MS: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Running,
    Stopping,
    Stopped,
    Starting,
    /// Back at full speed, crossfading from the buffer to the live input.
    Returning,
}

pub struct TapeStop {
    sr: f32,
    stop: bool,
    stop_time: f32,
    start_time: f32,
    curve: usize,
    darken: f32,
    state: State,
    /// Progress through the current stop, start or return, 0..1.
    t: f32,
    buf: [Vec<f32>; 2],
    mask: usize,
    /// Samples written so far, and the read position in the same count (fractional).
    written: u64,
    read: f64,
    tone: [OnePole; 2],
}

impl TapeStop {
    pub fn new(sample_rate: f32) -> Self {
        let len = ((MAX_STOP_S + MAX_START_S + 1.0) * sample_rate) as usize;
        let size = len.next_power_of_two();
        Self {
            sr: sample_rate,
            stop: false,
            stop_time: 800.0,
            start_time: 300.0,
            curve: 0,
            darken: 0.6,
            state: State::Running,
            t: 0.0,
            buf: [vec![0.0; size], vec![0.0; size]],
            mask: size - 1,
            written: 0,
            read: 0.0,
            tone: [
                OnePole::new(20_000.0, sample_rate),
                OnePole::new(20_000.0, sample_rate),
            ],
        }
    }

    /// Playback speed at `t` (0..1) of a stop.
    fn stop_speed(&self, t: f32) -> f32 {
        let u = 1.0 - t;
        match self.curve {
            // A tape's capstan slows evenly.
            0 => u,
            // A platter under the hand: quick at first, then gently to rest.
            1 => u * u,
            // The motor coasts on its own inertia, then gives out.
            _ => (1.0 - t * t).max(0.0),
        }
    }

    #[inline]
    fn at(&self, ch: usize, pos: f64) -> f32 {
        let i = pos.floor();
        let frac = (pos - i) as f32;
        let i = i as i64;
        let a = self.buf[ch][(i as usize) & self.mask];
        let b = self.buf[ch][((i + 1) as usize) & self.mask];
        a + (b - a) * frac
    }
}

impl Effect for TapeStop {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "stop" => self.stop = value >= 0.5,
            "stop_time" => self.stop_time = value.clamp(50.0, 4_000.0),
            "start_time" => self.start_time = value.clamp(0.0, 2_000.0),
            "curve" => self.curve = value.round().clamp(0.0, 2.0) as usize,
            "darken" => self.darken = value.clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let ms = self.sr * 0.001;
        let fade = FADE_MS * ms;
        // A start of 0 ms still takes a few, so it does not click back in.
        let start = self.start_time.max(5.0) * ms;
        let fade_in = fade.min(start);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let w = (self.written as usize) & self.mask;
            self.buf[0][w] = *l;
            self.buf[1][w] = *r;
            self.written += 1;
            let live = self.written as f64 - 1.0;

            match self.state {
                State::Running | State::Returning if self.stop => {
                    self.state = State::Stopping;
                    self.t = 0.0;
                    self.read = live - 1.0;
                }
                State::Stopping | State::Stopped if !self.stop => {
                    self.state = State::Starting;
                    self.t = 0.0;
                    self.read = live - 1.0;
                }
                State::Starting if self.stop => {
                    self.state = State::Stopping;
                    self.t = 0.0;
                }
                _ => {}
            }

            // (speed, level of the tape, how much of the output is the tape)
            let (speed, gain, wet) = match self.state {
                State::Running => (1.0, 1.0, 0.0),
                State::Stopping => {
                    self.t = (self.t + 1.0 / (self.stop_time * ms)).min(1.0);
                    let left_samples = (1.0 - self.t) * self.stop_time * ms;
                    if self.t >= 1.0 {
                        self.state = State::Stopped;
                    }
                    (self.stop_speed(self.t), (left_samples / fade).min(1.0), 1.0)
                }
                State::Stopped => (0.0, 0.0, 1.0),
                State::Starting => {
                    self.t = (self.t + 1.0 / start).min(1.0);
                    let speed = self.t * self.t * (3.0 - 2.0 * self.t);
                    let gain = (self.t * start / fade_in).min(1.0);
                    if self.t >= 1.0 {
                        self.state = State::Returning;
                        self.t = 0.0;
                    }
                    (speed, gain, 1.0)
                }
                State::Returning => {
                    self.t = (self.t + 1.0 / fade).min(1.0);
                    if self.t >= 1.0 {
                        self.state = State::Running;
                    }
                    (1.0, 1.0, 1.0 - self.t)
                }
            };

            if wet > 0.0 {
                self.read = (self.read + speed as f64).min(live);
            } else {
                self.read = live;
            }
            // Slower is darker: the cutoff follows the speed. The filters run all the time,
            // so they are warm when a stop begins.
            let cutoff = 20_000.0 * (1.0 - self.darken + self.darken * speed).max(0.02);
            let pos = self.read;
            for (k, x) in [&mut *l, &mut *r].into_iter().enumerate() {
                self.tone[k].set(cutoff, self.sr);
                let y = self.tone[k].lowpass(self.at(k, pos)) * gain;
                if wet > 0.0 {
                    *x += (y - *x) * wet;
                }
            }
        }
    }

    fn reset(&mut self) {
        // Only samples written since the reset are ever read, but for the one just before the
        // first: clear that rather than the whole buffer.
        let last = self.mask;
        for b in &mut self.buf {
            b[last] = 0.0;
        }
        for f in &mut self.tone {
            f.reset();
        }
        self.written = 0;
        self.read = 0.0;
        self.t = 0.0;
        self.state = if self.stop {
            State::Stopped
        } else {
            State::Running
        };
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(n: usize, hz: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 * hz * studio_dsp::TAU / SR).sin() * 0.5)
            .collect()
    }

    fn run(t: &mut TapeStop, x: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            t.process(a, b);
        }
        l
    }

    fn crossings(x: &[f32]) -> usize {
        x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn running_passes_the_input_untouched() {
        let mut t = TapeStop::new(SR);
        let x = sine(9_600, 440.0);
        assert_eq!(run(&mut t, &x), x);
    }

    #[test]
    fn stop_drags_the_pitch_down_to_silence_and_start_comes_back() {
        let mut t = TapeStop::new(SR);
        t.set_param("stop_time", 500.0);
        t.set_param("start_time", 200.0);
        t.set_param("darken", 0.0);
        run(&mut t, &sine(4_800, 440.0));
        t.set_param("stop", 1.0);
        let x = sine(48_000, 440.0);
        let y = run(&mut t, &x);
        // The first 100 ms of the stop turns faster than the next 100 ms...
        let (a, b) = (crossings(&y[..4_800]), crossings(&y[9_600..14_400]));
        assert!(a > b + 5, "{a} then {b}");
        // ...and after the stop time it is silent.
        assert!(peak(&y[24_500..]) < 1e-4, "{}", peak(&y[24_500..]));
        assert_eq!(t.state, State::Stopped);
        // Back on: after the start and the hand-back it is the input again.
        t.set_param("stop", 0.0);
        let y = run(&mut t, &x);
        assert!(
            peak(&y[..240]) < 0.1,
            "start begins quiet: {}",
            peak(&y[..240])
        );
        assert_eq!(t.state, State::Running);
        assert_eq!(&y[14_400..], &x[14_400..]);
    }

    #[test]
    fn every_curve_and_preset_stays_bounded() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
            let mut t = TapeStop::new(SR);
            for (id, v) in p.params {
                t.set_param(id, *v);
            }
            let x = sine(24_000, 220.0);
            assert_eq!(run(&mut t, &x), x, "{} is not transparent", p.name);
            t.set_param("stop", 1.0);
            let y = run(&mut t, &sine(240_000, 220.0));
            assert!(y.iter().all(|v| v.is_finite() && v.abs() <= 0.5 + 1e-3));
            assert!(peak(&y[200_000..]) < 1e-4, "{} never stopped", p.name);
            t.set_param("stop", 0.0);
            let y = run(&mut t, &sine(96_000, 220.0));
            assert!(y.iter().all(|v| v.is_finite() && v.abs() <= 0.5 + 1e-3));
            assert_eq!(t.state, State::Running, "{}", p.name);
        }
    }
}
