//! ARP Odyssey-style duophonic synth: VCO-1 follows the lowest held key and VCO-2 the highest
//! (a Mono mode puts both on the last key), VCO-2 hard-syncs to VCO-1, a ring modulator and
//! white/pink noise in the mixer, a sample & hold clocked by the LFO, a non-resonant high-pass
//! into a resonant low-pass with a choice of filter revision (Rev 1 4023 state-variable, Rev 2
//! 4035 and Rev 3 4075 four-pole), ADSR and AR envelopes, portamento and a little analog slop.

use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{
    Adsr, Drift, Glide, Ladder, Lfo, LfoShape, OnePole, OtaLowpass, PinkNoise, Svf, Vco, WhiteNoise,
};

const FM_SRC: &[&str] = &["LFO", "S/H", "ADSR"];
const PWM_SRC: &[&str] = &["LFO", "ADSR"];
const ENV_SRC: &[&str] = &["ADSR", "AR"];
const REVS: &[&str] = &["Rev 1 (4023)", "Rev 2 (4035)", "Rev 3 (4075)"];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.odyssey",
    name: "Odyssey",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "ARP Odyssey-style duophonic synth: VCO-1 takes the low key and VCO-2 the high \
                  one, hard sync, ring mod, noise, sample & hold, high-pass into a choice of \
                  Rev 1/2/3 low-pass, ADSR and AR. Sync leads, duo lines, bells, S/H bubbles.",
    params: &[
        ParamInfo::choice("key_mode", "Key Assign", &["Duo", "Mono"], 0).group("Keyboard"),
        ParamInfo::new("glide", "Portamento", 0.0, 3.0, 0.0, Unit::Seconds).group("Keyboard"),
        ParamInfo::new("legato", "Legato", 0.0, 1.0, 0.0, Unit::Toggle).group("Keyboard"),
        ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 0.0, Unit::Normal).group("Keyboard"),
        ParamInfo::new(
            "vel_filter",
            "Velocity > Filter",
            0.0,
            1.0,
            0.0,
            Unit::Normal,
        )
        .group("Keyboard"),
        ParamInfo::new("vco1_coarse", "Coarse", -24.0, 24.0, 0.0, Unit::Semitones).group("VCO 1"),
        ParamInfo::new("vco1_fine", "Fine", -50.0, 50.0, 0.0, Unit::Cents).group("VCO 1"),
        ParamInfo::choice("vco1_wave", "Wave", &["Saw", "Square"], 0).group("VCO 1"),
        ParamInfo::new("vco1_pw", "Pulse Width", 0.05, 0.95, 0.5, Unit::Normal).group("VCO 1"),
        ParamInfo::new("vco1_fm", "FM", 0.0, 1.0, 0.0, Unit::Normal).group("VCO 1"),
        ParamInfo::choice("vco1_fm_src", "FM Source", FM_SRC, 0).group("VCO 1"),
        ParamInfo::new("vco1_pwm", "PWM", 0.0, 1.0, 0.0, Unit::Normal).group("VCO 1"),
        ParamInfo::choice("vco1_pwm_src", "PWM Source", PWM_SRC, 0).group("VCO 1"),
        ParamInfo::new("vco2_coarse", "Interval", -24.0, 24.0, 0.0, Unit::Semitones).group("VCO 2"),
        ParamInfo::new("vco2_fine", "Detune", -50.0, 50.0, 0.0, Unit::Cents).group("VCO 2"),
        ParamInfo::choice("vco2_wave", "Wave", &["Saw", "Pulse"], 0).group("VCO 2"),
        ParamInfo::new("vco2_pw", "Pulse Width", 0.05, 0.95, 0.5, Unit::Normal).group("VCO 2"),
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO 2"),
        ParamInfo::new("vco2_fm", "FM", 0.0, 1.0, 0.0, Unit::Normal).group("VCO 2"),
        ParamInfo::choice("vco2_fm_src", "FM Source", FM_SRC, 0).group("VCO 2"),
        ParamInfo::new("vco2_pwm", "PWM", 0.0, 1.0, 0.0, Unit::Normal).group("VCO 2"),
        ParamInfo::choice("vco2_pwm_src", "PWM Source", PWM_SRC, 0).group("VCO 2"),
        ParamInfo::new("vco1_level", "VCO 1", 0.0, 1.0, 0.8, Unit::Normal).group("Mixer"),
        ParamInfo::new("vco2_level", "VCO 2", 0.0, 1.0, 0.8, Unit::Normal).group("Mixer"),
        ParamInfo::new("ring_level", "Ring Mod", 0.0, 1.0, 0.0, Unit::Normal).group("Mixer"),
        ParamInfo::new("noise_level", "Noise", 0.0, 1.0, 0.0, Unit::Normal).group("Mixer"),
        ParamInfo::choice("noise_type", "Noise Type", &["White", "Pink"], 0).group("Mixer"),
        ParamInfo::choice("lfo_wave", "Wave", &["Sine", "Square"], 0).group("LFO"),
        ParamInfo::new("lfo_rate", "Rate", 0.05, 30.0, 5.0, Unit::Hz).group("LFO"),
        ParamInfo::new("sh_mix", "VCO 1 / Noise", 0.0, 1.0, 1.0, Unit::Normal)
            .group("Sample & Hold"),
        ParamInfo::new("sh_lag", "Lag", 0.0, 1.0, 0.0, Unit::Seconds).group("Sample & Hold"),
        ParamInfo::new("hpf", "High-Pass", 10.0, 8_000.0, 10.0, Unit::Hz).group("Filter"),
        ParamInfo::choice("filter_rev", "Revision", REVS, 2).group("Filter"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 2_000.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.2, Unit::Normal).group("Filter"),
        ParamInfo::new("f_kbd", "Key Track", 0.0, 1.0, 0.5, Unit::Normal).group("Filter"),
        ParamInfo::new("f_env", "Env Amount", 0.0, 1.0, 0.4, Unit::Normal).group("Filter"),
        ParamInfo::choice("f_env_src", "Env Source", ENV_SRC, 0).group("Filter"),
        ParamInfo::new("f_mod", "S/H / LFO", 0.0, 1.0, 0.0, Unit::Normal).group("Filter"),
        ParamInfo::choice("f_mod_src", "Mod Source", &["S/H", "LFO Sine"], 0).group("Filter"),
        ParamInfo::new("adsr_attack", "Attack", 0.001, 10.0, 0.005, Unit::Seconds).group("ADSR"),
        ParamInfo::new("adsr_decay", "Decay", 0.004, 10.0, 0.4, Unit::Seconds).group("ADSR"),
        ParamInfo::new("adsr_sustain", "Sustain", 0.0, 1.0, 0.7, Unit::Normal).group("ADSR"),
        ParamInfo::new("adsr_release", "Release", 0.004, 4.0, 0.3, Unit::Seconds).group("ADSR"),
        ParamInfo::new("ar_attack", "Attack", 0.001, 10.0, 0.005, Unit::Seconds).group("AR"),
        ParamInfo::new("ar_release", "Release", 0.004, 4.0, 0.3, Unit::Seconds).group("AR"),
        ParamInfo::choice("vca_src", "VCA Env", ENV_SRC, 0).group("VCA"),
        ParamInfo::new("slop", "Slop", 0.0, 1.0, 0.2, Unit::Normal).group("VCA"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db).group("VCA"),
        wheels::BEND_RANGE,
        wheels::WHEEL_VIB,
    ],
};

