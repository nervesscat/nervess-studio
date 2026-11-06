//! Channel Strip: one channel of a large-format console. Input trim into a preamp with gentle,
//! asymmetric saturation (oversampled 2x), variable high-pass (12 or 18 dB/oct) and low-pass
//! filters, a four-band EQ (switchable shelf/bell outer bands, two parametric mids), a
//! stereo-linked compressor with a fast-attack switch, a gate/expander, and output trim with
//! phase invert. The dynamics can run before or after the EQ.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::biquad::Biquad;
use studio_dsp::follower::{db_to_lin, lin_to_db, time_coeff, GainComputer};
use studio_dsp::oversample::Oversampler;
use studio_dsp::saturate::tanh_fast;
use studio_dsp::{OnePole, Smoother};

const SLOPES: &[&str] = &["12 dB/oct", "18 dB/oct"];
const GATE_MODES: &[&str] = &["Expander", "Gate"];
const BUTTERWORTH: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Below this the high-pass is out of circuit; above `LPF_OFF` the low-pass is.
const HPF_OFF: f32 = 20.5;
const LPF_OFF: f32 = 21_500.0;
/// Compressor threshold at which the compressor is out of circuit.
const COMP_OFF: f32 = 9.9;
/// Gate threshold at which the gate is out of circuit.
const GATE_OFF: f32 = -79.9;
/// EQ band gains glide and their coefficients are recomputed every this many samples.
const EQ_STEP: usize = 16;
/// Asymmetry of the preamp's transfer curve (adds even harmonics when driven).
const PRE_BIAS: f32 = 0.2;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.channel_strip",
    name: "Channel Strip",
    role: DeviceRole::Effect,
    category: "Channel",
    description: "Large-format console channel: preamp drive, high/low-pass filters, four-band EQ, compressor, gate/expander and output trim, with a dynamics-before-EQ switch.",
    params: &[
        ParamInfo::new("input", "Input Trim", -24.0, 24.0, 0.0, Unit::Db).group("Input"),
        ParamInfo::new("drive", "Drive", 0.0, 24.0, 0.0, Unit::Db).group("Input"),
        ParamInfo::new("hpf", "High-Pass", 20.0, 500.0, 20.0, Unit::Hz).group("Filters"),
        ParamInfo::choice("hpf_slope", "HPF Slope", SLOPES, 1).group("Filters"),
        ParamInfo::new("lpf", "Low-Pass", 1500.0, 22_000.0, 22_000.0, Unit::Hz).group("Filters"),
        ParamInfo::new("lf_gain", "LF Gain", -15.0, 15.0, 0.0, Unit::Db).group("EQ"),
        ParamInfo::new("lf_freq", "LF Freq", 30.0, 450.0, 100.0, Unit::Hz).group("EQ"),
        ParamInfo::new("lf_bell", "LF Bell", 0.0, 1.0, 0.0, Unit::Toggle).group("EQ"),
        ParamInfo::new("lmf_gain", "LMF Gain", -18.0, 18.0, 0.0, Unit::Db).group("EQ"),
        ParamInfo::new("lmf_freq", "LMF Freq", 200.0, 2500.0, 600.0, Unit::Hz).group("EQ"),
        ParamInfo::new("lmf_q", "LMF Q", 0.3, 4.0, 1.0, Unit::Generic).group("EQ"),
        ParamInfo::new("hmf_gain", "HMF Gain", -18.0, 18.0, 0.0, Unit::Db).group("EQ"),
        ParamInfo::new("hmf_freq", "HMF Freq", 600.0, 7000.0, 2500.0, Unit::Hz).group("EQ"),
        ParamInfo::new("hmf_q", "HMF Q", 0.3, 4.0, 1.0, Unit::Generic).group("EQ"),
        ParamInfo::new("hf_gain", "HF Gain", -15.0, 15.0, 0.0, Unit::Db).group("EQ"),
        ParamInfo::new("hf_freq", "HF Freq", 1500.0, 16_000.0, 8000.0, Unit::Hz).group("EQ"),
        ParamInfo::new("hf_bell", "HF Bell", 0.0, 1.0, 0.0, Unit::Toggle).group("EQ"),
        ParamInfo::new("comp_threshold", "Threshold", -40.0, 10.0, 10.0, Unit::Db)
            .group("Dynamics"),
        ParamInfo::new("comp_ratio", "Ratio", 1.0, 20.0, 4.0, Unit::Ratio).group("Dynamics"),
        ParamInfo::new("comp_release", "Release", 50.0, 4000.0, 200.0, Unit::Ms)
            .group("Dynamics"),
        ParamInfo::new("comp_fast", "Fast Attack", 0.0, 1.0, 0.0, Unit::Toggle).group("Dynamics"),
        ParamInfo::new("gate_threshold", "Threshold", -80.0, 0.0, -80.0, Unit::Db).group("Gate"),
        ParamInfo::new("gate_range", "Range", 0.0, 40.0, 20.0, Unit::Db).group("Gate"),
        ParamInfo::new("gate_release", "Release", 50.0, 4000.0, 250.0, Unit::Ms).group("Gate"),
        ParamInfo::choice("gate_mode", "Mode", GATE_MODES, 0).group("Gate"),
        ParamInfo::new("dyn_pre_eq", "Dynamics Pre EQ", 0.0, 1.0, 0.0, Unit::Toggle)
            .group("Output"),
        ParamInfo::new("phase", "Phase Invert", 0.0, 1.0, 0.0, Unit::Toggle).group("Output"),
        ParamInfo::new("output", "Output Trim", -24.0, 24.0, 0.0, Unit::Db).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Lead Vocal",
        tags: &["vocal", "presence", "smooth"],
        params: &[
            ("drive", 4.0),
            ("hpf", 90.0),
            ("lmf_gain", -2.5),
            ("lmf_freq", 350.0),
            ("lmf_q", 1.2),
            ("hmf_gain", 2.5),
            ("hmf_freq", 3200.0),
            ("hmf_q", 0.8),
            ("hf_gain", 3.0),
            ("hf_freq", 10_000.0),
            ("comp_threshold", -18.0),
            ("comp_ratio", 3.0),
            ("comp_release", 150.0),
            ("output", 3.0),
        ],
    },
    Preset {
        name: "Kick Punch",
        tags: &["kick", "drums", "punch"],
        params: &[
            ("hpf", 30.0),
            ("lpf", 12_000.0),
            ("lf_gain", 5.0),
            ("lf_freq", 60.0),
            ("lf_bell", 1.0),
            ("lmf_gain", -6.0),
            ("lmf_freq", 380.0),
            ("lmf_q", 1.5),
            ("hmf_gain", 4.0),
            ("hmf_freq", 3500.0),
            ("hmf_q", 1.5),
            ("comp_threshold", -14.0),
            ("comp_ratio", 4.0),
            ("comp_release", 100.0),
            ("gate_threshold", -40.0),
            ("gate_range", 30.0),
            ("gate_release", 150.0),
            ("gate_mode", 1.0),
            ("dyn_pre_eq", 1.0),
        ],
    },
    Preset {
        name: "Snare Crack",
        tags: &["snare", "drums", "crack", "punch"],
        params: &[
            ("drive", 6.0),
            ("hpf", 80.0),
            ("lf_gain", 3.0),
            ("lf_freq", 200.0),
            ("lf_bell", 1.0),
            ("lmf_gain", -3.0),
            ("lmf_freq", 600.0),
            ("hmf_gain", 4.0),
            ("hmf_freq", 4500.0),
            ("hmf_q", 1.2),
            ("hf_gain", 3.0),
            ("hf_freq", 12_000.0),
            ("comp_threshold", -16.0),
            ("comp_ratio", 5.0),
            ("comp_fast", 1.0),
            ("comp_release", 120.0),
            ("gate_threshold", -35.0),
            ("gate_range", 18.0),
            ("gate_release", 200.0),
        ],
    },
    Preset {
        name: "Bass DI",
        tags: &["bass", "di", "even", "warm"],
        params: &[
            ("drive", 8.0),
            ("hpf", 35.0),
            ("lpf", 9000.0),
            ("lf_gain", 3.0),
            ("lf_freq", 80.0),
            ("lmf_gain", -3.0),
            ("lmf_freq", 250.0),
            ("hmf_gain", 3.0),
            ("hmf_freq", 1000.0),
            ("hmf_q", 1.5),
            ("comp_threshold", -20.0),
            ("comp_ratio", 6.0),
            ("comp_release", 250.0),
            ("output", 4.0),
        ],
    },
    Preset {
        name: "Acoustic Guitar",
        tags: &["acoustic", "guitar", "sparkle"],
        params: &[
            ("hpf", 100.0),
            ("lmf_gain", -3.0),
            ("lmf_freq", 250.0),
            ("lmf_q", 1.0),
            ("hmf_gain", 1.5),
            ("hmf_freq", 2500.0),
            ("hf_gain", 4.0),
            ("hf_freq", 12_000.0),
            ("comp_threshold", -16.0),
            ("comp_ratio", 2.5),
            ("comp_release", 300.0),
            ("output", 2.0),
        ],
    },
    Preset {
        name: "Overheads",
        tags: &["overheads", "drums", "cymbals", "air"],
        params: &[
            ("hpf", 150.0),
            ("hpf_slope", 0.0),
            ("lmf_gain", -2.0),
            ("lmf_freq", 400.0),
            ("hmf_gain", -2.0),
            ("hmf_freq", 3000.0),
            ("hmf_q", 2.0),
            ("hf_gain", 4.0),
            ("hf_freq", 12_000.0),
            ("comp_threshold", -12.0),
            ("comp_ratio", 2.0),
            ("comp_release", 400.0),
        ],
    },
    Preset {
        name: "Synth Bus",
        tags: &["synth", "bus", "glue"],
        params: &[
            ("drive", 6.0),
            ("hpf", 40.0),
            ("lf_gain", 2.0),
            ("lf_freq", 120.0),
            ("hmf_gain", -1.5),
            ("hmf_freq", 2000.0),
            ("hmf_q", 0.7),
            ("hf_gain", 2.0),
            ("hf_freq", 9000.0),
            ("comp_threshold", -10.0),
            ("comp_ratio", 2.0),
            ("comp_release", 300.0),
        ],
    },
    Preset {
        name: "Console Warmth",
        tags: &["console", "warm", "subtle", "saturation"],
        params: &[
            ("drive", 12.0),
            ("lf_gain", 1.0),
            ("lf_freq", 100.0),
            ("hf_gain", -1.0),
            ("hf_freq", 14_000.0),
        ],
    },
    Preset {
        name: "Tom Gate",
        tags: &["toms", "drums", "gate"],
        params: &[
            ("hpf", 60.0),
            ("lf_gain", 3.0),
            ("lf_freq", 100.0),
            ("lf_bell", 1.0),
            ("lmf_gain", -5.0),
            ("lmf_freq", 500.0),
            ("lmf_q", 1.5),
            ("hmf_gain", 3.0),
            ("hmf_freq", 4000.0),
            ("gate_threshold", -30.0),
            ("gate_range", 40.0),
            ("gate_release", 300.0),
            ("gate_mode", 1.0),
            ("dyn_pre_eq", 1.0),
        ],
    },
];

