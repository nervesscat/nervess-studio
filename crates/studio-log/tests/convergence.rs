//! Synthetic action logs, months long, proving the taste profile converges on a habit as
//! evidence piles up and follows the human when their habits change: the recency-weighted
//! figures (`Stats::recent`, `recent_kept_ratio`, `recent_acceptance`) move to the new habit
//! while the all-time ones remember the old, and learning incrementally gives the same profile
//! as learning the whole log at once.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use studio_core::{Action, ActionSink, Actor, Command, Id, Project, Session, Source, TrackKind};
use studio_log::taste::{TasteBuilder, TasteProfile};
use studio_log::Entry;

const MINUTE: u64 = 60_000;
const DAY: u64 = 24 * 60 * MINUTE;

/// Logs entries at a clock the test moves.
struct Sink(Arc<Mutex<Vec<Entry>>>, Arc<AtomicU64>);

impl ActionSink for Sink {
    fn record(&mut self, actor: &Actor, source: Source, action: &Action, project: &Project) {
        let mut v = self.0.lock().unwrap();
        let at_ms = self.1.fetch_add(MINUTE, Ordering::Relaxed);
        let seq = v.len() as u64 + 1;
        v.push(Entry {
            seq,
            at_ms,
            actor: actor.clone(),
            source,
            action: action.clone(),
            project: project.name.clone(),
            tempo_bpm: project.tempo_bpm,
        });
    }
}

/// A studio whose every session is a new project on a day the test picks.
struct Life {
    s: Session,
    log: Arc<Mutex<Vec<Entry>>>,
    clock: Arc<AtomicU64>,
    /// A small deterministic noise source.
    rng: u64,
    sessions: usize,
}

impl Life {
    fn new() -> Life {
        let log = Arc::new(Mutex::new(Vec::new()));
        let clock = Arc::new(AtomicU64::new(1_700_000_000_000));
        let s =
            Session::new(Project::default()).with_sink(Box::new(Sink(log.clone(), clock.clone())));
        Life {
            s,
            log,
            clock,
            rng: 0x2545_f491_4f6c_dd1d,
            sessions: 0,
        }
    }

    /// Uniform in -1..1.
    fn noise(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng % 2_000_001) as f64 / 1_000_000.0 - 1.0
    }

    /// Starts a session on `day` (counted from the start) with a fresh project of one track.
    fn session(&mut self, day: u64) -> Id {
        let start = 1_700_000_000_000 + day * DAY;
        let now = self.clock.load(Ordering::Relaxed);
        self.clock.store(start.max(now + DAY), Ordering::Relaxed);
        self.sessions += 1;
        let p = Project {
            name: format!("Song {}", self.sessions),
            ..Default::default()
        };
        self.s.load(p.clone());
        self.s.note_event(
            &Actor::human(),
            Source::Ui,
            "project_loaded",
            serde_json::json!({ "project": p }),
        );
        self.human(Command::AddTrack {
            name: "Lead".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        })[0]
    }

    fn human(&mut self, c: Command) -> Vec<Id> {
        self.s
            .execute(&Actor::human(), Source::Ui, c)
            .unwrap()
            .created
    }

    fn agent(&mut self, c: Command) -> Vec<Id> {
        self.s
            .execute(&Actor::agent("claude"), Source::Mcp, c)
            .unwrap()
            .created
    }

    fn entries(&self) -> Vec<Entry> {
        self.log.lock().unwrap().clone()
    }

    fn profile(&self) -> TasteProfile {
        TasteProfile::build(&self.entries())
    }
}

fn add_fx(track: Id, kind: &str) -> Command {
    Command::AddEffect {
        track: Some(track),
        kind: kind.into(),
        name: None,
        index: None,
    }
}

#[test]
fn the_profile_converges_on_a_habit_as_evidence_grows() {
    // The human works at 124 bpm give or take 6, with a track level of -8 dB give or take 3.
    let mut life = Life::new();
    let mut errors = Vec::new();
    for day in 0..40 {
        let t = life.session(day);
        let bpm = 124.0 + 6.0 * life.noise();
        life.human(Command::SetTempo { bpm });
        let db = -8.0 + 3.0 * life.noise();
        life.human(Command::SetTrackVolume {
            track: t,
            volume_db: db as f32,
        });
        if [3, 10, 40].contains(&(day + 1)) {
            let p = life.profile();
            let tempo = p.tempo.expect("a tempo is learnt");
            assert_eq!(tempo.count as u64, day + 1, "one tempo per project");
            let level = p.mix.track_volume_db.expect("a level is learnt");
            errors.push(((tempo.recent - 124.0).abs(), (level.recent + 8.0).abs()));
        }
    }
    let (tempo_end, level_end) = errors[2];
    assert!(
        tempo_end < 2.5,
        "tempo after 40 projects off by {tempo_end}: {errors:?}"
    );
    assert!(
        level_end < 1.5,
        "level after 40 projects off by {level_end}: {errors:?}"
    );
    assert!(
        errors[2].0 <= errors[0].0 + 0.5 && errors[2].1 <= errors[0].1 + 0.5,
        "more evidence does not take it further away: {errors:?}"
    );
    // Confidence grows with evidence.
    let p = life.profile();
    assert!(p.tempo.unwrap().weight > 5.0);
}

