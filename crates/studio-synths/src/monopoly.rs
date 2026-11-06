//! Korg Mono/Poly-style synth: four VCOs (triangle / saw / pulse / PWM, 16' to 2', level, and
//! detune on VCO 2-4), each with its own 24 dB resonant filter and filter / amp envelopes, and
//! three key-assign modes: Mono (all four VCOs stacked on the last key), Poly (each VCO is a
//! voice, up to four notes) and Unison/Share (the VCOs divided among the held keys). The
//! Effects section syncs VCO 2-4 to VCO 1 and / or lets VCO 1 cross-modulate their frequency,
//! with an effects envelope amount that sweeps the slaves' pitch. MG (LFO) to pitch, filter
//! and pulse width, portamento, the shared arpeggiator, velocity, slop and the wheels.

use crate::arp::{self, Arp};
use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, DcBlocker, Glide, OtaLowpass, Vco};

const WAVES: &[&str] = &["Triangle", "Saw", "Pulse", "PWM"];
const FEET: &[&str] = &["16'", "8'", "4'", "2'"];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.monopoly",
    name: "MonoPoly",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "Mono/Poly-style four-VCO synth: Mono (four VCOs stacked), Poly (each VCO a \
                  voice), Unison/Share; Sync and X-Mod effects with an envelope sweep, 24 dB \
                  filter. Fat leads, sync sweeps, x-mod bells, four-voice pads, arps.",
    params: &[
        ParamInfo::choice("v1_wave", "Wave", WAVES, 1).group("VCO 1"),
        ParamInfo::choice("v1_oct", "Octave", FEET, 1).group("VCO 1"),
        ParamInfo::new("v1_level", "Level", 0.0, 1.0, 1.0, Unit::Normal).group("VCO 1"),
        ParamInfo::choice("v2_wave", "Wave", WAVES, 1).group("VCO 2"),
        ParamInfo::choice("v2_oct", "Octave", FEET, 1).group("VCO 2"),
        ParamInfo::new("v2_level", "Level", 0.0, 1.0, 1.0, Unit::Normal).group("VCO 2"),
        ParamInfo::new("v2_detune", "Detune", -50.0, 50.0, 5.0, Unit::Cents).group("VCO 2"),
        ParamInfo::choice("v3_wave", "Wave", WAVES, 1).group("VCO 3"),
        ParamInfo::choice("v3_oct", "Octave", FEET, 1).group("VCO 3"),
        ParamInfo::new("v3_level", "Level", 0.0, 1.0, 1.0, Unit::Normal).group("VCO 3"),
        ParamInfo::new("v3_detune", "Detune", -50.0, 50.0, -5.0, Unit::Cents).group("VCO 3"),
        ParamInfo::choice("v4_wave", "Wave", WAVES, 1).group("VCO 4"),
        ParamInfo::choice("v4_oct", "Octave", FEET, 1).group("VCO 4"),
        ParamInfo::new("v4_level", "Level", 0.0, 1.0, 1.0, Unit::Normal).group("VCO 4"),
        ParamInfo::new("v4_detune", "Detune", -50.0, 50.0, 9.0, Unit::Cents).group("VCO 4"),
        ParamInfo::new("pw", "Pulse Width", 0.0, 1.0, 0.5, Unit::Normal).group("VCO"),
        ParamInfo::choice("assign", "Key Assign", &["Mono", "Poly", "Unison/Share"], 0)
            .group("Key Assign"),
        ParamInfo::choice(
            "fx",
            "Effects",
            &["Off", "Sync", "X-Mod", "Sync + X-Mod"],
            0,
        )
        .group("Effects"),
        ParamInfo::new("xmod", "X-Mod", 0.0, 1.0, 0.4, Unit::Normal).group("Effects"),
        ParamInfo::new("fx_env", "Effects Env", 0.0, 1.0, 0.0, Unit::Normal).group("Effects"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 2_000.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.15, Unit::Normal).group("Filter"),
        ParamInfo::new("env_amt", "EG Intensity", 0.0, 1.0, 0.4, Unit::Normal).group("Filter"),
        ParamInfo::new("kbd_track", "Key Track", 0.0, 1.0, 0.5, Unit::Normal).group("Filter"),
        ParamInfo::new("f_attack", "Attack", 0.001, 10.0, 0.005, Unit::Seconds).group("Filter Env"),
        ParamInfo::new("f_decay", "Decay", 0.005, 10.0, 0.5, Unit::Seconds).group("Filter Env"),
        ParamInfo::new("f_sustain", "Sustain", 0.0, 1.0, 0.4, Unit::Normal).group("Filter Env"),
        ParamInfo::new("f_release", "Release", 0.005, 10.0, 0.3, Unit::Seconds).group("Filter Env"),
        ParamInfo::new("amp_attack", "Attack", 0.001, 10.0, 0.003, Unit::Seconds).group("Amp Env"),
        ParamInfo::new("amp_decay", "Decay", 0.005, 10.0, 0.5, Unit::Seconds).group("Amp Env"),
        ParamInfo::new("amp_sustain", "Sustain", 0.0, 1.0, 0.9, Unit::Normal).group("Amp Env"),
        ParamInfo::new("amp_release", "Release", 0.005, 10.0, 0.25, Unit::Seconds).group("Amp Env"),
        ParamInfo::new("mg_rate", "Rate", 0.05, 30.0, 5.0, Unit::Hz).group("MG"),
        ParamInfo::new("mg_pitch", "Pitch", 0.0, 1.0, 0.0, Unit::Normal).group("MG"),
        ParamInfo::new("mg_filter", "Filter", 0.0, 1.0, 0.0, Unit::Normal).group("MG"),
        ParamInfo::new("mg_pw", "PWM Depth", 0.0, 1.0, 0.5, Unit::Normal).group("MG"),
        ParamInfo::new("glide", "Portamento", 0.0, 2.0, 0.0, Unit::Seconds).group("Performance"),
        ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 0.0, Unit::Normal).group("Performance"),
        ParamInfo::new(
            "vel_filter",
            "Velocity > Filter",
            0.0,
            1.0,
            0.0,
            Unit::Normal,
        )
        .group("Performance"),
        ParamInfo::new("slop", "Slop", 0.0, 1.0, 0.3, Unit::Normal).group("Performance"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
        wheels::BEND_RANGE,
        wheels::WHEEL_VIB,
        arp::MODE,
        arp::RANGE,
        arp::RATE,
        arp::GATE,
        arp::HOLD,
    ],
};

