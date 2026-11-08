//! Wah pedal: the inductor-and-transistor resonant peak of a Cry Baby or a Vox, swept by the
//! pedal from a dark heel to a bright, nasal toe. The peak rides on top of a little of the
//! low end, as in the real circuit, so a closed wah is thick rather than thin. Four voicings
//! set the sweep range and how sharp the peak is. The pedal can be played (and automated)
//! by hand, opened by the playing dynamics (envelope: auto-wah, funk and quack), or rocked by
//! an LFO, free or in time with the song.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{Detect, EnvelopeFollower};
use studio_dsp::{Lfo, LfoShape, Smoother, Svf};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.wah",
    name: "Wah",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Wah pedal: Cry Baby, Vox, wide and bass voicings, played by the pedal \
                  (automate it), opened by the playing (auto-wah) or rocked by an LFO, free or \
                  tempo-synced.",
    params: &[
        ParamInfo::choice("model", "Model", MODELS, 0),
        ParamInfo::new("pedal", "Pedal", 0.0, 1.0, 0.5, Unit::Normal),
        ParamInfo::choice("control", "Control", &["Pedal", "Envelope", "LFO"], 0),
        ParamInfo::new("sens", "Sensitivity", 0.0, 1.0, 0.6, Unit::Normal).group("Envelope"),
        ParamInfo::new("attack", "Attack", 1.0, 100.0, 8.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("release", "Release", 20.0, 1_000.0, 150.0, Unit::Ms).group("Envelope"),
        ParamInfo::choice("direction", "Direction", &["Up", "Down"], 0).group("Envelope"),
        ParamInfo::new("rate", "Rate", 0.05, 10.0, 1.0, Unit::Hz).group("LFO"),
        ParamInfo::new("depth", "Depth", 0.0, 1.0, 0.8, Unit::Normal).group("LFO"),
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("LFO"),
        ParamInfo::choice("division", "Division", DIVISIONS, 3).group("LFO"),
        ParamInfo::new("output", "Output", -12.0, 12.0, 0.0, Unit::Db),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal),
    ],
};

const MODELS: &[&str] = &["Cry Baby", "Vox", "Wide", "Bass"];
/// Each voicing: (heel Hz, toe Hz, Q at the heel, Q at the toe, peak boost dB, low end kept).
const VOICINGS: [(f32, f32, f32, f32, f32, f32); 4] = [
    (380.0, 2_200.0, 3.0, 4.5, 6.0, 0.25),
    (450.0, 1_600.0, 4.5, 6.5, 7.0, 0.2),
    (280.0, 3_200.0, 4.0, 6.0, 6.0, 0.2),
    (170.0, 1_400.0, 2.5, 4.0, 5.0, 0.35),
];

const DIVISIONS: &[&str] = &[
    "2 bars", "1 bar", "1/2", "1/4", "1/8", "1/16", "1/4T", "1/8T",
];
const DIVISION_BEATS: [f32; 8] = [8.0, 4.0, 2.0, 1.0, 0.5, 0.25, 2.0 / 3.0, 1.0 / 3.0];
/// Filter coefficients are recomputed every this many samples.
const CONTROL_EVERY: usize = 8;

static PRESETS: &[Preset] = &[
    Preset {
        name: "Half-Cocked",
        tags: &["guitar", "rock", "nasal", "fixed"],
        params: &[("pedal", 0.65)],
    },
    Preset {
        name: "Funk Auto-Wah",
        tags: &["funk", "auto-wah", "guitar", "envelope"],
        params: &[
            ("control", 1.0),
            ("pedal", 0.05),
            ("sens", 0.8),
            ("attack", 5.0),
            ("release", 120.0),
        ],
    },
    Preset {
        name: "Bass Quack",
        tags: &["bass", "funk", "envelope"],
        params: &[
            ("model", 3.0),
            ("control", 1.0),
            ("pedal", 0.0),
            ("sens", 0.9),
            ("release", 200.0),
        ],
    },
    Preset {
        name: "Vox Vowel",
        tags: &["vox", "vocal", "guitar", "60s"],
        params: &[("model", 1.0), ("pedal", 0.45)],
    },
    Preset {
        name: "Synced Wah 1/8",
        tags: &["lfo", "sync", "rhythmic", "edm"],
        params: &[
            ("control", 2.0),
            ("sync", 1.0),
            ("division", 4.0),
            ("pedal", 0.5),
            ("depth", 0.9),
        ],
    },
    Preset {
        name: "Slow Rocking Pedal",
        tags: &["lfo", "slow", "psychedelic"],
        params: &[
            ("control", 2.0),
            ("rate", 0.4),
            ("pedal", 0.5),
            ("depth", 1.0),
            ("model", 2.0),
        ],
    },
    Preset {
        name: "Down Sweep Envelope",
        tags: &["envelope", "synth", "reverse"],
        params: &[
            ("control", 1.0),
            ("direction", 1.0),
            ("pedal", 1.0),
            ("sens", 0.7),
            ("release", 300.0),
        ],
    },
    Preset {
        name: "Clav Funk",
        tags: &["clav", "keys", "funk", "envelope"],
        params: &[
            ("control", 1.0),
            ("model", 2.0),
            ("pedal", 0.1),
            ("sens", 0.6),
            ("attack", 3.0),
            ("release", 80.0),
            ("mix", 0.85),
        ],
    },
];

