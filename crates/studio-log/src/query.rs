//! Querying the action log: filters over entries and sessions split at idle gaps.
//!
//! Commands are matched by their serde tag (`set_param`, `add_effect`...) and devices by the
//! `device` field a command or event detail carries, so new command variants are covered
//! without listing them here. A device can be named by id or by kind (`synth.basic`, or a
//! namespace like `fx`); kinds come from the `created` ids of `set_instrument` / `add_effect`
//! as the log goes, so each entry is judged by what its ids meant at the time.

use crate::Entry;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use studio_core::{Action, ActorKind, Command, Id, Source};

/// Device id → kind, as created in the log.
pub type DeviceKinds = HashMap<Id, String>;

/// Sessions are split where nothing happened for this long: 30 minutes.
pub const DEFAULT_SESSION_GAP_MS: u64 = 30 * 60 * 1000;

/// A device named by id or by kind (exact, or a namespace such as `fx`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DeviceRef {
    Id(Id),
    Kind(String),
}

/// Which entries to keep. Empty lists and `None` match everything.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub actor_kind: Option<ActorKind>,
    pub actor_name: Option<String>,
    pub source: Option<Source>,
    /// `command`, `rejected`, `undo`, `redo`, `event`.
    pub actions: Vec<String>,
    /// Command serde tags, e.g. `set_param`. Matches commands and rejections.
    pub command_types: Vec<String>,
    /// Event kinds, e.g. `play`, `audition`.
    pub event_whats: Vec<String>,
    /// Inclusive bounds on `at_ms`.
    pub since_ms: Option<u64>,
    pub until_ms: Option<u64>,
    pub device: Option<DeviceRef>,
    pub project: Option<String>,
    /// Entries about this track: commands on it, on its devices and clips (as created in the
    /// log), and events whose detail names it or one of its devices.
    pub track: Option<Id>,
    /// Only this session, as [`sessions`] numbers them at [`DEFAULT_SESSION_GAP_MS`]; negative
    /// counts from the end (-1 is the latest).
    pub session: Option<i64>,
    /// Only the last this many minutes (before now, for [`query`]).
    pub last_minutes: Option<f64>,
    /// Keep only the newest this many.
    pub limit: Option<usize>,
}

impl Filter {
    pub fn matches(&self, e: &Entry, kinds: &DeviceKinds) -> bool {
        if self.actor_kind.is_some_and(|k| k != e.actor.kind)
            || self.actor_name.as_ref().is_some_and(|n| *n != e.actor.name)
            || self.source.is_some_and(|s| s != e.source)
            || self.since_ms.is_some_and(|t| e.at_ms < t)
            || self.until_ms.is_some_and(|t| e.at_ms > t)
            || self.project.as_ref().is_some_and(|p| *p != e.project)
        {
            return false;
        }
        if !self.actions.is_empty() && !self.actions.iter().any(|a| a == action_name(&e.action)) {
            return false;
        }
        if !self.command_types.is_empty() {
            let Some(c) = command_of(e) else { return false };
            let t = command_type(c);
            if !self.command_types.contains(&t) {
                return false;
            }
        }
        if !self.event_whats.is_empty() {
            match &e.action {
                Action::Event { what, .. } if self.event_whats.contains(what) => {}
                _ => return false,
            }
        }
        if let Some(d) = &self.device {
            let ids = devices_of_entry(e);
            let hit = match d {
                DeviceRef::Id(id) => ids.contains(id),
                DeviceRef::Kind(k) => ids
                    .iter()
                    .any(|id| kinds.get(id).is_some_and(|have| kind_matches(have, k))),
            };
            if !hit {
                return false;
            }
        }
        true
    }
}

/// Whether a device kind is `want` or lies in the namespace `want` (`fx` takes `fx.delay`).
pub fn kind_matches(kind: &str, want: &str) -> bool {
    kind == want
        || kind
            .strip_prefix(want)
            .is_some_and(|rest| rest.starts_with('.') || want.ends_with('.'))
}

/// Entries matching `filter`, oldest first (the newest `limit` of them when set).
pub fn query<'a>(entries: &'a [Entry], filter: &Filter) -> Vec<&'a Entry> {
    query_at(entries, filter, crate::now_ms())
}