/// Filter coefficients are updated every this many samples.
const CONTROL: usize = 4;
const STACK: usize = 16;
/// Scales the mixer so one VCO peaks around 0.3 at the output.
const MIX: f32 = 0.4;
const OUT: f32 = 0.85;
/// How far the filter closes for the softest note at full `vel_filter`.
const VEL_FILTER_OCT: f32 = 3.0;
/// FM at full slider, semitones.
const FM_SEMIS: f32 = 24.0;

/// One VCO's panel settings.
#[derive(Clone, Copy)]
struct VcoPanel {
    coarse: f32,
    fine: f32,
    saw: bool,
    pw: f32,
    fm: f32,
    fm_src: u8,
    pwm: f32,
    pwm_src: u8,
}

impl VcoPanel {
    const fn new() -> Self {
        Self {
            coarse: 0.0,
            fine: 0.0,
            saw: true,
            pw: 0.5,
            fm: 0.0,
            fm_src: 0,
            pwm: 0.0,
            pwm_src: 0,
        }
    }

    /// Pitch offset (semitones) and pulse width for this sample.
    #[inline]
    fn modulate(&self, lfo: f32, sh: f32, adsr: f32) -> (f32, f32) {
        let fm_src = match self.fm_src {
            0 => lfo,
            1 => sh,
            _ => adsr,
        };
        let pwm_src = if self.pwm_src == 0 { lfo } else { adsr };
        let semis = self.coarse + self.fine * 0.01 + self.fm * self.fm * FM_SEMIS * fm_src;
        let pw = (self.pw + self.pwm * 0.45 * pwm_src).clamp(0.05, 0.95);
        (semis, pw)
    }
}

