//! Chorus/vibrato in the manner of the Boss CE-1 Chorus Ensemble (1976): a hefty transistor
//! preamp, then one bucket-brigade line swept by a triangle LFO. Chorus mode mixes it with the
//! dry signal and has a single Intensity knob that turns rate and depth up together; Vibrato
//! mode is the swept line alone, with its own Rate and Depth. In stereo the second output
//! carries the chorus inverted, the CE-1's wide spatial trick (mono sums back to dry).
//!
//! The preamp clips unevenly, so pushing Level thickens a guitar or a Rhodes with even
//! harmonics before any chorus is heard; it is compensated so the low-level gain stays unity.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::saturate::tanh_fast;
use studio_dsp::{Bbd, Lfo, LfoShape, OnePole, Smoother};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.ce1",
    name: "CE-1 Chorus",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "CE-1-style chorus ensemble: driven transistor preamp, one dark BBD line, \
                  Chorus with a single Intensity knob or Vibrato with Rate and Depth, \
                  mono or wide stereo outputs.",
    params: &[
        ParamInfo::choice("mode", "Mode", &["Chorus", "Vibrato"], 0),
        ParamInfo::new("level", "Level", 0.0, 1.0, 0.3, Unit::Normal).group("Preamp"),
        ParamInfo::new("intensity", "Intensity", 0.0, 1.0, 0.5, Unit::Normal).group("Chorus"),
        ParamInfo::new("rate", "Rate", 0.1, 10.0, 5.0, Unit::Hz).group("Vibrato"),
        ParamInfo::new("depth", "Depth", 0.0, 1.0, 0.5, Unit::Normal).group("Vibrato"),
        ParamInfo::choice("output", "Output", &["Mono", "Stereo"], 1),
        ParamInfo::new("volume", "Volume", -12.0, 12.0, 0.0, Unit::Db),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "CE-1 Classic",
        tags: &["classic", "guitar", "70s", "stereo"],
        params: &[],
    },
    Preset {
        name: "Slow Shimmer",
        tags: &["subtle", "clean", "guitar"],
        params: &[("intensity", 0.2), ("level", 0.2)],
    },
    Preset {
        name: "Deep Ensemble",
        tags: &["deep", "pad", "keys", "lush"],
        params: &[("intensity", 0.85), ("level", 0.35)],
    },
    Preset {
        name: "Pushed Rhodes",
        tags: &["rhodes", "keys", "drive", "warm"],
        params: &[("intensity", 0.45), ("level", 0.8), ("volume", -3.0)],
    },
    Preset {
        name: "Mono Thick",
        tags: &["mono", "bass", "thick"],
        params: &[("output", 0.0), ("intensity", 0.35), ("level", 0.5)],
    },
    Preset {
        name: "Gentle Vibrato",
        tags: &["vibrato", "vocal", "subtle"],
        params: &[("mode", 1.0), ("rate", 4.5), ("depth", 0.3), ("level", 0.2)],
    },
    Preset {
        name: "Warble Vibrato",
        tags: &["vibrato", "lofi", "wobbly"],
        params: &[("mode", 1.0), ("rate", 1.2), ("depth", 0.9), ("level", 0.5)],
    },
    Preset {
        name: "Fast Seasick",
        tags: &["vibrato", "extreme", "fast"],
        params: &[
            ("mode", 1.0),
            ("rate", 8.0),
            ("depth", 1.0),
            ("level", 0.7),
            ("volume", -2.0),
        ],
    },
];

const CENTRE_MS: f32 = 5.0;
const MAX_DELAY_MS: f32 = 10.0;
/// Longest vibrato sweep, either side of the centre.
const MAX_SWEEP_MS: f32 = 4.0;
// The sweep never reaches past the line's centre delay.
const _: () = assert!(MAX_SWEEP_MS < CENTRE_MS);
/// Vibrato's peak pitch deviation at full depth, as a frequency ratio (about ±50 cents).
const MAX_VIB_DEV: f32 = 0.03;
/// Preamp bias: the transistor's uneven halves.
const BIAS: f32 = 0.25;
/// Headroom of the preamp at Level 0: a full-scale input stays close to linear.
const HEADROOM: f32 = 0.3;
/// Preamp drive at full Level.
const MAX_DRIVE_DB: f32 = 24.0;
/// The MN3002 line's bandwidth: darker than the dry path.
const BBD_HZ: f32 = 6_500.0;

