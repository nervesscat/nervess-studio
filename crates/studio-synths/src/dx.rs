//! Six-operator FM after the Yamaha DX7: all 32 algorithms with their feedback loops, the
//! DX rate/level envelopes, ratio or fixed frequencies (coarse/fine/detune), output levels on
//! the DX curve, velocity, keyboard rate and level scaling, the pitch EG, oscillator and LFO
//! key sync, the LFO with pitch and amplitude modulation, and Poly/Mono/Legato with portamento. Values are in DX units (0..99, 0..7) so DX programmers feel at home.

pub mod sysex;

use crate::arp::{self, Arp};
use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::dx_env::level_db;
use studio_dsp::env::DECLICK_TAU;
use studio_dsp::fm_op::MAX_INDEX;
use studio_dsp::{DxEnv, FmOp, Glide, StealFade};

macro_rules! dx_op_params {
    ($(($n:literal, $group:literal, $level:expr)),* ; $($global:expr),* $(,)?) => {
        &[
            $(
                ParamInfo::choice(concat!("op", $n, "_mode"), "Mode", &["Ratio", "Fixed"], 0)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_coarse"), "Coarse", 0.0, 31.0, 1.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_fine"), "Fine", 0.0, 99.0, 0.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_detune"), "Detune", -7.0, 7.0, 0.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_r1"), "R1", 0.0, 99.0, 99.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_r2"), "R2", 0.0, 99.0, 99.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_r3"), "R3", 0.0, 99.0, 99.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_r4"), "R4", 0.0, 99.0, 99.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_l1"), "L1", 0.0, 99.0, 99.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_l2"), "L2", 0.0, 99.0, 99.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_l3"), "L3", 0.0, 99.0, 99.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_l4"), "L4", 0.0, 99.0, 0.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_level"), "Output Level", 0.0, 99.0, $level, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_vel"), "Velocity", 0.0, 7.0, 0.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_rate_scale"), "Rate Scaling", 0.0, 7.0, 0.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_ams"), "AM Sens", 0.0, 3.0, 0.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_bp"), "Break Point", 0.0, 99.0, 39.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_ld"), "Left Depth", 0.0, 99.0, 0.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_rd"), "Right Depth", 0.0, 99.0, 0.0, Unit::Generic)
                    .group($group),
                ParamInfo::choice(concat!("op", $n, "_lc"), "Left Curve", KS_CURVES, 0)
                    .group($group),
                ParamInfo::choice(concat!("op", $n, "_rc"), "Right Curve", KS_CURVES, 0)
                    .group($group),
            )*
            $($global),*
        ]
    };
}

/// Each algorithm in the notation the UI draws (`a>b`: a modulates b; `+`: side by side;
/// parentheses group): the DX7 chart, checked against `ALGOS` by a test.
const ALGO_NAMES: &[&str] = &[
    "1: 2>1 + 6>5>4>3",
    "2: 2>1 + 6>5>4>3",
    "3: 3>2>1 + 6>5>4",
    "4: 3>2>1 + 6>5>4",
    "5: 2>1 + 4>3 + 6>5",
    "6: 2>1 + 4>3 + 6>5",
    "7: 2>1 + (6>5+4)>3",
    "8: 2>1 + (6>5+4)>3",
    "9: 2>1 + (6>5+4)>3",
    "10: 3>2>1 + (6+5)>4",
    "11: 3>2>1 + (6+5)>4",
    "12: 2>1 + (6+5+4)>3",
    "13: 2>1 + (6+5+4)>3",
    "14: 2>1 + (6+5)>4>3",
    "15: 2>1 + (6+5)>4>3",
    "16: (6>5+4>3+2)>1",
    "17: (6>5+4>3+2)>1",
    "18: (6>5>4+3+2)>1",
    "19: 3>2>1 + 6>(4+5)",
    "20: 3>(1+2) + (6+5)>4",
    "21: 3>(1+2) + 6>(4+5)",
    "22: 2>1 + 6>(3+4+5)",
    "23: 1 + 3>2 + 6>(4+5)",
    "24: 1 + 2 + 6>(3+4+5)",
    "25: 1 + 2 + 3 + 6>(4+5)",
    "26: 1 + 3>2 + (6+5)>4",
    "27: 1 + 3>2 + (6+5)>4",
    "28: 2>1 + 5>4>3 + 6",
    "29: 1 + 2 + 4>3 + 6>5",
    "30: 1 + 2 + 5>4>3 + 6",
    "31: 1 + 2 + 3 + 4 + 6>5",
    "32: 1 + 2 + 3 + 4 + 5 + 6",
];
const LFO_WAVES: &[&str] = &["Triangle", "Saw Down", "Saw Up", "Square", "Sine", "S/Hold"];
/// Keyboard level scaling curves, in the DX7's order (its SysEx values 0..3).
const KS_CURVES: &[&str] = &["-LIN", "-EXP", "+EXP", "+LIN"];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.dx",
    name: "DX",
    role: DeviceRole::Instrument,
    category: "FM",
    description: "DX7-style 6-operator FM: 32 algorithms, rate/level envelopes, ratio/fixed \
                  operators, LFO, poly/mono/legato with portamento. Tine pianos, rubber basses, brass, bells, glassy 80s pads.",
    params: dx_op_params!(
        (1, "Op 1", 99.0),
        (2, "Op 2", 0.0),
        (3, "Op 3", 0.0),
        (4, "Op 4", 0.0),
        (5, "Op 5", 0.0),
        (6, "Op 6", 0.0);
        ParamInfo::choice("algorithm", "Algorithm", ALGO_NAMES, 0).group("Global"),
        ParamInfo::new("feedback", "Feedback", 0.0, 7.0, 0.0, Unit::Generic).group("Global"),
        ParamInfo::new("transpose", "Transpose", -24.0, 24.0, 0.0, Unit::Semitones)
            .group("Global"),
        ParamInfo::new("osc_sync", "Osc Key Sync", 0.0, 1.0, 1.0, Unit::Toggle).group("Global"),
        ParamInfo::choice("voice_mode", "Mode", &["Poly", "Mono", "Legato"], 0).group("Global"),
        ParamInfo::new("portamento", "Portamento", 0.0, 99.0, 0.0, Unit::Generic).group("Global"),
        ParamInfo::new("pitch_r1", "R1", 0.0, 99.0, 99.0, Unit::Generic).group("Pitch EG"),
        ParamInfo::new("pitch_r2", "R2", 0.0, 99.0, 99.0, Unit::Generic).group("Pitch EG"),
        ParamInfo::new("pitch_r3", "R3", 0.0, 99.0, 99.0, Unit::Generic).group("Pitch EG"),
        ParamInfo::new("pitch_r4", "R4", 0.0, 99.0, 99.0, Unit::Generic).group("Pitch EG"),
        ParamInfo::new("pitch_l1", "L1", 0.0, 99.0, 50.0, Unit::Generic).group("Pitch EG"),
        ParamInfo::new("pitch_l2", "L2", 0.0, 99.0, 50.0, Unit::Generic).group("Pitch EG"),
        ParamInfo::new("pitch_l3", "L3", 0.0, 99.0, 50.0, Unit::Generic).group("Pitch EG"),
        ParamInfo::new("pitch_l4", "L4", 0.0, 99.0, 50.0, Unit::Generic).group("Pitch EG"),
        ParamInfo::choice("lfo_wave", "Wave", LFO_WAVES, 0).group("LFO"),
        ParamInfo::new("lfo_speed", "Speed", 0.0, 99.0, 35.0, Unit::Generic).group("LFO"),
        ParamInfo::new("lfo_delay", "Delay", 0.0, 99.0, 0.0, Unit::Generic).group("LFO"),
        ParamInfo::new("lfo_pmd", "Pitch Mod Depth", 0.0, 99.0, 0.0, Unit::Generic).group("LFO"),
        ParamInfo::new("lfo_amd", "Amp Mod Depth", 0.0, 99.0, 0.0, Unit::Generic).group("LFO"),
        ParamInfo::new("pms", "Pitch Mod Sens", 0.0, 7.0, 3.0, Unit::Generic).group("LFO"),
        ParamInfo::new("lfo_sync", "Key Sync", 0.0, 1.0, 1.0, Unit::Toggle).group("LFO"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
        wheels::BEND_RANGE,
        wheels::WHEEL_VIB,
        arp::MODE,
        arp::RANGE,
        arp::RATE,
        arp::GATE,
        arp::HOLD,
    ),
};

/// One DX7 algorithm. `mods[k]`: bit mask of the operators modulating op k+1 (bit j = op j+1).
/// `fb`: (source, destination) operator indices of the feedback path: the same op for
/// self-feedback, or a loop (algorithms 4 and 6).
#[derive(Debug, Clone, Copy)]
struct Algo {
    mods: [u8; 6],
    carriers: u8,
    fb: (usize, usize),
}

const fn op(n: u8) -> u8 {
    1 << (n - 1)
}

const fn algo(mods: [u8; 6], carriers: u8, fb_src: usize, fb_dst: usize) -> Algo {
    Algo {
        mods,
        carriers,
        fb: (fb_src - 1, fb_dst - 1),
    }
}

const O1: u8 = op(1);
const O2: u8 = op(2);
const O3: u8 = op(3);
const O4: u8 = op(4);
const O5: u8 = op(5);
const O6: u8 = op(6);