/// The preamp's transfer curve: tanh with a bias offset (removed at rest), so the halves
/// saturate unevenly, scaled by `norm` to keep the level roughly matched across drive.
#[inline]
fn preamp(x: f32, gain: f32, norm: f32) -> f32 {
    (tanh_fast(x * gain + PRE_BIAS) - tanh_fast(PRE_BIAS)) * norm
}

/// Filters and EQ of one channel.
#[derive(Clone)]
struct Channel {
    os: Oversampler,
    dc: OnePole,
    hp1: OnePole,
    hp2: Biquad,
    lp: Biquad,
    eq: [Biquad; 4],
}

impl Channel {
    fn new(sr: f32) -> Self {
        Self {
            os: Oversampler::new(2),
            dc: OnePole::new(5.0, sr),
            hp1: OnePole::new(20.0, sr),
            hp2: Biquad::new(),
            lp: Biquad::new(),
            eq: [Biquad::new(); 4],
        }
    }

    fn reset(&mut self) {
        self.os.reset();
        self.dc.reset();
        self.hp1.reset();
        self.hp2.reset();
        self.lp.reset();
        self.eq.iter_mut().for_each(Biquad::reset);
    }
}

pub struct ChannelStrip {
    sr: f32,
    // Parameters.
    input_db: f32,
    drive_db: f32,
    hpf: f32,
    hpf_18: bool,
    lpf: f32,
    lf: (f32, f32, bool),
    lmf: (f32, f32, f32),
    hmf: (f32, f32, f32),
    hf: (f32, f32, bool),
    comp_threshold: f32,
    comp_ratio: f32,
    comp_release: f32,
    comp_fast: bool,
    gate_threshold: f32,
    gate_range: f32,
    gate_release: f32,
    gate_hard: bool,
    dyn_pre_eq: bool,
    phase: bool,
    output_db: f32,
    // Derived.
    /// Linear input and output trims, smoothed per sample so automating them does not step
    /// per block.
    input: Smoother,
    drive: f32,
    drive_norm: f32,
    output: Smoother,
    /// LF, LMF, HMF and HF gains in dB, gliding at the EQ_STEP rate.
    eq_gain: [Smoother; 4],
    /// Samples until the next EQ coefficient update.
    eq_count: usize,
    curve: GainComputer,
    comp_att: f32,
    comp_rel: f32,
    gate_det_rel: f32,
    gate_att: f32,
    gate_rel: f32,
    // State.
    ch: [Channel; 2],
    /// Compressor gain reduction in dB (positive), stereo-linked.
    comp_red: f32,
    /// Gate detector level (linear) and attenuation in dB (positive).
    gate_env: f32,
    gate_red: f32,
    gate_open: bool,
}

