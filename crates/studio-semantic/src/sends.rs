//! "More space" on a track also means more of its sends to reverb and delay returns.

use crate::Adjective;
use studio_core::{Command, Id, Project};
use studio_device::DeviceInfo;

/// A send an adjective moves.
#[derive(Debug, Clone, PartialEq)]
pub struct SendMove {
    pub track: Id,
    pub target: Id,
    pub return_name: String,
    pub from_db: f32,
    pub to_db: f32,
    pub pre_fader: bool,
}

impl SendMove {
    pub fn command(&self) -> Command {
        Command::SetSend {
            track: self.track,
            target: self.target,
            level_db: self.to_db,
            pre_fader: self.pre_fader,
        }
    }
}

/// dB a send moves per step of more space.
pub const SEND_DB_PER_STEP: f32 = 2.0;

/// The sends of `track` that `steps` move: those to a return holding an enabled reverb or
/// delay, 2 dB per step of more space (negative for drier), within -40..0 dB (a send already
/// outside that range is never pulled back in). `info` looks a device kind up.
pub fn send_moves(
    p: &Project,
    track: Id,
    steps: &[(Adjective, f32)],
    info: &dyn Fn(&str) -> Option<&'static DeviceInfo>,
) -> Vec<SendMove> {
    let space: f32 = steps
        .iter()
        .filter(|(a, _)| *a == Adjective::MoreSpace)
        .map(|(_, k)| *k)
        .sum();
    let Some(t) = p.track(track) else {
        return Vec::new();
    };
    if space == 0.0 {
        return Vec::new();
    }
    let spatial = |kind: &str| {
        info(kind).is_some_and(|i| {
            let c = i.category.to_ascii_lowercase();
            c.contains("reverb") || c.contains("delay")
        })
    };
    t.sends
        .iter()
        .filter_map(|send| {
            let ret = p.track(send.target)?;
            if !ret
                .bus
                .effects
                .iter()
                .any(|d| !d.bypass && spatial(&d.kind))
            {
                return None;
            }
            let from = send.level_db;
            let moved = from + SEND_DB_PER_STEP * space;
            let to = if moved > from {
                moved.min(0f32.max(from))
            } else {
                moved.max((-40f32).min(from))
            };
            ((to - from).abs() > 1e-3).then(|| SendMove {
                track,
                target: send.target,
                return_name: ret.name.clone(),
                from_db: from,
                to_db: to,
                pre_fader: send.pre_fader,
            })
        })
        .collect()
}
