//! Delay compensation across the whole routing graph, with devices that only add latency:
//! clicks must land on the same frame however they were routed.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use studio_core::{Actor, Command, NoteSpec, Session, Source};

/// Clicks once on each note-on, on the note's frame.
struct Click {
    pending: bool,
}

static CLICK: DeviceInfo = DeviceInfo {
    kind: "synth.test_click",
    name: "Click",
    role: studio_device::DeviceRole::Instrument,
    category: "Test",
    description: "A single sample per note.",
    params: &[],
};

impl Instrument for Click {
    fn info(&self) -> &'static DeviceInfo {
        &CLICK
    }
    fn set_param(&mut self, _: &str, _: f32) {}
    fn note_on(&mut self, _: u8, _: f32) {
        self.pending = true;
    }
    fn note_off(&mut self, _: u8) {}
    fn all_notes_off(&mut self) {}
    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        if std::mem::take(&mut self.pending) {
            if let (Some(l), Some(r)) = (left.first_mut(), right.first_mut()) {
                *l += 1.0;
                *r += 1.0;
            }
        }
    }
}

/// Delays its input by exactly the latency it reports, which can change at any time.
struct Lag {
    latency: Arc<AtomicUsize>,
    line: DelayLine,
}

static LAG: DeviceInfo = DeviceInfo {
    kind: "fx.test_lag",
    name: "Lag",
    role: studio_device::DeviceRole::Effect,
    category: "Test",
    description: "Pure latency.",
    params: &[],
};

impl Effect for Lag {
    fn info(&self) -> &'static DeviceInfo {
        &LAG
    }
    fn set_param(&mut self, _: &str, _: f32) {}
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let d = self.latency.load(Ordering::Relaxed);
        self.line.process(d, left, right);
    }
    fn reset(&mut self) {
        self.line.clear();
    }
    fn latency(&self) -> usize {
        self.latency.load(Ordering::Relaxed)
    }
}

/// Passes its own signal out on the left and its key out on the right.
struct Probe;

static PROBE: DeviceInfo = DeviceInfo {
    kind: "fx.test_probe",
    name: "Probe",
    role: studio_device::DeviceRole::Effect,
    category: "Test",
    description: "Signal left, key right.",
    params: &[],
};

impl Effect for Probe {
    fn info(&self) -> &'static DeviceInfo {
        &PROBE
    }
    fn set_param(&mut self, _: &str, _: f32) {}
    fn process(&mut self, _: &mut [f32], right: &mut [f32]) {
        right.fill(0.0);
    }
    fn reset(&mut self) {}
    fn accepts_sidechain(&self) -> bool {
        true
    }
    fn process_sidechain(&mut self, _: &mut [f32], right: &mut [f32], _: &[f32], kr: &[f32]) {
        right.copy_from_slice(kr);
    }
}

/// A project built with commands, and the test devices to swap in once it is synced.
struct Rig {
    s: Session,
    clicks: Vec<Id>,
    lags: Vec<(Id, Arc<AtomicUsize>)>,
    probes: Vec<Id>,
}

/// The note every click track plays, in beats (120 bpm: frame 12 000 at 48 kHz).
const NOTE: f64 = 0.5;
const NOTE_FRAME: usize = 12_000;

impl Rig {
    fn new() -> Self {
        Self {
            s: Session::new(Project::default()),
            clicks: Vec::new(),
            lags: Vec::new(),
            probes: Vec::new(),
        }
    }

    fn run(&mut self, c: Command) -> Vec<Id> {
        self.s
            .execute(&Actor::agent("test"), Source::Api, c)
            .unwrap()
            .created
    }

    fn track(&mut self, kind: TrackKind) -> Id {
        self.run(Command::AddTrack {
            name: "T".into(),
            kind,
            color: None,
            index: None,
        })[0]
    }

