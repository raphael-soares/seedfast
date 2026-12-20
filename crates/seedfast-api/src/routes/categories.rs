use std::path::PathBuf;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

use super::{Params, fail, json, ok, text};
use crate::AppState;

fn folder(params: &Params) -> Option<PathBuf> {
    params
        .get("savePath")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

fn exists(app: &AppState, name: &str) -> bool {
    app.engine()
        .categories_with_folders()
        .iter()
        .any(|(category, _)| category == name)
}

pub(crate) async fn list(State(app): State<AppState>) -> Response {
    let rows: Map<String, Value> = app
        .engine()
        .categories_with_folders()
        .into_iter()
        .map(|(name, folder)| {
            let save_path = folder.map(|path| path.to_string_lossy().into_owned());
            (
                name.clone(),
                json!({ "name": name, "savePath": save_path.unwrap_or_default() }),
            )
        })
        .collect();
    json(&Value::Object(rows))
}

pub(crate) async fn create(State(app): State<AppState>, params: Params) -> Response {
    let name = params.get("category").unwrap_or_default();
    if name.is_empty() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if exists(&app, name) {
        return text(StatusCode::CONFLICT, "Category name is invalid or taken");
    }
    app.engine()
        .create_category(name, folder(&params))
        .map_or_else(|err| fail(&err), |()| ok())
}

pub(crate) async fn edit(State(app): State<AppState>, params: Params) -> Response {
    let name = params.get("category").unwrap_or_default();
    if name.is_empty() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if !exists(&app, name) {
        return text(StatusCode::CONFLICT, "Category does not exist");
    }
    app.engine()
        .edit_category(name, folder(&params))
        .map_or_else(|err| fail(&err), |()| ok())
}

/// `categories` is one name per line.
pub(crate) async fn remove(State(app): State<AppState>, params: Params) -> Response {
    let names: Vec<String> = params
        .get("categories")
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    app.engine()
        .remove_categories(&names)
        .map_or_else(|err| fail(&err), |()| ok())
}
