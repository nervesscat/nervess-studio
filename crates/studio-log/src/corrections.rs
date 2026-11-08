//! The human's corrections to what the taste profile learnt: things they pin (a fact that holds
//! whatever the log says), things they tell it to forget (dropped from the profile, the log left
//! as it is), a reset (learn only from what comes after), and genre tags on projects (so a
//! profile can be scoped to "my techno").
//!
//! Kept in `taste_corrections.json` next to the log: local, plain JSON the human can read, back
//! up or delete. Facts are addressed by the keys of [`crate::brief`]: `tempo`, `key`, `scale`,
//! `time_signature`, `device:<kind>`, `param:<kind>/<param>`, `preset:<kind>/<name>`,
//! `role:<role>`, `mix:<what>`, `agent:<name>`, `said:<seq>`.

use crate::privacy;
use crate::suggest::{Avoid, Confidence, Hint, Pick, Suggestions};
use crate::taste::{Scope, TasteBuilder, TasteProfile};
use crate::Entry;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use studio_core::{Actor, Session, Source};

/// The file next to the log.
pub const FILE: &str = "taste_corrections.json";

/// `actions.jsonl` → `taste_corrections.json` beside it.
pub fn path_for(log: &Path) -> PathBuf {
    log.with_file_name(FILE)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Corrections {
    /// Learn only from entries logged at or after this (Unix ms): a fresh start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_at_ms: Option<u64>,
    /// Facts the human set themselves, newest last.
    #[serde(default)]
    pub pins: Vec<Pin>,
    /// Facts the human told the profile to drop, newest last.
    #[serde(default)]
    pub forgotten: Vec<Forgot>,
    /// Project name → genre (`"techno"`), lower case, as the human tagged it; an empty genre
    /// says the project has none (over one read from the log).
    #[serde(default)]
    pub genres: BTreeMap<String, String>,
    /// Genres read from the log ([`Corrections::infer_genres`]): the projects started from a
    /// genre template. Never saved; the human's tags win.
    #[serde(skip)]
    pub inferred_genres: BTreeMap<String, String>,
}

/// A fact the human set: it replaces what was learnt under its key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    pub key: String,
    /// A number (`124`, `-8.5`) or a word (`"A minor"`, `"prefer"`, `"avoid"`).
    pub value: Value,
    /// The human's own words on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub at_ms: u64,
}

/// A fact the human dropped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Forgot {
    pub key: String,
    pub at_ms: u64,
}

/// Whether forgetting `forgot` drops `key`: the same key, or one under it (`device:fx.delay`
/// covers `param:fx.delay/mix` and `preset:fx.delay/Tape`; `said` covers every `said:<seq>`).
pub fn covers(forgot: &str, key: &str) -> bool {
    if forgot == key {
        return true;
    }
    if let Some(kind) = forgot.strip_prefix("device:") {
        for area in ["param:", "preset:", "adjust:param:", "eq:"] {
            if key
                .strip_prefix(area)
                .and_then(|r| r.strip_prefix(kind))
                .is_some_and(|r| r.starts_with('/') || (area == "eq:" && r.is_empty()))
            {
                return true;
            }
        }
    }
    key.strip_prefix(forgot)
        .is_some_and(|r| r.starts_with('/') || (r.starts_with(':') && !forgot.contains(':')))
}

impl Corrections {
    /// Reads the corrections next to `log`; none when the file is missing or unreadable.
    pub fn load(log: &Path) -> Corrections {
        std::fs::read(path_for(log))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Writes them next to `log` (through a temporary file, so a crash leaves the old ones).
    pub fn save(&self, log: &Path) -> std::io::Result<()> {
        let path = path_for(log);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, path)
    }

    pub fn is_empty(&self) -> bool {
        *self == Corrections::default()
    }

