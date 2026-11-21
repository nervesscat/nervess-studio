//! Exciter: an aural exciter / harmonic enhancer in the Aphex tradition. The top of the
//! signal is high-passed at `freq`, driven through an oversampled harmonic generator (tube,
//! tape or transistor character), high-passed again so only the band's new upper harmonics
//! survive, and mixed back in by `amount`. A second, "bass" generator low-passes the sub,
//! shapes it into its 2nd and 3rd harmonics and adds those back, so the low end reads on
//! small speakers that cannot reproduce the fundamental. The dry path is delayed by the
//! oversampler's latency so the added harmonics line up with it.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::oversample::Oversampler;
use studio_dsp::saturate::{
    diode, diode_prim, hard_clip, hard_clip_prim, tanh_fast, tanh_fast_prim, tube, tube_prim, Adaa,
};
use studio_dsp::{Biquad, OnePole, Smoother};

const CHARACTERS: &[&str] = &["Tube", "Tape", "Transistor"];
const OVERSAMPLING: &[&str] = &["1x", "2x", "4x"];
/// Longest oversampler latency (4x) plus room: the dry path's delay buffer.
const DRY_LEN: usize = 32;
const BUTTERWORTH_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Fixed gain into the bass generator, so a -12 dBFS sub already bends the curve.
const BASS_DRIVE: f32 = 4.0;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.exciter",
    name: "Exciter",
    role: DeviceRole::Effect,
    category: "Enhancer",
    description: "Aural exciter: generates new upper harmonics of the highs (tube, tape or transistor character) and psychoacoustic bass harmonics of the sub, mixed in under the dry signal.",
    params: &[
        ParamInfo::new("freq", "Freq", 1000.0, 12_000.0, 3000.0, Unit::Hz).group("Highs"),
        ParamInfo::new("drive", "Harmonics", 0.0, 36.0, 12.0, Unit::Db).group("Highs"),
        ParamInfo::choice("character", "Character", CHARACTERS, 0).group("Highs"),
        ParamInfo::new("amount", "Amount", 0.0, 1.0, 0.3, Unit::Normal).group("Highs"),
        ParamInfo::new("bass_freq", "Bass Freq", 60.0, 200.0, 100.0, Unit::Hz).group("Bass"),
        ParamInfo::new("bass_amount", "Bass Amount", 0.0, 1.0, 0.0, Unit::Normal).group("Bass"),
        ParamInfo::new("output", "Output", -24.0, 12.0, 0.0, Unit::Db).group("Output"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
        ParamInfo::choice("oversampling", "Oversampling", OVERSAMPLING, 1).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Vocal Air",
        tags: &["vocal", "air", "bright", "subtle"],
        params: &[
            ("freq", 6000.0),
            ("drive", 10.0),
            ("character", 0.0),
            ("amount", 0.35),
        ],
    },
    Preset {
        name: "Dull Mix Rescue",
        tags: &["mix", "bus", "bright", "rescue"],
        params: &[
            ("freq", 3500.0),
            ("drive", 14.0),
            ("character", 1.0),
            ("amount", 0.4),
            ("bass_freq", 90.0),
            ("bass_amount", 0.2),
        ],
    },
    Preset {
        name: "Acoustic Sparkle",
        tags: &["acoustic", "guitar", "sparkle", "bright"],
        params: &[
            ("freq", 4500.0),
            ("drive", 12.0),
            ("character", 0.0),
            ("amount", 0.45),
        ],
    },
    Preset {
        name: "Hi-Hat Sizzle",
        tags: &["drums", "hi-hat", "cymbals", "sizzle", "aggressive"],
        params: &[
            ("freq", 8000.0),
            ("drive", 20.0),
            ("character", 2.0),
            ("amount", 0.5),
        ],
    },
    Preset {
        name: "Small Speaker Bass",
        tags: &["bass", "808", "psychoacoustic", "small speakers"],
        params: &[("amount", 0.0), ("bass_freq", 110.0), ("bass_amount", 0.7)],
    },
    Preset {
        name: "Master Polish",
        tags: &["master", "bus", "subtle", "polish"],
        params: &[
            ("freq", 5000.0),
            ("drive", 8.0),
            ("character", 1.0),
            ("amount", 0.2),
            ("bass_freq", 80.0),
            ("bass_amount", 0.15),
            ("oversampling", 2.0),
        ],
    },
    Preset {
        name: "Snare Crack",
        tags: &["drums", "snare", "bright", "punch"],
        params: &[
            ("freq", 2500.0),
            ("drive", 18.0),
            ("character", 2.0),
            ("amount", 0.4),
        ],
    },
    Preset {
        name: "Kick Click & Boom",
        tags: &["drums", "kick", "bass", "punch"],
        params: &[
            ("freq", 3000.0),
            ("drive", 16.0),
            ("character", 2.0),
            ("amount", 0.3),
            ("bass_freq", 70.0),
            ("bass_amount", 0.5),
        ],
    },
    Preset {
        name: "Warm Presence",
        tags: &["vocal", "warm", "presence", "tube"],
        params: &[
            ("freq", 2000.0),
            ("drive", 12.0),
            ("character", 0.0),
            ("amount", 0.3),
            ("mix", 0.8),
        ],
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Character {
    Tube,
    Tape,
    Transistor,
}

/// The high band's harmonic generator.
#[inline]
fn shape(ch: Character, x: f32) -> f32 {
    match ch {
        // Asymmetric: the bias makes the halves clip unevenly, so even harmonics dominate.
        Character::Tube => tube(x, 0.5),
        // Symmetric and soft: odd harmonics, rolling off gently.
        Character::Tape => tanh_fast(x),
        // Harder knee and a lopsided diode edge: more, and higher, harmonics of both kinds.
        Character::Transistor => 0.6 * hard_clip(x) + 0.4 * diode(1.5 * x),
    }
}

/// Antiderivative of [`shape`], for the high band's antiderivative antialiasing.
#[inline]
fn shape_prim(ch: Character, x: f64) -> f64 {
    match ch {
        Character::Tube => tube_prim(x, 0.5),
        Character::Tape => tanh_fast_prim(x),
        Character::Transistor => 0.6 * hard_clip_prim(x) + 0.4 * diode_prim(1.5 * x) / 1.5,
    }
}

/// The bass generator: odd harmonics from the tanh, even ones from its square. Bounded by
/// 1.5 for any input; the DC of the square is removed by the high-pass after it.
#[inline]
fn bass_shape(x: f32) -> f32 {
    let t = tanh_fast(x);
    t + 0.5 * t * t
}

struct Channel {
    /// The high band's shaper runs with first-order ADAA inside the oversampler.
    adaa_hi: Adaa,
    os_hi: Oversampler,
    os_lo: Oversampler,
    /// Side-chain high-pass in front of the shaper (two sections, 24 dB/oct).
    pre_hp: [Biquad; 2],
    /// High-pass after the shaper: drops the intermodulation and DC it adds below `freq`.
    post_hp: Biquad,
    dc_hi: OnePole,
    /// Sub isolation (24 dB/oct) in front of the bass generator.
    bass_lp: [Biquad; 2],
    /// After the bass generator: drop the fundamental band (24 dB/oct from 1.5x the bass
    /// frequency), keep the harmonics low.
    bass_hp: [Biquad; 2],
    bass_top: Biquad,
    dry: [f32; DRY_LEN],
    pos: usize,
}

impl Channel {
    fn new(sr: f32) -> Self {
        Self {
            adaa_hi: Adaa::default(),
            os_hi: Oversampler::new(2),
            os_lo: Oversampler::new(2),
            pre_hp: [Biquad::new(); 2],
            post_hp: Biquad::new(),
            dc_hi: OnePole::new(10.0, sr),
            bass_lp: [Biquad::new(); 2],
            bass_hp: [Biquad::new(); 2],
            bass_top: Biquad::new(),
            dry: [0.0; DRY_LEN],
            pos: 0,
        }
    }

    fn reset(&mut self) {
        self.adaa_hi.reset();
        self.os_hi.reset();
        self.os_lo.reset();
        self.pre_hp.iter_mut().for_each(Biquad::reset);
        self.post_hp.reset();
        self.dc_hi.reset();
        self.bass_lp.iter_mut().for_each(Biquad::reset);
        self.bass_hp.iter_mut().for_each(Biquad::reset);
        self.bass_top.reset();
        self.dry = [0.0; DRY_LEN];
        self.pos = 0;
    }
}

pub struct Exciter {
    sr: f32,
    freq: f32,
    drive: f32,
    character: Character,
    amount: f32,
    bass_freq: f32,
    bass_amount: f32,
    /// Linear output gain, smoothed per sample so automating it does not step per block.
    output: Smoother,
    mix: f32,
    /// Gain into the high shaper and the level compensation after it.
    gain: f32,
    comp: f32,
    ch: [Channel; 2],
}

impl Exciter {
    pub fn new(sample_rate: f32) -> Self {
        let mut e = Self {
            sr: sample_rate,
            freq: 3000.0,
            drive: 12.0,
            character: Character::Tube,
            amount: 0.3,
            bass_freq: 100.0,
            bass_amount: 0.0,
            output: Smoother::new(1.0, 10.0, sample_rate),
            mix: 1.0,
            gain: 1.0,
            comp: 1.0,
            ch: [Channel::new(sample_rate), Channel::new(sample_rate)],
        };
        e.update();
        e.output.snap();
        e
    }

    fn update(&mut self) {
        // The high band is quieter than the full signal, so push it a little harder.
        self.gain = 2.0 * db_to_gain(self.drive);
        // Level-match for a typical -12 dBFS band so raising the drive adds harmonics
        // rather than level.
        let typical = 0.25;
        self.comp = typical / tanh_fast(typical * self.gain).max(1e-3);
        let sr = self.sr;
        let top = (self.bass_freq * 5.0).min(sr * 0.45);
        for c in &mut self.ch {
            for f in &mut c.pre_hp {
                f.set_highpass(self.freq, BUTTERWORTH_Q, sr);
            }
            c.post_hp.set_highpass(self.freq, BUTTERWORTH_Q, sr);
            for f in &mut c.bass_lp {
                f.set_lowpass(self.bass_freq, BUTTERWORTH_Q, sr);
            }
            for f in &mut c.bass_hp {
                f.set_highpass(self.bass_freq * 1.5, BUTTERWORTH_Q, sr);
            }
            c.bass_top.set_lowpass(top, BUTTERWORTH_Q, sr);
        }
    }
}

impl Effect for Exciter {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_oversampling_cap(&mut self, cap: Option<usize>) {
        let cap = cap.unwrap_or(4);
        for c in &mut self.ch {
            c.os_hi.set_cap(cap);
            c.os_lo.set_cap(cap);
        }
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "freq" => self.freq = value.clamp(1000.0, 12_000.0),
            "drive" => self.drive = value.clamp(0.0, 36.0),
            "character" => {
                self.character = match value.round() as i32 {
                    1 => Character::Tape,
                    2 => Character::Transistor,
                    _ => Character::Tube,
                };
                return;
            }
            "amount" => {
                self.amount = value.clamp(0.0, 1.0);
                return;
            }
            "bass_freq" => self.bass_freq = value.clamp(60.0, 200.0),
            "bass_amount" => {
                self.bass_amount = value.clamp(0.0, 1.0);
                return;
            }
            "output" => {
                self.output.target = db_to_gain(value.clamp(-24.0, 12.0));
                return;
            }
            "mix" => {
                self.mix = value.clamp(0.0, 1.0);
                return;
            }
            "oversampling" => {
                let f = 1 << (value.round().clamp(0.0, 2.0) as usize);
                for c in &mut self.ch {
                    c.os_hi.set_factor(f);
                    c.os_lo.set_factor(f);
                }
                return;
            }
            _ => return,
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let (character, gain, comp) = (self.character, self.gain, self.comp);
        let (amount, bass_amount) = (self.amount, self.bass_amount);
        let mix = self.mix;
        // Each channel runs through the block on its own, along the same gain glide.
        let start = self.output.clone();
        let lat = self.ch[0].os_hi.latency();
        for (c, buf) in self.ch.iter_mut().zip([&mut *left, &mut *right]) {
            let mut output = start.clone();
            for s in buf.iter_mut() {
                let x = *s;
                c.dry[c.pos] = x;
                let delayed = c.dry[(c.pos + DRY_LEN - lat) % DRY_LEN];
                c.pos = (c.pos + 1) % DRY_LEN;

                // Highs: isolate, shape, keep what lies above the band edge.
                let mut hi = x;
                for f in &mut c.pre_hp {
                    hi = f.process(hi);
                }
                let adaa = &mut c.adaa_hi;
                let h = c.os_hi.process(hi * gain, |v| {
                    adaa.process(v, |v| shape(character, v), |x| shape_prim(character, x))
                });
                let h = c.post_hp.process(c.dc_hi.highpass(h)) * comp;

                // Bass: isolate the sub, shape it, keep its first few harmonics.
                let mut lo = x;
                for f in &mut c.bass_lp {
                    lo = f.process(lo);
                }
                let mut b = c.os_lo.process(lo * BASS_DRIVE, bass_shape);
                for f in &mut c.bass_hp {
                    b = f.process(b);
                }
                let b = c.bass_top.process(b);

                let wet = (delayed + amount * h + bass_amount * b) * output.next();
                *s = delayed + (wet - delayed) * mix;
            }
            self.output = output;
        }
    }

    fn reset(&mut self) {
        self.ch.iter_mut().for_each(Channel::reset);
        self.output.snap();
    }

    fn latency(&self) -> usize {
        self.ch[0].os_hi.latency()
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;
    const N: usize = 19_200;

    fn tones(parts: &[(f32, f32)]) -> Vec<f32> {
        (0..N)
            .map(|i| {
                parts
                    .iter()
                    .map(|(f, a)| a * (studio_dsp::TAU * f * i as f32 / SR).sin())
                    .sum()
            })
            .collect()
    }

    /// Amplitude of the component at `freq` (single-bin DFT over the second half).
    fn bin(v: &[f32], freq: f32) -> f32 {
        let (mut re, mut im) = (0.0f32, 0.0f32);
        let half = &v[v.len() / 2..];
        for (i, x) in half.iter().enumerate() {
            let p = studio_dsp::TAU * freq * i as f32 / SR;
            re += x * p.cos();
            im += x * p.sin();
        }
        2.0 * (re * re + im * im).sqrt() / half.len() as f32
    }

    fn run(e: &mut Exciter, input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        e.reset();
        e.process(&mut l, &mut r);
        l
    }

    fn db(x: f32) -> f32 {
        20.0 * x.max(1e-12).log10()
    }

    #[test]
    fn amount_zero_is_dry_delayed_by_latency() {
        let x = tones(&[(200.0, 0.3), (3000.0, 0.2)]);
        let mut e = Exciter::new(SR);
        e.set_param("amount", 0.0);
        for (os, want) in [(0.0, 0), (2.0, 20)] {
            e.set_param("oversampling", os);
            let lat = e.latency();
            assert_eq!(lat, want);
            let y = run(&mut e, &x);
            assert!((lat..N).all(|i| y[i] == x[i - lat]), "os {os}");
        }
    }

    #[test]
    fn adds_upper_harmonics_and_leaves_the_low_fundamental() {
        let x = tones(&[(200.0, 0.3), (3000.0, 0.15)]);
        let mut e = Exciter::new(SR);
        e.set_param("freq", 2000.0);
        e.set_param("drive", 18.0);
        e.set_param("amount", 0.0);
        let dry = run(&mut e, &x);
        for character in 0..3 {
            e.set_param("character", character as f32);
            e.set_param("amount", 0.6);
            let y = run(&mut e, &x);
            let h2 = db(bin(&y, 6000.0)) - db(bin(&dry, 6000.0));
            let h3 = db(bin(&y, 9000.0)) - db(bin(&dry, 9000.0));
            let fund = db(bin(&y, 200.0)) - db(bin(&dry, 200.0));
            // Tube is even-heavy, tape odd-only; transistor has both.
            let new = h2.max(h3);
            assert!(new > 30.0, "character {character}: h2 {h2} h3 {h3}");
            assert!(
                fund.abs() < 0.5,
                "character {character}: fundamental {fund} dB"
            );
            if character == 0 {
                assert!(bin(&y, 6000.0) > bin(&y, 9000.0), "tube is even-heavy");
            }
            if character == 1 {
                assert!(bin(&y, 9000.0) > bin(&y, 6000.0), "tape is odd-heavy");
            }
        }
    }

    #[test]
    fn bass_enhancer_adds_sub_harmonics() {
        let x = tones(&[(60.0, 0.25)]);
        let mut e = Exciter::new(SR);
        e.set_param("amount", 0.0);
        e.set_param("bass_freq", 100.0);
        e.set_param("bass_amount", 0.0);
        let dry = run(&mut e, &x);
        e.set_param("bass_amount", 0.8);
        let y = run(&mut e, &x);
        for f in [120.0, 180.0] {
            let rise = db(bin(&y, f)) - db(bin(&dry, f));
            assert!(rise > 30.0 && bin(&y, f) > 0.005, "{f} Hz: +{rise} dB");
        }
        let fund = db(bin(&y, 60.0)) - db(bin(&dry, 60.0));
        assert!(fund.abs() < 1.0, "60 Hz fundamental {fund} dB");
    }

    #[test]
    fn finite_and_bounded_at_extremes() {
        let x = tones(&[(50.0, 0.5), (3000.0, 0.5)]);
        let mut e = Exciter::new(SR);
        for character in 0..3 {
            for os in [0.0, 1.0, 2.0] {
                e.set_param("character", character as f32);
                e.set_param("oversampling", os);
                e.set_param("freq", 1000.0);
                e.set_param("drive", 36.0);
                e.set_param("amount", 1.0);
                e.set_param("bass_freq", 200.0);
                e.set_param("bass_amount", 1.0);
                e.set_param("output", 12.0);
                let y = run(&mut e, &x);
                let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
                assert!(
                    peak.is_finite() && peak < 16.0,
                    "character {character} os {os}: {peak}"
                );
            }
        }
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