pub struct Ce1 {
    sr: f32,
    vibrato: bool,
    stereo: bool,
    intensity: f32,
    rate: f32,
    depth: f32,
    drive: Smoother,
    volume: Smoother,
    lfo: Lfo,
    sweep: Smoother,
    line: Bbd,
    dc: OnePole,
    /// Small-signal slope of the biased shaper, divided out so Level 0 is unity gain.
    slope: f32,
}

impl Ce1 {
    pub fn new(sample_rate: f32) -> Self {
        let slope = (tanh_fast(BIAS + 1e-3) - tanh_fast(BIAS - 1e-3)) / 2e-3;
        let mut c = Self {
            sr: sample_rate,
            vibrato: false,
            stereo: true,
            intensity: 0.5,
            rate: 5.0,
            depth: 0.5,
            drive: Smoother::new(1.0, 20.0, sample_rate),
            volume: Smoother::new(1.0, 20.0, sample_rate),
            lfo: Lfo::new(LfoShape::Triangle),
            sweep: Smoother::new(1.0, 40.0, sample_rate),
            line: Bbd::new(MAX_DELAY_MS, sample_rate),
            dc: OnePole::new(15.0, sample_rate),
            slope,
        };
        c.line.set_bandwidth(BBD_HZ);
        c.set_level(0.3);
        c.update_mod();
        c.drive.snap();
        c.sweep.snap();
        c
    }

    fn set_level(&mut self, v: f32) {
        self.drive.target = db_to_gain(v.clamp(0.0, 1.0) * MAX_DRIVE_DB);
    }

    /// (LFO Hz, sweep ±ms) for the current mode and knobs.
    fn modulation(&self) -> (f32, f32) {
        if self.vibrato {
            // Size the sweep so the pitch swing at full depth stays near ±50 cents whatever the
            // rate: deviation = 2π·f·sweep (triangle: 4·f·sweep).
            let sweep = (MAX_VIB_DEV / (4.0 * self.rate) * 1_000.0).min(MAX_SWEEP_MS);
            (self.rate, self.depth * sweep)
        } else {
            let i = self.intensity;
            (0.35 + 4.5 * i * i, 0.4 + 2.0 * i)
        }
    }

    fn update_mod(&mut self) {
        let (rate, sweep) = self.modulation();
        self.lfo.set_rate(rate, self.sr);
        self.sweep.target = sweep;
    }

    #[inline]
    fn preamp(&mut self, x: f32, drive: f32) -> f32 {
        let s = x * drive * HEADROOM;
        let y = (tanh_fast(s + BIAS) - tanh_fast(BIAS)) / (self.slope * drive * HEADROOM);
        // The asymmetry leaves DC on loud signals; block it.
        self.dc.highpass(y)
    }
}

