//! Eight-band surgical / mastering parametric EQ. Every band can be a bell, shelf, cut (12, 24
//! or 48 dB/oct Butterworth), notch, band pass or tilt, and works on the stereo signal, on the
//! mid (L+R) or on the side (L-R) only, so it does mid/side EQ. A global gain scale (0-200%)
//! shrinks or exaggerates every band's gain at once.
//!
//! Frequency, gain and Q are smoothed and the coefficients are recomputed every [`SUB`]
//! samples only while they move; switching a band on or off crossfades it in or out.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::biquad::{Biquad, Coeffs, Shape};
use studio_dsp::onepole::Smoother;

const TYPES: &[&str] = &[
    "Bell",
    "Low Shelf",
    "High Shelf",
    "Low Cut",
    "High Cut",
    "Notch",
    "Band Pass",
    "Tilt",
];
const SLOPES: &[&str] = &["12 dB/oct", "24 dB/oct", "48 dB/oct"];
const CHANNELS: &[&str] = &["Stereo", "Mid", "Side"];
const BANDS: usize = 8;
/// Biquad sections per band: four for a 48 dB/oct cut.
const SECTIONS: usize = 4;
/// Samples between coefficient updates while a band's frequency, gain or Q is moving.
const SUB: usize = 16;
/// Smoothing time of frequency, gain and Q, and of the on/off crossfade, in ms.
const SMOOTH_MS: f32 = 20.0;
const FADE_MS: f32 = 10.0;

