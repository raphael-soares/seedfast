//! The endpoints, one file per area, and what they share.

mod add;
mod app;
mod auth;
mod categories;
mod info;
mod manage;

use axum::Router;
use axum::body::to_bytes;
use axum::extract::{FromRequest, Request};
use axum::handler::Handler;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get, post};
use seedfast_core::engine::EngineError;
use serde_json::Value;

use crate::AppState;

/// Form bodies are small; files go through multipart.
const FORM_LIMIT: usize = 1024 * 1024;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v2/auth/login", post(auth::login))
        .route("/api/v2/auth/logout", both(auth::logout))
        .route("/api/v2/app/version", both(app::version))
        .route("/api/v2/app/webapiVersion", both(app::webapi_version))
        .route("/api/v2/app/preferences", both(app::preferences))
        .route("/api/v2/torrents/info", both(info::list))
        .route("/api/v2/torrents/properties", both(info::properties))
        .route("/api/v2/torrents/files", both(info::files))
        .route("/api/v2/torrents/add", post(add::add))
        .route("/api/v2/torrents/delete", post(manage::delete))
        .route("/api/v2/torrents/pause", post(manage::stop))
        .route("/api/v2/torrents/stop", post(manage::stop))
        .route("/api/v2/torrents/resume", post(manage::start))
        .route("/api/v2/torrents/start", post(manage::start))
        .route("/api/v2/torrents/setForceStart", post(manage::force_start))
        .route("/api/v2/torrents/topPrio", post(manage::queue_priority))
        .route("/api/v2/torrents/bottomPrio", post(manage::queue_priority))
        .route(
            "/api/v2/torrents/increasePrio",
            post(manage::queue_priority),
        )
        .route(
            "/api/v2/torrents/decreasePrio",
            post(manage::queue_priority),
        )
        .route("/api/v2/torrents/recheck", post(manage::recheck))
        .route("/api/v2/torrents/setLocation", post(manage::set_location))
        .route("/api/v2/torrents/filePrio", post(manage::file_prio))
        .route("/api/v2/torrents/setCategory", post(manage::set_category))
        .route("/api/v2/torrents/addTags", post(manage::add_tags))
        .route("/api/v2/torrents/removeTags", post(manage::remove_tags))
        .route("/api/v2/torrents/createTags", post(manage::create_tags))
        .route("/api/v2/torrents/deleteTags", post(manage::delete_tags))
        .route("/api/v2/torrents/tags", both(info::tags))
        .route("/api/v2/transfer/info", both(info::transfer))
        .route("/api/v2/torrents/categories", both(categories::list))
        .route("/api/v2/torrents/createCategory", post(categories::create))
        .route("/api/v2/torrents/editCategory", post(categories::edit))
        .route(
            "/api/v2/torrents/removeCategories",
            post(categories::remove),
        )
}

/// qBittorrent answers reads to GET and POST alike.
fn both<H, T>(handler: H) -> MethodRouter<AppState>
where
    H: Handler<T, AppState> + Clone,
    T: 'static,
{
    get(handler.clone()).post(handler)
}

/// The request's parameters: its query string, then its urlencoded body.
/// Names repeat in the order they came.
pub(crate) struct Params(Vec<(String, String)>);

impl Params {
    fn parse(text: &str) -> Result<Vec<(String, String)>, Response> {
        serde_urlencoded::from_str(text).map_err(|_| status(StatusCode::BAD_REQUEST))
    }

    pub(crate) fn from_pairs(pairs: Vec<(String, String)>) -> Self {
        Self(pairs)
    }

    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// `true` when the parameter is the word `true`.
    pub(crate) fn flag(&self, name: &str) -> bool {
        self.get(name) == Some("true")
    }
}

impl<S: Send + Sync> FromRequest<S> for Params {
    type Rejection = Response;

    async fn from_request(request: Request, _: &S) -> Result<Self, Self::Rejection> {
        let (parts, body) = request.into_parts();
        let mut pairs = Self::parse(parts.uri.query().unwrap_or_default())?;
        let urlencoded = parts
            .headers
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|kind| kind.starts_with("application/x-www-form-urlencoded"));
        if urlencoded {
            let bytes = to_bytes(body, FORM_LIMIT)
                .await
                .map_err(|_| status(StatusCode::PAYLOAD_TOO_LARGE))?;
            let text = std::str::from_utf8(&bytes).map_err(|_| status(StatusCode::BAD_REQUEST))?;
            pairs.extend(Self::parse(text)?);
        }
        Ok(Self(pairs))
    }
}

fn status(code: StatusCode) -> Response {
    code.into_response()
}

pub(crate) fn text(code: StatusCode, body: impl Into<String>) -> Response {
    (
        code,
        [(CONTENT_TYPE, "text/plain; charset=UTF-8")],
        body.into(),
    )
        .into_response()
}

pub(crate) fn ok() -> Response {
    text(StatusCode::OK, "Ok.")
}

pub(crate) fn json(value: &Value) -> Response {
    (
        [(CONTENT_TYPE, "application/json")],
        serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned()),
    )
        .into_response()
}

pub(crate) fn fail(err: &EngineError) -> Response {
    let code = match err {
        EngineError::NotFound(_) => StatusCode::NOT_FOUND,
        EngineError::Invalid(_) => StatusCode::BAD_REQUEST,
        EngineError::Exists(_) | EngineError::Move(_) => StatusCode::CONFLICT,
        EngineError::Start(_) | EngineError::Engine(_) | EngineError::Store(_) => {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    };
    text(code, err.to_string())
}

/// The `hashes` parameter (`a|b`, or `all`) as the hashes the engine holds.
/// `None` when the parameter is missing.
pub(crate) fn hashes(app: &AppState, params: &Params) -> Option<Vec<String>> {
    let raw = params.get("hashes")?;
    if raw == "all" {
        return Some(
            app.engine()
                .snapshot()
                .torrents
                .into_iter()
                .map(|torrent| torrent.hash)
                .collect(),
        );
    }
    Some(
        raw.split('|')
            .map(|hash| hash.trim().to_lowercase())
            .filter(|hash| app.engine().lookup(hash))
            .collect(),
    )
}