#[test]
fn recent_habits_take_over_from_old_ones() {
    // Months of slow downtempo, then a few weeks of house.
    let mut life = Life::new();
    for day in 0..30 {
        life.session(day);
        let bpm = 90.0 + 2.0 * life.noise();
        life.human(Command::SetTempo { bpm });
    }
    let before = life.profile().tempo.unwrap();
    assert!((before.recent - 90.0).abs() < 2.0);
    for day in 150..160 {
        life.session(day);
        let bpm = 128.0 + 2.0 * life.noise();
        life.human(Command::SetTempo { bpm });
    }
    let after = life.profile().tempo.unwrap();
    assert!(
        after.median < 100.0,
        "all-time, 30 slow projects still outnumber 10 fast ones: {after:?}"
    );
    assert!(
        (after.recent - 128.0).abs() < 2.5,
        "lately it is house: {after:?}"
    );
}

#[test]
fn a_device_thrown_out_at_first_and_kept_later_reads_as_kept_lately() {
    let mut life = Life::new();
    // Early on the human removes every chorus an agent puts on.
    for day in 0..12 {
        let t = life.session(day);
        let fx = life.agent(add_fx(t, "fx.chorus"))[0];
        life.human(Command::RemoveDevice { device: fx });
    }
    let early = life.profile();
    let chorus = early.device("fx.chorus").unwrap();
    assert_eq!((chorus.kept, chorus.removed), (0, 12));
    assert!(chorus.recent_kept_ratio < 0.05);
    // Months later they come round to it and keep it.
    for day in 120..126 {
        let t = life.session(day);
        life.agent(add_fx(t, "fx.chorus"));
        life.human(Command::SetTempo { bpm: 100.0 });
    }
    let late = life.profile();
    let chorus = late.device("fx.chorus").unwrap();
    assert_eq!((chorus.kept, chorus.removed), (6, 12));
    assert!(
        chorus.kept_ratio < 0.4,
        "all time: mostly thrown out ({})",
        chorus.kept_ratio
    );
    assert!(
        chorus.recent_kept_ratio > 0.8,
        "lately: kept ({})",
        chorus.recent_kept_ratio
    );
}

#[test]
fn an_agent_that_learns_is_trusted_again() {
    let mut life = Life::new();
    // At first the human undoes every tempo the agent sets...
    for day in 0..10 {
        life.session(day);
        life.agent(Command::SetTempo { bpm: 170.0 });
        life.s.undo(&Actor::human(), Source::Ui);
    }
    let a = life.profile().agents[0].clone();
    assert_eq!((a.fates.undone, a.fates.kept), (10, 0));
    // ...then the agent learns, and its edits stay.
    for day in 90..100 {
        life.session(day);
        life.agent(Command::SetTempo { bpm: 122.0 });
    }
    let a = life.profile().agents[0].clone();
    assert_eq!((a.fates.undone, a.fates.kept), (10, 10));
    assert!((a.acceptance - 0.5).abs() < 1e-9);
    assert!(a.recent_acceptance > 0.85, "{}", a.recent_acceptance);
}

#[test]
fn learning_bit_by_bit_gives_the_profile_of_the_whole_log() {
    let mut life = Life::new();
    let mut b = TasteBuilder::default();
    for day in 0..15 {
        let t = life.session(day * 3);
        let bpm = 110.0 + 10.0 * life.noise();
        life.human(Command::SetTempo { bpm });
        let fx = life.agent(add_fx(
            t,
            if day % 2 == 0 {
                "fx.delay"
            } else {
                "fx.reverb"
            },
        ))[0];
        if day % 3 == 0 {
            life.human(Command::RemoveDevice { device: fx });
        }
        // The builder catches up after every session, as the MCP server's does between calls.
        b.catch_up(&life.entries());
        assert_eq!(b.profile(), life.profile(), "after session {day}");
    }
}