/// Four VCOs, and in Poly mode four voices.
const LANES: usize = 4;
/// Samples between control-rate updates (pitch, filter cutoff).
const CONTROL: usize = 4;
/// The arpeggiator steps once per sub-block of at most this many samples.
const ARP_BLOCK: usize = 16;
const STACK: usize = 16;
/// One VCO's share of the mix.
const LANE_MIX: f32 = 0.3;
const OUT: f32 = 0.55;
/// How far the filter closes for the softest note at full `vel_filter`.
const VEL_FILTER_OCT: f32 = 3.0;
/// Semitones the slaves rise at full effects envelope.
const FX_ENV_SEMIS: f32 = 36.0;
/// Octaves of frequency swing at full X-Mod.
const XMOD_OCT: f32 = 3.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Assign {
    Mono,
    Poly,
    Share,
}

/// One VCO and the filter, envelopes and pitch it plays through.
struct Lane {
    pitch: u8,
    velocity: f32,
    age: u64,
    held: bool,
    glide: Glide,
    vco: Vco,
    /// VCO 1's twin at this lane's pitch: the sync and X-Mod master for VCO 2-4.
    master: Vco,
    filter: OtaLowpass,
    fenv: Adsr,
    aenv: Adsr,
    /// Slop: fixed offsets per note, in semitones and filter octaves.
    drift: f32,
    cut_drift: f32,
    hz: f32,
    fenv_value: f32,
}

pub struct MonoPoly {
    sr: f32,
    lanes: [Lane; LANES],
    clock: u64,
    rng: u32,
    counter: usize,
    waves: [u8; LANES],
    /// Octave offsets in semitones.
    octs: [f32; LANES],
    levels: [f32; LANES],
    /// Cents; VCO 1 has none.
    detune: [f32; LANES],
    pw: f32,
    assign: Assign,
    sync: bool,
    xmod_on: bool,
    xmod: f32,
    fx_env: f32,
    cutoff: f32,
    resonance: f32,
    env_amt: f32,
    kbd_track: f32,
    f_adsr: [f32; 4],
    a_adsr: [f32; 4],
    mg_inc: f32,
    mg_phase: f32,
    mg_pitch: f32,
    mg_filter: f32,
    mg_pw: f32,
    glide_time: f32,
    vel_sens: f32,
    vel_filter: f32,
    slop: f32,
    gain: f32,
    wheels: Wheels,
    /// Keys held (Mono and Share modes), oldest first, with their velocities.
    stack: [(u8, f32); STACK],
    held: usize,
    arp: Arp,
    /// The output coupling: pulse waves off 50% duty carry an offset.
    dc: DcBlocker,
}