impl Effect for Ce1 {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "mode" => self.vibrato = value >= 0.5,
            "level" => self.set_level(value),
            "intensity" => self.intensity = value.clamp(0.0, 1.0),
            "rate" => self.rate = value.clamp(0.1, 10.0),
            "depth" => self.depth = value.clamp(0.0, 1.0),
            "output" => self.stereo = value >= 0.5,
            "volume" => self.volume.target = db_to_gain(value.clamp(-12.0, 12.0)),
            _ => return,
        }
        self.update_mod();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let ms = self.sr * 0.001;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let drive = self.drive.next();
            let vol = self.volume.next();
            let sweep = self.sweep.next();
            let m = self.lfo.next() * sweep;
            let x = self.preamp(0.5 * (*l + *r), drive);
            let wet = self.line.process(x, (CENTRE_MS + m) * ms);
            let (ol, or) = if self.vibrato {
                (wet, wet)
            } else if self.stereo {
                (0.7 * (x + wet), 0.7 * (x - wet))
            } else {
                let y = 0.7 * (x + wet);
                (y, y)
            };
            *l = ol * vol;
            *r = or * vol;
        }
    }

    fn reset(&mut self) {
        self.line.clear();
        self.dc.reset();
        self.lfo.set_phase(0.0);
        self.drive.snap();
        self.volume.snap();
        self.sweep.snap();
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

    fn run(c: &mut Ce1, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        c.process(&mut l, &mut r);
        (l, r)
    }

    #[test]
    fn presets_in_range_and_every_setting_stays_sane() {
        for p in PRESETS {
            let mut c = Ce1::new(SR);
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
                c.set_param(id, *v);
            }
            let (l, r) = run(&mut c, &sine(24_000, 440.0, 0.9));
            let rms = (l.iter().map(|x| x * x).sum::<f32>() / 24e3).sqrt();
            assert!(rms > 0.1, "{} is silent: {rms}", p.name);
            assert!(
                l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 2.0),
                "{}",
                p.name
            );
            let (l, r) = run(&mut c, &vec![0.0; 4_800]);
            // The coupling (DC-blocking) cap lets a driven preamp's offset fade over ~50 ms.
            let tail = l[3_600..]
                .iter()
                .chain(&r[3_600..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-3, "{} tail {tail}", p.name);
        }
    }

    #[test]
    fn stereo_chorus_sums_to_the_preamp_signal() {
        let mut c = Ce1::new(SR);
        c.set_param("level", 0.0);
        let x = sine(9_600, 220.0, 0.1);
        let (l, r) = run(&mut c, &x);
        let side: f32 = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum::<f32>();
        assert!(side > 10.0, "no stereo chorus: {side}");
        // Past the DC blocker's settling, the sum is the (near-linear) preamp output; the
        // coupling cap's small phase shift is all that is left (the wet alone is ~0.1).
        let err = (4_800..x.len())
            .map(|i| (0.5 * (l[i] + r[i]) / 0.7 - x[i]).abs())
            .fold(0f32, f32::max);
        assert!(err < 0.01, "mono sum strays {err}");
    }

    #[test]
    fn level_drives_the_preamp_into_even_harmonics() {
        // Second-harmonic energy relative to the fundamental, by correlation.
        fn h2(y: &[f32]) -> f32 {
            let w = |k: f32| {
                let (mut s, mut c) = (0.0, 0.0);
                for (i, v) in y.iter().enumerate() {
                    let ph = i as f32 * 200.0 * k * studio_dsp::TAU / SR;
                    s += v * ph.sin();
                    c += v * ph.cos();
                }
                (s * s + c * c).sqrt()
            };
            w(2.0) / w(1.0)
        }
        let x = sine(9_600, 200.0, 0.5);
        let mut measure = |level: f32| {
            let mut c = Ce1::new(SR);
            c.set_param("mode", 1.0);
            c.set_param("depth", 0.0);
            c.set_param("level", level);
            c.reset();
            h2(&run(&mut c, &x).0[4_800..])
        };
        let clean = measure(0.0);
        let driven = measure(1.0);
        assert!(clean < 0.02, "clean preamp {clean}");
        assert!(driven > 0.05, "driven preamp {driven}");
    }

    #[test]
    fn vibrato_is_wet_only_and_its_pitch_swing_is_bounded() {
        let mut c = Ce1::new(SR);
        c.set_param("mode", 1.0);
        c.set_param("depth", 1.0);
        for rate in [0.1, 1.0, 10.0] {
            c.set_param("rate", rate);
            let (hz, sweep) = c.modulation();
            let dev = 4.0 * hz * sweep * 0.001;
            assert!(dev <= MAX_VIB_DEV + 1e-6, "rate {rate} dev {dev}");
            assert!(sweep <= MAX_SWEEP_MS, "rate {rate} sweep {sweep}");
        }
        // An impulse comes out only after the line's delay: no dry path.
        c.set_param("level", 0.0);
        c.reset();
        let mut x = vec![0.0; 960];
        x[0] = 1.0;
        let (l, _) = run(&mut c, &x);
        let early = l[..20].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(early < 0.05, "dry leaks into vibrato: {early}");
    }
}
