//! Channel vocoder in the 70s/80s tradition: the track's own signal (a voice) is the modulator,
//! split into a bank of band passes whose envelopes open the same bands of a carrier. The carrier
//! is the sidechain key (a synth pad on another track) or, with no key connected, an internal
//! saw, pulse or noise at a set pitch. Formant shift moves the carrier bands against the
//! modulator's; the unvoiced control adds high-passed noise where the voice is sibilant, so
//! "s" and "t" stay intelligible over a pitched carrier.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::biquad::{Coeffs, Shape};
use studio_dsp::follower::Detect;
use studio_dsp::{Biquad, EnvelopeFollower, PolyBlepOsc, Waveform, WhiteNoise};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.vocoder",
    name: "Vocoder",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Channel vocoder: the input (a voice) shapes a carrier taken from the sidechain \
                  key, or an internal saw, pulse or noise. 8 to 32 bands, formant shift, \
                  sibilance noise, stereo band spread. Classic robot voices and talking synths.",
    params: &[
        ParamInfo::choice("bands", "Bands", BAND_LABELS, 2).group("Bands"),
        ParamInfo::new("low", "Low", 50.0, 1_000.0, 100.0, Unit::Hz).group("Bands"),
        ParamInfo::new("high", "High", 2_000.0, 16_000.0, 8_000.0, Unit::Hz).group("Bands"),
        ParamInfo::new("q", "Band Q", 0.5, 4.0, 1.0, Unit::Ratio).group("Bands"),
        ParamInfo::new("formant", "Formant", -12.0, 12.0, 0.0, Unit::Semitones).group("Bands"),
        ParamInfo::new("attack", "Attack", 0.5, 100.0, 4.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("release", "Release", 5.0, 1_000.0, 60.0, Unit::Ms).group("Envelope"),
        ParamInfo::choice("carrier", "Carrier", CARRIERS, 0).group("Carrier"),
        ParamInfo::new("pitch", "Pitch", 30.0, 1_000.0, 110.0, Unit::Hz).group("Carrier"),
        ParamInfo::new("unvoiced", "Unvoiced", 0.0, 1.0, 0.3, Unit::Normal).group("Carrier"),
        ParamInfo::new("spread", "Spread", 0.0, 1.0, 0.0, Unit::Normal),
        ParamInfo::new("output", "Output", -24.0, 12.0, 0.0, Unit::Db),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal),
    ],
};

const BAND_LABELS: &[&str] = &["8", "12", "16", "20", "24", "32"];
const BAND_COUNTS: [usize; 6] = [8, 12, 16, 20, 24, 32];
const MAX_BANDS: usize = 32;
/// Internal carrier when no sidechain key is connected.
const CARRIERS: &[&str] = &["Saw", "Pulse", "Noise"];
/// Carrier band envelopes below this are not normalised up: bands where the carrier has no
/// energy stay quiet instead of having their leakage amplified.
const CARRIER_FLOOR: f32 = 0.01;
/// Where the sibilance detector and the unvoiced noise start.
const SIBILANCE_HZ: f32 = 5_000.0;

static PRESETS: &[Preset] = &[
    Preset {
        name: "Classic Robot",
        tags: &["robot", "classic", "70s", "voice"],
        params: &[
            ("bands", 2.0),
            ("carrier", 0.0),
            ("pitch", 98.0),
            ("unvoiced", 0.3),
        ],
    },
    Preset {
        name: "8-Band Machine",
        tags: &["robot", "lo-fi", "70s", "vintage"],
        params: &[
            ("bands", 0.0),
            ("low", 200.0),
            ("high", 5_000.0),
            ("carrier", 1.0),
            ("pitch", 82.0),
            ("release", 40.0),
            ("unvoiced", 0.15),
        ],
    },
    Preset {
        name: "Electro Funk Talker",
        tags: &["electro", "funk", "80s", "talk box"],
        params: &[
            ("bands", 3.0),
            ("carrier", 1.0),
            ("pitch", 130.0),
            ("attack", 2.0),
            ("release", 35.0),
            ("unvoiced", 0.4),
        ],
    },
    Preset {
        name: "Space Choir",
        tags: &["choir", "pad", "80s", "wide", "sidechain"],
        params: &[
            ("bands", 5.0),
            ("q", 1.5),
            ("attack", 10.0),
            ("release", 180.0),
            ("spread", 0.8),
            ("unvoiced", 0.2),
        ],
    },
    Preset {
        name: "Whisper Machine",
        tags: &["whisper", "noise", "dark", "voice"],
        params: &[
            ("bands", 4.0),
            ("carrier", 2.0),
            ("unvoiced", 0.0),
            ("release", 50.0),
        ],
    },
    Preset {
        name: "Chipmunk Formant",
        tags: &["formant", "bright", "small", "voice"],
        params: &[("bands", 4.0), ("formant", 7.0), ("pitch", 196.0)],
    },
    Preset {
        name: "Giant Formant",
        tags: &["formant", "dark", "big", "voice"],
        params: &[
            ("bands", 4.0),
            ("formant", -7.0),
            ("pitch", 55.0),
            ("output", 3.0),
        ],
    },
    Preset {
        name: "Keyed Strings Vocoder",
        tags: &["sidechain", "strings", "80s", "pop"],
        params: &[
            ("bands", 4.0),
            ("attack", 6.0),
            ("release", 120.0),
            ("spread", 0.5),
            ("unvoiced", 0.35),
        ],
    },
    Preset {
        name: "Resonant Bands",
        tags: &["resonant", "metallic", "sharp"],
        params: &[("bands", 5.0), ("q", 3.5), ("output", 6.0)],
    },
    Preset {
        name: "Parallel Doubler",
        tags: &["subtle", "mix", "voice", "parallel"],
        params: &[("bands", 2.0), ("mix", 0.4), ("spread", 0.4)],
    },
];

