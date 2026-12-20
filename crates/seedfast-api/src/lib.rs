//! The qBittorrent Web API subset Radarr and Sonarr use, served over the
//! embedded [`Engine`].
//!
//! Read from `QBittorrentProxyV2.cs` and `QBittorrent.cs` (Radarr and Sonarr,
//! `develop`). Everything is under `/api/v2`; a request without a valid
//! `SID` cookie gets 403 (login excepted), a wrong login gets 200 `Fails.`.
//! Five wrong logins from one address ban it for an hour: its login then
//! gets 403, as in qBittorrent, until the hour passes. A good login clears
//! the count.
//!
//! What they send:
//! - `GET app/webapiVersion` (also probed unauthenticated: 403 means
//!   supported) answers `2.11.0`; `GET app/version` answers `v5.0.0`.
//! - `POST auth/login`: `username`, `password`.
//! - `GET app/preferences`: they read `save_path`, `max_ratio_enabled`,
//!   `max_ratio`, `max_seeding_time_enabled`, `max_seeding_time`,
//!   `max_inactive_seeding_time_enabled`, `max_inactive_seeding_time`,
//!   `max_ratio_act`, `queueing_enabled`, `dht`.
//! - `GET torrents/info`: `category`. We also take `filter`, `tag`, `hashes`,
//!   `sort`, `reverse`, `limit`, `offset`.
//! - `GET torrents/properties`: `hash`. It answers `save_path` and
//!   `seeding_time`, which they read.
//! - `GET torrents/files`: `hash`.
//! - `POST torrents/add`, urlencoded for magnets and multipart for files:
//!   `urls` (magnets, one per line) or `torrents` (file), `category`,
//!   `stopped` (API 2.11 and later; `paused` before), `tags`, and
//!   `sequentialDownload`, `firstLastPiecePrio`, `contentLayout`,
//!   `ratioLimit`, `seedingTimeLimit`, `inactiveSeedingTimeLimit`, which the
//!   engine has no use for and are accepted and ignored. `savepath` is read
//!   as the API documents.
//! - `POST torrents/delete`: `hashes`, `deleteFiles`.
//! - `POST torrents/setCategory`: `hashes`, `category`.
//! - `POST torrents/createCategory`: `category` (and `savePath`).
//! - `GET torrents/categories`: `{name: {name, savePath}}`.
//! - `POST torrents/addTags` (Sonarr): `hashes`, `tags`.
//! - `POST torrents/setForceStart`: `hashes`, `value`; there is no queue, so
//!   `true` resumes and `false` does nothing.
//! - `POST torrents/topPrio`: `hashes`; there is no queue, so it answers 200
//!   and does nothing.
//! - `POST torrents/setShareLimits`: not served (404); they ignore that.
//!
//! Beyond what they send, so scripts and the WebUI idioms work:
//! `auth/logout`, `torrents/{pause,stop,resume,start,recheck,setLocation,
//! filePrio,removeTags,createTags,deleteTags,removeCategories,editCategory,
//! tags}`, `transfer/info`, and
//! `torrents/{bottomPrio,increasePrio,decreasePrio}`, which answer 200 and
//! do nothing like `topPrio`.
//! `torrents/filePrio` with priority 0 skips the file, any other priority
//! downloads it.

mod routes;
mod throttle;

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::StatusCode;
use axum::http::header::{COOKIE, HeaderMap};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use seedfast_core::config::ApiConfig;
use seedfast_core::engine::Engine;
use sha2::{Digest, Sha256};
use throttle::LoginThrottle;
use tokio::net::TcpListener;

/// Room for a large `.torrent` in a multipart upload.
const BODY_LIMIT: usize = 64 * 1024 * 1024;
/// Logins kept at once; the oldest goes first.
const SESSIONS: usize = 32;
const COOKIE_NAME: &str = "SID";
const LOGIN_PATH: &str = "/api/v2/auth/login";

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("Can't listen on {addr}: {detail}")]
    Bind { addr: SocketAddr, detail: String },
    #[error("The API server stopped: {0}")]
    Serve(String),
}

#[derive(Clone)]
pub(crate) struct AppState(Arc<Shared>);

struct Shared {
    engine: Engine,
    username: String,
    password: Option<String>,
    sessions: Mutex<VecDeque<String>>,
    throttle: LoginThrottle,
}

impl AppState {
    fn engine(&self) -> &Engine {
        &self.0.engine
    }

    fn throttle(&self) -> &LoginThrottle {
        &self.0.throttle
    }

    /// Without a password nobody can log in.
    fn credentials_match(&self, username: &str, password: &str) -> bool {
        let Some(expected) = self.0.password.as_deref() else {
            return false;
        };
        let same_user = same(username, &self.0.username);
        let same_password = same(password, expected);
        same_user & same_password
    }

    /// A new session id, or `None` when the system has no randomness.
    fn open_session(&self) -> Option<String> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).ok()?;
        let id = hex::encode(bytes);
        let mut sessions = self
            .0
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if sessions.len() == SESSIONS {
            sessions.pop_front();
        }
        sessions.push_back(id.clone());
        Some(id)
    }

    fn close_session(&self, id: &str) {
        self.0
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|open| open != id);
    }

    fn is_open(&self, id: &str) -> bool {
        self.0
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|open| same(open, id))
    }
}

/// Equality that does not stop at the first difference.
fn same(a: &str, b: &str) -> bool {
    let a = Sha256::digest(a.as_bytes());
    let b = Sha256::digest(b.as_bytes());
    a.iter().zip(b.iter()).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The `SID` cookie of the request.
fn session_id(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| pair.trim().strip_prefix("SID="))
}

async fn require_session(State(app): State<AppState>, request: Request, next: Next) -> Response {
    let allowed = request.uri().path() == LOGIN_PATH
        || session_id(request.headers()).is_some_and(|id| app.is_open(id));
    if allowed {
        next.run(request).await
    } else {
        (StatusCode::FORBIDDEN, "Forbidden").into_response()
    }
}

/// The API as a router, for tests and for [`serve`]. With no `password`
/// every login fails. Login throttling needs the peer address, so serve it
/// with `into_make_service_with_connect_info::<SocketAddr>()`.
pub fn router(engine: Engine, username: String, password: Option<String>) -> axum::Router {
    router_with_clock(engine, username, password, Instant::now)
}

/// [`router`] with the clock the login ban reads, so a test can pass an hour
/// without waiting for it.
pub fn router_with_clock(
    engine: Engine,
    username: String,
    password: Option<String>,
    clock: impl Fn() -> Instant + Send + Sync + 'static,
) -> axum::Router {
    let state = AppState(Arc::new(Shared {
        engine,
        username,
        password,
        sessions: Mutex::new(VecDeque::new()),
        throttle: LoginThrottle::new(Box::new(clock)),
    }));
    routes::router()
        .layer(middleware::from_fn_with_state(
            state.clone(),
            require_session,
        ))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .with_state(state)
}

/// Serves the API on the configured address until `shutdown` completes.
/// Whether the API is `enabled` is the caller's call.
///
/// # Errors
/// The address cannot be bound, or the server fails.
pub async fn serve(
    engine: Engine,
    config: ApiConfig,
    password: Option<String>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), ApiError> {
    let addr = SocketAddr::new(config.bind, config.port);
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|err| ApiError::Bind {
            addr,
            detail: err.to_string(),
        })?;
    let app = router(engine, config.username, password)
        .into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await
        .map_err(|err| ApiError::Serve(err.to_string()))
}
