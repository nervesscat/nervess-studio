//! Photocell phaser in the manner of the Shin-ei Uni-Vibe (1968): a lamp, lit by a slow
//! oscillator, shines on four light-dependent resistors, each setting one phase-shift stage
//! with a very different capacitor. The stages sweep unevenly, the lamp lights faster than it
//! fades and the cells answer it logarithmically, so the throb is lopsided and liquid instead
//! of the even swoosh of an OTA phaser. Chorus mixes the stages with the dry signal (moving
//! notches); Vibrato is the stages alone (pitch wobble). The speed is a pedal: changes glide
//! over Ramp, like rocking the original's expression pedal.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::saturate::tanh_fast;
use studio_dsp::{Allpass1, Lfo, LfoShape, Smoother};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.univibe",
    name: "Uni-Vibe",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Uni-Vibe-style photocell phaser: lamp-and-LDR sweep of four uneven stages, \
                  lopsided throb, Chorus or Vibrato, speed pedal ramp, transistor preamp drive.",
    params: &[
        ParamInfo::choice("mode", "Mode", &["Chorus", "Vibrato"], 0),
        ParamInfo::new("speed", "Speed", 0.3, 12.0, 3.0, Unit::Hz),
        ParamInfo::new("intensity", "Intensity", 0.0, 1.0, 0.7, Unit::Normal),
        ParamInfo::new("ramp", "Ramp", 0.0, 4.0, 0.8, Unit::Seconds).group("Pedal"),
        ParamInfo::new("drive", "Drive", 0.0, 1.0, 0.2, Unit::Normal).group("Preamp"),
        ParamInfo::new("spread", "Stereo Spread", 0.0, 1.0, 0.0, Unit::Normal),
        ParamInfo::new("volume", "Volume", -12.0, 12.0, 0.0, Unit::Db),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Machine Gun Throb",
        tags: &["guitar", "60s", "classic", "throb"],
        params: &[("speed", 4.0), ("intensity", 0.8), ("drive", 0.35)],
    },
    Preset {
        name: "Slow Liquid",
        tags: &["guitar", "slow", "psychedelic"],
        params: &[("speed", 0.8), ("intensity", 0.9), ("drive", 0.25)],
    },
    Preset {
        name: "Leslie-ish Fast",
        tags: &["organ", "fast", "rotary"],
        params: &[("speed", 7.5), ("intensity", 0.6), ("ramp", 2.0)],
    },
    Preset {
        name: "Vibrato Warble",
        tags: &["vibrato", "guitar", "wobbly"],
        params: &[("mode", 1.0), ("speed", 5.0), ("intensity", 0.7)],
    },
    Preset {
        name: "Seasick Vibrato",
        tags: &["vibrato", "slow", "lofi", "extreme"],
        params: &[
            ("mode", 1.0),
            ("speed", 1.5),
            ("intensity", 1.0),
            ("drive", 0.4),
        ],
    },
    Preset {
        name: "Gentle Keys",
        tags: &["keys", "rhodes", "subtle"],
        params: &[
            ("speed", 2.0),
            ("intensity", 0.4),
            ("drive", 0.0),
            ("spread", 0.3),
        ],
    },
    Preset {
        name: "Wide Swirl",
        tags: &["stereo", "wide", "pad"],
        params: &[("speed", 1.2), ("intensity", 0.85), ("spread", 0.5)],
    },
    Preset {
        name: "Fuzz Front",
        tags: &["guitar", "drive", "dirty", "70s"],
        params: &[
            ("speed", 3.5),
            ("intensity", 0.75),
            ("drive", 0.9),
            ("volume", -4.0),
        ],
    },
];

/// The phase-shift capacitors, in farads: the stages land octaves apart.
const CAPS: [f32; 4] = [15e-9, 220e-9, 470e-12, 4.7e-9];
/// LDR resistance with the lamp full on, and the dark resistance it rises to.
const R_BRIGHT: f32 = 4_000.0;
const R_DARK: f32 = 250_000.0;
/// How the cell's resistance falls with light (R ∝ light^-γ).
const GAMMA: f32 = 0.8;
/// Lamp filament warm-up and cool-down.
const LAMP_ON_MS: f32 = 12.0;
const LAMP_OFF_MS: f32 = 45.0;
/// Coefficients are recomputed every this many samples.
const CONTROL_EVERY: usize = 8;
/// Preamp drive at full Drive.
const MAX_DRIVE_DB: f32 = 20.0;
/// Headroom at Drive 0: a full-scale input stays close to linear.
const HEADROOM: f32 = 0.35;

