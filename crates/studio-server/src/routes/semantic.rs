//! Semantic sound controls for the UI's macro strip: the adjectives, what each would move on a
//! device, and applying one as a single undoable `SetParams` (the same mapping the MCP's
//! `apply_adjective` uses).

use super::error;
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use studio_core::{Actor, Command, Id, Project, Source};
use studio_semantic::Adjective;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/adjectives", get(get_adjectives))
        .route("/api/adjective", post(post_adjective))
}

fn find_device(p: &Project, id: Id) -> Option<&studio_core::Device> {
    p.tracks
        .iter()
        .flat_map(|t| t.instrument.iter().chain(t.bus.effects.iter()))
        .chain(p.master.effects.iter())
        .find(|d| d.id == id)
}

#[derive(Deserialize)]
struct AdjectivesQuery {
    /// With a device: which adjectives move something on it, from where it is now.
    device: Option<Id>,
}

/// `[{id, label, description, available?, steps_left?}]`: with `?device=`, whether the word
/// would move anything on that device, how many more steps it has (up to 8) and its `position`
/// along the word's axis (0..1).
async fn get_adjectives(State(st): State<AppState>, Query(q): Query<AdjectivesQuery>) -> Response {
    let s = st.studio.lock().unwrap();
    let target = match q.device {
        None => None,
        Some(id) => {
            let Some(d) = find_device(s.session.project(), id) else {
                return error(StatusCode::NOT_FOUND, format!("no device {id}"));
            };
            let Some(info) = studio_engine::device_info(&d.kind) else {
                return error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("unknown kind {}", d.kind),
                );
            };
            Some((info, d.params.clone()))
        }
    };
    let list: Vec<Value> = Adjective::ALL
        .iter()
        .map(|&a| {
            let mut v = json!({ "id": a.id(), "label": a.label(), "description": a.description() });
            if let Some((info, params)) = &target {
                let left = studio_semantic::steps_left(info, params, a, 8);
                v["available"] = json!(left > 0);
                v["steps_left"] = json!(left);
                if let Some(pos) = studio_semantic::position(info, params, a) {
                    v["position"] = json!((pos * 100.0).round() / 100.0);
                }
            }
            v
        })
        .collect();
    Json(json!(list)).into_response()
}

#[derive(Deserialize)]
struct AdjectiveBody {
    /// One device; or else every enabled device of `track`, or of the master chain when
    /// `master` is set.
    device: Option<Id>,
    track: Option<Id>,
    #[serde(default)]
    master: bool,
    /// An adjective, or a phrase: "a bit brighter and much wider".
    adjective: String,
    #[serde(default = "one")]
    amount: f32,
    #[serde(default)]
    dry_run: bool,
    /// Instead of a step: move to this position (0..1) along one adjective's axis.
    to: Option<f32>,
    /// With a group `track`: also every track inside the group.
    #[serde(default)]
    children: bool,
}

fn one() -> f32 {
    1.0
}

