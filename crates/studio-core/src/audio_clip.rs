//! Non-destructive audio clip properties: fade curves, reverse, normalize, DC removal and a
//! clip gain envelope. The sample file is never touched; the engine applies these as it plays.
//!
//! Positions inside a clip's audio are in *content seconds*: `offset_seconds + time into the
//! clip`. For a clip that is not reversed that is simply the position in the file. A reversed
//! clip plays the file backwards around `reverse_anchor`: content second `q` plays file second
//! `reverse_anchor - q`. Trims, splits and slips move `offset_seconds` the same way whether or
//! not the clip is reversed, so they keep working on reversed audio.

use crate::command::CommandError;
use crate::model::{Clip, ClipContent, Id, Project};
use serde::{Deserialize, Serialize};

/// The shape of a fade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeCurve {
    #[default]
    Linear,
    /// Constant power: the right choice for a crossfade between unrelated material.
    EqualPower,
    /// Starts slow and rises late (x²).
    Exponential,
    /// Rises fast and settles (1 − (1 − x)²).
    Logarithmic,
    /// Slow at both ends, a smooth S (raised cosine).
    SCurve,
}

impl FadeCurve {
    pub const ALL: [FadeCurve; 5] = [
        FadeCurve::Linear,
        FadeCurve::EqualPower,
        FadeCurve::Exponential,
        FadeCurve::Logarithmic,
        FadeCurve::SCurve,
    ];

    /// The gain of a fade-in `x` (0..1) of the way through it; a fade-out at the same point
    /// plays `gain(1 - x)`. Always 0 at 0, 1 at 1, and never outside 0..1.
    #[inline]
    pub fn gain(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            FadeCurve::Linear => x,
            FadeCurve::EqualPower => (x * std::f32::consts::FRAC_PI_2).sin(),
            FadeCurve::Exponential => x * x,
            FadeCurve::Logarithmic => 1.0 - (1.0 - x) * (1.0 - x),
            FadeCurve::SCurve => 0.5 - 0.5 * (x * std::f32::consts::PI).cos(),
        }
    }
}

/// One point of a clip's gain envelope.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GainPoint {
    /// Content seconds (see the module docs): the point stays with the audio it was put on
    /// when the clip is trimmed, split or slipped.
    pub seconds: f64,
    pub db: f32,
}

/// What a clip's normalize measures and brings to its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NormalizeMode {
    /// The loudest sample to `normalize_peak_db`.
    #[default]
    Peak,
    /// The RMS level (dBFS) to `normalize_loudness_db`, the peak kept under `normalize_peak_db`.
    Rms,
    /// The integrated loudness (LUFS, EBU R128) to `normalize_loudness_db`, the peak kept under
    /// `normalize_peak_db`.
    Lufs,
}

fn default_loudness_db() -> f32 {
    -18.0
}

/// What an audio clip does to its sample on the way out, beyond offset, gain and fade lengths.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioClipProps {
    #[serde(default)]
    pub fade_in_curve: FadeCurve,
    #[serde(default)]
    pub fade_out_curve: FadeCurve,
    /// Plays the audio backwards (see the module docs for `reverse_anchor`).
    #[serde(default)]
    pub reversed: bool,
    #[serde(default)]
    pub reverse_anchor: f64,
    /// Scales the clip so its loudest sample peaks at `normalize_peak_db`.
    #[serde(default)]
    pub normalize: bool,
    #[serde(default)]
    pub normalize_peak_db: f32,
    #[serde(default)]
    pub normalize_mode: NormalizeMode,
    /// The RMS (dBFS) or LUFS target of the loudness modes.
    #[serde(default = "default_loudness_db")]
    pub normalize_loudness_db: f32,
    /// Takes out the clip's DC offset (the mean of its audio, per channel).
    #[serde(default)]
    pub remove_dc: bool,
    /// Gain over time, linear between points, held before the first and after the last.
    /// Empty means flat (0 dB). Sorted by `seconds`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gain_envelope: Vec<GainPoint>,
}