/// [`query`], with `last_minutes` counted back from `now_ms`.
pub fn query_at<'a>(entries: &'a [Entry], filter: &Filter, now_ms: u64) -> Vec<&'a Entry> {
    let mut kinds = DeviceKinds::new();
    // Device and clip ids → the track they were created on.
    let mut owners: HashMap<Id, Id> = HashMap::new();
    let seqs = filter.session.map(|want| {
        let all = sessions(entries, DEFAULT_SESSION_GAP_MS);
        let i = if want < 0 {
            all.len() as i64 + want
        } else {
            want
        };
        usize::try_from(i)
            .ok()
            .and_then(|i| all.get(i))
            .map_or((1, 0), |s| (s.start_seq, s.end_seq))
    });
    let since = filter
        .last_minutes
        .filter(|m| m.is_finite() && *m >= 0.0)
        .map(|m| now_ms.saturating_sub((m * 60_000.0) as u64));
    let mut out: Vec<&Entry> = Vec::new();
    for e in entries {
        learn_kinds(&mut kinds, e);
        if filter.track.is_some() {
            learn_owners(&mut owners, e);
        }
        if seqs.is_some_and(|(a, b)| e.seq < a || e.seq > b)
            || since.is_some_and(|t| e.at_ms < t)
            || filter.track.is_some_and(|t| !concerns_track(e, t, &owners))
        {
            continue;
        }
        if filter.matches(e, &kinds) {
            out.push(e);
        }
    }
    if let Some(n) = filter.limit {
        let start = out.len().saturating_sub(n);
        out.drain(..start);
    }
    out
}

/// The action's tag as the log writes it.
pub fn action_name(a: &Action) -> &'static str {
    match a {
        Action::Command { .. } => "command",
        Action::Rejected { .. } => "rejected",
        Action::Undo => "undo",
        Action::Redo => "redo",
        Action::Event { .. } => "event",
    }
}

/// A command's serde tag: `set_param`, `add_track`...
pub fn command_type(c: &Command) -> String {
    serde_json::to_value(c)
        .ok()
        .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(str::to_owned))
        .unwrap_or_default()
}

fn command_of(e: &Entry) -> Option<&Command> {
    match &e.action {
        Action::Command { command, .. } | Action::Rejected { command, .. } => Some(command),
        _ => None,
    }
}

/// The device ids a command acts on (its `device` field).
pub fn devices_of(c: &Command) -> Vec<Id> {
    serde_json::to_value(c)
        .ok()
        .as_ref()
        .and_then(|v| v.get("device"))
        .and_then(|d| d.as_u64())
        .into_iter()
        .collect()
}