impl MonoPoly {
    pub fn new(sample_rate: f32) -> Self {
        let lane = || Lane {
            pitch: 60,
            velocity: 0.0,
            age: 0,
            held: false,
            glide: Glide::new(60.0),
            vco: Vco::default(),
            master: Vco::default(),
            filter: OtaLowpass::default(),
            fenv: Adsr::default(),
            aenv: Adsr::default(),
            drift: 0.0,
            cut_drift: 0.0,
            hz: 0.0,
            fenv_value: 0.0,
        };
        let mut s = Self {
            sr: sample_rate,
            dc: DcBlocker::new(5.0, sample_rate),
            lanes: [lane(), lane(), lane(), lane()],
            clock: 0,
            rng: 0x4D0E_9017,
            counter: 0,
            waves: [1; LANES],
            octs: [0.0; LANES],
            levels: [1.0; LANES],
            detune: [0.0; LANES],
            pw: 0.5,
            assign: Assign::Mono,
            sync: false,
            xmod_on: false,
            xmod: 0.4,
            fx_env: 0.0,
            cutoff: 2_000.0,
            resonance: 0.15,
            env_amt: 0.4,
            kbd_track: 0.5,
            f_adsr: [0.005, 0.5, 0.4, 0.3],
            a_adsr: [0.003, 0.5, 0.9, 0.25],
            mg_inc: 0.0,
            mg_phase: 0.0,
            mg_pitch: 0.0,
            mg_filter: 0.0,
            mg_pw: 0.5,
            glide_time: 0.0,
            vel_sens: 0.0,
            vel_filter: 0.0,
            slop: 0.3,
            gain: 1.0,
            wheels: Wheels::new(sample_rate / CONTROL as f32),
            stack: [(0, 0.0); STACK],
            held: 0,
            arp: Arp::new(),
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn update_envs(&mut self) {
        let [a, d, s, r] = self.f_adsr;
        let [aa, ad, as_, ar] = self.a_adsr;
        for l in &mut self.lanes {
            l.fenv.set(a, d, s, r, self.sr);
            l.aenv.set(aa, ad, as_, ar, self.sr);
        }
    }

    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }

    fn start_lane(&mut self, i: usize, pitch: u8, velocity: f32, retrigger: bool) {
        let drift = self.rand() * self.slop * 0.12;
        let cut_drift = self.rand() * self.slop * 0.15;
        let (pa, pm) = (self.rand(), self.rand());
        let glide = self.glide_time;
        let l = &mut self.lanes[i];
        let first = !l.aenv.is_active();
        l.pitch = pitch;
        l.velocity = velocity.clamp(0.0, 1.0);
        l.held = true;
        l.drift = drift;
        l.cut_drift = cut_drift;
        if first {
            // Free-running oscillators: a silent lane restarts at a random phase.
            l.vco.set_phase(pa);
            l.master.set_phase(pm);
        }
        if first || glide <= 0.0 {
            l.glide.jump(pitch as f32);
        } else {
            l.glide.set_target(pitch as f32);
        }
        if retrigger || first {
            l.fenv.gate_on();
            l.aenv.gate_on();
        }
    }

    fn remove(&mut self, pitch: u8) {
        if let Some(i) = self.stack[..self.held].iter().position(|k| k.0 == pitch) {
            self.stack.copy_within(i + 1..self.held, i);
            self.held -= 1;
        }
    }

    /// Mono and Share: points the lanes at the held keys (the newest four), retriggering the
    /// lanes whose key changed, or every lane when `retrigger_all`.
    fn assign_stack(&mut self, retrigger_all: bool) {
        if self.held == 0 {
            self.release_lanes();
            return;
        }
        let n = if self.assign == Assign::Mono {
            1
        } else {
            self.held.min(LANES)
        };
        let first = self.held - n;
        for i in 0..LANES {
            let (pitch, vel) = self.stack[first + i % n];
            let changed = self.lanes[i].pitch != pitch || !self.lanes[i].held;
            let share = self.assign == Assign::Share;
            self.start_lane(i, pitch, vel, retrigger_all || (share && changed));
        }
    }

    fn voice_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        if self.assign == Assign::Poly {
            let i = self
                .lanes
                .iter()
                .position(|l| l.pitch == pitch && l.aenv.is_active())
                .or_else(|| self.lanes.iter().position(|l| !l.aenv.is_active()))
                .unwrap_or_else(|| (0..LANES).min_by_key(|&i| self.lanes[i].age).unwrap_or(0));
            self.lanes[i].age = self.clock;
            self.start_lane(i, pitch, velocity, true);
            return;
        }
        self.remove(pitch);
        if self.held == STACK {
            self.stack.copy_within(1.., 0);
            self.held -= 1;
        }
        self.stack[self.held] = (pitch, velocity);
        self.held += 1;
        let all = self.assign == Assign::Mono;
        self.assign_stack(all);
    }

