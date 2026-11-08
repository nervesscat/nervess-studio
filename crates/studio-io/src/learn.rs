//! MIDI learn and controller mappings: a CC value becomes the command that moves its target.
//!
//! Ranges follow the UI's controls so a hardware knob and the on-screen one agree: logarithmic
//! for frequencies (and long time ranges), stepped for choices and toggles, the console fader
//! curve for volumes.

use studio_core::{Command, MappingTarget, MidiMapping, Project};
use studio_device::{DeviceInfo, ParamInfo, Unit};

/// Finds a device type's self-description by kind (`studio_engine::device_info` in the studio).
pub type DeviceLookup<'a> = &'a dyn Fn(&str) -> Option<&'static DeviceInfo>;

/// The command that arms a mapping of `cc` on `channel` to `target`: what MIDI learn produces.
pub fn learned(target: MappingTarget, channel: u8, cc: u8) -> Command {
    Command::AddMidiMapping {
        channel: Some(channel),
        cc,
        target,
        min: None,
        max: None,
    }
}

/// Whether `m` listens to `cc` on `channel`.
pub fn matches(m: &MidiMapping, channel: u8, cc: u8) -> bool {
    m.cc == cc && m.channel.is_none_or(|c| c == channel)
}

/// Whether the target is a switch (moved by a button press, not swept).
pub fn is_toggle(target: &MappingTarget, project: &Project, devices: DeviceLookup) -> bool {
    match target {
        MappingTarget::Bypass { .. }
        | MappingTarget::TrackMute { .. }
        | MappingTarget::TrackSolo { .. }
        | MappingTarget::TrackArmed { .. } => true,
        MappingTarget::Param { device, param } => {
            param_info(project, devices, *device, param).is_some_and(|p| p.unit == Unit::Toggle)
        }
        _ => false,
    }
}

fn param_info(
    project: &Project,
    devices: DeviceLookup,
    device: studio_core::Id,
    param: &str,
) -> Option<&'static ParamInfo> {
    let d = project.device(device)?;
    devices(&d.kind)?.params.iter().find(|p| p.id == param)
}

/// The console fader curve (as the UI's `faderToDb`): position 0..1 → dB, bottom = silence.
pub fn fader_to_db(pos: f32) -> f32 {
    const KNOTS: [(f32, f32); 8] = [
        (0.0, -90.0),
        (0.04, -60.0),
        (0.15, -40.0),
        (0.3, -24.0),
        (0.45, -12.0),
        (0.6, -6.0),
        (0.75, 0.0),
        (1.0, 6.0),
    ];
    if pos <= 0.0 {
        return -144.0;
    }
    for w in KNOTS.windows(2) {
        let ((p0, d0), (p1, d1)) = (w[0], w[1]);
        if pos <= p1 {
            return d0 + (pos - p0) / (p1 - p0) * (d1 - d0);
        }
    }
    6.0
}

/// Where a fader sits for `db`: the inverse of [`fader_to_db`] (silence is the bottom).
pub fn db_to_fader(db: f32) -> f32 {
    const KNOTS: [(f32, f32); 8] = [
        (0.0, -90.0),
        (0.04, -60.0),
        (0.15, -40.0),
        (0.3, -24.0),
        (0.45, -12.0),
        (0.6, -6.0),
        (0.75, 0.0),
        (1.0, 6.0),
    ];
    if db <= -90.0 {
        return 0.0;
    }
    for w in KNOTS.windows(2) {
        let ((p0, d0), (p1, d1)) = (w[0], w[1]);
        if db <= d1 {
            return p0 + (db - d0) / (d1 - d0) * (p1 - p0);
        }
    }
    1.0
}

fn is_log(p: &ParamInfo) -> bool {
    p.min > 0.0
        && p.max > p.min
        && (p.unit == Unit::Hz
            || (matches!(p.unit, Unit::Ms | Unit::Seconds) && p.max / p.min >= 100.0))
}

/// Where a parameter's knob sits for `value`, 0..1: the inverse of [`param_value`].
pub fn param_position(p: &ParamInfo, value: f32) -> f32 {
    let t = if is_log(p) {
        (value.max(p.min) / p.min).ln() / (p.max / p.min).ln()
    } else if p.max != p.min {
        (value - p.min) / (p.max - p.min)
    } else {
        0.0
    };
    t.clamp(0.0, 1.0)
}

/// 0..1 → a parameter's value, the way its knob maps it.
pub fn param_value(p: &ParamInfo, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let v = if is_log(p) {
        p.min * (p.max / p.min).powf(t)
    } else {
        p.min + t * (p.max - p.min)
    };
    let v = if matches!(p.unit, Unit::Choice | Unit::Toggle) {
        v.round()
    } else {
        v
    };
    v.clamp(p.min.min(p.max), p.max.max(p.min))
}

