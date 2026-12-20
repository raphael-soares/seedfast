use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::json;

use super::{json, text};
use crate::AppState;

pub(crate) async fn version() -> Response {
    text(StatusCode::OK, "v5.0.0")
}

pub(crate) async fn webapi_version() -> Response {
    text(StatusCode::OK, "2.11.0")
}

/// Only what Radarr and Sonarr read. There is no queue, and seeding goals are
/// not reported as qBittorrent's global limits.
pub(crate) async fn preferences(State(app): State<AppState>) -> Response {
    let engine = app.engine();
    json(&json!({
        "save_path": engine.default_dir().to_string_lossy(),
        "max_ratio_enabled": false,
        "max_ratio": -1,
        "max_seeding_time_enabled": false,
        "max_seeding_time": -1,
        "max_inactive_seeding_time_enabled": false,
        "max_inactive_seeding_time": -1,
        "max_ratio_act": 0,
        "queueing_enabled": false,
        "dht": engine.dht_enabled(),
    }))
}