/// Two identical band-pass sections in series: a steeper, 4-pole band.
#[inline]
fn cascade(s: &mut [Biquad; 2], x: f32) -> f32 {
    let y = s[0].process(x);
    s[1].process(y)
}

/// One band: the modulator's filter and follower, and the carrier's per channel.
#[derive(Clone)]
struct Band {
    modf: [Biquad; 2],
    mod_env: EnvelopeFollower,
    car: [[Biquad; 2]; 2],
    car_env: [EnvelopeFollower; 2],
    /// Gain of the band into the left and right outputs (spread).
    pan: [f32; 2],
}

impl Band {
    fn new(sr: f32) -> Self {
        let car_env = EnvelopeFollower::new(0.5, 30.0, Detect::Peak, sr);
        Self {
            modf: [Biquad::new(); 2],
            mod_env: EnvelopeFollower::new(4.0, 60.0, Detect::Peak, sr),
            car: [[Biquad::new(); 2]; 2],
            car_env: [car_env.clone(), car_env],
            pan: [1.0, 1.0],
        }
    }

    fn clear(&mut self) {
        self.modf.iter_mut().for_each(Biquad::reset);
        self.car.iter_mut().flatten().for_each(Biquad::reset);
        self.mod_env.reset();
        self.car_env.iter_mut().for_each(EnvelopeFollower::reset);
    }
}

pub struct Vocoder {
    sr: f32,
    bands: usize,
    low: f32,
    high: f32,
    q: f32,
    formant: f32,
    attack: f32,
    release: f32,
    pitch: f32,
    unvoiced: f32,
    spread: f32,
    output: f32,
    mix: f32,
    band: [Band; MAX_BANDS],
    osc: PolyBlepOsc,
    noise: WhiteNoise,
    carrier: usize,
    sib_hp: [Biquad; 2],
    sib_env: EnvelopeFollower,
    noise_hp: Biquad,
}

impl Vocoder {
    pub fn new(sample_rate: f32) -> Self {
        let band = Band::new(sample_rate);
        let mut v = Self {
            sr: sample_rate,
            bands: 16,
            low: 100.0,
            high: 8_000.0,
            q: 1.0,
            formant: 0.0,
            attack: 4.0,
            release: 60.0,
            pitch: 110.0,
            unvoiced: 0.3,
            spread: 0.0,
            output: 1.0,
            mix: 1.0,
            band: std::array::from_fn(|_| band.clone()),
            osc: PolyBlepOsc::new(Waveform::Saw),
            noise: WhiteNoise::new(0x5eed_0c0d),
            carrier: 0,
            sib_hp: [Biquad::with(Shape::HighPass, SIBILANCE_HZ, 0.707, 0.0, sample_rate); 2],
            sib_env: EnvelopeFollower::new(1.0, 40.0, Detect::Peak, sample_rate),
            noise_hp: Biquad::with(Shape::HighPass, SIBILANCE_HZ, 0.707, 0.0, sample_rate),
        };
        v.update_bands();
        v.update_carrier();
        v
    }

