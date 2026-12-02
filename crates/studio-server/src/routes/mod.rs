//! HTTP routes, one module per area. Each module exposes `router()`; add one line in [`app`].

pub mod audio_tools;
pub mod bounce;
pub mod bounce_in_place;
pub mod browse;
pub mod browser;
pub mod controllers;
pub mod copy;
pub mod dawproject;
pub mod demos;
pub mod dev_errors;
pub mod errors;
pub mod export;
pub mod files;
pub mod freeze;
pub mod history;
pub mod inbox;
pub mod interchange;
pub mod io;
pub mod log;
pub mod mcp;
pub mod media;
pub mod midi;
pub mod music;
pub mod peaks;
pub mod plugins;
pub mod presets;
pub mod profile;

pub mod project;
pub mod recovery;
pub mod samples;
pub mod semantic;
pub mod soundbanks;
pub mod soundfonts;
pub mod start;
pub mod status;
pub mod taste;
pub mod taste_corrections;
pub mod track_presets;
pub mod transport;
pub mod ui;
pub mod versions;
pub mod ws;

use crate::state::AppState;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use axum::Router;
use serde_json::json;

pub fn app(state: AppState) -> Router {
    Router::new()
        .merge(project::router())
        .merge(history::router())
        .merge(transport::router())
        .merge(log::router())
        .merge(dev_errors::router())
        .merge(files::router())
        .merge(demos::router())
        .merge(browse::router())
        .merge(copy::router())
        .merge(recovery::router())
        .merge(versions::router())
        .merge(start::router())
        .merge(media::router())
        .merge(io::router())
        .merge(profile::router())
        .merge(controllers::router())
        .merge(midi::router())
        .merge(dawproject::router())
        .merge(interchange::router())
        .merge(music::router())
        .merge(bounce::router())
        .merge(freeze::router())
        .merge(audio_tools::router())
        .merge(export::router())
        .merge(bounce_in_place::router())
        .merge(samples::router())
        .merge(browser::router())
        .merge(presets::router())
        .merge(track_presets::router())
        .merge(peaks::router())
        .merge(taste::router())
        .merge(taste_corrections::router())
        .merge(semantic::router())
        .merge(soundbanks::router())
        .merge(soundfonts::router())
        .merge(status::router())
        .merge(inbox::router())
        .merge(plugins::router())
        .merge(ws::router())
        .merge(mcp::router())
        .fallback(ui::serve)
        .layer(axum::middleware::from_fn(errors::json_errors))
        .with_state(state)
}

/// `{error}` with a status: the shape every route answers failures with.
pub fn error(status: StatusCode, message: impl std::fmt::Display) -> Response {
    (status, Json(json!({ "error": message.to_string() }))).into_response()
}