/// The DX7 chart. Every modulator has a higher number than its target, so ops run 6 → 1.
const ALGOS: [Algo; 32] = [
    algo([O2, 0, O4, O5, O6, 0], O1 | O3, 6, 6),
    algo([O2, 0, O4, O5, O6, 0], O1 | O3, 2, 2),
    algo([O2, O3, 0, O5, O6, 0], O1 | O4, 6, 6),
    algo([O2, O3, 0, O5, O6, 0], O1 | O4, 4, 6),
    algo([O2, 0, O4, 0, O6, 0], O1 | O3 | O5, 6, 6),
    algo([O2, 0, O4, 0, O6, 0], O1 | O3 | O5, 5, 6),
    algo([O2, 0, O4 | O5, 0, O6, 0], O1 | O3, 6, 6),
    algo([O2, 0, O4 | O5, 0, O6, 0], O1 | O3, 4, 4),
    algo([O2, 0, O4 | O5, 0, O6, 0], O1 | O3, 2, 2),
    algo([O2, O3, 0, O5 | O6, 0, 0], O1 | O4, 3, 3),
    algo([O2, O3, 0, O5 | O6, 0, 0], O1 | O4, 6, 6),
    algo([O2, 0, O4 | O5 | O6, 0, 0, 0], O1 | O3, 2, 2),
    algo([O2, 0, O4 | O5 | O6, 0, 0, 0], O1 | O3, 6, 6),
    algo([O2, 0, O4, O5 | O6, 0, 0], O1 | O3, 6, 6),
    algo([O2, 0, O4, O5 | O6, 0, 0], O1 | O3, 2, 2),
    algo([O2 | O3 | O5, 0, O4, 0, O6, 0], O1, 6, 6),
    algo([O2 | O3 | O5, 0, O4, 0, O6, 0], O1, 2, 2),
    algo([O2 | O3 | O4, 0, 0, O5, O6, 0], O1, 3, 3),
    algo([O2, O3, 0, O6, O6, 0], O1 | O4 | O5, 6, 6),
    algo([O3, O3, 0, O5 | O6, 0, 0], O1 | O2 | O4, 3, 3),
    algo([O3, O3, 0, O6, O6, 0], O1 | O2 | O4 | O5, 3, 3),
    algo([O2, 0, O6, O6, O6, 0], O1 | O3 | O4 | O5, 6, 6),
    algo([0, O3, 0, O6, O6, 0], O1 | O2 | O4 | O5, 6, 6),
    algo([0, 0, O6, O6, O6, 0], O1 | O2 | O3 | O4 | O5, 6, 6),
    algo([0, 0, 0, O6, O6, 0], O1 | O2 | O3 | O4 | O5, 6, 6),
    algo([0, O3, 0, O5 | O6, 0, 0], O1 | O2 | O4, 6, 6),
    algo([0, O3, 0, O5 | O6, 0, 0], O1 | O2 | O4, 3, 3),
    algo([O2, 0, O4, O5, 0, 0], O1 | O3 | O6, 5, 5),
    algo([0, 0, O4, 0, O6, 0], O1 | O2 | O3 | O5, 6, 6),
    algo([0, 0, O4, O5, 0, 0], O1 | O2 | O3 | O6, 5, 5),
    algo([0, 0, 0, 0, O6, 0], O1 | O2 | O3 | O4 | O5, 6, 6),
    algo([0, 0, 0, 0, 0, 0], O1 | O2 | O3 | O4 | O5 | O6, 6, 6),
];

const VOICES: usize = 16;
/// Spare slots where stolen voices fade out (see [`StealFade`]).
const TAILS: usize = 2;
/// Keys a Mono or Legato voice remembers to return to.
const MAX_KEYS: usize = 16;
const CONTROL: usize = 16;
const OUT: f32 = 0.2;
/// Pitch modulation sensitivity 0..7 as semitones of swing at full depth.
const PMS: [f32; 8] = [0.0, 0.08, 0.16, 0.27, 0.5, 0.9, 2.0, 4.0];
/// Portamento time 0..99 in seconds: a square law up to 2 s (50 is about half a second).
fn portamento_secs(t: f32) -> f32 {
    let x = t.clamp(0.0, 99.0) / 99.0;
    2.0 * x * x
}
/// Amplitude modulation sensitivity 0..3 as dB of dip at full depth.
const AMS: [f32; 4] = [0.0, 8.0, 20.0, 40.0];

/// DX output level 0..19 in the DX7's internal 0..127 level units (20 and up are `28 + l`).
const LOW_LEVELS: [u8; 20] = [
    0, 5, 9, 13, 17, 20, 23, 25, 27, 29, 31, 33, 35, 37, 39, 41, 42, 43, 45, 46,
];
/// dB per internal level unit.
const DB_PER_UNIT: f32 = 0.75;
/// The exponential keyboard level scaling curve, by group of three keys from the break point.
const EXP_SCALE: [u8; 33] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 14, 16, 19, 23, 27, 33, 39, 47, 56, 66, 80, 94, 110, 126,
    142, 158, 174, 190, 206, 222, 238, 250,
];

/// Level units added by one side of the keyboard scaling, `group` thirds of an octave away
/// from the break point (after MSFA's `ScaleCurve`).
fn scale_curve(group: i32, depth: i32, curve: u8) -> i32 {
    let scale = if curve == 0 || curve == 3 {
        (group * depth * 329) >> 12
    } else {
        let raw = EXP_SCALE[group.clamp(0, EXP_SCALE.len() as i32 - 1) as usize] as i32;
        (raw * depth * 329) >> 15
    };
    if curve < 2 {
        -scale
    } else {
        scale
    }
}

/// Keyboard level scaling for `note` in level units (after MSFA's `ScaleLevel`, whose break
/// point sits at MIDI note `bp + 17`).
fn scale_level(note: i32, bp: i32, ld: i32, rd: i32, lc: u8, rc: u8) -> i32 {
    let offset = note - bp - 17;
    if offset >= 0 {
        scale_curve((offset + 1) / 3, rd, rc)
    } else {
        scale_curve(-(offset - 1) / 3, ld, lc)
    }
}

/// An operator's output gain from its DX level (0..99) and keyboard scaling (level units).
fn op_level_gain(level: f32, ks: f32) -> f32 {
    if ks == 0.0 {
        return if level <= 0.0 {
            0.0
        } else {
            db_to_gain(level_db(level))
        };
    }
    let l = level.round().clamp(0.0, 99.0);
    let units = if l >= 20.0 {
        28.0 + l
    } else {
        LOW_LEVELS[l as usize] as f32
    };
    if units + ks <= 0.0 {
        return 0.0;
    }
    let base_db = if l <= 0.0 {
        -127.0 * DB_PER_UNIT
    } else {
        level_db(l)
    };
    // The DX7 caps the scaled level at full output.
    db_to_gain((base_db + ks * DB_PER_UNIT).min(0.0))
}

/// Pitch EG level 0..99 as 32nds of an octave (50 = none, about ±4 octaves at the ends).
const PITCH_LEVELS: [i8; 100] = [
    -128, -116, -104, -95, -85, -76, -68, -61, -56, -52, -49, -46, -43, -41, -39, -37, -35, -33,
    -32, -31, -30, -29, -28, -27, -26, -25, -24, -23, -22, -21, -20, -19, -18, -17, -16, -15, -14,
    -13, -12, -11, -10, -9, -8, -7, -6, -5, -4, -3, -2, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11,
    12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35,
    38, 40, 43, 46, 49, 53, 58, 65, 73, 82, 92, 103, 115, 127,
];
/// Pitch EG rate 0..99 as 21.3rds of an octave per second.
const PITCH_RATES: [u8; 100] = [
    1, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14, 15, 16,
    16, 17, 18, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 30, 31, 33, 34, 36, 37, 38, 39, 41, 42,
    44, 46, 47, 49, 51, 53, 54, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74, 76, 79, 82, 85, 88, 91, 94,
    98, 102, 106, 110, 115, 120, 125, 130, 135, 141, 147, 153, 159, 165, 171, 178, 185, 193, 202,
    211, 232, 243, 254, 255,
];

fn pitch_level(l: f32) -> f32 {
    PITCH_LEVELS[l.round().clamp(0.0, 99.0) as usize] as f32 / 32.0
}

fn pitch_rate(r: f32) -> f32 {
    PITCH_RATES[r.round().clamp(0.0, 99.0) as usize] as f32 / 21.3
}

/// The DX7 pitch envelope (after MSFA's `PitchEnv`), in octaves: key on starts at L4 and runs
/// to L1, L2 and L3 and holds there; key off runs to L4. It moves linearly in pitch.
#[derive(Debug, Clone, Copy, Default)]
struct PitchEg {
    octaves: f32,
    /// The segment running: 0..=2 towards L1..L3, 3 holding L3 (or releasing to L4), 4 done.
    ix: usize,
    held: bool,
}

impl PitchEg {
    fn key_on(&mut self, levels: &[f32; 4]) {
        self.octaves = pitch_level(levels[3]);
        self.ix = 0;
        self.held = true;
    }

    fn key_off(&mut self) {
        self.held = false;
        self.ix = 3;
    }

    /// Moves `seconds` along; returns the pitch offset in octaves.
    fn advance(&mut self, seconds: f32, rates: &[f32; 4], levels: &[f32; 4]) -> f32 {
        if self.ix < 3 || (self.ix == 3 && !self.held) {
            let target = pitch_level(levels[self.ix]);
            let step = pitch_rate(rates[self.ix]) * seconds;
            self.octaves = if self.octaves < target {
                (self.octaves + step).min(target)
            } else {
                (self.octaves - step).max(target)
            };
            if self.octaves == target {
                self.ix += 1;
            }
        }
        self.octaves
    }
}

#[derive(Debug, Clone, Copy)]
struct OpParams {
    fixed: bool,
    coarse: f32,
    fine: f32,
    detune: f32,
    rates: [f32; 4],
    levels: [f32; 4],
    /// Output level, 0..99.
    level: f32,
    vel: f32,
    rate_scale: f32,
    ams: usize,
    /// Keyboard level scaling: break point, left/right depth (0..99) and curves (0..3).
    bp: i32,
    ld: i32,
    rd: i32,
    lc: u8,
    rc: u8,
}

impl Default for OpParams {
    fn default() -> Self {
        Self {
            fixed: false,
            coarse: 1.0,
            fine: 0.0,
            detune: 0.0,
            rates: [99.0; 4],
            levels: [99.0, 99.0, 99.0, 0.0],
            level: 0.0,
            vel: 0.0,
            rate_scale: 0.0,
            ams: 0,
            bp: 39,
            ld: 0,
            rd: 0,
            lc: 0,
            rc: 0,
        }
    }
}

impl OpParams {
    /// Frequency for a note at `note_hz`.
    fn freq(&self, note_hz: f32) -> f32 {
        let detune = (self.detune * 1.2 / 1200.0).exp2();
        if self.fixed {
            10f32.powf((self.coarse as i32 % 4) as f32 + self.fine / 100.0) * detune
        } else {
            let c = if self.coarse < 0.5 { 0.5 } else { self.coarse };
            note_hz * c * (1.0 + self.fine / 100.0) * detune
        }
    }
}

