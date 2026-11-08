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
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use studio_log::brief;
use studio_log::corrections::Corrections;
use studio_log::taste::{Scope, TasteBuilder};
use studio_log::Entry;

/// Builders kept between requests, per log and scope: each request replays only what was logged
/// since the last (the whole log again after a forget or a rotation), so the Taste views stay
/// cheap on a long log.
static LEARNT: Mutex<Option<HashMap<(PathBuf, Scope), TasteBuilder>>> = Mutex::new(None);

/// Runs `f` on the builder for `log` and `scope`, caught up with `entries` (the whole log).
pub(crate) fn with_learnt<R>(
    log: &Path,
    scope: &Scope,
    entries: &[Entry],
    f: impl FnOnce(&TasteBuilder) -> R,
) -> R {
    let mut slot = LEARNT.lock().unwrap_or_else(|e| e.into_inner());
    let map = slot.get_or_insert_with(HashMap::new);
    let key = (log.to_path_buf(), scope.clone());
    // A handful of scopes is plenty; past that start over rather than grow.
    if map.len() > 16 && !map.contains_key(&key) {
        map.clear();
    }
    let b = map
        .entry(key)
        .or_insert_with(|| TasteBuilder::scoped(scope.clone()));
    b.catch_up(entries);
    f(b)
}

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
        let mut c = Corrections::load(&path);
        c.infer_genres(&entries);
        let scope = c.scope(q.project.as_deref(), q.genre.as_deref());
        let (learnt, fates) = with_learnt(&path, &scope, &entries, |b| (b.profile(), b.fates()));
        let brief = brief::brief(&learnt, &c);
        let mut profile = learnt;
        c.apply(&mut profile);
        let start = fates.len().saturating_sub(limit);
        json!({ "profile": profile, "brief": brief, "corrections": c, "scope": scope,
                "genres": c.all_genres(),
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
        // A second request after more edits learns only the new ones, to the same profile as
        // learning the whole log afresh.
        let more = json!({ "commands": [{ "type": "set_tempo", "bpm": 97.0 }] });
        call("POST", "/api/commands", Some(more)).await;
        let again = call("GET", "/api/taste?edits=5", None).await;
        let entries = studio_log::read_all_rotated(&dir.join("actions.jsonl")).unwrap();
        let fresh = studio_log::taste::TasteProfile::build(&entries);
        assert_eq!(again["profile"], serde_json::to_value(&fresh).unwrap());
        assert_eq!(t["corrections"]["pins"], json!([]));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