struct Channel {
    stages: [Allpass1; 4],
    lamp: f32,
}

impl Channel {
    fn new() -> Self {
        Self {
            stages: Default::default(),
            lamp: 0.0,
        }
    }
}

pub struct UniVibe {
    sr: f32,
    vibrato: bool,
    intensity: f32,
    spread: f32,
    ramp_s: f32,
    speed: Smoother,
    drive: Smoother,
    volume: Smoother,
    lfo: Lfo,
    lamp_on: f32,
    lamp_off: f32,
    countdown: usize,
    ch: [Channel; 2],
}

impl UniVibe {
    pub fn new(sample_rate: f32) -> Self {
        let per_tick = |ms: f32| (-(CONTROL_EVERY as f32) / (ms * 0.001 * sample_rate)).exp();
        let mut u = Self {
            sr: sample_rate,
            vibrato: false,
            intensity: 0.7,
            spread: 0.0,
            ramp_s: 0.8,
            speed: Smoother::new(3.0, 800.0, sample_rate),
            drive: Smoother::new(db_to_gain(0.2 * MAX_DRIVE_DB), 20.0, sample_rate),
            volume: Smoother::new(1.0, 20.0, sample_rate),
            lfo: Lfo::new(LfoShape::Sine),
            lamp_on: per_tick(LAMP_ON_MS),
            lamp_off: per_tick(LAMP_OFF_MS),
            countdown: 0,
            ch: [Channel::new(), Channel::new()],
        };
        u.reset();
        u
    }

    fn set_ramp(&mut self, s: f32) {
        self.ramp_s = s.clamp(0.0, 4.0);
        // Smoother's time is to ~63%; a third of the ramp gets ~95% of the way there.
        let target = self.speed.target;
        let value = self.speed.value;
        self.speed = Smoother::new(value, (self.ramp_s * 1_000.0 / 3.0).max(1.0), self.sr);
        self.speed.target = target;
    }

    /// Light (0..1) the lamp is driven to for an oscillator value (-1..1).
    #[inline]
    fn lamp_drive(&self, osc: f32) -> f32 {
        // Intensity sets the swing; the lamp never goes fully dark, and its glow rises with
        // the square of the drive current.
        let swing = 0.5 + 0.5 * osc;
        let i = 0.25 + 0.75 * self.intensity;
        let u = 1.0 - i + i * swing;
        u * u
    }

    /// Steps the lamps and sets every stage from the light on its cell.
    fn update_coefs(&mut self) {
        let offsets = [0.0, self.spread * 0.5];
        let (on, off) = (self.lamp_on, self.lamp_off);
        let targets = offsets.map(|o| self.lamp_drive(self.lfo.value_at(o)));
        for (c, target) in self.ch.iter_mut().zip(targets) {
            let a = if target > c.lamp { on } else { off };
            c.lamp = target + (c.lamp - target) * a;
            let r = (R_BRIGHT * c.lamp.max(1e-4).powf(-GAMMA)).min(R_DARK);
            for (s, cap) in c.stages.iter_mut().zip(CAPS) {
                s.set(1.0 / (std::f32::consts::TAU * r * cap), self.sr);
            }
        }
    }

    #[inline]
    fn preamp(x: f32, drive: f32) -> f32 {
        tanh_fast(x * drive * HEADROOM) / (drive * HEADROOM)
    }
}