    /// Pins `value` under `key`, replacing an earlier pin and un-forgetting it.
    pub fn pin(&mut self, key: &str, value: Value, note: Option<String>, at_ms: u64) {
        self.pins.retain(|p| p.key != key);
        self.forgotten.retain(|f| f.key != key);
        self.pins.push(Pin {
            key: key.to_owned(),
            value,
            note,
            at_ms,
        });
    }

    /// Drops `key` (and what is under it) from the profile, pins included.
    pub fn forget(&mut self, key: &str, at_ms: u64) {
        self.pins.retain(|p| !covers(key, &p.key));
        self.forgotten.retain(|f| f.key != key);
        self.forgotten.push(Forgot {
            key: key.to_owned(),
            at_ms,
        });
    }

    /// Takes back a pin or a forget on exactly `key`. Whether there was one.
    pub fn unset(&mut self, key: &str) -> bool {
        let n = self.pins.len() + self.forgotten.len();
        self.pins.retain(|p| p.key != key);
        self.forgotten.retain(|f| f.key != key);
        n != self.pins.len() + self.forgotten.len()
    }

    /// A fresh start: learn only from now on. Pins stay (they are the human's own word).
    pub fn reset(&mut self, at_ms: u64) {
        self.reset_at_ms = Some(at_ms);
        self.forgotten.clear();
    }

    /// Tags a project with a genre; an empty genre removes the tag (and says the project has
    /// none when the log says otherwise).
    pub fn tag_genre(&mut self, project: &str, genre: &str) {
        let g = genre.trim().to_lowercase();
        if !g.is_empty() || self.inferred_genres.contains_key(project) {
            self.genres.insert(project.to_owned(), g);
        } else {
            self.genres.remove(project);
        }
    }

    /// A project's genre: the human's tag, else the one read from the log.
    pub fn genre_of(&self, project: &str) -> Option<&str> {
        self.genres
            .get(project)
            .or_else(|| self.inferred_genres.get(project))
            .map(String::as_str)
            .filter(|g| !g.is_empty())
    }

    /// Every project with a genre, the human's tags over the ones read from the log.
    pub fn all_genres(&self) -> BTreeMap<String, String> {
        self.inferred_genres
            .keys()
            .chain(self.genres.keys())
            .filter_map(|p| Some((p.clone(), self.genre_of(p)?.to_owned())))
            .collect()
    }

    /// The projects of a genre.
    pub fn genre_projects(&self, genre: &str) -> Vec<String> {
        let g = genre.trim().to_lowercase();
        self.all_genres()
            .into_iter()
            .filter(|(_, v)| *v == g)
            .map(|(p, _)| p)
            .collect()
    }

    /// Reads genres from the log: a project started from a template (`template_new` with a
    /// `genre`) is of that genre, and so is what it is renamed or saved as until another
    /// project is opened.
    pub fn infer_genres(&mut self, entries: &[Entry]) {
        let mut current: Option<String> = None;
        for e in entries {
            // The genre the song's own info gives, set or loaded with it, is the project's.
            let said = match &e.action {
                studio_core::Action::Command {
                    command: studio_core::Command::SetProjectInfo { genre: Some(g), .. },
                    ..
                } => Some((e.project.clone(), g.clone())),
                studio_core::Action::Event { what, detail } if what == "project_loaded" => detail
                    .pointer("/project/info/genre")
                    .and_then(Value::as_str)
                    .zip(detail.pointer("/project/name").and_then(Value::as_str))
                    .map(|(g, n)| (n.to_owned(), g.to_owned())),
                _ => None,
            };
            if let Some((project, g)) = said {
                let g = g.trim().to_lowercase();
                if g.is_empty() {
                    self.inferred_genres.remove(&project);
                } else {
                    self.inferred_genres.insert(project, g);
                }
            }
            if let studio_core::Action::Event { what, detail } = &e.action {
                match what.as_str() {
                    // The UI logs the same start again without a genre: that changes nothing.
                    "template_new" => {
                        if let Some(g) = detail.get("genre") {
                            current = g
                                .as_str()
                                .map(|g| g.trim().to_lowercase())
                                .filter(|g| !g.is_empty());
                        }
                    }
                    "project_loaded" | "project_open" | "project_new" => current = None,
                    _ => {}
                }
            }
            if let Some(g) = &current {
                self.inferred_genres
                    .entry(e.project.clone())
                    .or_insert_with(|| g.clone());
            }
        }
    }