/// The command a controller value (0..127) sends through mapping `m`, or `None` when the target
/// is gone or already there. Toggles flip on a press (`pressed`); the caller decides what a press
/// is (a value crossing 64 upwards), so for toggles pass the value only on presses.
pub fn command_for(
    m: &MidiMapping,
    value: u8,
    project: &Project,
    devices: DeviceLookup,
) -> Option<Command> {
    let f = value.min(127) as f32 / 127.0;
    let t = m.min + (m.max - m.min) * f;
    let track = |id| project.track(id);
    let cmd = match &m.target {
        MappingTarget::Param { device, param } => {
            let info = param_info(project, devices, *device, param)?;
            let current = project.device(*device)?.params.get(param).copied();
            let value = if info.unit == Unit::Toggle {
                let on = current.unwrap_or(info.default) >= 0.5;
                if on {
                    info.min
                } else {
                    info.max
                }
            } else {
                param_value(info, t)
            };
            if current == Some(value) {
                return None;
            }
            Command::SetParam {
                device: *device,
                param: param.clone(),
                value,
            }
        }
        MappingTarget::Bypass { device } => Command::SetBypass {
            device: *device,
            bypass: !project.device(*device)?.bypass,
        },
        MappingTarget::TrackVolume { track: id } => {
            let volume_db = fader_to_db(t);
            if track(*id)?.bus.volume_db == volume_db {
                return None;
            }
            Command::SetTrackVolume {
                track: *id,
                volume_db,
            }
        }
        MappingTarget::TrackPan { track: id } => {
            let pan = (t * 2.0 - 1.0).clamp(-1.0, 1.0);
            // A centre detent: the middle of a knob's travel is exactly centre.
            let pan = if value == 64 || value == 63 { 0.0 } else { pan };
            if track(*id)?.bus.pan == pan {
                return None;
            }
            Command::SetTrackPan { track: *id, pan }
        }
        MappingTarget::TrackMute { track: id } => Command::SetTrackMute {
            track: *id,
            mute: !track(*id)?.mute,
        },
        MappingTarget::TrackSolo { track: id } => Command::SetTrackSolo {
            track: *id,
            solo: !track(*id)?.solo,
        },
        MappingTarget::TrackArmed { track: id } => Command::SetTrackArmed {
            track: *id,
            armed: !track(*id)?.armed,
        },
        MappingTarget::MasterVolume => {
            let volume_db = fader_to_db(t);
            if project.master.volume_db == volume_db {
                return None;
            }
            Command::SetMasterVolume { volume_db }
        }
        MappingTarget::Tempo => {
            // 40..240 bpm in whole beats per minute.
            let bpm = (40.0 + t as f64 * 200.0).round().clamp(40.0, 240.0);
            if project.tempo_bpm == bpm {
                return None;
            }
            Command::SetTempo { bpm }
        }
    };
    Some(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, Session, Source, TrackKind};

    fn studio() -> (Session, studio_core::Id, studio_core::Id) {
        let mut s = Session::new(Project::default());
        let me = Actor::human();
        let t = s
            .execute(
                &me,
                Source::Ui,
                Command::AddTrack {
                    name: "Lead".into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        let d = s
            .execute(
                &me,
                Source::Ui,
                Command::SetInstrument {
                    track: t,
                    kind: "synth.basic".into(),
                    name: None,
                },
            )
            .unwrap()
            .created[0];
        (s, t, d)
    }

    fn lookup(kind: &str) -> Option<&'static DeviceInfo> {
        studio_engine::device_info(kind)
    }

    fn mapping(target: MappingTarget) -> MidiMapping {
        MidiMapping {
            id: 1,
            channel: None,
            cc: 74,
            target,
            min: 0.0,
            max: 1.0,
        }
    }

    #[test]
    fn a_knob_sweeps_a_param_through_its_range_like_the_ui() {
        let (s, _, d) = studio();
        let info = lookup("synth.basic").unwrap();
        let p = info
            .params
            .iter()
            .find(|p| p.unit != Unit::Toggle && p.unit != Unit::Choice)
            .unwrap();
        let m = mapping(MappingTarget::Param {
            device: d,
            param: p.id.into(),
        });
        let value_at = |v| match command_for(&m, v, s.project(), &lookup) {
            Some(Command::SetParam { value, .. }) => Some(value),
            _ => None,
        };
        let lo = value_at(0).unwrap_or(p.min);
        let hi = value_at(127).unwrap_or(p.max);
        assert!(
            (lo - p.min).abs() < 1e-4 && (hi - p.max).abs() < 1e-3,
            "{lo} {hi}"
        );
        // Inverted range.
        let inv = MidiMapping {
            min: 1.0,
            max: 0.0,
            ..m.clone()
        };
        match command_for(&inv, 0, s.project(), &lookup) {
            Some(Command::SetParam { value, .. }) => assert!((value - p.max).abs() < 1e-3),
            None => assert!((s.project().device(d).unwrap().params[p.id] - p.max).abs() < 1e-3),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn mixer_targets_follow_the_fader_curve_toggles_flip_and_gone_targets_send_nothing() {
        let (s, t, _) = studio();
        let p = s.project();
        let vol = mapping(MappingTarget::TrackVolume { track: t });
        let at = |v| match command_for(&vol, v, p, &lookup) {
            Some(Command::SetTrackVolume { volume_db, .. }) => volume_db,
            other => panic!("{other:?}"),
        };
        assert_eq!(at(0), -144.0);
        assert!((at(127) - 6.0).abs() < 1e-4);
        assert!((fader_to_db(0.75)).abs() < 1e-6, "unity at three quarters");
        let pan = mapping(MappingTarget::TrackPan { track: t });
        assert_eq!(
            command_for(&pan, 64, p, &lookup),
            None,
            "centre is already there"
        );
        let mute = mapping(MappingTarget::TrackMute { track: t });
        assert_eq!(
            command_for(&mute, 127, p, &lookup),
            Some(Command::SetTrackMute {
                track: t,
                mute: true
            })
        );
        assert!(is_toggle(&mute.target, p, &lookup));
        let gone = mapping(MappingTarget::TrackMute { track: 999 });
        assert_eq!(command_for(&gone, 127, p, &lookup), None);
        let tempo = mapping(MappingTarget::Tempo);
        assert_eq!(
            command_for(&tempo, 127, p, &lookup),
            Some(Command::SetTempo { bpm: 240.0 })
        );
        assert!(matches(&vol, 5, 74) && !matches(&vol, 5, 75));
        let ch1 = MidiMapping {
            channel: Some(1),
            ..vol
        };
        assert!(matches(&ch1, 1, 74) && !matches(&ch1, 2, 74));
    }
}
