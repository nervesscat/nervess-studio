//! Project files: `GET/POST /api/files/...` (new, open, save, save-as, recent). Not built yet.

use crate::state::AppState;
use axum::Router;

pub fn router() -> Router<AppState> {
    Router::new()
}