/// The device ids an entry concerns: the command's device, the device it created, or an
/// event's `detail.device`.
pub fn devices_of_entry(e: &Entry) -> Vec<Id> {
    match &e.action {
        Action::Command {
            command, outcome, ..
        } => {
            let mut ids = devices_of(command);
            if matches!(
                command,
                Command::SetInstrument { .. } | Command::AddEffect { .. }
            ) {
                ids.extend(outcome.created.first());
            }
            ids
        }
        Action::Rejected { command, .. } => devices_of(command),
        Action::Event { detail, .. } => detail
            .get("device")
            .and_then(|d| d.as_u64())
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// Device kinds created anywhere in `entries` (a later creation of an id wins).
pub fn device_kinds(entries: &[Entry]) -> DeviceKinds {
    let mut kinds = DeviceKinds::new();
    for e in entries {
        learn_kinds(&mut kinds, e);
    }
    kinds
}

/// Ids created by a command that names a track (its clips and devices) belong to that track.
fn learn_owners(owners: &mut HashMap<Id, Id>, e: &Entry) {
    if let Action::Command {
        command, outcome, ..
    } = &e.action
    {
        if let Some(t) = field_id(&serde_json::to_value(command).unwrap_or_default(), "track") {
            for &id in &outcome.created {
                owners.insert(id, t);
            }
        }
    }
}

fn field_id(v: &serde_json::Value, key: &str) -> Option<Id> {
    v.get(key).and_then(|x| x.as_u64())
}

/// Whether an entry is about track `t`: names it, or a device or clip created on it.
fn concerns_track(e: &Entry, t: Id, owners: &HashMap<Id, Id>) -> bool {
    let v = match &e.action {
        Action::Command { command, .. } | Action::Rejected { command, .. } => {
            serde_json::to_value(command).unwrap_or_default()
        }
        Action::Event { detail, .. } => detail.clone(),
        Action::Undo | Action::Redo => return false,
    };
    field_id(&v, "track") == Some(t)
        || ["device", "clip"]
            .iter()
            .filter_map(|k| field_id(&v, k))
            .any(|id| owners.get(&id) == Some(&t))
}

fn learn_kinds(kinds: &mut DeviceKinds, e: &Entry) {
    if let Action::Command {
        command: Command::SetInstrument { kind, .. } | Command::AddEffect { kind, .. },
        outcome,
        ..
    } = &e.action
    {
        if let Some(&id) = outcome.created.first() {
            kinds.insert(id, kind.clone());
        }
    }
}

/// A stretch of activity with no gap longer than the session gap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionSpan {
    pub index: usize,
    pub start_seq: u64,
    pub end_seq: u64,
    pub start_ms: u64,
    pub end_ms: u64,
    pub entries: usize,
    /// Entries per actor kind: `human`, `agent`.
    pub by_actor: BTreeMap<String, usize>,
    /// Entries per action: `command`, `undo`...
    pub by_action: BTreeMap<String, usize>,
    /// Agents that acted, by name.
    pub agents: Vec<String>,
    pub projects: Vec<String>,
}

/// Splits entries into sessions wherever `gap_ms` passed without an entry.
pub fn sessions(entries: &[Entry], gap_ms: u64) -> Vec<SessionSpan> {
    let mut out: Vec<SessionSpan> = Vec::new();
    let mut agents = BTreeSet::new();
    let mut projects = BTreeSet::new();
    for e in entries {
        let fresh = out
            .last()
            .is_none_or(|s| e.at_ms.saturating_sub(s.end_ms) > gap_ms);
        if fresh {
            if let Some(s) = out.last_mut() {
                s.agents = std::mem::take(&mut agents).into_iter().collect();
                s.projects = std::mem::take(&mut projects).into_iter().collect();
            }
            out.push(SessionSpan {
                index: out.len(),
                start_seq: e.seq,
                end_seq: e.seq,
                start_ms: e.at_ms,
                end_ms: e.at_ms,
                entries: 0,
                by_actor: BTreeMap::new(),
                by_action: BTreeMap::new(),
                agents: Vec::new(),
                projects: Vec::new(),
            });
        }
        let s = out.last_mut().expect("a session was just pushed");
        s.end_seq = e.seq;
        s.end_ms = s.end_ms.max(e.at_ms);
        s.entries += 1;
        let actor = match e.actor.kind {
            ActorKind::Human => "human",
            ActorKind::Agent => {
                agents.insert(e.actor.name.clone());
                "agent"
            }
        };
        *s.by_actor.entry(actor.into()).or_default() += 1;
        *s.by_action
            .entry(action_name(&e.action).into())
            .or_default() += 1;
        if !e.project.is_empty() {
            projects.insert(e.project.clone());
        }
    }
    if let Some(s) = out.last_mut() {
        s.agents = agents.into_iter().collect();
        s.projects = projects.into_iter().collect();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, Outcome};

    fn entry(seq: u64, at_ms: u64, actor: Actor, action: Action) -> Entry {
        Entry {
            seq,
            at_ms,
            actor,
            source: Source::Ui,
            action,
            project: "Song".into(),
            tempo_bpm: 120.0,
        }
    }

    fn cmd(command: Command, created: Vec<Id>) -> Action {
        Action::Command {
            command,
            outcome: Outcome {
                created,
                removed: None,
            },
            joins: None,
        }
    }

    fn param(device: Id, value: f32) -> Command {
        Command::SetParam {
            device,
            param: "cutoff".into(),
            value,
        }
    }

    fn log() -> Vec<Entry> {
        let (h, a) = (Actor::human(), Actor::agent("claude"));
        vec![
            entry(
                1,
                1_000,
                h.clone(),
                cmd(
                    Command::SetInstrument {
                        track: 1,
                        kind: "synth.basic".into(),
                        name: None,
                    },
                    vec![2],
                ),
            ),
            entry(
                2,
                2_000,
                a.clone(),
                cmd(
                    Command::AddEffect {
                        track: Some(1),
                        kind: "fx.delay".into(),
                        name: None,
                        index: None,
                    },
                    vec![3],
                ),
            ),
            entry(3, 3_000, a.clone(), cmd(param(3, 0.5), vec![])),
            entry(4, 4_000, h.clone(), Action::Undo),
            entry(5, 5_000, h.clone(), cmd(param(2, 0.2), vec![])),
            // An hour later: a new session.
            entry(
                6,
                5_000 + 3_600_000,
                h.clone(),
                Action::Event {
                    what: "play".into(),
                    detail: serde_json::json!({}),
                },
            ),
            entry(
                7,
                5_001 + 3_600_000,
                h.clone(),
                Action::Event {
                    what: "preset_audition".into(),
                    detail: serde_json::json!({ "device": 2 }),
                },
            ),
        ]
    }

    #[test]
    fn filters_by_actor_action_type_and_time() {
        let log = log();
        let seqs = |f: Filter| query(&log, &f).iter().map(|e| e.seq).collect::<Vec<_>>();
        let human = Filter {
            actor_kind: Some(ActorKind::Human),
            ..Default::default()
        };
        assert_eq!(seqs(human), vec![1, 4, 5, 6, 7]);
        let set_params = Filter {
            command_types: vec!["set_param".into()],
            ..Default::default()
        };
        assert_eq!(seqs(set_params), vec![3, 5]);
        let undos = Filter {
            actions: vec!["undo".into()],
            ..Default::default()
        };
        assert_eq!(seqs(undos), vec![4]);
        let window = Filter {
            since_ms: Some(2_000),
            until_ms: Some(4_000),
            limit: Some(2),
            ..Default::default()
        };
        assert_eq!(seqs(window), vec![3, 4]);
        let plays = Filter {
            event_whats: vec!["play".into()],
            ..Default::default()
        };
        assert_eq!(seqs(plays), vec![6]);
    }

    #[test]
    fn filters_by_device_id_kind_and_namespace() {
        let log = log();
        let seqs = |d: DeviceRef| {
            let f = Filter {
                device: Some(d),
                ..Default::default()
            };
            query(&log, &f).iter().map(|e| e.seq).collect::<Vec<_>>()
        };
        assert_eq!(seqs(DeviceRef::Kind("synth.basic".into())), vec![1, 5, 7]);
        assert_eq!(seqs(DeviceRef::Kind("fx".into())), vec![2, 3]);
        assert_eq!(seqs(DeviceRef::Kind("f".into())), Vec::<u64>::new());
        assert_eq!(seqs(DeviceRef::Id(3)), vec![2, 3]);
        // Filters deserialise from MCP arguments: a number is an id, a string a kind.
        let f: Filter =
            serde_json::from_value(serde_json::json!({ "device": "fx.delay" })).unwrap();
        assert_eq!(f.device, Some(DeviceRef::Kind("fx.delay".into())));
        assert_eq!(command_type(&param(1, 0.0)), "set_param");
        assert_eq!(
            device_kinds(&log).get(&3).map(String::as_str),
            Some("fx.delay")
        );
    }

    #[test]
    fn filters_by_track_session_and_the_last_minutes() {
        let log = log();
        let seqs = |f: Filter| -> Vec<u64> {
            query_at(&log, &f, 5_001 + 3_600_000)
                .iter()
                .map(|e| e.seq)
                .collect()
        };
        // The track's instrument, its effect, their params and an audition of its synth.
        let on = |t| Filter {
            track: Some(t),
            ..Filter::default()
        };
        assert_eq!(seqs(on(1)), [1, 2, 3, 5, 7]);
        assert!(seqs(on(9)).is_empty());
        let session = |i| Filter {
            session: Some(i),
            ..Filter::default()
        };
        assert_eq!(seqs(session(0)), [1, 2, 3, 4, 5]);
        assert_eq!(seqs(session(-1)), [6, 7]);
        assert_eq!(seqs(session(-2)), seqs(session(0)));
        assert!(seqs(session(2)).is_empty());
        assert!(seqs(session(-3)).is_empty());
        let last = |m| Filter {
            last_minutes: Some(m),
            ..Filter::default()
        };
        assert_eq!(seqs(last(1.0)), [6, 7]);
        assert_eq!(seqs(last(0.0)), [7]);
        assert_eq!(seqs(last(f64::NAN)).len(), 7, "a NaN window is no window");
        // They combine with the rest.
        let f = Filter {
            track: Some(1),
            session: Some(0),
            actor_kind: Some(ActorKind::Human),
            ..Filter::default()
        };
        assert_eq!(seqs(f), [1, 5]);
    }

    #[test]
    fn sessions_split_at_gaps() {
        let s = sessions(&log(), DEFAULT_SESSION_GAP_MS);
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].start_seq, s[0].end_seq, s[0].entries), (1, 5, 5));
        assert_eq!(s[0].by_actor.get("agent"), Some(&2));
        assert_eq!(s[0].by_action.get("undo"), Some(&1));
        assert_eq!(s[0].agents, vec!["claude".to_string()]);
        assert_eq!(s[0].projects, vec!["Song".to_string()]);
        assert_eq!((s[1].index, s[1].start_seq, s[1].entries), (1, 6, 2));
        assert!(s[1].agents.is_empty());
        assert_eq!(sessions(&log(), 500).len(), 6);
        assert!(sessions(&[], DEFAULT_SESSION_GAP_MS).is_empty());
    }
}