/// Applies an adjective (or a phrase of them) to a device or a whole chain:
/// `{adjective, changes: [{param, name, unit, from, to}], devices: [{device, changes,
/// at_limit}]}`; `changes` lists every device's. One undo step; when nothing answers to it,
/// nothing changes and the lists are empty.
async fn post_adjective(State(st): State<AppState>, Json(b): Json<AdjectiveBody>) -> Response {
    let Some(phrase) = Adjective::parse_phrase(&b.adjective) else {
        return error(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "“{}” is not a sound word. Try warmer or brighter.",
                b.adjective.trim()
            ),
        );
    };
    if !b.amount.is_finite() || !(-3.0..=3.0).contains(&b.amount) {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "amount is -3..3");
    }
    let steps: Vec<(Adjective, f32)> = phrase
        .iter()
        .map(|&(a, k)| (a, (k * b.amount).clamp(-3.0, 3.0)))
        .collect();
    let to = match b.to {
        None => None,
        Some(t) if steps.len() == 1 && (0.0..=1.0).contains(&t) => {
            Some(if steps[0].1 < 0.0 { 1.0 - t } else { t })
        }
        Some(_) => {
            return error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "`to` is 0..1 and takes one adjective",
            )
        }
    };
    let res = {
        let mut s = st.studio.lock().unwrap();
        let p = s.session.project();
        let targets: Vec<&studio_core::Device> = match (b.device, b.track, b.master) {
            (Some(id), None, false) => match find_device(p, id) {
                Some(d) => vec![d],
                None => return error(StatusCode::NOT_FOUND, format!("no device {id}")),
            },
            (None, Some(t), false) => match p.track(t) {
                Some(t) => {
                    // A group with `children`: also every track inside it, nested included.
                    let inside = |mut g: Option<Id>| {
                        while let Some(id) = g {
                            if id == t.id {
                                return true;
                            }
                            g = p.track(id).and_then(|x| x.group);
                        }
                        false
                    };
                    let mut chain: Vec<&studio_core::Device> =
                        t.instrument.iter().chain(t.bus.effects.iter()).collect();
                    if b.children {
                        for c in p.tracks.iter().filter(|c| c.id != t.id && inside(c.group)) {
                            chain.extend(c.instrument.iter().chain(c.bus.effects.iter()));
                        }
                    }
                    chain.into_iter().filter(|d| !d.bypass).collect()
                }
                None => return error(StatusCode::NOT_FOUND, format!("no track {t}")),
            },
            (None, None, true) => p.master.effects.iter().filter(|d| !d.bypass).collect(),
            _ => {
                return error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "give one of `device`, `track` or `master: true`",
                )
            }
        };
        let mut commands = Vec::new();
        let mut per_device = Vec::new();
        let mut all = Vec::new();
        for d in targets {
            let Some(info) = studio_engine::device_info(&d.kind) else {
                continue;
            };
            let (plans, changes) = match to {
                Some(t) => (
                    Vec::new(),
                    studio_semantic::plan_to(info, &d.params, steps[0].0, t),
                ),
                None => studio_semantic::plan_many(info, &d.params, &steps),
            };
            if changes.is_empty() {
                continue;
            }
            commands.push(Command::SetParams {
                device: d.id,
                params: changes
                    .iter()
                    .map(|c| (c.param.to_string(), c.to))
                    .collect(),
            });
            let at_limit: Vec<_> = plans
                .iter()
                .filter(|p| p.exhausted)
                .map(|p| p.adjective.id())
                .collect();
            per_device.push(json!({ "device": d.id, "changes": changes, "at_limit": at_limit }));
            all.extend(changes);
        }
        let mut sends = Vec::new();
        if let (Some(t), None) = (b.track, to) {
            for m in studio_semantic::sends::send_moves(p, t, &steps, &studio_engine::device_info) {
                commands.push(m.command());
                sends.push(json!({ "to": m.return_name, "from_db": m.from_db, "to_db": m.to_db }));
            }
        }
        let run = !b.dry_run && !commands.is_empty();
        let done = if run {
            s.session
                .execute_batch(&Actor::human(), Source::Ui, commands)
                .map(|_| ())
        } else {
            Ok(())
        };
        done.map(|_| (all, per_device, sends, run))
    };
    match res {
        Ok((all, per_device, sends, changed)) => {
            if changed {
                st.changed();
            }
            Json(json!({
                "adjective": steps[0].0.id(),
                "changes": all,
                "devices": per_device,
                "sends": sends,
            }))
            .into_response()
        }
        Err(e) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}

#[cfg(test)]
mod tests {
    use crate::routes;
    use crate::state::{AppState, Studio};
    use crate::transport::{Audio, AudioMode};
    use axum::body::{to_bytes, Body};
    use axum::http::{header, Request, StatusCode};
    use serde_json::{json, Value};
    use studio_core::{Actor, Command, Project, Session, Source, TrackKind};
    use tower::ServiceExt;