impl ChannelStrip {
    pub fn new(sample_rate: f32) -> Self {
        let mut s = Self {
            sr: sample_rate,
            input_db: 0.0,
            drive_db: 0.0,
            hpf: 20.0,
            hpf_18: true,
            lpf: 22_000.0,
            lf: (0.0, 100.0, false),
            lmf: (0.0, 600.0, 1.0),
            hmf: (0.0, 2500.0, 1.0),
            hf: (0.0, 8000.0, false),
            comp_threshold: 10.0,
            comp_ratio: 4.0,
            comp_release: 200.0,
            comp_fast: false,
            gate_threshold: -80.0,
            gate_range: 20.0,
            gate_release: 250.0,
            gate_hard: false,
            dyn_pre_eq: false,
            phase: false,
            output_db: 0.0,
            input: Smoother::new(1.0, 10.0, sample_rate),
            drive: 1.0,
            drive_norm: 1.0,
            output: Smoother::new(1.0, 10.0, sample_rate),
            eq_gain: std::array::from_fn(|_| {
                Smoother::new(0.0, 10.0, sample_rate / EQ_STEP as f32)
            }),
            eq_count: 0,
            curve: GainComputer::default(),
            comp_att: 0.0,
            comp_rel: 0.0,
            gate_det_rel: 0.0,
            gate_att: 0.0,
            gate_rel: 0.0,
            ch: [Channel::new(sample_rate), Channel::new(sample_rate)],
            comp_red: 0.0,
            gate_env: 0.0,
            gate_red: 0.0,
            gate_open: false,
        };
        s.update();
        s.snap();
        s
    }