impl Effect for UniVibe {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "mode" => self.vibrato = value >= 0.5,
            "speed" => self.speed.target = value.clamp(0.3, 12.0),
            "intensity" => self.intensity = value.clamp(0.0, 1.0),
            "ramp" => self.set_ramp(value),
            "drive" => self.drive.target = db_to_gain(value.clamp(0.0, 1.0) * MAX_DRIVE_DB),
            "spread" => self.spread = value.clamp(0.0, 1.0),
            "volume" => self.volume.target = db_to_gain(value.clamp(-12.0, 12.0)),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let speed = self.speed.next();
            if self.countdown == 0 {
                self.lfo.set_rate(speed, self.sr);
                self.update_coefs();
                self.countdown = CONTROL_EVERY;
            }
            self.countdown -= 1;
            self.lfo.advance();
            let drive = self.drive.next();
            let vol = self.volume.next();
            for (x, c) in [&mut *l, &mut *r].into_iter().zip(self.ch.iter_mut()) {
                let dry = Self::preamp(*x, drive);
                let mut y = dry;
                for s in &mut c.stages {
                    y = s.process(y);
                }
                let out = if self.vibrato { y } else { 0.5 * (dry + y) };
                *x = out * vol;
            }
        }
    }

    fn reset(&mut self) {
        self.speed.snap();
        self.drive.snap();
        self.volume.snap();
        self.lfo.set_phase(0.0);
        self.countdown = 0;
        let offsets = [0.0, self.spread * 0.5];
        for (c, off) in self.ch.iter_mut().zip(offsets) {
            for s in &mut c.stages {
                s.clear();
            }
            // Start each lamp where its oscillator has it, not dark.
            let swing = 0.5 + 0.5 * self.lfo.value_at(off);
            let i = 0.25 + 0.75 * self.intensity;
            let u = 1.0 - i + i * swing;
            c.lamp = u * u;
        }
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(n: usize, hz: f32, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 * hz * studio_dsp::TAU / SR).sin() * amp)
            .collect()
    }

    /// Peak level in each 10 ms window.
    fn envelope(x: &[f32]) -> Vec<f32> {
        x.chunks(480)
            .map(|c| c.iter().fold(0f32, |m, v| m.max(v.abs())))
            .collect()
    }

    fn run(u: &mut UniVibe, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        u.process(&mut l, &mut r);
        (l, r)
    }

    #[test]
    fn presets_in_range_and_sane() {
        for p in PRESETS {
            let mut u = UniVibe::new(SR);
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
                u.set_param(id, *v);
            }
            u.reset();
            let (l, r) = run(&mut u, &sine(24_000, 440.0, 0.9));
            let rms = (l.iter().map(|x| x * x).sum::<f32>() / 24e3).sqrt();
            // A chorus notch can sit right on the test tone, so only ask that it is heard.
            assert!(rms > 0.05, "{} is silent: {rms}", p.name);
            assert!(
                l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 2.0),
                "{}",
                p.name
            );
            // A dark cell on the 220 nF stage rings for tens of ms; give it 300 ms.
            let (l, r) = run(&mut u, &vec![0.0; 19_200]);
            let tail = l[14_400..]
                .iter()
                .chain(&r[14_400..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-4, "{} tail {tail}", p.name);
        }
    }

    #[test]
    fn chorus_throbs_and_vibrato_keeps_the_level() {
        let x = sine(48_000, 400.0, 0.3);
        let mut depth = |mode: f32| {
            let mut u = UniVibe::new(SR);
            u.set_param("mode", mode);
            u.set_param("intensity", 1.0);
            u.set_param("drive", 0.0);
            u.reset();
            let env = envelope(&run(&mut u, &x).0[4_800..]);
            let (lo, hi) = env
                .iter()
                .fold((f32::MAX, 0f32), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
            lo / hi
        };
        let chorus = depth(0.0);
        let vibrato = depth(1.0);
        assert!(chorus < 0.6, "chorus barely throbs: {chorus}");
        assert!(vibrato > 0.85, "vibrato changes the level: {vibrato}");
    }

    #[test]
    fn the_lamp_lights_faster_than_it_fades() {
        let mut u = UniVibe::new(SR);
        // Time (in control ticks) for the lamp to cover 90% of a step.
        let mut ticks = |from: f32, to: f32| {
            u.ch[0].lamp = from;
            let mut n = 0;
            while (u.ch[0].lamp - to).abs() > 0.1 * (to - from).abs() {
                let a = if to > u.ch[0].lamp {
                    u.lamp_on
                } else {
                    u.lamp_off
                };
                u.ch[0].lamp = to + (u.ch[0].lamp - to) * a;
                n += 1;
            }
            n
        };
        let up = ticks(0.1, 1.0);
        let down = ticks(1.0, 0.1);
        assert!(down > 2 * up, "up {up} down {down}");
    }

    #[test]
    fn speed_glides_over_the_ramp() {
        let mut u = UniVibe::new(SR);
        u.set_param("speed", 1.0);
        u.set_param("ramp", 1.0);
        u.reset();
        u.set_param("speed", 10.0);
        run(&mut u, &vec![0.0; 4_800]); // 100 ms into a 1 s ramp
        assert!(
            u.speed.value > 1.5 && u.speed.value < 6.0,
            "{}",
            u.speed.value
        );
        run(&mut u, &vec![0.0; 48_000]);
        assert!(u.speed.value > 9.5, "{}", u.speed.value);
        // No ramp: the speed jumps.
        u.set_param("ramp", 0.0);
        u.set_param("speed", 2.0);
        run(&mut u, &vec![0.0; 480]);
        assert!((u.speed.value - 2.0).abs() < 0.01, "{}", u.speed.value);
    }
}