    fn voice_off(&mut self, pitch: u8) {
        if self.assign == Assign::Poly {
            for l in self.lanes.iter_mut().filter(|l| l.pitch == pitch && l.held) {
                l.held = false;
                l.fenv.gate_off();
                l.aenv.gate_off();
            }
            return;
        }
        let before = self.held;
        self.remove(pitch);
        if self.held != before {
            self.assign_stack(false);
        }
    }

    fn release_lanes(&mut self) {
        self.held = 0;
        for l in &mut self.lanes {
            l.held = false;
            l.fenv.gate_off();
            l.aenv.gate_off();
        }
    }
}

impl Instrument for MonoPoly {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let pick = |n: usize| value.round().clamp(0.0, (n - 1) as f32) as usize;
        let b = id.as_bytes();
        if b.len() > 3 && b[0] == b'v' && (b'1'..=b'4').contains(&b[1]) && b[2] == b'_' {
            let i = (b[1] - b'1') as usize;
            match &id[3..] {
                "wave" => self.waves[i] = pick(WAVES.len()) as u8,
                "oct" => self.octs[i] = (pick(FEET.len()) as f32 - 1.0) * 12.0,
                "level" => self.levels[i] = value.clamp(0.0, 1.0),
                "detune" if i > 0 => self.detune[i] = value.clamp(-50.0, 50.0),
                _ => {}
            }
            return;
        }
        match id {
            "pw" => self.pw = value.clamp(0.0, 1.0),
            "assign" => {
                self.assign = match pick(3) {
                    0 => Assign::Mono,
                    1 => Assign::Poly,
                    _ => Assign::Share,
                };
                self.release_lanes();
            }
            "fx" => {
                let m = pick(4);
                self.sync = m & 1 == 1;
                self.xmod_on = m & 2 == 2;
            }
            "xmod" => self.xmod = value.clamp(0.0, 1.0),
            "fx_env" => self.fx_env = value.clamp(0.0, 1.0),
            "cutoff" => self.cutoff = value.clamp(20.0, 20_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "env_amt" => self.env_amt = value.clamp(0.0, 1.0),
            "kbd_track" => self.kbd_track = value.clamp(0.0, 1.0),
            "f_attack" => self.f_adsr[0] = value,
            "f_decay" => self.f_adsr[1] = value,
            "f_sustain" => self.f_adsr[2] = value,
            "f_release" => self.f_adsr[3] = value,
            "amp_attack" => self.a_adsr[0] = value,
            "amp_decay" => self.a_adsr[1] = value,
            "amp_sustain" => self.a_adsr[2] = value,
            "amp_release" => self.a_adsr[3] = value,
            "mg_rate" => self.mg_inc = value.clamp(0.05, 30.0) * CONTROL as f32 / self.sr,
            "mg_pitch" => self.mg_pitch = value.clamp(0.0, 1.0),
            "mg_filter" => self.mg_filter = value.clamp(0.0, 1.0),
            "mg_pw" => self.mg_pw = value.clamp(0.0, 1.0),
            "glide" => {
                self.glide_time = value.max(0.0);
                for l in &mut self.lanes {
                    l.glide.set_time(value, self.sr / CONTROL as f32);
                }
            }
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "vel_filter" => self.vel_filter = value.clamp(0.0, 1.0),
            "slop" => self.slop = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
            _ => {
                if self.wheels.set_param(id, value) {
                    return;
                }
                let was = self.arp.enabled();
                if self.arp.set_param(id, value) && !was && self.arp.enabled() {
                    // Notes played straight on the lanes give way to the arpeggio.
                    self.release_lanes();
                }
                return;
            }
        }
        if id.starts_with("f_") || id.starts_with("amp_") {
            self.update_envs();
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.arp.key_on(pitch, velocity);
        if !self.arp.enabled() {
            self.voice_on(pitch, velocity);
        }
    }

    fn note_off(&mut self, pitch: u8) {
        self.arp.key_off(pitch);
        if !self.arp.enabled() {
            self.voice_off(pitch);
        }
    }

    fn all_notes_off(&mut self) {
        self.arp.clear();
        self.release_lanes();
    }

    fn pitch_bend(&mut self, bend: f32) {
        self.wheels.set_bend(bend);
    }

    fn mod_wheel(&mut self, amount: f32) {
        self.wheels.set_wheel(amount);
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.arp.set_tempo(bpm);
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let mut start = 0;
        while start < n {
            let len = (n - start).min(ARP_BLOCK);
            let step = self.arp.step(len, self.sr);
            if let Some(pitch) = step.off {
                self.voice_off(pitch);
            }
            if let Some((pitch, velocity)) = step.on {
                self.voice_on(pitch, velocity);
            }
            let end = start + len;
            self.render_block(&mut left[start..end], &mut right[start..end]);
            start = end;
        }
    }
}

impl MonoPoly {
    /// Control-rate update: pitches, pulse widths and cutoffs of every sounding lane.
    fn control(&mut self) {
        let sr = self.sr;
        let bend = self.wheels.tick();
        self.mg_phase += self.mg_inc;
        if self.mg_phase >= 1.0 {
            self.mg_phase -= 1.0;
        }
        let mg = 1.0 - 4.0 * (self.mg_phase - 0.5).abs();
        let fx = self.sync || self.xmod_on;
        for (i, l) in self.lanes.iter_mut().enumerate() {
            if !l.aenv.is_active() {
                continue;
            }
            let base = l.glide.next() + l.drift + bend + mg * self.mg_pitch * 2.0;
            let fenv = l.fenv_value;
            let mut semis = base + self.octs[i] + self.detune[i] * 0.01;
            if fx && i > 0 {
                semis += self.fx_env * fenv * FX_ENV_SEMIS;
            }
            l.hz = midi_to_hz(semis);
            l.vco.set_freq(l.hz, sr);
            l.master.set_freq(midi_to_hz(base + self.octs[0]), sr);
            let pw = 0.05 + 0.9 * self.pw;
            l.vco.pw = if self.waves[i] == 3 {
                (pw + mg * self.mg_pw * 0.4).clamp(0.05, 0.95)
            } else {
                pw
            };
            let oct = self.env_amt * fenv * 7.0
                + self.kbd_track * (l.pitch as f32 - 60.0) / 12.0
                + l.cut_drift
                + mg * self.mg_filter * 3.0
                - self.vel_filter * VEL_FILTER_OCT * (1.0 - l.velocity);
            l.filter.set(self.cutoff * oct.exp2(), self.resonance, sr);
        }
    }