struct Voice {
    pitch: u8,
    velocity: f32,
    age: u64,
    held: bool,
    ops: [FmOp; 6],
    envs: [DxEnv; 6],
    /// Each op's gain at the end of the last block, for interpolation.
    gains: [f32; 6],
    /// Last two outputs of each op, for the feedback path.
    hist: [[f32; 2]; 6],
    /// Each op's output level gain for this note, keyboard level scaling included.
    level_gains: [f32; 6],
    pitch_eg: PitchEg,
    /// The note it sounds at (semitones), gliding to `pitch` with portamento.
    glide: Glide,
    /// Each carrier's gain as applied, following `gains` through the declick one-pole.
    out: [f32; 6],
    /// Fading out after being stolen (only in a tail slot).
    fade: StealFade,
}

impl Voice {
    /// Whether any carrier still sounds: its envelope runs, or its declicked gain has not
    /// settled to silence yet.
    fn sounding(&self, carriers: u8) -> bool {
        (0..6).any(|k| carriers & (1 << k) != 0 && (self.envs[k].is_active() || self.out[k] > 1e-5))
    }

    /// Which tail slot a newly stolen voice takes: a silent one, else the one furthest faded.
    fn tail_rank(&self, carriers: u8) -> f32 {
        if self.sounding(carriers) {
            self.fade.progress()
        } else {
            2.0
        }
    }
}

pub struct Dx {
    sr: f32,
    voices: Vec<Voice>,
    /// Voices a note may take (the live cap, see [`Instrument::set_voice_limit`]).
    voice_limit: usize,
    clock: u64,
    ops: [OpParams; 6],
    algo: usize,
    feedback: f32,
    transpose: f32,
    osc_sync: bool,
    lfo_sync: bool,
    pitch_rates: [f32; 4],
    pitch_levels: [f32; 4],
    lfo_wave: u8,
    lfo_inc: f32,
    lfo_phase: f32,
    lfo_value: f32,
    lfo_sh: f32,
    lfo_delay: f32,
    lfo_time: f32,
    pmd: f32,
    amd: f32,
    pms: usize,
    rng: u32,
    gain: f32,
    wheels: Wheels,
    arp: Arp,
    /// 0 Poly, 1 Mono (every key retriggers), 2 Legato (overlapping keys glide, no retrigger).
    voice_mode: u8,
    /// Portamento in DX units (0..99); see `portamento_secs`.
    portamento: f32,
    /// The last note played, where portamento glides from.
    last_pitch: Option<u8>,
    /// Keys held in Mono and Legato, oldest first, with their velocities.
    keys: [(u8, f32); MAX_KEYS],
    nkeys: usize,
}