    /// An instrument track that clicks at [`NOTE`].
    fn clicker(&mut self) -> Id {
        let t = self.track(TrackKind::Instrument);
        let d = self.run(Command::SetInstrument {
            track: t,
            kind: "synth.basic".into(),
            name: None,
        })[0];
        self.clicks.push(d);
        let c = self.run(Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 4.0,
            name: None,
        })[0];
        self.run(Command::AddNotes {
            clip: c,
            notes: vec![NoteSpec {
                pitch: 60,
                start: NOTE,
                length: 0.25,
                velocity: 1.0,
            }],
        });
        t
    }

    fn effect(&mut self, track: Option<Id>) -> Id {
        self.run(Command::AddEffect {
            track,
            kind: "fx.bitcrush".into(),
            index: None,
            name: None,
        })[0]
    }

    /// A pure-latency effect at the end of a track's chain (`None`: the master's).
    fn lag(&mut self, track: Option<Id>, frames: usize) -> Arc<AtomicUsize> {
        let d = self.effect(track);
        let latency = Arc::new(AtomicUsize::new(frames));
        self.lags.push((d, Arc::clone(&latency)));
        latency
    }

    /// A probe on `track` keyed from `source`.
    fn probe(&mut self, track: Id, source: Id) {
        let d = self.effect(Some(track));
        self.run(Command::SetSidechain {
            device: d,
            source: Some(source),
        });
        self.probes.push(d);
    }

    fn renderer(&self) -> Renderer {
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(self.s.project())));
        for &d in &self.clicks {
            r.instruments.insert(d, Box::new(Click { pending: false }));
        }
        for (d, latency) in &self.lags {
            let lag = Lag {
                latency: Arc::clone(latency),
                line: DelayLine::new(),
            };
            r.effects.insert(*d, Box::new(lag));
        }
        for &d in &self.probes {
            r.effects.insert(d, Box::new(Probe));
        }
        r.link_lanes();
        r
    }
}

/// Renders `frames` from the start, calling `between` before each block with its first frame.
fn render(
    r: &mut Renderer,
    frames: usize,
    mut between: impl FnMut(&mut Renderer, usize),
) -> (Vec<f32>, Vec<f32>) {
    let bpf = 120.0 / 60.0 / 48_000.0;
    let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
    let mut at = 0;
    while at < frames {
        between(r, at);
        let n = BLOCK.min(frames - at);
        r.render_block(
            at as f64 * bpf,
            &mut left[at..at + n],
            &mut right[at..at + n],
        );
        at += n;
    }
    (left, right)
}

fn hits(x: &[f32]) -> Vec<usize> {
    (0..x.len()).filter(|&i| x[i].abs() > 1e-6).collect()
}

/// Tracks in a group with its own latency, a top-level track and a return with latency, fed
/// by sends from both: every path reaches the master on the same frame.
fn routed() -> (Rig, Arc<AtomicUsize>) {
    let mut rig = Rig::new();
    let a = rig.clicker();
    let a_lag = rig.lag(Some(a), 20);
    let b = rig.clicker();
    let g = rig.run(Command::GroupTracks {
        tracks: vec![a],
        name: None,
    })[0];
    rig.lag(Some(g), 30);
    let ret = rig.track(TrackKind::Return);
    rig.lag(Some(ret), 50);
    for (t, pre_fader) in [(a, true), (b, false)] {
        rig.run(Command::SetSend {
            track: t,
            target: ret,
            level_db: 0.0,
            pre_fader,
        });
    }
    (rig, a_lag)
}

#[test]
fn groups_sends_and_returns_all_land_on_one_frame() {
    let (rig, _) = routed();
    let mut r = rig.renderer();
    let (l, _) = render(&mut r, 16_000, |_, _| {});
    // a: 20 + group 30 = 50; a's send: 20 + return 50 = 70; b dry 0; b's send 0 + 50.
    assert_eq!(r.latency(), 70);
    assert_eq!(hits(&l), vec![NOTE_FRAME + 70]);
    // Four clicks summed: a dry, b dry, both sends.
    assert!(
        (l[NOTE_FRAME + 70] - 4.0).abs() < 1e-4,
        "{}",
        l[NOTE_FRAME + 70]
    );
}

