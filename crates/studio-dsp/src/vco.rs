//! Analog-style VCO core with simultaneous saw, pulse and triangle outputs (mixable, as on
//! the Prophet-5 and most polysynths) and hard sync: the slave is reset when the master wraps,
//! at the sub-sample position where it wrapped. Every edge (the saw's reset, the pulse's two
//! edges, a sync reset, a width change) is a band-limited step and every triangle corner a
//! band-limited ramp ([`Blep`]), so the outputs are [`BLEP_LATENCY`] samples late; the phase
//! and the sync signal are not, and the slave is reset on the same timeline.

use crate::blep::{Blep, BLEP_LATENCY};

#[derive(Debug, Clone, Copy, Default)]
pub struct VcoOut {
    pub saw: f32,
    pub pulse: f32,
    pub tri: f32,
    /// The phase (0..1) these outputs are at, for deriving more waves in time with them (a
    /// sine, a sub-octave).
    pub phase: f32,
    /// When the phase wrapped during this sample: how far past the wrap it is now, as a
    /// fraction of one sample (0..1). Feed this to a slave's `sync`. Not delayed: the slave's
    /// own outputs are delayed alike.
    pub wrapped: Option<f32>,
}

/// An edge between the last sample out and the next: which output, how far before the next
/// sample (0..1), and its size (a jump, or for the triangle a change of slope per sample).
#[derive(Debug, Clone, Copy, Default)]
struct Edge {
    out: u8,
    past: f32,
    d: f32,
}

const SAW: u8 = 0;
const PULSE: u8 = 1;
const TRI: u8 = 2;
const TRI_RAMP: u8 = 3;
const MAX_EDGES: usize = 8;

#[derive(Debug, Clone)]
pub struct Vco {
    phase: f32,
    inc: f32,
    /// Pulse width 0..1 (0.5 = square).
    pub pw: f32,
    edges: [Edge; MAX_EDGES],
    n_edges: usize,
    /// The pulse level last sent, to catch a width change that moves an edge past the phase.
    pulse_last: f32,
    saw_b: Blep,
    pulse_b: Blep,
    tri_b: Blep,
    phases: [f32; BLEP_LATENCY],
    n: usize,
}

impl Default for Vco {
    fn default() -> Self {
        Self {
            phase: 0.0,
            inc: 0.0,
            pw: 0.5,
            edges: [Edge::default(); MAX_EDGES],
            n_edges: 0,
            pulse_last: 1.0,
            saw_b: Blep::default(),
            pulse_b: Blep::default(),
            tri_b: Blep::default(),
            phases: [0.0; BLEP_LATENCY],
            n: 0,
        }
    }
}

#[inline]
fn saw_at(t: f32) -> f32 {
    2.0 * t - 1.0
}

#[inline]
fn tri_at(t: f32) -> f32 {
    1.0 - 4.0 * (t - 0.5).abs()
}

/// The triangle's slope per cycle at phase `t`.
#[inline]
fn tri_slope(t: f32) -> f32 {
    if t < 0.5 {
        4.0
    } else {
        -4.0
    }
}

impl Vco {
    pub fn set_freq(&mut self, hz: f32, sample_rate: f32) {
        self.inc = (hz / sample_rate).clamp(0.0, 0.5);
    }

    /// Jumps to `phase` at the next sample (a band-limited jump).
    pub fn set_phase(&mut self, phase: f32) {
        self.restart(phase.rem_euclid(1.0), 0.0);
    }

    /// The phase of the next sample to be computed (not delayed).
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// Hard sync: restart the cycle as the master did, `frac` of a sample ago.
    #[inline]
    pub fn sync(&mut self, frac: f32) {
        self.restart(0.0, frac.clamp(0.0, 1.0));
    }

    #[inline]
    fn edge(&mut self, out: u8, past: f32, d: f32) {
        if self.n_edges < MAX_EDGES {
            self.edges[self.n_edges] = Edge { out, past, d };
            self.n_edges += 1;
        }
    }

