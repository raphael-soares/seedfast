use std::collections::BTreeSet;
use std::path::PathBuf;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use super::{Params, fail, hashes, ok, text};
use crate::AppState;

fn targets(app: &AppState, params: &Params) -> Result<Vec<String>, Response> {
    hashes(app, params).ok_or_else(|| StatusCode::BAD_REQUEST.into_response())
}

/// Comma separated, as `tags` come.
fn tag_set(raw: &str) -> BTreeSet<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

pub(crate) async fn delete(State(app): State<AppState>, params: Params) -> Response {
    let hashes = match targets(&app, &params) {
        Ok(hashes) => hashes,
        Err(response) => return response,
    };
    match app
        .engine()
        .delete(&hashes, params.flag("deleteFiles"))
        .await
    {
        Ok(warning) => {
            if let Some(warning) = warning {
                log::warn!("API delete: {warning}");
            }
            ok()
        }
        Err(err) => fail(&err),
    }
}

pub(crate) async fn stop(State(app): State<AppState>, params: Params) -> Response {
    let hashes = match targets(&app, &params) {
        Ok(hashes) => hashes,
        Err(response) => return response,
    };
    app.engine()
        .stop_torrents(&hashes)
        .await
        .map_or_else(|err| fail(&err), |()| ok())
}

pub(crate) async fn start(State(app): State<AppState>, params: Params) -> Response {
    let hashes = match targets(&app, &params) {
        Ok(hashes) => hashes,
        Err(response) => return response,
    };
    app.engine()
        .start_torrents(&hashes)
        .await
        .map_or_else(|err| fail(&err), |()| ok())
}

/// There is no queue to jump, so forcing means starting.
pub(crate) async fn force_start(State(app): State<AppState>, params: Params) -> Response {
    if params.flag("value") {
        start(State(app), params).await
    } else {
        ok()
    }
}

/// There is no queue to reorder.
pub(crate) async fn queue_priority() -> Response {
    StatusCode::OK.into_response()
}

pub(crate) async fn recheck(State(app): State<AppState>, params: Params) -> Response {
    let hashes = match targets(&app, &params) {
        Ok(hashes) => hashes,
        Err(response) => return response,
    };
    for hash in &hashes {
        if let Err(err) = app.engine().recheck(hash).await {
            return fail(&err);
        }
    }
    ok()
}

pub(crate) async fn set_location(State(app): State<AppState>, params: Params) -> Response {
    let hashes = match targets(&app, &params) {
        Ok(hashes) => hashes,
        Err(response) => return response,
    };
    let location = PathBuf::from(params.get("location").unwrap_or_default());
    if !location.is_absolute() {
        return text(
            StatusCode::BAD_REQUEST,
            "The location must be an absolute path",
        );
    }
    for hash in hashes {
        if let Err(err) = app.engine().relocate(&hash, location.clone()).await {
            return fail(&err);
        }
    }
    ok()
}

/// Priority 0 skips the files named by `id` (`0|3`), any other downloads them.
pub(crate) async fn file_prio(State(app): State<AppState>, params: Params) -> Response {
    let hash = params.get("hash").unwrap_or_default().to_lowercase();
    let priority = params
        .get("priority")
        .and_then(|priority| priority.parse::<u8>().ok())
        .filter(|priority| *priority <= 7);
    let ids: Option<Vec<usize>> = params
        .get("id")
        .map(|ids| ids.split('|').map(|id| id.trim().parse().ok()).collect())
        .unwrap_or_default();
    let (Some(priority), Some(ids)) = (priority, ids) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if !app.engine().lookup(&hash) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let files = app.engine().files(&hash);
    if files.is_empty() {
        return text(StatusCode::CONFLICT, "Metadata hasn't downloaded yet");
    }
    if ids
        .iter()
        .any(|id| files.iter().all(|file| file.index != *id))
    {
        return text(StatusCode::CONFLICT, "File does not exist");
    }
    let mut wanted: BTreeSet<usize> = files
        .iter()
        .filter(|file| file.wanted)
        .map(|file| file.index)
        .collect();
    for id in ids {
        if priority == 0 {
            wanted.remove(&id);
        } else {
            wanted.insert(id);
        }
    }
    let wanted: Vec<usize> = wanted.into_iter().collect();
    app.engine()
        .set_only_files(&hash, &wanted)
        .await
        .map_or_else(|err| fail(&err), |()| ok())
}

/// An empty category clears it; any other must exist.
pub(crate) async fn set_category(State(app): State<AppState>, params: Params) -> Response {
    let hashes = match targets(&app, &params) {
        Ok(hashes) => hashes,
        Err(response) => return response,
    };
    let Some(category) = params.get("category") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let known = category.is_empty()
        || app
            .engine()
            .categories_with_folders()
            .iter()
            .any(|(name, _)| name == category);
    if !known {
        return text(StatusCode::CONFLICT, "Incorrect category name");
    }
    app.engine()
        .set_category(&hashes, category)
        .map_or_else(|err| fail(&err), |()| ok())
}

pub(crate) async fn add_tags(State(app): State<AppState>, params: Params) -> Response {
    let hashes = match targets(&app, &params) {
        Ok(hashes) => hashes,
        Err(response) => return response,
    };
    let tags = tag_set(params.get("tags").unwrap_or_default());
    app.engine()
        .add_tags(&hashes, &tags)
        .map_or_else(|err| fail(&err), |()| ok())
}

pub(crate) async fn remove_tags(State(app): State<AppState>, params: Params) -> Response {
    let hashes = match targets(&app, &params) {
        Ok(hashes) => hashes,
        Err(response) => return response,
    };
    let tags = tag_set(params.get("tags").unwrap_or_default());
    app.engine()
        .remove_tags(&hashes, &tags)
        .map_or_else(|err| fail(&err), |()| ok())
}

pub(crate) async fn create_tags(State(app): State<AppState>, params: Params) -> Response {
    let tags = tag_set(params.get("tags").unwrap_or_default());
    app.engine()
        .create_tags(&tags)
        .map_or_else(|err| fail(&err), |()| ok())
}

pub(crate) async fn delete_tags(State(app): State<AppState>, params: Params) -> Response {
    let tags = tag_set(params.get("tags").unwrap_or_default());
    app.engine()
        .delete_tags(&tags)
        .map_or_else(|err| fail(&err), |()| ok())
}