impl Dx {
    pub fn new(sample_rate: f32) -> Self {
        let voices = (0..VOICES + TAILS)
            .map(|_| Voice {
                pitch: 0,
                velocity: 0.0,
                age: 0,
                held: false,
                ops: Default::default(),
                envs: Default::default(),
                gains: [0.0; 6],
                hist: [[0.0; 2]; 6],
                level_gains: [0.0; 6],
                pitch_eg: PitchEg::default(),
                glide: Glide::new(60.0),
                out: [0.0; 6],
                fade: StealFade::default(),
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            voices,
            voice_limit: VOICES,
            clock: 0,
            ops: [OpParams::default(); 6],
            algo: 0,
            feedback: 0.0,
            transpose: 0.0,
            osc_sync: true,
            lfo_sync: true,
            pitch_rates: [99.0; 4],
            pitch_levels: [50.0; 4],
            lfo_wave: 0,
            lfo_inc: 0.0,
            lfo_phase: 0.0,
            lfo_value: 0.0,
            lfo_sh: 0.0,
            lfo_delay: 0.0,
            lfo_time: 0.0,
            pmd: 0.0,
            amd: 0.0,
            pms: 3,
            rng: 0x2F6B_1D3A,
            gain: 1.0,
            wheels: Wheels::new(sample_rate / CONTROL as f32),
            arp: Arp::new(),
            voice_mode: 0,
            portamento: 0.0,
            last_pitch: None,
            keys: [(0, 0.0); MAX_KEYS],
            nkeys: 0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn set_env(&mut self, op: usize, voice: usize) {
        let p = &self.ops[op];
        let v = &mut self.voices[voice];
        // DX keyboard rate scaling: higher keys run faster.
        let offset = p.rate_scale * (v.pitch as f32 / 3.0 - 7.0) / 8.0 * (64.0 / 41.0);
        v.envs[op].set(p.rates, p.levels, offset.max(0.0));
    }

    /// The op's output level for the voice's note, with keyboard level scaling.
    fn set_level(&mut self, op: usize, voice: usize) {
        let p = &self.ops[op];
        let v = &mut self.voices[voice];
        let ks = scale_level(v.pitch as i32, p.bp, p.ld, p.rd, p.lc, p.rc);
        v.level_gains[op] = op_level_gain(p.level, ks as f32);
    }

    fn voice_active(&self, v: &Voice) -> bool {
        v.sounding(ALGOS[self.algo].carriers)
    }

    /// Plays a note on a voice of its own (a Poly key, or a Mono note from silence).
    fn voice_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        if !self.voices.iter().any(|v| v.held) {
            self.lfo_time = 0.0;
        }
        if self.lfo_sync {
            // As MSFA: the LFO restarts half way through its cycle.
            self.lfo_phase = 0.5;
        }
        // The same key retriggers its own voice, as on the DX7; else a free voice.
        let limit = self.voice_limit;
        // A key already held retriggers its own voice, in any slot (a cap lowered while it is
        // held can leave it above the cap).
        let same = self.voices[..VOICES]
            .iter()
            .position(|v| v.pitch == pitch && self.voice_active(v));
        let i = same
            .or_else(|| {
                self.voices[..limit]
                    .iter()
                    .position(|v| !self.voice_active(v))
            })
            // The oldest voice of all: a cap lowered while notes sound must steal the oldest
            // note, not the oldest in the first `limit` slots.
            .unwrap_or_else(|| {
                (0..VOICES)
                    .filter(|&i| self.voice_active(&self.voices[i]))
                    .min_by_key(|&i| self.voices[i].age)
                    .unwrap_or(0)
            });
        if same.is_none() && self.voice_active(&self.voices[i]) {
            // Stealing: the old note fades out in a tail slot (a free one, else the one
            // furthest along) and this note starts afresh where it was.
            let c = ALGOS[self.algo].carriers;
            let t = (VOICES..VOICES + TAILS)
                .max_by(|&a, &b| {
                    self.voices[a]
                        .tail_rank(c)
                        .total_cmp(&self.voices[b].tail_rank(c))
                })
                .unwrap_or(VOICES);
            self.voices.swap(i, t);
            self.voices[t].fade.start(self.sr);
            self.voices[t].held = false;
            let v = &mut self.voices[i];
            v.envs = Default::default();
            v.out = [0.0; 6];
        }
        self.voices[i].fade.clear();
        let restart = !self.voice_active(&self.voices[i]);
        {
            let v = &mut self.voices[i];
            v.pitch = pitch;
            v.velocity = velocity.clamp(0.0, 1.0);
            v.age = self.clock;
            v.held = true;
            match self.last_pitch.filter(|_| self.portamento > 0.0) {
                Some(from) => {
                    v.glide.jump(from as f32);
                    v.glide.set_target(pitch as f32);
                }
                None => v.glide.jump(pitch as f32),
            }
        }
        self.last_pitch = Some(pitch);
        for k in 0..6 {
            self.set_env(k, i);
            self.set_level(k, i);
        }
        let v = &mut self.voices[i];
        for k in 0..6 {
            if restart {
                // Key sync off: the operators run on from wherever they were.
                if self.osc_sync {
                    v.ops[k].reset();
                }
                v.hist[k] = [0.0; 2];
                v.gains[k] = 0.0;
                v.out[k] = 0.0;
            }
            v.envs[k].key_on();
        }
        v.pitch_eg.key_on(&self.pitch_levels);
    }

    fn voice_off(&mut self, pitch: u8) {
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.pitch == pitch && v.held)
        {
            v.held = false;
            v.pitch_eg.key_off();
            for e in &mut v.envs {
                e.key_off();
            }
        }
    }

    fn release_voices(&mut self) {
        for v in &mut self.voices {
            v.held = false;
            v.pitch_eg.key_off();
            for e in &mut v.envs {
                e.key_off();
            }
        }
    }

    /// Moves the held voice to `pitch` (gliding with portamento), retriggering its envelopes
    /// in Mono; plays it afresh when nothing is held.
    fn retune(&mut self, pitch: u8, velocity: f32, retrigger: bool) {
        if !self.voices.iter().any(|v| v.held) {
            self.voice_on(pitch, velocity);
            return;
        }
        self.clock += 1;
        if retrigger && self.lfo_sync {
            self.lfo_phase = 0.5;
        }
        for i in 0..VOICES {
            if !self.voices[i].held {
                continue;
            }
            {
                let v = &mut self.voices[i];
                v.pitch = pitch;
                v.glide.set_target(pitch as f32);
                v.age = self.clock;
                if retrigger {
                    v.velocity = velocity.clamp(0.0, 1.0);
                }
            }
            for k in 0..6 {
                self.set_env(k, i);
                self.set_level(k, i);
            }
            if retrigger {
                let v = &mut self.voices[i];
                for e in &mut v.envs {
                    e.key_on();
                }
                v.pitch_eg.key_on(&self.pitch_levels);
            }
        }
        self.last_pitch = Some(pitch);
    }

    /// A key goes down: Poly plays it on its own voice; Mono and Legato move the one
    /// sounding note to it.
    fn key_on(&mut self, pitch: u8, velocity: f32) {
        if self.voice_mode == 0 {
            self.voice_on(pitch, velocity);
            return;
        }
        let legato = self.voice_mode == 2 && self.nkeys > 0;
        self.forget_key(pitch);
        if self.nkeys == MAX_KEYS {
            self.keys.copy_within(1.., 0);
            self.nkeys -= 1;
        }
        self.keys[self.nkeys] = (pitch, velocity);
        self.nkeys += 1;
        self.retune(pitch, velocity, !legato);
    }

    /// A key comes up: in Mono and Legato the note returns to the latest key still held.
    fn key_off(&mut self, pitch: u8) {
        if self.voice_mode == 0 {
            self.voice_off(pitch);
            return;
        }
        let was_top = self.nkeys > 0 && self.keys[self.nkeys - 1].0 == pitch;
        self.forget_key(pitch);
        if !was_top {
            return;
        }
        match self.nkeys {
            0 => self.voice_off(pitch),
            n => {
                let (p, vel) = self.keys[n - 1];
                self.retune(p, vel, self.voice_mode == 1);
            }
        }
    }

    fn forget_key(&mut self, pitch: u8) {
        if let Some(i) = self.keys[..self.nkeys].iter().position(|k| k.0 == pitch) {
            self.keys.copy_within(i + 1..self.nkeys, i);
            self.nkeys -= 1;
        }
    }

    /// Advances the LFO by one control block; returns (bipolar value, delay fade).
    fn lfo_tick(&mut self, len: usize) -> (f32, f32) {
        self.lfo_phase += self.lfo_inc * len as f32;
        if self.lfo_phase >= 1.0 {
            self.lfo_phase -= self.lfo_phase.floor();
            let mut x = self.rng;
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            self.rng = x;
            self.lfo_sh = (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0;
        }
        let p = self.lfo_phase;
        self.lfo_value = match self.lfo_wave {
            1 => 1.0 - 2.0 * p,
            2 => 2.0 * p - 1.0,
            3 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            4 => (p * studio_dsp::TAU).sin(),
            5 => self.lfo_sh,
            _ => 1.0 - 4.0 * (p - 0.5).abs(),
        };
        self.lfo_time += len as f32 / self.sr;
        let fade = if self.lfo_delay <= 0.0 {
            1.0
        } else {
            ((self.lfo_time / self.lfo_delay) * 2.0 - 1.0).clamp(0.0, 1.0)
        };
        (self.lfo_value, fade)
    }
}

impl Instrument for Dx {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        if let Some((op, field)) = id
            .strip_prefix("op")
            .and_then(|rest| rest.split_once('_'))
            .and_then(|(n, field)| Some((n.parse::<usize>().ok()?.checked_sub(1)?, field)))
        {
            if op >= 6 {
                return;
            }
            let p = &mut self.ops[op];
            let mut env = false;
            let mut level = false;
            match field {
                "mode" => p.fixed = value >= 0.5,
                "coarse" => p.coarse = value.round(),
                "fine" => p.fine = value.round(),
                "detune" => p.detune = value.round(),
                "r1" | "r2" | "r3" | "r4" => {
                    p.rates[(field.as_bytes()[1] - b'1') as usize] = value;
                    env = true;
                }
                "l1" | "l2" | "l3" | "l4" => {
                    p.levels[(field.as_bytes()[1] - b'1') as usize] = value;
                    env = true;
                }
                "level" => {
                    p.level = value;
                    level = true;
                }
                "bp" => {
                    p.bp = value.round().clamp(0.0, 99.0) as i32;
                    level = true;
                }
                "ld" => {
                    p.ld = value.round().clamp(0.0, 99.0) as i32;
                    level = true;
                }
                "rd" => {
                    p.rd = value.round().clamp(0.0, 99.0) as i32;
                    level = true;
                }
                "lc" => {
                    p.lc = value.round().clamp(0.0, 3.0) as u8;
                    level = true;
                }
                "rc" => {
                    p.rc = value.round().clamp(0.0, 3.0) as u8;
                    level = true;
                }
                "vel" => p.vel = value,
                "rate_scale" => {
                    p.rate_scale = value;
                    env = true;
                }
                "ams" => p.ams = value.round().clamp(0.0, 3.0) as usize,
                _ => return,
            }
            for v in 0..self.voices.len() {
                if env {
                    self.set_env(op, v);
                }
                if level {
                    self.set_level(op, v);
                }
            }
            return;
        }
        match id {
            "algorithm" => self.algo = (value.round().max(0.0) as usize).min(31),
            "feedback" => {
                let fb = value.round().clamp(0.0, 7.0);
                self.feedback = if fb == 0.0 {
                    0.0
                } else {
                    std::f32::consts::PI * (fb - 7.0).exp2()
                };
            }
            "transpose" => self.transpose = value.round(),
            "osc_sync" => self.osc_sync = value >= 0.5,
            "lfo_sync" => self.lfo_sync = value >= 0.5,
            "pitch_r1" | "pitch_r2" | "pitch_r3" | "pitch_r4" => {
                self.pitch_rates[(id.as_bytes()[7] - b'1') as usize] = value.clamp(0.0, 99.0);
            }
            "pitch_l1" | "pitch_l2" | "pitch_l3" | "pitch_l4" => {
                self.pitch_levels[(id.as_bytes()[7] - b'1') as usize] = value.clamp(0.0, 99.0);
            }
            "lfo_wave" => self.lfo_wave = value.round().clamp(0.0, 5.0) as u8,
            "lfo_speed" => {
                let hz = 0.062 * (value.clamp(0.0, 99.0) * 0.1).exp2();
                self.lfo_inc = hz / self.sr;
            }
            "lfo_delay" => self.lfo_delay = (value.clamp(0.0, 99.0) / 99.0).powi(2) * 6.0,
            "lfo_pmd" => self.pmd = value / 99.0,
            "lfo_amd" => self.amd = value / 99.0,
            "pms" => self.pms = value.round().clamp(0.0, 7.0) as usize,
            "gain" => self.gain = db_to_gain(value),
            "voice_mode" => {
                let mode = value.round().clamp(0.0, 2.0) as u8;
                if mode != self.voice_mode {
                    self.voice_mode = mode;
                    self.nkeys = 0;
                    self.release_voices();
                }
            }
            "portamento" => {
                self.portamento = value.clamp(0.0, 99.0);
                let (secs, rate) = (portamento_secs(self.portamento), self.sr / CONTROL as f32);
                for v in &mut self.voices {
                    v.glide.set_time(secs, rate);
                }
            }
            _ => {
                if !self.wheels.set_param(id, value) {
                    let was = self.arp.enabled();
                    if self.arp.set_param(id, value) && !was && self.arp.enabled() {
                        // Notes played straight on the voices give way to the arpeggio.
                        self.nkeys = 0;
                        self.release_voices();
                    }
                }
            }
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.arp.key_on(pitch, velocity);
        if !self.arp.enabled() {
            self.key_on(pitch, velocity);
        }
    }

    fn note_off(&mut self, pitch: u8) {
        self.arp.key_off(pitch);
        if !self.arp.enabled() {
            self.key_off(pitch);
        }
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.arp.set_tempo(bpm);
    }

    fn all_notes_off(&mut self) {
        self.arp.clear();
        self.nkeys = 0;
        self.release_voices();
    }

    fn set_voice_limit(&mut self, limit: Option<usize>) -> bool {
        self.voice_limit = limit.map_or(VOICES, |n| n.clamp(1, VOICES));
        true
    }

    fn pitch_bend(&mut self, bend: f32) {
        self.wheels.set_bend(bend);
    }

    fn mod_wheel(&mut self, amount: f32) {
        self.wheels.set_wheel(amount);
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let algo = ALGOS[self.algo];
        let carrier_scale = OUT / (algo.carriers.count_ones() as f32).sqrt();
        let (fb_src, fb_dst) = algo.fb;
        let declick = 1.0 - (-1.0 / (DECLICK_TAU * self.sr)).exp();
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CONTROL);
            let step = self.arp.step(len, self.sr);
            if let Some(pitch) = step.off {
                self.key_off(pitch);
            }
            if let Some((pitch, velocity)) = step.on {
                self.key_on(pitch, velocity);
            }
            let (lfo, fade) = self.lfo_tick(len);
            let pitch_mod = lfo * fade * self.pmd * PMS[self.pms] + self.wheels.tick();
            let am = (0.5 + 0.5 * lfo) * fade * self.amd;
            let dt = len as f32 / self.sr;
            let inv_len = 1.0 / len as f32;
            let mut buf = [0.0f32; CONTROL];

            for v in self.voices.iter_mut() {
                if !v.sounding(algo.carriers) {
                    continue;
                }
                // Portamento moves the ratio ops; fixed-frequency ones ignore the note.
                let note_hz = midi_to_hz(v.glide.next() + self.transpose + pitch_mod);
                // The pitch EG moves every op, fixed-frequency ones too (as MSFA).
                let eg_oct = v
                    .pitch_eg
                    .advance(dt, &self.pitch_rates, &self.pitch_levels);
                let eg_mul = if eg_oct == 0.0 { 1.0 } else { eg_oct.exp2() };
                let mut from = [0.0f32; 6];
                let mut step = [0.0f32; 6];
                let mut inv_scale = [0.0f32; 6];
                for k in 0..6 {
                    let p = &self.ops[k];
                    v.ops[k].set_freq(p.freq(note_hz) * eg_mul, self.sr);
                    let env = v.envs[k].advance(dt);
                    let vel_db = -p.vel / 7.0 * 30.0 * (1.0 - v.velocity);
                    let am_db = -AMS[p.ams] * am;
                    let scale = if algo.carriers & (1 << k) != 0 {
                        carrier_scale
                    } else {
                        MAX_INDEX
                    };
                    inv_scale[k] = 1.0 / scale;
                    let target = env * v.level_gains[k] * db_to_gain(vel_db + am_db) * scale;
                    from[k] = v.gains[k];
                    step[k] = (target - from[k]) * inv_len;
                    v.gains[k] = target;
                }
                for (i, out) in buf.iter_mut().take(len).enumerate() {
                    let t = (i + 1) as f32;
                    let mut o = [0.0f32; 6];
                    let mut sum = 0.0;
                    for k in (0..6).rev() {
                        let mask = algo.mods[k];
                        let mut pm = 0.0;
                        for (j, &oj) in o.iter().enumerate() {
                            if mask & (1 << j) != 0 {
                                pm += oj;
                            }
                        }
                        let g = from[k] + step[k] * t;
                        if k == fb_dst && self.feedback > 0.0 {
                            let h = v.hist[fb_src];
                            pm += self.feedback * 0.5 * (h[0] + h[1]);
                        }
                        let unit = v.ops[k].next(pm, 1.0);
                        o[k] = if algo.carriers & (1 << k) != 0 {
                            // Carriers are heard: a rate-99 segment would step their level, so
                            // it is rounded over ~1 ms as the shared envelopes are. Modulators
                            // keep the DX's snap.
                            v.out[k] += (g - v.out[k]) * declick;
                            unit * v.out[k]
                        } else {
                            unit * g
                        };
                        // Feedback sees the op at its own output level, not the routing scale.
                        let h = &mut v.hist[k];
                        h[1] = h[0];
                        h[0] = o[k] * inv_scale[k];
                        if algo.carriers & (1 << k) != 0 {
                            sum += o[k];
                        }
                    }
                    *out += sum * v.fade.next();
                }
                if v.fade.is_done() {
                    v.envs = Default::default();
                    v.out = [0.0; 6];
                    v.gains = [0.0; 6];
                    v.fade.clear();
                }
            }
            for (i, &x) in buf.iter().take(len).enumerate() {
                left[start + i] += x * self.gain;
                right[start + i] += x * self.gain;
            }
            start += len;
        }
    }
}

