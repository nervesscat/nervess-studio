//! The project's signal routing as a graph: which channel feeds which, through a track's
//! output (into its group), a send (into a return) or a sidechain (into an effect's key input).
//! Routing commands are rejected when they would feed a channel back into itself.

use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// One connection from a track to another channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "via", rename_all = "snake_case")]
pub enum Route {
    /// The track's output goes through this group.
    Output,
    /// A send into a return (or bus).
    Send { level_db: f32, pre_fader: bool },
    /// The track keys this effect, on the target's chain.
    Sidechain { device: Id },
}

/// A route from track `from` to `to` (`None`: the master).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    pub from: Id,
    pub to: Option<Id>,
    #[serde(flatten)]
    pub route: Route,
}

/// Every route in the project, in track order: outputs (a track not in a group goes to the
/// master), then sends, then sidechains. Routes to tracks that do not exist are left out.
pub fn edges(p: &Project) -> Vec<Edge> {
    let mut out = Vec::new();
    for t in &p.tracks {
        let group = t
            .group
            .filter(|g| *g != t.id && t.kind != TrackKind::Return)
            .filter(|g| p.track(*g).is_some_and(|g| g.kind == TrackKind::Group));
        out.push(Edge {
            from: t.id,
            to: group,
            route: Route::Output,
        });
        for s in &t.sends {
            if p.track(s.target).is_some() {
                out.push(Edge {
                    from: t.id,
                    to: Some(s.target),
                    route: Route::Send {
                        level_db: s.level_db,
                        pre_fader: s.pre_fader,
                    },
                });
            }
        }
    }
    let chains = p
        .tracks
        .iter()
        .map(|t| (Some(t.id), &t.bus.effects))
        .chain([(None, &p.master.effects)]);
    for (owner, chain) in chains {
        for d in chain {
            let Some(src) = d.sidechain.filter(|s| p.track(*s).is_some()) else {
                continue;
            };
            if owner != Some(src) {
                out.push(Edge {
                    from: src,
                    to: owner,
                    route: Route::Sidechain { device: d.id },
                });
            }
        }
    }
    out
}

/// A loop in the routing, as the tracks around it (the first one again at the end), if there
/// is one.
pub fn feedback(p: &Project) -> Option<Vec<Id>> {
    let mut next: HashMap<Id, Vec<Id>> = HashMap::new();
    for e in edges(p) {
        if let Some(to) = e.to {
            next.entry(e.from).or_default().push(to);
        }
    }
    // Depth-first, colouring: 1 on the current path, 2 done.
    let mut colour: HashMap<Id, u8> = HashMap::new();
    let mut path: Vec<Id> = Vec::new();
    fn visit(
        at: Id,
        next: &HashMap<Id, Vec<Id>>,
        colour: &mut HashMap<Id, u8>,
        path: &mut Vec<Id>,
    ) -> Option<Vec<Id>> {
        colour.insert(at, 1);
        path.push(at);
        for &to in next.get(&at).into_iter().flatten() {
            match colour.get(&to) {
                Some(1) => {
                    let start = path.iter().position(|&x| x == to).unwrap_or(0);
                    let mut cycle = path[start..].to_vec();
                    cycle.push(to);
                    return Some(cycle);
                }
                Some(_) => {}
                None => {
                    if let Some(c) = visit(to, next, colour, path) {
                        return Some(c);
                    }
                }
            }
        }
        path.pop();
        colour.insert(at, 2);
        None
    }
    for t in &p.tracks {
        if !colour.contains_key(&t.id) {
            if let Some(c) = visit(t.id, &next, &mut colour, &mut path) {
                return Some(c);
            }
        }
    }
    None
}

/// "Bass → Group 1 → Bass": a loop in words, by track name.
pub fn describe_loop(p: &Project, cycle: &[Id]) -> String {
    cycle
        .iter()
        .map(|id| {
            p.track(*id)
                .map_or_else(|| id.to_string(), |t| t.name.clone())
        })
        .collect::<Vec<_>>()
        .join(" → ")
}
