//! Dynamic EQ: four bells or shelves whose gain moves with the level of their own band. Each
//! band has a static gain plus a dynamic range that is added (positive: enhance) or taken away
//! (negative: tame, like a de-esser or resonance suppressor) as the band's signal rises over
//! its threshold. The detector of a band is a band pass at its frequency and Q, fed by the
//! input or by an external key (sidechain), so a kick can duck the low end of a bass.
//!
//! The band's biquad is recomputed every [`SUB`] samples from static + dynamic gain.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::biquad::{Biquad, Coeffs, Shape};
use studio_dsp::follower::{lin_to_db, Detect, EnvelopeFollower};
use studio_dsp::Smoother;

const TYPES: &[&str] = &["Bell", "Low Shelf", "High Shelf"];
const BANDS: usize = 4;
/// Samples between coefficient updates.
const SUB: usize = 16;
/// Dynamic gain per dB over the threshold (a 4:1-like slope), until the range is used up.
const SLOPE: f32 = 0.75;
/// Soft knee width around the threshold, in dB.
const KNEE: f32 = 6.0;
/// Total band gain (static + dynamic) is kept within this, in dB.
const MAX_GAIN: f32 = 24.0;
/// Coefficients are only recomputed when the band gain moved by more than this, in dB.
const EPS_DB: f32 = 0.01;
/// Static gain and output glide time, ms.
const GLIDE_MS: f32 = 10.0;

macro_rules! band_params {
    ($(($n:literal, $group:literal, $ty:literal, $freq:literal, $q:literal)),*) => {
        &[
            $(
                ParamInfo::new(concat!("b", $n, "_on"), "On", 0.0, 1.0, 1.0, Unit::Toggle)
                    .group($group),
                ParamInfo::choice(concat!("b", $n, "_type"), "Type", TYPES, $ty).group($group),
                ParamInfo::new(concat!("b", $n, "_freq"), "Freq", 20.0, 20_000.0, $freq, Unit::Hz)
                    .group($group),
                ParamInfo::new(concat!("b", $n, "_q"), "Q", 0.1, 10.0, $q, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("b", $n, "_gain"), "Gain", -18.0, 18.0, 0.0, Unit::Db)
                    .group($group),
                ParamInfo::new(
                    concat!("b", $n, "_threshold"), "Threshold", -60.0, 0.0, -24.0, Unit::Db,
                )
                .group($group),
                ParamInfo::new(concat!("b", $n, "_range"), "Range", -18.0, 18.0, 0.0, Unit::Db)
                    .group($group),
                ParamInfo::new(concat!("b", $n, "_attack"), "Attack", 0.1, 100.0, 5.0, Unit::Ms)
                    .group($group),
                ParamInfo::new(
                    concat!("b", $n, "_release"), "Release", 5.0, 1000.0, 100.0, Unit::Ms,
                )
                .group($group),
            )*
            ParamInfo::new("link", "Stereo Link", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
            ParamInfo::new("output", "Output", -18.0, 18.0, 0.0, Unit::Db).group("Output"),
        ]
    };
}

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.dynamic_eq",
    name: "Dynamic EQ",
    role: DeviceRole::Effect,
    category: "EQ",
    description: "Four-band dynamic EQ: bells and shelves that cut or boost only when their band gets loud, keyed by the input or a sidechain.",
    params: band_params![
        ("1", "Band 1", 1, 100.0, 0.71),
        ("2", "Band 2", 0, 500.0, 1.0),
        ("3", "Band 3", 0, 2500.0, 1.0),
        ("4", "Band 4", 2, 8000.0, 0.71)
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "De-Harsh Vocal",
        tags: &["vocal", "harsh", "resonance", "smooth"],
        params: &[
            ("b3_type", 0.0),
            ("b3_freq", 3200.0),
            ("b3_q", 2.5),
            ("b3_threshold", -30.0),
            ("b3_range", -6.0),
            ("b3_attack", 2.0),
            ("b3_release", 80.0),
        ],
    },
    Preset {
        name: "De-Ess",
        tags: &["vocal", "sibilance", "de-ess"],
        params: &[
            ("b4_type", 0.0),
            ("b4_freq", 7000.0),
            ("b4_q", 2.0),
            ("b4_threshold", -32.0),
            ("b4_range", -9.0),
            ("b4_attack", 0.5),
            ("b4_release", 50.0),
        ],
    },
    Preset {
        name: "Tame Boomy Bass",
        tags: &["bass", "boomy", "low end", "control"],
        params: &[
            ("b1_type", 0.0),
            ("b1_freq", 120.0),
            ("b1_q", 1.2),
            ("b1_threshold", -24.0),
            ("b1_range", -6.0),
            ("b1_attack", 10.0),
            ("b1_release", 150.0),
        ],
    },
    Preset {
        name: "Kick Ducks Bass",
        tags: &["sidechain", "bass", "kick", "ducking", "low end"],
        params: &[
            ("b1_type", 0.0),
            ("b1_freq", 60.0),
            ("b1_q", 1.0),
            ("b1_threshold", -30.0),
            ("b1_range", -9.0),
            ("b1_attack", 1.0),
            ("b1_release", 80.0),
            ("link", 1.0),
        ],
    },
    Preset {
        name: "Dynamic Air",
        tags: &["air", "bright", "enhance", "vocal", "master"],
        params: &[
            ("b4_type", 2.0),
            ("b4_freq", 10_000.0),
            ("b4_q", 0.71),
            ("b4_gain", 1.0),
            ("b4_threshold", -40.0),
            ("b4_range", 4.0),
            ("b4_attack", 5.0),
            ("b4_release", 150.0),
        ],
    },
    Preset {
        name: "Mastering Mud Control",
        tags: &["master", "mud", "bus", "subtle"],
        params: &[
            ("b2_type", 0.0),
            ("b2_freq", 300.0),
            ("b2_q", 1.0),
            ("b2_threshold", -20.0),
            ("b2_range", -3.0),
            ("b2_attack", 20.0),
            ("b2_release", 200.0),
            ("link", 1.0),
        ],
    },
    Preset {
        name: "Drum Snap",
        tags: &["drums", "snare", "transient", "enhance"],
        params: &[
            ("b3_type", 0.0),
            ("b3_freq", 4000.0),
            ("b3_q", 1.5),
            ("b3_threshold", -30.0),
            ("b3_range", 5.0),
            ("b3_attack", 0.5),
            ("b3_release", 40.0),
        ],
    },
    Preset {
        name: "Guitar Resonance Tamer",
        tags: &["guitar", "resonance", "harsh", "mid"],
        params: &[
            ("b2_type", 0.0),
            ("b2_freq", 1800.0),
            ("b2_q", 4.0),
            ("b2_threshold", -28.0),
            ("b2_range", -7.0),
            ("b2_attack", 3.0),
            ("b2_release", 100.0),
            ("b3_type", 0.0),
            ("b3_freq", 3600.0),
            ("b3_q", 4.0),
            ("b3_threshold", -28.0),
            ("b3_range", -5.0),
        ],
    },
];