    /// The cycle restarts at `start`, `past` of a sample before the next sample.
    fn restart(&mut self, start: f32, past: f32) {
        let old = crate::math::wrap01(self.phase - past * self.inc);
        let new = (start + past * self.inc).min(0.999_999);
        // Edges of the old cycle after the restart never happened.
        let mut k = 0;
        for i in 0..self.n_edges {
            if self.edges[i].past >= past {
                self.edges[k] = self.edges[i];
                k += 1;
            }
        }
        self.n_edges = k;
        let pw = self.pw.clamp(0.02, 0.98);
        let pulse = |t: f32| if t < pw { 1.0 } else { -1.0 };
        self.edge(SAW, past, saw_at(start) - saw_at(old));
        self.edge(PULSE, past, pulse(start) - pulse(old));
        self.edge(TRI, past, tri_at(start) - tri_at(old));
        self.edge(
            TRI_RAMP,
            past,
            (tri_slope(start) - tri_slope(old)) * self.inc,
        );
        self.phase = new;
    }

    #[inline]
    pub fn next(&mut self) -> VcoOut {
        let t = self.phase;
        let dt = self.inc;
        let pw = self.pw.clamp(0.02, 0.98);
        let mut pulse_expect = self.pulse_last;
        for e in &self.edges[..self.n_edges] {
            match e.out {
                SAW => self.saw_b.step(e.past, e.d),
                PULSE => {
                    self.pulse_b.step(e.past, e.d);
                    pulse_expect += e.d;
                }
                TRI => self.tri_b.step(e.past, e.d),
                _ => self.tri_b.ramp(e.past, e.d),
            }
        }
        self.n_edges = 0;
        let pulse_naive = if t < pw { 1.0 } else { -1.0 };
        // A width change moved an edge across the phase: a jump half way since the last sample.
        self.pulse_b.step(0.5, pulse_naive - pulse_expect);
        self.pulse_last = pulse_naive;
        let saw = self.saw_b.push(saw_at(t));
        let pulse = self.pulse_b.push(pulse_naive);
        let tri = self.tri_b.push(tri_at(t));
        let k = self.n % BLEP_LATENCY;
        let phase = self.phases[k];
        self.phases[k] = t;
        self.n = self.n.wrapping_add(1);

        // The edges before the next sample, with how far before it each falls.
        let mut nt = t + dt;
        let mut wrapped = None;
        if dt > 0.0 {
            if t < pw && nt >= pw {
                self.edge(PULSE, (nt - pw) / dt, -2.0);
            }
            if t < 0.5 && nt >= 0.5 {
                self.edge(TRI_RAMP, (nt - 0.5) / dt, -8.0 * dt);
            }
            if nt >= 1.0 {
                nt -= 1.0;
                let past = nt / dt;
                self.edge(SAW, past, -2.0);
                self.edge(PULSE, past, 2.0);
                self.edge(TRI_RAMP, past, 8.0 * dt);
                if nt >= pw {
                    self.edge(PULSE, (nt - pw) / dt, -2.0);
                }
                wrapped = Some(past);
            }
        }
        self.phase = nt;
        VcoOut {
            saw,
            pulse,
            tri,
            phase,
            wrapped,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outputs_stay_in_range_and_sync_follows_the_master() {
        let sr = 48_000.0;
        let (mut master, mut slave) = (Vco::default(), Vco::default());
        master.set_freq(110.0, sr);
        slave.set_freq(317.0, sr);
        let mut wraps = 0;
        for _ in 0..48_000 {
            let m = master.next();
            if let Some(f) = m.wrapped {
                wraps += 1;
                slave.sync(f);
                assert!(slave.phase() < 0.01);
            }
            let s = slave.next();
            // Band-limited edges ring a little; a sync jump can be a full 2.
            for x in [s.saw, s.pulse, s.tri] {
                assert!(x.is_finite() && x.abs() <= 1.2, "{x}");
            }
        }
        assert!((109..=111).contains(&wraps), "wraps {wraps}");
    }

    #[test]
    fn outputs_are_the_naive_waves_late_by_the_blep_latency_away_from_edges() {
        let mut o = Vco::default();
        o.set_freq(100.0, 48_000.0);
        let out: Vec<VcoOut> = (0..2_000).map(|_| o.next()).collect();
        for (i, x) in out.iter().enumerate().skip(BLEP_LATENCY + 40).take(150) {
            let t = (i - BLEP_LATENCY) as f32 / 480.0;
            assert!((x.phase - t).abs() < 1e-4);
            assert!((x.saw - (2.0 * t - 1.0)).abs() < 2e-3, "{i}: {}", x.saw);
            assert!((x.tri - tri_at(t)).abs() < 2e-3, "{i}: {}", x.tri);
        }
    }
}
