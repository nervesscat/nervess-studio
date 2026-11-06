//! MIDI files: `POST /api/import/midi`, `POST /api/export/midi`. Not built yet.

use crate::state::AppState;
use axum::Router;

pub fn router() -> Router<AppState> {
    Router::new()
}