struct Band {
    on: bool,
    shape: Shape,
    freq: f32,
    q: f32,
    gain: f32,
    /// The static gain the filters use (dB), gliding to `gain` at the SUB rate.
    glide: f32,
    threshold: f32,
    range: f32,
    attack: f32,
    release: f32,
    /// Band pass feeding the detector, per channel.
    det: [Biquad; 2],
    env: [EnvelopeFollower; 2],
    eq: [Biquad; 2],
    /// Gain the EQ filters were last computed for, per channel.
    cur_db: [f32; 2],
    dirty: bool,
}

impl Band {
    fn new(shape: Shape, freq: f32, q: f32, sr: f32) -> Self {
        let mut b = Self {
            on: true,
            shape,
            freq,
            q,
            gain: 0.0,
            glide: 0.0,
            threshold: -24.0,
            range: 0.0,
            attack: 5.0,
            release: 100.0,
            det: [Biquad::new(); 2],
            env: [
                EnvelopeFollower::new(5.0, 100.0, Detect::Peak, sr),
                EnvelopeFollower::new(5.0, 100.0, Detect::Peak, sr),
            ],
            eq: [Biquad::new(); 2],
            cur_db: [0.0; 2],
            dirty: true,
        };
        b.update(sr);
        b
    }

    fn update(&mut self, sr: f32) {
        for d in &mut self.det {
            d.set_bandpass(self.freq, self.q.max(0.5), sr);
        }
        for e in &mut self.env {
            e.set_times(self.attack, self.release, sr);
        }
        self.dirty = true;
    }