impl Default for AudioClipProps {
    fn default() -> Self {
        Self {
            fade_in_curve: FadeCurve::Linear,
            fade_out_curve: FadeCurve::Linear,
            reversed: false,
            reverse_anchor: 0.0,
            normalize: false,
            normalize_peak_db: 0.0,
            normalize_mode: NormalizeMode::Peak,
            normalize_loudness_db: default_loudness_db(),
            remove_dc: false,
            gain_envelope: Vec::new(),
        }
    }
}

impl AudioClipProps {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The file second that content second `q` plays.
    #[inline]
    pub fn file_seconds(&self, q: f64) -> f64 {
        if self.reversed {
            self.reverse_anchor - q
        } else {
            q
        }
    }

    /// The envelope's gain in dB at content second `q` (0 when there is no envelope).
    pub fn envelope_db(&self, q: f64) -> f32 {
        let e = &self.gain_envelope;
        let Some(first) = e.first() else {
            return 0.0;
        };
        if q <= first.seconds {
            return first.db;
        }
        for w in e.windows(2) {
            if q <= w[1].seconds {
                let span = w[1].seconds - w[0].seconds;
                let t = if span > 0.0 {
                    ((q - w[0].seconds) / span) as f32
                } else {
                    1.0
                };
                return w[0].db + (w[1].db - w[0].db) * t;
            }
        }
        e[e.len() - 1].db
    }
}

/// The changes of [`crate::Command::SetAudioClipProps`]; `None` leaves a property as it is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AudioClipPropsChange {
    #[serde(default)]
    pub fade_in_curve: Option<FadeCurve>,
    #[serde(default)]
    pub fade_out_curve: Option<FadeCurve>,
    #[serde(default)]
    pub reversed: Option<bool>,
    /// With `reversed: true`, sets the anchor as given (a pasted copy plays what the original
    /// did); left out, reversing keeps the same audio under the clip.
    #[serde(default)]
    pub reverse_anchor: Option<f64>,
    #[serde(default)]
    pub normalize: Option<bool>,
    #[serde(default)]
    pub normalize_peak_db: Option<f32>,
    #[serde(default)]
    pub normalize_mode: Option<NormalizeMode>,
    #[serde(default)]
    pub normalize_loudness_db: Option<f32>,
    #[serde(default)]
    pub remove_dc: Option<bool>,
}

fn audio_clip(p: &mut Project, id: Id) -> Result<&mut Clip, CommandError> {
    let c = p
        .clips
        .iter_mut()
        .find(|c| c.id == id)
        .ok_or(CommandError::NoClip(id))?;
    match c.content {
        ClipContent::Audio { .. } => Ok(c),
        ClipContent::Midi { .. } => Err(CommandError::Invalid("not an audio clip".into())),
    }
}

/// The clip's length in seconds through the tempo map.
fn clip_seconds(p: &Project, c: &Clip) -> f64 {
    p.beats_to_seconds(c.start + c.length) - p.beats_to_seconds(c.start)
}