    pub fn pinned(&self, key: &str) -> Option<&Pin> {
        self.pins.iter().find(|p| p.key == key)
    }

    /// A pinned number under `key`.
    pub fn pinned_f64(&self, key: &str) -> Option<f64> {
        self.pinned(key).and_then(|p| p.value.as_f64())
    }

    /// A pinned word under `key`.
    pub fn pinned_str(&self, key: &str) -> Option<&str> {
        self.pinned(key).and_then(|p| p.value.as_str())
    }

    pub fn is_forgotten(&self, key: &str) -> bool {
        self.forgotten.iter().any(|f| covers(&f.key, key))
    }

    /// The scope a profile learns from: since the reset, and only `project` or the projects of
    /// `genre` when given. A genre nobody tagged scopes to no project at all (an empty profile),
    /// not to everything.
    pub fn scope(&self, project: Option<&str>, genre: Option<&str>) -> Scope {
        let mut projects: Vec<String> = Vec::new();
        if let Some(g) = genre.filter(|g| !g.trim().is_empty()) {
            projects = self.genre_projects(g);
            if projects.is_empty() {
                projects.push(format!("\u{0}no project is tagged {g}"));
            }
        }
        if let Some(p) = project.filter(|p| !p.is_empty()) {
            if genre.is_some_and(|g| !g.trim().is_empty()) {
                projects.retain(|q| q == p);
                if projects.is_empty() {
                    projects.push(format!("\u{0}{p} is not of that genre"));
                }
            } else {
                projects.push(p.to_owned());
            }
        }
        Scope {
            projects,
            since_ms: self.reset_at_ms,
        }
    }

    /// Drops what the human forgot from `p`, so everything built on it (markdown, suggestions,
    /// the brief) leaves it out.
    pub fn apply(&self, p: &mut TasteProfile) {
        let gone = |k: &str| self.is_forgotten(k);
        if gone("tempo") {
            p.tempo = None;
        }
        if gone("time_signature") {
            p.time_signatures.clear();
        }
        if gone("key") {
            p.notes.overall_key = None;
            p.notes.keys.clear();
        }
        if gone("scale") {
            p.notes.scales.clear();
        }
        p.devices.retain(|d| !gone(&format!("device:{}", d.kind)));
        for d in &mut p.devices {
            let kind = d.kind.clone();
            d.params
                .retain(|name, _| !gone(&format!("param:{kind}/{name}")));
            d.presets
                .retain(|pr| !gone(&format!("preset:{kind}/{}", pr.name)));
        }
        p.roles.retain(|r| !gone(&format!("role:{}", r.role)));
        for r in &mut p.roles {
            r.instruments
                .retain(|i| !gone(&format!("device:{}", i.name)));
        }
        p.notes
            .by_instrument
            .retain(|n| !gone(&format!("device:{}", n.name)));
        let m = &mut p.mix;
        if gone("mix:level") {
            m.track_volume_db = None;
        }
        if gone("mix:width") {
            m.pan_abs = None;
            m.panned_share = 0.0;
        }
        if gone("mix:effects") {
            m.effects_per_track = None;
        }
        if gone("mix:master_level") {
            m.master_volume_db = None;
        }
        if gone("mix:chain") {
            m.chains.clear();
        }
        if gone("mix:master_chain") {
            m.master_chains.clear();
        }
        m.track_effects
            .retain(|e| !gone(&format!("device:{}", e.name)));
        p.agents.retain(|a| !gone(&format!("agent:{}", a.agent)));
        p.adjustments
            .retain(|h| !gone(&format!("adjust:{}", h.key)));
        p.feedback.retain(|f| !gone(&format!("said:{}", f.seq)));
    }
}

