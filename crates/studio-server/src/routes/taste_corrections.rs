//! The human's say over their taste profile, from the Taste panel. Everything stays on this
//! machine: corrections live in `taste_corrections.json` next to the action log.
//!
//! - `POST /api/taste/correct {action: pin|forget|unset|reset|tag_genre, key?, value?, note?,
//!   project?, genre?}` → `{done, corrections}`; logged as a `taste_corrected` event.
//! - `GET /api/taste/explain?key=&project=&genre=` → why a fact of the brief is so.
//! - `GET /api/taste/export` → the profile, brief and corrections as one JSON download.
//! - `POST /api/taste/delete {confirm?}`: without `confirm` a preview `{preview, entries}`;
//!   with it deletes the whole action log and the corrections → `{deleted}`.

use super::error;
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use studio_core::{Actor, Source};
use studio_log::brief;
use studio_log::corrections::{self, Change, Corrections, CORRECTED_EVENT};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/taste/correct", post(post_correct))
        .route("/api/taste/explain", get(get_explain))
        .route("/api/taste/export", get(get_export))
        .route("/api/taste/delete", post(post_delete))
}

fn log_path(st: &AppState) -> PathBuf {
    st.studio.lock().unwrap().data_dir.join("actions.jsonl")
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

async fn post_correct(State(st): State<AppState>, Json(change): Json<Change>) -> Response {
    let path = log_path(&st);
    // Read under the studio's lock, so two corrections at once do not lose one another.
    let mut s = st.studio.lock().unwrap();
    let mut c = Corrections::load(&path);
    if matches!(change, Change::TagGenre { .. }) {
        // Untagging a project the log says is of a genre is kept as "no genre".
        c.infer_genres(&studio_log::read_all_rotated(&path).unwrap_or_default());
    }
    let open = s.session.project().name.clone();
    let detail = match c.change(&change, &open, now_ms()) {
        Ok(d) => d,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    if let Err(e) = c.save(&path) {
        return error(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    s.session
        .note_event(&Actor::human(), Source::Ui, CORRECTED_EVENT, detail.clone());
    Json(json!({ "done": detail, "corrections": c })).into_response()
}

#[derive(Deserialize)]
struct ExplainQuery {
    key: String,
    project: Option<String>,
    genre: Option<String>,
}

async fn get_explain(State(st): State<AppState>, Query(q): Query<ExplainQuery>) -> Response {
    let path = log_path(&st);
    let out = tokio::task::spawn_blocking(move || {
        let entries = studio_log::read_all_rotated(&path).unwrap_or_default();
        let mut c = Corrections::load(&path);
        c.infer_genres(&entries);
        let scope = c.scope(q.project.as_deref(), q.genre.as_deref());
        let p = super::taste::with_learnt(&path, &scope, &entries, |b| b.profile());
        brief::explain(&p, &c, q.key.trim())
    })
    .await;
    match out {
        Ok(e) => Json(e).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn get_export(State(st): State<AppState>) -> Response {
    let path = log_path(&st);
    let out = tokio::task::spawn_blocking(move || {
        let entries = studio_log::read_all_rotated(&path).unwrap_or_default();
        let c = Corrections::load(&path);
        let mut p =
            super::taste::with_learnt(&path, &c.scope(None, None), &entries, |b| b.profile());
        c.apply(&mut p);
        corrections::export(&p, &c, now_ms())
    })
    .await;
    match out {
        Ok(bundle) => (
            [(
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{}\"", corrections::EXPORT_FILE),
            )],
            Json(bundle),
        )
            .into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct DeleteBody {
    #[serde(default)]
    confirm: bool,
}

async fn post_delete(State(st): State<AppState>, Json(body): Json<DeleteBody>) -> Response {
    let path = log_path(&st);
    if !body.confirm {
        let entries = studio_log::read_all_rotated(&path).map_or(0, |e| e.len());
        return Json(json!({ "preview": true, "entries": entries })).into_response();
    }
    let mut s = st.studio.lock().unwrap();
    match corrections::delete_all(&mut s.session, &Actor::human(), Source::Ui, &path) {
        Ok(gone) => Json(json!({ "deleted": gone })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[cfg(test)]
mod tests {
    use crate::routes;
    use crate::state::{AppState, Studio};
    use crate::transport::Transport;
    use axum::body::{to_bytes, Body};
    use axum::http::{header, Request};
    use serde_json::{json, Value};
    use studio_core::{Project, Session};
    use studio_log::ActionLog;
    use tower::ServiceExt;

    #[tokio::test]
    async fn pin_forget_explain_export_and_delete() {
        let dir = std::env::temp_dir().join(format!("studio-http-tastec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = ActionLog::open(dir.join("actions.jsonl")).unwrap();
        let session = Session::new(Project::default()).with_sink(Box::new(log));
        let app = routes::app(AppState::new(
            Studio::new(session, dir.clone()),
            Transport::new(),
            None,
        ));
        let call = |method: &str, uri: &str, body: Option<Value>| {
            let req = Request::builder().method(method).uri(uri);
            let req = match body {
                Some(b) => req
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(b.to_string())),
                None => req.body(Body::empty()),
            }
            .unwrap();
            let app = app.clone();
            async move {
                let resp = app.oneshot(req).await.unwrap();
                let status = resp.status().as_u16();
                let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
                (
                    status,
                    serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
                )
            }
        };
        let cmds = json!({ "commands": [
            { "type": "set_tempo", "bpm": 101.0 },
            { "type": "add_track", "name": "Bass", "kind": "instrument", "color": null, "index": null }
        ] });
        call("POST", "/api/commands", Some(cmds)).await;
        let (_, t) = call("GET", "/api/taste", None).await;
        let tempo = t["brief"]["facts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["key"] == "tempo")
            .cloned()
            .unwrap();
        assert_eq!(tempo["value"], 101.0);

        let pin = json!({ "action": "pin", "key": "tempo", "value": 128, "note": "club tempo" });
        let (status, done) = call("POST", "/api/taste/correct", Some(pin)).await;
        assert_eq!(status, 200, "{done}");
        assert_eq!(done["corrections"]["pins"][0]["value"], 128);
        let (status, _) = call(
            "POST",
            "/api/taste/correct",
            Some(json!({ "action": "unset", "key": "nothing" })),
        )
        .await;
        assert_eq!(status, 400);

        let (_, e) = call("GET", "/api/taste/explain?key=tempo", None).await;
        assert_eq!(e["fact"]["value"], 128);
        assert_eq!(e["learnt"]["value"], 101.0);

        let (_, t) = call("GET", "/api/taste", None).await;
        assert_eq!(t["corrections"]["pins"][0]["key"], "tempo");
        let (_, ex) = call("GET", "/api/taste/export", None).await;
        assert_eq!(ex["corrections"]["pins"][0]["note"], "club tempo");

        // A project started from a genre template is of that genre, untagged.
        let ev = json!({ "what": "template_new", "detail": { "template": "Dub Starter", "genre": "Dub" } });
        call("POST", "/api/event", Some(ev)).await;
        let (_, t) = call("GET", "/api/taste", None).await;
        let open = t["genres"].as_object().unwrap();
        assert!(open.values().any(|g| g == "dub"), "{t}");

        let (_, preview) = call("POST", "/api/taste/delete", Some(json!({}))).await;
        assert_eq!(preview["preview"], true);
        assert!(preview["entries"].as_u64().unwrap() >= 2);
        let (status, _) = call(
            "POST",
            "/api/taste/delete",
            Some(json!({ "confirm": true })),
        )
        .await;
        assert_eq!(status, 200);
        let (_, t) = call("GET", "/api/taste", None).await;
        assert_eq!(t["brief"]["facts"], json!([]));
        assert_eq!(t["corrections"]["pins"], json!([]));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