    fn render_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.lanes.iter().all(|l| !l.aenv.is_active()) {
            self.wheels.settle();
            return;
        }
        let sr = self.sr;
        let out = OUT * self.gain;
        let xmod = if self.xmod_on { self.xmod } else { 0.0 };
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.counter == 0 {
                self.control();
            }
            self.counter = (self.counter + 1) % CONTROL;
            let mut sum = 0.0;
            for (i, lane) in self.lanes.iter_mut().enumerate() {
                if !lane.aenv.is_active() {
                    continue;
                }
                if i > 0 && (self.sync || xmod > 0.0) {
                    let m = lane.master.next();
                    if xmod > 0.0 {
                        lane.vco
                            .set_freq(lane.hz * (xmod * XMOD_OCT * m.tri).exp2(), sr);
                    }
                    if self.sync {
                        if let Some(f) = m.wrapped {
                            lane.vco.sync(f);
                        }
                    }
                }
                let o = lane.vco.next();
                let wave = match self.waves[i] {
                    0 => o.tri,
                    1 => o.saw,
                    _ => o.pulse,
                };
                lane.fenv_value = lane.fenv.next();
                let vel = 1.0 - self.vel_sens * (1.0 - lane.velocity);
                let x = wave * self.levels[i] * LANE_MIX;
                sum += lane.filter.process(x) * lane.aenv.next() * vel;
            }
            let y = self.dc.process(sum * out);
            *l += y;
            *r += y;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Fat Mono Lead",
        tags: &["lead", "mono", "fat", "classic", "80s"],
        params: &[
            ("v2_detune", 7.0),
            ("v3_oct", 0.0),
            ("v3_detune", -6.0),
            ("v4_wave", 2.0),
            ("v4_detune", 12.0),
            ("cutoff", 1_400.0),
            ("resonance", 0.25),
            ("env_amt", 0.45),
            ("f_decay", 0.6),
            ("f_sustain", 0.45),
            ("glide", 0.08),
            ("vel_sens", 0.3),
        ],
    },
    Preset {
        name: "Sync Sweep",
        tags: &["lead", "sync", "aggressive", "bright", "mono"],
        params: &[
            ("fx", 1.0),
            ("fx_env", 0.6),
            ("v1_level", 0.4),
            ("v2_detune", 0.0),
            ("v3_oct", 2.0),
            ("v3_detune", 0.0),
            ("v4_level", 0.0),
            ("cutoff", 3_500.0),
            ("resonance", 0.2),
            ("env_amt", 0.2),
            ("f_decay", 1.2),
            ("f_sustain", 0.15),
            ("glide", 0.05),
            ("vel_sens", 0.3),
        ],
    },
    Preset {
        name: "X-Mod Bell",
        tags: &["bell", "metallic", "x-mod", "fm"],
        params: &[
            ("fx", 2.0),
            ("xmod", 0.55),
            ("v1_wave", 0.0),
            ("v2_wave", 0.0),
            ("v2_oct", 2.0),
            ("v2_detune", 0.0),
            ("v3_wave", 0.0),
            ("v3_oct", 3.0),
            ("v3_detune", 3.0),
            ("v4_level", 0.0),
            ("cutoff", 6_000.0),
            ("env_amt", 0.1),
            ("amp_decay", 2.0),
            ("amp_sustain", 0.0),
            ("amp_release", 1.2),
            ("vel_sens", 0.4),
        ],
    },
    Preset {
        name: "Sync Clang",
        tags: &["sync", "x-mod", "metallic", "aggressive"],
        params: &[
            ("fx", 3.0),
            ("xmod", 0.3),
            ("fx_env", 0.4),
            ("v1_level", 0.3),
            ("v2_wave", 2.0),
            ("v2_oct", 2.0),
            ("v3_level", 0.0),
            ("v4_level", 0.0),
            ("cutoff", 4_000.0),
            ("resonance", 0.3),
            ("env_amt", 0.25),
            ("f_decay", 0.4),
            ("f_sustain", 0.1),
            ("amp_decay", 0.8),
            ("amp_sustain", 0.5),
        ],
    },
    Preset {
        name: "Poly Pad",
        tags: &["pad", "poly", "warm", "lush", "soft"],
        params: &[
            ("assign", 1.0),
            ("v1_wave", 3.0),
            ("v2_wave", 3.0),
            ("v3_wave", 3.0),
            ("v4_wave", 3.0),
            ("mg_rate", 0.8),
            ("mg_pw", 0.6),
            ("cutoff", 1_600.0),
            ("env_amt", 0.2),
            ("f_attack", 1.0),
            ("f_sustain", 0.7),
            ("amp_attack", 0.7),
            ("amp_release", 1.5),
            ("slop", 0.5),
            ("vel_sens", 0.2),
        ],
    },
    Preset {
        name: "Poly Brass",
        tags: &["brass", "poly", "80s", "bright"],
        params: &[
            ("assign", 1.0),
            ("cutoff", 600.0),
            ("resonance", 0.1),
            ("env_amt", 0.6),
            ("f_attack", 0.1),
            ("f_decay", 0.8),
            ("f_sustain", 0.5),
            ("amp_attack", 0.04),
            ("amp_sustain", 1.0),
            ("amp_release", 0.3),
            ("vel_sens", 0.3),
            ("vel_filter", 0.5),
        ],
    },
    Preset {
        name: "PWM Strings",
        tags: &["strings", "poly", "pwm", "soft", "lush"],
        params: &[
            ("assign", 1.0),
            ("v1_wave", 3.0),
            ("v2_wave", 3.0),
            ("v3_wave", 3.0),
            ("v4_wave", 3.0),
            ("pw", 0.4),
            ("mg_rate", 4.5),
            ("mg_pw", 0.8),
            ("cutoff", 2_800.0),
            ("env_amt", 0.1),
            ("amp_attack", 0.35),
            ("amp_release", 1.0),
        ],
    },
    Preset {
        name: "Square Keys",
        tags: &["keys", "poly", "pluck", "bright"],
        params: &[
            ("assign", 1.0),
            ("v1_wave", 2.0),
            ("v2_wave", 2.0),
            ("v3_wave", 2.0),
            ("v4_wave", 2.0),
            ("pw", 0.3),
            ("cutoff", 900.0),
            ("env_amt", 0.5),
            ("f_decay", 0.35),
            ("f_sustain", 0.1),
            ("amp_decay", 0.9),
            ("amp_sustain", 0.3),
            ("amp_release", 0.3),
            ("vel_sens", 0.4),
        ],
    },
    Preset {
        name: "Mono Bass",
        tags: &["bass", "mono", "fat", "punchy"],
        params: &[
            ("v1_oct", 0.0),
            ("v2_oct", 0.0),
            ("v2_wave", 2.0),
            ("v3_oct", 0.0),
            ("v3_detune", -8.0),
            ("v4_level", 0.6),
            ("cutoff", 300.0),
            ("resonance", 0.25),
            ("env_amt", 0.55),
            ("f_decay", 0.3),
            ("f_sustain", 0.1),
            ("amp_sustain", 0.8),
            ("amp_release", 0.1),
            ("glide", 0.03),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "Acid Mono",
        tags: &["bass", "mono", "resonant", "acid"],
        params: &[
            ("v1_oct", 0.0),
            ("v2_level", 0.0),
            ("v3_level", 0.0),
            ("v4_level", 0.0),
            ("cutoff", 250.0),
            ("resonance", 0.75),
            ("env_amt", 0.6),
            ("f_decay", 0.25),
            ("f_sustain", 0.0),
            ("amp_sustain", 0.7),
            ("amp_release", 0.08),
            ("glide", 0.06),
            ("slop", 0.1),
        ],
    },
    Preset {
        name: "Share Stack",
        tags: &["unison", "share", "fat", "lead"],
        params: &[
            ("assign", 2.0),
            ("v2_detune", 10.0),
            ("v3_detune", -10.0),
            ("v4_oct", 0.0),
            ("cutoff", 1_800.0),
            ("resonance", 0.2),
            ("env_amt", 0.35),
            ("f_decay", 0.7),
            ("amp_release", 0.4),
            ("slop", 0.5),
        ],
    },
    Preset {
        name: "Arp Sequence",
        tags: &["arp", "sequence", "pluck", "poly"],
        params: &[
            ("assign", 1.0),
            ("arp", 1.0),
            ("arp_range", 1.0),
            ("arp_gate", 0.4),
            ("v2_wave", 2.0),
            ("cutoff", 700.0),
            ("resonance", 0.35),
            ("env_amt", 0.5),
            ("f_decay", 0.2),
            ("f_sustain", 0.0),
            ("amp_decay", 0.3),
            ("amp_sustain", 0.2),
            ("amp_release", 0.12),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wheels::test_util::{peak, render};

    fn quiet(s: &mut MonoPoly) {
        s.set_param("slop", 0.0);
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = MonoPoly::new(48_000.0);
        s.note_on(60, 1.0);
        let l = render(&mut s, 9_600);
        let p = peak(&l);
        assert!(l.iter().all(|x| x.is_finite()));
        assert!(p > 0.1 && p < 1.0, "peak {p}");
        s.note_off(60);
        render(&mut s, 48_000);
        assert!(peak(&render(&mut s, 4_800)) < 1e-3);
    }

    #[test]
    fn renders_are_reproducible() {
        let run = || {
            let mut s = MonoPoly::new(48_000.0);
            s.set_param("fx", 3.0);
            s.note_on(57, 0.9);
            render(&mut s, 12_000)
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn mono_stacks_all_vcos_and_poly_gives_each_its_own_key() {
        let mut s = MonoPoly::new(48_000.0);
        s.note_on(48, 1.0);
        s.note_on(55, 1.0);
        assert!(s.lanes.iter().all(|l| l.pitch == 55 && l.held));
        s.note_off(55);
        assert!(s.lanes.iter().all(|l| l.pitch == 48 && l.held));
        s.note_off(48);
        assert!(s.lanes.iter().all(|l| !l.held));

        s.set_param("assign", 1.0);
        for p in [48, 52, 55, 60, 64] {
            s.note_on(p, 1.0);
        }
        let mut keys: Vec<u8> = s.lanes.iter().map(|l| l.pitch).collect();
        keys.sort();
        assert_eq!(keys, [52, 55, 60, 64], "the oldest note is stolen");

        s.all_notes_off();
        s.set_param("assign", 2.0);
        s.note_on(48, 1.0);
        s.note_on(55, 1.0);
        let n48 = s.lanes.iter().filter(|l| l.pitch == 48 && l.held).count();
        let n55 = s.lanes.iter().filter(|l| l.pitch == 55 && l.held).count();
        assert_eq!((n48, n55), (2, 2), "two keys share the four VCOs");
    }

    #[test]
    fn sync_and_xmod_change_the_sound() {
        let tone = |fx: f32| {
            let mut s = MonoPoly::new(48_000.0);
            quiet(&mut s);
            s.set_param("fx", fx);
            s.set_param("fx_env", 0.5);
            s.set_param("v2_oct", 2.0);
            s.note_on(48, 1.0);
            render(&mut s, 9_600)
        };
        let diff = |a: &[f32], b: &[f32]| -> f32 {
            a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.len() as f32
        };
        let off = tone(0.0);
        for fx in [1.0, 2.0] {
            let on = tone(fx);
            assert!(on.iter().all(|x| x.is_finite()));
            assert!(diff(&off, &on) > 0.01, "fx {fx} changes nothing");
        }
    }

    #[test]
    fn full_resonance_stays_finite_and_bounded() {
        let mut s = MonoPoly::new(48_000.0);
        s.set_param("resonance", 1.0);
        s.set_param("fx", 3.0);
        s.set_param("xmod", 1.0);
        s.set_param("assign", 1.0);
        for p in [36, 60, 84, 96] {
            s.note_on(p, 1.0);
        }
        let l = render(&mut s, 24_000);
        assert!(l.iter().all(|x| x.is_finite()));
        assert!(peak(&l) < 4.0, "peak {}", peak(&l));
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = MonoPoly::new(48_000.0);
        quiet(&mut s);
        for id in ["v2_detune", "v3_detune", "v4_detune"] {
            s.set_param(id, 0.0);
        }
        crate::wheels::test_util::check_wheels(&mut s, 57, 1.0);
    }

    #[test]
    fn presets_are_valid_tagged_and_in_range() {
        assert!((10..=14).contains(&PRESETS.len()));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}", preset.name);
            let mut s = MonoPoly::new(48_000.0);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            for pitch in [48, 55, 60, 64] {
                s.note_on(pitch, 1.0);
            }
            let l = render(&mut s, 12_000);
            let p = peak(&l);
            assert!(l.iter().all(|x| x.is_finite()), "{}", preset.name);
            assert!(p > 0.03 && p < 1.0, "{}: peak {p}", preset.name);
        }
    }

    #[test]
    fn the_arpeggiator_plays_one_key_at_a_time() {
        let mut s = MonoPoly::new(48_000.0);
        s.set_param("assign", 1.0);
        s.set_param("arp", 1.0);
        s.set_tempo(120.0);
        for p in [60, 64, 67] {
            s.note_on(p, 1.0);
        }
        for _ in 0..4 {
            let l = render(&mut s, 6_000);
            assert!(peak(&l) > 0.01 && peak(&l) < 1.0);
            assert!(s.lanes.iter().filter(|l| l.held).count() <= 1);
        }
    }
}