/// A change the human asks for, as the UI and agents send it (`{"action": "pin", ...}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Change {
    Pin {
        key: String,
        value: Value,
        #[serde(default)]
        note: Option<String>,
    },
    Forget {
        key: String,
    },
    Unset {
        key: String,
    },
    Reset,
    TagGenre {
        /// Default: the open project.
        #[serde(default)]
        project: Option<String>,
        /// Empty untags.
        #[serde(default)]
        genre: String,
    },
}

/// The event every correction is logged as (its detail: what was done, never the profile).
pub const CORRECTED_EVENT: &str = "taste_corrected";

impl Corrections {
    /// Makes `change`; `open_project` is where a genre tag goes by default. Returns what was
    /// done, for the [`CORRECTED_EVENT`] detail.
    pub fn change(
        &mut self,
        change: &Change,
        open_project: &str,
        now_ms: u64,
    ) -> Result<Value, String> {
        let key_ok = |k: &str| {
            if k.trim().is_empty() {
                Err("a key is needed: tempo, key, device:<kind>...".to_owned())
            } else {
                Ok(k.trim().to_owned())
            }
        };
        Ok(match change {
            Change::Pin { key, value, note } => {
                let key = key_ok(key)?;
                if !(value.is_number() || value.is_string()) {
                    return Err("pin needs a value: a number or a word".into());
                }
                let note = note.as_deref().map(str::trim).filter(|n| !n.is_empty());
                self.pin(&key, value.clone(), note.map(str::to_owned), now_ms);
                serde_json::json!({ "action": "pin", "key": key, "value": value })
            }
            Change::Forget { key } => {
                let key = key_ok(key)?;
                self.forget(&key, now_ms);
                serde_json::json!({ "action": "forget", "key": key })
            }
            Change::Unset { key } => {
                let key = key_ok(key)?;
                if !self.unset(&key) {
                    return Err(format!("nothing pinned or forgotten under {key}"));
                }
                serde_json::json!({ "action": "unset", "key": key })
            }
            Change::Reset => {
                self.reset(now_ms);
                serde_json::json!({ "action": "reset", "at_ms": now_ms })
            }
            Change::TagGenre { project, genre } => {
                let project = project
                    .as_deref()
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .unwrap_or(open_project)
                    .to_owned();
                self.tag_genre(&project, genre);
                serde_json::json!({ "action": "tag_genre", "project": project, "genre": self.genres.get(&project) })
            }
        })
    }
}