    /// Q for the EQ filter: shelves are kept at or under 1, above which the cookbook shelf
    /// grows a resonant bump that, at full gain, rings far past the set gain.
    fn filter_q(&self) -> f32 {
        match self.shape {
            Shape::Peak => self.q,
            _ => self.q.min(1.0),
        }
    }

    /// Dynamic gain (dB) for a detected band level (dB): soft knee, then `SLOPE` dB per dB
    /// over the threshold, capped at the range and signed like it.
    #[inline]
    fn dynamic_db(&self, level_db: f32) -> f32 {
        let over = level_db - self.threshold;
        let h = KNEE * 0.5;
        let over = if over <= -h {
            0.0
        } else if over < h {
            (over + h) * (over + h) / (2.0 * KNEE)
        } else {
            over
        };
        (over * SLOPE).min(self.range.abs()) * self.range.signum()
    }

    fn reset(&mut self) {
        self.det
            .iter_mut()
            .chain(self.eq.iter_mut())
            .for_each(Biquad::reset);
        self.env.iter_mut().for_each(EnvelopeFollower::reset);
        self.glide = self.gain;
        self.dirty = true;
    }
}

pub struct DynamicEq {
    sr: f32,
    bands: [Band; BANDS],
    link: f32,
    /// Linear output gain, smoothed per sample so automating it does not step per block.
    output: Smoother,
    /// Static gain glide coefficient per SUB samples.
    glide_a: f32,
    /// Samples until the next coefficient update, counted across blocks so the sound does not
    /// depend on the block size.
    countdown: usize,
}

impl DynamicEq {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate;
        Self {
            sr,
            bands: [
                Band::new(Shape::LowShelf, 100.0, 0.71, sr),
                Band::new(Shape::Peak, 500.0, 1.0, sr),
                Band::new(Shape::Peak, 2500.0, 1.0, sr),
                Band::new(Shape::HighShelf, 8000.0, 0.71, sr),
            ],
            link: 1.0,
            output: Smoother::new(1.0, GLIDE_MS, sr),
            glide_a: (-(SUB as f32) / (GLIDE_MS * 0.001 * sr)).exp(),
            countdown: 0,
        }
    }

    /// Sets the EQ filters of every band from its static gain and current envelopes.
    fn update_gains(&mut self) {
        let (sr, link, glide_a) = (self.sr, self.link, self.glide_a);
        for b in self.bands.iter_mut().filter(|b| b.on) {
            b.glide = b.gain + (b.glide - b.gain) * glide_a;
            if (b.glide - b.gain).abs() < 1e-3 {
                b.glide = b.gain;
            }
            let own = [b.env[0].value(), b.env[1].value()];
            let max = own[0].max(own[1]);
            let mut target = [0.0; 2];
            for ch in 0..2 {
                let level = own[ch] + (max - own[ch]) * link;
                target[ch] = (b.glide + b.dynamic_db(lin_to_db(level))).clamp(-MAX_GAIN, MAX_GAIN);
            }
            let changed = |ch: usize| b.dirty || (target[ch] - b.cur_db[ch]).abs() > EPS_DB;
            let (c0, c1) = (changed(0), changed(1));
            if c0 && c1 && (target[0] - target[1]).abs() <= EPS_DB {
                let c = Coeffs::new(b.shape, b.freq, b.filter_q(), target[0], sr);
                b.eq[0].set_coeffs(c);
                b.eq[1].set_coeffs(c);
                b.cur_db = [target[0]; 2];
            } else {
                for (ch, c) in [c0, c1].into_iter().enumerate() {
                    if c {
                        b.eq[ch].set_coeffs(Coeffs::new(
                            b.shape,
                            b.freq,
                            b.filter_q(),
                            target[ch],
                            sr,
                        ));
                        b.cur_db[ch] = target[ch];
                    }
                }
            }
            b.dirty = false;
        }
    }

    /// The EQ, detecting on `key` when given (a sidechain) or on the input.
    fn run(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let n = left.len().min(right.len());
        let mut start = 0;
        while start < n {
            if self.countdown == 0 {
                self.update_gains();
                self.countdown = SUB;
            }
            let end = (start + self.countdown).min(n);
            self.countdown -= end - start;
            for i in start..end {
                let (mut l, mut r) = (left[i], right[i]);
                let (kl, kr) = match key {
                    Some((a, b)) => (
                        a.get(i).copied().unwrap_or(0.0),
                        b.get(i).copied().unwrap_or(0.0),
                    ),
                    None => (l, r),
                };
                for b in self.bands.iter_mut().filter(|b| b.on) {
                    b.env[0].process(b.det[0].process(kl));
                    b.env[1].process(b.det[1].process(kr));
                    l = b.eq[0].process(l);
                    r = b.eq[1].process(r);
                }
                let g = self.output.next();
                left[i] = l * g;
                right[i] = r * g;
            }
            start = end;
        }
    }
}

