//! The channel strip's mono sum (see [`studio_core::Bus::mono`]), after the width and before
//! the pan; on the master, after its effects: the whole mix in mono.

/// Sums the block to mono in place when `mono` is set. Does not allocate.
pub fn apply_mono(mono: bool, left: &mut [f32], right: &mut [f32]) {
    if !mono {
        return;
    }
    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
        let m = 0.5 * (*l + *r);
        *l = m;
        *r = m;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_sums_and_off_passes_through() {
        let (mut l, mut r) = ([1.0, 0.4], [0.0, -0.4]);
        apply_mono(false, &mut l, &mut r);
        assert_eq!((l, r), ([1.0, 0.4], [0.0, -0.4]));
        apply_mono(true, &mut l, &mut r);
        // A side that cancels in mono stays cancelled: what a mono check is for.
        assert_eq!((l, r), ([0.5, 0.0], [0.5, 0.0]));
    }

    #[test]
    fn master_mono_folds_a_hard_panned_track_to_both_sides() {
        use studio_core::{Actor, Command, NoteSpec, Project, Session, Source, TrackKind};
        let me = Actor::agent("test");
        let mut s = Session::new(Project::default());
        fn exec(s: &mut Session, me: &Actor, c: Command) -> Vec<studio_core::Id> {
            s.execute(me, Source::Api, c).unwrap().created
        }
        macro_rules! run {
            ($c:expr) => {
                exec(&mut s, &me, $c)
            };
        }
        let t = run!(Command::AddTrack {
            name: "A".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        })[0];
        run!(Command::SetInstrument {
            track: t,
            kind: "synth.basic".into(),
            name: None,
        });
        let c = run!(Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 1.0,
            name: None,
        })[0];
        run!(Command::AddNotes {
            clip: c,
            notes: vec![NoteSpec {
                pitch: 60,
                start: 0.0,
                length: 1.0,
                velocity: 0.8,
            }],
        });
        run!(Command::SetTrackPan {
            track: t,
            pan: -1.0,
        });
        let peak = |x: &[f32]| x.iter().fold(0f32, |m, v| m.max(v.abs()));
        let wide = crate::render(s.project(), 48_000, 0.0, Some(0.25));
        assert!(peak(&wide.right) < 1e-3 * peak(&wide.left));
        run!(Command::SetChannelMono {
            track: None,
            mono: true,
        });
        let mono = crate::render(s.project(), 48_000, 0.0, Some(0.25));
        assert!(peak(&mono.left) > 0.01);
        assert_eq!(mono.left, mono.right);
    }
}
