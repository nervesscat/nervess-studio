//! `apply_taste`: agent tools that make something new (a track, an effect) can take their
//! defaults from the human's taste instead of the device's factory values. What an agent passes
//! always wins; taste fills only what it left out, and the reply says what it filled.
//!
//! The values are the profile's recent ones, the human's pins first (`param:<kind>/<param>`,
//! `role:<role>` for an instrument, `mix:level` for a fader), never what they told it to forget,
//! and clamped to the device's own parameter ranges.

use crate::{catalog, Ctx};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use studio_device::{DeviceRole, Unit};
use studio_log::corrections::Corrections;
use studio_log::suggest::{self, Request};
use studio_log::taste::TasteProfile;

/// Parameters need this many kept devices before taste sets them.
const MIN_SETTLED: usize = 1;

/// The human's taste as defaults.
pub struct Taste {
    profile: TasteProfile,
    corrections: Corrections,
}

/// What taste chose for a new track.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TrackTaste {
    /// An instrument kind.
    pub instrument: Option<String>,
    pub volume_db: Option<f32>,
    pub pan: Option<f32>,
}

/// Whether the call asked for taste.
pub fn wanted(a: &Value) -> bool {
    a.get("apply_taste")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// The schema property every tool with the option shares.
pub fn schema() -> Value {
    json!({ "type": "boolean", "description": "Fill what you leave out from the human's taste (instrument, settled parameters, level, pan: get_taste lists them); what you pass wins. Default false" })
}

impl Taste {
    pub fn load(ctx: &Ctx) -> Taste {
        Taste {
            profile: super::taste::profile(ctx),
            corrections: Corrections::load(&super::taste::log_path(ctx)),
        }
    }

    pub fn new(profile: TasteProfile, corrections: Corrections) -> Taste {
        let mut profile = profile;
        corrections.apply(&mut profile);
        Taste {
            profile,
            corrections,
        }
    }

    /// Where the human leaves `kind`'s parameters, clamped to the device's ranges (choices and
    /// toggles rounded to one of theirs). Unknown kinds and parameters are skipped.
    pub fn params(&self, kind: &str) -> BTreeMap<String, f32> {
        let mut out = BTreeMap::new();
        let Some(info) = catalog::info(kind) else {
            return out;
        };
        let learnt = self.profile.device(kind);
        for p in info.params {
            let key = format!("param:{kind}/{}", p.id);
            let value = self.corrections.pinned_f64(&key).or_else(|| {
                learnt
                    .and_then(|d| d.params.get(p.id))
                    .and_then(|t| t.settled.as_ref())
                    .filter(|s| s.count >= MIN_SETTLED)
                    .map(|s| s.recent)
            });
            let Some(v) = value.filter(|v| v.is_finite()) else {
                continue;
            };
            let mut v = (v as f32).clamp(p.min.min(p.max), p.max.max(p.min));
            if matches!(p.unit, Unit::Choice | Unit::Toggle) {
                v = v.round();
            }
            out.insert(p.id.to_string(), v);
        }
        out
    }

    /// Tempo and time signature (as `"4/4"`) for a song: the human's pins, else where they are
    /// lately; none without evidence.
    pub fn song(&self) -> (Option<f64>, Option<String>) {
        let mut s = suggest::suggest(&self.profile, &Request::default());
        self.corrections.apply_to_suggestions(&mut s);
        let tempo = s
            .project
            .tempo_bpm
            .map(|h| h.value)
            .filter(|v| v.is_finite())
            .map(|v| v.round().clamp(20.0, 999.0));
        (tempo, s.project.time_signature.map(|p| p.name))
    }

    /// Instrument, level and pan for a new track playing `role` (bass, pad...), or for a track
    /// in general without one.
    pub fn track(&self, role: Option<&str>) -> TrackTaste {
        let s = suggest::suggest(
            &self.profile,
            &Request {
                role: role.map(str::to_owned),
                kind: None,
            },
        );
        let avoided =
            |kind: &str| self.corrections.pinned_str(&format!("device:{kind}")) == Some("avoid");
        let pinned_inst = role
            .and_then(|r| self.corrections.pinned_str(&format!("role:{r}")))
            .and_then(|q| catalog::resolve_kind(Some(DeviceRole::Instrument), q).ok())
            .map(|i| i.kind.to_string());
        let instrument = pinned_inst.or_else(|| {
            s.instruments
                .iter()
                .map(|p| p.name.as_str())
                .find(|k| {
                    !avoided(k)
                        && catalog::info(k).is_some_and(|i| i.role == DeviceRole::Instrument)
                })
                .map(str::to_owned)
        });
        let volume_db = self
            .corrections
            .pinned_f64("mix:level")
            .or(s.volume_db.as_ref().map(|h| h.value))
            .or(self
                .profile
                .mix
                .track_volume_db
                .as_ref()
                .map(|st| st.recent))
            .filter(|v| v.is_finite())
            .map(|v| (v as f32).clamp(-60.0, 6.0));
        let pan = s
            .pan
            .as_ref()
            .map(|h| h.value)
            .filter(|v| v.is_finite())
            .map(|v| (v as f32).clamp(-1.0, 1.0));
        TrackTaste {
            instrument,
            volume_db,
            pan,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_log::taste::{Count, DeviceTaste, ParamTaste, RoleTaste, Stats};

    fn profile() -> TasteProfile {
        let mut p = TasteProfile::default();
        let mut delay = DeviceTaste {
            kind: "fx.delay".into(),
            added: 2,
            kept: 2,
            kept_ratio: 1.0,
            recent_kept_ratio: 1.0,
            ..Default::default()
        };
        let info = catalog::info("fx.delay").unwrap();
        let first = &info.params[0];
        delay.params.insert(
            first.id.into(),
            ParamTaste {
                settled: Stats::of(&[(first.max + 1000.0) as f64]),
                human_tweaks: 3,
            },
        );
        delay.params.insert(
            "not_a_param".into(),
            ParamTaste {
                settled: Stats::of(&[0.5]),
                human_tweaks: 0,
            },
        );
        p.devices.push(delay);
        p.roles.push(RoleTaste {
            role: "bass".into(),
            tracks: 3,
            instruments: vec![Count {
                name: "synth.basic".into(),
                count: 3,
            }],
            volume_db: Stats::of(&[-9.0, -8.0, -7.0]),
            ..Default::default()
        });
        p
    }

    #[test]
    fn settled_params_are_clamped_to_the_device_and_pins_win() {
        let info = catalog::info("fx.delay").unwrap();
        let first = &info.params[0];
        let t = Taste::new(profile(), Corrections::default());
        let params = t.params("fx.delay");
        assert_eq!(params.len(), 1, "unknown params skipped: {params:?}");
        assert_eq!(params[first.id], first.max.max(first.min));
        assert!(t.params("fx.nothing").is_empty());

        let mut c = Corrections::default();
        let pinned = (first.min + first.max) / 2.0;
        c.pin(
            &format!("param:fx.delay/{}", first.id),
            json!(pinned),
            None,
            1,
        );
        assert_eq!(
            Taste::new(profile(), c).params("fx.delay")[first.id],
            pinned
        );

        let mut c = Corrections::default();
        c.forget("device:fx.delay", 1);
        assert!(Taste::new(profile(), c).params("fx.delay").is_empty());
    }

    #[test]
    fn a_track_for_a_role_takes_its_instrument_and_level() {
        let t = Taste::new(profile(), Corrections::default());
        let bass = t.track(Some("bass"));
        assert_eq!(bass.instrument.as_deref(), Some("synth.basic"));
        assert_eq!(bass.volume_db, Some(-8.0));
        let mut c = Corrections::default();
        c.pin("role:bass", json!("fm4"), None, 1);
        c.pin("mix:level", json!(-12), None, 1);
        let bass = Taste::new(profile(), c).track(Some("bass"));
        assert_eq!(bass.instrument.as_deref(), Some("synth.fm4"));
        assert_eq!(bass.volume_db, Some(-12.0));
        assert_eq!(
            Taste::new(TasteProfile::default(), Corrections::default()).track(None),
            TrackTaste::default()
        );
    }

    #[test]
    fn tools_with_apply_taste_follow_the_human() {
        use studio_core::{Actor, Command, Project, Session, Source, TrackKind};
        let dir = std::env::temp_dir().join(format!("studio-mcp-apply-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = studio_log::ActionLog::open(dir.join("actions.jsonl")).unwrap();
        let mut session = Session::new(Project::default()).with_sink(Box::new(log));
        let h = Actor::human();
        let mut run = |c: Command| session.execute(&h, Source::Ui, c).unwrap().created;
        let t = run(Command::AddTrack {
            name: "Bass".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        })[0];
        let inst = run(Command::SetInstrument {
            track: t,
            kind: "synth.fm4".into(),
            name: None,
        })[0];
        let fm = catalog::info("synth.fm4").unwrap();
        let smooth = |p: &&studio_device::ParamInfo| !matches!(p.unit, Unit::Choice | Unit::Toggle);
        let p0 = fm.params.iter().find(smooth).unwrap();
        let want = p0.min + (p0.max - p0.min) * 0.25;
        run(Command::SetParam {
            device: inst,
            param: p0.id.into(),
            value: want,
        });
        run(Command::SetTrackVolume {
            track: t,
            volume_db: -11.0,
        });
        let fx = run(Command::AddEffect {
            track: Some(t),
            kind: "fx.delay".into(),
            name: None,
            index: None,
        })[0];
        let d0 = catalog::info("fx.delay")
            .unwrap()
            .params
            .iter()
            .find(smooth)
            .unwrap();
        let dwant = d0.min + (d0.max - d0.min) * 0.75;
        run(Command::SetParam {
            device: fx,
            param: d0.id.into(),
            value: dwant,
        });
        let mut ctx = Ctx::new(&mut session, Actor::agent("test"), dir.clone());
        let call = |ctx: &mut Ctx, name: &str, a: Value| {
            let tool = crate::tools::all()
                .into_iter()
                .find(|t| t.name == name)
                .unwrap();
            (tool.call)(ctx, &a).unwrap()
        };

        // A song set with taste takes the human's tempo; a pin wins over it.
        let out = call(
            &mut ctx,
            "set_song",
            json!({ "name": "New", "apply_taste": true }),
        );
        assert_eq!(out["taste_applied"]["tempo"], 120.0, "{out}");
        assert_eq!(out["taste_applied"]["time_signature"], "4/4");
        let log = super::super::taste::log_path(&ctx);
        let mut c = Corrections::default();
        c.pin("tempo", json!(87), None, 1);
        c.save(&log).unwrap();
        let out = call(&mut ctx, "set_song", json!({ "apply_taste": true }));
        assert_eq!(out["tempo"], 87.0, "{out}");
        let out = call(
            &mut ctx,
            "set_song",
            json!({ "tempo": 101, "apply_taste": true }),
        );
        assert_eq!(out["tempo"], 101.0, "what the agent passes wins");
        std::fs::remove_file(studio_log::corrections::path_for(&log)).unwrap();

        let out = call(
            &mut ctx,
            "create_track",
            json!({ "name": "Sub Bass", "apply_taste": true }),
        );
        assert_eq!(out["instrument"]["kind"], "synth.fm4", "{out}");
        assert_eq!(out["taste_applied"]["role"], "bass");
        assert_eq!(out["taste_applied"]["volume_db"], -11.0);
        let track = ctx
            .session
            .project()
            .track(out["track"].as_u64().unwrap())
            .unwrap();
        assert_eq!(track.bus.volume_db, -11.0);
        let got = track.instrument.as_ref().unwrap().params[p0.id];
        assert!((got - want).abs() < 1e-4, "{got} vs {want}");

        // What the agent passes wins; without the option nothing is filled.
        let out = call(
            &mut ctx,
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "volume_db": -3, "apply_taste": true }),
        );
        assert_eq!(out["instrument"]["kind"], "synth.basic");
        assert!(out["taste_applied"].get("volume_db").is_none());
        let out = call(&mut ctx, "create_track", json!({ "name": "Bass" }));
        assert!(out.get("taste_applied").is_none() && out.get("instrument").is_none());

        let out = call(
            &mut ctx,
            "add_effect",
            json!({ "track": t, "effect": "delay", "apply_taste": true }),
        );
        assert!(out["taste_applied"]["params"][d0.id].is_number(), "{out}");
        let dev = ctx
            .session
            .project()
            .device(out["device"].as_u64().unwrap())
            .unwrap();
        assert!((dev.params[d0.id] - dwant).abs() < 1e-4);
        // Named as the device shows it, the agent's value still wins.
        let given = json!({ "track": t, "effect": "delay", "apply_taste": true, "params": { d0.name: d0.min } });
        let out = call(&mut ctx, "add_effect", given);
        assert!(
            out.get("taste_applied").is_none(),
            "the agent set the only learnt param"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