pub struct Odyssey {
    sr: f32,
    mono: bool,
    legato: bool,
    glide_time: f32,
    panels: [VcoPanel; 2],
    sync: bool,
    /// VCO 1, VCO 2, ring, noise.
    levels: [f32; 4],
    pink: bool,
    lfo_square: bool,
    sh_mix: f32,
    sh_coeff: f32,
    rev: u8,
    cutoff: f32,
    resonance: f32,
    f_kbd: f32,
    f_env: f32,
    f_env_ar: bool,
    f_mod: f32,
    f_mod_lfo: bool,
    adsr: [f32; 4],
    ar: [f32; 2],
    vca_ar: bool,
    vel_sens: f32,
    vel_filter: f32,
    slop: f32,
    gain: f32,

    vcos: [Vco; 2],
    glides: [Glide; 2],
    white: WhiteNoise,
    pink_noise: PinkNoise,
    lfo: Lfo,
    sh_held: f32,
    sh_out: f32,
    last_vco1: f32,
    hpf: OnePole,
    svf: Svf,
    ota: OtaLowpass,
    ladder: Ladder,
    adsr_env: Adsr,
    ar_env: Adsr,
    stack: [u8; STACK],
    held: usize,
    velocity: f32,
    counter: usize,
    drifts: [Drift; 3],
    wheels: Wheels,
}