pub struct Wah {
    sr: f32,
    model: usize,
    control: usize,
    sens: f32,
    /// Envelope attack and release, ms.
    times: (f32, f32),
    down: bool,
    rate: f32,
    depth: f32,
    sync: bool,
    division: usize,
    bpm: f32,
    mix: f32,
    pedal: Smoother,
    output: Smoother,
    env: EnvelopeFollower,
    lfo: Lfo,
    countdown: usize,
    position: f32,
    /// Band-pass gain normalised to the peak boost, and the low end kept.
    band_gain: f32,
    low_gain: f32,
    f: [Svf; 2],
}

impl Wah {
    pub fn new(sample_rate: f32) -> Self {
        let mut w = Self {
            sr: sample_rate,
            model: 0,
            control: 0,
            sens: 0.6,
            times: (8.0, 150.0),
            down: false,
            rate: 1.0,
            depth: 0.8,
            sync: false,
            division: 3,
            bpm: 120.0,
            mix: 1.0,
            pedal: Smoother::new(0.5, 10.0, sample_rate),
            output: Smoother::new(1.0, 20.0, sample_rate),
            env: EnvelopeFollower::new(8.0, 150.0, Detect::Peak, sample_rate),
            lfo: Lfo::new(LfoShape::Triangle),
            countdown: 0,
            position: 0.5,
            band_gain: 0.0,
            low_gain: 0.0,
            f: Default::default(),
        };
        w.update_rate();
        w.reset();
        w
    }

    fn update_rate(&mut self) {
        let hz = if self.sync {
            (self.bpm / 60.0 / DIVISION_BEATS[self.division]).min(10.0)
        } else {
            self.rate
        };
        self.lfo.set_rate(hz, self.sr);
    }

    /// Where the pedal effectively is (0 heel .. 1 toe), from the control source.
    fn target_position(&self, pedal: f32) -> f32 {
        let p = match self.control {
            1 => {
                // The envelope opens (or, Down, closes) the pedal from where it is set.
                let e = (self.env.value() * 4.0 * self.sens).min(1.0);
                if self.down {
                    pedal - e
                } else {
                    pedal + e
                }
            }
            2 => pedal + 0.5 * self.depth * self.lfo.value_at(0.0),
            _ => pedal,
        };
        p.clamp(0.0, 1.0)
    }

    fn update_filter(&mut self) {
        let (lo, hi, q_lo, q_hi, boost, low) = VOICINGS[self.model];
        let p = self.position;
        let hz = lo * (hi / lo).powf(p);
        let q = q_lo + (q_hi - q_lo) * p;
        // Svf: k = 2 - 1.98·resonance and Q = 1/k.
        let res = ((2.0 - 1.0 / q) / 1.98).clamp(0.0, 1.0);
        for f in &mut self.f {
            f.set(hz, res, self.sr);
        }
        self.band_gain = db_to_gain(boost) / q;
        self.low_gain = low;
    }
}