pub(crate) fn set_props(
    p: &mut Project,
    clip: Id,
    change: &AudioClipPropsChange,
) -> Result<(), CommandError> {
    if let Some(db) = change.normalize_loudness_db {
        if !db.is_finite() {
            return Err(CommandError::Invalid(
                "normalize_loudness_db must be finite".into(),
            ));
        }
    }
    if let Some(db) = change.normalize_peak_db {
        if !db.is_finite() {
            return Err(CommandError::Invalid(
                "normalize_peak_db must be finite".into(),
            ));
        }
    }
    if let Some(a) = change.reverse_anchor {
        if !a.is_finite() {
            return Err(CommandError::Invalid(
                "reverse_anchor must be finite".into(),
            ));
        }
    }
    let seconds = {
        let c = audio_clip(p, clip)?;
        let c = c.clone();
        clip_seconds(p, &c)
    };
    let c = audio_clip(p, clip)?;
    let ClipContent::Audio {
        offset_seconds,
        props,
        ..
    } = &mut c.content
    else {
        unreachable!()
    };
    if let Some(v) = change.fade_in_curve {
        props.fade_in_curve = v;
    }
    if let Some(v) = change.fade_out_curve {
        props.fade_out_curve = v;
    }
    if let Some(v) = change.normalize {
        props.normalize = v;
    }
    if let Some(v) = change.normalize_peak_db {
        props.normalize_peak_db = v.clamp(-60.0, 0.0);
    }
    if let Some(v) = change.normalize_mode {
        props.normalize_mode = v;
    }
    if let Some(v) = change.normalize_loudness_db {
        props.normalize_loudness_db = v.clamp(-60.0, 0.0);
    }
    if let Some(v) = change.remove_dc {
        props.remove_dc = v;
    }
    if let Some(rev) = change.reversed {
        if rev != props.reversed {
            if rev {
                // The audio under the clip stays the same, played backwards: the clip's
                // window [o, o + len] maps onto itself. A clip placed so far out that its
                // end is not a finite time has no such window: refuse rather than store NaN.
                let anchor = 2.0 * *offset_seconds + seconds;
                if !anchor.is_finite() {
                    return Err(CommandError::Invalid(
                        "this clip is too far along the timeline to reverse".into(),
                    ));
                }
                props.reverse_anchor = anchor;
            } else {
                // Back to the file's own direction, over the same audio.
                *offset_seconds = (props.reverse_anchor - *offset_seconds - seconds).max(0.0);
            }
            // Envelope points stay on the audio they were put on.
            let anchor = props.reverse_anchor;
            for pt in &mut props.gain_envelope {
                pt.seconds = anchor - pt.seconds;
            }
            props.gain_envelope.reverse();
            props.reversed = rev;
        }
        if let (true, Some(a)) = (rev, change.reverse_anchor) {
            props.reverse_anchor = a;
        }
    }
    Ok(())
}