    /// Recomputes every band's filters, followers and pan. No allocation: called from
    /// `set_param`.
    fn update_bands(&mut self) {
        let n = self.bands;
        let span = (self.high / self.low).log2();
        let step = span / (n - 1) as f32;
        // Neighbouring bands meet near -3 dB at Q x1.
        let r = step.exp2();
        let q = (r.sqrt() / (r - 1.0)) * self.q;
        let shift = (self.formant / 12.0).exp2();
        let nyq = self.sr * 0.45;
        for (k, b) in self.band.iter_mut().enumerate().take(n) {
            let f = self.low * (step * k as f32).exp2();
            let m = Coeffs::new(Shape::BandPass, f.min(nyq), q, 0.0, self.sr);
            b.modf.iter_mut().for_each(|s| s.set_coeffs(m));
            let c = Coeffs::new(Shape::BandPass, (f * shift).min(nyq), q, 0.0, self.sr);
            b.car.iter_mut().flatten().for_each(|s| s.set_coeffs(c));
            b.mod_env.set_times(self.attack, self.release, self.sr);
            let side = if k % 2 == 0 { -1.0 } else { 1.0 };
            let p = side * self.spread;
            b.pan = [(1.0 - p).min(1.0), (1.0 + p).min(1.0)];
        }
    }

    fn update_carrier(&mut self) {
        self.osc.waveform = if self.carrier == 1 {
            Waveform::Square
        } else {
            Waveform::Saw
        };
        self.osc.pulse_width = 0.25;
        self.osc.set_freq(self.pitch, self.sr);
    }

    /// Vocodes the block in place; the carrier is `key` when given, else the internal one.
    fn run(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let n = self.bands;
        let stereo_carrier = key.is_some();
        let unvoiced = self.unvoiced * 2.0;
        for i in 0..left.len() {
            let (dl, dr) = (left[i], right[i]);
            let m = 0.5 * (dl + dr);
            let (cl, cr) = match key {
                Some((kl, kr)) => (kl[i], kr[i]),
                None => {
                    let c = if self.carrier == 2 {
                        self.noise.next() * 0.5
                    } else {
                        self.osc.next() * 0.5
                    };
                    (c, c)
                }
            };
            let (mut wl, mut wr) = (0.0, 0.0);
            for b in self.band[..n].iter_mut() {
                let mb = cascade(&mut b.modf, m);
                let e = b.mod_env.process(mb);
                let xl = cascade(&mut b.car[0], cl);
                let gl = e / b.car_env[0].process(xl).max(CARRIER_FLOOR);
                let yl = xl * gl;
                let yr = if stereo_carrier {
                    let xr = cascade(&mut b.car[1], cr);
                    xr * e / b.car_env[1].process(xr).max(CARRIER_FLOOR)
                } else {
                    yl
                };
                wl += yl * b.pan[0];
                wr += yr * b.pan[1];
            }
            // Sibilance: high-passed noise follows the voice's own top end.
            let sib = self.sib_env.process(cascade(&mut self.sib_hp, m));
            let hiss = self.noise_hp.process(self.noise.next()) * sib * unvoiced;
            wl = (wl + hiss) * self.output;
            wr = (wr + hiss) * self.output;
            left[i] = dl + (wl - dl) * self.mix;
            right[i] = dr + (wr - dr) * self.mix;
        }
    }
}