impl Corrections {
    /// Puts the human's pins into suggestions made from the profile: a pinned tempo, time
    /// signature, key or scale replaces the learnt one; a pinned parameter of the device asked
    /// for, its hint; `role:<role>` the first instrument for that part; `mix:level` the level;
    /// `device:<kind>` `prefer` moves it first and `avoid` takes it out and says why.
    pub fn apply_to_suggestions(&self, s: &mut Suggestions) {
        let why = |p: &Pin| match &p.note {
            Some(n) => format!("pinned by the human: \"{n}\""),
            None => "pinned by the human".to_owned(),
        };
        let hint = |v: f64, evidence: usize| Hint {
            value: v,
            min: v,
            max: v,
            evidence,
            confidence: Confidence::High,
        };
        let pick = |name: &str, p: &Pin, evidence: usize| Pick {
            name: name.to_owned(),
            evidence,
            confidence: Confidence::High,
            why: why(p),
        };
        for pin in &self.pins {
            let num = pin.value.as_f64();
            let word = pin.value.as_str();
            let (area, rest) = pin.key.split_once(':').unwrap_or((pin.key.as_str(), ""));
            match (area, num, word) {
                ("tempo", Some(v), _) => {
                    let ev = s.project.tempo_bpm.as_ref().map_or(0, |h| h.evidence);
                    s.project.tempo_bpm = Some(hint(v, ev));
                }
                ("time_signature", _, Some(w)) => s.project.time_signature = Some(pick(w, pin, 0)),
                ("key", _, Some(w)) => s.project.key = Some(pick(w, pin, 0)),
                ("scale", _, Some(w)) => s.project.scale = Some(pick(w, pin, 0)),
                ("mix", Some(v), _) if rest == "level" => {
                    let ev = s.volume_db.as_ref().map_or(0, |h| h.evidence);
                    s.volume_db = Some(hint(v, ev));
                }
                ("param", Some(v), _) => {
                    let Some((kind, param)) = rest.split_once('/') else {
                        continue;
                    };
                    if let Some(d) = s.device.as_mut().filter(|d| d.kind == kind) {
                        let ev = d.params.get(param).map_or(0, |h| h.evidence);
                        d.params.insert(param.to_owned(), hint(v, ev));
                    }
                }
                ("role", _, Some(kind)) => {
                    let asked = s.request.role.as_deref().map(|r| r.trim().to_lowercase());
                    if asked.as_deref() == Some(rest) {
                        s.instruments.retain(|i| i.name != kind);
                        s.instruments.insert(0, pick(kind, pin, 0));
                    }
                }
                ("device", _, Some("prefer")) => {
                    if let Some(i) = s.instruments.iter().position(|p| p.name == rest) {
                        let mut p = s.instruments.remove(i);
                        p.confidence = Confidence::High;
                        p.why = why(pin);
                        s.instruments.insert(0, p);
                    }
                }
                ("device", _, Some("avoid")) => {
                    s.instruments.retain(|p| p.name != rest);
                    s.chains.retain(|c| !c.name.split(" > ").any(|k| k == rest));
                    s.avoid.retain(|a| a.what != rest);
                    s.avoid.insert(
                        0,
                        Avoid {
                            what: rest.to_owned(),
                            why: why(pin),
                            confidence: Confidence::High,
                        },
                    );
                }
                _ => {}
            }
        }
    }
}

/// The profile learnt from `entries` in the scope `c` gives for `project` / `genre`, with the
/// human's forgets applied. Learns the whole log: callers that ask often keep a scoped
/// [`TasteBuilder`] instead.
pub fn corrected_profile(
    entries: &[Entry],
    c: &Corrections,
    project: Option<&str>,
    genre: Option<&str>,
) -> TasteProfile {
    let mut b = TasteBuilder::scoped(c.scope(project, genre));
    b.catch_up(entries);
    let mut p = b.profile();
    c.apply(&mut p);
    p
}

/// Everything learnt about the human's taste, in one JSON document they can keep: the profile
/// (corrected), its brief and the corrections.
pub fn export(p: &TasteProfile, c: &Corrections, now_ms: u64) -> Value {
    serde_json::json!({
        "exported_ms": now_ms,
        "brief": crate::brief::brief(p, c),
        "profile": p,
        "corrections": c,
    })
}

/// Deletes what was learnt: the whole action log (rotated files included, through
/// [`privacy::forget_for`], so `taste.md` goes too) and the corrections, then starts afresh
/// with a reset just after, so the open project is not learnt back from what came before.
pub fn delete_all(
    session: &mut Session,
    actor: &Actor,
    source: Source,
    log: &Path,
) -> std::io::Result<privacy::Forgotten> {
    let gone = privacy::forget_for(session, actor, source, log, 0, u64::MAX)?;
    if let Some(dir) = log.parent() {
        let _ = std::fs::remove_file(dir.join(EXPORT_FILE));
    }
    Corrections {
        reset_at_ms: Some(crate::now_ms() + 1),
        ..Default::default()
    }
    .save(log)?;
    Ok(gone)
}

