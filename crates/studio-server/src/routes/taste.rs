//! The human's taste as the UI shows it: the profile agents read (`taste_profile` over MCP),
//! its brief (the keyed facts of `get_taste`, the human's pins and forgets applied), the
//! corrections themselves, plus the fate of each recent agent edit (kept, adjusted, reverted,
//! undone).
//!
//! `GET /api/taste?edits=&project=&genre=` → `{profile, brief, corrections, scope, edits}`.

use crate::state::AppState;
use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use studio_log::brief;
use studio_log::corrections::Corrections;
use studio_log::taste::TasteBuilder;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/taste", get(get_taste))
}

#[derive(Deserialize)]
struct TasteQuery {
    /// Recent agent edits listed with their fates (default 100).
    edits: Option<usize>,
    /// Learn only from this project.
    project: Option<String>,
    /// Learn only from the projects tagged with this genre.
    genre: Option<String>,
}

async fn get_taste(State(st): State<AppState>, Query(q): Query<TasteQuery>) -> Json<Value> {
    let path = st.studio.lock().unwrap().data_dir.join("actions.jsonl");
    let limit = q.edits.unwrap_or(100).min(1_000);
    let out = tokio::task::spawn_blocking(move || {
        let entries = studio_log::read_all_rotated(&path).unwrap_or_default();
        let c = Corrections::load(&path);
        let scope = c.scope(q.project.as_deref(), q.genre.as_deref());
        let mut b = TasteBuilder::scoped(scope.clone());
        b.catch_up(&entries);
        let learnt = b.profile();
        let brief = brief::brief(&learnt, &c);
        let mut profile = learnt;
        c.apply(&mut profile);
        let fates = b.fates();
        let start = fates.len().saturating_sub(limit);
        json!({ "profile": profile, "brief": brief, "corrections": c, "scope": scope,
                "edits": &fates[start..] })
    })
    .await
    .unwrap_or(Value::Null);
    Json(out)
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
    async fn taste_profile_and_edit_fates() {
        let dir = std::env::temp_dir().join(format!("studio-http-taste-{}", std::process::id()));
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
                let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
                serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null)
            }
        };
        let add = json!({ "commands": [{ "type": "add_track", "name": "Bass", "kind": "instrument", "color": null, "index": null }] });
        call("POST", "/api/commands", Some(add)).await;
        let t = call("GET", "/api/taste?edits=5", None).await;
        assert!(t["profile"]["span"]["human_actions"].as_u64().unwrap() >= 1);
        assert!(t["profile"]["devices"].is_array());
        assert_eq!(t["edits"], json!([]));
        assert!(t["brief"]["facts"].is_array());
        assert_eq!(t["corrections"]["pins"], json!([]));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
