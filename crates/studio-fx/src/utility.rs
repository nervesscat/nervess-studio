//! Channel utility: gain, balance, stereo width (mid/side), mono and bass mono, per-side
//! phase invert, L/R swap and DC block. Gain, balance and width changes are smoothed.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{OnePole, Smoother, Svf};

/// Gain at or below this is silence.
const GAIN_OFF_DB: f32 = -60.0;
const SMOOTH_MS: f32 = 10.0;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.utility",
    name: "Utility",
    role: DeviceRole::Effect,
    category: "Utility",
    description:
        "Gain, balance, stereo width, mono and bass mono, phase invert, L/R swap and DC block.",
    params: &[
        ParamInfo::new("gain", "Gain", GAIN_OFF_DB, 24.0, 0.0, Unit::Db).group("Level"),
        ParamInfo::new("pan", "Balance", -1.0, 1.0, 0.0, Unit::Generic).group("Level"),
        ParamInfo::new("width", "Width", 0.0, 2.0, 1.0, Unit::Normal).group("Stereo"),
        ParamInfo::new("mono", "Mono", 0.0, 1.0, 0.0, Unit::Toggle).group("Stereo"),
        ParamInfo::new("bass_mono", "Bass Mono", 0.0, 500.0, 0.0, Unit::Hz).group("Stereo"),
        ParamInfo::new("swap", "Swap L/R", 0.0, 1.0, 0.0, Unit::Toggle).group("Stereo"),
        ParamInfo::new("invert_l", "Invert L", 0.0, 1.0, 0.0, Unit::Toggle).group("Phase"),
        ParamInfo::new("invert_r", "Invert R", 0.0, 1.0, 0.0, Unit::Toggle).group("Phase"),
        ParamInfo::new("dc_block", "DC Block", 0.0, 1.0, 0.0, Unit::Toggle).group("Phase"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Mono Check",
        tags: &["mono check", "mix", "reference"],
        params: &[("mono", 1.0)],
    },
    Preset {
        name: "Wide",
        tags: &["wide", "stereo", "pad"],
        params: &[("width", 1.5)],
    },
    Preset {
        name: "Narrow",
        tags: &["narrow", "stereo", "focus"],
        params: &[("width", 0.6)],
    },
    Preset {
        name: "Bass Mono 120 Hz",
        tags: &["master", "bass", "club", "mono"],
        params: &[("bass_mono", 120.0), ("dc_block", 1.0)],
    },
    Preset {
        name: "Headroom -6 dB",
        tags: &["gain", "gain staging", "headroom"],
        params: &[("gain", -6.0)],
    },
    Preset {
        name: "Polarity Flip",
        tags: &["phase", "polarity", "drums"],
        params: &[("invert_l", 1.0), ("invert_r", 1.0)],
    },
    Preset {
        name: "Swap Sides",
        tags: &["stereo", "swap", "fix"],
        params: &[("swap", 1.0)],
    },
    Preset {
        name: "Master Safety",
        tags: &["master", "dc", "mono", "clean"],
        params: &[("dc_block", 1.0), ("bass_mono", 80.0)],
    },
];

pub struct Utility {
    sr: f32,
    gain: f32,
    pan: f32,
    width: f32,
    mono: bool,
    bass_mono: f32,
    swap: bool,
    invert: [bool; 2],
    dc_block: bool,
    gain_l: Smoother,
    gain_r: Smoother,
    width_s: Smoother,
    side_low: Svf,
    dc: [OnePole; 2],
}

impl Utility {
    pub fn new(sample_rate: f32) -> Self {
        let mut u = Self {
            sr: sample_rate,
            gain: 1.0,
            pan: 0.0,
            width: 1.0,
            mono: false,
            bass_mono: 0.0,
            swap: false,
            invert: [false; 2],
            dc_block: false,
            gain_l: Smoother::new(1.0, SMOOTH_MS, sample_rate),
            gain_r: Smoother::new(1.0, SMOOTH_MS, sample_rate),
            width_s: Smoother::new(1.0, SMOOTH_MS, sample_rate),
            side_low: Svf::default(),
            dc: [
                OnePole::new(5.0, sample_rate),
                OnePole::new(5.0, sample_rate),
            ],
        };
        u.update();
        u.snap();
        u
    }