    /// Settles every glide on its target.
    fn snap(&mut self) {
        self.input.snap();
        self.output.snap();
        self.eq_gain.iter_mut().for_each(Smoother::snap);
        self.set_eq();
    }

    /// The four EQ bands' coefficients at the current (gliding) gains.
    fn set_eq(&mut self) {
        let sr = self.sr;
        let (lf, lmf, hmf, hf) = (self.lf, self.lmf, self.hmf, self.hf);
        let g = self.eq_gain.each_ref().map(|s| s.value);
        for c in &mut self.ch {
            if lf.2 {
                c.eq[0].set_peak(lf.1, 0.9, g[0], sr);
            } else {
                c.eq[0].set_low_shelf(lf.1, BUTTERWORTH, g[0], sr);
            }
            c.eq[1].set_peak(lmf.1, lmf.2, g[1], sr);
            c.eq[2].set_peak(hmf.1, hmf.2, g[2], sr);
            if hf.2 {
                c.eq[3].set_peak(hf.1, 0.9, g[3], sr);
            } else {
                c.eq[3].set_high_shelf(hf.1, BUTTERWORTH, g[3], sr);
            }
        }
    }

    /// Moves the EQ gains one EQ_STEP along their glides, recomputing coefficients if moving.
    fn step_eq(&mut self) {
        let mut moving = false;
        for s in &mut self.eq_gain {
            if s.value != s.target {
                s.next();
                if (s.value - s.target).abs() < 1e-3 {
                    s.snap();
                }
                moving = true;
            }
        }
        if moving {
            self.set_eq();
        }
    }

