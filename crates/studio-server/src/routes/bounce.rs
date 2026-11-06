//! Bounce to WAV: `POST /api/export/wav` (the mix, or per-track stems). Not built yet.

use crate::state::AppState;
use axum::Router;

pub fn router() -> Router<AppState> {
    Router::new()
}
