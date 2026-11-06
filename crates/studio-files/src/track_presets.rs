//! Track presets (`<data>/presets/tracks/<name>.json`): a whole track to add again in any
//! project — its kind, colour, instrument and effect chain (as a [`ChainPreset`]), fader, pan and
//! sends (to returns by name), and with `keep_clips` its clips too (a track template: "my drum
//! bus with its groove"). Adding one goes through `studio_core::Command`s that
//! [`track_commands`] builds, so it is one undoable step like any other edit.

use crate::presets::{
    chain_commands, chain_of, clean_tags, delete, find, read_all, save, ChainPreset, Entry,
};
use crate::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use studio_core::{apply, Beats, Clip, ClipContent, Command, Id, NoteSpec, Project, TrackKind};

/// A send of the saved track, to a return track found again by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SendSnapshot {
    pub target: String,
    pub level_db: f32,
    #[serde(default)]
    pub pre_fader: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackPreset {
    pub name: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub category: String,
    pub kind: TrackKind,
    /// The name the added track gets.
    pub track_name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub volume_db: f32,
    #[serde(default)]
    pub pan: f32,
    pub chain: ChainPreset,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<SendSnapshot>,
    /// The track's clips, starting from beat 0 (the first clip's start is taken off).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub modified: u64,
}

impl Entry for TrackPreset {
    fn name(&self) -> &str {
        &self.name
    }
    fn set_name(&mut self, name: String) {
        self.name = name;
    }
    fn stamp(&mut self, created: u64, modified: u64) {
        self.created = created;
        self.modified = modified;
    }
    fn created(&self) -> u64 {
        self.created
    }
}

/// A track preset of `track` as it is now; its clips only with `keep_clips`.
pub fn track_preset_of(
    project: &Project,
    track: Id,
    name: &str,
    tags: &[String],
    category: &str,
    keep_clips: bool,
) -> std::result::Result<TrackPreset, String> {
    let t = project
        .track(track)
        .ok_or_else(|| format!("no track {track}"))?;
    if matches!(t.kind, TrackKind::Group) {
        return Err(format!(
            "{:?} is a group: save the tracks in it one by one",
            t.name
        ));
    }
    let sends = t
        .sends
        .iter()
        .filter_map(|s| {
            Some(SendSnapshot {
                target: project.track(s.target)?.name.clone(),
                level_db: s.level_db,
                pre_fader: s.pre_fader,
            })
        })
        .collect();
    let mut clips: Vec<Clip> = if keep_clips {
        project
            .clips
            .iter()
            .filter(|c| c.track == track)
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    let first = clips.first().map_or(0.0, |c| c.start);
    for c in &mut clips {
        c.start -= first;
        c.takes.clear();
        c.active_take = None;
        c.link = None;
    }
    Ok(TrackPreset {
        name: name.into(),
        tags: clean_tags(tags),
        category: category.trim().into(),
        kind: t.kind,
        track_name: t.name.clone(),
        color: t.color.clone(),
        volume_db: t.bus.volume_db,
        pan: t.bus.pan,
        chain: chain_of(t, name, tags, category),
        sends,
        clips,
        created: 0,
        modified: 0,
    })
}

/// The commands that add `preset` as a new track at `index` (`None`: last), its clips from
/// beat `at`. Sends go to the project's return tracks of the same names (others are left out).
/// Returns the commands and the new track's id.
pub fn track_commands(
    project: &Project,
    preset: &TrackPreset,
    index: Option<usize>,
    at: Beats,
) -> std::result::Result<(Vec<Command>, Id), String> {
    let mut scratch = project.clone();
    let mut out = Vec::new();
    let mut run = |scratch: &mut Project, c: Command| -> std::result::Result<Vec<Id>, String> {
        let o = apply(scratch, &c).map_err(|e| e.to_string())?;
        out.push(c);
        Ok(o.created)
    };
    let track = run(
        &mut scratch,
        Command::AddTrack {
            name: preset.track_name.clone(),
            kind: preset.kind,
            color: (!preset.color.is_empty()).then(|| preset.color.clone()),
            index,
        },
    )?[0];
    let has_chain = preset.chain.instrument.is_some() || !preset.chain.effects.is_empty();
    if has_chain {
        for c in chain_commands(&scratch, track, &preset.chain)? {
            run(&mut scratch, c)?;
        }
    }
    if preset.volume_db != 0.0 {
        run(
            &mut scratch,
            Command::SetTrackVolume {
                track,
                volume_db: preset.volume_db,
            },
        )?;
    }
    if preset.pan != 0.0 {
        run(
            &mut scratch,
            Command::SetTrackPan {
                track,
                pan: preset.pan,
            },
        )?;
    }
    for s in &preset.sends {
        let target = scratch
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Return && t.name.eq_ignore_ascii_case(&s.target))
            .map(|t| t.id);
        if let Some(target) = target {
            run(
                &mut scratch,
                Command::SetSend {
                    track,
                    target,
                    level_db: s.level_db,
                    pre_fader: s.pre_fader,
                },
            )?;
        }
    }
    for c in &preset.clips {
        let start = at + c.start;
        match &c.content {
            ClipContent::Midi { notes } => {
                let clip = run(
                    &mut scratch,
                    Command::AddMidiClip {
                        track,
                        start,
                        length: c.length,
                        name: Some(c.name.clone()),
                    },
                )?[0];
                let notes = notes
                    .iter()
                    .map(|n| NoteSpec {
                        pitch: n.pitch,
                        start: n.start,
                        length: n.length,
                        velocity: n.velocity,
                    })
                    .collect();
                run(&mut scratch, Command::SetNotes { clip, notes })?;
            }
            ClipContent::Audio {
                source,
                offset_seconds,
                gain_db,
                fade_in_beats,
                fade_out_beats,
                ..
            } => {
                let clip = run(
                    &mut scratch,
                    Command::AddAudioClip {
                        track,
                        start,
                        length: c.length,
                        source: source.clone(),
                        name: Some(c.name.clone()),
                    },
                )?[0];
                run(
                    &mut scratch,
                    Command::SetAudioClip {
                        clip,
                        offset_seconds: Some(*offset_seconds),
                        gain_db: Some(*gain_db),
                        fade_in_beats: Some(*fade_in_beats),
                        fade_out_beats: Some(*fade_out_beats),
                    },
                )?;
            }
        }
    }
    Ok((out, track))
}