    fn update(&mut self) {
        let sr = self.sr;
        self.input.target = db_to_gain(self.input_db);
        self.output.target = db_to_gain(self.output_db);
        self.drive = db_to_gain(self.drive_db);
        // Level-match for a typical -12 dBFS input, so drive changes colour more than level.
        let typical = 0.25;
        let swing = tanh_fast(typical * self.drive + PRE_BIAS) - tanh_fast(PRE_BIAS);
        self.drive_norm = typical / swing.max(1e-3);
        self.curve = GainComputer {
            threshold_db: self.comp_threshold,
            ratio: self.comp_ratio,
            knee_db: 2.0,
        };
        self.comp_att = time_coeff(if self.comp_fast { 0.1 } else { 3.0 }, sr);
        self.comp_rel = time_coeff(self.comp_release, sr);
        self.gate_det_rel = time_coeff(5.0, sr);
        self.gate_att = time_coeff(0.1, sr);
        self.gate_rel = time_coeff(self.gate_release, sr);
        for c in &mut self.ch {
            // 18 dB/oct is a third-order Butterworth: a first-order pole plus a Q = 1 pair.
            let q = if self.hpf_18 { 1.0 } else { BUTTERWORTH };
            c.hp1.set(self.hpf, sr);
            c.hp2.set_highpass(self.hpf, q, sr);
            c.lp.set_lowpass(self.lpf, BUTTERWORTH, sr);
        }
        for (s, g) in self
            .eq_gain
            .iter_mut()
            .zip([self.lf.0, self.lmf.0, self.hmf.0, self.hf.0])
        {
            s.target = g;
        }
        self.set_eq();
    }

    /// Compressor then gate on one stereo frame, both detectors linked.
    #[inline]
    fn dynamics(&mut self, l: f32, r: f32) -> (f32, f32) {
        let mut g = 1.0;
        // Out of circuit, the reduction still releases to nothing rather than jump off.
        if self.comp_threshold < COMP_OFF || self.comp_red > 1e-4 {
            let level = l.abs().max(r.abs());
            let target = if self.comp_threshold < COMP_OFF {
                -self.curve.gain_db(lin_to_db(level))
            } else {
                0.0
            };
            let a = if target > self.comp_red {
                self.comp_att
            } else {
                self.comp_rel
            };
            self.comp_red = target + (self.comp_red - target) * a;
            g = db_to_lin(-self.comp_red);
        }
        let (l, r) = (l * g, r * g);
        if self.gate_threshold > GATE_OFF {
            let level = l.abs().max(r.abs());
            // Instant attack, short release: a peak detector that rides over a cycle.
            self.gate_env = if level > self.gate_env {
                level
            } else {
                level + (self.gate_env - level) * self.gate_det_rel
            };
            let db = lin_to_db(self.gate_env);
            let target = if self.gate_hard {
                // A little hysteresis so it does not chatter at the threshold.
                let close_at = self.gate_threshold - 4.0;
                self.gate_open = db > self.gate_threshold || (self.gate_open && db > close_at);
                if self.gate_open {
                    0.0
                } else {
                    self.gate_range
                }
            } else {
                // 2:1 downward expansion, limited to the range.
                (self.gate_threshold - db).clamp(0.0, self.gate_range)
            };
            let a = if target < self.gate_red {
                self.gate_att
            } else {
                self.gate_rel
            };
            self.gate_red = target + (self.gate_red - target) * a;
            let g = db_to_lin(-self.gate_red);
            return (l * g, r * g);
        }
        (l, r)
    }
}