pub(crate) fn set_gain_envelope(
    p: &mut Project,
    clip: Id,
    points: &[GainPoint],
) -> Result<(), CommandError> {
    let mut pts = points.to_vec();
    for pt in &mut pts {
        if !(pt.seconds.is_finite() && pt.db.is_finite()) {
            return Err(CommandError::Invalid(
                "gain envelope points must be finite".into(),
            ));
        }
        pt.db = pt.db.clamp(-144.0, 24.0);
    }
    pts.sort_by(|a, b| a.seconds.total_cmp(&b.seconds));
    let c = audio_clip(p, clip)?;
    let ClipContent::Audio { props, .. } = &mut c.content else {
        unreachable!()
    };
    props.gain_envelope = pts;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_run_from_silence_to_full_and_stay_in_range() {
        for c in FadeCurve::ALL {
            assert_eq!(c.gain(0.0), 0.0, "{c:?}");
            assert!((c.gain(1.0) - 1.0).abs() < 1e-6, "{c:?}");
            let mut last = 0.0;
            for i in 0..=100 {
                let g = c.gain(i as f32 / 100.0);
                assert!((0.0..=1.0 + 1e-6).contains(&g));
                assert!(g >= last - 1e-6, "{c:?} rises");
                last = g;
            }
        }
        // Equal power: the two halves of a crossfade sum to constant power.
        let c = FadeCurve::EqualPower;
        for i in 0..=10 {
            let x = i as f32 / 10.0;
            let pw = c.gain(x).powi(2) + c.gain(1.0 - x).powi(2);
            assert!((pw - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn envelope_interpolates_and_holds() {
        let props = AudioClipProps {
            gain_envelope: vec![
                GainPoint {
                    seconds: 1.0,
                    db: 0.0,
                },
                GainPoint {
                    seconds: 2.0,
                    db: -12.0,
                },
            ],
            ..Default::default()
        };
        assert_eq!(props.envelope_db(0.0), 0.0);
        assert_eq!(props.envelope_db(1.5), -6.0);
        assert_eq!(props.envelope_db(9.0), -12.0);
        assert_eq!(AudioClipProps::default().envelope_db(3.0), 0.0);
    }

    use crate::{Actor, Command, Session, Source, TrackKind};

    fn audio_session() -> (Session, Id) {
        let mut s = Session::new(Project::default());
        let me = Actor::human();
        let t = s
            .execute(
                &me,
                Source::Ui,
                Command::AddTrack {
                    name: "Vox".into(),
                    kind: TrackKind::Audio,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        // 4 beats at 120 bpm: 2 seconds, playing the file from 1 s.
        let c = s
            .execute(
                &me,
                Source::Ui,
                Command::AddAudioClip {
                    track: t,
                    start: 0.0,
                    length: 4.0,
                    source: "vox.wav".into(),
                    name: None,
                },
            )
            .unwrap()
            .created[0];
        s.execute(
            &me,
            Source::Ui,
            Command::SetAudioClip {
                clip: c,
                offset_seconds: Some(1.0),
                gain_db: None,
                fade_in_beats: None,
                fade_out_beats: None,
            },
        )
        .unwrap();
        (s, c)
    }

    fn props(s: &Session, c: Id) -> (f64, AudioClipProps) {
        match &s.project().clip(c).unwrap().content {
            ClipContent::Audio {
                offset_seconds,
                props,
                ..
            } => (*offset_seconds, props.clone()),
            _ => panic!(),
        }
    }

    #[test]
    fn reverse_keeps_the_audio_under_the_clip_and_undoes() {
        let (mut s, c) = audio_session();
        let me = Actor::human();
        s.execute(
            &me,
            Source::Ui,
            Command::SetClipGainEnvelope {
                clip: c,
                points: vec![
                    GainPoint {
                        seconds: 2.5,
                        db: -6.0,
                    },
                    GainPoint {
                        seconds: 1.0,
                        db: 0.0,
                    },
                ],
            },
        )
        .unwrap();
        let (_, before) = props(&s, c);
        assert_eq!(before.gain_envelope[0].seconds, 1.0, "sorted");
        let reverse = |on| Command::SetAudioClipProps {
            clip: c,
            change: AudioClipPropsChange {
                reversed: Some(on),
                fade_in_curve: Some(FadeCurve::SCurve),
                ..Default::default()
            },
        };
        s.execute(&me, Source::Ui, reverse(true)).unwrap();
        let (o, p) = props(&s, c);
        assert!(p.reversed);
        assert_eq!(p.fade_in_curve, FadeCurve::SCurve);
        // The clip's start now plays the window's end (file 3 s), its end the window's start.
        assert!((p.file_seconds(o) - 3.0).abs() < 1e-9);
        assert!((p.file_seconds(o + 2.0) - 1.0).abs() < 1e-9);
        // The -6 dB point was on file second 2.5; it still is.
        let pt = p.gain_envelope.iter().find(|g| g.db == -6.0).unwrap();
        assert!((p.file_seconds(pt.seconds) - 2.5).abs() < 1e-9);
        // And back again: as it was.
        s.execute(&me, Source::Ui, reverse(false)).unwrap();
        let (o, p) = props(&s, c);
        assert!((o - 1.0).abs() < 1e-9);
        assert_eq!(p.gain_envelope, before.gain_envelope);
        assert!(s.undo(&me, Source::Ui) && s.undo(&me, Source::Ui));
        assert!(!props(&s, c).1.reversed);
        assert!(s.undo(&me, Source::Ui));
        assert!(props(&s, c).1.is_default());
    }

    #[test]
    fn a_split_reversed_clip_plays_the_same_audio() {
        let (mut s, c) = audio_session();
        let me = Actor::human();
        s.execute(
            &me,
            Source::Ui,
            Command::SetAudioClipProps {
                clip: c,
                change: AudioClipPropsChange {
                    reversed: Some(true),
                    normalize: Some(true),
                    ..Default::default()
                },
            },
        )
        .unwrap();
        let right = s
            .execute(&me, Source::Ui, Command::SplitClip { clip: c, at: 2.0 })
            .unwrap()
            .created[0];
        // Beat 2 is 1 s into the clip: before the split that played file second 2.
        let (o, p) = props(&s, right);
        assert!(p.reversed && p.normalize);
        assert!((p.file_seconds(o) - 2.0).abs() < 1e-9);
        // The two pieces join back into one take.
        s.execute(
            &me,
            Source::Ui,
            Command::JoinClips {
                clips: vec![c, right],
            },
        )
        .unwrap();
        assert_eq!(s.project().clip(c).unwrap().length, 4.0);
    }

    #[test]
    fn linked_copies_follow() {
        let (mut s, c) = audio_session();
        let me = Actor::human();
        let copy = s
            .execute(
                &me,
                Source::Ui,
                Command::DuplicateClip {
                    clip: c,
                    start: None,
                    track: None,
                },
            )
            .unwrap()
            .created[0];
        s.execute(
            &me,
            Source::Ui,
            Command::LinkClips {
                clips: vec![c, copy],
            },
        )
        .unwrap();
        s.execute(
            &me,
            Source::Ui,
            Command::SetAudioClipProps {
                clip: c,
                change: AudioClipPropsChange {
                    reversed: Some(true),
                    ..Default::default()
                },
            },
        )
        .unwrap();
        s.execute(
            &me,
            Source::Ui,
            Command::SetClipGainEnvelope {
                clip: c,
                points: vec![GainPoint {
                    seconds: 1.5,
                    db: -3.0,
                }],
            },
        )
        .unwrap();
        assert_eq!(props(&s, copy), props(&s, c));
        assert!(props(&s, copy).1.reversed);
    }

    #[test]
    fn bad_values_are_refused() {
        let (mut s, c) = audio_session();
        let me = Actor::human();
        assert!(s
            .execute(
                &me,
                Source::Ui,
                Command::SetClipGainEnvelope {
                    clip: c,
                    points: vec![GainPoint {
                        seconds: f64::NAN,
                        db: 0.0
                    }],
                },
            )
            .is_err());
        let json = serde_json::json!({
            "type": "set_audio_clip_props", "clip": c, "normalize": true, "normalize_peak_db": -1.0
        });
        let cmd: Command = serde_json::from_value(json).unwrap();
        s.execute(&me, Source::Ui, cmd).unwrap();
        let (_, p) = props(&s, c);
        assert!(p.normalize && p.normalize_peak_db == -1.0);
        assert_eq!(p.normalize_mode, NormalizeMode::Peak);
        let json = serde_json::json!({
            "type": "set_audio_clip_props", "clip": c, "normalize_mode": "lufs", "normalize_loudness_db": -99.0
        });
        s.execute(&me, Source::Ui, serde_json::from_value(json).unwrap())
            .unwrap();
        let (_, p) = props(&s, c);
        assert_eq!(p.normalize_mode, NormalizeMode::Lufs);
        assert_eq!(p.normalize_loudness_db, -60.0, "clamped");
    }

    #[test]
    fn props_from_before_the_loudness_modes_load_as_peak() {
        let old = serde_json::json!({ "normalize": true, "normalize_peak_db": -1.0 });
        let p: AudioClipProps = serde_json::from_value(old).unwrap();
        assert_eq!(p.normalize_mode, NormalizeMode::Peak);
        assert_eq!(p.normalize_loudness_db, -18.0);
        assert!(AudioClipProps::default().is_default());
    }
}