    #[tokio::test]
    async fn adjective_applies_as_one_undoable_edit() {
        let dir = std::env::temp_dir().join(format!("studio-http-adj-{}", std::process::id()));
        let mut session = Session::new(Project::default());
        let h = Actor::human();
        let t = session
            .execute(
                &h,
                Source::Ui,
                Command::AddTrack {
                    name: "Bass".into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        let dev = session
            .execute(
                &h,
                Source::Ui,
                Command::SetInstrument {
                    track: t,
                    kind: "synth.basic".into(),
                    name: None,
                },
            )
            .unwrap()
            .created[0];
        let group = session
            .execute(
                &h,
                Source::Ui,
                Command::AddTrack {
                    name: "Synths".into(),
                    kind: TrackKind::Group,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        session
            .execute(
                &h,
                Source::Ui,
                Command::SetTrackGroup {
                    track: t,
                    group: Some(group),
                },
            )
            .unwrap();
        let app = routes::app(AppState::new(
            Studio::new(session, dir),
            Audio::open(AudioMode::Silent),
            None,
        ));
        let call = |method: &'static str, uri: String, body: Option<Value>| {
            let app = app.clone();
            async move {
                let req = Request::builder().method(method).uri(uri);
                let req = match body {
                    Some(b) => req
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(b.to_string())),
                    None => req.body(Body::empty()),
                }
                .unwrap();
                let resp = app.oneshot(req).await.unwrap();
                let status = resp.status();
                let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
                (
                    status,
                    serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
                )
            }
        };
        let (s, list) = call("GET", format!("/api/adjectives?device={dev}"), None).await;
        assert_eq!(s, StatusCode::OK);
        let list = list.as_array().unwrap().clone();
        assert_eq!(list.len(), 8);
        let wider = list.iter().find(|a| a["id"] == "wider").unwrap();
        assert_eq!(wider["available"], false, "a mono basic synth has no width");
        let bright = list.iter().find(|a| a["id"] == "brighter").unwrap();
        assert!(bright["steps_left"].as_u64().unwrap() > 1);
        let pos = bright["position"].as_f64().unwrap();
        assert!(pos > 0.0 && pos < 1.0, "{bright}");

        let (s, v) = call(
            "POST",
            "/api/adjective".into(),
            Some(json!({ "device": dev, "adjective": "brighter" })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let cut = v["changes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["param"] == "cutoff")
            .unwrap()
            .clone();
        assert!(cut["to"].as_f64().unwrap() > 3000.0);
        let (_, p) = call("GET", "/api/project".into(), None).await;
        assert!(p.to_string().contains("cutoff"));
        call("POST", "/api/undo".into(), None).await;
        let (_, p) = call("GET", "/api/project".into(), None).await;
        assert!(!p.to_string().contains("cutoff"), "one undo restores it");

        // A group with children reaches the synth inside it; without, its own empty bus.
        let (_, v) = call(
            "POST",
            "/api/adjective".into(),
            Some(json!({ "track": group, "adjective": "brighter", "children": true, "dry_run": true })),
        )
        .await;
        assert_eq!(v["devices"][0]["device"], json!(dev), "{v}");
        let (_, v) = call(
            "POST",
            "/api/adjective".into(),
            Some(json!({ "track": group, "adjective": "brighter", "dry_run": true })),
        )
        .await;
        assert!(v["devices"].as_array().unwrap().is_empty(), "{v}");

        // To a position on the axis.
        let (s, v) = call(
            "POST",
            "/api/adjective".into(),
            Some(json!({ "device": dev, "adjective": "brighter", "to": 1.0, "dry_run": true })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let cut = v["changes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["param"] == "cutoff")
            .unwrap()
            .clone();
        assert!(cut["to"].as_f64().unwrap() > 15_000.0, "{v}");

        // The whole track, with a phrase, is one undo step too.
        let (s, v) = call(
            "POST",
            "/api/adjective".into(),
            Some(json!({ "track": t, "adjective": "a bit darker and softer" })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["devices"][0]["device"], json!(dev));
        assert!(v["changes"].as_array().unwrap().len() >= 2);
        call("POST", "/api/undo".into(), None).await;
        let (_, p) = call("GET", "/api/project".into(), None).await;
        assert!(!p.to_string().contains("cutoff"));
        let (s, _) = call(
            "POST",
            "/api/adjective".into(),
            Some(json!({ "device": dev, "track": t, "adjective": "warmer" })),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

        let (s, _) = call(
            "POST",
            "/api/adjective".into(),
            Some(json!({ "device": dev, "adjective": "purple" })),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        let (s, _) = call(
            "POST",
            "/api/adjective".into(),
            Some(json!({ "device": 999, "adjective": "warmer" })),
        )
        .await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }
}