impl Effect for ChannelStrip {
    fn gain_reduction_db(&self) -> f32 {
        // Compressor and gate together: what the dynamics section takes off.
        let red = self.comp_red + self.gate_red;
        if red.is_finite() {
            red.max(0.0)
        } else {
            0.0
        }
    }

    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let on = value >= 0.5;
        match id {
            "input" => self.input_db = value.clamp(-24.0, 24.0),
            "drive" => self.drive_db = value.clamp(0.0, 24.0),
            "hpf" => self.hpf = value.clamp(20.0, 500.0),
            "hpf_slope" => self.hpf_18 = on,
            "lpf" => self.lpf = value.clamp(1500.0, 22_000.0),
            "lf_gain" => self.lf.0 = value.clamp(-15.0, 15.0),
            "lf_freq" => self.lf.1 = value.clamp(30.0, 450.0),
            "lf_bell" => self.lf.2 = on,
            "lmf_gain" => self.lmf.0 = value.clamp(-18.0, 18.0),
            "lmf_freq" => self.lmf.1 = value.clamp(200.0, 2500.0),
            "lmf_q" => self.lmf.2 = value.clamp(0.3, 4.0),
            "hmf_gain" => self.hmf.0 = value.clamp(-18.0, 18.0),
            "hmf_freq" => self.hmf.1 = value.clamp(600.0, 7000.0),
            "hmf_q" => self.hmf.2 = value.clamp(0.3, 4.0),
            "hf_gain" => self.hf.0 = value.clamp(-15.0, 15.0),
            "hf_freq" => self.hf.1 = value.clamp(1500.0, 16_000.0),
            "hf_bell" => self.hf.2 = on,
            "comp_threshold" => self.comp_threshold = value.clamp(-40.0, 10.0),
            "comp_ratio" => self.comp_ratio = value.clamp(1.0, 20.0),
            "comp_release" => self.comp_release = value.clamp(50.0, 4000.0),
            "comp_fast" => self.comp_fast = on,
            "gate_threshold" => self.gate_threshold = value.clamp(-80.0, 0.0),
            "gate_range" => self.gate_range = value.clamp(0.0, 40.0),
            "gate_release" => self.gate_release = value.clamp(50.0, 4000.0),
            "gate_mode" => self.gate_hard = on,
            "dyn_pre_eq" => self.dyn_pre_eq = on,
            "phase" => self.phase = on,
            "output" => self.output_db = value.clamp(-24.0, 24.0),
            _ => return,
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let (drive, norm) = (self.drive, self.drive_norm);
        let driven = self.drive_db > 0.01;
        let (hp_on, hp_18, lp_on) = (self.hpf > HPF_OFF, self.hpf_18, self.lpf < LPF_OFF);
        let sign = if self.phase { -1.0 } else { 1.0 };
        let pre = self.dyn_pre_eq;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.eq_count == 0 {
                self.step_eq();
                self.eq_count = EQ_STEP;
            }
            self.eq_count -= 1;
            let input = self.input.next();
            let mut frame = [*l, *r];
            for (c, s) in self.ch.iter_mut().zip(frame.iter_mut()) {
                let x = *s * input;
                // The oversampler always runs so the latency stays put when drive moves.
                let mut y = if driven {
                    let y = c.os.process(x, |v| preamp(v, drive, norm));
                    c.dc.highpass(y)
                } else {
                    c.os.process(x, |v| v)
                };
                if hp_on {
                    if hp_18 {
                        y = c.hp1.highpass(y);
                    }
                    y = c.hp2.process(y);
                }
                if lp_on {
                    y = c.lp.process(y);
                }
                if !pre {
                    y = c.eq.iter_mut().fold(y, |v, f| f.process(v));
                }
                *s = y;
            }
            let (mut a, mut b) = self.dynamics(frame[0], frame[1]);
            if pre {
                let [c0, c1] = &mut self.ch;
                a = c0.eq.iter_mut().fold(a, |v, f| f.process(v));
                b = c1.eq.iter_mut().fold(b, |v, f| f.process(v));
            }
            let out = sign * self.output.next();
            *l = a * out;
            *r = b * out;
        }
    }

    fn reset(&mut self) {
        self.ch.iter_mut().for_each(Channel::reset);
        self.comp_red = 0.0;
        self.gate_env = 0.0;
        self.gate_red = 0.0;
        self.gate_open = false;
        self.snap();
    }

    fn latency(&self) -> usize {
        self.ch[0].os.latency()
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

    fn run(s: &mut ChannelStrip, input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        s.reset();
        s.process(&mut l, &mut r);
        l
    }

    /// Gain in dB of a sine at `freq` through the strip.
    fn gain_db(s: &mut ChannelStrip, freq: f32, amp: f32) -> f32 {
        let y = run(s, &sine(freq, amp));
        lin_to_db(bin(&y, freq) / amp)
    }

    #[test]
    fn flat_defaults_are_unity_after_latency() {
        let mut s = ChannelStrip::new(SR);
        assert_eq!(s.latency(), 16);
        for f in [100.0, 1000.0, 8000.0] {
            let g = gain_db(&mut s, f, 0.25);
            assert!(g.abs() < 0.5, "{f} Hz: {g} dB");
        }
        let x = sine(1000.0, 0.25);
        let lat = s.latency();
        let y = run(&mut s, &x);
        let err = (N / 2..N).fold(0f32, |m, i| m.max((y[i] - x[i - lat]).abs()));
        assert!(err < 0.01, "{err}");
        s.set_param("phase", 1.0);
        let y = run(&mut s, &x);
        let err = (N / 2..N).fold(0f32, |m, i| m.max((y[i] + x[i - lat]).abs()));
        assert!(err < 0.01, "{err}");
    }

    #[test]
    fn eq_bands_boost_at_their_frequency() {
        let mut s = ChannelStrip::new(SR);
        s.set_param("lmf_gain", 12.0);
        s.set_param("lmf_freq", 1000.0);
        let g = gain_db(&mut s, 1000.0, 0.1);
        assert!((g - 12.0).abs() < 0.5, "lmf {g}");
        assert!(gain_db(&mut s, 8000.0, 0.1).abs() < 1.0);
        s.set_param("lmf_gain", 0.0);

        s.set_param("hmf_gain", -9.0);
        s.set_param("hmf_freq", 3000.0);
        s.set_param("hmf_q", 3.0);
        let g = gain_db(&mut s, 3000.0, 0.1);
        assert!((g + 9.0).abs() < 0.5, "hmf {g}");
        s.set_param("hmf_gain", 0.0);

        s.set_param("lf_gain", 10.0);
        s.set_param("lf_freq", 200.0);
        let g = gain_db(&mut s, 40.0, 0.1);
        assert!((g - 10.0).abs() < 0.7, "lf shelf {g}");
        s.set_param("lf_bell", 1.0);
        let (at, below) = (gain_db(&mut s, 200.0, 0.1), gain_db(&mut s, 30.0, 0.1));
        assert!(
            (at - 10.0).abs() < 0.5 && below < 4.0,
            "lf bell {at} {below}"
        );
    }

    #[test]
    fn high_pass_cuts_below_cutoff() {
        let mut s = ChannelStrip::new(SR);
        s.set_param("hpf", 200.0);
        let steep = gain_db(&mut s, 50.0, 0.25);
        assert!(steep < -30.0, "18 dB/oct: {steep}");
        s.set_param("hpf_slope", 0.0);
        let gentle = gain_db(&mut s, 50.0, 0.25);
        assert!(gentle < -20.0 && gentle > steep, "12 dB/oct: {gentle}");
        assert!(gain_db(&mut s, 2000.0, 0.25).abs() < 0.5);
        s.set_param("lpf", 2000.0);
        assert!(gain_db(&mut s, 8000.0, 0.25) < -20.0);
    }

    #[test]
    fn compressor_reduces_a_loud_tone() {
        let mut s = ChannelStrip::new(SR);
        s.set_param("comp_threshold", -30.0);
        s.set_param("comp_ratio", 8.0);
        // -6 dBFS is 24 dB over: about 21 dB of reduction.
        let g = gain_db(&mut s, 1000.0, 0.5);
        assert!((-24.0..-16.0).contains(&g), "{g}");
        // A tone under the threshold passes.
        assert!(gain_db(&mut s, 1000.0, 0.01).abs() < 0.5);
    }

    #[test]
    fn gate_attenuates_below_threshold() {
        let mut s = ChannelStrip::new(SR);
        s.set_param("gate_threshold", -30.0);
        s.set_param("gate_range", 30.0);
        s.set_param("gate_release", 50.0);
        for mode in [0.0, 1.0] {
            s.set_param("gate_mode", mode);
            let quiet = gain_db(&mut s, 1000.0, 0.001);
            assert!(quiet < -20.0, "mode {mode}: {quiet}");
            let loud = gain_db(&mut s, 1000.0, 0.3);
            assert!(loud.abs() < 0.5, "mode {mode}: {loud}");
        }
    }

    #[test]
    fn drive_adds_even_harmonics_and_stays_bounded() {
        let x = sine(220.0, 0.25);
        let mut s = ChannelStrip::new(SR);
        let mut second = Vec::new();
        for db in [0.0, 6.0, 12.0] {
            s.set_param("drive", db);
            let y = run(&mut s, &x);
            second.push(bin(&y, 440.0) / bin(&y, 220.0));
        }
        assert!(second[0] < second[1] && second[1] < second[2], "{second:?}");

        let loud = sine(220.0, 1.0);
        for (pre, gate, bells) in [(0.0, 0.0, 0.0), (1.0, 1.0, 1.0)] {
            // Drive and dynamics at their extremes, trims flat: stays near full scale.
            for p in [
                ("drive", 24.0),
                ("hpf", 500.0),
                ("lpf", 1500.0),
                ("comp_threshold", -40.0),
                ("comp_ratio", 20.0),
                ("comp_fast", 1.0),
                ("comp_release", 50.0),
                ("gate_threshold", 0.0),
                ("gate_range", 40.0),
                ("gate_release", 50.0),
                ("gate_mode", gate),
                ("dyn_pre_eq", pre),
                ("lf_bell", bells),
                ("hf_bell", bells),
            ] {
                s.set_param(p.0, p.1);
            }
            let y = run(&mut s, &loud);
            let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(peak.is_finite() && peak <= 2.0, "{peak}");

            // Everything at maximum: finite, and no louder than the gain staging allows.
            for id in [
                "input", "output", "lf_gain", "lmf_gain", "hmf_gain", "hf_gain",
            ] {
                let max = INFO.params.iter().find(|i| i.id == id).unwrap().max;
                s.set_param(id, max);
            }
            for q in [0.3, 4.0] {
                s.set_param("lmf_q", q);
                s.set_param("hmf_q", q);
                let y = run(&mut s, &loud);
                let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
                assert!(peak.is_finite() && peak < 1e4, "{peak}");
            }
            for id in [
                "input", "output", "lf_gain", "lmf_gain", "hmf_gain", "hf_gain",
            ] {
                s.set_param(id, 0.0);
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