macro_rules! band_params {
    ($(($n:literal, $group:literal, $ty:literal, $freq:literal, $q:literal)),*) => {
        &[
            $(
                ParamInfo::new(concat!("b", $n, "_on"), "On", 0.0, 1.0, 0.0, Unit::Toggle)
                    .group($group),
                ParamInfo::choice(concat!("b", $n, "_type"), "Type", TYPES, $ty).group($group),
                ParamInfo::new(concat!("b", $n, "_freq"), "Freq", 20.0, 20_000.0, $freq, Unit::Hz)
                    .group($group),
                ParamInfo::new(concat!("b", $n, "_gain"), "Gain", -24.0, 24.0, 0.0, Unit::Db)
                    .group($group),
                ParamInfo::new(concat!("b", $n, "_q"), "Q", 0.1, 30.0, $q, Unit::Generic)
                    .group($group),
                ParamInfo::choice(concat!("b", $n, "_slope"), "Slope", SLOPES, 1).group($group),
                ParamInfo::choice(concat!("b", $n, "_channel"), "Channel", CHANNELS, 0)
                    .group($group),
            )*
            ParamInfo::new("gain_scale", "Gain Scale", 0.0, 2.0, 1.0, Unit::Normal)
                .group("Output"),
            ParamInfo::new("output", "Output", -24.0, 24.0, 0.0, Unit::Db).group("Output"),
        ]
    };
}

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.pro_eq",
    name: "Pro EQ",
    role: DeviceRole::Effect,
    category: "EQ",
    description: "Eight-band surgical and mastering EQ: bells, shelves, 12-48 dB cuts, notches, band pass and tilt, each on stereo, mid or side, with a global gain scale.",
    params: band_params![
        ("1", "Band 1", 3, 30.0, 0.71),
        ("2", "Band 2", 1, 80.0, 0.71),
        ("3", "Band 3", 0, 200.0, 1.0),
        ("4", "Band 4", 0, 500.0, 1.0),
        ("5", "Band 5", 0, 1200.0, 1.0),
        ("6", "Band 6", 0, 3000.0, 1.0),
        ("7", "Band 7", 2, 7000.0, 0.71),
        ("8", "Band 8", 4, 16_000.0, 0.71)
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Master Sheen",
        tags: &["master", "air", "polish", "subtle"],
        params: &[
            ("b1_on", 1.0),
            ("b1_freq", 25.0),
            ("b1_slope", 2.0),
            ("b4_on", 1.0),
            ("b4_freq", 320.0),
            ("b4_gain", -1.0),
            ("b4_q", 0.8),
            ("b7_on", 1.0),
            ("b7_freq", 10_000.0),
            ("b7_gain", 1.5),
        ],
    },
    Preset {
        name: "Mono Bass",
        tags: &["master", "mid/side", "low end", "mono"],
        params: &[
            ("b2_on", 1.0),
            ("b2_type", 3.0),
            ("b2_freq", 120.0),
            ("b2_slope", 1.0),
            ("b2_channel", 2.0),
        ],
    },
    Preset {
        name: "Wide Air",
        tags: &["master", "mid/side", "wide", "air"],
        params: &[
            ("b7_on", 1.0),
            ("b7_freq", 8000.0),
            ("b7_gain", 2.5),
            ("b7_channel", 2.0),
            ("b5_on", 1.0),
            ("b5_freq", 2500.0),
            ("b5_gain", -1.0),
            ("b5_q", 0.7),
            ("b5_channel", 1.0),
        ],
    },
    Preset {
        name: "Hum Remover",
        tags: &["surgical", "repair", "hum", "notch"],
        params: &[
            ("b3_on", 1.0),
            ("b3_type", 5.0),
            ("b3_freq", 50.0),
            ("b3_q", 20.0),
            ("b4_on", 1.0),
            ("b4_type", 5.0),
            ("b4_freq", 100.0),
            ("b4_q", 20.0),
            ("b5_on", 1.0),
            ("b5_type", 5.0),
            ("b5_freq", 150.0),
            ("b5_q", 20.0),
        ],
    },
    Preset {
        name: "Resonance Tamer",
        tags: &["surgical", "vocal", "harsh", "resonance"],
        params: &[
            ("b1_on", 1.0),
            ("b1_freq", 80.0),
            ("b5_on", 1.0),
            ("b5_freq", 2800.0),
            ("b5_gain", -5.0),
            ("b5_q", 8.0),
            ("b6_on", 1.0),
            ("b6_freq", 5200.0),
            ("b6_gain", -4.0),
            ("b6_q", 10.0),
        ],
    },
    Preset {
        name: "Warm Tilt",
        tags: &["master", "warm", "dark", "tilt"],
        params: &[
            ("b4_on", 1.0),
            ("b4_type", 7.0),
            ("b4_freq", 900.0),
            ("b4_gain", -2.0),
            ("b4_q", 0.71),
        ],
    },
    Preset {
        name: "Bright Tilt",
        tags: &["master", "bright", "tilt"],
        params: &[
            ("b4_on", 1.0),
            ("b4_type", 7.0),
            ("b4_freq", 1200.0),
            ("b4_gain", 2.0),
            ("b4_q", 0.71),
        ],
    },
    Preset {
        name: "Vocal Focus",
        tags: &["vocal", "presence", "clarity"],
        params: &[
            ("b1_on", 1.0),
            ("b1_freq", 100.0),
            ("b1_slope", 1.0),
            ("b3_on", 1.0),
            ("b3_freq", 280.0),
            ("b3_gain", -2.5),
            ("b3_q", 1.4),
            ("b6_on", 1.0),
            ("b6_freq", 3500.0),
            ("b6_gain", 2.5),
            ("b6_q", 0.9),
            ("b7_on", 1.0),
            ("b7_freq", 11_000.0),
            ("b7_gain", 2.0),
        ],
    },
    Preset {
        name: "Telephone",
        tags: &["telephone", "lofi", "radio", "fx"],
        params: &[
            ("b1_on", 1.0),
            ("b1_freq", 400.0),
            ("b1_slope", 2.0),
            ("b5_on", 1.0),
            ("b5_type", 6.0),
            ("b5_freq", 1500.0),
            ("b5_q", 0.8),
            ("b8_on", 1.0),
            ("b8_freq", 3200.0),
            ("b8_slope", 2.0),
        ],
    },
];

/// Butterworth section Qs for 2nd, 4th and 8th order cuts.
const BUTTERWORTH: [&[f32]; 3] = [
    &[std::f32::consts::FRAC_1_SQRT_2],
    &[0.541_196_1, 1.306_563],
    &[0.509_795_6, 0.601_344_9, 0.899_976_2, 2.562_915_4],
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Bell,
    LowShelf,
    HighShelf,
    LowCut,
    HighCut,
    Notch,
    BandPass,
    Tilt,
}

