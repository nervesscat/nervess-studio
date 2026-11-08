//! What delay compensation does to a project, without playing it: how late each track's
//! input and output are, and how far the whole mix trails the transport.

use crate::{Renderer, Syncer};
use serde::Serialize;
use studio_core::{Id, Project};

/// One track's place in the compensation, in frames from the transport.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrackLatency {
    pub track: Id,
    /// When what reaches the track's input arrives (its keys, the tracks of a group, the
    /// sends into a return).
    pub input: usize,
    /// When its output leaves its effects, before its fader: the input plus its own devices.
    pub output: usize,
    /// What its devices add (`output - input`).
    pub own: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LatencyReport {
    pub sample_rate: u32,
    pub tracks: Vec<TrackLatency>,
    /// When everything reaches the master's input.
    pub master_input: usize,
    /// How far what is heard trails the transport: the master input plus the master chain.
    pub output: usize,
}

/// Loads the project's devices (as a render would) and works out the compensation.
pub fn report(project: &Project, sample_rate: u32) -> LatencyReport {
    let mut syncer = Syncer::new(sample_rate as f32);
    let mut r = Renderer::new(sample_rate as f32);
    drop(r.apply(syncer.prepare(project)));
    let output = r.measure_latency();
    LatencyReport {
        sample_rate,
        tracks: r
            .track_latencies()
            .map(|(track, input, out)| TrackLatency {
                track,
                input,
                output: out,
                own: out.saturating_sub(input),
            })
            .collect(),
        master_input: r.latency(),
        output,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, Command, Session, Source, TrackKind};

    #[test]
    fn a_lookahead_limiter_shows_on_its_track_and_the_output() {
        let mut s = Session::new(Project::default());
        let me = Actor::agent("test");
        let mut run = |c: Command| s.execute(&me, Source::Api, c).unwrap().created;
        let t = run(Command::AddTrack {
            name: "A".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        })[0];
        let plain = run(Command::AddTrack {
            name: "B".into(),
            kind: TrackKind::Audio,
            color: None,
            index: None,
        })[0];
        run(Command::AddEffect {
            track: Some(t),
            kind: "fx.limiter".into(),
            index: None,
            name: None,
        });
        let rep = report(s.project(), 48_000);
        let a = rep.tracks.iter().find(|x| x.track == t).unwrap();
        assert!(a.own > 0 && a.input == 0);
        let b = rep.tracks.iter().find(|x| x.track == plain).unwrap();
        assert_eq!((b.input, b.output), (0, 0));
        assert_eq!(rep.master_input, a.output);
        assert_eq!(rep.output, a.output);
    }
}
