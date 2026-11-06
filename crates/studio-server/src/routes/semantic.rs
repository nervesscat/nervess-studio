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
use studio_core::{Actor, Id, Project, Source};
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

/// `[{id, label, description, available?}]`: `available` (with `?device=`) says whether the word
/// would move anything on that device.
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
                v["available"] = json!(!studio_semantic::plan(info, params, a, 1.0)
                    .changes
                    .is_empty());
            }
            v
        })
        .collect();
    Json(json!(list)).into_response()
}

#[derive(Deserialize)]
struct AdjectiveBody {
    device: Id,
    adjective: String,
    #[serde(default = "one")]
    amount: f32,
    #[serde(default)]
    dry_run: bool,
}

fn one() -> f32 {
    1.0
}

/// Applies an adjective to a device: `{changes: [{param, name, unit, from, to}]}`. One undo step;
/// an adjective that moves nothing changes nothing and answers an empty list.
async fn post_adjective(State(st): State<AppState>, Json(b): Json<AdjectiveBody>) -> Response {
    let Some(adjective) = Adjective::parse(&b.adjective) else {
        return error(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("unknown adjective {:?}", b.adjective),
        );
    };
    if !b.amount.is_finite() || !(-3.0..=3.0).contains(&b.amount) {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "amount is -3..3");
    }
    let res = {
        let mut s = st.studio.lock().unwrap();
        let Some(d) = find_device(s.session.project(), b.device) else {
            return error(StatusCode::NOT_FOUND, format!("no device {}", b.device));
        };
        let Some(info) = studio_engine::device_info(&d.kind) else {
            return error(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("unknown kind {}", d.kind),
            );
        };
        let plan = studio_semantic::plan(info, &d.params, adjective, b.amount);
        match plan.command(b.device) {
            Some(cmd) if !b.dry_run => s
                .session
                .execute(&Actor::human(), Source::Ui, cmd)
                .map(|_| (plan, true)),
            _ => Ok((plan, false)),
        }
    };
    match res {
        Ok((plan, changed)) => {
            if changed {
                st.changed();
            }
            Json(json!({ "adjective": adjective.id(), "changes": plan.changes })).into_response()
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