impl Effect for DynamicEq {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "link" => self.link = value.clamp(0.0, 1.0),
            "output" => self.output.target = db_to_gain(value.clamp(-18.0, 18.0)),
            _ => {
                let Some((band, name)) = id.strip_prefix('b').and_then(|s| s.split_once('_'))
                else {
                    return;
                };
                let Some(b) = band
                    .parse::<usize>()
                    .ok()
                    .filter(|i| (1..=BANDS).contains(i))
                    .map(|i| &mut self.bands[i - 1])
                else {
                    return;
                };
                match name {
                    "on" => {
                        let on = value >= 0.5;
                        if on && !b.on {
                            b.reset();
                        }
                        b.on = on;
                    }
                    "type" => {
                        b.shape = match value.round() as i32 {
                            1 => Shape::LowShelf,
                            2 => Shape::HighShelf,
                            _ => Shape::Peak,
                        }
                    }
                    "freq" => b.freq = value.clamp(20.0, 20_000.0),
                    "q" => b.q = value.clamp(0.1, 10.0),
                    "gain" => b.gain = value.clamp(-18.0, 18.0),
                    "threshold" => b.threshold = value.clamp(-60.0, 0.0),
                    "range" => b.range = value.clamp(-18.0, 18.0),
                    "attack" => b.attack = value.clamp(0.1, 100.0),
                    "release" => b.release = value.clamp(5.0, 1000.0),
                    _ => return,
                }
                b.update(self.sr);
            }
        }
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
        self.run(left, right, Some((key_left, key_right)));
    }

    fn reset(&mut self) {
        self.bands.iter_mut().for_each(Band::reset);
        self.countdown = 0;
        self.output.snap();
    }

    fn gain_reduction_db(&self) -> f32 {
        // The band that its own loudness turns down furthest, without the gain set on it.
        let red = self
            .bands
            .iter()
            .filter(|b| b.on)
            .fold(0.0f32, |m, b| m.max(b.glide - b.cur_db[0].min(b.cur_db[1])));
        if red.is_finite() {
            red
        } else {
            0.0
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
    const N: usize = 24_000;

    fn sine(freq: f32, amp: f32) -> Vec<f32> {
        (0..N)
            .map(|i| amp * (studio_dsp::TAU * freq * i as f32 / SR).sin())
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

    /// Gain in dB at `freq` for a sine of amplitude `amp`, optionally keyed by `key`.
    fn change_db(d: &mut DynamicEq, freq: f32, amp: f32, key: Option<&[f32]>) -> f32 {
        let x = sine(freq, amp);
        let (mut l, mut r) = (x.clone(), x.clone());
        d.reset();
        // Odd block size, to exercise sub-blocks that straddle block edges.
        for (i, (bl, br)) in l.chunks_mut(100).zip(r.chunks_mut(100)).enumerate() {
            match key {
                Some(k) => {
                    let k = &k[i * 100..i * 100 + bl.len()];
                    d.process_sidechain(bl, br, k, k);
                }
                None => d.process(bl, br),
            }
        }
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        20.0 * (bin(&l, freq) / bin(&x, freq)).log10()
    }

    /// Band 2 as a dynamic bell at 3 kHz, the other bands off.
    fn one_band() -> DynamicEq {
        let mut d = DynamicEq::new(SR);
        for b in ["b1", "b3", "b4"] {
            d.set_param(&format!("{b}_on"), 0.0);
        }
        d.set_param("b2_type", 0.0);
        d.set_param("b2_freq", 3000.0);
        d.set_param("b2_q", 2.0);
        d.set_param("b2_attack", 1.0);
        d.set_param("b2_release", 50.0);
        d
    }

    #[test]
    fn static_bell_boosts_at_its_freq() {
        let mut d = one_band();
        d.set_param("b2_gain", 9.0);
        let g = change_db(&mut d, 3000.0, 0.1, None);
        assert!((g - 9.0).abs() < 0.2, "{g}");
        // Far from the band: untouched.
        let far = change_db(&mut d, 100.0, 0.1, None);
        assert!(far.abs() < 0.1, "{far}");
    }

    #[test]
    fn negative_range_cuts_loud_tones_only() {
        let mut d = one_band();
        d.set_param("b2_gain", 3.0);
        d.set_param("b2_threshold", -30.0);
        d.set_param("b2_range", -12.0);
        // Loud (-6 dBFS, 24 dB over): static + range.
        let loud = change_db(&mut d, 3000.0, 0.5, None);
        assert!((loud - -9.0).abs() < 0.5, "{loud}");
        // Quiet (-46 dBFS, under the threshold): static gain only.
        let quiet = change_db(&mut d, 3000.0, 0.005, None);
        assert!((quiet - 3.0).abs() < 0.2, "{quiet}");
        // A loud tone far from the band is untouched (the detector does not hear it).
        d.set_param("b2_gain", 0.0);
        let far = change_db(&mut d, 150.0, 0.5, None);
        assert!(far.abs() < 0.1, "{far}");
        // Positive range enhances.
        d.set_param("b2_range", 6.0);
        let up = change_db(&mut d, 3000.0, 0.5, None);
        assert!((up - 6.0).abs() < 0.5, "{up}");
    }

    #[test]
    fn sidechain_key_triggers_the_band() {
        let mut d = one_band();
        d.set_param("b2_freq", 80.0);
        d.set_param("b2_q", 1.0);
        d.set_param("b2_threshold", -30.0);
        d.set_param("b2_range", -9.0);
        assert!(d.accepts_sidechain());
        // A quiet bass on its own stays put...
        let alone = change_db(&mut d, 80.0, 0.01, None);
        assert!(alone.abs() < 0.2, "{alone}");
        // ...and ducks by the range while a loud kick-like key plays at the band.
        let key = sine(80.0, 0.8);
        let keyed = change_db(&mut d, 80.0, 0.01, Some(&key));
        assert!((keyed - -9.0).abs() < 0.6, "{keyed}");
        // A silent key leaves it alone even when the input itself is loud.
        let silent = vec![0.0; N];
        let loud = change_db(&mut d, 80.0, 0.5, Some(&silent));
        assert!(loud.abs() < 0.2, "{loud}");
    }

    #[test]
    fn finite_and_bounded_at_extremes() {
        let mut rng = studio_dsp::Rng::new(7);
        let noise: Vec<f32> = (0..9600).map(|_| rng.next_f32() * 0.5).collect();
        for ty in 0..3 {
            for (freq, q) in [(20.0, 0.1), (20_000.0, 10.0), (1000.0, 10.0)] {
                for (gain, range, att) in [(18.0, 18.0, 0.1), (-18.0, -18.0, 100.0)] {
                    let mut d = DynamicEq::new(SR);
                    for b in 1..=4 {
                        let p = |s: &str| format!("b{b}_{s}");
                        d.set_param(&p("type"), ty as f32);
                        d.set_param(&p("freq"), freq);
                        d.set_param(&p("q"), q);
                        d.set_param(&p("gain"), gain);
                        d.set_param(&p("range"), range);
                        d.set_param(&p("threshold"), -60.0);
                        d.set_param(&p("attack"), att);
                        d.set_param(&p("release"), 5.0);
                    }
                    d.set_param("link", 0.0);
                    let (mut l, mut r) = (noise.clone(), noise.clone());
                    r.reverse();
                    d.process(&mut l, &mut r);
                    let peak = l.iter().chain(&r).fold(0f32, |m, v| m.max(v.abs()));
                    // Four stacked bands at the +24 dB cap: 96 dB on 0.5 noise, with some
                    // headroom for noise peaks adding up; anything past that is a blow-up.
                    let bound = 2.0 * db_to_gain(4.0 * MAX_GAIN);
                    assert!(
                        peak.is_finite() && peak < bound,
                        "{ty} {freq} {gain}: {peak}"
                    );
                    // ...and stable: fed silence afterwards, the output dies away.
                    let (mut l, mut r) = (vec![0.0; 9600], vec![0.0; 9600]);
                    d.process(&mut l, &mut r);
                    let pk = |v: &[f32]| v.iter().fold(0f32, |m, x| m.max(x.abs()));
                    let (a, b) = (pk(&l[..2400]), pk(&l[7200..]));
                    assert!(
                        b.is_finite() && b <= a + 0.01,
                        "{ty} {freq} {q} {gain}: {a} -> {b}"
                    );
                }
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
