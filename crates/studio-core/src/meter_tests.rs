//! Meter changes: the commands, their undo, bar arithmetic through them, and time edits.

use crate::*;

fn run(s: &mut Session, c: Command) -> Result<Outcome, CommandError> {
    s.execute(&Actor::human(), Source::Ui, c)
}

fn meter(beat: Beats, numerator: u8, denominator: u8) -> Command {
    Command::AddMeterChange {
        beat,
        numerator,
        denominator,
    }
}

#[test]
fn meter_changes_add_replace_remove_and_undo() {
    let mut s = Session::new(Project::default());
    run(&mut s, meter(8.0, 7, 8)).unwrap();
    run(&mut s, meter(4.0, 3, 4)).unwrap();
    // Replacing the change at a beat keeps one there.
    run(&mut s, meter(8.0, 5, 4)).unwrap();
    let got: Vec<_> = s
        .project()
        .meter_changes
        .iter()
        .map(|c| (c.beat, c.numerator, c.denominator))
        .collect();
    assert_eq!(got, vec![(4.0, 3, 4), (8.0, 5, 4)]);
    assert_eq!(s.project().meter_at(0.0), (4, 4));
    assert_eq!(s.project().meter_at(5.0), (3, 4));
    assert_eq!(s.project().meter_at(100.0), (5, 4));
    // Bad ones are refused and change nothing.
    assert!(run(&mut s, meter(0.0, 3, 4)).is_err());
    assert!(run(&mut s, meter(2.0, 0, 4)).is_err());
    assert!(run(&mut s, meter(2.0, 3, 5)).is_err());
    assert!(run(&mut s, Command::RemoveMeterChange { beat: 6.0 }).is_err());
    run(&mut s, Command::RemoveMeterChange { beat: 4.0 }).unwrap();
    assert_eq!(s.project().meter_changes.len(), 1);
    s.undo(&Actor::human(), Source::Ui);
    assert_eq!(s.project().meter_changes.len(), 2);
    // The JSON leaves the field out when empty, so old projects load as they were.
    let v = serde_json::to_value(Project::default()).unwrap();
    assert!(v.get("meter_changes").is_none());
}

#[test]
fn bars_count_through_the_meter_changes() {
    let mut p = Project::default();
    // Two bars of 4/4, then 7/8 (3.5 beats a bar) from beat 8, then 3/4 from beat 15.
    apply(&mut p, &meter(8.0, 7, 8)).unwrap();
    apply(&mut p, &meter(15.0, 3, 4)).unwrap();
    assert_eq!(p.bar_start(1), 0.0);
    assert_eq!(p.bar_start(3), 8.0);
    assert_eq!(p.bar_start(4), 11.5);
    assert_eq!(p.bar_start(5), 15.0);
    assert_eq!(p.bar_start(6), 18.0);
    assert_eq!(p.bar_at(0.0), (1, 0.0));
    assert_eq!(p.bar_at(9.0), (3, 1.0));
    assert_eq!(p.bar_at(18.5), (6, 0.5));
    // A change inside a bar cuts it short and starts a new bar there.
    let mut q = Project::default();
    apply(&mut q, &meter(6.0, 3, 4)).unwrap();
    assert_eq!(q.bar_start(2), 4.0);
    assert_eq!(q.bar_start(3), 6.0);
    assert_eq!(q.bar_at(6.5), (3, 0.5));
}

#[test]
fn time_edits_move_the_meter_changes() {
    let mut p = Project::default();
    apply(&mut p, &meter(8.0, 3, 4)).unwrap();
    apply(&mut p, &meter(16.0, 6, 8)).unwrap();
    apply(
        &mut p,
        &Command::InsertTime {
            at: 4.0,
            length: 4.0,
        },
    )
    .unwrap();
    let beats: Vec<_> = p.meter_changes.iter().map(|c| c.beat).collect();
    assert_eq!(beats, vec![12.0, 20.0]);
    apply(
        &mut p,
        &Command::RemoveTime {
            start: 10.0,
            end: 14.0,
        },
    )
    .unwrap();
    let beats: Vec<_> = p.meter_changes.iter().map(|c| c.beat).collect();
    assert_eq!(beats, vec![10.0, 16.0]);
    // The 3/4 that was set inside the cut still governs the bars after it.
    assert_eq!(p.meter_at(9.0), (4, 4));
    assert_eq!(p.meter_at(10.0), (3, 4));
    assert_eq!(p.meter_at(16.0), (6, 8));
}

#[test]
fn the_song_ends_at_the_end_of_the_bar_that_holds_the_last_clip() {
    let mut p = Project::default();
    assert_eq!(p.song_end_beats(), 0.0, "an empty arrangement has no end");
    let clip = |end: f64| Clip {
        id: 1,
        track: 1,
        name: String::new(),
        start: 0.0,
        length: end,
        content: ClipContent::Midi { notes: Vec::new() },
        takes: Vec::new(),
        active_take: None,
        link: None,
        controllers: Vec::new(),
        envelopes: Vec::new(),
    };
    p.clips = vec![clip(4.0)];
    assert_eq!(
        p.song_end_beats(),
        4.0,
        "a clip ending on a bar line ends there"
    );
    p.clips = vec![clip(4.5)];
    assert_eq!(p.song_end_beats(), 8.0);
    // Through meter changes: 4/4, then 7/8 (3.5 beats a bar) from beat 8.
    apply(&mut p, &meter(8.0, 7, 8)).unwrap();
    p.clips = vec![clip(9.0)];
    assert_eq!(p.song_end_beats(), 11.5);
    p.clips = vec![clip(11.5)];
    assert_eq!(p.song_end_beats(), 11.5);
    // A change inside the last bar cuts it short.
    let mut q = Project::default();
    apply(&mut q, &meter(6.0, 3, 4)).unwrap();
    q.clips = vec![clip(5.0)];
    assert_eq!(q.song_end_beats(), 6.0);
}
