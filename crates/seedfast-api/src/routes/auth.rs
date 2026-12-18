use axum::extract::State;
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use super::{Params, ok, text};
use crate::{AppState, COOKIE_NAME, session_id};

pub(crate) async fn login(State(app): State<AppState>, params: Params) -> Response {
    let username = params.get("username").unwrap_or_default();
    let password = params.get("password").unwrap_or_default();
    if !app.credentials_match(username, password) {
        return text(StatusCode::OK, "Fails.");
    }
    let Some(id) = app.open_session() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let cookie = format!("{COOKIE_NAME}={id}; HttpOnly; SameSite=Strict; Path=/");
    let mut response = ok();
    if let Ok(value) = cookie.parse() {
        response.headers_mut().append(SET_COOKIE, value);
    }
    response
}

pub(crate) async fn logout(State(app): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(id) = session_id(&headers) {
        app.close_session(id);
    }
    ok()
}