/// The user's track presets, under the data dir.
pub struct TrackPresetStore {
    dir: PathBuf,
}

impl TrackPresetStore {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join("presets").join("tracks"),
        }
    }

    /// Every track preset, by name.
    pub fn list(&self) -> Vec<TrackPreset> {
        let mut v: Vec<TrackPreset> = read_all(&self.dir).into_iter().map(|(_, t)| t).collect();
        v.sort_by_key(|t| t.name.to_lowercase());
        v
    }

    pub fn get(&self, name: &str) -> Option<TrackPreset> {
        find::<TrackPreset>(&self.dir, name).map(|(_, t)| t)
    }

    /// Saves `preset`; an existing name is refused unless `overwrite`.
    pub fn save(&self, mut preset: TrackPreset, overwrite: bool) -> Result<TrackPreset> {
        preset.tags = clean_tags(&preset.tags);
        preset.category = preset.category.trim().to_string();
        preset.chain.name = preset.name.clone();
        save(&self.dir, preset, overwrite)
    }

    pub fn delete(&self, name: &str) -> Result<()> {
        delete::<TrackPreset>(&self.dir, name).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, Session, Source};

    fn run(s: &mut Session, c: Command) -> Vec<Id> {
        s.execute(&Actor::human(), Source::Ui, c).unwrap().created
    }

    /// A bass track with a synth, an effect, a fader, a send to "Space" and a two-note clip at bar 3.
    fn project() -> (Session, Id) {
        let mut s = Session::new(Project::default());
        let space = run(
            &mut s,
            Command::AddTrack {
                name: "Space".into(),
                kind: TrackKind::Return,
                color: None,
                index: None,
            },
        )[0];
        let bass = run(
            &mut s,
            Command::AddTrack {
                name: "Bass".into(),
                kind: TrackKind::Instrument,
                color: Some("#d0563b".into()),
                index: None,
            },
        )[0];
        let synth = run(
            &mut s,
            Command::SetInstrument {
                track: bass,
                kind: "synth.basic".into(),
                name: None,
            },
        )[0];
        run(
            &mut s,
            Command::SetParam {
                device: synth,
                param: "cutoff".into(),
                value: 800.0,
            },
        );
        run(
            &mut s,
            Command::AddEffect {
                track: Some(bass),
                kind: "fx.bitcrush".into(),
                name: None,
                index: None,
            },
        );
        run(
            &mut s,
            Command::SetTrackVolume {
                track: bass,
                volume_db: -6.0,
            },
        );
        run(
            &mut s,
            Command::SetTrackPan {
                track: bass,
                pan: -0.25,
            },
        );
        run(
            &mut s,
            Command::SetSend {
                track: bass,
                target: space,
                level_db: -12.0,
                pre_fader: false,
            },
        );
        let clip = run(
            &mut s,
            Command::AddMidiClip {
                track: bass,
                start: 8.0,
                length: 4.0,
                name: Some("Line".into()),
            },
        )[0];
        run(
            &mut s,
            Command::SetNotes {
                clip,
                notes: vec![
                    NoteSpec {
                        pitch: 36,
                        start: 0.0,
                        length: 1.0,
                        velocity: 0.9,
                    },
                    NoteSpec {
                        pitch: 43,
                        start: 2.0,
                        length: 1.0,
                        velocity: 0.7,
                    },
                ],
            },
        );
        (s, bass)
    }

    #[test]
    fn a_saved_track_comes_back_with_its_chain_mixer_sends_and_clips_in_one_undo() {
        let (mut s, bass) = project();
        let dir = std::env::temp_dir().join(format!("nervess-trackpre-{}", std::process::id()));
        let store = TrackPresetStore::new(&dir);
        let preset = track_preset_of(
            s.project(),
            bass,
            "Dub Bass",
            &["bass".into()],
            "Bass",
            true,
        )
        .unwrap();
        assert_eq!(
            preset.clips[0].start, 0.0,
            "clips start from the preset's beat 0"
        );
        store.save(preset, false).unwrap();
        assert!(
            store.save(store.get("dub bass").unwrap(), false).is_err(),
            "names are unique"
        );
        let loaded = store.get("Dub Bass").unwrap();

        let before = s.project().clone();
        let (cmds, track) = track_commands(s.project(), &loaded, None, 16.0).unwrap();
        s.execute_batch(&Actor::human(), Source::Ui, cmds).unwrap();
        let p = s.project();
        let t = p.track(track).unwrap();
        let src = before.track(bass).unwrap();
        assert_eq!((t.name.as_str(), t.color.as_str()), ("Bass", "#d0563b"));
        assert_eq!((t.bus.volume_db, t.bus.pan), (-6.0, -0.25));
        let inst = t.instrument.as_ref().unwrap();
        assert_eq!(inst.kind, "synth.basic");
        assert_eq!(
            inst.params.get("cutoff"),
            src.instrument.as_ref().unwrap().params.get("cutoff")
        );
        assert_eq!(t.bus.effects.len(), 1);
        assert_eq!(t.sends.len(), 1);
        assert_eq!(p.track(t.sends[0].target).unwrap().name, "Space");
        let clip = p.clips.iter().find(|c| c.track == track).unwrap();
        assert_eq!((clip.start, clip.name.as_str()), (16.0, "Line"));
        match &clip.content {
            ClipContent::Midi { notes } => {
                assert_eq!(notes.iter().map(|n| n.pitch).collect::<Vec<_>>(), [36, 43])
            }
            _ => panic!("expected MIDI"),
        }
        assert!(s.undo(&Actor::human(), Source::Ui));
        assert_eq!(s.project(), &before, "one undo step takes it all back");

        // Without its clips, and into a project with no return to send to.
        let bare = track_preset_of(&before, bass, "Bass sound", &[], "", false).unwrap();
        let empty = Project::default();
        let (cmds, track) = track_commands(&empty, &bare, Some(0), 0.0).unwrap();
        let mut p = empty.clone();
        for c in &cmds {
            apply(&mut p, c).unwrap();
        }
        assert!(p.clips.is_empty());
        assert!(p.track(track).unwrap().sends.is_empty());
        store.delete("Dub Bass").unwrap();
        assert!(store.list().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn group_tracks_are_not_saved() {
        let (mut s, bass) = project();
        let g = run(
            &mut s,
            Command::GroupTracks {
                tracks: vec![bass],
                name: None,
            },
        )[0];
        assert!(track_preset_of(s.project(), g, "G", &[], "", false).is_err());
    }
}
