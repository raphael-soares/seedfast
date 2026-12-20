use std::net::SocketAddr;

use axum::extract::{ConnectInfo, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use super::{Params, ok, text};
use crate::{AppState, COOKIE_NAME, session_id};

const BANNED: &str =
    "Your IP address has been banned after too many failed authentication attempts.";

pub(crate) async fn login(
    State(app): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    params: Params,
) -> Response {
    let ip = peer.ip().to_canonical();
    if app.throttle().is_banned(ip) {
        return text(StatusCode::FORBIDDEN, BANNED);
    }
    let username = params.get("username").unwrap_or_default();
    let password = params.get("password").unwrap_or_default();
    if !app.credentials_match(username, password) {
        app.throttle().record_failure(ip);
        return text(StatusCode::OK, "Fails.");
    }
    app.throttle().record_success(ip);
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