    fn update(&mut self) {
        let sign = |inv: bool| if inv { -1.0 } else { 1.0 };
        // Balance: the far side stays at unity, the near side fades.
        let bl = (1.0 - self.pan).min(1.0);
        let br = (1.0 + self.pan).min(1.0);
        self.gain_l.target = self.gain * bl * sign(self.invert[0]);
        self.gain_r.target = self.gain * br * sign(self.invert[1]);
        self.width_s.target = if self.mono { 0.0 } else { self.width };
        // About Butterworth (k = sqrt 2).
        self.side_low.set(self.bass_mono.max(10.0), 0.296, self.sr);
    }

    fn snap(&mut self) {
        self.gain_l.snap();
        self.gain_r.snap();
        self.width_s.snap();
    }
}

impl Effect for Utility {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let on = value >= 0.5;
        match id {
            "gain" => {
                self.gain = if value <= GAIN_OFF_DB {
                    0.0
                } else {
                    db_to_gain(value.min(24.0))
                }
            }
            "pan" => self.pan = value.clamp(-1.0, 1.0),
            "width" => self.width = value.clamp(0.0, 2.0),
            "mono" => self.mono = on,
            "bass_mono" => self.bass_mono = value.clamp(0.0, 500.0),
            "swap" => self.swap = on,
            "invert_l" => self.invert[0] = on,
            "invert_r" => self.invert[1] = on,
            "dc_block" => self.dc_block = on,
            _ => return,
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let bass_mono = self.bass_mono > 0.0;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (mut a, mut b) = if self.swap { (*r, *l) } else { (*l, *r) };
            if self.dc_block {
                a = self.dc[0].highpass(a);
                b = self.dc[1].highpass(b);
            }
            let mid = 0.5 * (a + b);
            let mut side = 0.5 * (a - b);
            if bass_mono {
                side -= self.side_low.process(side).low;
            }
            side *= self.width_s.next();
            *l = (mid + side) * self.gain_l.next();
            *r = (mid - side) * self.gain_r.next();
        }
    }

    fn reset(&mut self) {
        self.side_low.reset();
        self.dc.iter_mut().for_each(OnePole::reset);
        self.snap();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn run(u: &mut Utility, l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (l.to_vec(), r.to_vec());
        u.reset();
        u.process(&mut l, &mut r);
        (l, r)
    }

    #[test]
    fn mono_width_phase_and_dc() {
        let n = 4800;
        let l: Vec<f32> = (0..n).map(|i| (i as f32 * 0.05).sin()).collect();
        let r: Vec<f32> = (0..n).map(|i| (i as f32 * 0.031).cos() * 0.7).collect();

        let mut u = Utility::new(SR);
        let (ol, or) = run(&mut u, &l, &r);
        assert!(
            ol.iter().zip(&l).all(|(a, b)| (a - b).abs() < 1e-6),
            "unity"
        );
        assert!(or.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-6));

        u.set_param("mono", 1.0);
        let (ol, or) = run(&mut u, &l, &r);
        assert!(ol.iter().zip(&or).all(|(a, b)| (a - b).abs() < 1e-6));
        u.set_param("mono", 0.0);
        u.set_param("width", 0.0);
        let (ol, or) = run(&mut u, &l, &r);
        assert!(ol.iter().zip(&or).all(|(a, b)| (a - b).abs() < 1e-6));
        u.set_param("width", 1.0);

        u.set_param("invert_l", 1.0);
        let (ol, or) = run(&mut u, &l, &r);
        assert!(ol.iter().zip(&l).all(|(a, b)| (a + b).abs() < 1e-6));
        assert!(or.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-6));
        u.set_param("invert_l", 0.0);

        u.set_param("dc_block", 1.0);
        let dc = vec![0.5; 48_000];
        let (ol, _) = run(&mut u, &dc, &dc);
        assert!(ol[47_000..].iter().all(|x| x.abs() < 1e-3));
    }

    #[test]
    fn presets_use_real_params_in_range() {
        assert!((6..=12).contains(&PRESETS.len()));
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!((info.min..=info.max).contains(v), "{} {id}", p.name);
            }
        }
    }
}