/// A preset from per-operator rows: `(op, coarse, fine, detune, level, [R1..R4], [L1..L4],
/// velocity)`, plus global `(id, value)` pairs.
macro_rules! dx_preset {
    (
        $name:literal, $tags:expr,
        [$(($gid:literal, $gv:expr)),* $(,)?],
        [$(($n:literal, $c:expr, $f:expr, $d:expr, $lv:expr,
            [$r1:expr, $r2:expr, $r3:expr, $r4:expr],
            [$l1:expr, $l2:expr, $l3:expr, $l4:expr], $vel:expr)),* $(,)?]
    ) => {
        Preset {
            name: $name,
            tags: $tags,
            params: &[
                $(($gid, $gv),)*
                $(
                    (concat!("op", $n, "_coarse"), $c),
                    (concat!("op", $n, "_fine"), $f),
                    (concat!("op", $n, "_detune"), $d),
                    (concat!("op", $n, "_level"), $lv),
                    (concat!("op", $n, "_r1"), $r1),
                    (concat!("op", $n, "_r2"), $r2),
                    (concat!("op", $n, "_r3"), $r3),
                    (concat!("op", $n, "_r4"), $r4),
                    (concat!("op", $n, "_l1"), $l1),
                    (concat!("op", $n, "_l2"), $l2),
                    (concat!("op", $n, "_l3"), $l3),
                    (concat!("op", $n, "_l4"), $l4),
                    (concat!("op", $n, "_vel"), $vel),
                )*
            ],
        }
    };
}