impl Odyssey {
    pub fn new(sample_rate: f32) -> Self {
        let mut drifts = [
            Drift::new(0x2F6E_1A37),
            Drift::new(0x51C3_9B05),
            Drift::new(0x7A1D),
        ];
        for (d, hz) in drifts.iter_mut().zip([0.21, 0.27, 0.16]) {
            d.set_rate(hz, sample_rate);
        }
        let mut s = Self {
            sr: sample_rate,
            mono: false,
            legato: false,
            glide_time: 0.0,
            panels: [VcoPanel::new(); 2],
            sync: false,
            levels: [0.8, 0.8, 0.0, 0.0],
            pink: false,
            lfo_square: false,
            sh_mix: 1.0,
            sh_coeff: 1.0,
            rev: 2,
            cutoff: 2_000.0,
            resonance: 0.2,
            f_kbd: 0.5,
            f_env: 0.4,
            f_env_ar: false,
            f_mod: 0.0,
            f_mod_lfo: false,
            adsr: [0.005, 0.4, 0.7, 0.3],
            ar: [0.005, 0.3],
            vca_ar: false,
            vel_sens: 0.0,
            vel_filter: 0.0,
            slop: 0.2,
            gain: 1.0,
            vcos: [Vco::default(), Vco::default()],
            glides: [Glide::new(60.0), Glide::new(60.0)],
            white: WhiteNoise::new(0x0DD5_E1A5),
            pink_noise: PinkNoise::new(0x0DD5_E1A5),
            lfo: Lfo::new(LfoShape::Sine),
            sh_held: 0.0,
            sh_out: 0.0,
            last_vco1: 0.0,
            hpf: OnePole::new(10.0, sample_rate),
            svf: Svf::default(),
            ota: OtaLowpass::default(),
            ladder: Ladder::new(sample_rate),
            adsr_env: Adsr::default(),
            ar_env: Adsr::default(),
            stack: [0; STACK],
            held: 0,
            velocity: 1.0,
            counter: 0,
            drifts,
            wheels: Wheels::new(sample_rate),
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn update_envs(&mut self) {
        let [a, d, s, r] = self.adsr;
        self.adsr_env.set(a, d, s, r, self.sr);
        let [a, r] = self.ar;
        self.ar_env.set(a, 0.01, 1.0, r, self.sr);
    }

    fn vca_active(&self) -> bool {
        if self.vca_ar {
            self.ar_env.is_active()
        } else {
            self.adsr_env.is_active()
        }
    }

    /// The keys VCO-1 and VCO-2 play now: lowest and highest held (Duo), or the last (Mono).
    fn assigned(&self) -> Option<(u8, u8)> {
        let held = &self.stack[..self.held];
        if self.mono {
            held.last().map(|&p| (p, p))
        } else {
            let lo = held.iter().copied().min()?;
            let hi = held.iter().copied().max()?;
            Some((lo, hi))
        }
    }

    fn assign(&mut self, first: bool) {
        let Some((lo, hi)) = self.assigned() else {
            return;
        };
        let jump = first || self.glide_time <= 0.0;
        for (g, p) in self.glides.iter_mut().zip([lo, hi]) {
            let p = p as f32;
            if jump {
                g.jump(p);
            } else if g.target() != p {
                g.set_target(p);
            }
        }
    }

    fn remove(&mut self, pitch: u8) {
        if let Some(i) = self.stack[..self.held].iter().position(|&p| p == pitch) {
            self.stack.copy_within(i + 1..self.held, i);
            self.held -= 1;
        }
    }

    fn key_on(&mut self, pitch: u8, velocity: f32) {
        let was_held = self.held > 0;
        self.remove(pitch);
        if self.held == STACK {
            self.stack.copy_within(1.., 0);
            self.held -= 1;
        }
        self.stack[self.held] = pitch;
        self.held += 1;
        self.assign(!was_held && !self.vca_active());
        if !was_held || !self.legato {
            self.velocity = if velocity.is_finite() {
                velocity.clamp(0.0, 1.0)
            } else {
                1.0
            };
            self.adsr_env.gate_on();
            self.ar_env.gate_on();
        }
    }

    fn key_off(&mut self, pitch: u8) {
        self.remove(pitch);
        if self.held > 0 {
            // Back to the keys still held, without retriggering the envelopes.
            self.assign(false);
        } else {
            self.adsr_env.gate_off();
            self.ar_env.gate_off();
        }
    }

    #[inline]
    fn noise(&mut self) -> f32 {
        if self.pink {
            self.pink_noise.next()
        } else {
            self.white.next()
        }
    }

    fn set_filter(&mut self, hz: f32) {
        match self.rev {
            0 => self.svf.set(hz, self.resonance * 0.97, self.sr),
            1 => self.ota.set(hz, self.resonance, self.sr),
            _ => self.ladder.set(hz, self.resonance),
        }
    }

    #[inline]
    fn filter(&mut self, x: f32) -> f32 {
        match self.rev {
            0 => soft_clip(self.svf.process(soft_clip(x)).low),
            1 => self.ota.process(x),
            _ => self.ladder.process(x),
        }
    }
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

impl Instrument for Odyssey {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        if !value.is_finite() {
            return;
        }
        let choice = |n: f32| value.round().clamp(0.0, n) as u8;
        let vco = if id.starts_with("vco2") { 1 } else { 0 };
        match id {
            "key_mode" => {
                self.mono = value >= 0.5;
                self.assign(false);
            }
            "glide" => {
                self.glide_time = value.max(0.0);
                for g in &mut self.glides {
                    g.set_time(value, self.sr);
                }
            }
            "legato" => self.legato = value >= 0.5,
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "vel_filter" => self.vel_filter = value.clamp(0.0, 1.0),
            "vco1_coarse" | "vco2_coarse" => self.panels[vco].coarse = value.clamp(-24.0, 24.0),
            "vco1_fine" | "vco2_fine" => self.panels[vco].fine = value.clamp(-50.0, 50.0),
            "vco1_wave" | "vco2_wave" => self.panels[vco].saw = value < 0.5,
            "vco1_pw" | "vco2_pw" => self.panels[vco].pw = value.clamp(0.05, 0.95),
            "vco1_fm" | "vco2_fm" => self.panels[vco].fm = value.clamp(0.0, 1.0),
            "vco1_fm_src" | "vco2_fm_src" => self.panels[vco].fm_src = choice(2.0),
            "vco1_pwm" | "vco2_pwm" => self.panels[vco].pwm = value.clamp(0.0, 1.0),
            "vco1_pwm_src" | "vco2_pwm_src" => self.panels[vco].pwm_src = choice(1.0),
            "sync" => self.sync = value >= 0.5,
            "vco1_level" => self.levels[0] = value.clamp(0.0, 1.0),
            "vco2_level" => self.levels[1] = value.clamp(0.0, 1.0),
            "ring_level" => self.levels[2] = value.clamp(0.0, 1.0),
            "noise_level" => self.levels[3] = value.clamp(0.0, 1.0),
            "noise_type" => self.pink = value >= 0.5,
            "lfo_wave" => self.lfo_square = value >= 0.5,
            "lfo_rate" => self.lfo.set_rate(value.clamp(0.05, 30.0), self.sr),
            "sh_mix" => self.sh_mix = value.clamp(0.0, 1.0),
            "sh_lag" => {
                let t = value.clamp(0.0, 1.0);
                self.sh_coeff = if t <= 0.0 {
                    1.0
                } else {
                    1.0 - (-1.0 / (t * 0.3 * self.sr)).exp()
                };
            }
            "hpf" => self.hpf.set(value.clamp(10.0, 8_000.0), self.sr),
            "filter_rev" => {
                self.rev = choice(2.0);
                self.svf.reset();
                self.ota.reset();
                self.ladder.reset();
            }
            "cutoff" => self.cutoff = value.clamp(20.0, 20_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "f_kbd" => self.f_kbd = value.clamp(0.0, 1.0),
            "f_env" => self.f_env = value.clamp(0.0, 1.0),
            "f_env_src" => self.f_env_ar = value >= 0.5,
            "f_mod" => self.f_mod = value.clamp(0.0, 1.0),
            "f_mod_src" => self.f_mod_lfo = value >= 0.5,
            "adsr_attack" => self.adsr[0] = value,
            "adsr_decay" => self.adsr[1] = value,
            "adsr_sustain" => self.adsr[2] = value.clamp(0.0, 1.0),
            "adsr_release" => self.adsr[3] = value,
            "ar_attack" => self.ar[0] = value,
            "ar_release" => self.ar[1] = value,
            "vca_src" => self.vca_ar = value >= 0.5,
            "slop" => self.slop = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value.clamp(-48.0, 12.0)),
            _ => {
                self.wheels.set_param(id, value);
                return;
            }
        }
        if id.starts_with("adsr_") || id.starts_with("ar_") {
            self.update_envs();
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.key_on(pitch, velocity);
    }

    fn note_off(&mut self, pitch: u8) {
        self.key_off(pitch);
    }

    fn all_notes_off(&mut self) {
        self.held = 0;
        self.adsr_env.gate_off();
        self.ar_env.gate_off();
    }

    fn pitch_bend(&mut self, bend: f32) {
        self.wheels.set_bend(bend);
    }

    fn mod_wheel(&mut self, amount: f32) {
        self.wheels.set_wheel(amount);
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.vca_active() {
            self.wheels.settle();
            return;
        }
        let sr = self.sr;
        let out_gain = OUT * self.gain * (1.0 - self.vel_sens * (1.0 - self.velocity));
        let vel_close = self.vel_filter * VEL_FILTER_OCT * (1.0 - self.velocity);
        let [l1, l2, lr, ln] = self.levels;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let wheel = self.wheels.tick();
            let before = self.lfo.phase();
            let sine = self.lfo.next();
            let clock = self.lfo.phase() < before;
            let lfo = if !self.lfo_square {
                sine
            } else if sine >= 0.0 {
                1.0
            } else {
                -1.0
            };
            let noise = self.noise();
            if clock {
                self.sh_held = (1.0 - self.sh_mix) * self.last_vco1 + self.sh_mix * noise;
            }
            self.sh_out += (self.sh_held - self.sh_out) * self.sh_coeff;
            let adsr = self.adsr_env.next();
            let ar = self.ar_env.next();

            let slop = self.slop;
            let d1 = self.drifts[0].next() * slop * 0.15;
            let d2 = self.drifts[1].next() * slop * 0.15;
            let n1 = self.glides[0].next() + wheel;
            let n2 = self.glides[1].next() + wheel;

            let (m1, pw1) = self.panels[0].modulate(lfo, self.sh_out, adsr);
            let (m2, pw2) = self.panels[1].modulate(lfo, self.sh_out, adsr);
            self.vcos[0].set_freq(midi_to_hz(n1 + m1 + d1), sr);
            self.vcos[0].pw = pw1;
            let o1 = self.vcos[0].next();
            let s1 = if self.panels[0].saw { o1.saw } else { o1.pulse };
            self.vcos[1].set_freq(midi_to_hz(n2 + m2 + d2), sr);
            self.vcos[1].pw = pw2;
            if self.sync {
                if let Some(frac) = o1.wrapped {
                    self.vcos[1].sync(frac);
                }
            }
            let o2 = self.vcos[1].next();
            let s2 = if self.panels[1].saw { o2.saw } else { o2.pulse };
            self.last_vco1 = s1;

            let mix = (s1 * l1 + s2 * l2 + s1 * s2 * lr + noise * ln) * MIX;
            let x = self.hpf.highpass(mix);

            let d3 = self.drifts[2].next();
            if self.counter == 0 {
                let env = if self.f_env_ar { ar } else { adsr };
                let modv = if self.f_mod_lfo { sine } else { self.sh_out };
                let octaves = self.f_env * env * 7.0
                    + self.f_kbd * (n2 - 60.0) / 12.0
                    + self.f_mod * modv * 3.0
                    - vel_close
                    + slop * 0.1 * d3;
                self.set_filter(self.cutoff * octaves.exp2());
            }
            self.counter = (self.counter + 1) % CONTROL;

            let vca = if self.vca_ar { ar } else { adsr };
            let y = self.filter(x) * vca * out_gain;
            *l += y;
            *r += y;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Sync Lead",
        tags: &["lead", "sync", "70s", "bright", "classic"],
        params: &[
            ("key_mode", 1.0),
            ("vco1_level", 0.0),
            ("vco2_level", 1.0),
            ("vco2_coarse", 7.0),
            ("sync", 1.0),
            ("vco2_fm", 0.55),
            ("vco2_fm_src", 2.0),
            ("adsr_decay", 0.9),
            ("adsr_sustain", 0.35),
            ("cutoff", 4_000.0),
            ("resonance", 0.15),
            ("f_env", 0.2),
            ("glide", 0.04),
            ("legato", 1.0),
            ("vca_src", 1.0),
            ("ar_release", 0.25),
        ],
    },
    Preset {
        name: "Duo Lead",
        tags: &["lead", "duophonic", "70s", "warm"],
        params: &[
            ("vco2_fine", 6.0),
            ("vco1_wave", 1.0),
            ("vco1_pw", 0.4),
            ("cutoff", 1_600.0),
            ("resonance", 0.25),
            ("f_env", 0.35),
            ("adsr_decay", 0.6),
            ("adsr_sustain", 0.5),
            ("glide", 0.08),
            ("vel_filter", 0.3),
        ],
    },
    Preset {
        name: "Ring Mod Bell",
        tags: &["bell", "ring-mod", "metallic", "fx"],
        params: &[
            ("vco1_level", 0.0),
            ("vco2_level", 0.0),
            ("ring_level", 1.0),
            ("vco1_wave", 1.0),
            ("vco2_coarse", 9.0),
            ("vco2_fine", 23.0),
            ("cutoff", 6_000.0),
            ("resonance", 0.0),
            ("f_env", 0.2),
            ("f_kbd", 0.8),
            ("adsr_attack", 0.002),
            ("adsr_decay", 1.6),
            ("adsr_sustain", 0.0),
            ("adsr_release", 1.4),
            ("hpf", 200.0),
        ],
    },
    Preset {
        name: "S/H Bubbles",
        tags: &["fx", "sample-hold", "bubbles", "random", "70s"],
        params: &[
            ("vco1_wave", 1.0),
            ("vco2_level", 0.0),
            ("lfo_rate", 8.0),
            ("sh_mix", 1.0),
            ("sh_lag", 0.05),
            ("vco1_fm", 0.3),
            ("vco1_fm_src", 1.0),
            ("cutoff", 900.0),
            ("resonance", 0.65),
            ("f_mod", 0.6),
            ("f_env", 0.1),
            ("adsr_sustain", 1.0),
            ("adsr_release", 0.8),
        ],
    },
    Preset {
        name: "Odyssey Bass",
        tags: &["bass", "punchy", "fat", "70s"],
        params: &[
            ("key_mode", 1.0),
            ("vco1_coarse", -12.0),
            ("vco2_coarse", -12.0),
            ("vco2_wave", 1.0),
            ("vco2_fine", 5.0),
            ("cutoff", 350.0),
            ("resonance", 0.3),
            ("f_env", 0.55),
            ("f_kbd", 0.3),
            ("adsr_decay", 0.3),
            ("adsr_sustain", 0.15),
            ("adsr_release", 0.08),
            ("vca_src", 1.0),
            ("ar_release", 0.08),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "Rev 1 Bass",
        tags: &["bass", "vintage", "12db", "round"],
        params: &[
            ("key_mode", 1.0),
            ("filter_rev", 0.0),
            ("vco1_coarse", -12.0),
            ("vco1_wave", 1.0),
            ("vco2_coarse", -24.0),
            ("vco2_level", 0.6),
            ("cutoff", 500.0),
            ("resonance", 0.4),
            ("f_env", 0.45),
            ("adsr_decay", 0.25),
            ("adsr_sustain", 0.2),
            ("adsr_release", 0.1),
            ("vca_src", 1.0),
            ("ar_release", 0.1),
        ],
    },
    Preset {
        name: "Duo Brass",
        tags: &["brass", "duophonic", "70s", "bright"],
        params: &[
            ("vco2_fine", 8.0),
            ("cutoff", 700.0),
            ("resonance", 0.1),
            ("f_env", 0.5),
            ("adsr_attack", 0.07),
            ("adsr_decay", 0.6),
            ("adsr_sustain", 0.55),
            ("adsr_release", 0.25),
            ("vca_src", 1.0),
            ("ar_attack", 0.03),
            ("ar_release", 0.25),
            ("vel_filter", 0.5),
        ],
    },
    Preset {
        name: "Noise Sweep",
        tags: &["fx", "noise", "wind", "sweep", "resonant"],
        params: &[
            ("vco1_level", 0.0),
            ("vco2_level", 0.0),
            ("noise_level", 1.0),
            ("noise_type", 1.0),
            ("lfo_rate", 0.3),
            ("f_mod", 0.7),
            ("f_mod_src", 1.0),
            ("cutoff", 1_200.0),
            ("resonance", 0.8),
            ("f_env", 0.0),
            ("f_kbd", 0.0),
            ("adsr_attack", 0.4),
            ("adsr_sustain", 1.0),
            ("adsr_release", 1.5),
        ],
    },
    Preset {
        name: "PWM Duo Strings",
        tags: &["pad", "pwm", "strings", "soft"],
        params: &[
            ("vco1_wave", 1.0),
            ("vco2_wave", 1.0),
            ("vco1_pwm", 0.6),
            ("vco2_pwm", 0.5),
            ("lfo_rate", 0.7),
            ("vco2_fine", 7.0),
            ("cutoff", 2_500.0),
            ("resonance", 0.0),
            ("f_env", 0.1),
            ("adsr_attack", 0.35),
            ("adsr_sustain", 0.9),
            ("adsr_release", 0.9),
            ("vel_sens", 0.4),
        ],
    },
    Preset {
        name: "Sync Sweep",
        tags: &["sync", "fx", "sweep", "lfo"],
        params: &[
            ("key_mode", 1.0),
            ("vco1_level", 0.3),
            ("vco2_level", 1.0),
            ("sync", 1.0),
            ("vco2_coarse", 5.0),
            ("vco2_fm", 0.45),
            ("vco2_fm_src", 0.0),
            ("lfo_rate", 0.6),
            ("cutoff", 3_000.0),
            ("resonance", 0.2),
            ("f_env", 0.15),
            ("adsr_sustain", 1.0),
        ],
    },
    Preset {
        name: "Squelch Duo",
        tags: &["acid", "resonant", "duophonic", "squelchy"],
        params: &[
            ("vco2_wave", 1.0),
            ("vco2_coarse", -12.0),
            ("cutoff", 300.0),
            ("resonance", 0.8),
            ("f_env", 0.7),
            ("adsr_decay", 0.2),
            ("adsr_sustain", 0.0),
            ("vca_src", 1.0),
            ("ar_release", 0.15),
            ("glide", 0.05),
            ("vel_filter", 0.5),
            ("gain", -3.0),
        ],
    },
    Preset {
        name: "Laser Zap",
        tags: &["fx", "zap", "laser", "percussive"],
        params: &[
            ("vco1_level", 0.7),
            ("vco2_level", 0.0),
            ("vco1_fm", 0.7),
            ("vco1_fm_src", 2.0),
            ("cutoff", 2_000.0),
            ("resonance", 0.7),
            ("f_env", 0.5),
            ("adsr_decay", 0.25),
            ("adsr_sustain", 0.0),
            ("adsr_release", 0.2),
            ("gain", 6.0),
        ],
    },
    Preset {
        name: "Duo Pluck",
        tags: &["pluck", "duophonic", "short", "percussive"],
        params: &[
            ("vco1_wave", 1.0),
            ("vco1_pw", 0.3),
            ("vco2_fine", -5.0),
            ("cutoff", 500.0),
            ("resonance", 0.35),
            ("f_env", 0.6),
            ("adsr_decay", 0.3),
            ("adsr_sustain", 0.0),
            ("adsr_release", 0.3),
            ("vel_sens", 0.5),
            ("vel_filter", 0.6),
        ],
    },
    Preset {
        name: "Vibrato Whistle",
        tags: &["lead", "whistle", "vibrato", "thin"],
        params: &[
            ("key_mode", 1.0),
            ("vco1_level", 0.0),
            ("vco2_level", 0.4),
            ("vco2_coarse", 12.0),
            ("vco2_wave", 1.0),
            ("vco2_fm", 0.08),
            ("lfo_rate", 5.5),
            ("hpf", 600.0),
            ("cutoff", 1_500.0),
            ("resonance", 0.5),
            ("f_kbd", 1.0),
            ("f_env", 0.1),
            ("adsr_attack", 0.06),
            ("adsr_sustain", 0.9),
            ("glide", 0.12),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wheels::test_util::{peak, pitch, render};

    const SR: f32 = 48_000.0;

    fn diff_rms(a: &[f32], b: &[f32]) -> f32 {
        let e: f32 = a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum();
        (e / a.len() as f32).sqrt()
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Odyssey::new(SR);
        s.note_on(48, 1.0);
        let out = render(&mut s, 9_600);
        assert!(out.iter().all(|x| x.is_finite()));
        let p = peak(&out);
        assert!(p > 0.1 && p < 0.9, "peak {p}");
        s.note_off(48);
        render(&mut s, 24_000);
        assert!(peak(&render(&mut s, 4_800)) < 1e-3);
        assert!(!s.vca_active());
    }

    #[test]
    fn renders_are_reproducible() {
        let run = || {
            let mut s = Odyssey::new(SR);
            for &(id, v) in PRESETS[3].params {
                s.set_param(id, v);
            }
            s.note_on(50, 0.9);
            s.note_on(62, 0.9);
            render(&mut s, 12_000)
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn duophony_puts_vco1_low_and_vco2_high_and_releasing_returns() {
        let mut s = Odyssey::new(SR);
        let notes = |s: &Odyssey| (s.glides[0].target(), s.glides[1].target());
        s.note_on(60, 1.0);
        assert_eq!(notes(&s), (60.0, 60.0), "one key: both play it");
        s.note_on(48, 1.0);
        assert_eq!(notes(&s), (48.0, 60.0));
        s.note_on(67, 1.0);
        assert_eq!(notes(&s), (48.0, 67.0));
        render(&mut s, 480);
        s.note_off(67);
        assert_eq!(notes(&s), (48.0, 60.0));
        s.note_off(48);
        assert_eq!(notes(&s), (60.0, 60.0));
        assert!(s.vca_active());
        assert!(peak(&render(&mut s, 960)) > 0.05);
        // Mono: both follow the last key.
        s.set_param("key_mode", 1.0);
        s.note_on(55, 1.0);
        assert_eq!(notes(&s), (55.0, 55.0));
        s.note_off(55);
        assert_eq!(notes(&s), (60.0, 60.0));
    }

    #[test]
    fn sync_locks_vco2_to_vco1_and_ring_mod_changes_the_sound() {
        let tone = |sync: bool, ring: bool| {
            let mut s = Odyssey::new(SR);
            s.set_param("slop", 0.0);
            s.set_param("cutoff", 20_000.0);
            s.set_param("f_env", 0.0);
            s.set_param("resonance", 0.0);
            s.set_param("vco2_coarse", 7.0);
            s.set_param("sync", if sync { 1.0 } else { 0.0 });
            s.set_param("vco1_level", 0.0);
            s.set_param("vco2_level", if ring { 0.0 } else { 1.0 });
            s.set_param("ring_level", if ring { 1.0 } else { 0.0 });
            s.note_on(45, 1.0);
            render(&mut s, 2_400);
            render(&mut s, 9_600)
        };
        let free = tone(false, false);
        let synced = tone(true, false);
        let f_free = pitch(&free, SR);
        let f_sync = pitch(&synced, SR);
        assert!((f_free / 164.8 - 1.0).abs() < 0.03, "free {f_free}");
        assert!((f_sync / 110.0 - 1.0).abs() < 0.03, "synced {f_sync}");
        assert!(diff_rms(&free, &synced) > 0.02);

        let ring = tone(false, true);
        assert!(peak(&ring) > 0.05, "ring mod sounds");
        assert!(diff_rms(&ring, &free) > 0.02);
    }

    #[test]
    fn sample_and_hold_steps_with_the_lfo() {
        let mut s = Odyssey::new(SR);
        s.set_param("lfo_rate", 10.0);
        s.set_param("sh_lag", 0.0);
        s.set_param("sh_mix", 1.0);
        s.note_on(60, 1.0);
        let mut values = Vec::new();
        for _ in 0..500 {
            render(&mut s, 48);
            values.push(s.sh_out);
        }
        let changes = values.windows(2).filter(|w| w[0] != w[1]).count();
        assert!((4..=6).contains(&changes), "{changes} steps in 0.5 s");
        assert!(values.iter().all(|v| v.abs() <= 1.0));
        // With lag the steps glide instead.
        s.set_param("sh_lag", 0.5);
        let mut glided = 0;
        for _ in 0..500 {
            let before = s.sh_out;
            render(&mut s, 48);
            glided += (s.sh_out != before) as usize;
        }
        assert!(glided > 100, "lagged S/H moves continuously: {glided}");
    }

    #[test]
    fn full_resonance_stays_finite_on_every_revision() {
        for rev in 0..3 {
            let mut s = Odyssey::new(SR);
            s.set_param("filter_rev", rev as f32);
            s.set_param("resonance", 1.0);
            s.set_param("f_env", 1.0);
            s.set_param("cutoff", 200.0);
            s.set_param("noise_level", 1.0);
            s.note_on(36, 1.0);
            s.note_on(84, 1.0);
            let out = render(&mut s, 48_000);
            assert!(out.iter().all(|x| x.is_finite()), "rev {rev}");
            let p = peak(&out);
            assert!(p > 0.01 && p < 3.0, "rev {rev}: peak {p}");
        }
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = Odyssey::new(SR);
        s.set_param("slop", 0.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.9);
    }

    #[test]
    fn presets_are_valid_tagged_and_stay_in_range() {
        assert!((12..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}: no tags", preset.name);
            let mut s = Odyssey::new(SR);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            s.note_on(45, 1.0);
            s.note_on(57, 1.0);
            let out = render(&mut s, 12_000);
            let p = peak(&out);
            assert!(out.iter().all(|x| x.is_finite()), "{}", preset.name);
            assert!(p > 0.01 && p < 1.0, "{}: peak {p}", preset.name);
        }
    }
}