#[test]
fn a_latency_that_changes_while_playing_stays_aligned() {
    let (mut rig, a_lag) = routed();
    // A second note a beat later, after the change.
    let clip = rig.s.project().clips[0].id;
    rig.run(Command::AddNotes {
        clip,
        notes: vec![NoteSpec {
            pitch: 62,
            start: NOTE + 1.0,
            length: 0.25,
            velocity: 1.0,
        }],
    });
    let mut r = rig.renderer();
    let (l, _) = render(&mut r, 40_000, |r, at| {
        if at >= 18_000 {
            a_lag.store(400, Ordering::Relaxed);
        }
        if at >= 18_000 + BLOCK {
            assert_eq!(r.latency(), 450);
        }
    });
    let early: Vec<usize> = hits(&l).into_iter().filter(|&i| i < 18_000).collect();
    assert_eq!(early, vec![NOTE_FRAME + 70]);
    // After the change, a's path is 400 + 30 and its send 400 + 50: everything waits for 450.
    let late: Vec<usize> = hits(&l).into_iter().filter(|&i| i >= 30_000).collect();
    assert_eq!(late, vec![NOTE_FRAME + 24_000 + 450]);
    // The second note is on a alone: its dry path and its send.
    assert!((l[NOTE_FRAME + 24_000 + 450] - 2.0).abs() < 1e-4);
}

#[test]
fn a_late_key_holds_back_the_track_it_keys() {
    let mut rig = Rig::new();
    let source = rig.clicker();
    rig.lag(Some(source), 40);
    rig.run(Command::SetTrackMute {
        track: source,
        mute: true,
    });
    let keyed = rig.clicker();
    rig.probe(keyed, source);
    let mut r = rig.renderer();
    let (l, rr) = render(&mut r, 16_000, |_, _| {});
    assert_eq!(hits(&l), vec![NOTE_FRAME + 40], "the keyed signal waits");
    assert_eq!(hits(&rr), vec![NOTE_FRAME + 40], "the key it sees");
}

#[test]
fn an_early_key_waits_for_the_signal_it_keys() {
    let mut rig = Rig::new();
    let source = rig.clicker();
    rig.run(Command::SetTrackMute {
        track: source,
        mute: true,
    });
    let keyed = rig.clicker();
    // The keyed track's chain is 25 frames slower up to the probe, and 10 more after it.
    rig.lag(Some(keyed), 25);
    rig.probe(keyed, source);
    rig.lag(Some(keyed), 10);
    let mut r = rig.renderer();
    let (l, rr) = render(&mut r, 16_000, |_, _| {});
    assert_eq!(r.latency(), 35);
    assert_eq!(hits(&l), vec![NOTE_FRAME + 35]);
    assert_eq!(hits(&rr), vec![NOTE_FRAME + 35]);
}

#[test]
fn a_master_effect_keyed_from_a_track_lines_up_with_the_mix() {
    let mut rig = Rig::new();
    let source = rig.clicker();
    rig.lag(Some(source), 60);
    rig.run(Command::SetTrackMute {
        track: source,
        mute: true,
    });
    rig.clicker();
    let d = rig.effect(None);
    rig.run(Command::SetSidechain {
        device: d,
        source: Some(source),
    });
    rig.probes.push(d);
    let mut r = rig.renderer();
    let (l, rr) = render(&mut r, 16_000, |_, _| {});
    assert_eq!(hits(&l), vec![NOTE_FRAME + 60]);
    assert_eq!(hits(&rr), vec![NOTE_FRAME + 60]);
}

#[test]
fn track_latencies_report_each_input_and_output() {
    let (rig, _) = routed();
    let mut r = rig.renderer();
    assert_eq!(r.measure_latency(), 70);
    let lat: Vec<(usize, usize)> = r.track_latencies().map(|(_, i, o)| (i, o)).collect();
    // Project order: the group, a inside it, b, the return.
    assert_eq!(lat, vec![(20, 50), (0, 20), (0, 0), (20, 70)]);
}