impl Effect for Wah {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "model" => self.model = value.round().clamp(0.0, 3.0) as usize,
            "pedal" => self.pedal.target = value.clamp(0.0, 1.0),
            "control" => self.control = value.round().clamp(0.0, 2.0) as usize,
            "sens" => self.sens = value.clamp(0.0, 1.0),
            "attack" | "release" => {
                if id == "attack" {
                    self.times.0 = value.clamp(1.0, 100.0);
                } else {
                    self.times.1 = value.clamp(20.0, 1_000.0);
                }
                self.env.set_times(self.times.0, self.times.1, self.sr);
            }
            "direction" => self.down = value >= 0.5,
            "rate" => self.rate = value.clamp(0.05, 10.0),
            "depth" => self.depth = value.clamp(0.0, 1.0),
            "sync" => self.sync = value >= 0.5,
            "division" => {
                self.division = value.round().clamp(0.0, (DIVISIONS.len() - 1) as f32) as usize
            }
            "output" => self.output.target = db_to_gain(value.clamp(-12.0, 12.0)),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update_rate();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
        self.update_rate();
    }

    /// Synced, the LFO is locked to the song: a cycle starts on every division from the top,
    /// wherever playback starts or loops.
    fn set_position(&mut self, beats: f64) {
        if self.sync && self.control == 2 {
            let cycles = beats / DIVISION_BEATS[self.division] as f64;
            self.lfo.set_phase(cycles.rem_euclid(1.0) as f32);
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let pedal = self.pedal.next();
            let out = self.output.next();
            self.env.process(0.5 * (*l + *r));
            self.lfo.advance();
            if self.countdown == 0 {
                // The pedal's own inertia: the effective position glides a little.
                let target = self.target_position(pedal);
                self.position += (target - self.position) * 0.35;
                self.update_filter();
                self.countdown = CONTROL_EVERY;
            }
            self.countdown -= 1;
            for (x, f) in [&mut *l, &mut *r].into_iter().zip(self.f.iter_mut()) {
                let o = f.process(*x);
                let wet = (o.band * self.band_gain + o.low * self.low_gain) * out;
                *x += (wet - *x) * self.mix;
            }
        }
    }

    fn reset(&mut self) {
        for f in &mut self.f {
            f.reset();
        }
        self.env.reset();
        self.lfo.set_phase(0.0);
        self.pedal.snap();
        self.output.snap();
        self.countdown = 0;
        self.position = self.target_position(self.pedal.value);
        self.update_filter();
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

    fn level(w: &mut Wah, hz: f32) -> f32 {
        let mut l = sine(9_600, hz, 0.2);
        let mut r = l.clone();
        w.process(&mut l, &mut r);
        (l[4_800..].iter().map(|x| x * x).sum::<f32>() / 4_800.0).sqrt()
    }

    #[test]
    fn the_pedal_moves_the_peak_from_heel_to_toe() {
        for model in 0..4 {
            let (lo, hi, ..) = VOICINGS[model];
            let mut w = Wah::new(SR);
            w.set_param("model", model as f32);
            w.set_param("pedal", 0.0);
            w.reset();
            let (heel_lo, heel_hi) = (level(&mut w, lo), level(&mut w, hi));
            w.set_param("pedal", 1.0);
            w.reset();
            let (toe_lo, toe_hi) = (level(&mut w, lo), level(&mut w, hi));
            assert!(
                heel_lo > 2.0 * heel_hi,
                "model {model} heel {heel_lo} {heel_hi}"
            );
            assert!(toe_hi > 2.0 * toe_lo, "model {model} toe {toe_lo} {toe_hi}");
            // The peak boosts, but not wildly.
            assert!(
                heel_lo > 0.2 && heel_lo < 0.8,
                "model {model} peak {heel_lo}"
            );
        }
    }

    #[test]
    fn the_envelope_opens_the_pedal_and_lets_it_close() {
        let mut w = Wah::new(SR);
        w.set_param("control", 1.0);
        w.set_param("pedal", 0.0);
        w.set_param("sens", 1.0);
        w.reset();
        let mut l = sine(4_800, 220.0, 0.5);
        let mut r = l.clone();
        w.process(&mut l, &mut r);
        assert!(w.position > 0.8, "loud playing left it at {}", w.position);
        let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
        w.process(&mut l, &mut r);
        assert!(w.position < 0.05, "silence left it at {}", w.position);
        // Down closes from a toe-down pedal instead.
        w.set_param("direction", 1.0);
        w.set_param("pedal", 1.0);
        w.reset();
        let mut l = sine(4_800, 220.0, 0.5);
        let mut r = l.clone();
        w.process(&mut l, &mut r);
        assert!(w.position < 0.2, "down left it at {}", w.position);
    }

    #[test]
    fn synced_lfo_follows_the_tempo_and_presets_are_sane() {
        let mut w = Wah::new(SR);
        w.set_param("control", 2.0);
        w.set_param("sync", 1.0);
        w.set_param("division", 3.0); // a quarter note
        w.set_tempo(120.0);
        w.reset();
        let (mut l, mut r) = (vec![0.0; 6_000], vec![0.0; 6_000]);
        w.process(&mut l, &mut r);
        assert!((w.lfo.phase() - 0.25).abs() < 1e-3, "{}", w.lfo.phase());
        // And it locks to the song position: 2.5 beats in is half a quarter-note cycle.
        w.set_position(2.5);
        assert!((w.lfo.phase() - 0.5).abs() < 1e-6, "{}", w.lfo.phase());

        for p in PRESETS {
            let mut w = Wah::new(SR);
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
                w.set_param(id, *v);
            }
            w.set_tempo(120.0);
            w.reset();
            let mut l = sine(24_000, 196.0, 0.8);
            let mut r = l.clone();
            w.process(&mut l, &mut r);
            let rms = (l.iter().map(|x| x * x).sum::<f32>() / 24e3).sqrt();
            assert!(rms > 0.05, "{} is silent: {rms}", p.name);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 3.0));
            let (mut l, mut r) = (vec![0.0; 9_600], vec![0.0; 9_600]);
            w.process(&mut l, &mut r);
            let tail = l[4_800..]
                .iter()
                .chain(&r[4_800..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-4, "{} tail {tail}", p.name);
        }
    }
}