impl Effect for Vocoder {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "bands" => {
                let i = value.round().clamp(0.0, (BAND_COUNTS.len() - 1) as f32) as usize;
                self.bands = BAND_COUNTS[i];
            }
            "low" => self.low = value.clamp(50.0, 1_000.0),
            "high" => self.high = value.clamp(2_000.0, 16_000.0),
            "q" => self.q = value.clamp(0.5, 4.0),
            "formant" => self.formant = value.clamp(-12.0, 12.0),
            "attack" => self.attack = value.clamp(0.5, 100.0),
            "release" => self.release = value.clamp(5.0, 1_000.0),
            "carrier" => {
                self.carrier = value.round().clamp(0.0, (CARRIERS.len() - 1) as f32) as usize;
                self.update_carrier();
                return;
            }
            "pitch" => {
                self.pitch = value.clamp(30.0, 1_000.0);
                self.update_carrier();
                return;
            }
            "unvoiced" => {
                self.unvoiced = value.clamp(0.0, 1.0);
                return;
            }
            "spread" => self.spread = value.clamp(0.0, 1.0),
            "output" => {
                self.output = db_to_gain(value.clamp(-24.0, 12.0));
                return;
            }
            "mix" => {
                self.mix = value.clamp(0.0, 1.0);
                return;
            }
            _ => return,
        }
        self.update_bands();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.run(left, right, None);
    }

    fn accepts_sidechain(&self) -> bool {
        true
    }

    fn process_sidechain(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key_left: &[f32],
        key_right: &[f32],
    ) {
        let n = left.len().min(key_left.len()).min(key_right.len());
        let (l, r) = (&mut left[..n], &mut right[..n]);
        self.run(l, r, Some((&key_left[..n], &key_right[..n])));
    }

    fn reset(&mut self) {
        self.band.iter_mut().for_each(Band::clear);
        self.sib_hp.iter_mut().for_each(Biquad::reset);
        self.noise_hp.reset();
        self.sib_env.reset();
        self.osc.reset(0.0);
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// A crude vowel: a 150 Hz buzz with a few harmonics, and an "s" of noise after 0.25 s.
    fn voice(n: usize) -> Vec<f32> {
        let mut noise = WhiteNoise::new(7);
        (0..n)
            .map(|i| {
                let t = i as f32 / SR;
                if i < n / 2 {
                    (1..8)
                        .map(|h| (studio_dsp::TAU * 150.0 * h as f32 * t).sin() / h as f32)
                        .sum::<f32>()
                        * 0.3
                } else {
                    noise.next() * 0.3
                }
            })
            .collect()
    }

    fn peak(v: &[f32]) -> f32 {
        v.iter().fold(0f32, |m, x| m.max(x.abs()))
    }

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn presets_use_real_params_in_range() {
        assert!((6..=12).contains(&PRESETS.len()));
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
    }

    #[test]
    fn internal_carrier_speaks_and_stays_in_range() {
        for p in PRESETS {
            let mut v = Vocoder::new(SR);
            for (id, x) in p.params {
                v.set_param(id, *x);
            }
            let mut l = voice(24_000);
            let mut r = l.clone();
            v.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", p.name);
            let pk = peak(&l).max(peak(&r));
            assert!(pk > 0.02 && pk < 2.0, "{}: peak {pk}", p.name);
        }
    }

    #[test]
    fn silent_modulator_or_silent_key_is_silent() {
        let mut v = Vocoder::new(SR);
        let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
        v.process(&mut l, &mut r);
        assert!(peak(&l) < 1e-6);
        // A voice with a silent key gives (almost) nothing: the key is the carrier.
        let mut v = Vocoder::new(SR);
        v.set_param("unvoiced", 0.0);
        let mut l = voice(12_000)[..6_000].to_vec();
        let mut r = l.clone();
        let silent = vec![0.0; 6_000];
        v.process_sidechain(&mut l, &mut r, &silent, &silent);
        assert!(peak(&l) < 1e-3, "{}", peak(&l));
        assert!(v.accepts_sidechain());
    }

    #[test]
    fn key_carrier_follows_the_modulator() {
        let n = 12_000;
        let key: Vec<f32> = (0..n)
            .map(|i| 0.5 * (2.0 * (i as f32 * 220.0 / SR).fract() - 1.0))
            .collect();
        // Loud voice in the first half, silence in the second: the output follows it.
        let mut v = Vocoder::new(SR);
        v.set_param("release", 20.0);
        let mut l: Vec<f32> = voice(2 * n)[..n].to_vec();
        l[n / 2..].iter_mut().for_each(|x| *x = 0.0);
        let mut r = l.clone();
        v.process_sidechain(&mut l, &mut r, &key, &key);
        let on = rms(&l[2_400..n / 2]);
        let off = rms(&l[n / 2 + 4_800..]);
        assert!(on > 0.02, "on {on}");
        assert!(off < on * 0.05, "on {on} off {off}");
    }

    #[test]
    fn reset_clears_the_tail() {
        let mut v = Vocoder::new(SR);
        v.set_param("release", 1_000.0);
        let mut l = voice(9_600);
        let mut r = l.clone();
        v.process(&mut l, &mut r);
        v.reset();
        let (mut l, mut r) = (vec![0.0; 480], vec![0.0; 480]);
        v.process(&mut l, &mut r);
        assert!(peak(&l).max(peak(&r)) < 1e-6);
    }

    #[test]
    fn spread_pans_bands_apart() {
        let mut v = Vocoder::new(SR);
        v.set_param("spread", 1.0);
        let mut l = voice(9_600);
        let mut r = l.clone();
        v.process(&mut l, &mut r);
        let diff: f32 = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum();
        assert!(diff > 1.0, "{diff}");
    }
}