#[test]
fn a_bounce_starts_on_the_beat_whatever_the_lookahead() {
    let mut s = Session::new(Project::default());
    let me = Actor::agent("test");
    let mut run = |c: Command| s.execute(&me, Source::Api, c).unwrap().created;
    let t = run(Command::AddTrack {
        name: "A".into(),
        kind: TrackKind::Instrument,
        color: None,
        index: None,
    })[0];
    run(Command::SetInstrument {
        track: t,
        kind: "synth.basic".into(),
        name: None,
    });
    let c = run(Command::AddMidiClip {
        track: t,
        start: 0.0,
        length: 2.0,
        name: None,
    })[0];
    run(Command::AddNotes {
        clip: c,
        notes: vec![NoteSpec {
            pitch: 60,
            start: NOTE,
            length: 0.5,
            velocity: 0.8,
        }],
    });
    let onset = |s: &Session| {
        let audio = crate::render(s.project(), 48_000, 0.0, Some(1.0));
        assert_eq!(audio.left.len(), 48_000);
        audio.left.iter().position(|x| x.abs() > 1e-4).unwrap()
    };
    let dry = onset(&s);
    // Lookahead limiters on the track and on the master.
    for track in [Some(t), None] {
        s.execute(
            &me,
            Source::Api,
            Command::AddEffect {
                track,
                kind: "fx.limiter".into(),
                index: None,
                name: None,
            },
        )
        .unwrap();
    }
    assert!((NOTE_FRAME..NOTE_FRAME + 8).contains(&dry), "{dry}");
    assert_eq!(onset(&s), dry);
}

#[test]
fn a_frozen_track_adds_no_latency_of_its_own() {
    let mut rig = Rig::new();
    let a = rig.clicker();
    rig.lag(Some(a), 40);
    rig.clicker();
    rig.run(Command::FreezeTrack {
        track: a,
        source: "missing.wav".into(),
    });
    let mut r = rig.renderer();
    assert_eq!(r.measure_latency(), 0);
}

#[test]
fn a_track_delay_moves_a_track_later_or_earlier_than_the_rest() {
    let mut rig = Rig::new();
    let early = rig.clicker();
    let late = rig.clicker();
    rig.clicker();
    // At 48 kHz: 1 ms = 48 frames.
    for (track, delay_ms) in [(early, -1.0), (late, 2.0)] {
        rig.run(Command::SetTrackDelay { track, delay_ms });
    }
    let mut r = rig.renderer();
    let (l, _) = render(&mut r, 16_000, |_, _| {});
    // The early track is heard first; everything else waits 48 frames for it.
    assert_eq!(r.latency(), 48);
    assert_eq!(
        hits(&l),
        vec![NOTE_FRAME, NOTE_FRAME + 48, NOTE_FRAME + 48 + 96]
    );
}

#[test]
fn a_send_into_a_group_lines_up_with_the_tracks_inside_it() {
    let mut rig = Rig::new();
    let inside = rig.clicker();
    let g = rig.run(Command::GroupTracks {
        tracks: vec![inside],
        name: None,
    })[0];
    let outside = rig.clicker();
    rig.lag(Some(outside), 30);
    // Only the send is heard from the outside track.
    rig.run(Command::SetSend {
        track: outside,
        target: g,
        level_db: 0.0,
        pre_fader: true,
    });
    // A muted track feeds no sends: its fader all the way down silences only its dry path.
    rig.run(Command::SetTrackVolume {
        track: outside,
        volume_db: -144.0,
    });
    let mut r = rig.renderer();
    let (l, _) = render(&mut r, 16_000, |_, _| {});
    assert_eq!(hits(&l), vec![NOTE_FRAME + 30]);
    assert!(
        (l[NOTE_FRAME + 30] - 2.0).abs() < 1e-4,
        "{}",
        l[NOTE_FRAME + 30]
    );
}