impl Kind {
    fn from_index(i: f32) -> Self {
        match i.round() as i32 {
            1 => Kind::LowShelf,
            2 => Kind::HighShelf,
            3 => Kind::LowCut,
            4 => Kind::HighCut,
            5 => Kind::Notch,
            6 => Kind::BandPass,
            7 => Kind::Tilt,
            _ => Kind::Bell,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Channel {
    Stereo,
    Mid,
    Side,
}

struct Band {
    on: bool,
    kind: Kind,
    /// Index into [`BUTTERWORTH`].
    slope: usize,
    channel: Channel,
    /// The band's own gain in dB, before the global gain scale.
    gain: f32,
    /// log2 of the frequency, smoothed per sub-block.
    log_freq: Smoother,
    /// Gain after scaling, smoothed per sub-block.
    gain_db: Smoother,
    q: Smoother,
    /// On/off crossfade, smoothed per sample.
    mix: Smoother,
    dirty: bool,
    sections: usize,
    /// Two lanes: left and right for stereo bands; lane 0 only for mid or side.
    filters: [[Biquad; SECTIONS]; 2],
}

impl Band {
    fn new(sr: f32) -> Self {
        let sub_rate = sr / SUB as f32;
        Self {
            on: false,
            kind: Kind::Bell,
            slope: 1,
            channel: Channel::Stereo,
            gain: 0.0,
            log_freq: Smoother::new(10.0, SMOOTH_MS, sub_rate),
            gain_db: Smoother::new(0.0, SMOOTH_MS, sub_rate),
            q: Smoother::new(1.0, SMOOTH_MS, sub_rate),
            mix: Smoother::new(0.0, FADE_MS, sr),
            dirty: true,
            sections: 1,
            filters: [[Biquad::new(); SECTIONS]; 2],
        }
    }

    fn snap(&mut self) {
        self.log_freq.snap();
        self.gain_db.snap();
        self.q.snap();
        self.mix.snap();
        self.dirty = true;
    }

    fn clear(&mut self) {
        self.filters.iter_mut().flatten().for_each(Biquad::reset);
    }

    /// Advances the smoothers by one sub-block; true while any of them still moves.
    fn advance(&mut self) -> bool {
        let mut moving = false;
        for s in [&mut self.log_freq, &mut self.gain_db, &mut self.q] {
            if (s.value - s.target).abs() > 1e-4 {
                s.next();
                moving = true;
            } else if s.value != s.target {
                s.snap();
                moving = true;
            }
        }
        moving
    }

    fn update(&mut self, sr: f32) {
        let f = self.log_freq.value.exp2();
        let g = self.gain_db.value;
        let q = self.q.value;
        let mut cs = [Coeffs::IDENTITY; SECTIONS];
        let n = match self.kind {
            Kind::Bell => {
                cs[0] = Coeffs::new(Shape::Peak, f, q, g, sr);
                1
            }
            Kind::LowShelf => {
                cs[0] = Coeffs::new(Shape::LowShelf, f, q, g, sr);
                1
            }
            Kind::HighShelf => {
                cs[0] = Coeffs::new(Shape::HighShelf, f, q, g, sr);
                1
            }
            Kind::Notch => {
                cs[0] = Coeffs::new(Shape::Notch, f, q, 0.0, sr);
                1
            }
            Kind::BandPass => {
                cs[0] = Coeffs::new(Shape::BandPass, f, q, 0.0, sr);
                1
            }
            Kind::Tilt => {
                // Pivots around `freq`: lows go down by half the gain, highs up by half.
                cs[0] = Coeffs::new(Shape::LowShelf, f, q, -0.5 * g, sr);
                cs[1] = Coeffs::new(Shape::HighShelf, f, q, 0.5 * g, sr);
                2
            }
            Kind::LowCut | Kind::HighCut => {
                let shape = if self.kind == Kind::LowCut {
                    Shape::HighPass
                } else {
                    Shape::LowPass
                };
                let qs = BUTTERWORTH[self.slope];
                for (c, bq) in cs.iter_mut().zip(qs) {
                    *c = Coeffs::new(shape, f, *bq, 0.0, sr);
                }
                qs.len()
            }
        };
        self.sections = n;
        for lane in &mut self.filters {
            for (bq, c) in lane.iter_mut().zip(cs) {
                bq.set_coeffs(c);
            }
        }
        self.dirty = false;
    }

    #[inline]
    fn filter(&mut self, lane: usize, x: f32, mix: f32) -> f32 {
        let mut y = x;
        for bq in &mut self.filters[lane][..self.sections] {
            y = bq.process(y);
        }
        x + mix * (y - x)
    }

    /// Whether the band is on or still fading out.
    fn active(&self) -> bool {
        self.on || self.mix.value > 1e-6
    }
}

pub struct ProEq {
    sr: f32,
    bands: [Band; BANDS],
    gain_scale: f32,
    output: Smoother,
}

impl ProEq {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(1.0);
        let mut eq = Self {
            sr,
            bands: std::array::from_fn(|_| Band::new(sr)),
            gain_scale: 1.0,
            output: Smoother::new(1.0, SMOOTH_MS, sr),
        };
        for p in INFO.params {
            eq.set_param(p.id, p.default);
        }
        eq.reset();
        eq
    }

    fn set_gain_target(&mut self, i: usize) {
        let b = &mut self.bands[i];
        b.gain_db.target = b.gain * self.gain_scale;
    }
}

/// "b3_gain" -> (2, "gain").
fn band_param(id: &str) -> Option<(usize, &str)> {
    let (n, field) = id.strip_prefix('b')?.split_once('_')?;
    let n: usize = n.parse().ok()?;
    (1..=BANDS).contains(&n).then_some((n - 1, field))
}

impl Effect for ProEq {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "gain_scale" => {
                self.gain_scale = value.clamp(0.0, 2.0);
                (0..BANDS).for_each(|i| self.set_gain_target(i));
                return;
            }
            "output" => {
                self.output.target = db_to_gain(value.clamp(-24.0, 24.0));
                return;
            }
            _ => {}
        }
        let Some((i, field)) = band_param(id) else {
            return;
        };
        let b = &mut self.bands[i];
        match field {
            "on" => {
                let on = value >= 0.5;
                if on && !b.active() {
                    // Fading in from silence: start from a clean filter state.
                    b.clear();
                }
                b.on = on;
                b.mix.target = if on { 1.0 } else { 0.0 };
            }
            "type" => {
                let kind = Kind::from_index(value);
                if kind != b.kind {
                    b.kind = kind;
                    b.clear();
                    b.dirty = true;
                }
            }
            "slope" => {
                let slope = (value.round() as usize).min(BUTTERWORTH.len() - 1);
                if slope != b.slope {
                    b.slope = slope;
                    b.dirty = true;
                }
            }
            "channel" => {
                let channel = match value.round() as i32 {
                    1 => Channel::Mid,
                    2 => Channel::Side,
                    _ => Channel::Stereo,
                };
                if channel != b.channel {
                    b.channel = channel;
                    b.clear();
                }
            }
            "freq" => b.log_freq.target = value.clamp(20.0, 20_000.0).log2(),
            "gain" => {
                b.gain = value.clamp(-24.0, 24.0);
                self.set_gain_target(i);
            }
            "q" => b.q.target = value.clamp(0.1, 30.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let sr = self.sr;
        let n = left.len().min(right.len());
        let mut start = 0;
        while start < n {
            let end = (start + SUB).min(n);
            for b in &mut self.bands {
                if b.active() && (b.advance() || b.dirty) {
                    b.update(sr);
                }
            }
            for (l, r) in left[start..end].iter_mut().zip(&mut right[start..end]) {
                let (mut x, mut y) = (*l, *r);
                for b in &mut self.bands {
                    if !b.active() {
                        continue;
                    }
                    let mix = b.mix.next();
                    match b.channel {
                        Channel::Stereo => {
                            x = b.filter(0, x, mix);
                            y = b.filter(1, y, mix);
                        }
                        Channel::Mid | Channel::Side => {
                            let m = (x + y) * 0.5;
                            let s = (x - y) * 0.5;
                            let (m, s) = if b.channel == Channel::Mid {
                                (b.filter(0, m, mix), s)
                            } else {
                                (m, b.filter(0, s, mix))
                            };
                            x = m + s;
                            y = m - s;
                        }
                    }
                    if !b.on && b.mix.value <= 1e-6 {
                        b.mix.value = 0.0;
                    }
                }
                let g = self.output.next();
                *l = x * g;
                *r = y * g;
            }
            start = end;
        }
    }

    fn reset(&mut self) {
        self.output.snap();
        for b in &mut self.bands {
            b.snap();
            b.clear();
            b.update(self.sr);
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

    fn sine(freq: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| 0.5 * (studio_dsp::TAU * freq * i as f32 / SR).sin())
            .collect()
    }

    /// Gain in dB the effect applies to a stereo sine at `freq` (left channel, after settling).
    fn gain_db(fx: &mut ProEq, freq: f32) -> f32 {
        let n = 24_000;
        let input = sine(freq, n);
        let (mut l, mut r) = (input.clone(), input.clone());
        fx.reset();
        fx.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        let e = |v: &[f32]| v[n / 2..].iter().map(|x| x * x).sum::<f32>();
        10.0 * (e(&l) / e(&input)).log10()
    }

    #[test]
    fn flat_by_default() {
        let mut fx = ProEq::new(SR);
        let input = sine(440.0, 4800);
        let other: Vec<f32> = sine(1700.0, 4800);
        let (mut l, mut r) = (input.clone(), other.clone());
        fx.process(&mut l, &mut r);
        assert!(l.iter().zip(&input).all(|(a, b)| (a - b).abs() < 1e-6));
        assert!(r.iter().zip(&other).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn bell_boosts_at_its_freq_and_cuts_cut() {
        let mut fx = ProEq::new(SR);
        fx.set_param("b4_on", 1.0);
        fx.set_param("b4_freq", 1000.0);
        fx.set_param("b4_gain", 12.0);
        assert!((gain_db(&mut fx, 1000.0) - 12.0).abs() < 0.3);
        assert!(gain_db(&mut fx, 100.0).abs() < 0.5);
        fx.set_param("gain_scale", 0.5);
        assert!((gain_db(&mut fx, 1000.0) - 6.0).abs() < 0.3);

        let mut fx = ProEq::new(SR);
        fx.set_param("b1_on", 1.0);
        fx.set_param("b1_freq", 200.0);
        fx.set_param("b1_slope", 2.0);
        assert!(gain_db(&mut fx, 50.0) < -40.0);
        assert!(gain_db(&mut fx, 2000.0).abs() < 0.1);
    }

    #[test]
    fn side_band_leaves_mono_untouched() {
        let mut fx = ProEq::new(SR);
        for (b, ty, freq) in [("b3", 0.0, 1000.0), ("b1", 3.0, 100.0), ("b6", 5.0, 5000.0)] {
            fx.set_param(&format!("{b}_on"), 1.0);
            fx.set_param(&format!("{b}_type"), ty);
            fx.set_param(&format!("{b}_gain"), 18.0);
            fx.set_param(&format!("{b}_freq"), freq);
            fx.set_param(&format!("{b}_channel"), 2.0);
        }
        fx.reset();
        let input = sine(1000.0, 4800);
        let (mut l, mut r) = (input.clone(), input.clone());
        fx.process(&mut l, &mut r);
        assert!(l.iter().zip(&input).all(|(a, b)| (a - b).abs() < 1e-6));
        assert!(r.iter().zip(&input).all(|(a, b)| (a - b).abs() < 1e-6));

        // The same bands do reach a side-only signal: the bell boosts it.
        let neg: Vec<f32> = input.iter().map(|x| -x).collect();
        let (mut l, mut r) = (input.clone(), neg);
        fx.reset();
        fx.process(&mut l, &mut r);
        let peak = l[2400..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak > 2.0, "side signal should be boosted, peak {peak}");
    }

    #[test]
    fn toggling_a_band_does_not_click() {
        let mut fx = ProEq::new(SR);
        fx.set_param("b5_freq", 1000.0);
        fx.set_param("b5_gain", 18.0);
        let input = sine(1000.0, 4800);
        let (mut l, mut r) = (input.clone(), input.clone());
        for (i, (cl, cr)) in l.chunks_mut(64).zip(r.chunks_mut(64)).enumerate() {
            if i == 20 {
                fx.set_param("b5_on", 1.0);
            }
            fx.process(cl, cr);
        }
        let max_step = l.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        // A 1 kHz sine boosted 18 dB (x8) moves at most ~0.53 per sample.
        assert!(max_step < 0.6, "step {max_step}");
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