static PRESETS: &[Preset] = &[
    dx_preset!(
        "Tine Piano",
        &["keys", "epiano", "80s", "dx", "classic"],
        [
            ("algorithm", 4.0),
            ("feedback", 6.0),
            ("gain", -1.5),
            // The tine modulators ease off up the keyboard, so the top stays sweet.
            ("op2_bp", 41.0),
            ("op2_rd", 40.0),
            ("op2_rc", 1.0),
            ("op6_bp", 41.0),
            ("op6_rd", 30.0),
            ("op6_rc", 1.0),
        ],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [96.0, 25.0, 25.0, 67.0],
                [99.0, 75.0, 0.0, 0.0],
                2.0
            ),
            (
                2,
                1.0,
                0.0,
                0.0,
                70.0,
                [95.0, 50.0, 35.0, 78.0],
                [99.0, 75.0, 0.0, 0.0],
                6.0
            ),
            (
                3,
                1.0,
                0.0,
                3.0,
                93.0,
                [95.0, 29.0, 20.0, 50.0],
                [99.0, 95.0, 0.0, 0.0],
                2.0
            ),
            (
                4,
                14.0,
                0.0,
                0.0,
                58.0,
                [95.0, 20.0, 20.0, 50.0],
                [99.0, 95.0, 0.0, 0.0],
                7.0
            ),
            (
                5,
                1.0,
                0.0,
                -3.0,
                85.0,
                [95.0, 29.0, 20.0, 50.0],
                [99.0, 95.0, 0.0, 0.0],
                0.0
            ),
            (
                6,
                1.0,
                0.0,
                0.0,
                66.0,
                [95.0, 29.0, 20.0, 50.0],
                [99.0, 95.0, 0.0, 0.0],
                5.0
            ),
        ]
    ),
    dx_preset!(
        "Rubber Bass",
        &["bass", "80s", "dx", "punchy"],
        [("algorithm", 0.0), ("feedback", 5.0), ("gain", 0.5)],
        [
            (
                1,
                0.0,
                0.0,
                0.0,
                99.0,
                [95.0, 60.0, 40.0, 60.0],
                [99.0, 85.0, 70.0, 0.0],
                1.0
            ),
            (
                2,
                0.0,
                0.0,
                0.0,
                82.0,
                [95.0, 70.0, 40.0, 60.0],
                [99.0, 70.0, 50.0, 0.0],
                4.0
            ),
            (
                3,
                0.0,
                0.0,
                0.0,
                90.0,
                [95.0, 40.0, 30.0, 60.0],
                [99.0, 80.0, 0.0, 0.0],
                0.0
            ),
            (
                4,
                1.0,
                0.0,
                0.0,
                75.0,
                [95.0, 75.0, 40.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                3.0
            ),
            (
                5,
                3.0,
                0.0,
                0.0,
                60.0,
                [95.0, 80.0, 40.0, 60.0],
                [99.0, 50.0, 0.0, 0.0],
                0.0
            ),
            (
                6,
                1.0,
                0.0,
                0.0,
                70.0,
                [95.0, 70.0, 40.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                0.0
            ),
        ]
    ),
    dx_preset!(
        "Bright Brass",
        &["brass", "80s", "dx", "bright", "stab"],
        [
            ("algorithm", 21.0),
            ("feedback", 7.0),
            ("gain", -5.0),
            // A lip blip: each note scoops up from a touch flat and falls off on release.
            ("pitch_r1", 88.0),
            ("pitch_l4", 47.0),
        ],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [72.0, 76.0, 99.0, 71.0],
                [99.0, 88.0, 96.0, 0.0],
                0.0
            ),
            (
                2,
                1.0,
                0.0,
                0.0,
                86.0,
                [62.0, 51.0, 29.0, 71.0],
                [82.0, 95.0, 96.0, 0.0],
                2.0
            ),
            (
                3,
                1.0,
                0.0,
                2.0,
                98.0,
                [72.0, 76.0, 99.0, 71.0],
                [99.0, 88.0, 96.0, 0.0],
                0.0
            ),
            (
                4,
                1.0,
                0.0,
                -2.0,
                97.0,
                [72.0, 76.0, 99.0, 71.0],
                [99.0, 88.0, 96.0, 0.0],
                0.0
            ),
            (
                5,
                1.0,
                0.0,
                0.0,
                96.0,
                [72.0, 76.0, 99.0, 71.0],
                [99.0, 88.0, 96.0, 0.0],
                0.0
            ),
            (
                6,
                1.0,
                0.0,
                0.0,
                80.0,
                [62.0, 51.0, 29.0, 71.0],
                [82.0, 95.0, 96.0, 0.0],
                2.0
            ),
        ]
    ),
    dx_preset!(
        "String Section",
        &["strings", "pad", "dx", "warm"],
        [
            ("algorithm", 1.0),
            ("feedback", 4.0),
            ("lfo_speed", 30.0),
            ("lfo_pmd", 6.0),
            ("gain", -2.5)
        ],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [45.0, 24.0, 20.0, 41.0],
                [99.0, 85.0, 70.0, 0.0],
                0.0
            ),
            (
                2,
                1.0,
                0.0,
                0.0,
                75.0,
                [75.0, 85.0, 54.0, 41.0],
                [99.0, 90.0, 80.0, 0.0],
                1.0
            ),
            (
                3,
                1.0,
                0.0,
                3.0,
                95.0,
                [45.0, 24.0, 20.0, 41.0],
                [99.0, 85.0, 70.0, 0.0],
                0.0
            ),
            (
                4,
                3.0,
                0.0,
                0.0,
                60.0,
                [50.0, 30.0, 25.0, 41.0],
                [99.0, 85.0, 75.0, 0.0],
                0.0
            ),
            (
                5,
                1.0,
                0.0,
                -3.0,
                70.0,
                [50.0, 30.0, 25.0, 41.0],
                [99.0, 85.0, 75.0, 0.0],
                0.0
            ),
            (
                6,
                1.0,
                0.0,
                0.0,
                65.0,
                [50.0, 30.0, 25.0, 41.0],
                [99.0, 85.0, 75.0, 0.0],
                0.0
            ),
        ]
    ),
    dx_preset!(
        "Tubular Bells",
        &["bell", "chime", "dx", "long"],
        [("algorithm", 4.0), ("gain", -2.0)],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [95.0, 22.0, 25.0, 30.0],
                [99.0, 0.0, 0.0, 0.0],
                0.0
            ),
            (
                2,
                3.0,
                50.0,
                0.0,
                78.0,
                [95.0, 24.0, 25.0, 30.0],
                [99.0, 0.0, 0.0, 0.0],
                3.0
            ),
            (
                3,
                1.0,
                0.0,
                4.0,
                92.0,
                [95.0, 22.0, 25.0, 30.0],
                [99.0, 0.0, 0.0, 0.0],
                0.0
            ),
            (
                4,
                3.0,
                50.0,
                -2.0,
                74.0,
                [95.0, 24.0, 25.0, 30.0],
                [99.0, 0.0, 0.0, 0.0],
                3.0
            ),
            (
                5,
                2.0,
                0.0,
                0.0,
                85.0,
                [95.0, 30.0, 25.0, 30.0],
                [99.0, 0.0, 0.0, 0.0],
                0.0
            ),
            (
                6,
                5.0,
                0.0,
                0.0,
                70.0,
                [95.0, 35.0, 25.0, 30.0],
                [99.0, 0.0, 0.0, 0.0],
                2.0
            ),
        ]
    ),
    dx_preset!(
        "Marimba",
        &["mallet", "percussive", "dx", "wood"],
        [("algorithm", 4.0), ("gain", 6.5)],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [99.0, 45.0, 30.0, 50.0],
                [99.0, 0.0, 0.0, 0.0],
                1.0
            ),
            (
                2,
                4.0,
                0.0,
                0.0,
                80.0,
                [99.0, 70.0, 30.0, 50.0],
                [99.0, 0.0, 0.0, 0.0],
                5.0
            ),
            (
                3,
                4.0,
                0.0,
                0.0,
                70.0,
                [99.0, 62.0, 30.0, 50.0],
                [99.0, 0.0, 0.0, 0.0],
                2.0
            ),
            (
                4,
                1.0,
                0.0,
                0.0,
                60.0,
                [99.0, 80.0, 30.0, 50.0],
                [99.0, 0.0, 0.0, 0.0],
                3.0
            ),
        ]
    ),
    dx_preset!(
        "Harpsichord",
        &["keys", "baroque", "dx", "bright", "pluck"],
        [("algorithm", 4.0), ("feedback", 4.0), ("gain", 2.5)],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [95.0, 40.0, 30.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                1.0
            ),
            (
                2,
                3.0,
                0.0,
                0.0,
                82.0,
                [95.0, 50.0, 30.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                2.0
            ),
            (
                3,
                2.0,
                0.0,
                2.0,
                92.0,
                [95.0, 45.0, 30.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                1.0
            ),
            (
                4,
                5.0,
                0.0,
                0.0,
                78.0,
                [95.0, 55.0, 30.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                2.0
            ),
            (
                5,
                4.0,
                0.0,
                -2.0,
                80.0,
                [95.0, 45.0, 30.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                1.0
            ),
            (
                6,
                7.0,
                0.0,
                0.0,
                70.0,
                [95.0, 55.0, 30.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                2.0
            ),
        ]
    ),
    dx_preset!(
        "Funk Clav",
        &["keys", "clav", "funk", "dx"],
        [("algorithm", 2.0), ("feedback", 6.0), ("gain", 1.5)],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [95.0, 40.0, 30.0, 90.0],
                [99.0, 60.0, 0.0, 0.0],
                2.0
            ),
            (
                2,
                3.0,
                0.0,
                0.0,
                85.0,
                [95.0, 55.0, 30.0, 90.0],
                [99.0, 50.0, 0.0, 0.0],
                4.0
            ),
            (
                3,
                1.0,
                0.0,
                0.0,
                80.0,
                [95.0, 60.0, 30.0, 90.0],
                [99.0, 40.0, 0.0, 0.0],
                3.0
            ),
            (
                4,
                1.0,
                0.0,
                0.0,
                99.0,
                [95.0, 45.0, 30.0, 90.0],
                [99.0, 60.0, 0.0, 0.0],
                2.0
            ),
            (
                5,
                3.0,
                0.0,
                0.0,
                80.0,
                [95.0, 60.0, 30.0, 90.0],
                [99.0, 50.0, 0.0, 0.0],
                4.0
            ),
            (
                6,
                1.0,
                0.0,
                0.0,
                75.0,
                [95.0, 60.0, 30.0, 90.0],
                [99.0, 40.0, 0.0, 0.0],
                3.0
            ),
        ]
    ),
    dx_preset!(
        "Breathy Flute",
        &["flute", "woodwind", "dx", "soft"],
        [
            ("algorithm", 4.0),
            ("gain", 4.0),
            ("feedback", 7.0),
            ("lfo_speed", 35.0),
            ("lfo_delay", 40.0),
            ("lfo_pmd", 12.0),
            ("lfo_wave", 4.0),
        ],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [60.0, 40.0, 40.0, 60.0],
                [99.0, 95.0, 90.0, 0.0],
                1.0
            ),
            (
                2,
                1.0,
                0.0,
                0.0,
                62.0,
                [60.0, 40.0, 40.0, 60.0],
                [99.0, 90.0, 85.0, 0.0],
                2.0
            ),
            (
                3,
                2.0,
                0.0,
                0.0,
                70.0,
                [55.0, 40.0, 40.0, 60.0],
                [99.0, 90.0, 80.0, 0.0],
                1.0
            ),
            (
                4,
                1.0,
                0.0,
                0.0,
                50.0,
                [55.0, 40.0, 40.0, 60.0],
                [99.0, 90.0, 80.0, 0.0],
                0.0
            ),
            (
                5,
                1.0,
                0.0,
                0.0,
                60.0,
                [70.0, 40.0, 40.0, 60.0],
                [99.0, 80.0, 70.0, 0.0],
                0.0
            ),
            (
                6,
                1.0,
                0.0,
                0.0,
                72.0,
                [70.0, 40.0, 40.0, 60.0],
                [99.0, 80.0, 70.0, 0.0],
                0.0
            ),
        ]
    ),
    dx_preset!(
        "Sync Lead",
        &["lead", "80s", "dx", "bright", "vibrato"],
        [
            ("algorithm", 0.0),
            ("feedback", 7.0),
            ("lfo_speed", 38.0),
            ("lfo_delay", 50.0),
            ("lfo_pmd", 15.0),
            ("lfo_wave", 4.0),
        ],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [99.0, 60.0, 99.0, 70.0],
                [99.0, 95.0, 95.0, 0.0],
                0.0
            ),
            (
                2,
                1.0,
                0.0,
                0.0,
                85.0,
                [99.0, 60.0, 99.0, 70.0],
                [99.0, 90.0, 90.0, 0.0],
                2.0
            ),
            (
                3,
                1.0,
                0.0,
                7.0,
                90.0,
                [99.0, 60.0, 99.0, 70.0],
                [99.0, 95.0, 95.0, 0.0],
                0.0
            ),
            (
                4,
                1.0,
                0.0,
                0.0,
                85.0,
                [99.0, 60.0, 99.0, 70.0],
                [99.0, 90.0, 90.0, 0.0],
                2.0
            ),
            (
                5,
                2.0,
                0.0,
                0.0,
                70.0,
                [99.0, 60.0, 99.0, 70.0],
                [99.0, 90.0, 90.0, 0.0],
                0.0
            ),
            (
                6,
                1.0,
                0.0,
                0.0,
                80.0,
                [99.0, 60.0, 99.0, 70.0],
                [99.0, 90.0, 90.0, 0.0],
                0.0
            ),
        ]
    ),
    dx_preset!(
        "Choir Pad",
        &["pad", "choir", "dx", "airy"],
        [
            ("algorithm", 30.0),
            ("gain", 5.0),
            ("feedback", 3.0),
            ("lfo_speed", 25.0),
            ("lfo_amd", 15.0),
            ("lfo_pmd", 5.0),
        ],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                90.0,
                [40.0, 30.0, 20.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
            (
                2,
                2.0,
                0.0,
                3.0,
                80.0,
                [38.0, 30.0, 20.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
            (
                3,
                1.0,
                0.0,
                -4.0,
                88.0,
                [42.0, 30.0, 20.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
            (
                4,
                3.0,
                0.0,
                0.0,
                70.0,
                [36.0, 30.0, 20.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
            (
                5,
                1.0,
                0.0,
                2.0,
                85.0,
                [40.0, 30.0, 20.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
            (
                6,
                4.0,
                0.0,
                0.0,
                60.0,
                [40.0, 30.0, 20.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
        ]
    ),
    dx_preset!(
        "Glass Bell Pad",
        &["pad", "bell", "glassy", "dx", "80s"],
        [("algorithm", 4.0), ("feedback", 2.0)],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [50.0, 25.0, 20.0, 30.0],
                [99.0, 90.0, 80.0, 0.0],
                0.0
            ),
            (
                2,
                7.0,
                0.0,
                0.0,
                68.0,
                [60.0, 30.0, 20.0, 30.0],
                [99.0, 80.0, 70.0, 0.0],
                2.0
            ),
            (
                3,
                2.0,
                0.0,
                5.0,
                92.0,
                [50.0, 25.0, 20.0, 30.0],
                [99.0, 90.0, 80.0, 0.0],
                0.0
            ),
            (
                4,
                9.0,
                0.0,
                0.0,
                64.0,
                [60.0, 30.0, 20.0, 30.0],
                [99.0, 80.0, 70.0, 0.0],
                2.0
            ),
            (
                5,
                4.0,
                0.0,
                -5.0,
                75.0,
                [50.0, 25.0, 20.0, 30.0],
                [99.0, 90.0, 80.0, 0.0],
                0.0
            ),
            (
                6,
                11.0,
                0.0,
                0.0,
                60.0,
                [60.0, 30.0, 20.0, 30.0],
                [99.0, 80.0, 70.0, 0.0],
                2.0
            ),
        ]
    ),
    dx_preset!(
        "Pipe Organ",
        &["organ", "dx", "sustained"],
        [("algorithm", 31.0), ("gain", 4.0)],
        [
            (
                1,
                0.0,
                0.0,
                0.0,
                85.0,
                [99.0, 99.0, 99.0, 90.0],
                [99.0, 99.0, 99.0, 0.0],
                0.0
            ),
            (
                2,
                1.0,
                0.0,
                0.0,
                99.0,
                [99.0, 99.0, 99.0, 90.0],
                [99.0, 99.0, 99.0, 0.0],
                0.0
            ),
            (
                3,
                2.0,
                0.0,
                0.0,
                85.0,
                [99.0, 99.0, 99.0, 90.0],
                [99.0, 99.0, 99.0, 0.0],
                0.0
            ),
            (
                4,
                3.0,
                0.0,
                0.0,
                80.0,
                [99.0, 99.0, 99.0, 90.0],
                [99.0, 99.0, 99.0, 0.0],
                0.0
            ),
            (
                5,
                4.0,
                0.0,
                0.0,
                75.0,
                [99.0, 99.0, 99.0, 90.0],
                [99.0, 99.0, 99.0, 0.0],
                0.0
            ),
            (
                6,
                8.0,
                0.0,
                0.0,
                70.0,
                [99.0, 99.0, 99.0, 90.0],
                [99.0, 99.0, 99.0, 0.0],
                0.0
            ),
        ]
    ),
    dx_preset!(
        "Pick Bass",
        &["bass", "80s", "bright", "mono"],
        [("algorithm", 0.0), ("feedback", 6.0), ("gain", 5.0)],
        [
            (
                1,
                0.0,
                0.0,
                0.0,
                99.0,
                [99.0, 45.0, 25.0, 70.0],
                [94.0, 93.0, 90.0, 0.0],
                2.0
            ),
            (
                2,
                0.0,
                0.0,
                0.0,
                80.0,
                [99.0, 60.0, 30.0, 70.0],
                [99.0, 80.0, 70.0, 0.0],
                4.0
            ),
            (
                3,
                0.0,
                0.0,
                1.0,
                78.0,
                [99.0, 50.0, 30.0, 70.0],
                [99.0, 85.0, 0.0, 0.0],
                1.0
            ),
            (
                4,
                1.0,
                0.0,
                0.0,
                72.0,
                [99.0, 70.0, 30.0, 70.0],
                [99.0, 50.0, 0.0, 0.0],
                5.0
            ),
        ]
    ),
    dx_preset!(
        "FM Vibes",
        &["bell", "keys", "soft", "clean"],
        [
            ("algorithm", 4.0),
            ("gain", 3.0),
            ("lfo_wave", 4.0),
            ("lfo_speed", 40.0),
            ("lfo_amd", 25.0),
            ("op1_ams", 1.0),
            ("op3_ams", 1.0),
        ],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [99.0, 32.0, 28.0, 50.0],
                [99.0, 85.0, 0.0, 0.0],
                2.0
            ),
            (
                2,
                4.0,
                0.0,
                0.0,
                60.0,
                [99.0, 60.0, 40.0, 50.0],
                [99.0, 40.0, 0.0, 0.0],
                4.0
            ),
            (
                3,
                1.0,
                0.0,
                3.0,
                90.0,
                [99.0, 32.0, 28.0, 50.0],
                [99.0, 85.0, 0.0, 0.0],
                2.0
            ),
            (
                4,
                3.0,
                0.0,
                0.0,
                55.0,
                [99.0, 75.0, 40.0, 50.0],
                [99.0, 0.0, 0.0, 0.0],
                5.0
            ),
            (
                5,
                4.0,
                0.0,
                -2.0,
                70.0,
                [99.0, 55.0, 30.0, 50.0],
                [99.0, 0.0, 0.0, 0.0],
                2.0
            ),
            (
                6,
                14.0,
                0.0,
                0.0,
                45.0,
                [99.0, 80.0, 40.0, 50.0],
                [99.0, 0.0, 0.0, 0.0],
                6.0
            ),
        ]
    ),
    dx_preset!(
        "Koto Pluck",
        &["pluck", "bright", "clean"],
        [("algorithm", 0.0), ("feedback", 4.0), ("gain", 7.0)],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [99.0, 35.0, 15.0, 55.0],
                [92.0, 84.0, 0.0, 0.0],
                2.0
            ),
            (
                2,
                3.0,
                0.0,
                0.0,
                78.0,
                [99.0, 65.0, 30.0, 55.0],
                [99.0, 0.0, 0.0, 0.0],
                5.0
            ),
            (
                3,
                2.0,
                0.0,
                2.0,
                85.0,
                [99.0, 40.0, 15.0, 55.0],
                [92.0, 80.0, 0.0, 0.0],
                2.0
            ),
            (
                4,
                5.0,
                0.0,
                0.0,
                65.0,
                [99.0, 80.0, 30.0, 55.0],
                [99.0, 0.0, 0.0, 0.0],
                6.0
            ),
        ]
    ),
    dx_preset!(
        "Space Pad",
        &["pad", "ambient", "wide", "80s"],
        [
            ("algorithm", 4.0),
            ("feedback", 3.0),
            ("gain", 5.5),
            ("lfo_wave", 0.0),
            ("lfo_speed", 25.0),
            ("lfo_pmd", 6.0),
        ],
        [
            (
                1,
                1.0,
                0.0,
                -4.0,
                92.0,
                [40.0, 30.0, 25.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
            (
                2,
                2.0,
                0.0,
                0.0,
                62.0,
                [35.0, 25.0, 25.0, 35.0],
                [99.0, 80.0, 70.0, 0.0],
                1.0
            ),
            (
                3,
                1.0,
                0.0,
                4.0,
                92.0,
                [40.0, 30.0, 25.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
            (
                4,
                1.0,
                0.0,
                0.0,
                58.0,
                [30.0, 25.0, 25.0, 35.0],
                [99.0, 85.0, 80.0, 0.0],
                1.0
            ),
            (
                5,
                0.0,
                0.0,
                0.0,
                80.0,
                [35.0, 30.0, 25.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
            (
                6,
                3.0,
                0.0,
                0.0,
                50.0,
                [30.0, 20.0, 25.0, 35.0],
                [99.0, 70.0, 60.0, 0.0],
                0.0
            ),
        ]
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_99_release_ramps_and_a_stolen_voice_fades_out() {
        let mut s = Dx::new(48_000.0);
        s.note_on(48, 0.8);
        let mut l = vec![0.0; 4_800];
        let mut r = vec![0.0; 4_800];
        s.render(&mut l, &mut r);
        let held = l[2_400..].iter().fold(0f32, |m, x| m.max(x.abs()));
        s.note_off(48);
        let (mut l, mut r) = (vec![0.0; 480], vec![0.0; 480]);
        s.render(&mut l, &mut r);
        // R4 = 99 is still fast, but the level ramps down over about a millisecond.
        let step = l
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(step < 0.2 * held, "{step} vs {held}");
        assert!(l[200..].iter().all(|x| x.abs() < 1e-3));

        for p in 0..VOICES as u8 {
            s.note_on(40 + p, 0.8);
        }
        s.render(&mut l, &mut r);
        s.note_on(70, 0.8);
        let tail = (VOICES..VOICES + TAILS)
            .find(|&t| s.voices[t].fade.is_fading())
            .expect("a fading tail");
        assert_eq!((s.voices[tail].pitch, s.voices[0].pitch), (40, 70));
        s.render(&mut l, &mut r);
        assert!(!s.voice_active(&s.voices[tail]), "gone after 10 ms");
    }

    /// The algorithm labels spell exactly the modulators and carriers of `ALGOS`.
    #[test]
    fn algorithm_labels_match_the_chart() {
        // A small parser for the label notation: `>` chains, `+` lists, parentheses group.
        fn parse(src: &str) -> ([u8; 6], u8) {
            let s: Vec<char> = src
                .split_once(": ")
                .unwrap()
                .1
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            let mut mods = [0u8; 6];
            let mut i = 0;
            // Returns (ops whose output leaves, ops that take what feeds the term).
            fn list(s: &[char], i: &mut usize, mods: &mut [u8; 6]) -> (u8, u8) {
                let (mut outs, mut ins) = chain(s, i, mods);
                while *i < s.len() && s[*i] == '+' {
                    *i += 1;
                    let (o, n) = chain(s, i, mods);
                    outs |= o;
                    ins |= n;
                }
                (outs, ins)
            }
            fn chain(s: &[char], i: &mut usize, mods: &mut [u8; 6]) -> (u8, u8) {
                let (mut outs, ins) = term(s, i, mods);
                while *i < s.len() && s[*i] == '>' {
                    *i += 1;
                    let (o, n) = term(s, i, mods);
                    for to in 0..6 {
                        if n & (1 << to) != 0 {
                            mods[to] |= outs;
                        }
                    }
                    outs = o;
                }
                (outs, ins)
            }
            fn term(s: &[char], i: &mut usize, mods: &mut [u8; 6]) -> (u8, u8) {
                if s[*i] == '(' {
                    *i += 1;
                    let r = list(s, i, mods);
                    assert_eq!(s[*i], ')');
                    *i += 1;
                    return r;
                }
                let op = 1u8 << (s[*i].to_digit(10).unwrap() - 1);
                *i += 1;
                (op, op)
            }
            let (carriers, _) = list(&s, &mut i, &mut mods);
            assert_eq!(i, s.len(), "{src}");
            (mods, carriers)
        }
        assert_eq!(ALGO_NAMES.len(), 32);
        for (k, (label, algo)) in ALGO_NAMES.iter().zip(ALGOS.iter()).enumerate() {
            assert!(label.starts_with(&format!("{}: ", k + 1)), "{label}");
            assert_eq!(parse(label), (algo.mods, algo.carriers), "{label}");
        }
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Dx::new(48_000.0);
        s.note_on(60, 1.0);
        let (mut l, mut r) = (vec![0.0; 9_600], vec![0.0; 9_600]);
        s.render(&mut l, &mut r);
        let p = peak(&l);
        assert!(l.iter().all(|x| x.is_finite()));
        assert!(p > 0.1 && p < 0.8, "peak {p}");
        s.note_off(60);
        for _ in 0..10 {
            l.fill(0.0);
            r.fill(0.0);
            s.render(&mut l, &mut r);
        }
        assert!(peak(&l) < 1e-3);
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = Dx::new(48_000.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.8);
    }

    #[test]
    fn presets_are_valid_and_a_chord_stays_in_range() {
        assert!((12..=32).contains(&PRESETS.len()));
        for preset in PRESETS {
            let mut s = Dx::new(48_000.0);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            for pitch in [48, 55, 60, 64, 67] {
                s.note_on(pitch, 1.0);
            }
            let (mut l, mut r) = (vec![0.0; 12_000], vec![0.0; 12_000]);
            s.render(&mut l, &mut r);
            let p = peak(&l);
            assert!(l.iter().all(|x| x.is_finite()), "{}", preset.name);
            assert!(p > 0.05 && p < 1.0, "{}: peak {p}", preset.name);
        }
    }

    /// Peak of op 1 alone (a pure sine carrier) for a note.
    fn op1_peak(setup: &[(&str, f32)], pitch: u8) -> f32 {
        let mut s = Dx::new(48_000.0);
        for &(id, v) in setup {
            s.set_param(id, v);
        }
        s.note_on(pitch, 1.0);
        let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
        s.render(&mut l, &mut r);
        peak(&l[2_400..])
    }

    #[test]
    fn keyboard_level_scaling_follows_the_break_point() {
        let scaled = [("op1_bp", 39.0), ("op1_rd", 99.0), ("op1_rc", 1.0)];
        let low = op1_peak(&scaled, 48);
        let high = op1_peak(&scaled, 100);
        assert!(low > 0.1, "below the break point stays loud: {low}");
        assert!(
            high < low * 0.3,
            "-EXP right depth quiets high notes: {high} vs {low}"
        );
        // Depth 0 (the default) leaves every key at the same level.
        let a = op1_peak(&[], 36);
        let b = op1_peak(&[], 96);
        assert!((a - b).abs() < 0.01 * a, "{a} vs {b}");
        // The curves: +LIN boosts, never past full level; -LIN on the left quiets low keys.
        assert!(scale_level(90, 39, 0, 50, 0, 3) > 0);
        assert!(scale_level(30, 39, 50, 0, 0, 0) < 0);
        assert_eq!(scale_level(56, 39, 99, 99, 1, 1), 0, "at the break point");
        assert_eq!(op_level_gain(99.0, 50.0), 1.0);
    }

    /// Zero crossings per second of op 1 over `range` of a note's first second.
    fn crossing_rate(setup: &[(&str, f32)], range: std::ops::Range<usize>) -> f32 {
        let mut s = Dx::new(48_000.0);
        for &(id, v) in setup {
            s.set_param(id, v);
        }
        s.note_on(60, 1.0);
        let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
        s.render(&mut l, &mut r);
        let x = &l[range.clone()];
        let n = x
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        n as f32 * 48_000.0 / range.len() as f32
    }

    #[test]
    fn pitch_eg_bends_the_note_and_neutral_levels_leave_it() {
        let plain = crossing_rate(&[], 2_400..9_600);
        let expected = 2.0 * midi_to_hz(60.0);
        assert!((plain - expected).abs() < 0.03 * expected, "{plain}");
        let neutral = [("pitch_r1", 20.0), ("pitch_r2", 30.0), ("pitch_l4", 50.0)];
        let n = crossing_rate(&neutral, 2_400..9_600);
        assert!((n - plain).abs() < 0.01 * plain, "{n} vs {plain}");
        // Starts at L4 = L1 = 99 (4 octaves up) and glides slowly down to L2 = 50.
        let blip = [("pitch_l4", 99.0), ("pitch_l1", 99.0), ("pitch_r2", 85.0)];
        let early = crossing_rate(&blip, 0..2_400);
        let late = crossing_rate(&blip, 40_000..48_000);
        assert!(early > 8.0 * plain, "starts sharp: {early} vs {plain}");
        assert!(
            (late - plain).abs() < 0.03 * plain,
            "settles: {late} vs {plain}"
        );
        // A rising segment with a slow rate.
        let rise = [("pitch_l1", 99.0), ("pitch_r1", 60.0)];
        assert!(crossing_rate(&rise, 40_000..48_000) > crossing_rate(&rise, 0..4_800));
    }

    /// The second of two notes on one voice, the first played out to silence.
    fn second_note(osc_sync: f32) -> Vec<f32> {
        let mut s = Dx::new(48_000.0);
        s.set_param("osc_sync", osc_sync);
        let (mut l, mut r) = (vec![0.0; 4_801], vec![0.0; 4_801]);
        s.note_on(60, 1.0);
        s.render(&mut l, &mut r);
        s.note_off(60);
        for _ in 0..4 {
            s.render(&mut l, &mut r);
        }
        assert!(!s.voice_active(&s.voices[0]));
        l.fill(0.0);
        r.fill(0.0);
        s.note_on(60, 1.0);
        s.render(&mut l, &mut r);
        l
    }

    #[test]
    fn syncs_restart_the_oscillators_and_the_lfo() {
        let mut fresh = Dx::new(48_000.0);
        let (mut l, mut r) = (vec![0.0; 4_801], vec![0.0; 4_801]);
        fresh.note_on(60, 1.0);
        fresh.render(&mut l, &mut r);
        assert_eq!(second_note(1.0), l, "key sync restarts the phases");
        assert_ne!(second_note(0.0), l, "free-running operators");

        let mut s = Dx::new(48_000.0);
        s.lfo_phase = 0.2;
        s.note_on(60, 1.0);
        assert_eq!(s.lfo_phase, 0.5, "LFO restarted");
        s.set_param("lfo_sync", 0.0);
        s.lfo_phase = 0.2;
        s.note_on(64, 1.0);
        assert_eq!(s.lfo_phase, 0.2, "free-running LFO");
    }

    #[test]
    fn algorithm_table_matches_the_dx7_chart() {
        for (i, a) in ALGOS.iter().enumerate() {
            assert!(a.carriers != 0, "alg {} has a carrier", i + 1);
            for (k, &m) in a.mods.iter().enumerate() {
                assert_eq!(
                    m & ((1 << (k + 1)) - 1),
                    0,
                    "alg {}: op {} fed from below",
                    i + 1,
                    k + 1
                );
                assert_eq!(m & a.carriers, 0, "alg {}: a carrier modulates", i + 1);
            }
            assert!(a.fb.0 < 6 && a.fb.1 < 6);
            // Every op is either a carrier or modulates something.
            let used = a.mods.iter().fold(a.carriers, |acc, &m| acc | m);
            assert_eq!(used, 0b11_1111, "alg {} uses all six ops", i + 1);
        }
        // Spot checks against the chart.
        assert_eq!(ALGOS[0].carriers, O1 | O3);
        assert_eq!(ALGOS[0].fb, (5, 5));
        assert_eq!(ALGOS[1].fb, (1, 1));
        assert_eq!(ALGOS[4].carriers, O1 | O3 | O5);
        assert_eq!(ALGOS[31].carriers, 0b11_1111);
        assert_eq!(ALGOS[3].fb, (3, 5), "alg 4 loops op 4 back into op 6");
    }
    fn render_dx(s: &mut Dx, n: usize) -> Vec<f32> {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        l
    }

    fn held(s: &Dx) -> Vec<u8> {
        s.voices
            .iter()
            .filter(|v| v.held)
            .map(|v| v.pitch)
            .collect()
    }

    fn sounding(s: &Dx) -> usize {
        s.voices.iter().filter(|v| s.voice_active(v)).count()
    }

    #[test]
    fn a_live_voice_limit_steals_within_the_cap_and_lifts_again() {
        let mut s = Dx::new(48_000.0);
        s.set_voice_limit(Some(4));
        for pitch in 60..68 {
            s.note_on(pitch, 0.8);
        }
        render_dx(&mut s, 256);
        assert!(sounding(&s) <= 4, "{} sounding", sounding(&s));
        assert!(sounding(&s) > 0);
        // Lifting the cap lets the next notes take all the voices again.
        s.set_voice_limit(None);
        for pitch in 40..48 {
            s.note_on(pitch, 0.8);
        }
        render_dx(&mut s, 256);
        assert!(sounding(&s) > 4, "{} sounding", sounding(&s));
    }

    #[test]
    fn mono_and_legato_play_one_note_and_return_to_held_keys() {
        for mode in [1.0, 2.0] {
            let mut s = Dx::new(48_000.0);
            s.set_param("voice_mode", mode);
            s.set_param("op1_r4", 99.0);
            s.note_on(60, 1.0);
            s.note_on(64, 1.0);
            s.note_on(67, 1.0);
            let l = render_dx(&mut s, 4_800);
            assert!(peak(&l) > 0.05 && peak(&l) < 1.0, "mode {mode}");
            assert_eq!(held(&s), [67]);
            assert_eq!(sounding(&s), 1, "mode {mode}");
            // Releasing the top key goes back to the latest key still held.
            s.note_off(67);
            assert_eq!(held(&s), [64]);
            s.note_off(60);
            assert_eq!(held(&s), [64]);
            render_dx(&mut s, 960);
            assert_eq!(sounding(&s), 1, "mode {mode}");
            s.note_off(64);
            assert!(held(&s).is_empty());
            render_dx(&mut s, 9_600);
            assert_eq!(sounding(&s), 0, "mode {mode}");
            assert!(peak(&render_dx(&mut s, 480)) < 1e-6);
        }
    }

    #[test]
    fn portamento_glides_from_the_last_note() {
        let mut s = Dx::new(48_000.0);
        s.set_param("voice_mode", 2.0);
        // 50 is about half a second.
        s.set_param("portamento", 50.0);
        s.note_on(48, 1.0);
        render_dx(&mut s, 480);
        s.note_on(60, 1.0);
        render_dx(&mut s, 6_000);
        let mid = s.voices.iter().find(|v| v.held).unwrap().glide.value();
        assert!(mid > 50.0 && mid < 58.0, "{mid}");
        render_dx(&mut s, 19_200);
        assert_eq!(
            s.voices.iter().find(|v| v.held).unwrap().glide.value(),
            60.0
        );
        // Without portamento a new note jumps.
        s.set_param("portamento", 0.0);
        s.note_on(72, 1.0);
        render_dx(&mut s, 16);
        assert_eq!(
            s.voices.iter().find(|v| v.held).unwrap().glide.value(),
            72.0
        );
    }

    #[test]
    fn portamento_leaves_fixed_operators_alone() {
        let mut s = Dx::new(48_000.0);
        s.set_param("op1_mode", 1.0);
        s.set_param("op1_coarse", 2.0);
        s.set_param("portamento", 99.0);
        s.note_on(48, 1.0);
        render_dx(&mut s, 160);
        s.note_on(72, 1.0);
        let a = render_dx(&mut s, 4_800);
        // A fixed 100 Hz carrier: zero crossings stay at 2 per cycle whatever the glide.
        let crossings = a.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((9..=11).contains(&crossings), "{crossings}");
    }

    #[test]
    fn the_arpeggiator_plays_held_keys_one_at_a_time_and_stops_on_release() {
        let mut s = Dx::new(48_000.0);
        s.set_param("arp", 1.0);
        s.set_param("op1_r4", 99.0);
        s.set_tempo(120.0);
        for p in [60, 64, 67] {
            s.note_on(p, 1.0);
        }
        // 1/16 at 120 bpm = 6000 samples a step.
        let mut heard = Vec::new();
        for _ in 0..4 {
            // Gate 0.5: the step's note is held through its first half.
            let out = render_dx(&mut s, 2_400);
            assert!(out.iter().all(|x| x.is_finite() && x.abs() < 1.0));
            assert!(out.iter().any(|x| x.abs() > 0.001));
            let held: Vec<u8> = s
                .voices
                .iter()
                .filter(|v| v.held)
                .map(|v| v.pitch)
                .collect();
            assert!(held.len() <= 1, "{held:?}");
            heard.extend(held);
            render_dx(&mut s, 3_600);
        }
        assert_eq!(heard, [60, 64, 67, 60]);
        for p in [60, 64, 67] {
            s.note_off(p);
        }
        render_dx(&mut s, 24_000);
        let tail = render_dx(&mut s, 4_800);
        assert!(tail.iter().all(|x| x.abs() < 1e-3), "rings after release");
    }
}