/// Where an export is written in the data folder.
pub const EXPORT_FILE: &str = "taste_export.json";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::taste::{Count, DeviceTaste, Feedback, ParamTaste, Stats};
    use serde_json::json;

    #[test]
    fn forgetting_covers_what_is_under_a_key() {
        assert!(covers("device:fx.delay", "device:fx.delay"));
        assert!(covers("device:fx.delay", "param:fx.delay/mix"));
        assert!(covers("device:fx.delay", "preset:fx.delay/Tape"));
        assert!(!covers("device:fx.delay", "param:fx.delayer/mix"));
        assert!(!covers("device:fx.delay", "device:fx.delayer"));
        assert!(covers("said", "said:12"));
        assert!(covers("mix", "mix:level"));
        assert!(!covers("said:1", "said:12"));
        assert!(!covers("tempo", "time_signature"));
        assert!(covers("device:fx.delay", "adjust:param:fx.delay/mix"));
        assert!(covers("device:fx.eq", "eq:fx.eq") && !covers("device:fx.eq", "eq:fx.eq2"));
        assert!(covers("adjust", "adjust:mix:level"));
    }

    #[test]
    fn pins_forgets_and_resets() {
        let mut c = Corrections::default();
        c.pin("tempo", json!(124), Some("always 124".into()), 1);
        c.pin("tempo", json!(126), None, 2);
        assert_eq!(c.pins.len(), 1);
        assert_eq!(c.pinned_f64("tempo"), Some(126.0));
        c.pin("param:fx.delay/mix", json!(0.2), None, 3);
        c.forget("device:fx.delay", 4);
        assert!(
            c.pinned("param:fx.delay/mix").is_none(),
            "a forget drops pins under it"
        );
        assert!(c.is_forgotten("preset:fx.delay/Tape"));
        c.pin("device:fx.delay", json!("prefer"), None, 5);
        assert!(
            !c.is_forgotten("device:fx.delay"),
            "pinning takes a forget back"
        );
        assert!(c.unset("device:fx.delay"));
        assert!(!c.unset("device:fx.delay"));
        c.forget("key", 6);
        c.reset(7);
        assert_eq!(c.reset_at_ms, Some(7));
        assert!(c.forgotten.is_empty() && c.pinned_f64("tempo").is_some());
    }

    #[test]
    fn genres_scope_to_their_projects() {
        let mut c = Corrections::default();
        c.tag_genre("Night Drive", " Techno ");
        c.tag_genre("Warehouse", "techno");
        c.tag_genre("Clouds", "ambient");
        let s = c.scope(None, Some("TECHNO"));
        assert_eq!(c.genre_of("Warehouse"), Some("techno"));
        assert_eq!(s.projects, ["Night Drive", "Warehouse"]);
        assert_eq!(c.scope(Some("Clouds"), None).projects, ["Clouds"]);
        assert_eq!(
            c.scope(Some("Warehouse"), Some("techno")).projects,
            ["Warehouse"]
        );
        assert!(
            !c.scope(None, Some("jazz")).projects.is_empty(),
            "nothing, not everything"
        );
        assert!(c.scope(Some("Clouds"), Some("techno")).projects[0].starts_with('\u{0}'));
        c.tag_genre("Clouds", "");
        assert!(c.genre_projects("ambient").is_empty());
        c.reset(9);
        assert_eq!(c.scope(None, None).since_ms, Some(9));
    }

    #[test]
    fn genres_are_read_from_templates_and_the_human_tags_win() {
        let ev = |seq: u64, project: &str, what: &str, detail: Value| Entry {
            seq,
            at_ms: seq,
            actor: Actor::human(),
            source: Source::Ui,
            action: studio_core::Action::Event {
                what: what.into(),
                detail,
            },
            project: project.into(),
            tempo_bpm: 120.0,
        };
        let entries = [
            ev(
                1,
                "House Starter",
                "template_new",
                json!({ "template": "House", "genre": "House" }),
            ),
            ev(
                2,
                "House Starter",
                "template_new",
                json!({ "template": "House" }),
            ),
            ev(2, "My Track", "project_saved", json!({})),
            ev(3, "Other", "project_open", json!({})),
            ev(
                4,
                "Lofi Starter",
                "template_new",
                json!({ "template": "Lofi" }),
            ),
        ];
        let mut c = Corrections::default();
        c.infer_genres(&entries);
        assert_eq!(c.genre_of("House Starter"), Some("house"));
        assert_eq!(
            c.genre_of("My Track"),
            Some("house"),
            "saved under another name"
        );
        assert_eq!(c.genre_of("Other"), None);
        assert_eq!(
            c.genre_of("Lofi Starter"),
            None,
            "a template without a genre"
        );
        assert_eq!(
            c.scope(None, Some("house")).projects,
            ["House Starter", "My Track"]
        );
        // The human's word wins: a tag, or taking one away.
        c.tag_genre("My Track", "garage");
        c.tag_genre("House Starter", "");
        assert_eq!(c.genre_projects("house"), Vec::<String>::new());
        assert_eq!(c.genre_of("My Track"), Some("garage"));
        assert_eq!(c.genres["House Starter"], "", "kept as untagged");
        // The song's own info says its genre.
        let info = Entry {
            seq: 9,
            at_ms: 9,
            actor: Actor::human(),
            source: Source::Ui,
            action: studio_core::Action::Command {
                command: studio_core::Command::SetProjectInfo {
                    artist: None,
                    genre: Some("Lo-fi".into()),
                    key: None,
                    notes: None,
                    tags: None,
                },
                outcome: Default::default(),
                joins: None,
            },
            project: "Beat".into(),
            tempo_bpm: 80.0,
        };
        let mut d = Corrections::default();
        d.infer_genres(&[info]);
        assert_eq!(d.genre_of("Beat"), Some("lo-fi"));
        let saved: Corrections = serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
        assert!(
            saved.inferred_genres.is_empty(),
            "inferred genres are not saved"
        );
    }

    #[test]
    fn applying_drops_forgotten_facts_from_the_profile() {
        let mut p = TasteProfile {
            tempo: Stats::of(&[120.0]),
            ..Default::default()
        };
        let mut delay = DeviceTaste {
            kind: "fx.delay".into(),
            ..Default::default()
        };
        delay.params.insert("mix".into(), ParamTaste::default());
        let mut synth = DeviceTaste {
            kind: "synth.mono".into(),
            ..Default::default()
        };
        synth.params.insert("cutoff".into(), ParamTaste::default());
        synth.params.insert("res".into(), ParamTaste::default());
        p.devices = vec![delay, synth];
        p.mix.track_effects = vec![Count {
            name: "fx.delay".into(),
            count: 2,
        }];
        p.feedback = vec![Feedback {
            seq: 3,
            at_ms: 0,
            by: "human".into(),
            text: "too wet".into(),
            about: None,
            sentiment: None,
        }];
        let mut c = Corrections::default();
        c.forget("tempo", 1);
        c.forget("device:fx.delay", 1);
        c.forget("param:synth.mono/res", 1);
        c.forget("said:3", 1);
        c.apply(&mut p);
        assert!(p.tempo.is_none());
        assert_eq!(p.devices.len(), 1);
        assert_eq!(p.devices[0].params.keys().collect::<Vec<_>>(), ["cutoff"]);
        assert!(p.mix.track_effects.is_empty() && p.feedback.is_empty());
    }

    #[test]
    fn changes_as_the_ui_and_agents_send_them() {
        let mut c = Corrections::default();
        let ch: Change =
            serde_json::from_value(json!({ "action": "pin", "key": "tempo", "value": 120 }))
                .unwrap();
        let done = c.change(&ch, "Song", 5).unwrap();
        assert_eq!(
            done,
            json!({ "action": "pin", "key": "tempo", "value": 120 })
        );
        let tag: Change =
            serde_json::from_value(json!({ "action": "tag_genre", "genre": "House" })).unwrap();
        assert_eq!(c.change(&tag, "Song", 6).unwrap()["project"], "Song");
        assert_eq!(c.genres["Song"], "house");
        let bad = Change::Pin {
            key: " ".into(),
            value: json!(1),
            note: None,
        };
        assert!(c.change(&bad, "Song", 7).is_err());
        let bad = Change::Pin {
            key: "tempo".into(),
            value: json!([1]),
            note: None,
        };
        assert!(c.change(&bad, "Song", 7).is_err());
        assert!(c
            .change(&Change::Unset { key: "key".into() }, "Song", 8)
            .is_err());
    }

    #[test]
    fn pins_go_into_suggestions() {
        use crate::suggest::{suggest, Request};
        let mut p = TasteProfile {
            tempo: Stats::of(&[100.0, 104.0]),
            ..Default::default()
        };
        p.roles.push(crate::taste::RoleTaste {
            role: "bass".into(),
            tracks: 2,
            instruments: vec![Count {
                name: "synth.mono".into(),
                count: 2,
            }],
            ..Default::default()
        });
        let mut c = Corrections::default();
        c.pin("tempo", json!(128), None, 1);
        c.pin("key", json!("F minor"), Some("dark".into()), 1);
        c.pin("role:bass", json!("synth.fm4"), None, 1);
        c.pin("device:synth.mono", json!("avoid"), None, 1);
        let req = Request {
            role: Some("Bass".into()),
            kind: None,
        };
        let mut s = suggest(&p, &req);
        assert_eq!(s.instruments[0].name, "synth.mono", "learnt first");
        c.apply_to_suggestions(&mut s);
        assert_eq!(s.project.tempo_bpm.as_ref().unwrap().value, 128.0);
        assert_eq!(s.project.tempo_bpm.as_ref().unwrap().evidence, 2);
        let key = s.project.key.as_ref().unwrap();
        assert_eq!(
            (key.name.as_str(), key.why.as_str()),
            ("F minor", "pinned by the human: \"dark\"")
        );
        assert_eq!(s.instruments[0].name, "synth.fm4");
        assert!(s.instruments.iter().all(|i| i.name != "synth.mono"));
        assert_eq!(s.avoid[0].what, "synth.mono");
    }

    #[test]
    fn deleting_all_starts_afresh() {
        use studio_core::{Command, Project};
        let dir = std::env::temp_dir().join(format!("studio-corr-del-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = dir.join("actions.jsonl");
        let mut s = Session::new(Project::default())
            .with_sink(Box::new(crate::ActionLog::open(&log).unwrap()));
        s.execute(&Actor::human(), Source::Ui, Command::SetTempo { bpm: 99.0 })
            .unwrap();
        let add = Command::AddTrack {
            name: "Bass".into(),
            kind: studio_core::TrackKind::Instrument,
            color: None,
            index: None,
        };
        s.execute(&Actor::human(), Source::Ui, add).unwrap();
        let mut c = Corrections::default();
        c.pin("tempo", json!(120), None, 1);
        c.save(&log).unwrap();
        let entries = crate::read_all_rotated(&log).unwrap();
        assert_eq!(
            corrected_profile(&entries, &c, None, None)
                .tempo
                .unwrap()
                .median,
            99.0
        );
        let bundle = export(&corrected_profile(&entries, &c, None, None), &c, 3);
        assert_eq!(bundle["corrections"]["pins"][0]["key"], "tempo");

        delete_all(&mut s, &Actor::human(), Source::Ui, &log).unwrap();
        let fresh = Corrections::load(&log);
        assert!(fresh.pins.is_empty() && fresh.reset_at_ms.is_some());
        let entries = crate::read_all_rotated(&log).unwrap();
        assert_eq!(entries.len(), 1, "only the forget's own event");
        let p = corrected_profile(&entries, &fresh, None, None);
        assert!(p.tempo.is_none(), "the open project is not learnt back");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn saved_and_loaded_next_to_the_log() {
        let dir = std::env::temp_dir().join(format!("studio-corr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = dir.join("actions.jsonl");
        assert!(Corrections::load(&log).is_empty());
        let mut c = Corrections::default();
        c.pin("key", json!("A minor"), None, 1);
        c.tag_genre("Song", "house");
        c.save(&log).unwrap();
        assert_eq!(Corrections::load(&log), c);
        assert!(dir.join(FILE).exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
