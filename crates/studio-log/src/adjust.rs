//! How the human edits agents' values afterwards: an agent sets a reverb's mix to 0.5, the
//! human turns it to 0.3. Each such edit is an [`Adjustment`]; per key (`param:fx.reverb/mix`,
//! `mix:level`, `mix:width`, `tempo`...) they add up to an [`AdjustHabit`]: which way the human
//! moves agents' values, and by how much. An agent that knows "you turn agents' reverb down by
//! 0.2" can start there.

use crate::taste::{Recency, Stats};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One agent value the human changed to another.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Adjustment {
    /// What was changed: `param:<kind>/<param>`, `mix:level`, `mix:width` (|pan|),
    /// `mix:master_level` or `tempo`.
    pub key: String,
    pub agent: String,
    /// What the agent left.
    pub from: f64,
    /// What the human made it.
    pub to: f64,
    pub at_ms: u64,
}

/// Which way the human moves agents' values under one key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdjustHabit {
    pub key: String,
    pub count: usize,
    /// The agents' values and the human's, as stats.
    pub from: Stats,
    pub to: Stats,
    /// to - from: median over all, `recent` weighted to now.
    pub delta: Stats,
    /// `down`, `up` or `mixed` (no clear way: three in four the same way or it is mixed).
    pub direction: String,
    /// Agents whose values were changed, most first.
    pub agents: Vec<String>,
}

/// Habits needs this many adjustments under a key.
pub const MIN_ADJUSTMENTS: usize = 2;

/// Adjustments per key, most first, those with at least [`MIN_ADJUSTMENTS`].
pub fn habits(adjs: &[Adjustment], now_ms: u64) -> Vec<AdjustHabit> {
    let r = Recency::new(now_ms);
    let mut by_key: BTreeMap<&str, Vec<&Adjustment>> = BTreeMap::new();
    for a in adjs {
        by_key.entry(&a.key).or_default().push(a);
    }
    let mut out: Vec<AdjustHabit> = by_key
        .into_iter()
        .filter(|(_, v)| v.len() >= MIN_ADJUSTMENTS)
        .filter_map(|(key, v)| {
            let w = |f: &dyn Fn(&Adjustment) -> f64| -> Vec<(f64, f64)> {
                v.iter().map(|a| (f(a), r.weight(a.at_ms))).collect()
            };
            let down = v.iter().filter(|a| a.to < a.from).count();
            let up = v.iter().filter(|a| a.to > a.from).count();
            let direction = if down * 4 >= v.len() * 3 {
                "down"
            } else if up * 4 >= v.len() * 3 {
                "up"
            } else {
                "mixed"
            };
            let mut agents: BTreeMap<&str, usize> = BTreeMap::new();
            for a in &v {
                *agents.entry(&a.agent).or_default() += 1;
            }
            let mut agents: Vec<(&str, usize)> = agents.into_iter().collect();
            agents.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            Some(AdjustHabit {
                key: key.to_owned(),
                count: v.len(),
                from: Stats::weighted(&w(&|a| a.from))?,
                to: Stats::weighted(&w(&|a| a.to))?,
                delta: Stats::weighted(&w(&|a| a.to - a.from))?,
                direction: direction.to_owned(),
                agents: agents.into_iter().map(|(a, _)| a.to_owned()).collect(),
            })
        })
        .collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then(a.key.cmp(&b.key)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adj(key: &str, from: f64, to: f64) -> Adjustment {
        Adjustment {
            key: key.into(),
            agent: "claude".into(),
            from,
            to,
            at_ms: 0,
        }
    }

    #[test]
    fn habits_say_which_way_and_how_far() {
        let adjs = [
            adj("param:fx.reverb/mix", 0.5, 0.3),
            adj("param:fx.reverb/mix", 0.6, 0.35),
            adj("param:fx.reverb/mix", 0.4, 0.3),
            adj("mix:level", -6.0, -3.0),
            adj("mix:level", -3.0, -6.0),
            adj("tempo", 120.0, 124.0),
        ];
        let h = habits(&adjs, 0);
        assert_eq!(h.len(), 2, "one tempo edit is not a habit");
        assert_eq!(h[0].key, "param:fx.reverb/mix");
        assert_eq!((h[0].count, h[0].direction.as_str()), (3, "down"));
        assert!((h[0].delta.median + 0.2).abs() < 1e-9);
        assert_eq!(h[0].agents, ["claude"]);
        assert_eq!(h[1].direction, "mixed");
    }
}
